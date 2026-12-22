# Changelog

本文档记录 Rils 的用户可见变化和升级注意事项。尚未正式发布的内容始终放在最上方的
`Unreleased`；正式版本按 SemVer 从新到旧排列。

## Unreleased

### Breaking Changes

- **引入 Rust 风格显式 `mod` 模块树、`lib.rils` / `main.rils` 包根语义与外部依赖直接按包名访问（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）。**
  - **显式 `mod` 树与可见性封装**：移除 `rils.toml` 项目中对外部 `mod foo;` 声明的禁止规则以及按目录自动挂接所有文件的隐式行为；子文件须由父模块通过 `mod foo;` / `pub mod foo;` / `pub(crate) mod foo;` / `pub(super) mod foo;` / `pub(in ...) mod foo;` 显式纳入模块树，模块可见性完全由该声明决定（支持私有 `mod internal;` + `pub use crate::internal::Item;` 门面导出模式）。文件查找统一采用 Rust 2018 规则（包根搜索 `<name>.rils` / `<name>/mod.rils`，`foo/mod.rils` 搜索 `foo/`，`foo.rils` 搜索 `foo/`，内联 `mod a { mod b; }` 搜索 `a/`），并对缺失、同名双文件歧义、循环加载与误将 script 当模块加载报告明确错误。
  - **包根顶层作用域与双目标支持**：`lib.rils`（或 `[lib].path`）与 `main.rils` 直接作为包的顶层根作用域，不再生成 `lib` 或 `main` 子模块；每个路径依赖包必须提供 `lib.rils`（或 `[lib].path`），其 `main.rils` 与未挂接文件绝不向消费方暴露。双目标项目（同时包含 `lib.rils` 与 `main.rils`）运行 `main.rils` 时自动将自身库挂载为 `<project.name>`，而 `rils library compile` 仅打包 `lib.rils`。
  - **包根隔离与外部包直接命名**：`crate::` 与 `super::` 严格限定在当前所在包的包根内（依赖包内 `crate::` 始终指向该依赖包根，包括依赖的 `prelude.rils`，且 `super::` 不可越过包根）；消费方直接以 `<dep>::...` 访问外部依赖（不再允许 `crate::<dep>::...`，遇到旧写法会报告明确迁移诊断），主包根亦禁止声明与直接依赖同名的模块。
  - **`rils_project` Rust API 变更**：移除扁平隐式模块索引 `ProjectFile`、`Project::modules()`、`Project::module()` 与 `Project::module_for_file()`，新增 `Project::{lib_root, bin_root, has_lib, has_bin, source_files, all_source_files, contains_source_file}`、`ProjectDependency::{lib_root, source_files}`、`ParentModuleKind`、`ModuleFileLookup` 与 `resolve_child_module_file`。
- **固有 `impl` 方法默认私有，支持 Rust 风格可见性修饰符。**
  - 固有 `impl` 内的方法与关联函数现支持 `pub`、`pub(crate)`、`pub(super)`、`pub(self)` 与 `pub(in 路径)`；未标注可见性的裸 `fn` 现仅在声明所在模块及其子模块内可见，跨模块调用、关联路径访问或提取函数值须显式标注公开或受限可见性（trait 声明与 trait `impl` 中的项仍禁止书写可见性修饰符，并始终继承对应 trait 与目标类型的可见性）。
- **CLI 移除隐式 `rils <path>` 与裸 `rils` 执行入口，要求显式指定子命令。**
  - `rils` 后的首个位置参数现严格作为子命令（`run`、`compile`、`verify`、`repl`、`library`、`host-manifest`）解析；执行脚本、项目或字节码须使用 `rils run`，输入未知子命令（如 `rils new`）现直接报 `unrecognized subcommand` 错误，不再被当作字节码路径读取。`--print-result` 亦收拢为 `rils run` 的专用选项。
- **`Iterator::any`、`Iterator::all`、`Iterator::find` 与 `Iterator::position` 接收者改为 `&mut self`。**
  - 以上四个短路查询方法与新加入的 `Iterator::find_map` 一并对齐 `Iterator::next`/`Iterator::nth` 及 Rust 标准库签名，在短路返回后允许继续消费同一迭代器的剩余元素，不再强制消费并销毁整个迭代器。
  - 对临时表达式调用（如 `[1, 2, 3].into_iter().any(pred)`）仍通过自动可变借用保持直接可用；对具名不可变局部迭代器调用或以按值形式通过 UFCS 调用（如 `Iterator::any(it, pred)`）现会在编译期拒绝。
- **`Option::expect`、`Result::expect` 与 `Result::expect_err` 的消息参数改为 `&str`。**
  - 以上三个方法不再要求传入拥有型 `string`，改为接收只读字符串切片 `&str`（同时支持字符串字面量与 `&string` 自动强制），与 `std::fs` 及字符串/集合只读 API 对齐，避免为错误提示额外堆分配。
- **引入 Rust 风格 `&str` 字符串切片，字符串字面量默认类型改为静态 `&str`。**
  - 新增 unsized 内建类型 `str` 与共享切片引用 `&str`；所有字符串字面量 `"..."` 默认类型为静态 `&str`（`Copy + Clone`，零堆分配，可用于 `const`/`static`、顶层绑定、`match` 模式、函数返回与闭包捕获）。
  - 拥有型 `string` 不再由裸字面量隐式产生，需通过 `"lit".to_string()`、`string::from("lit")`、`string::new()` 或新内置宏 `format!(...)` 构造；`string` 拼接改为 `string + &str`（也接受 `string + &other_string`），并支持 `string == &str` / `&str == string` 与 `PartialOrd` 跨类型比较。
  - 原 `string` 上的只读查询与切片方法迁至 `core::str::str`（`len`/`is_empty`/`contains`/`starts_with`/`ends_with`/`find`/`rfind`/`trim*`/`strip_*`/`split_once`/`get`/`split`/`lines`/`chars`/`bytes`/`replace`/`repeat`/`to_lowercase`/`to_uppercase`/`to_string`），对 `&str` 与拥有型 `string` 均可用；其中 `trim*`/`strip_*`/`split_once`/`get` 返回零拷贝 `&str`（`Option<&str>` / `Option<(&str, &str)>`），`split`/`lines`/`chars`/`bytes` 返回仅绑定 receiver 借用来源的零拷贝迭代器（`Iter<&str>` / `Iter<char>` / `Iter<u8>`，按 Rust 借用语义禁止在迭代器存活期间移动、修改或逃逸局部 `string`，并在最后使用点经 NLL 自动释放）。
  - 拥有型 `string` 新增 `new()`、`from(&str)`、`as_str(&self) -> &str`、`push(&mut self, char)`、`push_str(&mut self, &str)`、`clear(&mut self)`；`&string` 在参数、带标注 `let`、赋值与返回位点自动强制为 `&str`。
  - `std::fs` 路径与写入参数改为 `&str`；`HashMap`/`BTreeMap`/`HashSet`/`BTreeSet` 的 `string` 键查询/删除接口改为按 `KeyRef` 接受 `&str`（同时接受 `&string`）实现零分配查找；禁止裸 `str`、`&mut str`、解引用 `*s` 及在非泛型 struct/enum 中直接声明 `&str` 字段。
  - Host Manifest（JSON 与二进制 v5 tag `19`）与强类型 Rust 宿主 API 新增 `&str` 支持：`TypedFn` 的 `&str` 现映射为 Rils `&str`（传入 Rils `string` 请使用 `String`），新增 `RefStr` 用于 `register_typed` 与 `TypedFn` 返回值。
- **独占可变借用语义（Rust 风格 Aliasing XOR Mutability）。**
  - `&mut T` 改为独占可变引用且不再实现 `Copy` / `Clone`（`&T` 继续为 `Copy + Clone`）；同一 place 在同一存活区间内只能存在任意多个 `&T` 或至多一个 `&mut T`，借用存活期间禁止通过冲突路径读、写、移动或再次借用。
  - 引入基于逆向活跃性分析的 NLL 最后使用点释放（并同步在 MIR/VM 与解释器生成提前 `DropLocal`/槽位清理以归还运行时租约）、函数参数/带标注 `let`/赋值/`return`/`match` 的隐式 reborrow、结构体与元组不相交字段拆分借用（数组与 `Vec` 索引按保守冲突处理），以及非消费式 `BytecodeProjection::Deref`（tag 4）解引用投影。
- **统一 Rils 生态文件后缀为 `rils*` 前缀，并同步更新二进制 Magic 头。**
  - 预编译字节码模块后缀由 `.rilbc` 统一为 `.rilsbc`（Magic 由 `RILBC\0\0\0` 更新为 `RILSBC\0\0`）。
  - Host Manifest 二进制契约后缀由 `.rilhm` 统一为 `.rilshm`（`HOST_MANIFEST_MAGIC` 由 `RILHOST\0` 更新为 `RILSHM\0\0`；项目默认扫描目录改为 `.rils/manifest/**/*.rilshm`，默认候选文件改为 `.rils/host.rilshm`、`host.rilshm`、`rils-host.rilshm`，VS Code 插件监听 `**/*.rilshm`）。
  - 增量编译 MIR 缓存后缀统一为 `.rilsmir`（Magic 为 `RILSMIR\0`），与源码 `.rils` 及库产物 `.rilslib`（Magic `RILSLIB\0`）保持一致。
- **结构化数值转换错误类型与整数 `try_from` 签名变更。**
  - 新增 `core::num` 模块及零堆分配 `Copy + Clone + PartialEq + Eq + Display + Debug` 枚举 `core::num::TryFromIntError`（`Underflow` / `Overflow`）与 `core::num::TryFromFloatError`（`Nan` / `Infinite` / `OutOfRange`）。
  - 12 种整数类型的 `T::try_from(value)` 返回类型由 `Result<T, string>` 改为 `Result<T, core::num::TryFromIntError>`（`Result` 本身现满足 `Copy`，字节码 VM Tier 1 快路径零堆分配）。
- **收窄 `rils_runtime`（及根 `rils` crate）与 `rils_execution` 公共导出边界。**
  - `rils_runtime::value`（及 `rils::value`）不再整模块重导出 `rils_execution::value` 内部子模块与 AST/解释器/VM 内部类型，改为仅公开 18 个标量与字符串构造器（`native_bool`、`native_unit`、`native_char`、`native_string`、`native_i8..isize`、`native_u8..usize`、`native_f32`、`native_f64`）。
  - `rils_runtime::analysis` 移除未对外承诺的前端内部语义类型 `DefMap`、`DefinitionData`、`ResolvedCall` 与 `TypeckResults`，保留 `DocumentAnalysis`、`AnalysisDiagnostic`、`DiagnosticSeverity`、`InlayTypeHint`、`SymbolKind`、`SymbolOccurrence`、`analyze` 与 `analyze_with_host`。
  - `rils_execution` 移除重复公开的 `declaration` 模块（统一由 `value::{Declaration, Binding}` 提供）与内部专用导出（`BorrowedIndexedIteratorValue`、`IndexedIteratorStorage`、`formatting::{finish_rendered, format_arguments_with}`、`numeric::float_binary_typed`、`runtime_builtins::test_partial_order`），并将供 `rils_runtime`/`rils_bytecode` 共享的底层执行子模块标记为 `#[doc(hidden)]`。
- **`.rilsbc` 磁盘格式升级至 v9（`BYTECODE_LANGUAGE_VERSION = 0.5.0`）。**
  - 新增必选去重无环规范类型表段 `SECTION_CANONICAL_TYPES = 9`，函数元数据（`register_types`、`local_types`、`parameter_types`、`return_type`、`captured_locals`）、原生导入签名及构造指令统一引用具体规范 `TypeId`。
  - 新增类型化指令 `DropRegister`（53）、`NumericUnary`（54）、`FloatBinary`（55）、`ReadTag`（56）、`ProjectField`（57）、`SwitchTag`（58）、`CoerceStr`（59）、`CoerceSlice`（60）、`ProjectElement`（61）、带源类型的 `Cast { from, target }`（42）、`Type::Str`（类型表 tag 23 / 规范类型 tag 15）、`TupleField` 投影（3）及 `Deref` 投影（4）；移除 `ApplyStorage`（47）、`Move`（17）、`MatchPattern`（35/52）、`BindPattern`（36）及 `HirPattern` 磁盘编码。
  - 所有既有 v8 `.rilbc`、旧 `.rilhm` Host Manifest、Unity `.bytes` 与内嵌旧字节码的 `.rilslib` 须从源码/JSON 重新生成。

### Migration

- **显式 `mod`、包根与外部依赖路径迁移：**
  - 在多文件项目的 `main.rils` / `lib.rils` 及父模块中为需要加载的子文件显式添加 `mod <name>;` 或 `pub mod <name>;`（仅对内部使用并通过 `pub use` 重导出的实现模块保留私有 `mod` 即可）。
  - 为作为路径依赖或执行 `rils library compile` 的库项目添加 `src/lib.rils`（或配置 `[lib].path`），在其中通过 `pub mod ...;` / `pub use ...;` 声明公开 API；若依赖包有 `prelude.rils`，将其中的 `pub use crate::<dep>::...` 改为 `pub use crate::...`。
  - 将消费方代码中引用外部依赖的路径从 `crate::<dep>::...` 改为 `<dep>::...`（例如 `use color::parse_color;`）。
  - 若有字节码裁剪 `--keep-export` 或宿主按名调用引用了旧的 `main::fn_name` / `lib::fn_name`，改为顶层名称 `fn_name`。
- **固有 `impl` 方法可见性迁移：** 为需要跨模块调用或提取函数值的固有 `impl` 方法与关联函数补充 `pub fn`（或 `pub(crate)` / `pub(super)` / `pub(in ...)`）；同模块与子模块内的私有辅助方法无需修改。
- **CLI 显式子命令迁移：** 将 `rils <path>` 改为 `rils run <path>`，将项目目录下的裸 `rils` 改为 `rils run`，将 `rils --print-result ...` 改为 `rils run --print-result ...`（全局 `--max-steps` 仍支持置于子命令前后）。
- **`Iterator::{any, all, find, position}` 接收者迁移：** 若在具名局部迭代器上调用这些方法，请将绑定改为 `let mut it = ...;`；若使用 UFCS 路径调用，请将 `Iterator::any(it, f)`（及 `all`/`find`/`position`）改为传递可变引用 `Iterator::any(&mut it, f)`。临时迭代器链式调用（如 `v.iter().any(f)`）无需修改。
- **`Option::expect` / `Result::expect` / `Result::expect_err` 参数迁移：** 将调用处的 `.expect("msg".to_string())` / `.expect_err("msg".to_string())` 直接简化为 `.expect("msg")` / `.expect_err("msg")`；若消息来自已有的拥有型 `string` 变量，请改为传递共享借用 `&msg`。
- **`&str` 字符串字面量与拥有型 `string`：**
  - 仅用于只读传递、格式化、模式匹配、常量/静态配置或错误消息的参数、返回值与 `const`/`static` 推荐改用 `&str`（例如 `fn log(msg: &str)`、`Result<T, &str>`、`const NAME: &str = "rils";`）。
  - 需要构造或存入结构体/集合的拥有型 `string`（例如 `struct User { name: string }`、`Vec<string>`、`HashMap<string, V>` 的 `insert` 键、以及测试非 `Copy` 所有权移动的场景）请将字面量改为 `"value".to_string()`、`string::from("value")` 或 `format!(...)`。
  - 字符串拼接将 `"a" + "b"` 改为 `format!("{}{}", a, b)` 或 `"a".to_string() + "b"`；`s1 + s2`（两侧均为 `string`）改为 `s1 + &s2` 或使用 `s1.push_str(&s2)`。
  - `std::fs::*` 与 `HashMap`/`BTreeMap`/`HashSet`/`BTreeSet` 查找可直接传 `"lit"` 或 `&owned_string`，无需再 `.clone()`；使用 `TypedFn` 调用接收 Rils `string` 的脚本函数时将 Rust 参数类型从 `&str` 改为 `String`，对接 Rils `&str` 时使用 `&str` 或 `RefStr`。
