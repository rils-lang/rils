# 标准库原生调用与值存储

本文说明当前声明、调用与存储的边界。接口细节见[标准库文档](../crates/rils_stdlib/README.md)和[声明宏文档](../crates/rils_stdlib_macros/README.md)，未完成工作以根目录 [TODO](../TODO.md) 为准。

## 当前迁移状态

Trait 的 Self 不依赖值存储类别：源代码实现通过共享声明查询选中方法，再按声明位置
取得函数体；标量、容器和用户类型共用该路径。孤儿规则的包装本地性由标准库
`#[rils_fundamental]` 元数据声明，当前用于 Box；前端只内建引用的透传规则，
不维护 Box、Vec 等类型的特殊名单。该元数据不改变布局或所有权。

IO/文件系统的普通函数已由 `#[decl_rils]` / `#[rils_fn]` 自动生成调用桥接。
标准库 `native::bridge::NativeOutput` 把 Rust 返回值直接写入声明布局；普通公开字段
struct 和三种 enum 变体由声明宏生成转换，组合输出按拥有权移动，不要求 Clone。
错误分类与路径保留由标准库负责，execution 只提供布局、输入读取和结果发布。
宿主能力函数仍使用带 capability 的字节码导入，不能通过原生导入绕过授权。
共享类型表同时包含这些标准库宿主记录；跨字节码加载时，以匹配完整标准库声明的
schema 确认其身份，普通用户类型仍要求原始声明身份。

数值、字符串、基础类型和有限实例方法的返回值现已共用这条标准库输出协议。
`NativeOutput::prepare` 组合可缓存的 `OutputPlan<T>`，字段与活动分支直接产生
`DynamicValue`；execution 只解析布局、按 Rust 类型缓存计划、注册通用生成器句柄并发布值。
迭代器每次推进才转换当前元素，嵌套迭代器也保留其注册与类型见证，失败和提前释放均按
拥有权析构。执行层 `runtime_builtins/native_output.rs` 已删除。

输入端采用标准库 `NativeInput`，普通函数和字符串按值参数消费真实参数帧。参数准备、
解释器 host 调用与 VM capability import 不再先浅拷贝整个参数数组。数值族读取映射
由标准库声明生成，执行层旧 `native_value::NativeValue` 与数值 `NativeInput` 已删除。
数值关联函数的目标类型要求由声明中的 receiver 形态推导；数值方法的溢出、除零和
浮点边界检查保留在标准库方法体，复用现有显式 `panic!` 到桥接错误的转换。
执行入口与原生 descriptor 共用该方法体，不再按 `try_from`、`pow`、`clamp` 等名称分派规则。
标量回调共用输入/输出协议；泛型回调直接移动执行值，保留现有完整类型见证。
Option/Result、二元 tuple、Vec 和显式 `#[rils_input]` 的公开字段 struct/enum 可组合解码，
支持经 Vec 递归的 Rust 类型。输入声明独立于输出能力，惰性迭代器不自动获得输入转换。
共享叶子保留受检借用，不为调用复制负载；聚合数据通过现有受控 view 访问，不转换成
布局不同的 Rust `&T`。普通自由函数的可变参数写回尚未接入；枚举方法的可变 receiver
使用下述独立的已验证往返协议。
Rust 集成迁移：`NativeBridge::input` 改收拥有值，借用使用 `with_ref`；生成 helper 与
底层 `HostFunctionHandler` / `BytecodeHostHandler` 改收 `Vec<Value>`。Engine/BytecodeHost
借用式注册 API 保持签名。直接调用拥有型标准库函数和带按值参数的字符串方法应使用
`call_native_owned_symbol`。C ABI 与磁盘编码（当前 v9）保持兼容边界。

Rust 自定义输出映射由 `into_native` 迁移到 `prepare`。`register` 先遍历依赖并注册生成器
布局，再由 `OutputPlans` 预留计划条目，支持经 Vec/Iter 间接递归的 struct/enum 及相互
递归。外部 `OutputRef` 持有计划组，内部递归边使用弱引用；惰性结果在转换时调用
`retain` 保持依赖有效。准备失败或 panic 会回滚本次新增条目，可重试且不留下强引用环。
未完成计划仍禁止提前执行或读取布局。C ABI 与磁盘编码保持兼容边界。

旧的逐类型 `Value` 大枚举已经删除。当前 `Value` 保留为三类物理存储的统一载体：

| 分支 | 职责 |
| --- | --- |
| `Native` | 带操作描述符的具体 Rust 负载，由 `NativeType` / `NativeObject` 管理。 |
| `Dynamic` | 按具体 Rils 类型组合的负载及执行句柄，由 `DynamicLayout` / `DynamicType` / `DynamicObject` 管理。 |
| `HostObject` | 保留宿主类型声明与对象身份的不透明宿主负载。 |

