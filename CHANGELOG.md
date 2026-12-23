# Changelog

本文档记录 Rils 的用户可见变化和升级注意事项。尚未正式发布的内容始终放在最上方的
`Unreleased`；正式版本按 SemVer 从新到旧排列。

## Unreleased

## 0.5.0 - 2026-12-23

### Breaking Changes

- **引入 Rust 风格 `&str` 字符串切片，字符串字面量默认类型改为静态 `&str`。**
  - 新增 unsized 内建类型 `str` 与共享切片引用 `&str`；所有字符串字面量 `"..."` 默认类型为静态 `&str`（`Copy + Clone`，零堆分配，可用于 `const`/`static`、顶层绑定、`match` 模式、函数返回与闭包捕获）。
  - 拥有型 `string` 不再由裸字面量隐式产生，需通过 `"lit".to_string()`、`string::from("lit")`、`string::new()` 或内置宏 `format!(...)` 构造；`string` 拼接改为 `string + &str`（支持 `&string` 自动解引用强制为 `&str`），并支持 `string` 与 `&str` 的跨类型比较。
  - 原 `string` 的只读查询、切片与游标方法迁至 `core::str::str`（`string` 通过 `core::ops::Deref<Target = str>` 统一转发）；`std::fs`、`Option::expect`、`Result::expect` / `expect_err` 以及 `HashMap`/`BTreeMap`/`HashSet`/`BTreeSet` 的 `string` 键查询/删除接口改为接收 `&str`（同时兼容 `&string`）；禁止裸 `str`、`&mut str`、`*s` 以及在非泛型 struct/enum 中直接声明 `&str` 字段。
- **独占可变借用语义（Rust 风格 Aliasing XOR Mutability）。**
  - `&mut T` 改为独占可变引用且不再实现 `Copy` / `Clone`（`&T` 保持 `Copy + Clone`）；同一 place 在同一存活区间内只能存在任意多个 `&T` 或至多一个 `&mut T`，借用存活期间禁止冲突路径的读、写、移动或再次借用。
  - 配套引入基于逆向活跃性分析的 NLL 最后使用点释放、隐式/显式 reborrow 与结构体/元组不相交字段拆分借用（数组与集合索引按保守冲突检查）。
- **显式 `mod` 模块树、包根作用域与外部依赖直接命名。**
  - 移除 `rils.toml` 项目按目录自动挂接所有文件的隐式规则，子文件须由父模块通过 `mod` / `pub mod` / `pub(crate) mod` / `pub(super) mod` / `pub(in ...) mod` 按 Rust 2018 规则显式声明，模块可见性完全由该声明决定。
  - `lib.rils`（或 `[lib].path`）与 `main.rils` 直接作为包顶层根作用域，不再生成 `lib`/`main` 子模块；每个路径依赖必须提供 `lib.rils` 且不向消费方暴露其 `main.rils` 或未挂接文件；双目标项目运行 `main.rils` 时自动将自身库挂载为 `<project.name>`。
  - `crate::` 与 `super::` 严格限定在当前所在包根内；外部依赖改为直接按包名 `<dep>::...` 引用，不再允许 `crate::<dep>::...`。
  - `rils_project` 移除扁平隐式索引 `ProjectFile`、`Project::{modules, module, module_for_file}`，改为 `Project::{lib_root, bin_root, has_lib, has_bin, source_files, all_source_files, contains_source_file}` 与 `resolve_child_module_file`。
- **固有 `impl` 方法默认私有，支持 Rust 风格可见性修饰符。**
  - 固有 `impl` 内的方法与关联函数现支持 `pub`、`pub(crate)`、`pub(super)`、`pub(self)`、`pub(in ...)`；未标注可见性的裸 `fn` 仅在定义模块及其子模块内可见（trait 声明与 trait `impl` 仍禁止书写可见性并继承对应可见性）。
- **标准库签名与数值转换错误类型收紧。**
  - `Iterator::{any, all, find, position}` 接收者改为 `&mut self`（与 `next`/`nth`/`find_map` 及 Rust 标准库对齐，短路后可继续消费同一迭代器）。
  - 12 种整数类型的 `T::try_from(value)` 返回类型由 `Result<T, string>` 改为 `Result<T, core::num::TryFromIntError>`（`Underflow` / `Overflow`，`Copy + Clone + PartialEq + Eq + Display + Debug`）。
