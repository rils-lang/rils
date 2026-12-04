# 字节码与预编译设计

当前实验性磁盘格式为尚未定型的 **v9**（`BYTECODE_LANGUAGE_VERSION = 0.5.0`）；编码调整后，此前 v8 及更早版本生成的 `.rilsbc`、`.bytes` 与内嵌字节码的 `.rilslib` 需要从源码重新编译。

### `.rilsbc` v9 与类型化 MIR 变更

- **完备单态化与精确闭包捕获**：局部泛型函数（含捕获外层局部、trait bound、返回位置泛型参数、函数值引用）在 HIR 阶段按调用点/上下文具体类型实参完全单态化，不再携带 `Type::Variable` 进入 MIR/VM；同时按精确自由变量集合计算局部函数捕获列表（无捕获局部函数降级为直接调用，递归局部函数不再自捕获）。块尾 `loop { break expr; }` 的退出值类型在前端共享推导并进入 HIR/MIR。
- **类型化 MIR 与指令细化**：每个 `MirFunction` / `BytecodeFunction` 携带完整的具体 `register_types`、`local_types`、`parameter_types`、`return_type` 与有序 `captured_locals`。新增定型指令 `NumericUnary`（54）、`FloatBinary`（55）、`Cast { from, target }`（42）、`DropRegister`（53）、`ReadTag`（56）、`ProjectField`（57）、`SwitchTag`（58）、`CoerceStr`（59，零分配 `&string -> &str` 租约移交）、`CoerceSlice`（60，零分配 `&[T; N]`/`&Vec<T>` -> 24 B `&[T]`/`&mut [T]`）、元组下标投影 `BytecodeProjection::TupleField`（tag 3）与非消费式解引用投影 `BytecodeProjection::Deref`（tag 4，精确解一层 `VmRef` 并在外层经共享引用进入时自动交集降权）；`match` 模式在 MIR 阶段完全降级为两阶段探测/绑定指令序列；NLL 借用检查产出的提前释放点在 HIR/MIR 中同步生成 `DropLocal` 以在最后使用点及时归还 `BorrowHeader` / `ContainerBorrowLease`。删除 `ApplyStorage`（47）、`Move`（17）、`MatchPattern`（35/52）、`BindPattern`（36）、`HirPattern` 磁盘编解码以及运行时 `Frame.type_bindings` / `resolve_type_bindings`。`CallNative` 对应的 `SECTION_NATIVE_IMPORTS` 保存调用点具体参数与返回类型，不再依赖 erased `Type::Unknown` 签名。
- **平台无关规范类型表 `SECTION_CANONICAL_TYPES = 9`**：新增必选去重无环规范类型表段，以 `TypeId(u32)` 编码全部函数槽位、原生导入与构造指令的具体逻辑类型（含 `Type::Str` 编码 tag 23 与 `EncodedCanonicalType::Str` tag 15，verifier 拒绝裸 `str` 与 `&mut str`）；**绝不序列化** Rust `size`/`align`/`offset` 或 Rust enum discriminant。加载时校验子类型拓扑顺序、嵌套深度与 DAG 展开上限，拒绝循环与指数展开攻击。
- **链接期目标平台 `LayoutTable`、`FramePlan` 与 16 字节 `VmOp` 超指令优化**：`BytecodeModule::link(&host)` 在校验、宿主导入解析与 `Copy` 策略链接后，于目标平台一次构建 `LayoutTable`（`LayoutId(u32) -> VmLayout`，覆盖标量、`VmRef` 16 B、`VmStrRef` 24 B、`VmSliceRef` 24 B、`Record`/`Tuple`/`Array`/`Option`/`Result`/`Variant`/`VmCollection` 8 B/`VmCursor` 内联 `<= 64 B`/`Sequence`/`RustLeaf`/`Host` 的对齐偏移、`drop_bits`、`borrow_nodes` 与 `CONTAINS_REFS`）、每函数 16 字节对齐的 `FramePlan`（跳过未引用零析构寄存器、记录 `drop_flag_words`、`borrow_header_count`、局部/寄存器/匿名临时槽位、捕获标记与逆序析构表），并将函数降级与优化为严格 **16 字节**的紧凑 `VmOp` 流（编译期静态断言 `size_of::<VmOp>() == 16`，不改变 `.rilsbc` v9 磁盘格式）：
  - 多 `SlotRef` 与冷路径操作放入每函数 `ColdOp` / `CallDirectData` / `CallNativeRawData` / `IterNextData` / `return_slots` 侧表，`VmOp` 热指令集直接内联 `i32`/`usize`/`f64`/`f32` 算术与比较（完整保留溢出、浮点除零与 NaN 语义）、`Copy4`/`Copy8`、`DropLocal`、无借用 `Copy` 结构体/元组静态字段偏移折叠以及单存活位非 `Copy` 结构体字段快速读取（`LoadFieldChecked4`/`8`），并将拥有型 `Variant` 的 `ReadTag` 直接降为 `Copy4`；MIR 同时省略非捕获纯标量局部与寄存器的死 `DropLocal`/`DropRegister`。
  - 链接期单基本块窥孔优化执行 `Copy4`/`Copy8` 与立即数前向传播、立即数算术超指令融合（`AddI32Imm`/`SubI32Imm`/`MulI32Imm`/`RemI32Imm`/`AddUsizeImm`）、比较+分支融合（`BranchIfFalse`、`BranchLtI32`/`Imm`、`BranchLeI32`/`Imm`、`BranchLtUsize`、`BranchLtF64`/`F32`）、单次使用纯 Copy 寄存器目标槽位下沉融合、死纯 Copy 寄存器写消除以及 `Nop` 压缩与跳转/分支/`SwitchTag`/`IteratorNext` 目标重映射。
  - 链接期校验全部跳转目标与冷表索引并确认函数末尾无越界穿透，同时预计算 `straight_line_steps` 表；VM 热循环通过基本块入口/跳转/分支/调用恢复点按块批量计步，并以链接期验证保证免去逐指令步数与边界检查，仍严格执行 `ExecutionLimits::max_steps` 并保留准确错误源码范围。
  - **快路径调用、零 `Rc` 捕获、内联引用字段读写、稠密跳转表与内联区间 `for` 循环**：`FramePlan` 预计算 `is_trivial_copy_frame`、`is_fast_closure_frame` 与 `is_fast_ref_frame`（以及初始析构掩码 `fast_entry_drop_mask` 与逆序槽位表 `fast_drop_offsets`）；纯 Copy 与快路径引用参数函数的直接调用经 `VmOp::CallDirectFast` 原地切帧，可重复闭包调用经链接期 `TakeLocal(Callable) + CallValue` 融合（`callee_local`）免去 `VmCallable` 引用计数增减并在热循环内原地切帧，同时支持 `CallDirectFast`/`CallValue` 目标槽位下沉融合；快路径闭包与引用参数函数经 `ReturnFastDropUnit`/`ReturnFastDrop4`/`ReturnFastDrop8` 内联释放捕获或引用槽后原地返回，配合 `StoreCapture4/8 -> LoadCapture4/8` 块内前向传播与 `CaptureCell` 内联直址读写；热路径栈局部借用与引用字段读写编译为 16 B `BorrowLocalFast`、`DerefFieldCopy4/8`（含 `TakeLocal(&Copy) + Deref` 融合）与 `StoreDerefFieldCopy4/8`（动态引用或存在子借用时自动回退标准路径）；`SwitchTag` 对紧凑判别式（`<= 63`）编译为 O(1) `SwitchTable::Dense` 索引跳转表（稀疏判别式保留 `SwitchTable::Sparse`）；MIR 将整数区间 `for x in start..end` 直接降级为无溢出内联计数循环（免去 `BuildRange`、`IntoIterator` 与 `VmCursor` 分配，自动接入链接期超指令融合）。
  - **链接期模式匹配、零借用抖动引用投影与紧凑单字段枚举构造**：链接期预解析 `Option`/`Result`/用户枚举判别式并编译为 16 B `ReadTagSum`/`ReadTagRefSum`/`ReadTagRefU32`（彻底消除热路径标准库枚举按名查表），同时将 `VmRef` 生命周期与字段投影下沉为 16 B `DropVmRef`/`MoveVmRef`/`CloneVmRef`/`ProjectRefField`，将单字段枚举构造折叠为 `ConstructEnum1`；单基本块窥孔融合消除合成 `match` scrutinee 的冗余 `MoveVmRef + CloneVmRef` 租约抖动，将字面量探测与 `Copy` 绑定链路（`ProjectRefField + Deref / DerefFieldCopy + dead DropVmRef*`）直接坍缩为零借用读取 `ReadRefField4`/`ReadRefField8`，并将 `EqI32 + Branch` 融合为 `BranchEqI32`/`BranchEqI32Imm`/`BranchNeI32`/`BranchNeI32Imm`（动态引用自动回退冷路径）。
  - **叶节点 `CallNativeRaw` 零借用直连、单态化容器探查与无租约只读 `Vec` 索引**：链接期识别纯叶非重入 `RawNativePlan`（免去 `frame.pc` 写回与调用后步数边界检查），将一次性 `BorrowLocalFast` 融合为 `CallNativeRaw` 的直连局部借用（`direct_arg0`/`direct_arg1`，免去 16 B `VmRef` 构造与 `BorrowHeader` 增减），并扩展基本块前向传播与目标下沉融合覆盖 `CallNativeRaw`、`TakePlace` 索引和聚合构造；新增 16 B 热指令 `StrSliceLen`、`OptionUnwrapOr4/8`、`VecGet4/8` 与 `RemUsizeImm`；`HashMap`/`BTreeMap`/`Vec`/`VecDeque`/`BinaryHeap` 链接期提升 `contains_refs`/`needs_drop` 标志以跳过无引用元素的逃逸扫描与无析构键释放，内建路径免除 `Rc::clone(cell)` 并为 `i32`/`i64`/`usize`/`VmString`/`&str` 单态化哈希探测、有序表二分（单块时跳过外层块二分）与二叉堆上滤/下滤；只读 `exec_take_place` 经 `Vec` 索引不再堆分配 `Rc<ContainerBorrowLease>`。
  - **栈内联零分配游标与 `&str` 热路径融合**：`VmCursor` 改为栈内联 `<= 64 B` `VmCursor(VmCursorState)`（仅脚本自定义 `Dynamic(Box<Value>)` 堆装箱），`StrSplit` 使用单字节快扫标记与 24 B SSO `VmString` 模式彻底消除分隔符与游标堆分配（`StrLines` 同步字节快扫）；`CursorPlan::Next` 接入叶节点与 `direct_arg0` 直连借用融合，`CallNativeRaw + Cold(IntoIterator)` 在游标槽位间直接下沉目标免除 `IntoIterator` 搬运，`IterNextData::is_cursor` 链接期预判跳过运行时布局查表；新增 `VmOp::DropStrRef` 与外置慢路径 `VmOp::CopyStrRef`（覆盖 `&str` 移动、克隆与共享 `Reborrow(&str -> &str)`），支持 `CopyStrRef(Clone) + CopyStrRef(Move)` 与 `CopyStrRef(Clone) + StrSliceLen` 零克隆长度融合，同时在 `exec_init_local` 中为非容器布局跳过 `has_active_dynamic_borrows` 检查。