标量、Option/Result、tuple、数组、用户 struct/enum 和内建集合不再各占一个 `Value` 分支。引用与迭代器使用注册的原生句柄；函数、闭包、绑定方法和构造器使用统一的 Dynamic callable，由具体 `CallTarget` 提供签名、捕获值访问和调用身份。类型、trait、别名和模块声明通过 `Declaration` / `Binding` 与值槽位分离，不能作为普通数据放进 `StorageSlot`。

调用能力复用标准库 `Fn` / `FnMut` / `FnOnce` 的分类，由共享前端分析捕获与消费路径，随函数值传到解释器和 VM；解释器不再单独扫描函数 AST 来判断 bound。共享表同时保存函数体的能力和各参数的调用要求，后者在显式泛型实例化后仍保留。`CallTarget::capability` 描述实际值的能力，未知宿主目标默认只保证 `FnOnce`。函数签名继续只描述参数与返回类型。Iterator 的默认方法从标准库声明导出 `FnMut` 回调约束，通用桥接保留其泛型参数、关联类型与方法体。

原生 Rust 回调的 `Fn` / `FnMut` / `FnOnce` 约束由宏生成
`BuiltinSignature::parameter_capabilities`，参数位置不含 receiver；普通参数不产生能力要求。
共享前端检查直接调用，解释器和 VM 的原生入口在进入方法体前按实际函数值验证，包含别名及不执行回调的分支。
导出的声明文档同步显示回调要求。原生导入按规范符号读取同一声明，无需为每个回调另增字节码字段。

Rust 声明 API 已删除 `rils_execution::value::BuiltinType` 枚举，`Declaration::BuiltinType` 直接持有共享 `Type`。例如 `Declaration::BuiltinType(BuiltinType::Integer(kind))` 改为 `Declaration::BuiltinType(Type::Integer(kind))`，浮点和字符串对应 `Type::Float(kind)` 与 `Type::String`；构造和模式匹配均按此迁移。类型声明仍与运行时值分离，此调整不改变 C ABI 或字节码格式。

数组和标准库序列也已采用按元素布局分配的连续负载。标准库声明选择 `Contiguous` 后端，值层提供通用 `ValueBuffer`；元素不各自持有 `DynamicValue`，初始化状态与租约放在拥有者侧。剩余标准库收拢与性能优化仍以 TODO 为准。

## 声明与注册的唯一来源

### 基础内建入口

`print!`、`println!`、`assert!`、`format!` 使用声明驱动的上下文入口，由
`crates/rils_builtins/src/modules.rs` 静态声明为 `BuiltinDeclaration.entry`（包含宏名、
最小/最大参数个数、格式串参数位置和输出能力标记）：
宏展开检查参数和格式字符串，前端、所有权分析、HIR 与解释器复用格式参数位置，
只临时借用宏格式字符串之后的参数。普通函数调用仍遵循其参数所有权规则。

Rust 标准库模块用 `#[rils_context_entry(语言函数路径, Rust处理函数)]` 注册实现，
复用已有原生上下文分派。`NativeCallContext` 提供 `type_name`、`format_value` 和
`write_output` 服务；标准库决定格式化、换行及断言行为，宿主只提供输出和格式化回调。
默认 stdout 写入也在标准库中。`type_of` 与独立的 `clone/is_some/is_none/is_ok/is_err` 已删除，
复制及状态查询使用 trait 或固有方法。内部 `type_name` 服务只用于诊断，不是语言反射入口。

标准库函数均有模块路径，prelude 不导入普通函数。`Some/None/Ok/Err` 从真实枚举声明导入，
模块目录保留 re-export 的目标路径；前端与编辑器按变体身份处理，解释器复用通用变体构造器，
按照声明和布局写入原生负载，不再安装三种专用 Rust 函数适配器。
`BuiltinModule.imports` 保存声明中的绑定名与目标路径；Rust 侧手写该结构时也需提供此字段。

VM 的宿主链接结果携带调用种类和上下文服务，执行时不按 `std::io::print` 等名称分派，
也不再把格式化结果包装成另一组格式参数。IO 仍需通过 capability 授权，普通宿主注册
仍执行其注册回调。这些入口复用既有字节码 import 机制。

直接通过 `BytecodeHost::register_function` 替换 IO 函数时，回调现在接收原始实参，
与普通宿主函数一致；旧的 `("{}", 已渲染字符串)` 特殊参数帧已删除。
需要捕获格式化文本时，使用 `set_output_handler`，其文本与换行参数保持不变。

Rust 解析 API：包含标准库宏的源码使用 `rils_frontend::parse`；底层 `rils_syntax::parse`
不再内置标准宏，按需通过 `parse_with_native_macros` 显式传入
`rils_builtins::STANDARD_NATIVE_MACROS`。手工构造 `NativeMacroDefinition` 需填写
`min_arity`、`max_arity` 和 `format`，无格式规则时为 `None`。