- **CLI 要求显式子命令，并调整生态文件后缀与仓库边界。**
  - `rils` 移除隐式 `rils <path>` 与裸 `rils` 执行入口，首个位置参数严格作为子命令（`run`、`compile`、`verify`、`repl`、`library`、`host-manifest`）解析，`--print-result` 收拢为 `rils run` 专用选项。
  - 统一文件后缀与二进制 Magic 头：字节码 `.rilbc` -> `.rilsbc`（`RILSBC\0\0`），Host Manifest `.rilhm` -> `.rilshm`（`RILSHM\0\0`，默认扫描 `.rils/manifest/**/*.rilshm`），增量 MIR 缓存采用 `.rilsmir`（`RILSMIR\0`）。
  - `.rilsbc` 磁盘格式升级至实验性 **v9**（`BYTECODE_LANGUAGE_VERSION = 0.5.0`），引入必选规范类型表段 `SECTION_CANONICAL_TYPES` 与强类型指令集（移除旧 `ApplyStorage`/`Move`/`MatchPattern`/`BindPattern`）；Host Manifest v5 新增 `&str` 类型编码（tag 19）。所有旧 v8 字节码、`.rilhm`、Unity `.bytes` 与内嵌旧字节码的 `.rilslib` 须重新生成。
- **收窄 Rust 嵌入公共导出边界，并拆出 `rils-up` 与 `rils-capi`。**
  - `rils_runtime::value`（及 `rils::value`）不再重导出内部执行子模块，仅保留 18 个标量/字符串构造器；`rils_runtime::analysis` 移除内部语义类型 `DefMap`/`DefinitionData`/`ResolvedCall`/`TypeckResults`；`rils_execution` 移除重复公开的 `declaration` 模块与内部测试辅助项。
  - 强类型宿主 API `TypedFn` 中 Rust `&str` 现映射为 Rils `&str`（对应 Rils 拥有型 `string` 请使用 `String`）。
  - 工具链管理器 `rils-up` 与 C API / C# 绑定（`rils_capi` / `Rils.CSharp`）分别迁至独立仓库 [rils-lang/rils-up](https://github.com/rils-lang/rils-up) 与 [rils-lang/rils-capi](https://github.com/rils-lang/rils-capi)。

### Migration

- **字符串与切片：** 只读参数/返回值/常量/错误消息与 `expect`/`expect_err` 改用 `&str`；需要拥有型 `string` 处改为 `"...".to_string()`、`string::from(...)` 或 `format!(...)`；`"a" + "b"` 改为 `format!("{}{}", a, b)` 或 `"a".to_string() + "b"`，`s1 + s2` 改为 `s1 + &s2`；`TypedFn` 接收 Rils `string` 时将 Rust 参数从 `&str` 改为 `String`。
- **独占 `&mut` 与 NLL：** 重叠的多个 `&mut` 改为顺序借用、隐式/显式 reborrow（`&mut *r`）或不相交字段拆分借用；不要将 `&mut T` 传入要求 `Copy`/`Clone` 的泛型参数。
- **模块、包根与可见性：** 在 `main.rils`/`lib.rils` 及父模块中显式补充 `mod`/`pub mod` 声明；为库依赖提供 `lib.rils` 并将消费方 `crate::<dep>::...` 改为 `<dep>::...`（依赖内 `prelude.rils` 改为 `crate::...`）；将跨模块调用的固有 `impl` 方法补充 `pub` 或受限可见性；裁剪 `--keep-export` 若引用旧 `main::fn`/`lib::fn` 请改为顶层 `fn`。
- **标准库与数值转换：** 在具名不可变迭代器上调用 `any`/`all`/`find`/`position` 时改为 `let mut it`，UFCS 调用改为传递 `&mut it`；整数 `try_from` 错误分支由 `string` 迁至 `core::num::TryFromIntError`。
- **CLI、产物与嵌入 API：** 将 `rils <path>` / 裸 `rils` 改为 `rils run`；重新编译所有 `.rilsbc`、`.bytes`、含字节码的 `.rilslib` 与 `.rilshm` 并更新路径引用；依赖旧 `rils::value::*` 或 `rils::analysis` 内部类型的宿主工具迁移至公开 `RilsValue` / `TypedFn` / `DocumentAnalysis` API 或直接依赖内部 crate。