- **统一零-`Value` 线性栈帧 VM（退役旧双轨 `ScalarPlan` / `Value` VM）**：`VmInstance` 内部复用稳定地址 64 KiB 16 字节对齐 slab 栈 `VmStack`，全部纯语言值（12 种整数、f32/f64、bool、char、string、struct/tuple/固定数组、`Option`/`Result`/用户 enum、8 B `VmCallable`、8 B `VmCollection`、内联 `<= 64 B` `VmCursor`、16 B `VmRef` 与 24 B `VmStrRef`/`VmSliceRef`）直接按目标平台偏移存放在调用帧内；静态 `&str` 字面量经 `VmOp::LoadStrLit` 写入 `guard_tagged == 0` 的 24 B `VmStrRef`（零分配、零引用计数复制/析构），借用 `&str`/`&[T]` 通过帧内 8 B `BorrowHeader` 或 `ContainerBorrowLease` 追踪租约并支持零拷贝 `SliceIndex`；所有权/部分 move/异常展开由帧头 `DropFlagWords` 位图驱动。被闭包捕获的局部与模块 `const`/`static` 分别存放于稳定地址的 `CaptureCell` / `ModuleSlot`；仅在未特化原生方法、`CallImport`、动态容器元素投影及公开 `Value` 边界通过 `bridge` 与 `ExternalReference` 零语义漂移桥接，保留完整词法引用生命周期与写回检查。
- **三层静态原生标准库 ABI（`RawNativeFn` / `RawVmContext` / `VmOp::CallNativeRaw`）**：`rils_native` 新增面向线性槽位的底层原生协议（`RawSlot`、`RawLayoutView`、`RawNativeError`、`RawCursorVTable`、`RawVmContext`、`RawNativeFn`），AST 解释器继续使用既有 `NativeCallContext`。`BytecodeModule::link` 查询唯一事实来源 `rils_builtins`，将热路径 `CallNative` 调用点编译为 `VmOp::CallNativeRaw`：
  - **Tier 1**：12 种整数与 `f32`/`f64` 内建方法（`checked_*`/`overflowing_*`/`wrapping_*`/`saturating_*`/`try_from`/位操作/浮点数学）、标量 `Default`/`Clone`、`core::str::str` 全部切片方法（`len`/`is_empty`/`contains`/`starts_with`/`ends_with`/`find`/`rfind`/`trim*`/`strip_*`/`split_once`/`get`/`to_string`/`to_lowercase`/`to_uppercase`/`replace`/`repeat`）、`core::slice::slice` 切片方法（`len`/`is_empty`/`iter`/`contains`/`eq`）与拥有型 `string` 方法（`new`/`from`/`as_str`/`push`/`push_str`/`clear`/`clone`/`eq`/`add`）直接读写线性槽位字节；内置 `core::assert` 与 `format!` 也走快路径。
  - **Tier 2/3**：`Option<T>` / `Result<T, E>` 全部普通方法与高阶回调（`map`/`map_err`/`and_then`/`or_else`/`filter`）通过零-`Value` 可重入调用 `call_fn_raw` / `call_callable_raw` 直接在同一 `VmStack` 上压帧并返回到目标槽位。
  - **线性布局集合与零装箱游标**：`Vec<T>`、`VecDeque<T>`、`BinaryHeap<T>`、`HashMap<K, V>`、`HashSet<T>`、`BTreeMap<K, V>`、`BTreeSet<T>` 统一存储为 8 字节 `VmCollection(Rc<RawCollectionCell>)`，按 `LayoutTable` 元素步长连续存放裸字节（`RawBuf` 连续数组、`RawDequeBuf` 二次幂环形缓冲、`RawHashTable` 稠密条目+开放寻址索引、`RawOrderedTable` 两级 128 元素排序块表），链接期绑定 `HashDispatch`/`EqDispatch`/`OrdDispatch`/`CloneDispatch`（内建类型采用 64→128 位折叠乘法哈希与按长度分段短字节读取，消除二次幂桶低位聚集并保持 `RawHashTable` 稠密插入顺序与 `core::hash::DefaultHasher` 语义不变；同时支持 `StrRef` 零分配哈希与比较，使 `HashMap`/`HashSet`/`BTreeMap`/`BTreeSet` 的 `string` 键可直接用 `&str` 零分配查询与删除）；`Vec` 与 `&[T]` 索引通过 `ContainerBorrowLease` / `VmSliceRef` 强制与 `SequenceBorrowLedger` 一致的结构修改与迭代写保护；`Iter<T>` 与 `*IntoIter` 及 `for` 循环迭代器槽位使用栈内联 `<= 64` 字节 `VmCursor(VmCursorState)`（无 `Box` 堆分配，`StrSplit` 使用单字节快扫与 SSO `VmString` 零分配保存分隔符），零拷贝推进 `str`（`split`/`lines`/`chars`/`bytes`）、`slice`（`SliceBorrow`）与集合迭代，并经 `VmCursorState::Dynamic(Box<Value>)` 无缝兼容用户自定义 `Iterator`/`IntoIterator`。
  - **24 字节小字符串优化（SSO `VmString`）**：VM 内部 `VmLayoutKind::String` 槽位采用与 `std::string::String` 等大等对齐的 24 字节（64 位平台）无自指针联合体 `VmString`（尾字节最高位标记堆/内联态）：`<= 23` 字节的 UTF-8 `string` 直接内联存储于栈帧或容器连续槽位中，零堆分配、零 `free` 析构、单次 24 字节复制克隆，`push`/`push_str` 超过 23 字节时平滑晋升堆缓冲；借用 `&string`/`&str` 期间由 `BorrowHeader` / `ContainerBorrowLease` 锁定原槽地址不移动，未借用时支持普通按位 move；跨边界接收宿主已分配 `String` 时直接零拷贝接管原堆缓冲，返回宿主时零拷贝还原。不改变 `.rilsbc` v9 磁盘格式。

对于 `make().items[i].value`，编译器先求值 `make()`，将结果放入临时局部槽，再依次计算索引并使用现有字段访问指令。读取完成后释放槽内剩余字段。局部变量上的字段访问直接使用原槽，两种路径均使用 v8 已有的指令编码。

根作用域中与标准库重名的用户类型、trait 使用独立的 `crate::Name` 规范身份；
类型表、构造器和 trait 调用保留解析后的身份，加载时不会按 prelude 短名称重新绑定。
这一名称解析调整复用现有类型字符串与索引，不增加 v8 编码字段。

标准库宿主能力中的记录和枚举（例如 `std::io::Error` / `ErrorKind`）也从共享声明
进入类型表，支持编译后的字段读取和模式匹配。verifier 核对完整声明，拒绝字段类型、
顺序或变体被篡改的外部文件。宿主结果与加载后的类型通过经过校验的标准库声明确认身份；
用户类型仍保留原来的声明身份检查。自动生成的 IO 调用桥接继续走 capability import，
不能作为绕过授权的 native import 加载；这项收拢不增加 v8 编码字段。

宿主导入调用在取出寄存器后直接移交拥有型参数帧，格式化参数准备不再先复制整组句柄。
标准库桥接通过声明的 `NativeInput` 消费输入，通过受检借用读取共享参数。底层 Rust
`BytecodeHostHandler` 接收 `Vec<Value>`；现有借用式宿主注册接口在调用期间借用该帧。
这不改变 C ABI、导入签名或 v8 磁盘编码。

泛型 struct/enum 的内联递归在共享静态分析阶段检查，覆盖所有变体、跨文件字段和别名。
类型参数的大小依赖由解析后的字段与标准库 `BuiltinDeclaration.layout` 推导，有限嵌套不会误判，
参数持续增长的非法内联循环也不需要展开实例。解释器入口、编译器、verifier 和宿主直接布局请求
使用同一依赖算法，不增加 v8 字段。verifier 在加载、导出及执行前检查 types 表中的所有声明，
包括未使用类型；拒绝重复名与非法内联循环，并核对标准库类型的种类、泛型参数、字段/变体
和 opaque 属性。标准库私有字段的大小依赖仍来自生成的布局声明，不会被字节码中的公开字段表覆盖。
标准库序列工厂从存储声明登记延迟元素类型；`Vec<Node>`、Map 条目和泛型参数增长的递归类型
按实际需求解析布局。布局域与声明快照仅属于进程内状态，不写入字节码；解释器、VM 和加载后执行
使用同一机制，v8 编码及 C ABI 不变。外部子布局句柄保持域存活，域内依赖不反向强持有域。
sequence 声明现在显式选择原生存储后端；加载后由运行时注册恢复头布局、构造、析构和
投影操作。连续缓冲区、初始化状态、租约、函数指针和 Rust `TypeId` 都不写入字节码。
数组表仍保存元素类型与长度；运行时使用共享元素描述和步长，无需扩展 v8 编码。