- **独占可变引用与 NLL：**
  - 将同一 place 上重叠的多个 `&mut` 改为顺序借用（借助 NLL，前一个 `&mut` 最后一次使用结束后即可再次 `&mut`）、显式/隐式 reborrow（如 `let r2: &mut T = r1;` / `let r2 = &mut *r1;`），或拆分为结构体/元组的不相交字段借用（`&mut p.x` 与 `&mut p.y`）。
  - 不要把 `&mut T` 传给要求 `T: Copy` 或 `T: Clone` 的泛型函数；从 `&mut &mut T` 或 `&mut (&mut T, ...)` 借出内部可变引用时，显式标注目标类型（`let r: &mut T = *outer;`）或使用 `&mut **outer` 执行 reborrow。
- **数值转换错误类型：** 将匹配或处理 `T::try_from(...)` 失败分支的脚本从 `string` 改为 `core::num::TryFromIntError`（可按 `TryFromIntError::Underflow` / `TryFromIntError::Overflow` 匹配、`==` 比较或通过 `Display`/`Debug` 格式化）；从 `f32`/`f64` 安全转整数改用 `T::try_from_f32` / `T::try_from_f64` 并处理 `core::num::TryFromFloatError`。
- **Rust 嵌入公共导出：** 宿主构造原始值继续使用 `rils::value::native_*` 或强类型 `TypedFn`/`IntoRilsSlot`/`FromRilsSlot`；如有直接依赖内部 `rils::value::*` 子模块或 `rils::analysis::{DefMap, TypeckResults, ...}` 的工具代码，请改为直接依赖对应内部 crate（如 `rils_frontend`）或迁移至公开的 `RilsValue` / `DocumentAnalysis` API。
- **预编译产物与 Host Manifest：** 使用 `0.5.0` 工具链重新编译所有字节码（输出后缀改为 `.rilsbc`）、`.bytes`、含字节码的 `.rilslib` 以及二进制 Host Manifest（后缀改为 `.rilshm`，并更新 `rils.toml`、`rils.hostManifest.path` 和脚本中引用的 `.rilhm`/`.rilbc` 路径）。

### Added

- **新增 Rust 风格匿名闭包表达式与 `move` 捕获（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）**：
  - 支持 `|x| expr`、`|| expr`、多参及尾随逗号、`|mut x|`、显式参数/返回类型标注 `|x: T| -> R { ... }` 与 `move |...| ...` / `move || ...` 表达式（`move` 新增为硬关键字）；无捕获闭包可直接作为 `fn(...) -> ...` 使用，捕获闭包继续沿用自动推断的 `Fn` / `FnMut` / `FnOnce` 能力约束。
  - **上下文参数/返回类型推导**：在 `let` 类型标注、普通/泛型函数与方法回调（如 `items.iter().map(|item| item.to_string()).collect()`、`filter`、`fold`、`sort_by`、`retain`、`Option::map`、`Result::map_err`）处自动从期望签名推导未标注参数与返回类型，独立未推导参数给出明确静态诊断。
  - **精确自由变量捕获与 `move` 隔离**：匿名闭包按实际捕获的自由变量而非整个词法作用域检查局部引用限制（外层未捕获的 `&T` / `&[T]` 不再阻碍无引用捕获闭包，同时仍严格禁止捕获局部引用、允许捕获静态 `&str`）；`move` 闭包在创建时移入非 `Copy` 绑定（并在所有权检查中标记外层已移动）或为 `Copy` 值创建独立快照与独立 `CaptureCell`（循环内创建的多个 `move` 闭包互不干扰）。
  - 同步补齐 `rils-analyzer`（未标注闭包参数 inlay hints、hover、跳转、重命名与静态诊断）与 VS Code TextMate `move` 关键字高亮，并简化 `examples/cli` 中的参数转换代码。
- **新增零拷贝切片区间索引 `&xs[start..end]` / `&mut xs[start..end]` 与子切片便捷方法（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）**：
  - 支持对 `Vec<T>`、固定数组 `[T; N]`、切片 `&[T]`/`&mut [T]` 以及实现 `Deref`/`DerefMut` 的包装类型使用半开区间 `start..end` 执行零拷贝子切片（无后缀整数字面量自动推导为 `usize`，裸 `xs[start..end]` 按值使用在静态阶段拒绝，越界或 `start > end` 返回运行期错误；字节码 VM 经 Tier 1/2 指针偏移 O(1) 执行，不发生堆分配或元素拷贝）。
  - 为 `[T]`、`Vec<T>` 与 `[T; N]` 新增 `subslice(Range<usize>) -> Option<&[T]>`、`subslice_mut(Range<usize>) -> Option<&mut [T]>`、`split_first() -> Option<(&T, &[T])>`、`split_last() -> Option<(&T, &[T])>` 与 `split_at(usize) -> (&[T], &[T])`（`[T]` 另提供底层 `slice` / `slice_mut`），并导出 `Range::end(&self) -> T`；同步将 `examples/cli`、`examples/minigrep` 与 `tools/rils-scripts` 的命令行参数接收签名迁移至 `&[string]`，移除转发参数时的手动克隆循环。
- **补齐 `?` 运算符载体一致性静态检查与 `Option<T>?` 传播支持（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）**：
  - 静态类型检查与编译器现严格禁止混用 `Option` 与 `Result` 的 `?` 控制流（如在返回 `Option<T>` 的函数中对 `Result` 使用 `?`，或在返回 `Result<T, E>` 的函数中对 `Option` 使用 `?`），并统一拒绝在函数外、非 `Result`/`Option` 操作数或返回类型不匹配的函数中使用 `?`（解释器、字节码编译器与 `rils-analyzer` 行为一致）。
  - 新增 `Option<T>?` 在返回 `Option<U>` 的函数中的空值早退传播支持（HIR 降低为 `match` 匹配，不改变 `.rilsbc` v9 磁盘格式；解释器与字节码 VM 语义一致）。
- `rils-analyzer` 与 VS Code 插件新增 Rust 风格 Markdown 文档注释支持（`///` 外部文档注释与 `//!` 内部文件/模块/包根文档注释）：
  - 支持函数、固有与 trait 方法、`struct`、`enum`、`trait`、`type` 别名、结构体字段、枚举变体、`const`/`static`、用户宏、模块（合并 `mod` 外侧 `///` 与目标模块内侧 `//!`）以及外部依赖包根（`lib.rils` 顶部 `//!`）；自动跳过单行与多行 `#[...]` 属性、排除 `////` 注释与局部 `let`/参数，并按 Rustdoc 公共缩进规则保留 Markdown 标题、列表与代码块。
  - 在同文件、跨文件、`pub use` 重导出及外部依赖包场景下，全面接入 Hover、补全（未限定、限定路径、点号成员/字段/trait、记录字面量字段、关联路径）与签名帮助；VS Code TextMate 语法同步高亮 `///` 与 `//!`（并排除 `////`）。
- 新增整数与布尔位运算符 `&`、`|`、`^`、`<<`、`>>` 及对应 `core::ops::{BitAnd, BitOr, BitXor, Shl, Shr}` trait（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）：
  - **词法与 Rust 优先级**：新增 `^` 词法标记，保持 `<`/`>` 单标记并在表达式移位解析时按相邻 span 拼接 `<<`/`>>`（不破坏嵌套泛型 `Vec<Option<i32>>` 与 UFCS），优先级按 Rust 规则置于比较运算与加减之间（`<<`/`>>` > `&` > `^` > `|`）。
  - **全宽度整数与 `bool` 实现**：全部 12 种整数类型实现 `BitAnd`/`BitOr`/`BitXor` 与检查式 `Shl<u32>`/`Shr<u32>`（移位量无后缀字面量自动推导为 `u32`，移位量 `>= BITS` 统一报告 `integer overflow`），`bool` 实现非短路 `BitAnd`/`BitOr`/`BitXor`；同步补齐一元 `!` 对整数的期望类型传播（`let x: u8 = !0;`）、VM 跨宽度移位与 `bool` 位运算零装箱快路径、VS Code TextMate 语法高亮，并用原生位运算符简化 `tools/rils-scripts` 中的纯 Rils SHA-256。
- 补充浮点超越数学方法与标准错误输出宏（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）：
  - **`f32` / `f64` 超越与幂运算方法**：新增 `ln`、`log2`、`log10`、`exp`、`exp2`、`powf` 与 `powi(self, n: i32)`，解释器、字节码 VM（Tier 1 零装箱快路径）与 Analyzer 补全保持一致。
  - **`eprint!` / `eprintln!` 宏与独立 stderr 输出通道**：新增内置格式化宏 `eprint!` / `eprintln!`（对应 `std::io::eprint` / `std::io::eprintln`，受 `"std::io"` 能力门控，默认输出至 `stderr`），并为 `Engine` 与 `BytecodeHost` 新增 `set_error_output_handler` / `reset_error_output_handler`（同时补齐 `BytecodeHost::reset_output_handler`），允许宿主独立捕获标准输出与标准错误。
- 将仓库辅助脚本 `benchmark`、`generate-test-suites`、`release-rils` 与 `release-vscode` 统一收拢至 `tools/rils-scripts`（`rils run tools/rils-scripts -- <SUBCOMMAND>`），补齐 Rils 自测覆盖并移除冗余 Python 入口（`tools/benchmark.py`、`tools/benchmark_lib/`、`tools/release-rils.py`、`tools/generate-test-suites.py`、`tools/test_suites.py`、`tools/release-vscode.py` 及对应旧 Python 测试），同步更新 CI 与文档引用。
- 补齐 4 项核心语言易用性能力（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）：
  - **记录字面量字段初始化简写**：结构体与枚举记录变体构造支持 `Point { x, y }` 简写（在 `if` / `while` / `for` / `match` 头部自动消歧，不与块体冲突）；`rils-analyzer` 同步支持简写重命名展开（改字段或改局部变量分别自动展开为 `new_f: x` / `x: new_v`）与字段补全去重。
  - **无后缀整数字面量上下文推导修复**：修复 `Expr::Binary` 比较与算术提前默认化为 `i32` 的问题，并补齐索引/二元/一元期望类型传播，`let mut i = 0; while i < vec.len() { i = i + 1; }` 与延迟约束循环均无需再手写 `0usize` / `1usize`。
  - **集合引用级 `IntoIterator`**：为 `&Vec<T>`/`&mut Vec<T>`、`&[T; N]`/`&mut [T; N]`、`&HashMap<K, V>`/`&mut HashMap<K, V>`、`&BTreeMap<K, V>`/`&mut BTreeMap<K, V>`、`&VecDeque<T>`/`&mut VecDeque<T>`、`&HashSet<T>`、`&BTreeSet<T>` 与 `&BinaryHeap<T>` 实现借用式 `IntoIterator`，支持直接 `for x in &col` / `for x in &mut col` 并在循环期间强制借用检查。
  - **`?` 自动 `core::convert::From` 错误转换**：当操作数错误类型 `E_in` 与函数返回错误类型 `E_out` 不同时，静态检查验证 `E_out: From<E_in>`，HIR/VM 与解释器自动调用 `<E_out as From<E_in>>::from`（同类型仍保留单指令 `TryResult` 快路径）；标准库同步新增 `From<std::io::Error> for string` 与 `From<std::env::VarError> for string`。
- CLI `rils run` 默认通过字节码编译与 VM 执行 `.rils` 源码与项目目录（显著提升脚本运行吞吐），同时新增 `rils run --interpreter` 保留 AST 参考解释器入口；同步补齐实战高频语法与标准库能力（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）：
  - **语法便利性**：函数、方法、trait 方法与 `fn(...)` 函数类型参数列表支持尾随逗号；`match` 分支支持直接书写裸 `return [expr]`、`break [expr]` 与 `continue`（无需再外包 `{ ... }`）。
  - **`std::env` 运行期平台信息与 `current_exe`**：新增主机无关、运行期按执行机求值的 `std::env::{os, family, arch, exe_suffix, dll_prefix, dll_suffix, dll_extension} -> string`（不固化到 `.rilsbc` 中、在沙箱宿主下仍可调用），以及受 `"std::env"` 门控的 `std::env::current_exe() -> Result<string, std::io::Error>`。
  - **`std::fs::{read, copy, remove_dir_all}` 与 `Command` `&PathBuf` 兼容**：新增受 `"std::fs"` 门控的原始字节读取 `std::fs::read(&str) -> Result<Vec<u8>, std::io::Error>`、文件复制 `std::fs::copy(&str, &str) -> Result<u64, std::io::Error>` 与递归删目录 `std::fs::remove_dir_all(&str) -> Result<(), std::io::Error>`；`std::process::Command` / `Child` 的文本参数统一兼容 `&PathBuf`。
- 新增 `core::path`、`std::path` 跨平台词法路径模块与 `std::fs` 路径探测辅助函数（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）：
  - **`core::path::PathBuf`（重导出于 `std::path::PathBuf`，主机无关、运行期自适应执行平台）**：纯词法 UTF-8 路径类型，按实际执行 OS（Windows / Unix）规则工作而不在 `.rilsbc` 编译期固化平台；实现 `Clone + Default + PartialEq + Eq + PartialOrd + Ord + Hash + Display + Debug + core::ops::Deref<Target = str> + From<&str> + From<string>`（及 `From<PathBuf> for string`），按组件比较相等/排序/哈希，并支持 `&PathBuf` 自动解引用强制为 `&str`（可直接传给 `std::fs::*` / `std::process::Command::new` 及调用 `str` 方法）。提供 `new`、`as_str`、`into_string`、`is_empty`、`push`、`pop`、`set_file_name`、`set_extension`、`clear`、`join`、`with_file_name`、`with_extension`、`parent`、零拷贝 `&str` 切片查询 `file_name` / `file_stem` / `extension`、`is_absolute`、`is_relative`、`has_root`、`starts_with`、`ends_with`、`strip_prefix`、`components` 与 `ancestors`。
  - **运行期分隔符函数**：新增 `std::path::main_separator() -> char` 与 `std::path::is_separator(ch: char) -> bool`（均为 `BuiltinBackend::Runtime`，在沙箱宿主下仍可调用）。
  - **`std::fs` 路径探测扩展（受 `"std::fs"` 能力门控）**：新增 `std::fs::is_file(&str) -> bool`、`std::fs::is_dir(&str) -> bool` 与 `std::fs::canonicalize(&str) -> Result<string, std::io::Error>`；同步更新 `rils-analyzer` 与 VS Code TextMate 语法高亮。
- 新增 `core::time` 与 `std::time` 标准库模块及 `"std::time"` 宿主能力（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）：
  - **`core::time::Duration`（重导出于 `std::time::Duration`，主机无关）**：实现 `Copy + Clone + PartialEq + Eq + PartialOrd + Ord + Hash + Debug + Default + core::ops::Add<Duration>`，提供 `new`、`zero`、`from_secs` / `from_millis` / `from_micros` / `from_nanos` / `from_secs_f64` / `from_secs_f32`、`is_zero`、`as_secs`、`subsec_{millis,micros,nanos}`、`as_{millis,micros,nanos}`、`as_secs_{f64,f32}`、`checked_{add,sub,mul,div}` 与 `saturating_{add,sub,mul}`；在禁用 `"std::time"` 权限时仍可独立使用。
  - **`std::time` 宿主时钟与休眠（受 `"std::time"` / `"time"` 能力门控）**：提供 `Instant`（`now`、`elapsed`、`duration_since`、`checked_duration_since`、`saturating_duration_since`、`checked_add`、`checked_sub`）、`SystemTime`（`now`、`unix_epoch`、`duration_since`、`elapsed`、`checked_add`、`checked_sub`）、`SystemTimeError`（`duration`、`Display` / `Debug`）及 `std::time::sleep(duration: Duration)`；`StdPermissions`、`rils.toml [permissions]`、CLI `--allow-std` / `--deny-std`、`BytecodeHost::enable_standard_time()`、`rils-analyzer` 与 VS Code TextMate 语法同步支持。