Iterator 默认方法已共用声明方法体与 trait 身份，数组/切片成员映射也已由声明驱动。
带 capability 的宿主函数值通过普通函数包装调用原有导入，链接时继续检查完整签名和授权；
后续协议与性能工作见文末，不表示标准库与执行层已经完全解耦。

### 常量与成员

数值关联常量、关联函数和具体 trait 方法统一进入 `BuiltinDeclaration.members`。
类型别名与导入先解析为规范类型，再查找成员；`Constant` 的 `value_type` 描述语言中的值，
生成的零参数 native 符号复用现有调用注册执行标准库方法体。编译器不再另存 MIN/MAX 等值表，
也不依赖整数/浮点常量 ID。解释器、HIR 和 Analyzer 共用成员及类型解析，用户同名声明保留自身身份。

Rust 调用方原先使用 `numeric::integer_constant/float_constant` 的位置，改为查询
`rils_builtins::builtin_member(owner, name)`，检查 `kind == BuiltinMemberKind::Constant`，
然后用 `native_symbol` 调用 `runtime_builtins::call_native_owned_symbol(symbol, Vec::new(), &Default::default())`。
`IntegerConstantId`、`FloatConstantId` 与专用常量目录已删除；整数关联函数的 callable 使用 `NativeFunction`，
不再使用 `BuiltinFunction::IntegerIntrinsic`。

标准库 API 和 Rust 方法体位于 `rils_stdlib/src/stdlib` 的 `#[decl_rils(...)]` 模块。类型、trait、自由函数、固有方法和 trait impl 使用各自的显式导出标记；未导出的 Rust 辅助代码不进入语言目录。同一份定义产生：

- Rils 声明源码与 `rils_builtins` 目录，供名称解析、类型检查、Analyzer 和运行时查询。
- 原生调用桥接，按声明签名适配 receiver、参数、返回值和回调，并执行原 Rust 方法体。
- 布局、元素访问、比较、键和格式化注册，供通用存储与操作入口查询。

`rils_stdlib::stdlib_definitions!` 导出共享声明集合；`native_metadata_registry` 与 `native_call_registry` 分别消费它，生成内建元数据与执行入口，不在消费 crate 中另列标准库类型和方法。`rils_builtins::native_definitions::DECLARATIONS` 是聚合声明入口；数值家族的展开来自原有家族声明。`BUILTINS` 使用统一静态表保存声明身份。

结构体上 `#[rils_impl]` 标记的真实 Rust trait impl 统一导出其方法与关联类型，调用桥按方法签名生成，不再使用 Iterator / IntoIterator 的 trait 名单筛选方法。七类集合的 Default 和 Rc/Weak 的 Clone 复用现有存储、opaque 和调用协议；声明能力不能替代实际方法体及所需的参数转换。字符串生成器支持已标记 trait impl 的关联类型、共享及拥有型 receiver；数值族返回 Self 的静态方法接入 constructor，消费式方法接入拥有型调用（参数可为 Self 或 Copy 标量）。enum 的无参 Self trait 工厂也复用 constructor，其 receiver trait 方法和其他尚无转换的签名仍需接通各自的生成器。

`Add/Sub/Mul/Div/Rem` 的受检整数运算、浮点运算及字符串 `Add` 均由标准库方法体定义。声明宏只生成签名适配、类型族分派和显式失败分支的可失败调用，不再内置算术算法；数值指令快速路径和显式 trait 调用执行同一方法体，字符串拼接不再由解释器和 VM 各自实现。单目 `Neg/Not` 统一走声明的拥有型 trait 调用，执行层没有单独的取负或按位取反算法。显式 primitive 映射也支持返回 Self 的拥有型 receiver，bool 的 Not 与 Default 共用转换协议；具体类型的关联类型绑定写入同一 trait 元数据。

六种比较由 `comparison_contract` 提供规范 trait 和方法身份，解释器与 VM 只组织借用、调用和结果转换。`PartialOrd<Rhs>: PartialEq<Rhs>` 的声明保留右侧类型；整数及浮点快速路径调用标准库数值实现的 Rust 比较 trait。执行层内部物理相等与脚本比较共用标准库的布局遍历，引用句柄身份等执行层策略通过叶子回调提供；脚本子值仍调用其 `PartialEq` 实现。