数值关联常量按标准库声明生成零参数原生取值符号，编译器使用已有 native import 和调用指令，
不在 HIR 中维护逐类型常量值表；别名和直接类型路径使用相同导入签名。verifier 按现有规则检查符号、
参数与返回类型，不新增磁盘字段或格式版本。含这些导入的新字节码需要支持对应注册的运行时。
当前读取会执行原生调用，尚未做声明驱动的常量折叠。

多层引用的中间访问使用 `FollowReference`：VM 逐层保留引用来源，并将可写性限制为经过的每一层引用都可写；共享路径不能借内部 `&mut` 重新获得写权限。该指令加入未冻结的 v8，格式号不变；已有 `.rilsbc`、`.bytes` 和包含旧字节码的 `.rilslib` 需要从源码重新编译，新文件需要支持该指令的运行时。

HashMap/HashSet 的键操作通过标准库声明的上下文调用 `Hash` 和 `PartialEq`；固定 Hasher 的泛型回调依赖同样从声明收集并实例化。未冻结的 v8 字段编码未因集合迁移再次改变，但旧字节码缺少这些回调实例，必须从源码重新编译。

标准库声明原生上下文的泛型 trait 回调依赖；编译器按调用处的具体实参生成脚本方法实例，trait 表保存各实例的函数索引，VM 按实参类型选择。verifier 校验索引、签名、捕获及重复项。此变更扩展 v8 trait 表编码而不改变版本号，已有 `.rilsbc`、`.bytes` 和包含旧字节码的 `.rilslib` 必须从源码重新编译。

跨文件 trait 默认方法在项目语法单元注册完成后展开，再进入共享分析与 HIR。复制的方法保留 trait 定义模块作为词法环境，并分别获得函数体身份；签名先在定义模块解析，再代入 impl 的 `Self` 与关联类型。编译后使用普通函数和既有调用指令，解释器执行同一准备后的 AST，不增加磁盘格式字段。

struct、enum 和类型别名的尾部默认类型实参由共享前端补齐，并在声明所在模块解析、替换前序参数。
类型标注、显式构造路径和 trait 实例共用补全结果；普通构造表达式仍先接受字段和上下文推断。
具体类型进入现有 HIR、布局与函数实例化流程，不新增指令或 v8 编码字段。

消费式绑定方法的 Copy 能力取决于绑定 receiver，`CallValue` 对独占的非 Copy 绑定参数执行移交，不再先复制参数句柄。enum tuple 变体函数值在 HIR 中生成普通构造函数，复用函数表、间接调用和既有变体构造指令，无需新增磁盘格式标签。

数值运算和整数转换分派从标准库类型族声明生成，解释器与 VM 共用标准库算术实现。通用帧中的 `IntegerBinary` 校验两个动态操作数，并按指令声明的整数类型进入生成分派。`+ - * / %` 与显式 `Add/Sub/Mul/Div/Rem` 方法调用执行同一标准库方法体；原生 UFCS 根据具体 receiver 与 trait 身份解析符号。字符串 `Add` 使用拥有型原生调用，用户类型按具体 trait 实例调用编译方法。`Unary` 的取负和取反统一调用声明的 `Neg/Not`；原生与脚本实现使用既有拥有型调用和 trait 表，结果可以不同于操作数类型。`Not` 支持 bool 的逻辑反值及整数同宽度按位取反，无法满足 trait 的源码在静态检查时报错。整数溢出、除零、浮点行为和既有转换约束保持不变，本次不修改指令或磁盘编码；旧产物应重新编译以应用新的 trait 检查。

链接 `.rilsbc` v9 镜像时，VM 按 `LayoutTable` 与 `FramePlan` 为每个函数统一分配 16 字节对齐线性栈帧，旧版 v8 的 `ScalarPlan` 紧凑标量旁路与基于 `Value` 寄存器的通用帧已彻底退役。12 种整数、`f32`/`f64`、`bool`、`char`、`string`、inline `Record`/`Tuple`/`[T; N]`/`Option`/`Result`/enum、`VmCallable` 与 16 字节 `VmRef` 在同一帧内直接按预计算字节偏移读写；数值指令与普通结构/枚举/引用/调用指令在同一扁平 `VmOp` 分派循环内执行，每条原指令仍严格计步并保留原源码范围。

标准库热路径原生调用在链接期通过 `VmOp::CallNativeRaw` 与 `VmCollection` / `VmCursor` 直接在原始线性槽位上执行（不写入磁盘，旧版字节码格式 v9 编码不变）；未特化的原生方法、宿主 `CallImport` 与公开 `Value` 入口在边界处通过 `bridge`（含缓存构造器、`VmCollection`/`VmCursor` 双向编解码与 `ExternalReference`）与线性槽位互转。执行计划与 `VmOp` 流仅缓存在内存中的 `LinkedBytecode` 内，不写入磁盘。

比较表达式按两侧具体类型记录 `PartialEq<Rhs>` / `PartialOrd<Rhs>` 实例。泛型 impl 的参数既可来自 receiver，也可来自 trait 实参；编译器按实际用到的完整实例生成动态方法表，保留默认方法及覆盖方法。父 trait 的泛型参数在共享前端中替换，VM 不另维护父约束目录。数值比较保留类型化快速路径；本轮不改变指令、v8 编码或版本号。

函数值、闭包、绑定方法和构造器共用 Dynamic callable 叶子；句柄持有具体 CallTarget，通过其签名与捕获值遍历提供类型和引用来源信息，不再保留按函数种类划分的 Value/Callable 枚举。VM 的直接调用指令和调用帧结构保持不变，间接调用从原生句柄取得 BytecodeFunctionValue，并保留参数与返回签名、已绑定 receiver 的类型替换及捕获环境的词法泛型绑定；函数从 Option/Result/tuple/Vec 取出后保留具体上下文签名、捕获槽位和词法类型绑定。声明表、模块解析和运行时值槽位已分离：七种类型/模块声明使用 Declaration，名称解析返回 Binding，只有实际值进入 StorageSlot；构造器和关联函数解析完成后才生成 callable。Value 仅保留 Native/Dynamic/HostObject 三种物理存储，不改变字节码编码。

独立引用与容器内引用已统一为保存 Rc 引用租约的 Dynamic 原生叶子，删除 `Value::Reference`。VM 的引用指令、投影、借用模式和解释器共用句柄访问；借用模式先识别引用来源，再决定投影或拥有型移出，不能仅按 Dynamic 存储分类判断所有权。引用 Copy 沿布局复制租约，保留原对象与词法来源；C ABI 和指令编码不变。

拥有型和借用型迭代器通过 Native 的 `Iterator::next` 注册推进；VM 脚本迭代器保存原生执行负载，由 IteratorNext 进入脚本调用帧。三种旧 Value 迭代器分支已删除，原生元素流保留完整输出布局及声明，引用来源通过 Native 子值注册传播；不改变指令编码。Iterator 默认方法体中的空 Vec 初始化类型由后续使用回传；声明及通用原生迭代器统一使用 `Iter<T>`，VM 从回调的完整签名推导泛型类型。迁移期间生成的、仍携带旧 `OwnedIterator<T>` 类型名的字节码应从源码重新编译。

HashMap/BTreeMap、HashSet/BTreeSet、VecDeque/BinaryHeap 已全部使用原生布局；旧集合存储、HashKey/KeyIdentity、FieldSlot、旧 Map/Set 借用迭代器及兼容转发已删除。Map 返回的 Option、克隆查询迭代器、集合字段移出和集合运算保留原生声明上下文，解释器和 VM 共用此路径。`for` 循环体通过块清理释放局部引用，循环后可以移动原集合。此次切换不改变 v8 指令编码。

整数方法的 tuple、Option、Result 输出在共享执行层直接构造原生布局；VM 与解释器均调用
标准库定义生成的整数桥接，保留完整结果类型和 Copy 策略，不在 VM 中单独重建旧组合值。
该迁移不改变 v8 指令编码或宿主 ABI。

tuple、数组和重复数组构造指令 `BuildTuple` / `BuildArray` / `BuildRepeatArray` 现携带完整
类型见证，经 HIR/MIR 传递并在 VM 中替换泛型绑定，直接移入原生布局。verifier 检查类型形状、
完整性、寄存器以及 tuple/数组列表长度，运行时验证子值布局。空数组保留元素类型与 Copy 策略。
实验性 v8 的这三类操作数编码已改变，旧 `.rilsbc` / `.bytes` / `.rilslib` 内字节码须重新编译，
格式号仍为 8。默认值复用相同构造路径。

Rils 的执行后端分为两条路径：树遍历解释器负责快速验证完整语言语义；字节码后端把已经稳定的
语义逐步固化为更紧凑、可验证、可重复执行的表示。两条路径在迁移期间并存，并用相同源码的结果
对照测试防止语义漂移。

## 当前实现