- 新增 `std::process` 标准库模块、`string::from_utf8` / `from_utf8_lossy` 辅助函数，以及统一的 `std::*` 能力白名单/黑名单权限控制（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）：
  - **`std::process` 模块**：提供自由函数 `id() -> u32`、`exit(code: i32)`、`abort()`（结构化退出控制，不强杀嵌入宿主进程；`rils run` 静默以对应退出码退出），枚举 `Stdio`（`Inherit` / `Piped` / `Null` 及 `inherit()` / `piped()` / `null()`），`ExitStatus`（`success()`、`code()`、`Clone + PartialEq + Eq + Hash + Display + Debug`），`Output`（公开字段 `status`、`stdout: Vec<u8>`、`stderr: Vec<u8>`），子进程构造器 `Command`（`new`、`arg`、`args`、`current_dir`、`env`、`env_remove`、`env_clear`、`stdin`/`stdout`/`stderr`、`get_program`、`spawn`、`status`、`output`）与子进程句柄 `Child`（`id`、`wait`、`try_wait`、`wait_with_output`、`kill`、`write_stdin`、`write_stdin_str`、`close_stdin`、`read_stdout`、`read_stderr`）。
  - **字节转字符串辅助**：新增 `string::from_utf8(bytes: Vec<u8>) -> Result<string, std::io::Error>` 与 `string::from_utf8_lossy(bytes: &[u8]) -> string`。
  - **统一权限策略（默认开放 + 白名单/黑名单）**：`rils_project` 新增 `StdPermissions`（`AllowAll` / `Allow` / `Deny`）及 `rils.toml` `[permissions]` 段（支持 `allow = [...]` 或 `deny = [...]`，接受 `std::io`/`std::fs`/`std::env`/`std::process` 或短名 `io`/`fs`/`env`/`process`）；CLI `rils run` 统一对 `.rils` 与 `.rilsbc` 默认开放全部 `std::*` 能力并新增 `--allow-std <LIST>`（支持 `none`）与 `--deny-std <LIST>` 覆盖 `rils.toml` 配置；解释器 `Engine` 与字节码 `BytecodeModule::link` 同步对自由函数与原生类型方法（如 `Command::new`、`Command::output`）强制执行权限检查（`BytecodeHost::standard()` 维持嵌入沙箱默认，并新增 `enable_standard_process`、`apply_std_permissions`、`with_std_permissions`）。同步更新 `rils-analyzer` 与 VS Code TextMate 语法高亮。
- `rils-analyzer` 同步接入实时显式 `mod` 树与包隔离语义：支持对 `mod foo;` 执行定义跳转（直达目标 `.rils` 文件）、`<dep>::` 精准补全库根公开 API（过滤 `lib`/`main` 与私有子模块）、`crate::` 隔离外部依赖、外部依赖符号悬停显示 `<dep>::...`、未挂接非 script 源文件提示告警，以及在内存中增删 `mod` 声明后实时更新跨文件解析。
- 新增 `std::env` 标准库模块、`"std::env"` 宿主能力与 CLI 参数透传（不改变 `.rilsbc` v9 磁盘格式）：
  - 提供只读查询函数 `std::env::args() -> Vec<string>`、`std::env::var(&str) -> Result<string, std::env::VarError>`、`std::env::vars() -> Vec<(string, string)>`、`std::env::current_dir() -> Result<string, std::io::Error>` 与 `std::env::temp_dir() -> string`，以及 `Copy + Clone + PartialEq + Eq + Hash + Debug + Display` 枚举 `std::env::VarError`（`NotPresent` / `NotUnicode`，不注入 prelude）。
  - 所有 `std::env` 查询受独立 `"std::env"` capability 门控：默认 `BytecodeHost::standard()` 拒绝预编译 `.rilsbc` 访问宿主环境，可通过 `BytecodeHost::enable_standard_env()` 显式授权；`Engine` 与 `BytecodeHost` 同步新增作用域隔离的 `set_args` / `clear_args` / `set_env_vars` / `clear_env_vars`（不修改进程全局环境），支持解释器、字节码 VM 与重载 `.rilsbc` 一致执行及测试隔离。
  - CLI `rils run [PATH] -- <args...>` 新增 `--` 尾随参数透传（默认入口或显式脚本/项目目录均将 `[entry_path, args...]` 注入 `std::env::args()`），同步补齐 `rils-analyzer` 的 `std::env::` / `VarError::` 补全与模块悬停。
- 扩展数值与字符/字符串字面量支持八进制/十六进制/二进制整数、下划线分隔符与八进制转义（不改变 `.rilsbc` v9 磁盘格式）：
  - 整数字面量新增二进制 `0b`/`0B`、八进制 `0o`/`0O` 与十六进制 `0x`/`0X` 前缀，并支持在整数与浮点字面量中使用 `_` 数字分隔符、全部 12 种整数后缀及有符号最小值负字面量（如 `-0o200i8`、`-0x80i8`、`-0b1000_0000i8`）；静态拒绝空进制数字、非法进制位与非十进制浮点字面量。
  - 普通字符串与字符字面量新增 1～3 位八进制 ASCII 转义 `\0`～`\177`（例如 `\033` 表示 ANSI ESC `0x1B`，保留 `\0` 为 NUL，超过 `\177` 报精确区间的词法错误）；同步更新 VS Code TextMate 语法高亮与测试。
- 固有 `impl` 方法支持 `pub` / `pub(crate)` / `pub(super)` / `pub(self)` / `pub(in ...)` 可见性修饰符，并同步接入共享前端可见性检查、解释器/字节码双端校验与 `rils-analyzer` 点号/路径补全过滤及悬停签名展示。
- `rils compile` 支持直接传入项目目录（如 `rils compile .`、`rils compile path/to/project` 或省略路径默认 `.`）及 `rils.toml`，自动定位项目 `main.rils` 入口并在未指定 `-o` 时于项目目录输出 `<project_name>.rilsbc`（无 `rils.toml` 时输出 `main.rilsbc`）。
- 为分层原生扩展包预留项目与契约边界（不改变 `.rilsbc` v9 与 `.rilslib` v1 磁盘格式）：
  - `rils.toml` 的 `[host]` 段新增可选声明字段 `capabilities = [...]`（校验非空、长度上限、禁止空白/控制字符与同文件重复），作为项目或依赖包所需宿主能力的声明性元数据（不自动授予运行期权限）；`Project::required_capabilities()` 汇总并去重排序主项目与全部依赖的能力需求。
  - 依赖库包支持通过自身 `rils.toml` 的 `[host]`（或依赖根下的默认 `.rils/manifest/`）贡献 `.rilshm` Host Manifest（带逃逸边界校验）；`ProjectDependency` 新增 `host_manifests` 与 `required_capabilities`，主项目加载时自动合并依赖贡献的 `.rilshm` 至 `Project::host_manifests()`，使字节码编译、增量构建指纹（同步追踪依赖 `rils.toml`）、`rils host-manifest link` 与 `rils-analyzer` 自动识别扩展包宿主契约。
- 补齐 `core::hash::Hasher` 的 14 个 Rust 风格默认方法与类型化哈希分派（不改变 `.rilsbc` v9 磁盘格式）：
  - **14 个默认写入方法**：在保持 `finish(&self) -> u64` 与 `write(&mut self, bytes: &[u8])` 为唯二必需方法（对现有用户 `impl Hasher` 100% 向后兼容）的基础上，为 `core::hash::Hasher` 新增 `write_u8`、`write_u16`、`write_u32`、`write_u64`、`write_u128`、`write_usize`、`write_i8`、`write_i16`、`write_i32`、`write_i64`、`write_i128`、`write_isize`、`write_length_prefix(usize)` 与 `write_str(&str)`（支持 `&string -> &str` 自动强制）。
  - **精确对齐 Rust 默认委托链与类型化 `Hash::hash` 回放**：`DefaultHasher` 直接在 Rust `std::collections::hash_map::DefaultHasher` 上执行并与 Rust 标准库逐位一致；用户自定义 `impl Hasher` 自动继承全部默认实现（`write_u*` 按本机字节序调用 `write`，`write_i*` 按二进制补码位模式委托给对应 `write_u*`，`write_length_prefix` 委托给 `write_usize`，`write_str` 依次调用 `write(s.as_bytes())` 与 `write_u8(0xff)`），支持按需重写并在直接调用、泛型 `H: Hasher` 调用、`Hash::hash` 与 `#[derive(Hash)]` 中正确拦截。
  - **全栈与工具链同步**：支持 `h.write_*`、`Hasher::write_*`、`<T as Hasher>::write_*`、`DefaultHasher::write_*`/`MyHasher::write_*` 与泛型 `H::write_*` 调用，同步补齐非密封内建 trait 的 `impl` 方法签名/缺失/多余成员校验，AST 解释器、字节码 VM、重载及可执行裁剪 `.rilsbc` v9 与 `rils-analyzer`（补全、悬停、签名提示）完全一致。
- 新增 `HashMap`/`BTreeMap`/`HashSet`/`BTreeSet` 借用查询方法与 `HashMap`/`BTreeMap` 下标索引 place（不改变 `.rilsbc` v9 磁盘格式）：
  - **集合借用查询**：为 `HashMap<K, V>`（`K: Eq + Hash`）与 `BTreeMap<K, V>`（`K: Ord`）新增 `get(&self, key: &K) -> Option<&V>`、`get_mut(&mut self, key: &K) -> Option<&mut V>` 与 `get_key_value(&self, key: &K) -> Option<(&K, &V)>`；为 `HashSet<T>`（`T: Eq + Hash`）与 `BTreeSet<T>`（`T: Ord`）新增只读 `get(&self, value: &T) -> Option<&T>`（维护哈希/有序不变量，不提供 `get_mut` 或 Set 索引）；全部方法支持 `string` 键的 `&str` / `&string` 零分配 `KeyRef` 查询，返回值仅绑定接收者集合生命周期（`#[rils_receiver_only_borrow]`），遵守独占可变借用、NLL 释放与防逃逸规则；保留既有 `get_cloned` 兼容。
  - **Map 下标索引 place**：`HashMap<K, V>`（`K: Eq + Hash`）与 `BTreeMap<K, V>`（`K: Ord`）支持完整 place 索引（Copy 读取 `map[&k]`、`&map[&k]`、`&mut map[&k]`、原位赋值 `map[&k] = v`、字段与方法链 `map[&k].field`/`map[&k].method()`、嵌套 `nested[&k1][&k2]` 及经由 `Vec`/`Box`/结构体字段访问），键实参遵循 `KeyRef` 规则并在索引求值后立即释放租约，缺失键统一返回运行时错误 `"no entry found for key"`（不静默插入），静态拒绝非 `Copy` 按值移出、缺失键 trait bound、Set 索引及索引表达式内的已移动键；同步补齐借用检查器对索引下标表达式的移动/借用校验与 `Expr::GenericPath` 接收者借用判断。
  - **全栈对齐**：AST 解释器与零-`Value` 字节码 VM（Tier 2 `MapSetPlan` 借用查询计划、内存态 `CompiledPlaceStep::MapIndex` 与嵌套 `ContainerBorrowLease` 保护，覆盖内建键快路径与用户自定义 `Hash`/`Eq`/`Ord` 可重入回调）及重载 `.rilsbc` v9 行为完全一致；`rils-analyzer` 同步支持 `get`/`get_mut`/`get_key_value` 补全、trait 约束过滤、`KeyRef` 签名提示与 `map[key].` 链式成员补全。
- 新增 `core::str::FromStr` / `str::parse`、常用 `str`/`string` 辅助方法并将 `string -> str` 转发统一收口至 `core::ops::Deref<Target = str>`（不改变 `.rilsbc` v9 磁盘格式）：
  - **字符串解析协议与错误枚举**：新增 `core::str`（`std::str` 重导出）与 `std::num`（重导出 `core::num`），不注入 prelude；导出 `FromStr` trait 与 4 个 `Copy + Clone + PartialEq + Eq + Hash + Debug + Display` 结构化错误枚举 `core::num::ParseIntError`（`Empty`/`InvalidDigit`/`PosOverflow`/`NegOverflow`）、`core::num::ParseFloatError`（`Empty`/`Invalid`）、`core::str::ParseBoolError`（`Invalid`）与 `core::str::ParseCharError`（`EmptyString`/`TooManyChars`）；为全部 12 种整数、2 种浮点、`bool`、`char` 与 `string`（`Err = ()`）实现 `FromStr` 并提供 `str::parse<F: core::str::FromStr>(&self) -> Result<F, <F as core::str::FromStr>::Err>`（支持 turbofish、期望返回类型/`?` 推导、`FromStr::from_str`、`T::from_str` 与用户自定义 `impl FromStr`，整数/浮点在 VM 走零-`Value` `IntParse`/`FloatParse` 快路径）。
  - **`str` 只读、拆分与 UTF-8 边界方法**：新增 `as_bytes(&self) -> &[u8]`（静态 `&str` 保持静态 `&[u8]` 零拷贝、局部 `string` 保留词法借用与 `BorrowHeader::child_count` 租约，并同步补齐 `VmRefKind::Static` 静态引用与解释器 `&[T]` 跨后端切片相等性）、`split_whitespace`、`rsplit`、`rsplit_once`、`char_indices`、`match_indices`（VM 栈内联 `<= 64 B` `VmCursor`）以及 `is_char_boundary`/`floor_char_boundary`/`ceil_char_boundary`。
  - **`string` 容量与安全原地修改方法**：新增 `with_capacity`、`capacity`、`reserve`、`shrink_to_fit`、`pop`、`truncate`、`insert`、`insert_str`、`remove`、`split_off` 与 `retain<F: FnMut<(char,), bool>>`（全部接入 `VmString` / `StringPlan` SSO 与堆缓冲路径，越界或非 UTF-8 字符边界均返回运行时错误而不 panic）。
  - **`Deref<Target = str>` 统一收口与 unsized 关联类型支持**：语法解析器支持在 `impl` 关联类型值（`type Target = str;`）与 trait bound 关联类型等式约束（`Deref<Target = str>` / `Deref<Target = [T]>`）中使用 unsized 切片类型；为 `string` 内置 `impl core::ops::Deref for string { type Target = str; ... }` 并移除前端与 Analyzer 中硬编码的 `string -> str` 成员转发特判，统一支持 `&*s`、`Deref::deref(&s)`、`Box<string> -> string -> str` 多层自动解引用与用户 `Deref<Target = str>` 类型，同时继续在值位置与可变借用位置拒绝 `*s`/`&mut *s`；同步更新 `rils-analyzer` 补全、悬停、签名提示与模块导出。
- 补齐 `Iterator` 惰性适配器、`core::iter::Sum` 与常用聚合/分区消费方法（不改变 `.rilsbc` v9 磁盘格式）：
  - **8 个惰性拉取适配器**：新增 `zip`、`chain`、`flat_map`、`flatten`、`take_while`、`skip_while`、`copied` 与 `cloned`（全部以 `#[rils_native_default]` 导出并返回 `Iter<...>`），完整接入 AST 解释器（`LazyKind`）与字节码 VM 零-`Value` `VmLazyKind`/`VmIntoIterPlan`，覆盖 `Vec`/`VecDeque`/`BinaryHeap`/`HashMap`/`BTreeMap`/`HashSet`/`BTreeSet`、`[T; N]`、`&[T]`、`&mut [T]`、`Iter<T>`、`Range<T>` 及用户自定义 `IntoIterator`/`Iterator`；`copied`/`cloned` 按 `<Self as Iterator>::Item = &T` 自动推导输出 `Iter<T>`（无需 turbofish），并保留词法借用与防逃逸检查。
  - **`core::iter::Sum<A = Self>` 与 6 个消费方法**：在 `core::iter` / `std::iter`（不注入 prelude）新增 `Sum<A = Self>` trait 及 14 种数值类型的拥有型/借用型实现（`Sum<T>` 与 `Sum<&T>`，共 28 组）；新增 `Iterator::{sum, reduce, find_map, partition}`（Rils 默认方法体）与 `Iterator::{min, max}`（原生默认，要求 `Self::Item: Ord`，遵循首个最小值/最后最大值平手规则，VM 通过零-`Value` `CursorPlan::MinMax` 执行）。
  - **静态检查、编译期优化与编辑器同步**：静态校验 `min`/`max`（`Ord`）、`flatten`（`IntoIterator`）、`copied`（`&T` + `Copy`）、`cloned`（`&T` + `Clone`）与 `zip`/`chain`/`flat_map` 泛型边界；修复浮点/整数内建方法检查误拦非数值接收者上的同名 trait 方法及 `Type::Slice` 数值字面量推导遗漏；字节码编译改为按可达性注入并缓存标准库模板函数与 trait 默认体；`rils-analyzer` 同步按接收者 `Item` 类型与 trait 约束过滤 `Iterator` 条件补全项并支持 `core::iter::Sum` 模块补全与适配器返回类型悬停。