### Added

- **语言语法、闭包与模式匹配：**
  - **匿名闭包与 `move` 捕获**：新增硬关键字 `move` 与 Rust 风格匿名闭包表达式（`|| expr`、`|x| expr`、`|a, b,| expr`、`|mut x| { ... }`、`|x: T| -> R { ... }`、`move |...| ...`），支持 `let` 与函数/方法回调处上下文推导参数与返回类型、按实际自由变量检查局部引用限制，以及 `move` 对非 `Copy` 移入和 `Copy` 独立快照/循环隔离。
  - **模式匹配与解构**：`match` 新增 `if` 守卫、`|` 或模式、`@` 绑定、完整 `..` 剩余模式、元组 `(a, b)` 与定长数组 `[a, b]` 模式及 `const` 常量展开与 Maranget 穷尽检查；新增 `if let`（含 `else if let`）、`while let`、`let ... else`、`let`/`for` 不可反驳解构与全模式位置 `mut` 绑定。
  - **运算符、字面量与语法便利性**：支持同作用域局部 `let` 变量重绑定/遮蔽（可改变类型与可变性，覆盖局部 `let`、解构 `let` 与函数/闭包参数，并保留被遮蔽绑定的活跃借用与 NLL 追踪）；新增位运算符 `&`、`|`、`^`、`<<`、`>>` 与 `core::ops::{BitAnd, BitOr, BitXor, Shl, Shr}`（覆盖全 12 种整数检查式移位与 `bool` 位运算）；新增 `0b`/`0o`/`0x` 进制整数字面量、`_` 数字分隔符、原始字符串 `r"..."` / `r#"..."#` 及 `\xNN`/`\u{...}`/八进制 `\0`～`\177`/行尾 `\` 续行转义；新增结构体/枚举记录字面量字段简写 `Point { x, y }`、参数列表尾随逗号、裸 `match` 控制流分支（`return`/`break`/`continue`）、块尾 `break expr` 推导；`?` 运算符补齐 `Option<T>?` 传播、载体一致性静态校验与 `core::convert::From` 自动错误转换。
  - **宏系统扩展**：宏调用与匹配器支持 `(...)`/`[...]`/`{...}` 分隔符，新增内置宏 `format!`、`eprint!`、`eprintln!`、`vec!`、`matches!`、`assert_eq!` 与 `assert_ne!`。
  - **泛型与 Trait 系统**：新增关联类型等式约束（如 `Iterator<Item = T>`、`Deref<Target = str>`）、方法级与双组显式 turbofish（`Owner::<T>::method::<U>`）、`struct`/`enum`/`type`/`impl` 级别 `Fn`/`FnMut`/`FnOnce` callable bound、标准转换 trait `core::convert::{From, Into, TryFrom, TryInto}`（含内置 blanket impl）、`core::ops::{Deref, DerefMut}`（为 `Box<T>`、`string`、`PathBuf` 与用户类型提供自动解引用与成员解析），以及局部泛型函数在字节码后端的完整单态化。
- **基础类型、集合与迭代器：**
  - **切片与区间子切片**：新增零拷贝子切片索引 `&xs[start..end]` / `&mut xs[start..end]`（支持 `Vec`、`[T; N]`、`&[T]`/`&mut [T]` 与 `Deref`/`DerefMut` 包装类型），为 `[T]`/`Vec`/`[T; N]` 新增 `as_slice`/`as_mut_slice`/`subslice`/`subslice_mut`/`split_first`/`split_last`/`split_at`/`get`/`get_mut`/`first*`/`last*`/`to_vec`/`join`，并导出 `Range::end`。
  - **字符串与数值**：新增 `core::str::FromStr` / `str::parse` 与结构化解析错误（`ParseIntError`/`ParseFloatError`/`ParseBoolError`/`ParseCharError`）、`core::num::TryFromFloatError`、整数 `try_from_f32`/`try_from_f64`、浮点 `to_bits`/`from_bits` 及超越数学方法（`ln`/`log2`/`log10`/`exp`/`exp2`/`powf`/`powi`）；`str` 补齐 `as_bytes`/`split_whitespace`/`rsplit*`/`char_indices`/`match_indices`/`*char_boundary`；`string` 补齐 `with_capacity`/`capacity`/`reserve`/`shrink_to_fit`/`pop`/`truncate`/`insert*`/`remove`/`split_off`/`retain`/`from_utf8`/`from_utf8_lossy`。
  - **集合、`Option`/`Result` 与哈希**：`Vec`/`HashMap`/`BTreeMap`/`HashSet`/`BTreeSet`/`BinaryHeap` 补齐 `Clone`/`PartialEq`/`Eq`/`Hash`/`Debug`、容量与原地方法（`with_capacity`/`capacity`/`reserve`/`swap`/`reverse`/`sort`/`sort_by`/`retain`/`dedup`/`resize`/`pop_first`/`pop_last`/`peek`）、借用查询（`get`/`get_mut`/`get_key_value`）、`HashMap`/`BTreeMap` 完整下标索引 place `map[&k]`、集合引用级 `IntoIterator`（`for x in &col` / `&mut col`）与 `iter`/`iter_mut`/`keys`/`values`/`values_mut`；`Option`/`Result` 补齐 `as_ref`/`as_mut`/`unwrap_or_else`/`unwrap_or_default`/`map_or*`/`ok_or*`/`zip`/`is_*_and`/`copied`/`cloned`/`flatten`/`transpose`；`core::hash::Hasher` 补齐 14 个 Rust 风格默认写入方法。
  - **惰性迭代器生态**：全部 `Iterator` 适配器升级为按需惰性拉取，新增 `zip`/`chain`/`flat_map`/`flatten`/`take_while`/`skip_while`/`copied`/`cloned`、`core::iter::{FromIterator, Extend, Sum}` 与消费方法 `collect`/`sum`/`reduce`/`find_map`/`partition`/`min`/`max`。
- **标准库系统模块与统一权限控制：**
  - 新增 `std::env`（`args`/`var`/`vars`/`current_dir`/`current_exe`/`temp_dir`/`VarError` 及主机无关运行期平台查询 `os`/`family`/`arch`/`exe_suffix`/`dll_*`）、`std::process`（`id`/`exit`/`abort`/`Stdio`/`ExitStatus`/`Output`/`Command`/`Child`）、`core::time`/`std::time`（主机无关 `Duration`、宿主 `Instant`/`SystemTime`/`SystemTimeError`/`sleep`）、`core::path`/`std::path`（跨平台词法 `PathBuf` 与运行期分隔符函数）以及 `std::fs::{read, copy, remove_dir_all, is_file, is_dir, canonicalize}`。
  - 新增统一的 `std::*` 权限模型（覆盖 `std::io`/`std::fs`/`std::env`/`std::process`/`std::time` 及短名 `io`/`fs`/`env`/`process`/`time`）：`rils.toml` 新增 `[permissions]`（`allow` 白名单或 `deny` 黑名单，缺省全部开放），CLI `rils run` 支持 `--allow-std <LIST>`（含 `none`）与 `--deny-std <LIST>` 覆盖配置；`Engine` 与 `BytecodeHost` 支持独立 stderr 回调（`set_error_output_handler`）、作用域隔离的 `args`/`env_vars` 与 `apply_std_permissions`。
  - 预留分层宿主扩展包边界：`rils.toml` `[host]` 支持声明 `capabilities = [...]`，依赖包可贡献 `.rilshm` Host Manifest 与所需能力元数据。
- **编译器、增量构建、字节码裁剪与强类型 Rust 宿主 API：**
  - **可复用 VM 与强类型宿主 API**：新增 `BytecodeModule::link(&host)`、`LinkedBytecode`、`VmInstance`、`FunctionHandle`、零 `Value` 装箱的 `TypedFn<Args, Ret>`、`RilsType`/`IntoRilsSlot`/`FromRilsSlot`/`FromRilsRef`/`RefStr`/`BytecodeHost::register_typed*`/`register_raw_host_function`，以及可选派生宏 crate `rils_host_macros`（`rils` `derive` feature）。
  - **三层增量编译与字节码裁剪**：新增 `IncrementalCompiler`、`compile_file_cached`、`compile_library_cached`、`FunctionUnitCache` 与 CLI `--cache-dir <DIR>`；新增 `BytecodeModule::prune*`/`RilsLibrary::prune*` 与 CLI `--prune`/`--prune-library`/`--keep-export`/`--keep-trait`。
  - **CLI 增强**：`rils run [PATH] -- <args...>` 支持透传命令行参数；`rils compile` 支持直接传入项目目录或 `rils.toml`。
- **`rils-analyzer` 与 VS Code 插件：**
  - 新增 `workspace/symbol` 工作区符号检索、`textDocument/prepareRename`/`rename` 跨文件语义重命名，以及 Rust 风格 Markdown 文档注释（`///`、`//!`、Rustdoc 内联文档链接解析与代码块高亮），全量接入 Hover、补全与签名帮助。
  - 实时支持显式 `mod` 树（`mod foo;` 跳转定义、`<dep>::` 包根补全与未挂接文件告警）、匿名闭包参数 inlay hints、记录字面量简写重命名展开及编辑态容错恢复。