- **可复用链接与执行实例（`LinkedBytecode` / `VmInstance` / `FunctionHandle` / `TypedFn`）**：`BytecodeModule::link(&host)` 在一次调用内完成校验、宿主导入解析与类型/Copy 策略链接，产出可廉价克隆共享的 `LinkedBytecode`；`linked.instantiate()` / `instantiate_with_limits(...)` 创建各自隔离模块 `static`/`const` 槽位的可复用 `VmInstance`，在多次 `execute` / `call` / `call_handle` / `call_dynamic` / `TypedFn::call` / `construct_default` / `call_trait_method` 之间复用帧栈容量与布局/构造器缓存，不再逐次重跑 `verify` 与 `link`。`TypedFn<Args, Ret>` 在查找期校验签名并缓存目标平台 `LayoutId`，调用期直接读写线性帧槽位；`BytecodeHost` 内部按 `HostBindingKind::TypedRaw | DynamicValue` 分流，`register_typed`、`register_typed_fallible` 与 `register_raw_host_function` 跳过 `Vec<Value>` 装箱并支持通过 `RawVmContext::call_fn_reentrant` 在同一栈上重入脚本函数。`FunctionHandle` / `TypedFn` 均校验模块身份，避免跨模块误用；运行时错误后自动清理未完成帧并保持实例可继续使用。
- **三层增量字节码编译（`IncrementalCompiler` / `compile_file_cached` / `compile_library_cached` / `--cache-dir`）**：不改变 `.rilsbc` v9 磁盘格式与 verifier 流程，将热重编与冷构建解耦为三层缓存：
  - **Tier 1 完整产物缓存（内存 + 磁盘）**：解析前对项目全部输入（`rils.toml`、`.rilshm`、prelude、依赖 prelude、全部源码模块或兼容 `mod xxx;` 树）与 `HostContract` 哈希、格式/语言/ABI 版本计算 128 位内容指纹；未变更时直接从内存或 `<cache_dir>/artifacts/<hash>.rilsbc|.rilslib` 命中，加载时强制走完整 `from_bytes` verifier，损坏文件自动忽略并静默重编；磁盘写入采用临时文件原子重命名。
  - **单次前端分析与依赖感知 `ModuleCache`**：在 `ProjectSources` 首次分析前幂等挂载标准库字节码 `impl`（无 trait 默认方法展开时完全免除第二遍全项目前端分析），`ProjectSources::analyze_project` 接入 `CompilationSession::analyze_project_cached`，并将 `ModuleCache` 扩展为同时支持 `impl` 方法体/内联 `mod` 豁免以及基于模块导入/路径依赖图的细粒度失效（新增函数、修改签名或位置偏移时仅重分析变更模块及其传递引用方，无关兄弟模块与导出表条目保持命中）；`sync_file_modules` 跳过未修改文件的重解析。
  - **Tier 2 可重定位逐函数 MIR 缓存与 `.rilsmir` 磁盘持久化（`FunctionUnitCache`）**：在 `rils_compiler` 中按逐函数键（全局 trait/impl 头哈希、单文件作用域哈希、规范函数名、函数签名、源码位置与归一化函数体 AST）缓存非泛型 `MirFunction` 及归属局部闭包，并记录逐单元依赖签名与重定位表（直接被调函数、引用类型、`const`/`static` 模块槽位、源码 `SourceId`、泛型模板实例化、原生/宿主导入需求与副作用）。即使新增/删除函数、修改某模块签名或结构体字段，未受影响的模块与 `[dependencies]` 依赖包仍可直接复用并重定位 `FunctionId`/`TypeId`/`module_slot`/`SourceId`（泛型模板始终按需重单态化）。启用 `--cache-dir` 时，缓存通过显式版本化、带 CRC32 校验与严格边界检查的二进制格式持久化至 `<cache_dir>/mir_units/<hash>.rilsmir`，支持冷启动进程复用并在损坏时静默回退重编。
  - **CLI 与写保护（Write-if-Changed）**：`rils compile` 与 `rils library compile` 新增 `--cache-dir <DIR>`；命中且目标文件字节未变时跳过覆盖写入（保留目标文件 mtime，避免 Unity `AssetPostprocessor` 无效重导）。
- **同 VM 可重入原生与 trait 回调**：原生回调（如 `Option::map`、`Iterator` 适配器）与上下文 trait 回调（`Hash`/`PartialEq`/`Ord`/`Display`/`Debug` 等）直接在同一 `VirtualMachine` 的帧栈上压帧执行并共享统一的 `max_steps` / `max_call_depth` 预算，不再每次回调新建嵌套 `VirtualMachine` 或为内部 trait 回调包装临时 `BytecodeFunctionValue`。

Option/Result 的普通方法使用共享的签名生成桥接：`CallNative` 将拥有型参数交给原生转换，再调用标准库方法体。返回 sum 直接保留原生布局及声明；`take/replace` 通过同一可变视图访问局部、字段和集合元素，保留借用记录并拒绝替换有存活子引用的父值。VM 不另写方法分派或失败分支，方法错误保留调用源码范围；全局 `unwrap/unwrap_or` 由声明解析成同一 `CallNative`，旧字节码需重新编译；IO/FS 原生结果保留两侧类型及构造处的声明。指令及 v8 编码不变。

`BuildResultOk` / `BuildResultErr` 在 HIR、MIR 和磁盘编码中携带完整 `Result<T, E>` 类型，VM 替换帧泛型绑定后直接消费负载并分配原生布局。verifier 校验两个寄存器、Result 类型形状及所有子类型见证；实际执行必须能解析两侧布局。前端推断出的函数返回类型也进入字节码函数声明，供 `?` 在错误传播时使用。操作码 32/33 在目标和源寄存器后新增受限 `Type` 编码；格式号仍为未冻结的 v8，旧字节码和包含它的 `.bytes` / `.rilslib` 需重新编译。

`BuildOptionNone` 和 `BuildOptionSome` 在 HIR、MIR 与磁盘编码中携带必选元素 `Type`，VM 先替换调用帧泛型绑定，再经共享构造器直接生成原生 Option。构造失败保留明确错误，不回退到旧值；verifier 递归拒绝推导占位类型并校验寄存器。操作码 30 在目标寄存器后直接编码元素类型，删除旧可选类型标志；操作码 31 在目标和源寄存器后增加元素类型。`ApplyStorage` 同样先替换帧绑定。格式号保持未冻结的 v8，旧字节码及包含它的 `.bytes` / `.rilslib` 应从源码重新编译。

`TryResult`、拥有型 sum 模式和格式化结果检查使用共享的原生 sum 操作，旧 Option/Result 包装变体已删除。VM 常量、算术与比较结果中的标量也统一使用原生存储，包含 bool 和 unit；这次执行层表示切换不改变 v8 编码。Err 在当前帧完整返回类型的上下文中转移，成功分支类型可与源 Result 不同；拥有型模式先沿原负载投影匹配，再移动绑定，借用模式保留来源。嵌套字段解码继续保留原生 sum 和用户声明信息。标签查询由标准库过程宏桥接，VM 不另写方法语义；本次不改变指令或 v8 编码。

旧 `Value::Tuple` / `Value::Array` / `Value::Vec` 和 `IndexedStorage` 已删除，索引、字段移动、赋值、词法引用与迭代直接使用原生布局和借用记录。空集合 `CallNative` 的返回类型保留完整见证，包括引用、函数值和声明中的泛型参数；VM 在分配前替换调用帧类型绑定，布局失败直接报错。解释器在已解析的原生调用入口使用同样的完整类型，不再仅在 let 初始化处特殊构造。此次删除旧存储不改变 v8 指令编码。

struct 和 enum 的字段表达式按源码顺序求值。编译器随后将已求值的寄存器按声明顺序排列，生成统一的 `Construct` 指令（操作码 51）。指令依次编码目标寄存器、类型表索引、泛型实参、可选变体索引和字段寄存器列表。verifier 检查声明类别、泛型实参、变体索引、字段数量与寄存器边界。VM 用当前帧的泛型绑定确定实例，并按类型索引、具体实参和变体缓存布局。解释器从有名字段进入同一构造器。此前使用操作码 23、24、25 的实验性 v8 产物需要从源码重新编译，包括嵌入字节码的 `.bytes` 与 `.rilslib`。

共享执行层已增加原生用户实例的拥有型 place 与部分 move 检查，字段布局和声明上下文可独立于负载保留。移出字段不获取引用租约；字段恢复复用原布局，失败保留目标；Copy 实例复制 bytes，但借用同一实例时保持稳定的共享所有者。解释器与 VM 的普通 struct 独立存储、字段 place、方法 receiver 和 record 模式已接入同一布局；借用模式直接投影原字段，拥有型模式在整个分支匹配成功后移出绑定字段。独立 enum 的 unit/tuple/record 变体、泛型实例、receiver、Debug 和哈希键也已接入原生布局；借用模式沿活动变体路径绑定原字段，分支失败不移动负载。VM 在 match 分支结束后释放模式局部绑定和未返回的 scrutinee 引用，break/continue 在跳转前执行退出作用域的清理；被丢弃的表达式结果也释放引用，返回引用保留自身的来源 guard。原生 Option/Result 的借用模式也直接投影活动负载及嵌套字段，保留原对象和词法来源，不要求 Clone；子引用存活时禁止替换父容器。小型 Copy 容器仅在需要持久子投影时转移到共享所有者。普通 struct/enum 构造已直接写入原生布局；旧 Value::Struct/Value::Enum 及实例兼容路径已删除，模式绑定不再重建旧 Option/Result；sum 的借用投影保留原生布局与完整泛型类型，Display/Debug 递归读取原生视图并调用标准库登记的借用格式化操作。相等比较和 Vec::contains 也通过共享执行层读取借用视图，不重建 Option/Result、Vec 或用户字段快照；数值比较由标准库自动收集的注册执行，已移出字段或缺少注册通过源码范围报错。哈希集合查询通过声明的 Hash 和 PartialEq 回调工作，BinaryHeap 按声明调用 Ord；完整键类型与用户类型 Eq + Hash 检查贯通解释器、VM 和加载后的字节码。Map/Set 引用直接使用原生路径与序列租约；原生插入使用严格拥有型转换，避免共享非 Copy 负载的隐式 Clone。借用迭代器的 next 结果和 Map 引用 tuple 直接构造原生布局；引用类型判断与匹配直接读取借用视图，Some/None 保留完整类型与来源租约，缺失类型在推进游标前报错。独立原生 tuple/array 与记录一样保留稳定存储所有者，VM 的字段索引投影复用原生所有权 place，避免操作内联副本；Copy 显式创建独立字段存储。原生 tuple 在解包、序列取出及字段移出后保留原生布局与声明，解释器和 VM 复用原生字段 place，不重建旧字段槽位；Copy 独立所有者、非 Copy 字段 move/恢复及引用来源保持不变。原生数组解码也保留布局；两种后端索引均拒绝非 Copy 元素移出并检查越界，引用、借用迭代及 Vec 转换保持完整类型和来源。消费式数组迭代先拆出原生元素存储，再按需产出元素，提前结束析构剩余负载；空数组保留声明依赖与元素 Copy 策略。旧 tuple/数组构造及全部旧集合存储已删除，其他显式拥有型读取接口仍在迁移。操作表只在进程内注册。未冻结的 v8 类型表现以标签 2 保留 opaque struct 声明属性，标签 0 继续表示普通 struct；避免加载后把标准库原生类型解释为零字段用户记录。格式号仍为 8，已有 v8 文件需从源码重新编译。