- 补齐 `HashMap`、`BTreeMap`、`HashSet`、`BTreeSet` 与 `BinaryHeap` 的核心 Trait 与高频集合方法（不改变 `.rilsbc` v9 磁盘格式）：
  - **核心 Trait（`Clone` / `PartialEq` / `Eq` / `Debug`）**：为全部 5 类集合新增 `Clone`（仅要求元素/键值 `Clone`，不额外要求 `Eq + Hash` 或 `Ord`）；为 `HashMap`/`HashSet` 新增与插入顺序无关的 `PartialEq`/`Eq`、为 `BTreeMap`/`BTreeSet` 新增按键/元素顺序的 `PartialEq`/`Eq`（不要求 `Ord`；`BinaryHeap` 遵循 Rust 标准库惯例不实现 `PartialEq`/`Eq`）；为全部 5 类集合补齐完整 `Debug` 格式化（`{k: v}` / `{v}` / `[v]`，支持 `{:?}`、`{:#?}`、嵌套自定义/`#[derive(Debug)]` 元素及 `Debug::fmt` 直接调用，并修复此前 `HashMap`/`HashSet` 运行时打印 `<HashMap<...>>` 的缺口）；同步补齐字节码 VM 零-`Value` `CloneDispatch`/`EqDispatch` 与 Tier 2 计划。
  - **借用迭代、两端弹出、堆顶借用与原地 `retain`**：为 `HashMap` 与 `BTreeMap` 新增 `keys() -> Iter<&K>`、`values() -> Iter<&V>`、`values_mut() -> Iter<&mut V>`（含 VM 零-`Value` `MapFieldBorrow`/`OrderedMapFieldBorrow` 游标与租约保护）；为 `BTreeMap` 与 `BTreeSet` 新增无 trait 约束的 `pop_first`/`pop_last`；为 `BinaryHeap` 新增词法借用 `peek(&self) -> Option<&T>`；为全部 5 类集合新增原地 `retain`（Map 接受 `FnMut<(&K, &mut V), bool>`、Set 接受 `FnMut<(&T,), bool>`，均无 `Eq+Hash`/`Ord` 约束；`BinaryHeap::retain` 要求 `T: Ord` 并在原地压缩后执行自底向上 Floyd 建堆）；同步改进 `rils-analyzer` 按接收者 trait 约束过滤内建集合补全项。
- 补齐 `Vec<T>`、固定数组 `[T; N]` 与切片 `&[T]` / `&mut [T]` 的高频辅助方法与核心 Trait（不改变 `.rilsbc` v9 磁盘格式）：
  - **`Vec<T>` 核心 Trait**：新增 `Clone`（`T: Clone`）、`Eq`（`T: Eq`）与 `Hash`（`T: Hash`，长度前缀 + 逐元素哈希，与 `[T; N]` 一致）；同步补齐解释器 `clone`/`hash` 序列分支与字节码 VM `CloneDispatch`/`EqDispatch`/`HashDispatch` 的零-`Value` `Vec` 快路径，支持 `#[derive(Clone, Eq, Hash)]`、自定义 `Hasher` 及 `HashMap<Vec<T>, V>` / `HashSet<Vec<T>>`。
  - **`Vec<T>` 容量、原地重排与文本拼接**：新增原生 Tier 2 零-`Value` 方法 `with_capacity`、`capacity`（对齐 ZST `Vec<()>` 返回 `usize::MAX`）、`reserve` 与 `swap`；通过 `#[rils_source_impl]` 新增 `as_slice`/`as_mut_slice`、`get`/`get_mut`/`first`/`first_mut`/`last`/`last_mut`、`reverse`、`sort`（`T: Ord`）、`sort_by`（`FnMut<(&T, &T), Ordering>`，与 `sort` 均采用原地基于 `swap` 的稳定排序，支持非 `Copy`/非 `Clone` 元素）、`retain`（`FnMut<(&T,), bool>`）、`dedup`（`T: PartialEq`）、`resize`（`T: Clone`）以及 `Vec<string>` / `Vec<&str>` 的 `join(&str) -> string`。
  - **数组 `[T; N]` 与切片 `&[T]` / `&mut [T]`**：为 `[T; N]` 新增 `as_slice`/`as_mut_slice`、`get`/`get_mut`/`first`/`first_mut`/`last`/`last_mut`、`to_vec`（`T: Clone`）与 `[string; N]`/`[&str; N]` 的 `join`；为 `[T]` 新增 `get`/`get_mut`/`first`/`first_mut`/`last`/`last_mut`、`to_vec`（`T: Clone`）、`[string]`/`[&str]` 的 `join`，并为 `&[T]` 与 `&mut [T]` 实现借用式 `IntoIterator`（支持 `for x in slice` 与 `slice.into_iter()`）；同步补齐解释器切片引用类型身份、VM 非移动式 `&mut [T]` reborrow、前端借用/重绑定规则与 `rils-analyzer` 补全（含泛型 `T: Clone` 约束过滤）、悬停及未完成调用签名提示。
- 补齐 `Option<T>` 与 `Result<T, E>` 常用辅助方法（不改变 `.rilsbc` v9 磁盘格式）：
  - **词法借用视图**：新增 `Option::as_ref(&self) -> Option<&T>`、`Option::as_mut(&mut self) -> Option<&mut T>`、`Result::as_ref(&self) -> Result<&T, &E>` 与 `Result::as_mut(&mut self) -> Result<&mut T, &mut E>`，可在不移动非 `Copy` 负载的前提下借用或原位修改内部值，完整遵守独占可变借用、NLL 最后使用点释放与临时值/局部变量防逃逸检查。
  - **惰性回退、转换与谓词**：新增 `Option::{unwrap_or_else, unwrap_or_default, map_or, map_or_else, ok_or, ok_or_else, zip, is_some_and}` 与 `Result::{unwrap_or_else, unwrap_or_default, map_or, map_or_else, is_ok_and, is_err_and}`，所有 `*_else` 与谓词回调遵循 `FnOnce` 与未选中分支短路求值，并在字节码 VM Tier 2/3 中走零-`Value` 可重入快路径。
  - **特化接收者方法**：为 `Option<&T>`/`Option<&mut T>` 与 `Result<&T, E>`/`Result<&mut T, E>` 新增 `copied`（`T: Copy`）与 `cloned`（`T: Clone`），为 `Option<Option<T>>`/`Result<Result<T, E>, E>` 新增 `flatten`，为 `Option<Result<T, E>>`/`Result<Option<T>, E>` 新增 `transpose`；扩展 `#[rils_source_impl]` 支持标准库固有实现、精确可变性特化匹配与静态缺失 trait bound 诊断，同步支持类型预期向 `None`/`Err` 接收者反推，解释器、字节码 VM、重载 `.rilsbc` 及 `rils-analyzer`（按接收者类型与 trait 约束过滤的点号/路径补全、悬停与签名提示）全面一致。
- 新增标准转换与收集 Trait 体系（`core::convert::{From, Into, TryFrom, TryInto}`、`core::iter::{FromIterator, Extend}` 与 `Iterator::collect`），同步支持关联类型等式约束与方法级 turbofish（不改变 `.rilsbc` v9 版本号）：
  - **语法与类型系统**：新增关联类型等式 trait bound（如 `I: IntoIterator<Item = T>`、`struct Pipe<I: Iterator<Item = i32>>`，`.rilsbc` v9 类型表新增 tag 24 编码且规范类型表拒绝非具体约束）及实例方法 turbofish 语法（如 `iter.collect::<Vec<i32>>()`，拒绝空 `::<>`）。
  - **标准转换 Trait 与 Blanket Impl**：新增 `core::convert`（`std::convert` 与 prelude 重导出），提供 `From<T>`、`Into<T>`、`TryFrom<T>`、`TryInto<T>` 及内置 blanket impl `impl<T> From<T> for T`、`impl<T, U: From<T>> Into<U> for T`、`impl<T, U: TryFrom<T>> TryInto<U> for T`（保留静态重叠/一致性检查）；统一覆盖无损数值 `From`（整数扩宽、精确整数转浮点、`f32 -> f64`、`bool -> 整数`）、可失败数值 `TryFrom`（整数互转与 `f32`/`f64` 转整数，分别返回 `TryFromIntError` / `TryFromFloatError`），以及 `string`（`&str`/`&string`/`char`）、`Option<T>`、`Box<T>`、`Vec<T>`（`[T; N]`/`&[T]`/`VecDeque<T>`/`BinaryHeap<T>`）、`VecDeque<T>`、`BinaryHeap<T>`、`HashMap<K, V>`、`BTreeMap<K, V>`、`HashSet<T>`、`BTreeSet<T>` 的 `From` 实现。
  - **标准收集与扩展 Trait**：新增 `core::iter::{FromIterator, Extend}`（`std::iter` 与 prelude 重导出）与 `Iterator::collect<B: FromIterator<Self::Item>>(self) -> B` 默认方法，为全部 7 类标准集合及 `string`（支持 `char`、`&str`、`string` 三种元素自动消歧）实现 `FromIterator` 与 `Extend`；将既有 `Vec::from`、`Vec::extend`、`string::from` 收口至统一标准 trait，完整保留所有权 move、`&mut` 独占借用、NLL 释放与双端（解释器 / 字节码 VM / 重载 `.rilsbc`）一致语义，并同步更新 `rils-analyzer` 补全/签名提示与 VS Code TextMate 语法高亮。
- 补齐字符串/字符转义序列并新增 Rust 风格原始字符串字面量（不改变 `.rilsbc` v9 磁盘格式）：
  - 普通字符串与字符字面量统一支持 `\n`、`\r`、`\t`、`\0`、`\\`、`\'`、`\"`（字符串内未转义 `'` 与字符内未转义 `"` 保持直接可用）、7 位 ASCII `\xNN`（`0x00..=0x7F`）与 Unicode 标量值 `\u{...}`（1～6 位十六进制、支持非前导 `_` 分隔，静态拒绝空/过长/代理区/超范围码点）；普通字符串另支持行尾 `\` 续行转义（跳过换行及后续 ASCII 空白）。
  - 新增原始字符串 `r"..."` 与 `r#"..."#`（最多 255 个 `#` 定界符，不做转义处理，多行源码 `\r\n` 统一规范为 `\n`，不影响独立标识符 `r`），可直接用于静态 `&str`、`const`/`static`、`match` 模式、格式化模板与宏 `:lit` 片段。
  - 非法转义词法错误定位至具体转义序列区间；同步更新 `rils-analyzer` 含原始字符串的补全定界恢复与 VS Code TextMate 语法高亮规则。
- 扩展宏调用与匹配器支持 `[...]`、`{...}` 分隔符，新增 `vec!`、`matches!`、`assert_eq!`、`assert_ne!` 四个内置语法宏（不改变 `.rilsbc` v9 磁盘格式）：
  - 宏调用现支持 `name!(...)`、`name![...]` 与 `name!{...}`（含嵌套在 `:expr` 片段中的调用），多分支宏匹配器亦支持 `(...)`/`[...]`/`{...}`；内置宏以 `{...}` 调用时可在语句位置省略尾部分号。
  - 新增 `vec![]` / `vec![a, b, ...]` / `vec![val; n]`（支持上下文元素类型推导、`val` 与 `n: usize` 单次求值、`T: Clone` 静态检查与 `n == 1` 零克隆移动）、`matches!(expr, pat [if guard])`（完整复用 `|`、`@`、`..` 与 `if` 守卫）以及 `assert_eq!` / `assert_ne!`（两侧表达式单次求值并通过共享借用比较、不移走非 `Copy` 局部变量、静态校验 `PartialEq` 与 `Debug`，并支持失败分支惰性求值的自定义格式消息）。
  - 同步补充只读临时值共享借用（`&expr` 受词法防逃逸约束）、UFCS trait 调用（如 `Clone::clone(&x)`）的静态 trait 义务检查与宏展开多绑定 NLL 活跃性隔离；`rils_builtins` 统一驱动所有内置宏的文档与多签名提示，`rils-analyzer`（补全、悬停、签名提示、未闭合 `[`/`{` 恢复与合成宏局部变量隐藏）及 VS Code TextMate 语法高亮同步更新。
- 支持模式匹配语法糖、不可反驳模式解构与模式内 `mut` 绑定（不改变 `.rilsbc` v9 磁盘格式）：
  - 新增 `if let`（含 `else if let` / `else if` / `else` 链）、`while let` 与要求 `else` 分支必发散的 `let ... else`；支持 `let` 局部变量解构（如 `let (a, b) = ...;`、`let [first, .., last] = ...;`、`let Point { mut x, y } = ...;`、`let Single::Only(v) = ...;`）与 `for` 循环模式解构（如 `for (k, v) in map.iter()`、`for Point { mut x, y } in items`）。
  - 所有模式位置（`match`、`let`、`if let`、`while let`、`for`）支持绑定级 `mut` 修饰（`mut x`、`mut x @ pat`、`Point { mut x, y }`），并在 `|` 或模式中检查跨备选分支的可变性一致；`const` 与 `static` 保持简单标识符绑定并拒绝 `else`。
  - 前端复用 `match` 穷尽算法在 `let`（无 `else`）和 `for` 上静态校验不可反驳性并输出缺失见证，校验 `let ... else` 发散性、失败匹配释放临时借用以及 `&mut` 拆分借用与 NLL 活跃性；字节码编译器将 `if let`、`while let` 与解构 `let`/`for` 降至现有 MIR/v9 指令，解释器与 `rils-analyzer`（悬停、跳转、行内提示与 `Point { mut x }` 重命名展开）及 VS Code TextMate 语法同步保持一致。
- 支持类型声明（`struct`、`enum`、`type` 别名）与 `impl`（固有 `impl` 与 trait `impl`）级别的 `Fn` / `FnMut` / `FnOnce` callable bound（不改变 `.rilsbc` v9 磁盘格式）：
  - 共享声明求解器与类型推导支持从 `Fn*` 约束反向推导关联泛型参数（如 `struct Mapper<T, U, F: FnMut<(T,), U>>`、`impl<T, U, F: Fn<(T,), U>> BoxedFn<F>`），并校验类型标注、别名与方法解析中的精确签名匹配。
  - 前端捕获能力分析、所有权检查、字节码 HIR 单态化、解释器运行时校验与 `rils-analyzer` 补全/悬停/诊断保持一致，覆盖结构体/枚举构造、类型别名链、枚举模式解构、`impl` 方法调用与通过借用调用 `FnOnce` 字段的静态拒绝。
- 支持关联函数与方法的双组显式泛型参数（`Owner::<T>::method::<U>`）及仅指定方法类型参数（`Owner::method::<U>`）：
  - 语法解析器将路径中的 owner 类型实参与末尾方法类型实参分别建模并保留精确成员 `Span`，同时拒绝模块/中间路径段或枚举变体末尾的类型实参。
  - 前端类型推导、静态泛型/trait 约束检查、字节码 HIR 单态化、解释器求值特化与 `rils-analyzer` 跳转/悬停保持一致，覆盖固有方法、trait 方法、跨模块路径、泛型类型别名、`Self::method::<U>` 及关联函数值。
- `match` 模式匹配新增 `if` 模式守卫、`|` 或模式、`@` 绑定与完整的 `..` 剩余模式（不改变 `.rilsbc` v9 磁盘格式）：
  - 词法与语法新增 `|`、`@` 与 `if` 守卫支持，覆盖前导 `|`、嵌套 `Some(1 | 2)`、携带一致绑定集合的 `Ok(x) | Err(x)`、`x @ P`、以及结构体/具名变体/元组/定长数组/元组变体的 `..` 剩余模式；同步更新 VS Code TextMate 语法高亮。
  - 前端补齐重复绑定、跨备选分支绑定集合/类型一致性、带守卫分支不计入穷尽但保留不可达诊断、守卫内模式绑定只读借用保护与外部变量 fallthrough 移动/NLL 活跃性传播，以及 `@` 绑定的非 Copy 防重复移动与 `&mut` 防别名规则。
  - 解释器与字节码 MIR/VM 保持一致语义：守卫求值期间对拥有型 scrutinee 使用只读借用投影（`GuardRef`），守卫返回 `false` 时不消耗原值并继续尝试后续 `|` 备选分支或下一条分支；`rils-analyzer` 同步支持跨 `|` 分支、守卫、`@` 绑定与 `..` 模式的语义重命名。