数值族导出的 trait impl 可用 `#[rils_instances(i8, i16, i32, i64, i128, isize)]` 显式选择实例，省略时覆盖整个族。Rust impl、可失败方法、语言 trait 与成员声明、类型能力和调用注册按同一范围生成；同一 trait 可有范围互不重叠的多个实现。空列表、未知或重复实例、重复属性及重叠实现均在宏展开时报错。在数值族中，此属性用于带 `#[rils_impl]` 的 trait impl；有限原生映射也可将它用于 struct，见下方存储协议表。具体 Rust 实例的约束仍由 Rust 编译器检查。整数 Neg 的有符号范围完全由标准库声明，前端和运行时不另维护类型名单。

`rils_native` 提供注册协议，`rils_stdlib::native::registry()` 汇集定义旁的注册。数值、字符串及 Option/Result/Vec 的格式化策略已由这条路径提供；独立 Native 负载与 Dynamic 借用视图共享策略和 `FormatSpec`。显式自定义 Native 操作保留其注册身份，不能仅因底层 Rust 类型相同而被标准库策略覆盖。

集合算法、键策略及具体方法的行为在 stdlib 内定义；执行层负责声明上下文、类型见证、所有权转换、受控访问和脚本回调。不能仅凭运行时存在某项注册，就推断语言类型已实现对应 trait。

HashMap/HashSet 的键方法通过 `#[rils_where(...)]` 声明 `Eq + Hash`，有序集合和堆声明 `Ord`，复制方法另外声明对应参数的 `Clone`。前端查询实际方法约束与共享 trait 身份；没有键操作的空集合不受这些约束。有序存储通过声明生成的上下文桥接调用 `Ord::cmp`，比较期间保留投影租约，在所有比较完成后才提交结构修改。

## 调用身份与类型见证

调用目标保留规范符号、所属声明、trait 身份和签名，不依赖源码短名称或导入别名。固有方法优先；trait 同名候选需要保留各自身份，歧义由前端诊断或通过 UFCS 消除。关联类型从实际 impl 声明投影，不能根据 `next` 等方法名猜测 Iterator 能力。

解释器和 VM 共用 `rils_execution::runtime_builtins` 的符号入口。Rust 调用方按生成声明选择借用、拥有型、构造或回调入口；`requires_owned_native_call` 提供这一分类。拥有型调用接收 `NativeOwnedContext`，携带可见 struct/enum/host 声明。需要具体泛型结果的构造和回调还接收完整的预期返回类型，包括不执行回调的空分支。

`rils_execution` 内部的 `TypedStorageContext` 与 `NativeRecordCodec`（`#[doc(hidden)]`，供解释器与动态桥接边界使用）按具体类型解析布局并移动负载。缺少类型见证、布局不兼容或声明身份冲突应明确报错，不回退到旧容器、Unknown 子值或隐式深拷贝。

### 枚举方法的具体类型转换计划

Option/Result 已有的查询、拥有型方法、可变 receiver、回调及工厂共用
`native::bridge::BoundNative` 和 `BoundPlan<T>`。声明宏从单元、元组及命名变体的字段
生成双向转换，调用仍执行原来的标准库 Rust 方法体；执行层不再维护 `SumBridge` 的
Option/Result 名单或分支拆装。宏对有导出方法或受支持 trait 工厂的枚举自动生成能力；
仅作为其他声明字段的枚举可用无参数的 `#[rils_bound]` 显式启用。

调用准备时绑定 receiver、参数、回调和结果的完整语言类型，再取得对应计划。
`BoundPlans` 在当前调用上下文内按 Rust 转换器身份和兼容的具体布局复用计划，
不同语言实例或声明环境不会混用；这不是跨调用缓存。空变体、未活动的类型参数和
不执行回调的分支仍保留完整类型。执行层通过 `BoundContext` 提供通用 carrier 的
转换及声明保留，标准库不依赖执行层 `Value`。Rust 边界可以临时持有
`Option<Value>` / `Result<Value, Value>`，持久语言存储仍为原生组合布局。

调用内优先复用现有聚合值及其内联字段的布局，只为缺失的具体类型创建布局解析器；
不会为了缓存而提前展开递归序列。生成的转换计划通过 `BoundPlan::from_state` 共用
一份字段计划状态和无捕获函数，避免每个转换阶段分别复制状态。

`BoundBorrow` 将泛型字段映射为实际借用视图，并保留字段内容及来源；共享查询不再以
单位值代替负载。固定字段须提供保持其 Rust 字段类型的借用能力，当前 Copy 标量符合
这一条件；没有映射的固定非 Copy 字段或逃逸的借用结果会明确拒绝，不隐式 Clone。

可变 receiver 另要求 `BoundRoundTrip`，不能把任意可失败的 `NativeInput/NativeOutput`
实现直接当作可恢复映射。`DynamicValueMut::with_edit` 保留原 place 和租约，临时空位
标记为 moved；已验证的转换守卫负责在正常返回、方法错误及 unwind 时写回当前有效状态。
调用前校验失败不修改 receiver，方法已经执行后的错误保留其有效修改，返回值转换失败
发生在 receiver 恢复之后。遵循独占可变借用与 NLL 顺序释放语义，活跃子投影仍阻止整体替换。
本协议不新增可变 receiver 内的脚本回调，也不承诺撤销方法已经发生的副作用。