HIR 为需要组合布局的拥有型构造及 if/match/block 结果保存前端推导的类型；MIR 生成通用 `ApplyStorage`，VM 复用 `TypedStorageContext` 对寄存器中的拥有型值应用声明。指令不含标准库方法分发规则，标量直接调用不增加转换。未冻结的 v8 新增操作码 47，编码源/目标寄存器和现有 `Type`；verifier 检查两端寄存器与类型数据。新产物需由支持该指令的运行时加载，格式号继续为 v8。

VM 的局部槽位在初始化原生 Option/Result 时保留具体类型和操作表；`StoreLocal` 及引用写回复用目标声明，移出负载不会清除局部槽位的声明见证。原生字段及元组/数组元素的槽位同样独立保留声明见证，移出后重新赋值与引用写回复用共享的消费式转换。整体元组/数组槽位保存不含旧负载的递归声明，整个值 move 后也能对重新赋入的子值应用原操作表；共享或仍有元素引用的输入在转换前被拒绝，失败保留目标原值。此迁移不改变指令或 v8 编码。

前端为已确定的具名字段表达式记录所属声明和字段序号。解释器按此序号投影，编译器将声明身份映射到模块类型表，生成 `RecordField`。例如 `Entry<u8>.value` 与 `Entry<u64>.value` 可以共用声明序号，各自实例的布局决定实际字节偏移。运行时才绑定的具名投影在访问点缓存具体布局的查找结果，布局释放后缓存也允许回收。

`match` 对 struct 和 enum 变体的具名解构同样按声明寻址。模式标签 10 保存模块类型索引、可选的变体索引，以及按模式书写顺序排列的字段索引和子模式。verifier 递归检查记录种类、变体形状、字段范围和完整性，拒绝重复槽号。执行时先比较活动变体并检查所有子模式，命中后才移动拥有型字段或从原引用投影绑定。含绑定的分支使用指令 52，一次完成探测和绑定，运行这类新镜像需要同步升级运行时。完整与裁剪镜像共用这些操作数。旧实验性 v8 的具名模式标签 8 需要从源码重编译。

原生 record/tuple/array/Vec 的嵌套 place 投影保留原对象、布局路径和词法引用守卫。VM 加载后的执行仍校验类型身份、字段索引及声明名称。借用投影直接沿原布局寻址，Copy 读取同时检查物理布局与 Rils Copy 规则。替换父字段时检查后代引用；独占可变借用与 NLL 提前释放由共享前端与同步 `DropLocal` 共同保证。

独立引用值和组合字段都按完整的 `&T` 或 `&mut T` 取得句柄布局。执行线程最多缓存 32 种最近使用的引用布局。
每个引用都保有自己的目标和租约，宿主元数据随原有者传递。布局被缓存淘汰后，已有引用继续有效。

组合布局现可包含执行层登记的引用与函数句柄。VM 函数叶子保留函数索引、捕获槽位和绑定参数，
消费后恢复同一通用调用目标；Copy 操作保留受管理句柄的所有者，普通 Copy 字节保留快速路径。
引用来源检查直接遍历存活的原生叶子，不解码整个容器。宿主叶子布局可由宿主声明的 Copy 策略登记，
`BytecodeHost::register_host_contract()` 从共享契约登记类型，C API 冻结时自动调用；
VM 在启动时与模块声明合并，参数、返回、原生构造、嵌套回调与格式化使用同一上下文。
Host enum 的声明包含 raw flags 分支，完整宿主类型路径贯通导入别名与局部存储。
这些进程内布局及操作表不进入磁盘格式，v8 编码未变；旧 flags 字节码应从源码重新编译。

HIR 的局部初始化保存显式标注或前端推导的类型，经现有 `InitLocal` 可选类型字段传入 VM。VM 的类型化初始化、参数和返回边界复用共享存储上下文，递归提升元组/数组元素中的具体 Option/Result 布局。数组构造使用共享的递归类型合并规则，允许 Ok/Err 或 Some/None 分支补齐同一元素类型；不改变 v8 编码。

类型声明在进入 HIR 前由共享前端解析定义模块、导入和透明别名；struct/enum 字段及函数签名保存解析后的具体类型路径，`None` 的子类型也保留推断结果中的声明身份。多文件编译复用整项目声明解析器，v8 类型编码复用现有 `Type` 编解码，无新增字段或指令。解释器也使用同一声明解析器和完整模块类型路径；共享的弱声明句柄表收集未导入的模块类型及私有字段布局，并按规范路径消除导入别名的重复项。内部布局解析不授予源码访问权限，显式类型路径仍检查可见性。

用户 struct/enum 的 Copy 能力由显式 trait impl 决定，经 HIR/MIR 保存在现有 trait implementation 表中；
VM 根据该表安装 Copy 标记，加载验证递归检查全部字段和所有 enum 变体；外部命名类型在启动 VM 前根据实际宿主声明验证，
原生布局再次检查具体子布局，避免未激活的宿主负载绕过非 Copy 策略。
不会仅按物理字段可复制就推断用户类型为 Copy。此调整保持未冻结的 v8 编码版本，旧产物需重新编译。

第一阶段已经贯通以下流水线：

```text
source -> lexer/parser -> static analysis -> HIR -> MIR -> bytecode -> verifier -> VM
```

当前 crate 边界中，`rils_frontend` 负责解析和静态分析，`rils_compiler` 负责 HIR/MIR lowering；
`rils_bytecode` 消费 MIR 并完成字节码编码、磁盘格式、验证、VM 和 bytecode host，与
`rils_runtime` 并列依赖 `rils_execution`、`rils_value`、`rils_stdlib`、`rils_driver` 与
`rils_project`；根 `rils` 仅作公共转发。磁盘类型表仍使用可独立验证和
链接的静态描述，加载后才构造运行时 `StructType`/`EnumType`。

- HIR 完成词法作用域名称解析，把局部变量转换为稳定槽位，并保留源码范围。
- MIR 使用寄存器和基本块显式表示值流与控制流。块尾、分支和 `break` 可直接写入调用方需要的结果寄存器。单独执行的赋值省略 `()`，用作实参或返回值的 `()` 会写入目标寄存器。分号在语句结束处丢弃临时值。若循环通过 `break` 产生拥有值，语句列表会持有它直到下一条语句完成求值，期间仍可观察到相应的 `Rc` 强引用。
- 编码器把基本块展平为指令流，并解析跳转目标。
- 验证器在执行前检查常量、局部槽位、寄存器和跳转目标。
- VM 每次执行创建独立的寄存器、局部槽位和显式调用帧，因此同一模块可以安全地重复执行。
- `execute_with_limit` 保留只配置指令步数的便捷入口；`execute_with_limits` 和
  `execute_with_host_and_limits` 使用共享 `ExecutionLimits` 同时配置指令步数与调用深度。
- 调用栈默认限制为 1024 帧。字节码 VM 使用显式帧；AST 解释器按需增长独立栈段。两者都会在
  超限时返回带源码位置的错误，而不是继续递归直到宿主线程栈溢出。
- 模块导入按稳定名称、签名、宿主 ABI 版本和 capability 链接；校验在 VM 启动前完成。

当前支持常量、局部 `let`/`let mut`、局部赋值、基础一元/二元运算、短路逻辑、块表达式、
`if`、`while`、`loop`、`break value`、`continue`、函数、参数、直接命名调用、递归、函数值、
间接调用、嵌套函数、词法闭包和 `return`。迭代控制流支持 Range、拥有型数组、`Vec`、`HashMap`、
`HashSet` 及脚本自定义 `Iterator` / `IntoIterator` 的 `for`，包括 `break value` 与 `continue`。
`BinaryHeap<T>` 的构造、插入、弹出、堆顶克隆和清空通过标准库声明生成的原生导入符号调用共享运行时。
类型化局部绑定中的 `VecDeque<T>` 和 `BinaryHeap<T>` 使用动态原生序列负载；`InitLocal` 指令新增可选声明类型，让 VM 在初始化时取得具体元素布局。未冻结的 v8 编码因此改变，旧 `.rilsbc` 文件需从源码重新编译，格式号仍为 v8。
同一类型信息还用于补齐 `Result<T, E>` 局部值未出现分支的类型见证，使其能继续嵌入 `Option<Result<T, E>>` 的动态布局。
`Option<T>`、`Result<T, E>` 和可能需要布局见证的命名类型参数，会在 HIR/MIR 降低时生成函数入口的 `TakeLocal`/`InitLocal`，直接使用已有指令完成参数负载转换；执行时可从实参推断其中的具体泛型实参，标量参数不增加这些指令。VM 构造 tuple enum 字段时也使用声明类型与推断出的泛型实参组合布局。此变化不新增 v8 操作码或字段。

functions 表保存与参数数量一致的可选类型表及可选返回类型。HIR 保留解析后的用户类型路径；VM 从实参推断返回声明中的泛型参数，在普通返回和 `?` 提前返回时按具体声明组合原生负载。参数类型表受局部槽位数量上限约束，verifier 校验表长及递归类型中的 SourceId。`?`、拥有型 `match` 和用户迭代器消费原生分支，不要求用户负载实现 Clone。此调整改变尚未冻结的 v8 functions 编码；旧 `.rilsbc` 需重新编译，格式号不递增。