- `match` 模式匹配新增元组 `(a,)` / `(a, b)`、固定数组 `[]` / `[a, b]` 结构化模式与对应 `const` 常量展开支持：
  - 支持嵌套元组/固定数组/结构体/枚举模式、标量字面量类型推导与越界检查、命名元组/数组常量模式（含跨模块与别名），以及对 `&T`/`&mut T` 借用 scrutinee 的自动解引用与独占可变投影。
  - 前端静态分析补齐元组与定长数组的 Maranget 穷尽性与不可达分支检查（生成 `(false, true)` / `[false, true]` 等缺失样例诊断）；字节码 MIR 与 VM 新增经 verifier 校验的 `ProjectElement`（61）指令并接入 `VmOp::ProjectRefField` 零分配快路径，解释器与 VM 保持完全一致的两阶段探测/移动语义；`rils-analyzer` 同步支持嵌套在元组/数组模式内的结构体字段简写重命名。
- 新增 `core::ops::Deref` 与 `core::ops::DerefMut` 标准库 trait，并为 `Box<T>`（以及实现该 trait 的用户类型）补齐解引用与自动成员解析支持（不改变 `.rilsbc` v9 磁盘格式）：
  - `Box<T>` 底层切换至 `DynamicSlot` 槽位存储并实现 `Deref<Target = T>` 与 `DerefMut`，支持 `*b` 读取 Copy 值、`*b = value` 原位写回、`&*b`/`&mut *b` 词法借用、自动解引用字段/元组/数组/`Vec` 索引与方法调用（如 `b.field`、`b.push(...)`、`b.len()`），同时在解释器、字节码 VM 与静态借用检查中统一强制可变性、独占可变借用、共享引用权限、NLL 释放与防逃逸规则；`rils-analyzer` 同步支持 `Box<T>` 的自动解引用补全、定义跳转与签名提示。
- `Iterator` 适配器升级为按需惰性拉取（不改变公共返回类型 `Iter<...>` 与 `.rilsbc` v9 磁盘格式）：
  - `take`、`skip`、`enumerate`、`map`、`filter` 与 `filter_map` 在解释器与字节码 VM（`VmCursorState::Lazy`）中均改为零预先收集的拉取式适配器，支持大区间短路、`&T`/`&mut T` 借用迭代器链式转换与原位修改、非 Copy 元素无克隆筛选、UFCS、跨 `Value` 桥接保惰以及用户自定义 `impl Iterator` 继承或显式覆盖。
  - `Iterator::last(self)` 优化为 O(1) 额外空间扫描；字节码 VM 中 `skip` 在跳过循环内计入指令步数限制，`CursorPlan::Next` 保留 `direct_arg0` 借用融合与非 `Iter` 具象游标的 leaf 快路径。
- 标准库集合补齐借用迭代器与 `iter_mut()`（解释器、字节码 VM 与 Analyzer 统一支持）：
  - 新增 `VecDeque<T>::iter(&self) -> Iter<&T>`、`BinaryHeap<T>::iter(&self) -> Iter<&T>`，以及 `Vec<T>`、`VecDeque<T>`、定长数组 `[T; N]`、切片 `[T]` 的 `iter_mut(&mut self) -> Iter<&mut T>` 与 `HashMap<K, V>`、`BTreeMap<K, V>` 的 `iter_mut(&mut self) -> Iter<(&K, &mut V)>`（键保持不可变 `&K`，`BinaryHeap`/`HashSet`/`BTreeSet` 保持不提供 `iter_mut()`）。
  - `rils_value::SequenceBorrowLedger` 与字节码 VM `RawCollectionCell`/`ContainerBorrowLease` 区分共享迭代租约与可变迭代租约：可变迭代期间允许通过产出的 `&mut` 原位写元素，同时继续阻断结构修改与冲突借用；字节码 VM 同步补齐 `VecDeque`/`BinaryHeap`、`[T; N]`、`[T]` 与 `HashMap`/`BTreeMap` 的零装箱 `VmCursorState` 借用迭代快路径。
- `rils-analyzer` 新增工作区符号检索（`workspace/symbol`）与跨文件语义重命名（`textDocument/prepareRename`、`textDocument/rename`）：
  - `workspace/symbol` 在全部已索引项目模块中检索声明符号，支持精确、前缀、子串、`Container::name` 限定路径与子序列模糊排序，附带 `containerName` 并过滤局部变量、参数、`use` 绑定与派生合成锚点。
  - `textDocument/prepareRename` 与 `textDocument/rename` 基于共享 `SymbolId`/定义跨度/已选方法身份执行跨文件重命名，覆盖遮蔽安全的局部变量、参数、函数、`const`/`static`、结构体（同步补齐 `Pattern::Record` 结构体模式类型引用解析）、枚举与变体、固有方法、用户 trait 方法族（联动更新 `trait` 声明、所有 `impl Trait for *` 及调用点）与结构体字段（自动将简写解构模式 `Player { hp }` 展开为 `Player { new_hp: hp }` 或 `Player { hp: new_local }`），保留 `use ... as alias` 别名，并拒绝关键字/非法标识符、内建/宿主/派生符号、内建 trait 方法与文件映射 `mod foo;` 声明。
- 新增字节码自动裁剪（Tree Shaking）：Rust API 新增 `PruneMode`（`Library` / `Executable`）、`PruneOptions`（支持 `keep_exports` / `keep_traits` 根白名单）、`PruneStats`、`BytecodeModule::{prune, prune_with_stats}` 与 `RilsLibrary::{prune, prune_with_stats}`；CLI `rils compile` 新增 `--prune`、`--prune-library`、`--keep-export <NAME>` 与 `--keep-trait <TRAIT>`，`rils library compile` 新增 `--prune` 与 `--keep-trait <TRAIT>`。按根集合执行完整可达性分析并压缩重排函数、类型、静态/动态模块数据槽、宿主/原生导入、trait 实现、迭代器与源文件表，裁剪后强制通过完整 bytecode verifier 且不改变 `.rilsbc` v9 磁盘格式，可与 `--strip` 与 `--cache-dir` 组合使用。
- 新增 `core::num::{TryFromIntError, TryFromFloatError}` 结构化数值转换错误类型、全部 12 种整数类型的 `T::try_from_f32(f32)` / `T::try_from_f64(f64)` 截断转换入口，以及 `f32`/`f64` 的 `to_f32`/`to_f64` 与 IEEE-754 位转换（`f32::{to_bits, from_bits}` 使用 `u32`，`f64::{to_bits, from_bits}` 使用 `u64`），并在字节码 VM Tier 1 接入零分配直连快路径与 Analyzer 补全/签名支持。
- 新增内置 `format!(...)` 格式化宏（与 `print!`/`println!` 共用编译期格式串检查与参数临时借用，返回拥有型 `string`）。
- 字节码 VM 引入 24 字节零分配胖引用 `VmStrRef`（`&str`）与 `VmSliceRef`（`&[T]`/`&mut [T]`），新增 `VmOp::LoadStrLit` / `CoerceStr` / `CoerceSlice`、`CompiledPlaceStep::SliceIndex`、零拷贝 `str`/`slice` 游标与 Tier 1/2 原生桩，以及 `HashMap`/`BTreeMap`/`HashSet`/`BTreeSet` 的 `&str` 零分配查询。
- 支持块尾 `loop` / `while` / `for` 的 `break expr` 结果类型推导（含预期类型回传与 `let n = { loop { break 1; } };`）以及局部泛型函数在字节码后端的完备单态化与精确自由变量捕获分析。
- `BytecodeModule::link(&host)` 在链接期构建目标平台 `LayoutTable`（`LayoutId` / `VmLayout`）、每函数 16 字节对齐的 `FramePlan` 与扁平偏移寻址的 `VmOp` 指令流。
- 新增可复用字节码执行入口 `BytecodeModule::link(&host)`、`LinkedBytecode`、`VmInstance` 与 `FunctionHandle`：支持一次校验与宿主链接后反复实例化/调用，并在实例内复用线性栈 slab 与缓存，不再逐次重跑 `verify` 与 `link`；原生/trait 回调在同一 `VmInstance` 栈上可重入执行并共享统一 `ExecutionLimits`。
- `rils_native` 新增面向线性栈帧的零装箱原生 ABI 原语（`RawSlot`、`RawLayoutView`、`RawNativeError`、`RawCursorVTable`、`RawVmContext`、`RawNativeFn`），解释器继续沿用既有 `NativeCallContext`。
- 新增零 `Value` 装箱强类型 Rust 宿主嵌入 API：`RilsType`、`IntoRilsSlot`、`FromRilsSlot`、`FromRilsRef`、`RefArg<T>`、`RilsArgs`、`RilsHostArgs`、`TypedFn<Args, Ret>`（通过 `LinkedBytecode::typed_fn` / `VmInstance::typed_fn` 查找期一次校验签名并缓存布局）、`VmInstance::call_dynamic`，以及 `BytecodeHost::register_typed`、`register_typed_fallible` 与面向底层宿主/下游 C ABI 的 `register_raw_host_function`（支持标量、`String`/`&str`、`Option`/`Result`、元组、`Vec<T>`、`RilsValue` 混用及同栈可重入脚本调用）。
- 新增可选过程宏 crate `rils_host_macros`（以及根 `rils` crate 的可选 `derive` feature，默认构建不增加过程宏依赖）：支持在具名字段、单元/空与泛型 Rust 结构体上派生 `RilsType`、`IntoRilsSlot`、`FromRilsSlot` 与 `FromRilsRef`（提供 `#[rils(name = "...")]`、`#[rils(rename = "...")]`、`#[rils(crate = ...)]` 属性），按字段名直写/直读线性 VM 槽位并在部分失败时自动逆序/余项析构；同步为强类型宿主 API 补齐定长数组 `[T; N]` 槽位编解码以及 `RefStr`/`Option`/`Result`/元组/`[T; N]`/`Vec` 的 `FromRilsRef` 支持（`RawVmContext` 新增 `record_field_count`/`record_field_layout`/`array_layout`/`read_vec_ref_slot`）。
- 新增主仓库三层增量字节码编译能力：Rust API 新增 `IncrementalCompiler`、`compile_file_cached`、`compile_library_cached`、`IncrementalBuildOutput`、`IncrementalLibraryOutput`、`IncrementalBuildStats`、`IncrementalCacheStatus` 与可持久化 `FunctionUnitCache::{to_bytes, from_bytes}`（支持内存与磁盘 `.rilsbc`/`.rilslib` Tier 1 产物缓存、按模块依赖图细粒度失效的前端 `ModuleCache`、以及支持跨函数新增/签名与结构体变更重定位和 `.rilsmir` 磁盘持久化的 Tier 2 逐函数 MIR 缓存，不改变 `.rilsbc` v9 磁盘格式）；CLI `rils compile` 与 `rils library compile` 新增 `--cache-dir <DIR>`，产物字节未变时跳过重写以保留文件 mtime。

### Changed

- **大幅优化多文件项目前端语义分析、AST 解释器与 `rils-analyzer` 响应性能：**
  - **前端声明索引与查询缓存**：为 `DeclarationTypeResolver` 与内建表引入按 trait、方法名、关联类型与固有目标类型的 O(1) 索引和跨查询 obligation/deref 缓存；内建 impl 成员补全与签名查询改为仅特化方法签名而不深拷贝整个标准库方法体 AST；项目级双阶段分析跳过已完整标注模块的冗余推导、去重单模块/项目级重复遍历，并通过 `Arc` 在模块间共享导出表与函数签名表。
  - **解释器热路径去深拷贝**：缓存 `Arc<DeclarationTypeResolver>` 与 `RecordLayoutResolver` 布局快照，将 `UserFunction` 的函数体与表达式/模式身份表改为 `Rc` 共享且仅裁剪当前块范围，消除函数调用与字面量构造期间对整项目声明表与身份表的重复深拷贝。
  - **`rils-analyzer` 增量缓存与编辑器按需计算**：成员补全与方法悬停改为按光标/目标文档按需计算，不再在项目分析或编辑恢复期为无关表达式预先展开全部成员表；改进 `ModuleCache` 跨模块失效粒度，编辑消费端文件（含行号偏移、函数改动及本地目标 `impl`）不再触发上游依赖与无关模块的整库重算，并新增 `O(log L)` 行列索引优化诊断、语义高亮与行内提示的位置换算。
- CLI `rils run` 对齐 Rust `fn main() -> Result<T, E>` 约定：当源码文件、项目目录或 `.rilsbc` 字节码入口返回 `Result::Err(err)` 时，按 `Debug`（优先调用脚本 `core::fmt::Debug` 实现，未实现时回退结构化调试格式）向标准错误输出 `Error: <err>` 并以非零退出码退出；同时新增公共 Rust API `RilsValue::{is_result_err, result_err, into_result}`、`Engine::format_debug`、`BytecodeModule::is_executable` 与 `VmInstance::format_debug`。
- **字节码 VM 切换为统一零-`Value` 线性栈帧执行引擎并接入三层静态原生标准库 ABI：**
  - 所有纯语言标量、字符串、结构体、元组、固定数组、`Option`/`Result`/用户枚举、8 B 函数/闭包句柄、8 B 线性布局集合、内联 `<= 64 B` 游标与 16 B 词法引用直接存放于 64 KiB 稳定地址 slab 栈帧，借助 8 B `BorrowHeader`、`VmRefKind::Container` 借用租约与静态 `DropFlagWords` 位图完成借用追踪、部分 move 与异常展开；彻底退役旧版 `ScalarPlan` 双轨旁路与 `Value` 寄存器 VM。
  - 链接期将 12 种整数、`f32`/`f64`、`String`、`Option<T>` / `Result<T, E>`（含零-`Value` 可重入高阶回调 `map`/`map_err`/`and_then`/`or_else`/`filter`）、内置 `assert!`、字符串与集合迭代器游标（`VmCursor`）以及全部 7 类标准库集合（`Vec`、`VecDeque`、`BinaryHeap`、`HashMap`、`HashSet`、`BTreeMap`、`BTreeSet`，统一采用 8 B `VmCollection` 裸字节布局与链接期 `Hash`/`Eq`/`Ord`/`Clone` 分派）特化为 `VmOp::CallNativeRaw`，大幅消除标准库调用与集合操作中的 `Value` 装箱和堆分配，同时通过 `bridge` 与解释器保持完整语义一致。
  - **字节码 VM 16 字节紧凑指令集、链接期超指令融合与基本块计步（不改变 `.rilsbc` v9 磁盘格式）**：将 `VmOp` 从 40 B 压缩至精确 16 B（冷/多槽位操作移入 `ColdOp` 与调用/返回侧表），MIR 省略无副作用标量死 `DropLocal`/`DropRegister`，`FramePlan` 跳过未引用零析构寄存器；链接期执行基本块内 `Copy`/立即数前向传播、`AddI32Imm`/`SubI32Imm`/`MulI32Imm`/`RemI32Imm`/`AddUsizeImm` 融合、`BranchLt*`/`BranchLe*`/`BranchIfFalse` 比较分支融合、`Copy` 与单存活位结构体静态字段偏移折叠、单次使用结果下沉写入、死写消除与 `Nop` 压缩重映射；热循环直接内联 `f64`/`f32`/`usize` 算术与比较并改用链接期校验 + `straight_line_steps` 基本块批量计步，在完整保留溢出、除零、NaN 与 `max_steps` 语义一致性的同时大幅提升数值循环、浮点运算与结构体字段访问吞吐。
  - **轻量快路径调用、内联 `CaptureCell` 零 `Rc` 捕获、`O(1)` 稠密跳转表与内联整数区间 `for` 循环**：`FramePlan` 预计算 `is_trivial_copy_frame` / `is_fast_closure_frame`，纯 Copy 函数的直接调用与返回经 `CallDirectFast` + `ReturnUnit`/`ReturnCopy4`/`ReturnCopy8` 在 VM 热循环内原地切帧；`CaptureCell` 内联 `<= 16 B` 小负载与单借用头/析构字，新增 `LoadCapture4`/`8` 与 `StoreCapture4`/`8` 并消除 `resolve_local` 逐次 `Rc::clone`，同时为 `CallValue` 闭包调用新增快路径；`SwitchTag` 升级为 `SwitchTable::Dense` O(1) 索引跳转表；MIR 将 `for x in start..end` 整数区间循环直接内联为无堆分配计数循环。
  - **128 位折叠乘法哈希与 24 字节 SSO `VmString`（不改变 `.rilsbc` v9 磁盘格式）**：VM 集合内建哈希升级为 64→128 位折叠乘法混合与短字符串分段读取，消除对齐整数与短键在二次幂桶掩码下的低位冲突（保留 `RawHashTable` 插入顺序与 `core::hash::DefaultHasher` 行为不变）；VM 拥有型 `string` 槽位升级为 24 字节无自指针 SSO `VmString`（`<= 23 B` 短字符串直接内联于栈帧和容器槽位，零堆分配、零 `free` 析构、按位克隆，超长时自动晋升堆缓冲，跨宿主边界零拷贝接管与还原 `String`）。
  - **热循环原地闭包/引用参数调用与直接引用字段指令（不改变 `.rilsbc` v9 磁盘格式）**：`CallValue` 融合局部可重复闭包调用并在 VM 热循环内原地切帧，`ReturnFastDropUnit/4/8` 支持快路径闭包与引用参数函数原地返回并内联释放槽位，`StoreCapture4/8 -> LoadCapture4/8` 在基本块内前向传播消除重复读捕获；新增 16 B `BorrowLocalFast`、`DerefFieldCopy4/8`（含 `TakeLocal(&Copy) + Deref` 融合）与 `StoreDerefFieldCopy4/8`，大幅提升闭包高阶回调、结构体借用读写与容器方法借用接收者吞吐。
  - **链接期模式匹配、零借用抖动引用投影与枚举构造超指令（不改变 `.rilsbc` v9 磁盘格式）**：链接期预解析 `Option`/`Result`/用户枚举标签并编译为 16 B `ReadTagSum`/`ReadTagRefSum`/`ReadTagRefU32`，新增 `DropVmRef`/`MoveVmRef`/`CloneVmRef`/`ProjectRefField`/`ConstructEnum1` 与 `BranchEqI32`/`BranchNeI32`（及立即数版本）；窥孔优化消除合成 `match` scrutinee 冗余借用并将字面量探测与 `Copy` 绑定坍缩为零借用 `ReadRefField4`/`8`，大幅提升枚举 `match` 分派、解构绑定与递归树遍历性能。
  - **叶节点 `CallNativeRaw` 零借用融合、单态化集合探测与紧凑集合/字符串热指令（不改变 `.rilsbc` v9 磁盘格式）**：纯叶非重入 `CallNativeRaw` 跳过 `frame.pc` 写回与多余计步边界，并将一次性 `BorrowLocalFast` 直接融合进集合/映射接收者与键参数，配合参数前向传播、目标槽位下沉融合及 16 B `StrSliceLen`/`OptionUnwrapOr4/8`/`VecGet4/8`/`RemUsizeImm` 热指令；`HashMap`/`BTreeMap`/`Vec`/`VecDeque`/`BinaryHeap` 链接期跳过无引用元素的逃逸扫描，内建路径免除 `Rc::clone` 并针对 `i32`/`i64`/`usize`/`string`/`&str` 单态化探测、单块直查二分与堆调整，同时消除只读 `Vec` place 索引的 `ContainerBorrowLease` 堆分配。
  - **栈内联零分配游标与 `&str` 切片热指令融合（不改变 `.rilsbc` v9 磁盘格式）**：`VmCursor` 由堆装箱改为 `<= 64 B` 栈内联存储（仅脚本 `Dynamic` 游标装箱），`str::split`/`lines` 采用单字节快扫与 SSO `VmString` 模式彻底消除游标与模式堆分配；`Cursor::next` 接入叶节点与 `direct_arg0` 直连融合，`CallNativeRaw + IntoIterator` 直接下沉游标目标并链接期预判 `IterNextData::is_cursor`；新增 `DropStrRef`/`CopyStrRef`（覆盖 `&str` 移动、克隆与共享 reborrow）并融合 `CopyStrRef(Clone) + StrSliceLen` 零克隆取长度，大幅提升字符串切片长度、字符串分割迭代与字符串键集合查询性能。
