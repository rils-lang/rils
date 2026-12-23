# rils_value

`LayoutContext` 持有不可变 `LayoutSource` 与布局域。`resolve` 解析并缓存当前需要的布局，
`defer` 只登记类型依赖；`DynamicLayout::sequence_deferred` 因此可以描述递归集合头。
域内边不会反向强持有域；外部布局、字段副本、投影视图取得的布局和移出的值保持域存活。
最后一个外部持有者释放后回收缓存，失败和 panic 不发布半初始化节点。

跨域兼容性先检查内联物理布局，再在延迟边比较有限的声明契约，避免无限展开增长的泛型。
自定义 `LayoutSource::equivalent` 默认拒绝不同源之间的互换；实现者需要证明字段、泛型约束、
Copy 策略和原生叶子表示一致，不能只比较类型名。`sequence_item()` 返回可失败的拥有型句柄；
`sequence_item_type()` 和 `is_sequence()` 不触发解析。序列兼容性还比较声明所选后端的 Rust 类型身份；相同头大小不表示可以互换。

`DynamicType::register_metadata` 为操作表附加按 Rust 类型查询的不可变声明上下文，多个值共享它；类型擦除仅用于元数据，数据负载仍存放在按布局管理的 bytes 中。`DynamicValueRef::is_partially_moved` 递归检查活跃分支和字段初始化标记，涵盖 Option、enum、record 与序列；重新填入字段后状态自动恢复。

`DynamicValueRef::visit_leaf_types` 枚举当前有值的 Rust 叶子所对应的 Rils 类型，每种只访问一次。同构序列中的所有内联叶子类型都出现后即可结束扫描。需要逐值检查引用或移动状态时使用 `any_leaf`。

`DynamicType::register_owned_operation` 可登记任意消费式操作。`DynamicObject::call_owned` 把唯一拥有的 bytes 和子负载交给该操作，共享的非 Copy 句柄会报错。操作可以保留构造处的类型声明上下文，跨模块转换无需依赖接收方的类型名称查找；存储层不限定操作种类。

`rils_value` 提供类型擦除的原生 Rust 值存储和操作描述。它只依赖 `rils_syntax` 中的共享 `Type`，并用泛型参数表示上层执行值，因此不依赖解释器、字节码 VM 或 `rils_execution`。

`NativeType<V>` 描述 Rust 类型身份、Rils 类型和可注册的 Copy 保证。类型可通过 `register_method` 按任意名称登记操作，处理函数从 `NativeCallContext` 读取类型检查过的 receiver 与参数，也能构造同类型返回对象；存储层不预设 Clone、Equal、Display 或 Next。调用者负责把这些操作与 Rils 导出声明绑定。

`NativeType::new::<T>()` 同时登记可组合的 Rust 叶子布局与双向拥有型转换，无需为每种 T 单独写适配器。`layout_handle()` 可用于组成 tuple、Option 等布局；`NativeObject::into_dynamic()` 移动实际 T，`descriptor.from_dynamic(value)` 将取出的叶子恢复为原生对象。组合 bytes 中保存 T 本身，不保存 `NativeObject` 或上层 `Value`。Copy 只由显式 `with_copy::<T>()` 开启，共享非 Copy、活动子引用和部分 move 会拒绝转换并返回原对象；反向转换检查 Rils 类型、Rust TypeId 和 Copy 策略，不把相同名称下的不同物理布局强制互转。

布局只描述存储。组合调用方必须通过 `descriptor_handle()` 保留原 `NativeType`，并在上层声明上下文中传递方法与子值访问注册；不能只凭类型名称重建操作表。同一 Rust/Rils 类型、Copy 策略和子值访问注册下，没有操作的重复描述符可以复用；操作闭包不同的注册不能静默合并。恢复对象后仍使用同一注册。此底层桥已覆盖非 Clone、自定义析构、高对齐、零尺寸及显式 Copy 负载；执行层的 NativeRecordCodec 已保留这套描述符上下文，兼容 HashMap/BTreeMap 的拥有型条目直接构造原生 tuple。通过 visit_leaf_children、leaf_has_active_references 和 leaf_is_partially_moved，可以在组合存储的借用叶子上继续执行注册的子值检查，无需重建 NativeObject。

`NativeObject::with_leaf()` 与 `DynamicValueRef::leaf()` 提供同一 `NativeLeafRef` 借用接口。访问前检查实际 Rust TypeId，`with_rust()` 仅在原所有者的访问 guard 存活时传入 `&T`；视图不复制负载、不暴露裸指针，也不能从作用域回调中逃逸。类型的格式化和比较操作由上层声明注册，底层存储不预设这些能力。