函数记录在 `capture_count` 与源码范围之间保存一个调用能力字节，以及与参数数量相同的能力要求表（u32 长度、每项一个字节）。固定标签为 `0=无要求`、`1=FnOnce`、`2=FnMut`、`3=Fn`；函数自身不能使用 0。读取器拒绝未知标签和超长表，verifier 拒绝表长不符或非函数参数上的能力要求。函数签名仍只描述参数与返回值；共享前端提供捕获能力，VM 在直接、间接与原生回调入口校验参数能力，消费式函数值的别名共用一次调用状态。此调整继续使用未冻结的 v8，旧文件需重新编译。
`BTreeMap<K, V>` 同样经标准库原生导入符号执行；`for` 的有序迭代复用现有拥有型迭代器值。
`BTreeSet<T>` 的集合运算和升序迭代也沿用标准库原生导入符号与同一迭代器表示。
复合值已覆盖 tuple、数组、重复数组、Range、Option 和 Result，以及局部 tuple/数组的索引读取
与写入、tuple 数字字段读写。函数内的 `?` 会在 VM 调用帧上直接传播 Err。局部和参数读取沿用
Rils 的显式所有权语义：Copy 值复制，其他值 move；索引不能移出非 Copy 元素，拥有型数组迭代可消费这些元素。
`match` 已支持字面量、通配、变量绑定，以及 struct/enum 模式编码。
单元变体使用标签 11，元组变体使用标签 12。两者只保存类型表索引与声明中的变体序号。元组模式还保存子模式数量与子模式，零字段元组变体和单元变体有独立编码。
加载器从标准库声明恢复 `Option` 和 `Result` 的原生负载投影。verifier 递归核对枚举类型、变体序号、形状、元组长度和绑定槽位。宿主枚举使用声明序号，整数判别值可以不连续。flags 类型的未命名位组合由兜底分支处理，穷尽检查会提示缺少的 `_`。
旧实验性模式标签 3–9 已停用。含这些标签的 `.rilsbc`、`.bytes` 和 `.rilslib` 需要从源码重新生成，并与支持新编码的运行时配套使用。格式号仍为 v8。
类型别名在静态阶段展开。泛型自由函数和模块函数在 HIR 降低时按调用处具体类型实例化，缓存键由函数身份与有序类型实参组成；先登记实例再降低方法体以支持递归。未使用的模板不进入函数表，输出前统一重排函数索引，包括函数值、闭包、trait 和迭代入口。无法推断类型或实例化持续膨胀时返回带源码位置的 CompileError；此机制复用现有字节码格式与 verifier。

标准库泛型别名的关联直接调用复用共享的 owner 解析：省略的参数从结果上下文或调用实参推断，
别名中的固定参数保持不变。多层别名、导入及显式类型参数使用同一原生直接调用路径，
链式方法调用保留具体返回类型，不增加磁盘格式字段。声明具有原生入口的关联方法也可以保存为函数值，
例如 `let query = Scores::<i32>::get_cloned`。HIR 按原生符号和具体函数签名缓存普通函数，
函数体使用 `CallNative`，结果沿用原生构造的类型见证和存储转换；共享、可变和消费式 receiver
作为显式首参数传入。调用方使用现有 `CallValue`，回调、泛型实例和加载后的字节码复用相同路径。
无法确定完整签名时在原方法路径报告 CompileError。原生直接调用、verifier 和磁盘格式保持不变。

原生自由函数同样支持具体泛型实例与导入别名。它们生成普通 HIR 包装函数，参数能力要求从标准库声明复制到已有的函数能力表；原生调用入口再次检查实际值，不能通过函数别名或缺少包装表项绕过要求。

带 capability 的标准库与宿主函数值也生成普通包装函数，但函数体使用 `CallImport`，
保留规范导入名、声明签名和 capability。包装按导入身份与具体函数签名缓存；可变参数
导入的包装签名固定，导入表仍保存原声明签名。宿主重载按完整上下文签名选择唯一候选，
别名不会改变导入身份。同一导入的多个包装共用原有链接检查，缺少授权、绑定签名或
capability 不匹配时均拒绝执行。间接调用、函数表、verifier 和 v8 编码沿用现有格式。

`pub use` 重导出的标准库与宿主函数由共享导出表保留原始外部身份，跨文件、模块别名和
通配导出在进入 HIR 前完成解析。源码位置单独保存，缺少声明源码时不生成空 Span。
最终字节码只使用规范导入名与原 capability，不把中间别名写成新的宿主接口。

用户方法的调用目标按共享前端解析后的完整 owner 与 trait 身份匹配，不进行短名称后缀匹配。
导入别名、绑定方法及跨文件方法函数值保留同一身份；VM 仍严格检查字段所属类型，错误报告预期与实际类型。
源码类型按定义作用域解析；类型检查结果和替换后的泛型实参通过规范类型入口归约，不在使用处重新
绑定名称。HIR 的存储见证、原生调用结果和函数签名与解释器使用相同身份规则，避免同模块用户声明
遮蔽已经选定的标准库构造器；保留现有类型显示名称、verifier 与磁盘格式。
`Option` / `Result` 的 AST 类型路径也经过共享声明解析：只有解析为标准库声明后才产生
内建 sum 类型，模块内同名用户 enum 继续使用普通名义类型和构造指令。

条件 trait impl 的约束在共享声明查询中求解，trait 身份包含类型实参。实例化与关联类型解析检查同一组条件；不满足条件的 owner 不登记动态方法入口。求解带查询缓存、重复义务检测和深度限制，不新增字节码字段。用户 blanket impl 和特化尚未接入。

具体 receiver 的同名成员在共享前端先过滤不满足条件的实现，再确定签名和 `DefId`，因此保留普通直接调用路径。类型别名、显式 owner 实参和解释器绑定使用同样的选择条件；多个满足条件的 trait 不会按声明顺序任选。具体关联类型投影无法唯一解析时报告诊断，不回退到未检查条件的名义类型表。

泛型函数、方法和类型别名中的 `T::Item` 在替换具体类型前，先通过声明的 bound（包括父 trait）绑定所属 trait。实例化沿用这一身份，参数、返回类型和局部标注共用解析规则；缺少 bound 或存在多个同名声明时，在共享分析阶段报告源码诊断，即使函数未被实例化也会检查。显式类型实参建立后再次归约参数投影，不改变实例缓存、直接调用或字节码编码。

父 trait 方法与关联函数由共享声明查询返回实际声明者；菱形继承按 trait 身份去重，实例化后仍使用该父 trait 的普通直接调用。解释器使用相同候选选择，保留借用 receiver、默认方法与泛型函数值的语义。不同声明的同名候选在共享分析中报歧义，未调用的泛型函数也不能绕过检查。显式嵌套投影在内层具体化后继续归约，未归约内层的错误递归向外报告。以上变化复用现有字节码格式。

impl 契约与重复实现检查也复用声明解析器，导入别名、重导出和不同模块的同名 trait 按规范路径及项目 `DefId` 区分。签名分别在 trait 与 impl 的定义模块解析后比较；项目验证结果由完整项目的检查生成，不能继承单个模块中尚未发现冲突的验证标记。缺失方法的源码范围使用 impl，不借用 trait 声明文件的位置。

条件 Copy 同样按具体类型实例化，复用 trait 表的完整目标名（例如 `Holder<i32>`），不将能力授予整个泛型声明。
编译器收集字段和未活动 enum 变体所需的嵌套实例；verifier 检查目标类型、参数数量与全部字段，
限制目标类型文本的长度和递归语法，再由 VM 按已验证实例设置布局策略。旧的无条件泛型标记仍需在没有额外假设时通过字段检查。
解释器布局通过共享声明查询判断同一能力；两条路径均不依赖名义类型上的可变 Copy 标志来授予条件能力。
普通及泛型函数体的共享所有权诊断在解释执行前都会检查，包含默认方法调用链和绑定方法值的引用来源。
源码字符串与无 manifest 文件入口均在执行语句前拒绝这类错误；项目入口继续使用完整项目诊断。
指令、v8 编码及 C ABI 不变。

VM 局部槽位已经改为带可变性、移动状态和活动引用计数的共享存储。字节码支持局部变量与数组
元素的 `&T`/`&mut T`、引用参数、Copy 值解引用读取和 `*reference = value`，并在词法块退出时
发出显式局部清理指令，避免不可见引用继续占用所有者。

模块内的 struct/enum 定义会进入独立类型表。当前支持 struct record、enum unit/tuple/record variant
构造，局部 struct 字段的 move/Copy 读取、写入和借用，以及 struct/enum 的 record、tuple 和
unit 模式解构。构造指令保留完整实例类型，调用帧与闭包保留从实参推断的泛型绑定，字段布局按具体类型递归解析。
宿主 enum 的完整契约身份在进程内链接：VM 校验类型表中的变体名称、顺序与负载类型后，
使用已安装 Manifest 的整数宽度、discriminant 和 flags 信息。该元数据不直接序列化为 Rust 内存布局。
已解析的 struct 字段 place 保存类型表索引和声明顺序的字段索引。verifier 检查这两级索引。VM 首次绑定声明和具体布局时核对名义类型与字段顺序，交替访问仍存活的泛型布局可复用各自的校验结果。符号字段投影按指令位置和具体布局缓存字段序号。活动分支、部分 move、边界和引用租约在实际访问时检查。

impl 方法会登记为带 receiver 元数据的模块函数。关联函数、struct/enum 成员方法、trait impl 和
`<Type as Trait>::method(...)` UFCS 均进入普通调用帧；`self`/`mut self` 执行 move，`&self`/
`&mut self` 自动创建相应引用。泛型 impl 方法与自由函数共用编译期实例缓存，分别推导 owner 与方法的类型参数；实例签名和函数体解析关联类型投影。泛型 trait 与迭代入口按实际用到的具体类型登记，字节码中的目标名称包含完整类型实参。方法自身仍有未绑定参数时，只能通过具体调用生成实例，不能作为单一动态 trait 入口。