- 将独立版本工具链管理器 `rils-up` 拆出至独立仓库 [rils-lang/rils-up](https://github.com/rils-lang/rils-up)；主仓库环境包仅发布纯 Rils toolchain 归档（`rils`、`rils-analyzer`、文档与示例）及 `SHA256SUMS`。
- 移除残留的磁盘标准库声明目录 `crates/rils_builtins/stdlib` 与过程宏 crate `rils_builtins_macros`，将模块树、prelude 重导出与变参宏入口迁入 `rils_builtins` 静态 Rust 表；`rils-analyzer`、工具链压缩包与 VS Code VSIX 不再需要携带独立 `packages/rils_stdlib` 或配置 `RILS_SYSROOT`。
- 字节码编译接入单遍前端分析（预先幂等挂载标准库字节码 `impl`，无 trait 默认方法调用时免除第二遍全项目前端分析），并将 `rils_frontend` `ModuleCache` 升级为支持 `impl` 方法体/内联 `mod` 豁免及按模块依赖图/导出表的细粒度失效。
- 将宿主无关的 C ABI（`rils_capi`）、`.NET Standard 2.1` C# facade（`Rils.CSharp`）及对应绑定/构建/Unity 导出脚本拆出至独立仓库 [rils-lang/rils-capi](https://github.com/rils-lang/rils-capi)，按稳定发布的 Rils 版本演进。

### Fixed

- 修复函数或固有 `impl` 方法省略返回类型标注（如无 `-> ()` 的辅助函数）时，在声明之前被调用、在同 `impl` 块内调用或跨文件调用时类型推断停留在 `Unknown`，进而在 `match`/`if`/`if let` 或函数返回位点被期望类型静默覆写而漏报类型不匹配的问题；同步完善 `if`/`if let` 单元分支静态检查与增量 `ModuleCache` 对无显式签名函数/方法体改动的失效判定。
- 修复 `rils-analyzer` 在 `impl` 块内使用 `Self { ... }`、`Self::Variant { ... }` 构造实例与 `Self::` 关联路径时无法解析目标类型，导致字段补全、字段悬停、字段跳转定义与 `Self::` 关联项补全缺失的问题。
- 修复 `rils-analyzer` 与编辑器解析恢复的若干体验问题：
  - 补齐内建、宿主与项目模块悬停（悬停 `std::fs::read_to_string` 中的 `std`/`fs`、`use std::fs;` 或别名 `fs::` 均显示 `mod ...` 与 `rils_builtins` 模块文档）；
  - 将 `use` 别名解析改为基于词法 token 的作用域感知提取，修复输入 `use std::fs;` 后键入未完成 `fs::` 时无法弹出模块成员补全的问题（同时支持 `as` 重命名、分组 `use` 与局部 `use`）；
  - 扩展编辑器容错解析器 `parse_for_editor`（严格解析器仍报错），在空 `match expr {}`、未写完的 `match` 分支与尚未补全 `{}` 的 `if let`/`while let`/`if`/`while`/`for`/`let ... else` 编辑态下保留 scrutinee 悬停、模式绑定类型推导与行内提示；
  - 修复 `if let`、`while let` 与解构 `let`/`for` 重复发射行内类型提示（如 `: string: string`）以及显式标注类型的解构 `let` 仍误发提示的问题。
- 修复 `rils_driver` 在路径 `canonicalize()` 失败回退时未规范化相对路径导致同一入口文件分配重复 `SourceId` 的问题。
- 修复静态所有权检查中 `is_container_extract` 在拥有型接收者调用（如 `v.iter_mut().take(2)`）上误剥离源可变借用租约的问题，以及字节码 VM `LayoutTable` 未将 `Iter<T>` 标记为可能包含引用导致惰性包装借用迭代器的 `Iter<i32>` 跳过运行时逃逸检查的问题。
- 修复静态借用检查器在通过不可变引用（如 `&[T]` 或 `&Vec<T>`）隐式 reborrow 调用 `&mut self` 方法时未静态报错的问题，以及字节码链接期 `SlicePlan`/`ArrayIter` 因结构化类型路径名为 `"[T]"`/`"[T; N]"` 导致切片方法回退 `Value` 桥接拷贝的问题。
- 修复 AST 解释器在临时值（如 `map.into_iter().next()`、`make_vec().push(...)`、`Counter::new(1).bump(1)`、`StepIter::new(...).next()`）与原生结构体字段 place（如 `holder.range.next()`）上调用 `&self`/`&mut self` 方法时未自动借用或错误移出接收者的问题，与字节码 VM 行为保持一致。
- 修复有符号整数最小值负字面量（如 `-128i8`、`-32768i16`、`-2147483648i32`、`-9223372036854775808i64`、`-170141183460469231731687303715884105728i128`、`-isize` 最小值及按上下文推导的无后缀 `-128` 等）在表达式、`const` 声明与 `match` 模式中被误报正操作数越界的问题，同时保留用户自定义 `Neg`、一元运算符优先级（`-128.abs()`）、双重取负（`--128i8` 溢出）及正值越界诊断语义。
- 修复多文件 `rils.toml` 项目中跨文件固有 `impl` 实例方法（如 `c.score()`）、关联函数与构造器（如 `Counter::new(...)`、`crate::models::Counter::new(...)`、省略泛型实参的 `Boxed::new(...)`）的类型推导、泛型约束检查与 Analyzer 定义/悬停解析。
- 修复共享前端符号分析将已解析推导类型（如导入别名指向的标准库类型）按外层模块同名用户声明错误重绑定的问题，以及 HIR 在未标注返回类型的派生方法上因共享合成源码范围误取同位置其他方法返回类型的问题。
- 修复一批解释器与字节码 VM 行为不一致与借用安全问题：`str::chars()`/`str::bytes()` 统一按 Rust 语义绑定 receiver 借用并在字节码 VM 中通过 `VmStrRef` 的 `BorrowHeader::child_count` 租约阻止存活期间原位修改 `VmString`；修复 `str::lines()` 在字节码 VM 误删末尾孤立 `\r`、MIR NLL 提前释放混入 `scope_cleanups` 导致 `continue` 误清外层引用、嵌套子表达式与 `while`/`for` 中 `break expr` 的类型检查/控制流传播差异、字节码赋值顺序（统一为先右值后左值）、导入的单位枚举变体作方法接收者（`use Color::Red; Red.code()`）以及解释器对临时值投影隐式 reborrow（如 `take_shared(make_holder(&mut x).r)`）的错误拒绝。
- 修复 `rils-analyzer` 与 VS Code 插件若干 0.5 特性缺口：补齐 `&T`/`&mut T` 借用数值与宿主类型接收者的点号补全和签名提示、内置与用户宏（`format!`/`print!`/`println!`/`assert!` 等）的 `signatureHelp` 与补全文档、用户类型 `Type::` 固有 `impl` 关联函数/方法补全、缺失关键字（`static`/`macro`/`true`/`false`）补全与宿主方法文档换行转义，并在 VS Code 插件补齐 `keyword`/`macro` 语义 token scope 及 `impl Trait for &T`/`&[T]` 语法高亮。
- 完善 `#[derive(Debug)]` 的跨模块与规范 trait 身份静态校验（改由 `NATIVE_DERIVES` 的 `fields(core::fmt::Debug)` 在解析后统一检查字段与泛型实例约束，生成规范 `core::fmt::Debug` / `core::fmt::Formatter` / `core::fmt::FormatError` 实现并修复模块内遮蔽 `trait Debug`、`Formatter` 或 `FormatError` 时的误匹配与误报）；同时修复同一结构体/枚举同时派生 `Clone` 与 `Default` 等多个 derive 时因共享合成 `Span` 导致类型推导、`DefMap`、`CallableDefinitions` 与 HIR 误混方法签名或目标实现（如 `T::default()` 误报期望 1 个参数）的问题。
- 完善共享引用权限静态诊断：将延迟共享投影/克隆约束从顶层泛型函数扩展至泛型方法（`impl<T>`、方法级泛型参数与泛型 trait impl）和任意作用域深度的局部泛型函数，补齐标准库泛型容器（如 `Vec<&mut T>`、`Box<&mut T>`）与非 `DerefMut` 智能指针路径检查，并在共享路径遇到尚未解析的类型（`Unknown`、未绑定类型变量、未归约关联类型或未声明名义类型）时显式报错而非静默放行。

## 0.4.0 - 2026-12-01

### Breaking Changes

- **文件入口与模块边界调整。** 包含顶层可执行语句的文件视为 script，仅可作为入口运行；仅含声明的文件视为 lib，可供其他模块导入。内联模块与 lib 不再允许顶层 `let` 或可执行语句，请改用 `const` / `static` / `static mut` 和函数。目录默认执行 `main.rils`，无入口的库资产可按名调用公开函数但拒绝直接执行。
- **字段与模块可见性收紧。** 命名结构体的字段默认仅在定义模块及其子模块内可见，跨模块直接读写、构造或解构须显式声明 `pub` 或受限可见性（`pub(crate)`、`pub(super)`、`pub(in 路径)`、`pub(self)`）。共享前端统一拒绝跨模块访问私有函数与私有类型；宿主按完整名称调用字节码函数时也会检查全部父模块可见性。
- **所有权、Copy 与 Trait 孤儿规则。**
  - 用户 `struct` / `enum` 不再根据字段自动获得 `Copy`，必须显式 `impl Copy` 或 `#[derive(Clone, Copy)]`；`Copy` 显式继承 `Clone`，并递归校验全部变体与字段。
  - 强制执行 trait 孤儿规则：trait 或目标类型至少一方须声明在当前项目中；禁止为内建或宿主类型编写固有 `impl`，请改用本地 trait `impl`。
  - 共享引用权限修正：通过共享引用取出内部 `&mut` 不再获得写权限；借用型方法值（`&self` / `&mut self`）不再允许捕获局部引用保存为函数值。
- **标准库全局符号、类型与约束收拢。**
  - 移除 `type_of` 及独立/全局函数 `clone`、`unwrap`、`unwrap_or`、`is_some`、`is_none`、`is_ok`、`is_err`。标准库普通函数仅在明确模块路径下提供，不再自动进入全局或 prelude（prelude 仅提供宏、类型、trait 与真实枚举变体 `Some`/`None`/`Ok`/`Err`）。
  - 移除名义类型 `Array<T>`，固定数组统一写作 `[T; N]`；借用数组与 `&[T]` 不再接受消费式 `into_iter()`（改用 `iter()`）；`Box<T>` 等原生包装类型的私有字段禁止用结构体字面量构造（改用 `Box::new` / `into_inner`）。
  - `print!` / `println!` 改为 Rust 风格格式字符串语法（除空 `println!()` 外首参数须为编译期字面量），格式化参数按临时借用传递；`std::io::write` / `write_line` 及断言自定义消息要求 `Display`。
  - 运算符、比较与集合约束统一接入标准库 trait：算术 `+ - * / %` 使用 `Add`/`Sub`/`Mul`/`Div`/`Rem<Rhs = Self>`，单目 `-`/`!` 使用 `Neg`/`Not`（整数 `!` 为同宽度按位取反），比较使用 `PartialEq`/`PartialOrd`（`PartialOrd` 继承 `PartialEq`）；`Hash` 迁移为 `hash<H: Hasher>(&self, state: &mut H)` 方法；`HashMap`/`HashSet` 键操作要求 `Eq + Hash`，有序集合要求 `Ord`，复制查询要求 `Clone`，`Cell<T>::get()` 要求 `T: Copy`，`Vec::new()` 等空集合构造须有可确定的元素类型。
  - 函数、impl、方法与关联类型泛型列表不再允许默认类型参数；`Fn`/`FnMut`/`FnOnce` 能力约束接入泛型与原生回调（重复回调要求 `FnMut`/`Fn`）；消费式集合 `into_iter()` 返回各自具体迭代器类型（`HashMapIntoIter` 等），`Iterator` 适配器统一返回 `Iter<T>`。
  - `match` 模式语义修正：可见标量常量按值匹配而非作为新绑定变量；无后缀标量模式按 scrutinee 类型检查并拒绝越界或错类型模式；`Option`/`Result` 及变体按声明身份解析，允许用户根声明遮蔽 prelude 名称。
  - 类型占位符 `_` 在类型签名中保留给可信标准库声明包。
- **项目配置与 CLI 变更。**
  - `rils.toml` 的 `[project].script_paths` 更名为 `src`（支持单路径或路径列表，默认 `"src"`）。
  - 根 `rils` crate 改为纯 Rust 嵌入库，命令行工具迁至独立的 `rils_cli` 包（产物仍为 `rils`）；无参数执行 `rils` 显示帮助，交互会话请使用 `rils repl`。
  - CLI 运行文件、项目或字节码默认仅输出程序写出的标准输出内容，不再默认回显返回值；需要打印非 `()` 返回值时使用 `rils run --print-result`。默认步数上限放宽为平台 `usize::MAX`，可通过 `--max-steps N` 指定限额。
- **磁盘格式、Host Manifest 与 C ABI 升级。**
  - `.rilbc` 磁盘格式由 v5 升级为未冻结的实验性 **v8**，`BYTECODE_LANGUAGE_VERSION` 升级为 **`0.4.0`**；移除旧数字 `BuiltinId`/`CallRuntime`/`CallIntrinsic`，引入 `native_imports`/`CallNative`、类型见证、索引化构造/字段/模式编码、模块数据表（`const`/`static`）、函数调用能力表及 `--strip` 裁剪标志。所有旧 `.rilbc`、Unity `.bytes` 和内嵌字节码的 `.rilslib` 须从源码重新编译。
  - Host Manifest 二进制与 JSON 格式由 v2 升级为 **v5**，新增 16 字节字段化 `InlineValue`、宿主函数重载 set、宿主 enum 底层整数/稀疏判别值与 `[Flags]`/`BitFlags` 元数据；继续兼容读取 v1–v4，重新导出或链接时统一写为 v5。
  - C ABI 由 version 4 升级为 **version 7**，新增 `RilsHostTypeV2`/`V3`、`RILS_VALUE_INLINE_VALUE`、宿主 enum 注册、输出回调 `rils_runtime_set_output_callback`、宿主值格式化回调 `rils_runtime_set_host_value_formatter`、一键授权标准库宿主能力及线程绑定拥有型 `RILS_VALUE_STRING` 句柄。
- **Rust 嵌入与底层扩展 API 变更。**
  - `eval`、`Engine::eval*` 与 `BytecodeModule::execute*`/`call*` 改为返回不透明句柄 `RilsValue`（通过 `with_ref`、`with_native_view`、`get_cloned`、`into_owned`、`field` 访问）。
  - 运行时 `Value` 收拢为 `Native` / `Dynamic` / `HostObject` 三类物理存储，删除全部旧逐类型数据/容器/引用/迭代器/声明变体、`BuiltinId` 及 `Value::as_*`/`from_*` 标量辅助方法；类型与模块声明分离到 `Declaration`/`Binding`。
  - 标准库原生桥接迁移为声明驱动协议（`NativeInput`、`NativeOutput::prepare`、`BoundNative`、`NativeCallContext`、`NativeCursor`、`FormatRegistration::view/leaf` 与独立 `rils_value` crate），底层 `HostFunctionHandler`/`BytecodeHostHandler` 改收 `Vec<Value>`，`BytecodeHost::register_function` 替换 `print`/`println` 时改为接收原始实参。
  - `rils_syntax` 移除 `Stmt::Public`（改用声明自带 `Visibility`）与 `TokenKind::Eof` 哨兵；裸 `rils_syntax::parse` 不再隐式注入标准宏与派生，解析完整语言源码请使用 `rils_frontend::parse`。

### Migration

- **项目与脚本源码：**
  - 将 `rils.toml` 中的 `script_paths` 改为 `src`；内联模块顶层 `let` 迁为 `const`/`static` 并将可执行逻辑移入函数；script 末尾若手动调用自身 `main()` 请删除该行。
  - 为跨模块直接访问的结构体字段和函数补充 `pub` / `pub(crate)` 等可见性；为需要值复制的 struct/enum 显式添加 `#[derive(Clone, Copy)]`；将外部类型上的固有 `impl` 改为本地 trait `impl`。
  - 将 `println!(a, b)` 改为 `println!("{} {}", a, b)`；将全局 `clone(x)`、`unwrap(x)`、`is_some(x)` 等改为方法或 trait 调用；`Box { value }` 改为 `Box::new(value)`；`Array<T>` 改为 `[T; N]`；借用数组/切片迭代改用 `iter()`；为泛型算术/比较/集合/回调补充相应 trait bound（如 `Add`、`PartialOrd`、`Eq + Hash`、`FnMut`、`T: Copy`），为 `Vec::new()` 等空集合补充类型标注；`match` 中避免把可见常量名当作捕获变量。
- **CLI 与预编译资产：** 启动交互会话改用 `rils repl`，需要回显字节码返回值改用 `rils run --print-result`；从源码重新编译所有 `.rilbc`、Unity `.bytes` 及含字节码的 `.rilslib`。
- **Host Manifest 与 C/C#/Unity 宿主：** 重新导出或链接 Host Manifest v5，并将原生 DLL、生成的 P/Invoke 与 `Rils.CSharp` facade 成套更新至 C ABI v7；字符串句柄接收方须通过 `rils_string_size/write` 复制并调用 `rils_string_destroy` 消费；宿主 enum 经 `RilsHostTypeV3` 注册。
- **Rust 嵌入与扩展代码：** 改用 `RilsValue::with_ref` / `with_native_view` / `get_cloned` / `into_owned` 读取执行结果，标量构造改用 `Value::from(native_*(...))`；通过 `BytecodeHost::set_output_handler` 捕获格式化输出；完整源码解析改用 `rils_frontend::parse`；自定义 AST/前端集成按 `Visibility`、`ExternalModuleExport`、`BuiltinDeclaration` 与 `CompilationSession::replace_project` 新签名调整。

### Added

- **语言与类型系统：**
  - 模块、script 与内联模块支持显式类型的 `const`、`static` 与 `static mut`（宿主实例间静态量隔离）。
  - 支持受限可见性 `pub(self)`、`pub(super)`、`pub(in 路径)`、`pub(crate)` 与结构体字段级可见性。
  - 词法引用支持自动作用域推导、函数参数引用返回，以及在局部作用域内存入 `Option`/`Result`/`Vec`/tuple/数组与泛型实例；支持 `&[T]` 借用切片与 `const N: usize` 数组长度参数。
  - 支持 `struct`/`enum`/类型别名尾部默认类型参数、条件 trait impl（含条件 `Copy`）、trait 默认方法体（支持跨文件展开与重导出）、带泛型参数的 trait 与 `Fn`/`FnMut`/`FnOnce` 能力约束、泛型自由函数与 impl 方法编译期实例化、关联类型投影、父 trait 方法调用与本地 trait 为内建/结构/引用类型实现。
  - 支持临时值上的连续字段与索引投影（如 `make().items[i].value`）、`Type::method(...)` 与原生关联/带 capability 宿主函数值、多层 `pub use` 重导出（含枚举变体与外部函数）、前向类型/函数导入、prelude 名称遮蔽及经 `Box`/`Vec`/`HashMap`/`HashSet` 的递归数据结构。
  - 支持 `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]`（含泛型结构与枚举的条件派生）。
- **标准库与集合：**
  - 建立由 Rust 声明源统一生成的 `rils_stdlib`、`rils_value` 与 `rils_native` 体系。
  - 新增 `Rc<T>`/`Weak<T>`、`Cell<T>`、`RefCell<T>`、`VecDeque<T>`、`BinaryHeap<T>`、`BTreeMap<K, V>`、`BTreeSet<T>`、`Box::new`/`into_inner` 及更多集合 `Default` 实现。
  - 为数组、`Vec`、`HashMap`/`BTreeMap`、`HashSet`/`BTreeSet` 增加借用 `iter()`，消费式集合迭代与字符串迭代改为按需产出元素。
  - 新增 `core::fmt::{Display, Debug, Formatter, FormatError}` 与完整 Rust 风格格式说明符（对齐、填充、进制、科学计数法、精度与 `{:#?}`）。
  - 新增标准运算符与比较/哈希/回调 trait：`Add`/`Sub`/`Mul`/`Div`/`Rem`、`Neg`/`Not`、`Ordering`/`PartialEq`/`PartialOrd`/`Ord`、`Hasher`/`DefaultHasher`、`core::ops::{apply_twice, combine, chain}` 与 `Option::filter`。
  - 新增可运行的 `examples/base64` 多模块项目示例。
- **字节码、CLI 与性能基础设施：**
  - 新增 `rils compile --strip`（以及 Rust API `to_stripped_bytes` / `write_stripped_file`）裁剪诊断符号并减小字节码体积；新增 `rils run <project_dir>`、`--print-result` 与 `--max-steps`。
  - 字节码全面支持 `print!`/`println!`、模块数据表与 `BytecodeModule::instantiate()` 静态实例、带 capability 宿主函数值及宿主 enum 稀疏判别值/flags 匹配。
  - 实现 12 种整数紧凑标量帧与混合帧执行、原生导入预链接、索引化记录/变体构造与借用模式探测、数组/集合 `Contiguous` 连续存储与延迟递归布局、`HashMap`/`HashSet` 哈希索引、增量声明传递、引用句柄布局复用与迭代器结果分配缩减。
  - 新增独立的 `tools/rils-bench` release 基准工具（`python tools/benchmark.py`）与真实 LSP 性能复测入口 `tools/benchmark-analyzer.py`。
- **宿主、C API、C# 与 Unity 集成：**
  - Host Manifest v5、C ABI v7 与 `Rils.CSharp` 贯通 16B `InlineValue`、宿主函数重载 set、真实宿主 enum 与 `[Flags]`/`BitFlags`、拥有型 UTF-8 string 句柄、同步输出回调、宿主值格式化回调及一键启用标准库宿主能力。
  - Unity 绑定生成器基于统一 Binding IR 同步产出 `.rilhm` 与直接 C# handler（`Assets/RilsGenerated/Bindings/*.g.cs`），支持 `rils.toml` 的 `[unity.bindings].assemblies` 配置与 `--check` 校验。
- **工具链分发与安装：**
  - 新增 Windows、Linux 与 macOS 预编译平台环境包与校验和发布工作流，以及 Windows 自包含交互式安装器。
  - 新增独立版本线（`0.1.0`）的原生多版本工具链管理器 `rils-up`（支持全局默认、`.rils-version`、一次性 `rils +<version>` 与 `rils-up self update`）。
- **Analyzer 与 VS Code 编辑器：**
  - 标准库作为可信语言包随 CLI 与 VSIX 分发；VS Code 优先使用内嵌同版本 `rils-analyzer`。
  - Analyzer 支持按项目隔离的宿主契约与 Manifest 热重载（新增 `hostManifestProjects` LSP 配置，顶层 `hostManifestPaths` 仅作用于独立文件）。
  - 建立会话内稳定的 `SourceId`/`ModuleId`/声明身份与项目声明/导出缓存，复用最终项目分析与模块级函数体编辑结果，并对未完成编辑与临时语法错误提供容错恢复。
  - VS Code 升级为 TypeScript 实现并支持范围增量同步、逐类型可悬停/跳转的行内推导类型提示、trait/泛型/tuple 补全与精确方法 F12 跳转/签名帮助。

### Changed

- 抽离 `rils_value`、`rils_native`、`rils_stdlib`、`rils_execution`、`rils_driver`、`rils_project` 与 `rils_bytecode`，解除 `rils_bytecode` 对 `rils_runtime` 的常规依赖；共享前端在 AST 之外通过 `DefId`/`ExprId`/`ImplId` side table 保存语义结果，不再原地改写 AST。
- CLI 与字节码默认跳过无人使用的 `()` 结果指令，减小热循环执行指令数。

### Fixed

- 补齐解释器与字节码编译器在所有权诊断、impl 冲突/孤儿规则、模块私有可见性、前向模块类型与函数导入、按 `use` 依赖顺序初始化、跨模块同名类型/变体身份、嵌套结构 `match` 穷尽检查、泛型回调作用域、receiver 身份与严格 trait impl 匹配上的一致性。
- 修复解释器深递归表达式求值栈增长检查，以及 VM `for` 循环与 `match`/`break`/`continue` 退出作用域时的局部引用释放。
- 修复 Analyzer 单独打开项目文件或新项目时的自动发现、编辑后跨文件定义/引用与重导出刷新、未完成语句丢高亮/悬停/补全、`#[derive]` 覆盖关键字高亮，以及 Host Manifest 异常和 LSP 关闭挂起问题。

## 0.3.0 - 2026-08-22

### Breaking Changes

- Host Manifest 二进制与 JSON 格式提升为 v2，新增命名宿主类型、单继承和逻辑类型到 ABI transport
  的映射。Runtime、CLI 和 Analyzer 仍可读取 v1，重新导出或链接时会写为 v2。
- C ABI 从 version 2 提升为 version 4。version 3 引入 trait implementation 枚举和 opaque script
  value 生命周期接口；version 4 新增 `rils_runtime_register_host_types` 和
  `rils_runtime_register_host_functions_v2`。使用命名宿主类型的调用方必须先注册类型，再以逻辑类型
  与 transport 分离的参数结构注册函数；`rils_script_value_call_trait` 同步增加逐参数 transport/逻辑
  类型描述数组。仅使用 primitive/`HostHandle` 的宿主函数旧注册入口继续兼容。
- `.rilbc` 格式由 v4 提升为 v5，新增经过 verifier 校验的 trait implementation 表；已有 `.rilbc`、
  Unity `.bytes` 和 `.rilslib` 内嵌模块需要从源码重新编译。

### Migration

- 从 0.2.x 升级后，使用源码重新生成所有 `.rilbc`、Unity `.bytes` 和内嵌字节码的 `.rilslib`；v5
  loader 会明确拒绝旧格式文件。
- 重新导出或链接 Host Manifest，使其写为 v2。v1 Manifest 仍可被 Runtime、CLI 和 Analyzer 读取，
  但不再应作为新发布产物。
- C/C# 宿主必须将 native DLL、`rils.h` 生成的绑定和 `Rils.CSharp` facade 成套更新至 C ABI v4。
  使用命名宿主类型时，先注册类型表，再通过 v2 函数注册接口提供逻辑类型与 transport 描述；持久
  script value 的 trait 调用也要传入逐参数描述数组。

### Added

- 增加解释器与字节码 VM 共享的 `ExecutionLimits`，默认将脚本调用限制为 1024 层。AST 解释器会
  按需增长栈段，字节码 VM 继续使用显式帧；两者超限时均返回可诊断错误，不再依赖宿主线程栈崩溃。
- Host Contract、编译器、Runtime、Analyzer 和 C# facade 现已贯通命名宿主对象类型与单继承；派生
  类型可传给基类参数并调用继承的 receiver 方法，当前在 C ABI 上统一使用 `HostHandle` transport。
- C# trait 调用可为参数携带逻辑宿主类型；RilsForUnity 生命周期回调现以
  `unity_engine::GameObject` 暴露宿主对象，而不是丢失类型信息的裸 `HostHandle`。
- `Rils.CSharp` 增加与 handler 分离的宿主模块/函数 descriptor、确定性稳定 ID 和单模块
  `.rilhm` builder；Unity 集成可由同一份 Binding IR 生成编译期契约并注册 Player 静态绑定。
- 增加内建 `Default` trait 和 `#[derive(Default)]`。基础标量、tuple、数组、`Option` 与空集合具有统一默认值；Struct 派生会检查每个字段的 `Default` 约束，并由解释器、字节码编译器和 Analyzer 共享同一展开结果。
- Trait 支持声明 supertrait；解释器、编译器和 Analyzer 会统一要求 impl target 满足全部 supertrait。RilsForUnity 的 `RilsBehaviour` 现在继承 `Default`，新建模板会自动添加 `#[derive(Default)]`。
- impl 内的 `Self` 现在统一解析为当前具体类型，支持在解释器和字节码中使用 `Self { ... }` 与
  `Self::associated(...)`；Analyzer 会显示具体类型声明，并为类型及关联方法提供定义跳转。
- 字节码、C API 与 C# facade 支持发现具体 trait 实现、通过 `Default` 构造持久 opaque script value，
  并以 trait 方法身份连续调用；RilsForUnity 生命周期不再依赖源码正则或同名模块函数。

- 增加实验性 `.rilslib` 库容器、`rils library compile/verify` 命令和严格加载校验；库项目自身的
  `[lib].prelude` 现在会参与独立库编译。当前阶段先支持显式导出与验证，二进制依赖链接仍在后续实现。
- RilsForUnity 在 Editor 启动时自动校验内置 Host Manifest；缺失、损坏或与当前绑定不一致时会
  原子重建并重新导入 `.rils` 资产，不再要求用户先执行生成菜单。
- `compile_file` 允许把库自身 `[lib].prelude` 作为资产入口编译，保证只注入一次并同时加载库项目；
  RilsForUnity 同步增加空脚本和完整 `RilsBehaviour` 模板的右键创建菜单。
- Struct 现在支持 `struct Name;` 单位声明和 `struct Name {}` 零字段声明；RilsForUnity 的
  `RilsBehaviour` 创建模板使用 prelude 自动导入的 trait，不再生成显式 `use`，并会把重名或含空格的
  文件名规范化为合法 Rils 模块标识符。

- `use` 增加公开成员通配导入和递归分组导入，支持 `use path::*;`、别名、嵌套
  `use path::{item, child::{nested, other}};`。
- Analyzer 增加项目级跨文件公开导出索引，编辑器可以在工作区范围内解析和跳转符号。
- Unity 运行时 facade 和导出流程迁移到独立的 `RilsForUnity` 项目，Rils 主仓库保持宿主无关。
- Host interop 增加 session-bound `HostHandle`、C# 宿主注册桥接，以及 Unity 生命周期测试支持。
- Host Manifest 支持 `.rils/manifest/**/*.rilhm` 多 fragment 自动发现和兼容片段合并；冲突声明
  仍然报告错误。

### Fixed

- Analyzer Hover 现在会标注类型的定义模块，以及 field/enum variant 所属的类型；struct 和 enum
  声明最多展示前 8 个成员，并明确提示剩余数量，避免大型类型产生过长的 Hover。
- Analyzer 的项目索引现在会跨模块保留公开函数的完整签名与展示声明；通过显式、分组或通配
  `use` 导入的函数可参与调用结果推导，Hover 不再显示未知类型，未标注的局部变量也会恢复
  `: Type` inlay hint。编辑导出文件时会先分析最新文本再刷新项目索引，避免类型信息短暂丢失。
- Struct 字段声明、成员访问与 `Type { field: value }` 实例化字段现在会显示 `field name: Type`；
  Analyzer 会根据 receiver 或构造类型关联字段定义，支持同文件及跨模块定义跳转，并为 impl 内的
  `self`、`&self` 与 `&mut self` 引用保留实际 receiver 类型。Windows 上来自 VS Code 的等价文件
  URI 会先统一到项目索引使用的形式，避免同一打开文件被重复分析后丢失字段类型和跳转信息；
  对引用 receiver 的字段借用也会保留完整类型，例如推导为 `&mut Vec<Task>` 而非 `&mut _`。
- Analyzer 现在会从数组、集合、Range 以及自定义 `Iterator` / `IntoIterator` 的关联类型推导
  `for item in iterable` 的循环绑定类型，并显示 `item: Type` inlay hint。内建方法的嵌套泛型返回
  类型会保留具体实参，因此 `values.into_iter()` 可显示完整签名并继续推导循环项类型；VS Code
  也会按普通类型相同的 scope 高亮 `Vec`、`HashMap` 等内置类型，并在源码及 Hover 代码块中
  用独立的 enum member scope 高亮 enum variant；方法 receiver `self` 在声明和方法体中统一按关键字高亮。
- Analyzer 现在会在补全列表和 Hover 中显示用户函数、泛型类型、trait、固有方法及 enum variant 的完整
  声明；泛型 receiver 的方法返回值会按实际类型实参推导。跨文件 `use` 导入保留真实符号类别，
  record/unit/tuple enum variant 在构造与 match 模式中均可正确识别并跳转。
- 宿主类型现在会在 frontend 名称解析阶段统一规范化完整身份；`use module::*`、显式类型导入和
  `as` 别名可用于函数参数、字段及嵌套类型，编译器与 Analyzer 不再因短名丢失继承 receiver 方法。
  未导入的宿主短名和多个通配导入产生的同名类型会在 lowering 前给出明确诊断。
- Trait implementation 元数据现在保留声明 `SourceId`；RilsForUnity 导入项目级 module 时仅为当前
  `.rils` 源文件创建 entry 子资产，不再把其他脚本的 `RilsBehaviour` 实现重复挂到每个主资产下。

## 0.2.0 - 2026-08-16

### Breaking Changes

- `.rilbc` 格式由 v1 提升为 v4：除显式整数转换和稳定 ID 的 intrinsic 调用指令外，v4
  增加来源文件表，并让所有持久化 Span 携带 `SourceId`。已有 `.rilbc`/Unity `.bytes` 需要从
  源码重新生成。

- 移除原有的 `int` 和 `float` 类型名。整数与浮点数现在使用明确的 Rust 风格类型：
  `i8`、`i16`、`i32`、`i64`、`i128`、`isize`、`u8`、`u16`、`u32`、`u64`、`u128`、
  `usize`、`f32` 和 `f64`。
- 无约束整数与浮点字面量分别默认推断为 `i32` 和 `f64`。数组、Vec、tuple 字段和集合长度相关
  的索引统一使用 `usize`。
- Rust 宿主侧原有的通用整数/浮点 Value 表达已替换为具体数值 variant；依赖旧 `Value::Integer`
  或 `Value::Float` 的宿主代码需要迁移到对应的具体类型。

### Migration

- 将脚本中的 `int` 替换为实际需要的整数类型；一般业务整数使用 `i32`，索引和集合长度使用
  `usize`。
- 将脚本中的 `float` 替换为 `f32` 或 `f64`；未显式约束的小数字面量仍默认使用 `f64`。
- 更新宿主函数签名、Analyzer 断言和序列化代码，使其保留具体数值类型，不再执行隐式整数/浮点
  扩宽。
- Unity 发布流程应在 Editor 或构建阶段生成 `.rilbc`/`.bytes`，Player 通过
  `RilsRuntime.LoadBytecode(byte[])` 加载。`.rilbc` v4 包含 `usize/isize` 时与目标指针宽度相关，
  32 位和 64 位产物不能混用。

### Added

- SourceId 已贯通 lexer/parser、静态分析、HIR/MIR、字节码格式与 verifier、解释器、Analyzer、
  CLI 和 C API。项目及兼容模块加载会为每个脚本分配确定的来源标识，跨文件编译和运行错误可报告
  实际依赖文件；Analyzer 的符号 ID、定义与引用也保留文件身份。
- 增加 `HashMap<K, V>` 与 `HashSet<T>` 的拥有型运行时实现、共享内建声明和字节码 core imports。
  首版支持标量 `Eq + Hash` 键、CRUD、Map 的拥有型查询/键值迭代、Set 集合代数以及消费式 `for`；
  Analyzer 同步补全 `std::collections`、构造函数和实例方法。
- string 增加 `len/is_empty/contains/starts_with/ends_with/find/trim/replace`；数组和 Vec 增加
  `is_empty`，Vec 增加 `clear/truncate`。这些方法共享内建声明，并已贯通解释器与字节码 VM。
- string 增加 Unicode 大小写、首尾裁剪、重复、反向查找、前后缀剥离，以及
  `chars/bytes/lines/split` 拥有型迭代；内建迭代器增加 `count/last/nth/collect_vec/take/skip/rev`，
  可链式使用并直接进入 `for`。Analyzer 补全和解释器/字节码 VM 使用同一声明。
- `Iterator` 增加通用默认方法 `map/filter/filter_map/fold/for_each/any/all/find/position/enumerate`；
  现有消费与适配方法也可由自定义 `Iterator` 实现复用。谓词查询支持短路，`filter/find` 通过
  `&Item` 检查非 Copy 元素。Analyzer 同步提供内建和自定义迭代器的方法补全。
- 数组和 Vec 增加不移动查询值的 `contains(&T)`；Vec 增加拥有型 `insert/remove/swap_remove/extend`，
  并在元素仍被引用时拒绝会使索引失效的重排操作。
- Option 增加 `expect/take`，Result 增加 `expect/ok/err`，以便在不手写 match 的情况下提供上下文错误、
  取出可选值或在 Result 与 Option 之间转换。
- Option 增加 `or/xor/replace`，覆盖备用值选择、互斥存在判断和原地替换；编译器 lowering 现在保留
  receiver 的静态类型，用于可靠区分不同内建类型上的同名方法。
- Result 增加 `unwrap_err/expect_err`，使错误侧提取与现有成功侧 `unwrap/expect` 保持对称。
- Option 增加惰性的 `map/and_then/or_else`，Result 增加 `map/map_err/and_then/or_else`；回调签名支持
  方法级泛型推断，解释器与字节码 VM 行为一致，Analyzer 可直接从共享内建目录提供补全和签名。
- 增加共享 `rils_builtins` crate，通过声明宏和递归类型表达式集中描述内建 module、primitive、
  struct、enum、trait、function、成员、稳定 intrinsic ID、实现后端和文档。首批整数 intrinsic、
  标准模块签名和 Analyzer 符号开始复用编译期静态表，不依赖外部标准库文件。
- 增加 `Target::try_from(integer)`、`to_f32/to_f64`，以及整数的 `checked_*`、`wrapping_*`、
  `saturating_*` 和 `overflowing_*` 加减乘方法；checked 除法和余数也已提供。
- 整数增加位计数、前导/尾随零、旋转、`pow`、`div_euclid/rem_euclid` 和 `abs`；同时补齐
  neg/abs/pow 的 checked、wrapping、saturating、overflowing 模式，并覆盖 signed MIN、除零和
  幂溢出边界。
- 整数增加 `MIN/MAX/BITS` 关联常量、`swap_bytes/reverse_bits`，以及 shift 的 checked、wrapping、
  overflowing 模式；共享声明同步驱动类型推断、解释器、字节码 VM 和 Analyzer 补全。
- f32/f64 增加分类与符号判断、取整、`abs/signum/copysign`、`sqrt/recip`、`min/max/clamp` 和
  `mul_add`，并提供 `MIN/MAX/EPSILON/MIN_POSITIVE/NAN/INFINITY/NEG_INFINITY` 关联常量；解释器、
  字节码 VM、类型检查和 Analyzer 复用同一浮点 intrinsic 目录。
- 增加 Rust 风格整数 `as` 表达式以及 `1_i32` 形式的分隔后缀。静态检查只接受不会缩小类型范围
  的转换；`i32 as usize` 对负值运行时报错，`usize as i32` 等潜在有损转换直接拒绝。解释器、
  HIR/MIR、字节码 VM 和 Analyzer 使用同一规则。

- 增加共享 `rils_project` 项目模型和 `rils.toml`：支持项目名、多个 `src` 源码根以及可选
  `[host].manifest`，并按脚本相对路径自动建立模块目录。项目入口必须提供零参数 `fn main()`；
  项目模式不再使用外部 `mod name;`，无项目文件时保留旧加载行为。
- 增加 `crate::`、`self::`、`super::` 路径锚点，并同步解释器、静态分析、字节码符号解析和 VS Code
  高亮。Analyzer 可按项目目录及 `use` 别名补全子模块和目标文件的公开声明。
- Host Manifest 支持 `.rils/manifests/**/*.rilhm` 多 fragment 自动发现，以及 `rils.toml` 的
  `manifests` / `manifest_dirs`。Analyzer、源码编译与 CLI 复用确定性严格合并规则；新增
  `rils host-manifest link` 将开发期 fragments 链接为 Player 使用的单一 `.rilhm`。

- 增加编译期 `HostContract`、`compile_with_host`/`compile_file_with_host` 和
  `BytecodeModule::validate_host`。自定义宿主函数现在参与名称解析、类型检查、数值字面量约束和
  bytecode import 生成，不再局限于硬编码标准库导入。
- 增加严格、版本化的 Host Manifest v1 `.rilhm` 二进制格式，包括独立格式头、去重字符串表、固定
  函数记录、紧凑类型表、资源上限和覆盖规范 payload 的 FNV-1a-128 契约哈希。JSON 保留为显式
  Editor/工具交换格式，并可通过 `rils host-manifest compile/export-json` 转换。
- 增加 C ABI 的批量宿主函数注册、独立 capability 授权、统一 dispatcher、注册表冻结和显式
  module 宿主校验，以及二进制 Manifest 注册/导出。第一阶段反向调用支持 `()`、`bool`、
  `i32/u32/i64/u64` 和 `f32/f64`，并拒绝 dispatcher 重入 C API。
- 增加全部定宽整数、`isize`/`usize`、`f32`/`f64` 和 `char`，并支持根据标注、参数、返回值、
  运算及索引用法约束无后缀字面量。
- 增加实验性 `.rilbc` 显式磁盘格式，当前为 v4，包含独立的格式版本、语言版本、宿主 ABI、目标指针宽度、
  来源文件表、section 目录、CRC32、严格资源上限和加载后 verifier。
- 增加 `BytecodeModule::to_bytes/from_bytes/write_file/read_file`，以及 CLI 的 `compile`、`verify` 和
  `run` 子命令。
- 增加 `compile_file` 的递归外部模块编译，以及按名称调用公开字节码函数的宿主入口。
- 增加宿主无关的 `rils_capi` Windows x86_64 动态库、线程绑定 generation 句柄、panic 边界、
  标量值协议、源码编译、字节码加载、字节码内存/文件导出和实例调用接口。
- 增加 `.NET Standard 2.1` 的 `Rils.CSharp` facade，包括 `Compile/CompileFile`、
  `GetBytecode/WriteBytecodeFile`、`LoadBytecode/LoadBytecodeFile` 和标量转换。
- 增加 Python C# 绑定生成器、Windows C API 构建脚本，以及 Unity drop-in 包导出脚本。Unity 包将
  C# 源码放在 `Rils.CSharp/`，原生库放在 `Internal/x86_64/`。
- 增加 C API/C# 真实 DLL 冒烟测试、损坏字节码拒绝测试和编译—导出—加载往返测试。
- Analyzer 和 VS Code 插件可加载经过 verifier 的 `.rilhm`，宿主函数参与诊断、类型推断、hover 与
  语义符号；在模块路径的 `::` 后提供子模块/函数补全，并展示签名和 capability，支持模块 `use` 别名。

### Fixed

- 修复宏表达式片段对未闭合 `[]` 前缀执行解析时可能栈溢出的问题；`assert!(values[index] == text)`
  现在会稳定展开，并由所有权检查报告非 Copy 索引移出错误。

### Changed

- 重组 `examples/`：相关的基础语法合并为可验证单文件场景，并新增任务看板与遥测流水线两个标准
  多模块 Rils 项目；确定性示例现在同时校验解释器、字节码 VM 和固定返回值。
- Analyzer 为每个工作区文件分配稳定 `SourceId`，并以 `SymbolId` 关联定义和引用；定义跳转与查找引用
  不再通过名称猜测，能够区分局部遮蔽、不同文件的同名声明，并追踪项目模块中的公开函数引用。
- Analyzer 的 `.` 补全现在基于 receiver 表达式推断类型，并直接枚举共享内建目录中的 string、数组、
  Vec、Option、Result 等成员；LSP 同时声明 `.` 为补全触发字符，并能在成员名尚未输入完整时恢复分析。
- Analyzer 增加 signature help：输入 `(` 或 `,` 时可显示用户函数、Host Manifest 函数和内建方法的
  参数签名与当前参数位置，并能处理尚未闭合的调用、嵌套调用及集合字面量中的逗号。
- Parser 现在会在宏片段匹配前报告未闭合或错配的 `()`、`[]`、`{}`，避免编辑未完成调用时出现
  递归栈溢出。
- 内建目录现在统一描述现有 Option、Result、数组、Vec、Range、Iterator 与 Clone 成员的签名、receiver
  所有权和稳定运行时 ID；frontend 的成员类型、所有权分析、内建 arity、Analyzer 全局符号与解释器
  分派开始直接读取同一目录。编译器和 VM 的 core import 签名也由该目录生成，Option/Result 的
  `is_some/is_none/is_ok/is_err/unwrap/unwrap_or` 方法现已与解释器保持一致。
- `Vec::len()` 和相关集合长度接口返回 `usize`。
- 解释器、静态分析、HIR、MIR、字节码 VM、Analyzer、VS Code 语法高亮、示例和语言文档同步使用
  具体数值类型。
- C# 绑定代码统一命名为 `Rils.CSharp`；`rils_capi` 保持宿主无关，Unity 特化留在托管层与项目侧。

## 0.1.0

### Added

- 初始 Rils 语言、树遍历解释器、静态分析、HIR/MIR/字节码 VM 和 Analyzer。
- Rust 风格的显式所有权、词法局部引用、函数与闭包、struct/enum、trait/impl、泛型、模式匹配、
  模块、宏、数组、Vec、Option、Result 和迭代器基础能力。
- VS Code 语法高亮与语言服务器支持，以及用于验证解释器和字节码一致性的示例与测试。
