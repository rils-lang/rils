# Rils

共享静态分析、字节码验证和宿主直接布局请求共用泛型 struct/enum 的无限内联递归检查，保留合法的有限泛型嵌套；源码分析覆盖跨文件字段与别名。原生类型的大小依赖来自标准库声明，字节码中的标准库类型表也须匹配生成声明；递归类型的支持边界见[递归类型与布局](docs/language/05-data-types-and-collections.md#递归类型与布局)。

标准库序列存储按需解析元素布局，支持 `Vec<Node>`、递归 Map 条目及泛型参数持续变化的递归结构。字段和元素布局由不可变声明快照解析；独立取出的子布局保持有效，最后一个外部句柄释放后回收布局域。标准库声明选择连续存储后端，数组与集合按具体元素布局保存负载；`Vec<i32>` 的相邻元素步长为 4 字节，元素区为容量乘以 4。初始化与借用状态放在拥有者侧，消费式迭代接管原缓冲区。布局无需与 Rust ABI 相同；新建空集合按需分配缓冲区管理对象，构造与消费路径复用元素描述。短期读写视图内联常见索引与字段路径，较深路径按需分配；基准覆盖空容器、短序列、批量元素与不同深度的数组/序列读写，入口见 [性能测试](tools/rils-bench/README.md)。

trait 默认方法支持跨文件导入、重导出和显式覆盖；默认方法中的名称按 trait 定义模块解析。`impl api::Trait for Type` 与限定类型路径已接入共享分析，解释器、字节码编译器和 Analyzer 使用一致的声明身份。

Rils（Rust-Inspired Lightweight Script）是一门面向嵌入场景的轻量脚本语言，采用 Rust 风格语法、
显式所有权和可验证的字节码执行模型，并提供 Rust 宿主 API、静态分析器与 VS Code 支持。

旧的逐类型 `Value` 表示已移除：所有标量统一为 Native，Option/Result、tuple、数组及全部内建集合统一为 Dynamic。
本轮迁移累计删除 49 个旧变体，枚举由 52 项降至 3 项；`IndexedStorage`、`FieldSlot`、旧集合键和存储已删除。
Rust 宿主从 `rils::value` 导入构造函数，使用 `native_unit()`、`native_bool()`、`native_*()` 返回 NativeObject，再用 `Value::from(...)` 接入运行时，以 `with_ref::<T, _>()` 借用或 `get_cloned::<T>()` 显式复制读取；
sum、tuple 和数组使用 `TypedStorageContext`，空集合通过 `NativeOwnedContext::empty_collection` 提供完整类型，
元素访问使用原生布局或引用投影。集合输出与消费式迭代保留元素声明，离开原执行上下文后仍可读取用户类型。
旧接口测试已迁移或清理；后续继续收拢标准库外部的专用逻辑，并改进物理布局，完整目标和未完成项见 [TODO](TODO.md)。

IO/文件系统使用通用声明宏生成 Rust 调用桥接，结构化错误和枚举返回值直接写入声明布局；执行层从共享声明安装函数与类型。字节码保留能力授权，`std::io::Error` 的字段和错误分类模式匹配可在编译后使用。扩展方式见[声明宏文档](crates/rils_stdlib_macros/README.md)。

数值运算、整数转换和数值方法的输入/输出桥接由标准库类型族声明生成。单目 `-` / `!` 使用 `core::ops::Neg` / `Not` 的真实 trait 方法：有符号整数与浮点支持取负，bool 支持逻辑取反，全部整数支持按位取反；自定义类型可声明不同的 `Output`，泛型调用需要对应约束。
字符串方法的生成桥接直接借用原生 receiver 与字段投影，不再经 `import_receiver` 构造临时 Value；嵌套引用沿原存储读取，只有声明中的拥有型字符串参数才显式复制。通用借用读取明确区分原生视图、叶子和 Host，旧 Legacy 分支及 equality 兼容模块已删除。

Iterator::next 对独立原生 receiver 和聚合字段中的原生投影直接调用同一注册方法，不再重复读取临时 Value；可变调用修改原字段，共享投影拒绝可变访问。Clone 通过共享引用访问原生投影，投影叶子的注册 Clone 保留其原生描述符。两类入口的访问冲突返回错误。

克隆引用时保留引用的层级和身份，共享路径不能取出内部的可变引用。

字符串、数值、基础类型、有限原生实例方法和 IO 函数共用标准库 `NativeOutput` 输出转换计划，执行层旧输出协议已删除。计划按 Rust 类型缓存，Option、Result、二元 tuple、Vec、公开字段 struct/enum 和 Iter 组合原生负载，支持经 Vec/Iter 间接递归的 Rust 返回类型。嵌套迭代器保留完整类型，在推进时转换元素并传播错误，提前丢弃会释放剩余输入；计划预留与弱引用回边避免递归准备失败和计划强引用环。拥有型输入通过标准库 `NativeInput` 消费真实参数帧，支持 Option/Result、二元 tuple、Vec 及显式 `#[rils_input]` 的公开字段 struct/enum（含经 Vec 递归的类型）；共享叶子保留受检借用。数值与标量回调的旧执行层转换协议已删除，可变引用写回另行设计。性能对照可运行 `python tools/benchmark.py vm-native-number-returns`、`vm-native-string-returns` 和 `vm-native-iterator-returns`。

`Option`、`Result`、tuple 和数组的显式 Clone 按活动分支和元素调用对应的 Clone，包括嵌套用户类型的手写实现；`VecDeque` 的首尾克隆及 Hash/BTree 集合中使用上下文的克隆操作也遵循这一规则，包括 `HashMap::keys_cloned/values_cloned`。返回值须符合原有布局；克隆失败会释放已生成的负载，源值保持原有存储。

共享引用不能取出内部的可变引用。标准 `Clone::clone`、UFCS 和导入别名按实际 trait 声明检查；字节码编译器还会在模块级泛型自由函数具体实例化后检查共享投影和已知逐字段克隆。用户手写 Clone 按方法体检查。泛型方法、局部泛型函数与无法解析的类型仍有静态诊断缺口，解释器对可遍历的值保留运行时检查；opaque 标准库值及宿主对象的内部子值尚无统一遍历协议。详见[引用与所有权](docs/language/02-bindings-and-ownership.md)。

Iterator 默认方法通过原生注册表识别独立对象、词法引用和字段投影，不再为方法查找读取临时 receiver。投影上的默认方法按声明借用或消费原字段，保留迭代状态与相邻字段。
空集合类型可从后续方法实参回传到初始化表达式；Iterator 声明和执行统一使用 `Iter<T>`，VM 函数值保留签名以推导回调返回类型。

Vec、VecDeque、BinaryHeap、HashMap、BTreeMap、HashSet 和 BTreeSet 的 `Default` 统一执行标准库的真实 Rust 实现，返回空集合且不要求元素实现 Default。tuple、数组可递归调用用户 Default，类型别名的 `Alias::default()` 保留实际声明与泛型实参；用法与泛型限制见 [Default 与派生](docs/language/06-impl-generics-and-traits.md#default-与派生)。

泛型自由函数支持 `make::<bool>()`、实参推断和预期返回类型推断，函数体内可调用 `T::default()` 或 trait UFCS。泛型 impl 的关联函数与 receiver 方法、绑定方法值也按具体类型缓存实例；关联类型投影与 Iterator 默认适配函数在实例化后解析实际类型。支持递归与泛型函数值；用法和边界见 [泛型](docs/language/06-impl-generics-and-traits.md#泛型)。

泛型函数、方法和类型别名中的 `T::Item` 先按声明的 bound 确定所属 trait，再替换具体类型。即使实际类型还实现其他带同名关联类型的 trait，也不会混入候选；声明本身缺少约束或存在歧义时会报告诊断，可用 `<T as Trait>::Item` 明确归属。

跨模块 trait 契约检查保留实际声明身份，支持导入别名和重导出。参数与返回类型分别在 trait 和 impl 的定义模块中解析；不同模块的同名类型不会被视为相同类型，缺失方法等诊断定位到 impl 所在文件。

泛型 bound 的方法查找包含父 trait：菱形继承中的同一声明只计一次，不同 trait 的同名方法仍报告歧义。方法和 `T::method()` 保留真正声明它们的 trait，具体类型实现的其他同名 trait 不参与泛型调用选择；共享、可变引用 receiver 和泛型函数值沿用同一规则。显式嵌套关联投影（如 `<<T as Outer>::Item as Inner>::Item`）可在具体实例化后归约，内层歧义不会被外层遮蔽。

条件 trait impl 支持 `impl<T: Clone> Clone for Holder<T>` 和 `impl<T: Copy> Copy for Holder<T>`，具体实例的参数约束、所有字段与父 trait 由共享查询检查。泛型 struct/enum 可使用 `#[derive(Clone, Copy)]`；不满足条件的实例仍按 move 处理。泛型函数体重复读取 `T` 需要声明能推出 `Copy` 的约束，解释器、编译器和 Analyzer 共用检查结果。用户 blanket impl、`where` 和特化尚未支持。

具体 receiver 的同名 trait 方法先检查各实现的条件，再选择签名与调用目标；固有方法优先，多个可用 trait 仍须用 UFCS 消歧。具体类型的关联投影也按同一约束查询筛选，包括透明类型别名。

`string::default()`、`<string as Default>::default()` 及其类型、trait 别名也通过声明调用标准库的 Rust 实现，返回独立的空字符串。嵌套 tuple、数组和派生 Default 的字符串字段共用这一入口，字符串仍为非 Copy 值；解释器、VM 与加载后的字节码保持一致。Rust 声明 API 的 `Declaration::BuiltinType` 现在直接持有 `Type`，原 `value::BuiltinType` 枚举已移除，迁移示例见[原生调用文档](docs/stdlib-native-dispatch.md#当前迁移状态)。

全部 12 种整数和 `f32`、`f64` 的 Default 也执行标准库类型族的真实 Rust trait 方法。`i16::default()`、`<f32 as Default>::default()` 及类型、trait 别名保留具体数值类型，整数返回零、浮点返回正零；tuple、数组和派生字段使用同一声明调用，仍保持 Copy。

数值类型别名也可访问关联常量，例如 `type Number = i8; let maximum = Number::MAX;`。多层别名、导入与重导出保留实际类型，`BITS` 仍为 `u32`；常量、关联函数与 trait 方法共用标准库成员声明，Analyzer 提供对应补全和类型信息。

`Option::<T>::default()`、带类型上下文的 `Option::default()` 及 UFCS、别名调用同样执行标准库的 Rust Default，返回保留 T 类型的 None，不要求 T 实现 Default。嵌套数组、tuple 和派生字段共用此入口。

`bool::default()`、`char::default()` 和 `<() as Default>::default()` 也由标准库声明提供，分别返回 false、空字符和 unit；支持 UFCS、类型及 trait 别名，保留现有原生存储。

借用值的字面量模式匹配、Display/Debug 和 Formatter 缓冲区读取直接访问原生存储；模式绑定保留原引用，格式化不会克隆 receiver，也不会先读取成临时 Value。格式化 trait 调用支持嵌套引用，解释器与 VM 共用目标引用准备逻辑。

Formatter 方法、派生 Debug 的字段遍历与格式化能力规则统一由标准库声明提供；解释器与 VM 通过通用上下文调用脚本 trait。格式化检查保留模块内的类型和 trait 身份，并检查 impl 与方法声明的泛型约束。

HashMap/HashSet 的键操作和复制操作也按标准库方法声明检查 `Eq + Hash`、`Clone`，前端不再维护独立键类型名单。空集合构造、长度查询、清空和迭代不要求键实现这些 trait；具体条件见[集合文档](docs/language/05-data-types-and-collections.md#hashmap-与-hashset)。

引用取值统一遵守 Copy 规则，非 Copy 字符串、集合元素和 RefCell 负载不再通过读取隐式克隆。Rust 执行层可使用 `with_ref` / `with_native_view` 观察原存储，显式 Clone 才产生独立副本。

消费式绑定方法可以移入局部变量或 tuple 后调用，非 Copy receiver 保持唯一所有权；enum tuple 变体支持作为构造函数值使用。这两种调用均覆盖解释器、VM 和加载后的字节码。

声明具有原生入口的标准库关联方法也可保存为函数值，例如 `let query = HashMap::<i32, i32>::get_cloned`；支持类型别名、具体泛型实例、回调以及显式 receiver 的借用或消费。字节码复用普通函数表与原生调用入口，不改变磁盘格式；完整签名需能由显式类型参数或上下文确定。
方法调用与方法函数值按解析后的完整类型和 trait 身份选择实现，标准库类型与不同模块的同名用户类型不会仅凭短名混用方法。
同一模块内也可通过导入别名同时使用同名的用户类型与标准库类型，例如用户 `HashMap` 和 `NativeMap::<i32, i32>::new()`；构造器、嵌套泛型及函数签名保留已解析的身份。
模块内的用户 `Option` / `Result` 也遵循此规则，包含泛型 enum 和 trait impl；根作用域目前仍禁止与预置声明重名。
保存函数值或接收函数参数不会捕获当前作用域；例如保存 `RefCell::<i32>::borrow_mut` 后，可以在同一作用域接收其引用返回，仍保留引用来源与逃逸检查。

嵌套数值引用的方法调用（如 `&&i32` 的 `.abs()`）、Range Clone 的返回类型，以及完整路径 `Rc::new` 的泛型结果已贯通共享前端推导，无需额外类型标注。

解释器内建与宿主成员查找直接使用引用后的类型和原宿主声明，已删除引用读取后再解析成员的回退路径。整数与浮点生成桥接共用原生读取协议，支持组合叶子及解释器中的嵌套引用 receiver。
Vec 的专用动态分派和旧序列查询分派模块已删除；生成桥接统一处理拥有型输入、索引、原生输出和数组共享查询。标量查询保留按声明自动调用 Rust 方法体的通用桥接，新增方法无需登记名称。contains 借用元素，extend 消费源 Vec，移出元素保留 receiver 的声明上下文。
Rc/Weak 的运行时 Operation 枚举和专用适配已删除；共享句柄操作由标准库实现，生成桥接直接借用原生视图，构造、downgrade 和 upgrade 输出保留元素声明上下文。
Cell/RefCell 通过单值存储声明执行同一套标准库方法体，构造、Copy 读取、set/replace 和借用使用通用存储能力，执行层仅负责声明驱动的转换和引用组织。借用投影持有 owner、路径、租约及原 receiver 的词法来源，允许多个局部可变引用；普通替换拒绝存活租约，通过引用写入不能使子投影或集合迭代器失效。RefCell 与集合借用迭代器不再从调用上下文重建类型信息；离开原执行上下文后，字段投影、再借用和用户类型查询仍使用原存储及声明。

借用 Map 条目可以直接调用值的方法；不可变 tuple 保存的 `&mut T` 可用于修改或再借用目标字段。共享引用不能取出内部可写引用或包含它的聚合值；需要读取时可使用共享借用，同一位置仍允许多个可变引用。
VecDeque/BinaryHeap 已接入声明生成的调用桥接，执行层专用模块及借用参数克隆后 push 的旧路径已删除；堆调整和队列边界操作由标准库实现，push 消费原生元素，pop 保留元素声明，消费式迭代检查具体 receiver 类型。
执行层保留类型检查与通用调用封装，VM 的已知整数类型操作直接进入生成分派；溢出、除零及现有转换规则保持不变。
HashMap/BTreeMap、HashSet/BTreeSet 的调用分派、参数转换、receiver 检查和返回值包装由标准库声明生成；Option 和迭代器的元素布局按签名中的类型参数选择，执行层的 native_map/native_set 专用模块已删除。查找、插入、移除、有序边界查询和集合运算使用标准库原生布局算法；集合运算仅 Clone 结果所需元素。运行时提供通用布局访问、词法引用检查、用户 Clone 回调与输出上下文，其他集合实现继续迁移。

拥有型、借用型和 VM 脚本迭代器已使用 Native 注册，旧迭代器枚举分支与 Value 元素缓存已删除。原生迭代元素直接移动，空迭代器及耗尽后的 None 保留完整布局；引用来源通过子值注册继续检查。Iterator 默认方法体的部分空 Vec 类型推导尚未接通，相关测试仍失败。

引用已统一为 Dynamic 原生叶子，删除 `Value::Reference`；Rust 构造改用 `Value::from_reference`，读取句柄用 `as_reference()`。Copy 复制引用租约，宿主视图访问被引用值；容器内外保留相同的布局、身份和词法来源。

函数、闭包、绑定方法和构造器统一使用 Dynamic callable 句柄，已删除十种旧 Value 函数分支及重复的 Callable 枚举。Rust 使用 `Value::from_callable(Rc<T>)` 构造，通过 `as_callable::<T>()` 检查具体目标；消费式分发用 `into_callable::<T>()`，避免临时包装阻止非 Copy receiver 移出。类型/模块声明已迁入独立 Declaration，名称解析使用 Binding，运行时 Value 仅保留三类存储。

## 快速开始

```console
rils --version
```

运行单文件脚本：

```console
rils examples/hello.rils
```

通过 `repl` 命令进入 REPL：

```console
rils repl
```

VS Code 和 CLI 工具链发行包均携带同源的 `rils_stdlib` 声明包，供 Analyzer 索引标准库签名与定义。
自定义安装可通过 `RILS_SYSROOT` 指定包含 `packages/rils_stdlib/rils.toml` 的目录；发现顺序和
工作区加载失败的处理方式见 [Analyzer 说明](docs/analyzer.md#标准库声明包)。

Rust 标准库中的固有方法用 `#[export_rils]` 导出，trait impl 用 `#[rils_impl]` 整体导出；
导出方法默认使用原生桥接，兼容旧入口时需显式声明绑定，详见 [标准库定义说明](crates/rils_stdlib/README.md)。

函数直接返回的具体 `Option<T>` / `Result<T, E>` 已接入组合原生存储，包含实参可确定泛型的 `None` / `Err`。`?`、`match`、回调组合器和用户迭代器按所有权取出非 Clone 内容；原生描述符保留跨模块用户类型声明，嵌套 Option/Result 解码保持原生布局。`?` 按目标返回声明构造 Err；拥有型模式先确认匹配再移动负载，标签查询不要求 Clone。字节码保存参数与返回类型；旧实验性 v8 文件需重新编译。

原生 Option/Result 的借用模式直接投影活动分支的原负载，支持嵌套泛型 struct/enum、集合和局部引用，不需要 Clone。子引用保留原对象及词法来源，存活期间禁止替换父容器；释放后恢复替换。小型 Copy 容器只在需要持久子投影时转移到共享存储，数据直接移动。

Option/Result 的普通消费式方法和回调方法由过程宏按签名生成原生转换并调用标准库方法体；回调参数及结果按所有权传递，跳过回调的分支也保留完整输出类型与声明。`take/replace` 可直接访问局部、结构体字段和集合元素中的 Option，移动非 Clone 负载并保留借用保护。Rust 宿主调用这类方法使用 `call_native_owned_symbol()`，传入拥有型参数与 `NativeOwnedContext`；借用切片入口用于标签查询。取出值统一使用 `value.unwrap()` / `value.unwrap_or(default)`；旧全局函数及 `core::option` / `core::result` 中的同名函数导出已移除。IO/FS 直接返回原生 Result，保留完整类型和错误声明。模式绑定和 sum 哈希键保留原生布局；Display/Debug 直接读取组合视图与标准库注册的格式化操作，不要求复制非 Clone payload。旧 sum 变体已经删除，集合操作与迭代通过标准库声明生成的桥接调用实际方法体。

局部绑定的原生存储使用显式标注或前端推导类型；布局可解析时，未标注的用户类型 Option/Result 及嵌套元组/数组也会提升。模块类型未被导入时仍可解析布局，内部私有字段和前向声明也能参与；不同模块的同名类型按完整路径区分，`type_of` 与 VM 保持一致。类型化元组/数组初始化会递归提升内部用户类型的 Option/Result，涵盖具体泛型参数、返回值和透明别名。已建立原生布局的 Option/Result 在局部变量、字段及元组/数组元素替换时保留布局；可变引用写回使用同一消费式入口。局部变量、字段及元组/数组元素的声明操作表独立于负载保留，move 后重新赋值也可复用。整体元组/数组替换直接保留原生描述符，涵盖嵌套元素、整个负载 move 和多个可变引用依次写回，不保留旧负载。直接表达式以及 if/match 返回的 Option/Result、嵌套元组/数组也按前端推导类型提升，不要求先绑定局部变量。

前端推断、类型检查和 HIR 使用共享的声明类型解析器，保留定义模块内的完整类型路径，并展开参数、返回值及字段中的透明类型别名。嵌套模块可以遮蔽外层同名声明，函数签名与 enum 穷尽检查保留各自模块身份。标准库泛型别名的关联调用支持从结果标注和实参推断类型，包括多层别名、导入及链式结果调用。跨模块原生 Option/Result 字段替换、直接赋值 `None` 和链式泛型别名返回值在解释器、VM 与字节码加载后执行中保持一致。
独立的 [`rils_value`](crates/rils_value/README.md) crate 提供按 Rust 布局存储的原生值与类型操作注册；小型 Copy 值直接内联，其他值使用共享存储。`NativeType` 也会自动登记组合叶子布局及拥有型转换，使任意注册的 Rust 负载可移入动态组合存储再取回；执行层已在 tuple 中保留描述符上下文，兼容 HashMap/BTreeMap 的拥有型条目也直接返回原生 tuple。兼容 Map 的插入、查询、删除以及有序集合首尾查询直接返回原生 Option；集合保留输出布局和声明，删除至空或清空后仍能构造带完整类型的 None。`Range<T>`、所有标准库整数宽度、`f32`、`f64` 和 `string` 已在解释器与字节码 VM 中使用原生负载；Rust 宿主通过 `native_i16` / `Value::get_cloned::<i16>` 等对应宽度的方法构造和读取整数，浮点与字符串分别使用 `native_f32` / `get_cloned::<f32>`、`native_f64` / `get_cloned::<f64>`、`native_string` / `get_cloned::<String>`。整数与浮点方法由标准库声明生成注册，并通过类型化上下文调用 Rust 方法。`type_of(1..3)` 保留泛型参数，返回 `"Range<i32>"`。Range 的构造、Clone、比较、格式化和迭代注册均由标准库有限实例声明生成，也可使用 `Range::from_bounds(start, end)` 与 `.current()`。

原生 Option/Result、记录、enum 和 Vec 的比较直接借用活动负载与字段。`Vec`、数组和切片的 `contains(&value)` 要求元素实现 `PartialEq`，逐项调用声明的比较方法，不隐式复制内容；引用元素比较其被引用的值。基础标量比较由标准库声明生成注册，包装类型与原始标量通过安全的借用映射比较。Rust 宿主可用 `Value::try_equal()` 获取缺失注册、比较失败、已 move 字段或访问冲突等错误；`native_ops::equal` 返回 `Result<bool, String>`，Rust `PartialEq` 的 `eq` 则将错误转换为 `false`。

原生 HashMap/HashSet/BTreeMap/BTreeSet 的键查询读取原始借用值，不复制查询键；`get_cloned` 仅复制返回值。哈希集合调用声明的 `Hash` 和 `PartialEq`，有序集合和 BinaryHeap 调用 `Ord`。哈希集合目前线性扫描条目，尚无哈希索引。集合迭代和投影保留原生布局、声明上下文及借用保护；宿主可通过 `RilsValue::with_ref()` 读取叶子，通过 `with_native_view()` 读取组合负载。消费式迭代移动键和值，共享的非 Copy 值需先显式 Clone 才能独立消费。

原生数组支持索引、引用写回、共享查询和迭代；消费式迭代按需移出元素，`Vec::from(array)` 直接转移原生元素存储。索引不能移出非 Copy 元素。空数组保留完整元素声明，原生 `[T; 0]` 的 Copy 仍由 T 的能力决定；用户类型不会因字段均为 Copy 自动获得 Copy。Rust 宿主构造数组布局使用 `DynamicLayout::array(item_layout, length)`。

`Some(value)`、类型明确的 `None` 和 Option 默认值在解释器与 VM 中直接构造原生布局并消费子值，覆盖基础值、标准库容器、用户 struct/enum、函数及局部引用。数组、比较、if 分支、泛型实参和方法参数可补齐构造类型；未解析的元素类型或缺失布局报错，不回退到旧值。拥有型 `Option::or/xor` 与 `Result::ok/err` 也复用同一构造器。`Ok` / `Err` 也按完整 `Result<T, E>` 直接构造原生布局；返回声明、if/match 分支、泛型实参和 `?` 上下文可补齐两侧类型。限定路径与 `use` 别名保留构造器身份；无上下文的 `Ok(value)` / `Err(error)` 需补完整标注，非活动分支也必须有布局。剩余借用适配继续迁移。Rust 宿主可用 `RilsValue::with_native_view()` 借用组合负载，使用 `TypedStorageContext::construct_option/construct_result` 构造拥有型组合值，通过 `Value::with_native_view()` 的 Option 标签与子布局投影借用读取，不生成拥有型快照；基础值可通过 `Value::get_cloned::<i8>()`、`Value::get_cloned::<i32>()`、`Value::get_cloned::<usize>()` 和 `Value::get_cloned::<String>()` 读取。实验性 v8 的 Option/Result 构造操作数已变化，旧字节码需重新编译，格式号不变。

词法引用和函数值也有执行层注册的原生叶子布局：`Option<&mut T>`、`Result<fn(T) -> U, E>`、`Vec<fn(T) -> U>` 及包含它们的泛型记录可以参与原生组合存储。Copy 保留引用租约或函数身份，闭包的捕获状态继续共享；原生字段内的引用仍按来源检查作用域，不能因进入组合存储而逃逸。宿主声明已接入相同上下文：Option/Result、空集合、Box、Rc 和 Cell/RefCell 构造可递归组合宿主字段，保留声明的 Copy 策略与对象身份。Rust 宿主可用 `Engine::register_host_contract_types()` 和 `BytecodeHost::register_host_contract()` 安装 Manifest 类型；C API 冻结宿主契约时自动接入。`register_native_type()` 的自定义类型使用完整模块路径，默认非 Copy。

原生值 crate 已支持运行时组合的 `Option<T>`、用户结构体、tuple、定长数组、带标签变体和拥有型序列布局；执行层可从已有 struct/enum 声明解析具体泛型实例的字段偏移和变体负载。带具体标准库元素布局的 `VecDeque<T>` 与 `BinaryHeap<T>` 在解释器和 VM 的类型化局部绑定中已使用动态原生序列存储；元素有可解析布局的类型化空 `Vec<T>` 也已接入，Rust 宿主通过 `Value::with_native_view()` 查询序列长度并按索引借用元素。入队、出队、堆插入、堆弹出及清空等操作直接访问原生负载；支持 Clone 的组合元素端点克隆与容器克隆按原生布局递归读取负载。类型化局部绑定中的用户定义元素可在布局可解析时使用原生路径；构造需要完整的元素类型与可解析布局，缺失上下文时明确报错。字节码中的本模块用户结构体字段 place 已使用经过验证的声明索引，两端都按具体布局投影原生字段。独立用户 struct/enum 已按具体类型存入原生布局；容器内原生用户记录的嵌套字段与索引引用已直接沿布局路径访问 bytes，支持 RefCell、借用迭代器、tuple/array/Vec 子字段、参数与方法 receiver 写回。整数、浮点数、`string` 与 `Option<T>` 的布局工厂从标准库声明生成。整数与 `string` 方法的原生对象注册由过程宏生成；两类方法返回的 `Option<T>` 已使用原生布局；整数的 `overflowing_*` tuple 和 `try_from` Result 也直接构造原生存储，`Option<T>` 自身的方法桥接当前通过过渡适配器读取原生负载，其他类型的可执行注册及实际值迁移仍在进行中。
`VecDeque<T>` 和 `BinaryHeap<T>` 可通过 `into_iter()` 或 `for` 消费并遍历；队列保持队首到队尾的顺序，堆遍历不保证排序。集合实现 `IntoIterator`，产出的迭代器实现 `Iterator`。`Vec<T>` 的拥有型迭代接管原有元素存储，`iter()` 则借用元素并保留集合；字符串迭代按需生成下一项。

项目中的公开源码声明可通过多层 `pub use` 重导出；Analyzer 的补全、Hover、跳转和引用查找
会追踪到原声明，并隔离不同项目中的同名符号。

具备可解析分支布局的 `Result<T, E>` 已接入原生布局，包括 `Result<Option<string>, string>` 等非 Copy 组合；Rust 宿主通过 `Value::with_native_view()` 查询变体标签并借用活动负载。借用读取与 Clone 按组合布局递归处理，叶子类型仍需有对应的原生 Clone 注册。

## Rust 嵌入

执行层通过 `TypedStorageContext::construct_record/construct_tuple_variant/construct_unit_variant` 直接构造原生用户实例，共享 `NativeInstancePlace` 沿布局路径 move、恢复和借用字段；类型定义与泛型参数保存在声明元数据中。`RilsValue::field()`、`struct_name()` 与 `field_name()` 可直接读取这类实例及其引用，字段 handle 保留原 bytes 所有者；数值叶子的 `with_ref` / `into_owned` 按实际布局转换。普通脚本 struct/enum 的独立存储、泛型实例、字段 move/恢复、方法 receiver 与模式绑定已接入原生布局；enum 的 unit/tuple/record 变体保留标签、声明身份和具体类型参数。借用 enum 模式直接投影原字段，拥有型模式在整条分支匹配成功后移动绑定字段；Debug 与哈希键访问复用原生变体元数据。普通 struct/enum、标准 IO 错误及宿主 enum 构造直接复用 `TypedStorageContext::construct_record/construct_tuple_variant/construct_unit_variant`，按完整实例类型分配布局并移入字段；嵌套构造接收外层类型标注，泛型调用和返回闭包保留从实参确定的类型参数。旧 `Value::Struct` / `Value::Enum`、实例包装类型、记录字段槽位及 `compose_nominal` 已删除；Rust 宿主应使用上述原生构造器和 `RilsValue` / 原生视图。其他快照适配器继续迁移。实验性 v8 构造指令新增类型操作数，已有字节码需重新编译。用户类型只有显式实现 Copy 才可复制，字段全部为 Copy 并不会自动授予该能力。

`RilsValue::with_native_view` 可在回调内沿原生布局读取 `Option`、`Result`、record 和序列的嵌套子值，不需要把复合值转换成拥有型 `Value`；`with_ref` 仍用于已知 Rust 叶子类型。视图不能离开回调。用户 struct/enum receiver、变体字段投影、原生集合方法及借用迭代器使用原对象的检查路径；剩余适配器仍在逐步迁移。

类型化空 `Vec<T>` 在元素有可解析的标准库原生布局时使用原生序列，包括 `Option<string>`、`Result<string, string>`、元组及嵌套 `Vec<string>`。这些复合元素可用拥有型方法移入、移出，并能建立索引引用和借用迭代器；内部读取借用的非 Copy 复合元素仍受 `Value` 转换边界限制。无法解析布局的用户定义元素暂时沿用旧容器路径。`Vec<string>` 借用读取字符串时，现有 `Value` 调用边界会克隆文本；索引直接移出非 Copy 字符串仍被拒绝。

脚本中的常用拥有型容器包括 `Vec<T>`、`VecDeque<T>`、`BinaryHeap<T>`、`BTreeMap<K, V>`、
`BTreeSet<T>`、
`HashMap<K, V>` 和 `HashSet<T>`。`BinaryHeap` 是最大优先队列，使用
`push/pop/peek_cloned` 处理整数、字符或字符串优先级；`BTreeMap` 按键排序。完整用法见
[集合章节](docs/language/05-data-types-and-collections.md)。
`Vec::new()` 等零参数泛型集合构造需从类型标注或显式泛型参数确定类型，例如 `let values: Vec<i32> = Vec::new();`。
`Cell<T>::get()` 的 `T: Copy` 条件由标准库声明提供，在共享分析阶段检查；泛型调用方须声明相应 bound，Analyzer、解释器和字节码编译入口使用相同诊断。`set`、`replace` 不要求 Copy。
数组、`Vec<T>`、Map 和 Set 还提供 `iter()` 借用遍历，遍历后可继续使用原集合。数组和 `Vec<T>` 的拥有型 `into_iter()` 按 `next()` 的调用逐项移出元素。
`Iterator::next(&mut iterator)` 等显式 trait 路径调用在解释器和字节码 VM 中均可用。
Struct 和 enum 支持 `#[derive(Clone)]`、`#[derive(Copy)]`、`#[derive(Eq, Hash)]`；struct 也支持 `#[derive(Default)]`。`Clone` 逐字段调用对应 trait 实现，用户类型必须显式实现 `Copy`，并同时实现父 trait `Clone`；所有字段（enum 的所有变体）均须为 Copy，仅含 Copy 字段不会自动获得 Copy。
`Eq` / `Hash` 派生支持泛型类型并要求字段实现对应 trait；字段可包含类型别名、原生 `Option` / `Result` 和已实现相应 trait 的用户类型。组合值可用 `value.hash(&mut state)` 调用标准库 trait 方法；哈希集合通过 `Hash::hash` 和 `PartialEq` 调用用户实现；当前使用线性扫描，哈希索引仍待实现。
整数实现 `Clone`、`Copy`、`Default`、`Eq`、`Hash`、`PartialOrd` 和 `Ord`；`f32`、`f64` 实现 `Clone`、`Copy`、`Default` 和 `PartialOrd`；`string` 实现 `Clone`、`Default`、`Eq`、`Hash`、`PartialOrd` 和 `Ord`。
标准库声明 `Ordering`、`PartialEq`、`PartialOrd`、`Ord` 和 `Add/Sub/Mul/Div/Rem`。`+ - * / %` 分别使用对应的算术 trait，用户类型可指定 `Rhs` 和关联结果 `Output`；数值的运算符、方法调用与 UFCS 共享标准库实现，字符串拼接使用消费式 `Add`。`==` 和 `!=` 要求 `PartialEq<Rhs>` 并借用操作数。结构体和枚举可派生 `PartialEq`，组合值比较递归调用元素的相等实现；`Eq` 要求 `PartialEq`。`<`、`<=`、`>`、`>=` 使用 `PartialOrd<Rhs = Self>: PartialEq<Rhs>`，支持不同类型的借用比较，不可比较的值（如 NaN）使这四种比较均为 false。有序容器按声明检查 `Ord` 并执行用户自定义比较。
泛型 trait 可声明类型参数；解释器可按函数签名和捕获行为检查标准库的 `FnOnce<Args, Output>`、`FnMut<Args, Output>`、`Fn<Args, Output>` bound。字节码编译器当前会明确拒绝这组三种 bound，直到共享前端完成相同的检查。Option/Result 的 `map`、`and_then`、`or_else` 等导出方法，以及 `core::ops::apply_twice`、`combine`、`chain` 等导出自由函数，已可在解释器和字节码中调用 Rils 函数或闭包；`Option::filter` 还可把共享引用交给谓词。回调错误保留源码位置。

实现 `Iterator` 的 Rils 类型只需声明 `Item` 并实现 `next`，可使用或重写标准库 trait 中定义的默认方法；解释器和字节码均从这些方法体执行，元素类型从关联类型 `Item` 解析。它还会自动实现 `IntoIterator`，`into_iter()` 返回自身，可直接用于 `for`。

内建 `Box<T>` 使用 `Box::new(value)` 构造；需要显式类型参数时可写 `Box::<T>::new(value)`，消费后通过 `into_inner()` 取回值。内部字段是私有的，不能用 `Box { value: ... }` 构造。

```rust
let value: i32 = rils::eval("1 + 2 * 3")?.get_cloned()?;
let module = rils::compile("let value = 40; value + 2")?;
let value: i32 = module.execute()?.get_cloned()?;
```

`eval`、`Engine::eval` 与字节码 `execute` / `call` 返回 `RilsValue` 句柄。
宿主可用 `with_ref::<T, _>(|value| ...)` 临时借用，用 `get_cloned::<T>()` 显式克隆，
或用消耗句柄的 `into_owned::<T>()` 移出拥有型结果。移出失败会把句柄连同错误返回。
目前类型化借用和移出覆盖基础标量与字符串；脚本结构体可用 `field(index)` 获取保持原对象存活的字段引用句柄。
动态组合值的类型化视图仍在迁移中。

解释器与字节码 VM 默认允许 1024 层脚本调用。嵌入方可通过
`Engine::set_max_call_depth` 或 `BytecodeModule::execute_with_limits` 配置调用深度和指令步数预算；
超过预算会返回运行时错误，不会继续递归直到宿主线程栈溢出。

字符串形式的 `eval` 和 `compile` 不会隐式访问文件。多文件加载、项目配置与预编译字节码分别参见
[项目模型](docs/project.md)和[字节码设计](docs/bytecode.md)。

## Unity 嵌入

Unity 项目通过独立的 [RilsForUnity](https://github.com/rils-lang/RilsForUnity) 包接入。Editor 会把
`.rils` 源文件导入为经过验证的字节码资产，并为其中的 `RilsBehaviour` 实现生成可挂载入口；在场景中
添加 `RilsBehaviour` 组件并指定对应入口资产，即可由 Unity 生命周期驱动脚本。Player 只加载字节码，
不需要携带 Rils 源码或 Rust 工具链。

当前集成面向 Unity 2022.3 LTS 和 Windows x86_64。Unity API 调用必须位于创建运行时的主线程；
跨边界目前支持基础标量、UTF-8 字符串、固定布局 Unity 值类型、真实 enum 与 session 绑定的 Unity
对象句柄；集合仍需通过宿主 API 或自定义绑定转换。
安装、脚本模板和生命周期示例参见
[RilsForUnity 使用说明](https://github.com/rils-lang/RilsForUnity/blob/main/Packages/com.rils-lang.rils-for-unity/README.md)，
底层对象所有权与线程边界参见 [Unity 互操作边界](docs/unity-interoperability.md)。

## 文档

- [可运行示例](examples/README.md)
- [安装与环境包](docs/installation.md)
- [语言手册](docs/language/README.md)
- [项目模型](docs/project.md)
- [项目依赖与打包](docs/project-dependencies-and-packaging.md)
- [Rils 库产物](docs/library-artifacts.md)
- [编译器架构与迁移边界](docs/compiler-architecture.md)
- [开发与测试](docs/testing.md)
- [Analyzer 与编辑器能力](docs/analyzer.md)
- [字节码设计](docs/bytecode.md)
- [发布与分支流程](docs/release-process.md)
- [C API 与 Host Manifest](docs/capi/README.md)
- [Unity 互操作边界](docs/unity-interoperability.md)
- [示例程序](examples)
- [VS Code 插件](editors/vscode-rils)
- [未来规划与待办](TODO.md)
- [变更日志](CHANGELOG.md)

当前代码处于 `0.4.0` 阶段，适合语言实验、工具开发和受控宿主嵌入。Unity、UE 等引擎集成由
各自独立的插件工程维护，不属于 Rils 核心仓库的版本标准。

标准库导出保留数组的元素类型与 `const N: usize` 长度约束。IO 的 `write` / `write_line`
使用 `T: Display`，支持内建值和用户定义的 `Display` 实现；未实现该 trait 的类型会被拒绝。
参见[泛型签名](docs/language/06-impl-generics-and-traits.md)与[IO 输出](docs/language/08-modules-and-standard-library.md)。