当前回调方法要求拥有型 receiver，借用回调输入限于泛型叶子的 `&T`，不支持
`&mut T` 或引用返回。回调和工厂可以使用调用处的预期返回类型；普通方法的新增
泛型参数仍须能从 receiver 或实参推导，不能只在返回类型中出现。

Rust 侧递归的 Bound 派生转换尚未支持，递归绑定给出需要间接 carrier 的诊断；
脚本递归值可由通用 carrier 携带。普通 IO `OutputPlans` 已支持的 Vec/Iter 间接递归
输出不受影响。`?` 等语言语义继续使用相应的类型规则与存储转换入口。
原生存储布局与当前 v9 字节码编码保持清晰分层。

### 其他声明调用

`Iterator` 默认方法执行 trait 定义生成的源码；返回的具体迭代器类型及关联类型来自声明。用户函数保留定义时的语义表达式身份、类型检查结果与泛型绑定，跨调用不能借用另一函数的类型表。

标准库可使用 `#[rils_impl] impl<I: Iterator> IntoIterator for I` 导出完整通用实现。
宏校验 Rust 方法体、签名和关联类型等式，导出带声明身份的源模板，不重复生成 Rust 已有的
blanket impl。前端按完整目标类型和声明约束选择实现，并从同一声明解析关联类型；解释器
缓存普通函数，编译器实例化私有泛型函数，`for` 复用已有迭代表。执行层不维护 trait 名称关系表
或“返回自身”的专用实现。首期仅接受标准库声明中的单个有约束类型参数目标、拥有型
`self` / `mut self` 的非泛型方法及关联类型。方法体的非局部名称须使用显式完整路径，
不依赖复制后的调用模块环境；暂不接受借用 receiver、用户 blanket impl、特化或 `where`。

共享 trait 查询使用独立的实现匹配规则：仅绑定 impl 声明的参数，递归保留目标类型、trait 实参、引用可变性和 const 长度身份；不会用调用处的类型合并或数组／切片转换证明约束。方法候选与关联类型投影使用同一结果，标准库通用 impl 仍需逐项满足声明约束。

所有权检查通过同一声明查询取得方法 receiver，不再维护按类型名和方法名覆盖的独立表。
源码 trait 按完整实例和约束选择，泛型 receiver 按声明的 bound 与父 trait 选择；固有方法的
receiver 保存在共享声明元数据中，标准库方法直接读取生成声明。调用与绑定方法值共用该查询，
歧义候选不会因 receiver 模式相同而合并。

解释器 `for` 在取得迭代器后，复用限定 trait 调用的绑定入口选择标准 `Iterator::next`，
在循环内复用方法与原 place 的引用，不按普通成员名反复查找。标准库默认迭代方法明确
调用相同的 trait；其签名的关联类型按声明身份解析，不重新解释为调用模块中的同名 trait。
原生推进仍执行声明注册的入口，保留游标缓存、引用来源和错误传播。

Vec、VecDeque、BinaryHeap、HashMap、BTreeMap、HashSet 和 BTreeSet 的 Default 通过声明调用真实 Rust impl，由 `SequenceNew` 创建空存储。无参、返回 Self 的签名生成构造入口，预期类型提供完整泛型实参；类型别名的关联调用按原声明解析。tuple/数组递归调用元素类型的实际 Default，数组逐项构造，不隐式 Clone。用户同名集合必须具有自己的 Default 实现，缺少实现时不能转入标准库构造。

字符串 Default 同样通过声明调用真实 Rust 方法体，删除了 `DefaultPlan::String` 和后端的空字符串构造分支。`string::default()`、UFCS、类型别名与 trait 导入别名返回规范的 `Type::String`；嵌套 tuple、数组和派生字段复用同一调用，每项独立构造，保留非 Copy 所有权。原生导入验证要求无参数及规范结果类型，拒绝 `Unknown`、错误泛型参数、伪造 `foreign::string` 和同名 `Type::Named`；源码别名在生成导入前展开。

12 种整数与 f32/f64 的 Default 来自标准库的真实 Rust trait 模板。每个具体 owner 生成独立的原生符号；现有 constructor 入口读取预期类型、校验声明身份并调用对应实例，通过 NativeOutput 返回原生零值，浮点保留正零。调用桥按返回 Self 的静态方法签名选择，不按 `default` 方法名分派；参数支持 Self 及整数、浮点、bool、char，其他签名显式报错。缺失、Unknown、错误宽度和同名 nominal 类型均不能作为结果见证。原有数值 intrinsic 方法和常量入口继续保留。