标准库默认方法通过共享 trait 声明查询安装，以实际 receiver 类型实例化，并从声明解析关联类型；调用保留 trait 身份，显式原生入口和覆盖方法优先。方法语法、trait 路径及 UFCS 共用普通函数实例化与调用指令，不增加磁盘格式字段。Range、原生 Iter 和用户迭代器分别解析 `Iterator::Item`；适配器仍按标准库当前算法预先收集结果。

本地 trait 对内建类型、结构类型及引用的实现也走上述函数调用路径。方法体按共享声明身份查找，
完整 Self 区分 `Vec<i32>` 与 `Vec<bool>` 等实例；不依赖值存储类别或仅含构造器名称的表。
此扩展复用现有类型签名、trait 表与 v8 编码。

内联模块中的函数和用户类型会扁平化为稳定的 `module::symbol` 链接名，多段路径调用、嵌套模块、
模块限定的 struct/enum 构造和 `use path [as alias]` 已进入字节码后端。模块函数解析未限定名称时
优先查找自身命名空间，因此不同模块的同名私有辅助函数不会错误互链。模块声明和导入本身不生成
运行时指令。模块内 impl、关联函数、成员调用和模块内 UFCS 使用同一限定符号表。项目模式下
`compile_file` 按 `rils.toml` 的 `src` 建立完整模块目录，归一化 `crate/self/super` 路径，
并执行所选 script 的隐式入口或 lib 的零参数 `fn main()`。无项目文件时保留 `name.rils` / `name/mod.rils` 规则。
跨模块 struct/enum 模式在前端解析到原始声明，HIR 写入对应的模块类型索引。不同模块中的同名类型各有独立索引，导入别名和重导出共享原声明的索引。

函数值由函数表索引和捕获槽位组成。HIR 提升嵌套函数并形成显式捕获列表，MIR/字节码分别使用
创建闭包和按值调用指令；捕获槽位与外层 frame 共享，因此可变捕获在多次调用间保持状态，返回
闭包后仍然有效。验证器检查函数索引、捕获布局和寄存器，间接调用在执行时检查 arity。引用不能
进入闭包环境。共享所有权检查按局部函数声明记录被保留的作用域，不再把所有函数类型绑定视为
捕获当前作用域；原生或用户函数值、函数参数和其他作用域返回的闭包不会阻止本地引用绑定。
解释器采用同样的作用域标记，涵盖被保留的父作用域；前端按控制流分支合并可能的捕获。
局部声明的函数即使移入容器也不解除引用限制；此标记不进入字节码格式。
无须函数值的具名调用仍保留直接调用指令。任意返回函数值的表达式都可直接作为
callee；UFCS 方法可作为未绑定函数值，Copy 的按值 receiver 可形成绑定方法值。非 Copy 的按值
receiver 和引用 receiver 只允许立即调用，不能进入可复制的绑定方法值。

方法 receiver 不再要求是单独的局部变量：临时值、嵌套字段和索引 place 都可调用方法。字段/索引
投影也可从引用根开始，`&*reference` / `&mut *reference` 通过显式 reborrow 指令保留原目标及
可变性约束。

确定性的 core/prelude 函数和 Vec 基础操作通过导入表调用。默认 `BytecodeHost` 提供 core；
`std::io` 与 `std::fs` 的实现可分别启用，并受同名 capability 控制。编译期 `HostContract` 可声明
自定义宿主函数的稳定 ID、完整名称、固定签名和 capability；`compile_with_host` /
`compile_file_with_host` 会让这些声明参与静态分析并生成普通 import，运行前由
`BytecodeModule::validate_host` 或正常执行路径链接到 `BytecodeHost`。自定义
`Iterator`/`IntoIterator` 的脚本方法登记在模块迭代表中，`for` 会通过普通 VM 调用帧驱动它们。
标准库 trait 默认方法从声明的方法体编译为普通函数，不写入专用数字 ID；
标准库通用 impl 同样生成私有泛型函数，按具体 receiver 实例化，并登记现有 trait 表和
迭代表。`Iterator -> IntoIterator` 的转换执行声明方法体，不再使用 identity 专用分支；
转换结果按其注册的 `Iterator::next` 能力进入原生游标或脚本调用路径。
`Iter` 及集合 IntoIter 的 `next` 由 `cursor(...)` 声明生成原生注册，调用标准库真实 Rust 方法体；
执行层提供存储游标、引用投影和输出转换。惰性原生生成器按已解析的输出计划复用
`Option<Item>` 布局，每个游标单独持有声明上下文。消费活动分支时，原生存储将元素及其字段的
移动状态一并转移。该路径同样用于已有 v8 镜像。
旧 Iterator 数字调用操作码已移除，相关旧字节码需从源码重新编译。
旧 Sequence 的六个数字 ID（`0x0100` 至 `0x0105`）已移除。包含这些调用的旧
`.rilsbc` v8 文件不能继续使用；应从源码重新编译，Unity `.bytes` 和嵌入 `.rilslib` 的字节码模块也应重新生成。
跨工具交换使用严格、确定性排序的 [Host Manifest v5](capi/host-manifest.md)，不直接序列化 Rust 结构。

当前覆盖边界汇总如下：

| 能力 | 状态 | 说明 |
| --- | --- | --- |
| 表达式与控制流 | 已支持 | 运算、块、if、while、loop、for、break/continue、return、match |
| 函数 | 已支持 | 直接/任意表达式间接调用、递归、函数值、绑定方法值、嵌套闭包、可变捕获、泛型自由函数与 impl 方法实例化 |
| 复合类型 | 已支持 | tuple、数组、Range、Option/Result、struct/enum、类型别名 |
| 所有权与引用 | 已支持基础层 | move/Copy、解引用、reborrow，以及引用根和 struct/tuple/数组/Vec 混合投影链的读取、赋值和局部借用 |
| Trait 与方法 | 已支持 | 关联函数、四种 self、任意 receiver、trait impl、UFCS/UFCS 函数值、模块内 impl |
| 模块 | 已支持 | 内联模块、use/as、多段路径及 `compile_file` 外部模块链接 |
| 迭代器 | 部分支持 | Range、数组、Vec、借用集合迭代器和自定义 Iterator/IntoIterator；适配器目前会预先收集结果 |
| 标准库/宿主 | 部分支持 | core/Vec、内置宏、显式授权的 std::io/std::fs，以及编译期自定义 HostContract 已链接；解释器 Engine 与同一契约的整合待完成 |
| 磁盘预编译 | 实验可用 | `.rilsbc` v8、bytes/file API、CLI compile/verify/run；尚未承诺跨版本稳定 |

Rust 宿主入口如下：

```rust
let module = rils::compile("let mut n = 1; while n < 5 { n = n + 1; } n")?;
println!("instructions: {}", module.instruction_count());
let value = module.execute()?;

let game_scripts = rils::compile_file("scripts/main.rils")?;
let image = game_scripts.to_bytes()?;
let loaded = rils::BytecodeModule::from_bytes(&image)?;
game_scripts.write_file("scripts/main.rilsbc")?;
let loaded_file = rils::BytecodeModule::read_file("scripts/main.rilsbc")?;

let io_script = rils::compile("std::fs::try_exists(\"save.dat\")")?;
let mut host = rils::BytecodeHost::standard();
host.enable_standard_fs()?;
let result = io_script.execute_with_host(&host)?;

let mut contract = rils::HostContract::new();
contract.register_function(
    100,
    "unity_engine::time::frame_count",
    rils::FunctionSignature::fixed(Vec::new(), rils::Type::Integer(rils::IntegerType::U64)),
    "unity.time",
)?;
let game = rils::compile_with_host("unity_engine::time::frame_count()", &contract)?;
let mut game_host = rils::BytecodeHost::new(rils::BYTECODE_HOST_ABI_VERSION);
game_host.register_host_contract(&contract)?;
game_host.allow_capability("unity.time");
game_host.register_function(
    "unity_engine::time::frame_count",
    rils::FunctionSignature::fixed(Vec::new(), rils::Type::Integer(rils::IntegerType::U64)),
    "unity.time",
    |_| Ok(rils::value::native_u64(42).into()),
)?;
game.validate_host(&game_host)?;
```

不在当前子集中的合法语义会返回带源码范围的 `CompileError`，不会静默退回解释执行。当前 AST
中的表达式、控制流和模块级声明语法均已有字节码路径；剩余边界是 `VecDeque` / `BinaryHeap` 的
借用迭代器与 `iter_mut()`、解释器与 VM 在临时接收者自动借用上的少量差异，以及解释器 Engine
注册内容与 `HostContract` 的统一描述。运行时错误使用 `BytecodeError`，同样可以通过 `render`
生成带源码位置的诊断。

## 磁盘格式

当前已实现实验性 `.rilsbc` v8。它采用带版本的显式小端容器，不直接序列化任何 Rust enum、地址或
内存布局：
`Range<T>` 等原生负载在加载后由运行时构造，字节码只保留构造指令与类型信息；所有整数宽度及 `f32`、`f64` 常量加载时构造成原生内联值。原生类型描述和 Rust 分配器所有权不进入磁盘格式。
`BuildOptionNone` 和 `BuildOptionSome` 指令均携带必选的元素类型；VM 替换泛型绑定后，按当前可见声明解析子布局并构造原生 `Option<T>`，未解析类型或缺失布局报错。两条指令的编码已在未冻结的 v8 内调整，此前生成的 v8 文件必须重新编译。

`FollowReference` 的指令编码依次为操作码 `48`（`u8`）、目标寄存器和源寄存器（均为小端 `u32` 索引）。它消费源寄存器中的引用，沿该引用访问一层内部引用，将保留来源及交集可写权限的引用放入目标寄存器；源值不是引用或引用的目标不含内部引用时执行报错。verifier 检查源、目标寄存器索引，实际引用形态和权限由 VM 执行时检查。