### Changed

- **字节码 VM 架构升级与性能大幅提升：**
  - 字节码 VM 全面切换为统一零-`Value` 线性栈帧执行引擎与三层静态原生标准库 ABI（`CallNativeRaw`），退役旧版 `ScalarPlan` 旁路与 `Value` 寄存器 VM，并配套引入 16 B 紧凑 `VmOp` 与链接期超指令融合、基本块批量计步、快路径函数/闭包调用、内联 `CaptureCell` 与栈内联零分配游标、24 B SSO `VmString`、128 位折叠哈希及 `for x in start..end` 内联计数循环。
  - 大幅优化多文件项目前端分析、AST 解释器与 `rils-analyzer` 响应性能：引入声明/trait O(1) 索引与缓存、按需成员补全、`ModuleCache` 细粒度依赖失效与解释器布局/AST 共享，消除编辑与执行期的冗余全项目重算与深拷贝。
- **CLI 默认字节码执行与 Rust 风格 `Result` 退出报告：**
  - `rils run` 对 `.rils` 源码与项目目录默认改经字节码编译与 VM 执行（新增 `--interpreter` 保留 AST 参考解释器入口）。
  - 入口 `fn main() -> Result<T, E>` 返回 `Err(err)` 时按 `Debug` 向 stderr 输出 `Error: <err>` 并以非零码退出（同步新增 `RilsValue::{is_result_err, result_err, into_result}` 与 `format_debug`）。