Option 的真实 Rust Default 也从标记的 enum trait impl 导出，复用 typed constructor 和绑定后的枚举转换计划，返回保留完整元素类型的 None，不要求元素实现 Default。工厂按无参、返回 Self 的签名选择，并通过 Rust UFCS 调用；带语言 trait 约束的工厂暂时拒绝。enum 的 receiver trait 方法仍保留能力元数据，语言 Clone 不会因此被替换为内部 Value 句柄复制。

bool、char 和 unit 通过 `#[rils_primitive(语言类型, Rust包装路径)]` 声明映射。宏生成规范 Primitive 身份、trait 成员、拥有值转换和结果类型校验，调用真实 Rust 方法体后解包为现有原生负载；不改变值的存储布局。桥接支持返回 Self 的非泛型关联函数，参数支持 Self 或 Copy primitive，暂不支持 receiver 和借用参数。错误签名在宏展开时拒绝；原生调用和字节码验证拒绝错误或同名 nominal 类型见证。

`DefaultPlan` 已移除所有具体类型分支，只保留 tuple/数组递归和 trait 调用。用户泛型函数（含局部泛型函数）体内 `<T as Default>::default()` 的具体类型绑定、无参函数的上下文推断及条件 impl 的检查与执行已接入共享声明查询和编译期实例化；两组显式 owner/方法类型参数等边界仍见 [TODO](../TODO.md)。

格式化策略通过标准库的 `FormatRegistration` 注册。数值、字符串、Option/Result/Vec 以及 unit、tuple、数组、用户 struct/enum 的原生结构排版均由标准库定义；`with_capability` 显式声明支持的格式及递归子类型要求，前端不再另列类型名单。用户类型和 trait 按共享声明身份检查，同名声明不能冒充标准能力，Rust renderer 本身也不授予语言 trait。

Formatter 的 `#[rils_context(...)]` 生成声明符号和参数数量校验，通过通用 `NativeCallContext` 调用标准库处理函数。上下文提供受控读写、借用视图、布局解析、字段投影、值发布及 trait/native 调用；标准库负责派生 Debug 的字段遍历、分支选择、格式化结果检查和排版。脚本回调前释放 Rust 可变访问，原始回调错误及源码范围保留，嵌套 native 描述符与词法引用仍沿原存储读取。Debug 派生生成和原有同作用域字段检查也已迁入 `core::fmt` 注册生成器，语法层只负责通用注册展开；跨模块派生字段验证仍是独立待办。

## 泛型存储与方法体

Rils 布局不要求等价于 Rust 的同名泛型类型。桥接可以在边界转换，存储协议让同一份标准库方法体操作 Rust 后端或 Rils 后端。

| 声明机制 | 当前使用者 | 方法体与执行边界 |
| --- | --- | --- |
| 普通组合布局 | Option/Result、tuple、数组、用户 struct/enum | 布局记录字段、分支和具体子类型；构造、投影及消费转换按布局进行。 |
| `rils_storage(sequence(...), Wrapper, backend = Backend)` | Vec、VecDeque、BinaryHeap、HashMap、BTreeMap、HashSet、BTreeSet | 隐藏 Rust 存储参数，显式选择原生后端；宏注册头布局、构造、析构、投影与租约。方法体通过 stdlib 存储能力操作受控视图或拥有型游标。 |
| `rils_target([T; N])` / `rils_target([T])` + sequence 存储 | 固定数组、借用切片 | 显式绑定结构类型、元素参数及数组长度，不导出包装结构体或另建布局；复用序列调用与游标协议。 |
| `rils_storage(cursor(...), Wrapper)` | Iter 及各集合的 IntoIter | 声明条目类型，隐藏 Rust 游标参数；宏生成原生方法注册，临时包装通用游标后调用真正的 Rust Iterator 方法体。 |
| `rils_native(opaque, RustTypePath)` | Box、Rc、Weak | 以 `DynamicValue` 实例化语言参数，调用原 Rust 包装方法；外层布局不提前解析间接子值。 |
| `rils_native(instantiated, RustTypePath)` + `rils_instances(...)` | Range | 声明有限的具体 Rust 泛型实例，自动生成布局、构造和借用方法调用；类型检查使用同一实例列表。 |
| `rils_storage(slot(T), Wrapper)` | Cell、RefCell | 使用 `DynamicSlot` 保存单个拥有型值，借用通过通用 `DynamicProjection` 返回。 |

集合构造、查询、修改与现有迭代方法均执行 stdlib 方法体。Map 的 `sequence((K, V))` 等条目声明生成 `EntrySchema`，布局、输入转换和借用字段投影共同使用它；K/V 即使实例化为同一类型，也保留不同参数身份。`#[rils_param([T; N])]` 保留语言固定数组签名，Rust 后端通过关联输入类型接收拥有型数组游标。