```text
magic | format version | language version | host ABI | pointer width | flags | section directory | CRC32
```

v8 包含 module、imports、native imports、types、iterators、functions、sources 和 trait implementations 八个必需
section。trait implementations 表以受 verifier 校验的类型名、trait 名、声明 SourceId、方法名和函数索引保留实现身份，
宿主无需扫描源码或猜测函数名即可发现入口并精确分发 trait 方法。`Eq` 的 marker 实现及 `Hash` 的具体泛型方法实例沿用此表，
VM 加载后据此恢复类型的 trait 能力和回调入口。sources 表只
保存确定性 `SourceId -> 来源名称` 映射，不嵌入源码正文；常量、指令和源码 Span 使用各自的显式
tag/字段编码，每个 Span 都携带 SourceId。加载器限制文件为 64 MiB、单个字符串为 1 MiB、通用集合为一百万项、
函数/类型/导入表各 65,536 项、总指令两百万条、单函数寄存器和局部槽位各 262,144 个、类型/模式
嵌套为 128 层，并验证目录边界、重叠、UTF-8、标量范围和 CRC32。集合还必须与 section 剩余字节数
相符，避免小文件用伪造 count 触发不成比例的预分配。解码完成后仍必须通过
现有 verifier，函数、常量、类型、导入、寄存器、局部槽位和跳转索引都不会被信任。未知必需
section 拒绝加载，未知可选 section 在完成边界验证后跳过。

默认编码保留源码路径、函数名和指令位置。发布脚本可以用 `rils compile --strip`，Rust 调用方可以用 `BytecodeModule::to_stripped_bytes` 或 `write_stripped_file`。容器头 flags 的位 0 表示裁剪。此模式省略源码路径、函数和指令的源码范围、声明的诊断偏移，以及仅供直接调用的内部函数名。加载后无法从这些指令恢复源码行列。声明的 SourceId、导入导出名、可作为值传递的函数名、trait 分派与布局所需的声明、派生 Debug 使用的字段名及程序字符串继续保留。两种文件共用加载器、verifier 和 VM。

由于语言当前存在 `usize`/`isize`，格式会记录目标指针宽度，32 位和 64 位产物不允许交叉加载，避免
发生静默截断。`format version`（当前为 `8`）、`language version`（当前为 `0.4.0`）和 `host ABI`
分别检查。当前格式仍处于 0.4.0 实验期，尚未承诺长期跨版本兼容。v8 编码增加泛型参数默认类型与关联投影的 trait 类型参数，格式号保持不变；旧 `.rilsbc`、`.bytes` 和 `.rilslib` 需要从源码重新编译，不能仅凭相同格式号判断兼容性。
类型表使用标签 `18` 编码切片类型 `[T]`，供 `&[T]` 参数使用；旧 v8 文件应从源码重新编译。
泛型参数的 trait bound 现按结构化类型编码，包含 `Fn<(T,), U>` 等类型实参；此前生成的实验性 v8 文件需重新编译。
泛型自由函数和方法参数的 `FnOnce`、`FnMut`、`Fn` bound 由共享前端检查签名、捕获能力和消费路径，再按具体签名实例化。类型声明、impl 级别与局部泛型函数的 callable bound 仍返回带范围的编译错误。

格式 v8 为已迁移的标准库原生方法使用独立的 native imports 表，表项保存规范符号路径和签名；
`CallNative` 按表索引调用生成的 Rust 桥接实现。verifier 检查符号、签名、实参数和索引。
源码编译和镜像解码在校验成功后建立进程内调用表。普通方法直接绑定到声明生成的入口，依赖 receiver 的 trait 和数值方法在执行时选取具体实现。相同符号可以有多个槽位，各槽位保留自己的返回类型见证。模块实例共享只读调用表，回调、宿主服务和执行预算由当前 VM 提供。完整和裁剪镜像都沿用 v8 的符号和签名编码。
Option/Result 的回调方法及带原生适配器的标准库自由函数也使用此指令；VM 把 Rils 函数值交给原生桥接时，在同一模块和调用预算内执行回调，并保留回调中的错误位置。回调参数按所有权进入调用帧，不克隆非 Copy 负载。原生导入表保留擦除参数签名与经前端推导的返回类型；verifier 从导出声明校验返回形状及完整类型见证，VM 代入当前泛型绑定后分配输出布局，未调用回调的分支同样保留类型。native import 的 v8 编码不变；旧回调字节码需重新编译。
标准库原生成员、数值 intrinsic 和 `Clone` 调用会以规范路径写入 native imports，并编码为 `CallNative`；带目标类型的整数关联函数将目标宽度写入符号路径。调用入口由标准库声明生成，执行层提供通用转换与上下文。旧实验字节码的 `CallRuntime` / `CallIntrinsic` 操作码已移除，包含这两种指令的文件需要重新编译。
loader 仍拒绝未知或不支持对应调用方式的符号。带 capability 的标准库函数和宿主 Manifest 导入使用独立的 host imports 表。

格式 v6 在 v5 的 trait implementation 表之外增加带显式 `IntegerType` 的 `IntegerBinary` 指令。
静态分析无法证明类型的运算、浮点运算和字符串拼接仍使用通用 `Binary` 指令。旧 loader 不会误读
这些内容；升级后的 loader 也会明确拒绝旧文件，项目需要从源码重新生成 `.rilsbc`/`.bytes`。

CLI 入口为：

```console
rils compile scripts/main.rils -o scripts/main.rilsbc
rils compile --cache-dir .rils-cache scripts/main.rils -o scripts/main.rilsbc
rils compile --strip scripts/main.rils -o scripts/main-stripped.rilsbc
rils library compile --cache-dir .rils-cache path/to/lib -o lib.rilslib
rils verify scripts/main.rilsbc
rils run scripts/main.rilsbc
rils run scripts/main.rils
```

`run` 可以直接执行 `.rils` 源文件，也可以执行 `.rilsbc` 字节码；传入项目目录时会加载其 `rils.toml`。
CLI 执行字节码时为宿主启用 `std::io`，普通和裁剪产物均可通过 `print!` 和 `println!` 写入终端。`rils run --print-result scripts/main.rilsbc` 还会在成功退出时打印非 `()` 返回值。参见[命令行输出](installation.md#命令行输出)。
CLI 默认步数预算为平台的 `usize::MAX`，可用 `rils run scripts/main.rilsbc --max-steps 1000000`
显式限额；源码、项目目录和 REPL 使用同一选项，详见[命令行执行步数](installation.md#命令行执行步数)。
Rust 嵌入 API 的默认预算保持不变。
`compile` 仍不访问文件；CLI 和 `compile_file` 采用统一的项目/兼容模块加载规则，将入口和模块
链接为一个 `.rilsbc`。C# 的 `RilsRuntime.LoadBytecode(byte[])` 可直接消费 AssetBundle 或
Addressables 中的 bytes，不要求发布包保留 `.rils` 文件布局。
Unity Editor 也可通过 `RilsModule.GetBytecode()` 或 `WriteBytecodeFile(path)` 将 C API 编译得到的内存
module 导出为构建产物。

格式版本和语言版本分开维护：前者描述二进制编码兼容性，后者描述脚本语义。首个磁盘格式只有在
函数调用、复合值、模块依赖和宿主 ABI 进入字节码后端后才冻结，避免早期实现细节成为长期包袱。

## 运行边界

文件编译和解释器共用入口分类。script 的顶层语句形成私有入口，具名函数、类型与导入仍属于文件模块，其他 script 的执行体不进入产物。直接运行 lib 时调用所选文件的 `main`。宿主可编译、加载和按名调用没有入口的库文件。其未冻结的 v8 module section 在入口索引后写入布尔值 false，VM 拒绝直接执行。旧模块没有该字段时沿用原有执行行为。

使用 `const` 或 `static` 的镜像在 v8 module section 的入口标记后写入数据表。每项保存具体类型、可变性、常量标记和已经求值的标量、元组或数组。加载器限制集合长度和嵌套深度，verifier 校验数据形状、槽位和可变性。按名调用函数时也能直接建立初始存储，无需执行入口。Rust 宿主通过 `BytecodeModule::instantiate()` 创建共享静态存储的实例，C API 的每个 instance 拥有自己的存储。直接在未实例化的字节码模块上执行或调用时，每次使用独立的存储。使用模块数据表的资产需要支持该表的 v8 运行时。

未冻结的 v8 新增操作码 49 和 50。49 先编码模块槽位索引，再编码与 `InitLocal` 相同的操作数，在入口成功初始化后发布存储。50 编码调用帧局部索引与模块槽位索引，在访问处将局部绑定到已发布的存储。verifier 检查声明唯一性、索引范围及可变性。普通局部变量继续用原有指令。使用新指令的脚本须从源码编译，加载端须支持这两条指令。

游戏嵌入场景还需要独立配置最大指令数、调用深度、堆内存、容器长度和宿主 IO 能力。预编译文件
只消除前端解析与降低成本，并不天然意味着可信；加载器验证和运行时资源预算都必须保留。

未来的格式、性能和运行时增强统一记录在仓库根目录的 [TODO.md](../TODO.md)，不作为当前字节码
格式承诺。

导出签名的类型编码还保留符号数组长度（`[T; N]`）、推导出的 `usize` const 实参及泛型
trait 约束。泛型参数记录区分类型参数与 `const usize` 参数。IO 的 `Display` 约束经过
序列化和加载仍保留，由通用参数转换入口调用格式化 trait。这些编码最初在实验性 v8 中引入；
当前格式仍为 v8，编码变化后旧文件应重新编译。

范围构造指令继续使用现有 v8 编码。VM 通过共享声明中的 `range` 语法入口调用原生构造；具体整数实例及返回布局由标准库生成，VM 不再维护 Range 的逐整数分支。