- **内置标准库自包含与工具链精简：**
  - 将标准库模块树、prelude 与宏声明全部迁入 `rils_builtins` 静态 Rust 表，移除磁盘 `crates/rils_builtins/stdlib` 与 `rils_builtins_macros`；工具链环境包与 VS Code VSIX 不再需要携带独立 `packages/rils_stdlib` 或配置 `RILS_SYSROOT`。
  - 仓库内部维护脚本（`benchmark`、`generate-test-suites`、`release-rils`、`release-vscode`）统一迁至纯 Rils 项目 `tools/rils-scripts`。

### Fixed

- 修复无显式返回类型标注的辅助函数或固有 `impl` 方法在声明前调用、同 `impl` 内调用或跨文件调用时返回类型停留在 `Unknown` 导致漏报类型不匹配的问题。
- 修复有符号整数最小值负字面量（如 `-128i8`、`-2147483648i32`、`-9223372036854775808i64` 等）在表达式、`const` 与 `match` 模式中被误报溢出的问题。
- 修复多文件项目中跨文件固有 `impl` 方法/构造器解析、`Self { ... }` / `Self::` 构造与关联路径解析、以及同一类型多个 `#[derive(...)]` 共享合成 `Span` 导致签名混淆的问题。
- 修复 AST 解释器在临时值与结构体字段 place 上调用 `&self`/`&mut self` 方法时未自动借用、以及跨文件/多路径下 `rils_driver` 分配重复 `SourceId` 的问题。
- 修复泛型方法与容器路径上的共享引用权限检查遗漏，以及 `#[derive(Debug)]` 在用户遮蔽同名 `Debug`/`Formatter`/`FormatError` 时的误匹配问题。
- 修复 `rils-analyzer` 中模块路径悬停、`use` 别名补全与跨文件重导出符号归属的若干问题。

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