`IndexedView` 与 `OwnedElements` 分别承担受控读取和消费式取值。拥有型迭代按需移出元素并保留剩余元素的析构责任，不要求元素 Copy 或 Clone。借用迭代器保留来源、投影和结构修改保护。这不表示所有集合都已提供 `iter_mut` 等接口，实际可用成员以导出声明为准。

结构序列通过 `#[rils_target([T; N])]` 或 `#[rils_target([T])]` 显式映射语言 receiver。
宏从同一映射生成成员元数据、带 const 参数的语言 impl 和存储校验；前端与 Analyzer 按实际
结构类型选择声明，不再将数组/切片视作 Vec。`N` 从调用处的数组类型绑定，不要求 Rust
预先编译每个数组长度。映射本身不注册新布局，也不提供拥有型切片构造。
切片映射仅允许共享借用 receiver，通过原有 indexed 存储读取元素与长度；固定数组另外
声明拥有型 IntoIterator。普通名义集合的 EntrySchema 严格匹配其声明 owner，不能接收数组。
数组/切片使用独立的 native 成员符号；旧版引用 Vec 成员符号的产物应从源码重新编译。

Cell/RefCell 通过 `SlotNew`、`SlotReplace`、`SlotCopy` 和 `SlotBorrow` 执行原方法体；生成器按签名选择适配，不按 Cell 方法名实现行为。`Cell::get` 通过 `#[rils_where(T: Copy)]` 声明语言约束，共享前端提前检查，执行层仍按实际布局验证 Copy。`RefCell` 通过 `&self` 提供内部可变性，其动态投影保留原存储和来源，活跃投影会阻止销毁或替换其来源值。更复杂的类型谓词及其他声明形式的约束导出仍待扩展。

### 游标声明与推进

`cursor(T)` 和 `cursor((K, V))` 从声明推导条目类型及外层独立布局。标准库使用隐藏后端
`S`，真实 Rust `Iterator` 的 `Item = S::Item` 通过 `#[rils_associated(T)]` 或对应 tuple
映射为语言条目。方法体仍调用 `self.0.next()`；宏不按 `Iter` 类型名或集合方法名实现推进。
集合的借用/消费式方法和原生生成器输出共用声明生成的游标注册。

执行层 `NativeCursor` 提供原生元素移出、引用投影和惰性生成器三种存储来源，其 Rust 条目为
`Result<DynamicValue, String>`。只有显式 cursor 桥接会把
`Option<Result<DynamicValue, String>>` 转换为可失败的语言 `Option<T>`；语言里的
`Iter<Result<T, E>>` 仍逐项返回完整的 Result，不会把 Err 当成推进失败。
投影失败不推进借用索引；拥有型来源和生成器已取出的失败条目保持消费状态。

条目布局、借用字段索引与 tuple 布局、Option 输出描述符在创建时或首次输出时准备并复用，
每次推进不复制声明表。源替换检查和词法租约仍逐次生效，最后一个借用条目释放前仍保护来源。
显式 `next` 和 `for` 使用同一声明生成的方法实现；脚本 Iterator 继续通过解释器或 VM 调用帧执行。
适配器的预收集语义、Range 有限实例后端和字节码格式均不因此改变。

Rust 调用方使用 `NativeCursor::from_native` / `from_elements` 保留元素布局，再通过
`Value::from_cursor(iterator_type, cursor)` 发布；类型必须对应已声明的 cursor，且条目类型匹配。
旧 `OwnedIteratorValue` 及 `Value::from_owned_iterator` / `from_borrowed_iterator` 已删除。
`NativeCallContext::publish_owned_iterator` 也须显式传入迭代器类型，由标准库调用方选择返回声明。

## 所有权、引用与元数据

非 Copy 值默认 move；显式 Clone 才能复制非 Copy 负载。内联 Copy 句柄采用值语义，修改必须写回原 place。字段及分支的初始化状态参与部分 move、恢复和析构，未初始化或已移出的负载不能再次读取、移动或销毁。

Rils 的 `&T` / `&mut T` 是采用独占可变借用（Aliasing XOR Mutability）与 NLL 最后使用点释放的词法局部引用。投影保存所有者、布局路径及租约，只在操作期间短暂取得 Rust 访问权；集合结构变化、字段替换与来源 move 必须尊重存活的投影和迭代租约。

`NativeRecordCodec` 随拥有型转换和容器移动保留自定义 Native 描述符及名义声明，子值取出后仍能调用原方法；同名但身份不兼容的注册不能混用。共享可变存储成功接收新负载时，必须在释放旧值前发布新增元数据，让旧值的 Drop 回调也能观察一致状态；失败的替换不能发布候选注册。Cell 的延迟输出和原生引用写回遵守这一顺序，unit 等独立结果使用自己的转换上下文。