`NativeObject<V>` 使用尺寸和对齐信息保存具体 Rust 布局。已登记 Copy 且不超过 32 字节、16 字节对齐的值直接放在对象内，不需要逐值分配；其余值使用共享堆存储，以支持词法引用和可变 receiver。擦除布局的分配与复制集中在 `storage.rs`，组合布局的移动与析构集中在 `dynamic.rs`；这些模块显式标注 `unsafe` 前提，不使用 `dyn Any` 作为负载。内联 Copy 值的可变方法需要上层 place 写回，不能通过克隆出的 handle 修改。包含 Rils 值的容器必须通过 `NativeChildren<V>` 报告嵌套值、活动引用和部分 move；Rils 的所有权与词法引用仍由执行层负责。

`Range<T>`、全部标准库整数宽度、`f32`、`f64` 和 `string` 在 AST 解释器与动态桥接边界使用 `Value::Native`（字节码 VM 0.5.0 执行热路径则直接在线性 slab 栈帧中存放标量与 24 字节 SSO `VmString`）。类型描述和数值、字符串方法注册由标准库声明生成；手工构造 `NativeType` 仅用于验证独立存储 API。

`DynamicLayout` 另提供运行时组合的泛型布局。`Option<T>` 使用显式标记和按 `T` 对齐的负载，可嵌套、移动、复制 Copy 负载并正确析构非 Copy 负载；`None` 预留完整布局但仅初始化标记，不读取或析构非活动负载。用户结构体可由字段布局递归计算对齐与偏移，字段初始化状态放在拥有者侧，与负载分离；按索引访问、移出、重新填入和析构支持嵌套结构及 `Option<T>`。字段名到索引的映射保存在布局描述中，操作注册的上下文可通过类型检查后的字段入口访问负载。`DynamicObject<V>` 按类型 Copy 性质选择内联句柄或共享存储；`DynamicType<V>` 为它提供任意操作的注册表和带布局检查的调用上下文。`NativeObject::into_rust` 和 `DynamicValue::into_rust` 可以消耗已验证类型的原生负载，避免隐式 Clone 或重复析构。执行层已有从标准库声明过程宏生成的整数、浮点数、`string` 与 `Option<T>` 布局工厂，也能从已有的 `StructType` 声明为具体泛型实例解析嵌套布局。独立用户 struct/enum 已使用原生布局，旧 `Value::Struct` / `Value::Enum` 已删除；原生用户记录支持沿布局路径进行嵌套引用与写回，所有标准库整数、`f32`、`f64` 和 `string` 的 `Option<T>` 已接入实际 `Value::Dynamic` 路径。

`DynamicValue::view_path` 以经过校验的路径借用布局与 Rust 叶子，不暴露裸指针。`reference_path` 返回词法租约，并为路径经过的序列元素保留结构稳定性（底层存储允许 `RefCell` 等内部可变性路径记录多条动态租约，语言层普通 `&mut T` 则由前端与 VM 强制执行独占可变借用）。`replace_path_reference` 直接替换字段或序列元素并返回旧负载，若父字段仍有后代引用则拒绝；字段 move 也拒绝与活动租约重叠。路径账本在首次引用时才分配，Copy 产生新账本，租约不保留任何 Rust 借用。

`DynamicValueMut::with_edit` 支持短期移出并归还当前 place 的完整负载，覆盖字段与序列
元素。它保持原布局及词法租约账本，将临时空位标记为 moved，不构造 `None` 或 Default
占位值；活动子投影和部分 move 在编辑前拒绝。
`DynamicValue::take_owned` 将完整且无活动引用的局部负载移出，源值留下同布局的 moved
状态，供上层受检转换守卫使用。

编辑守卫在返回和 unwind 时归还当前有效的同布局负载；它不会使任意消费式转换自动可恢复。
上层必须在移出前完成校验，并在退出前恢复完整负载。标准库 `BoundRoundTrip` 在此基础上
执行受检 Rust receiver 往返：调用前失败保持原值，方法错误及 unwind 保留有效修改，
先恢复 receiver 再转换返回值。错误布局、已移出的编辑缓冲区或新活动引用不会被盲目复制
回原位置；底层保持内存安全并报告错误。该能力不改变原生负载布局或 Rils 的引用规则。

短期 `DynamicValueRef` / `DynamicValueMut` 共用私有路径表示：最多四步以内联数组保存，
更深的路径按需使用堆存储。共享投影扩展长路径时一次预留新步骤，避免先复制再扩容。
每次访问仍按原拥有者、路径和初始化状态验证；内联容量不限制合法投影的深度。
词法引用继续独立保留原拥有者和租约，不因短期视图重定位到缓冲区槽位而延长作用域。
该优化不消除布局域中的临时外部句柄，数组与深层组合访问的分配需用独立基准评估。