Rust 执行结果通过 `RilsValue` 暴露：`with_ref` / `with_native_view` 借用观察，`get_cloned` 显式克隆，`into_owned` 消费结果。底层 `Value` 可以从三类存储对象 `From` 构造，不再依赖逐标量的旧构造和读取方法。按布局访问不承诺任意 Rils 组合类型都能直接借用成同名 Rust 类型。

## 字节码与宿主契约

原生导入项保存规范符号与签名，调用指令引用导入索引；验证阶段检查索引、签名及可用实现。源码编译和字节码加载在校验完成后，由 `BytecodeModule::link` 预链接为进程内调用槽位：热路径上的整数/浮点/`str`/`string`/`slice`/游标/`Option`/`Result` 与全部 7 类标准库集合均特化为无 `Value` 装箱的 `VmOp::CallNativeRaw`（基于 `rils_native` 的 `RawNativeFn` / `RawVmContext` 零装箱 ABI，详见 [bytecode.md](bytecode.md)），其余路径通过 `LinkedNative` 复用动态桥接。Rust 函数指针、进程内槽位、对象地址和平台相关字段偏移不写入磁盘。

旧 `BuiltinId`、`rils_legacy_id`、`CallRuntime` 和 `CallIntrinsic` 调用路径已经删除。语言执行仍可为所有权、引用、控制流和基础数值运算保留专门指令；这与重新建立标准库方法 ID 分派表不同。字节码格式、语言版本与宿主 ABI 分别管理，具体版本及兼容规则以[字节码文档](bytecode.md)和编码器为准。

宿主 import 使用独立 ABI 契约。宿主 enum 保留整数宽度、discriminant、flags、变体和契约身份；VM 校验后链接已安装契约。同一契约的重建可以重绑定执行声明，不同契约或同名但不同身份的脚本声明不能混用。Rils 进程内布局也不是 C ABI，跨语言转换遵守各自的显式边界。

改动须以同源码的解释器/VM 对照验证，覆盖字节码读写、无效符号、签名不匹配、所有权失败及非 Copy 析构。合法但尚不支持的字节码语法应报告带源码范围的编译错误，不能隐式回退到 AST 执行。

## 真实剩余工作

以下为与本主题直接相关的开放项，详细范围和排期仍以 [TODO](../TODO.md) 为准：

- **专用实现继续迁入声明。** Range 的有限实例、布局、构造及方法注册已从标准库声明生成；泛型递归布局性质仍需完善。顺序运算符和集合的方法约束、Formatter 方法、派生字段遍历和格式化能力规则已统一到标准库。Range 的动态步进后端继续暂缓。
- **迭代与成员映射。** Option/Result 的已有方法已迁到通用 Bound 计划；游标推进、Iterator 默认方法、IntoIterator 通用实现及数组/切片成员映射已由声明驱动。普通自由函数的可变参数、可变 receiver 内回调及更广泛的借用字段映射仍需各自的协议扩展。
- **连续存储与集合后端。** 字节码 VM 0.5.0 已为 7 类集合接入统一 8 字节 `VmCollection` 线性后端（含 `RawHashTable` 128 位折叠乘法哈希、`RawOrderedTable` 两级 128 元素排序块与 `RawDequeBuf` 二次幂环形缓冲区）；解释器侧 `Contiguous` 存储与边界转换可继续通过 `rils run tools/rils-scripts -- benchmark sequence-*` 观察与优化。
- **泛型与回调约束。** 函数与方法参数的 Fn 系列捕获能力已接入共享前端，原生回调参数的能力要求已随声明导出并在共享调用边界检查；继续扩展类型和 impl 级别的 callable bound、声明约束的复合类型谓词。结构体固有方法的 impl、方法和存储映射约束已接入共享前端。扩展当前可失败回调桥接的语法及复杂类型转换范围。
- **opaque 子值访问。** Rust 包装内部的运行时引用遍历仍缺通用协议；递归类型参数持续变化时，更深层自定义 Native 注册也需从实际子值保留。不能通过扩大词法引用生命周期或无限展开类型来规避。
- **执行边界与调用优化。** 字节码 VM 0.5.0 已完成统一零-`Value` 线性栈帧与 `CallNativeRaw` 三层静态原生 ABI（详见 [bytecode.md](bytecode.md)）；后续继续按 [TODO](../TODO.md) 推进解释器/桥接路径精简与剩余集合/引用编译边界补齐。

新增能力应先补标准库声明及所需的通用协议，再由共享入口生成和验证。旧 Value 表示已经退出，不再以维护旧测试为由增加兼容存储或按类型、方法名重复实现的分派层。