`DynamicLayout::copy_of<T: Copy>` 登记普通字节复制；`copy_handle_of<T: Clone>` 登记 Rils 的 Copy 身份句柄，复制时调用所注册 Rust 类型的 Clone 以保留所有者，不隐式复制其所指负载。Option、record 和 variant 递归执行子布局的复制操作，普通 Copy 组合保留字节复制快路径；复制失败或 panic 会清理已经完成的子负载，部分 move 的字段保留空标记。`DynamicValueRef::any_leaf` 只遍历存活的 Rust 叶子，跳过未选中分支与已移出字段，供执行层检查原生存储中的词法引用来源。

执行层的 `runtime_layouts` 为引用和调用目标登记叶子布局及消费式转换，bytes 中保存租约或调用目标句柄；`HostLayoutProvider` 从传入的宿主声明登记其布局与 Copy 策略，不把未知名称当作宿主类型。宿主声明现由执行层的 `NativeOwnedContext` 自动传入组合存储与原生构造，弱声明表按完整路径收集宿主类型，VM 与 C API 从共享 Host Contract 建立上下文。Host enum 的变体由同一声明投影生成，包含 raw flags 分支；组合字段保留不透明对象身份，借用读取不改变 Copy 策略。独立用户实例的构造、字段和模式投影复用同一原生布局。

用户 struct/enum 的 Copy 必须显式实现或 derive，且满足 Clone；字段全部为 Copy 不会自动赋予 Copy。enum 按整个具体类型验证，所有变体的字段均须为 Copy，空变体被选中时也不放宽这一规则。

## 连续元素与后端契约

`DynamicLayout::array(item, length)` 使用一个共享元素描述和受检步长，不为每个索引生成
`DynamicField`。数组用 `array_item()`、`field_count()` / `field_layout(index)` 查询；
`record_fields()` 仅用于 record/tuple。普通 record/tuple 负载只有字段和对齐填充。
初始化状态由拥有者保存：完整值、连续活区间和按需建立的部分 move 异常；未借用的完整元素
不各自持有布局、状态对象或租约计数。Option/enum 判别标记仍属于物理负载。

`ValueBuffer` 提供按布局分配、容量调整、槽位写入/取出/析构、区间搬移与交换。
它不选择增长策略，搬移时同时转移部分 move 状态，拒绝越界、覆盖活值和使活动引用失效。
搬移先用拥有者的连续活区间和稀疏异常验证来源；无法证明时再逐槽检查。
目标只检查来源区间之外的新槽位，部分 move 元素仍按完整槽位搬移并保留子状态。
`check_complete_prefix` 在消费前检查有效元素区：完整状态且不含嵌套序列时直接完成验证，
存在空洞、部分 move 或嵌套序列时仍检查实际子值。普通 Rust 叶子布局比较直接核对
类型身份与 Copy 策略；单字段移动使用栈上的路径，避免为每次操作建立临时集合。
底层缓冲区只有一个拥有者，投影视图直接访问其槽位，不要求每个槽位是 `DynamicValue`。
析构在调用 Rust destructor 前撤销对应状态；单个析构展开时继续释放其他活槽位。

`unsafe trait SequenceBackend` 由注册库实现，提供头构造、长度、共享/可变元素视图、租约
和拥有型 drain。实现者必须保证读写投影解析同一布局与状态，借用期间地址稳定，共享访问
不改变负载，并在使元素路径失效的操作前检查租约。`DynamicLayout::sequence::<B>` /
`sequence_deferred::<B>` 注册该后端的真实 Rust 头布局、构造、析构和访问函数。
`rils_value` 不依赖具体标准库后端；增长、插入、移除等算法由标准库实现。

`OwnedElements` 接管原数组/缓冲区，仅在 `next` 时形成一个边界拥有值，析构只处理剩余
元素。`from_values` 的输入迭代器须实现 `ExactSizeIterator`，长度仍经过检查；
`sequence_from_elements` 支持可失败的流式构造。布局来自缓存域，调用方应比较
`compatible_with`，不能假定转换前后的 `Rc` 地址相等。

Rust 调用迁移：序列布局构造需显式填写后端类型；标准连续后端为
`rils_stdlib::storage::Contiguous`。原有 push/insert/remove/truncate 等便捷方法改由
标准库的 `SequenceMutation` 扩展 trait 提供；声明生成的调用使用所选后端的
`SequenceStorage` 能力。Rils 类型、显式 move 和词法引用语义保持不变。
