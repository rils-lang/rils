# Rils TODO

本文档只记录尚未完成的优化、新特性和生态工作。条目按主题归类，不绑定具体版本；实际排期
会根据使用场景、兼容性和测试结果调整。已完成的能力应从这里移除，并同步到正式文档。

## 编译器、字节码与运行时

- **冷启动 CLI 单文件热编加速与纯字节码链接**：在现有三层增量字节码编译的基础上，按需演进前端 `DocumentAnalysis` 持久化或常驻编译守护进程，以及无源码场景的纯字节码 `.rilslib` 二进制链接。
- **冷启动与编译期优化**：
  - 降低简单字节码程序的冷启动成本：按需准备标准库类型及关联类型声明，区分首次初始化、字节码解码校验、链接与执行时间，同时保留完整 verifier 检查与宿主声明隔离。
  - 评估 MIR 常量折叠（含关联常量声明驱动折叠）、无效代码删除、分支简化、跨基本块寄存器复用与窄宽度整数指令，并以 `tools/rils-bench` 数据决定是否启用。
- **字节码格式长期演进与安全**：
  - 将名义类型引用及 trait 分派中仍使用的内部名称演进为受校验的稳定 ID，仅保留 `Debug` 等可观察名称；支持独立符号文件以从 `--strip` 发布产物恢复指令位置。
  - 完善跨版本兼容策略与 fuzz 覆盖。
- **资源预算**：在已有统一指令步数与调用深度预算的基础上，继续增加堆、字符串、容器和宿主调用次数预算。
- **解释器与旧值边界收窄**：
  - 继续收缩 AST 解释器内剩余的类型兼容检查和名称查找逻辑（每次迁移一类，以解释器/VM 对照测试证明行为不变）。
  - 继续清理解释器/共享执行层中 `ReferenceValue::read` 等遗留拥有型 `Value` 转换与兼容返回入口，并在需要时继续收窄 `rils_execution` 内部测试专用公开项且避免跨 crate 双向依赖。
  - 在 `rils_runtime::value` 公共边界已收窄的基础上，继续将内部 `rils_execution::value` 按职责拆分为更清晰的子模块（primitive、aggregate、callable、host value）。
- **底层原生存储（`rils_value`）优化**：
  - 继续优化组合类型的跨域比较、Rust 边界转换与布局域元数据占用（减少数组元素与组合字段访问的临时布局句柄）。
  - 评估 `rils_value` 中有序集合/双端队列后端结构以及交替泛型实例、深层字段投影与 `vm-variant-bind` 的借用/租约开销，补充多层递归树规模基准。

## 语言语义、类型系统与标准库

### 常量、模式与语法

- **模式匹配语法糖与不可反驳解构**：支持 `if let`、`while let`、`let ... else` 以及 `let (a, b) = ...` / `for (k, v) in ...` 不可反驳模式解构，复用现有 `match` 的静态分析、所有权与 MIR 降低管线（不改变 `.rilsbc` v9 磁盘格式）。
- **宏分隔符与常用内置宏**：扩展宏调用支持 `[...]` 与 `{...}` 分隔符，新增 `vec![...]`（含 `vec![val; n]`）、`matches!`、`assert_eq!`、`assert_ne!` 等高频内置宏，并同步更新编辑器语法高亮。
- **字符串/字符转义与原始字符串**：补齐字符串 `\0`、ASCII `\xNN`、Unicode 标量值 `\u{...}`、行尾续行转义及原始字符串 `r"..."` / `r#"..."#`（可选兼容 `\'`/`\"`），同步更新 VS Code TextMate 语法规则。
- 为标准库设计可显式声明的编译期运算协议，使 `const` 初始化可调用经过验证的运算符或函数。
- tuple struct、trait object 和 `where` 从句。
- 带标签的循环控制，以及更多宏片段类型、嵌套重复、卫生宏能力与按需评估 `stringify!`。

### 泛型、Trait 与静态分析

- 将其他声明形式的约束投影收拢到统一协议，并扩展复合类型谓词。
- 数组 `const N: usize` 扩展 const 表达式、函数体内 const 值读取与显式 const 实参。
- 完善泛型聚合字段、关联项约束推导和未限定的链式投影，并设计用户 blanket impl 与更精确的重叠检查。

### 基础类型与标准库

- **标准转换与收集 Trait 体系**：引入 `core::convert::{From, Into, TryFrom, TryInto}`（补齐标准库 blanket impl 对仅出现在 `trait_type` 中泛型参数的匹配，以支持 `impl<T, U: From<T>> Into<U> for T`）以及 `core::iter::{FromIterator, Extend}` 与 `Iterator::collect`，收口现有 `Vec::from`、`string::from`、数值 `try_from` 与集合互转。
- **`Vec` / 数组 / 切片高频辅助方法**：为 `Vec<T>` 补齐 `Clone`/`Eq`/`Hash`、`get`/`get_mut`/`first`/`last`/`first_mut`/`last_mut`、`as_slice`/`as_mut_slice`、`with_capacity`/`capacity`/`reserve`、`reverse`/`swap`/`sort`/`sort_by`/`retain`/`dedup`/`resize`/`join`；为 `[T; N]` 与 `&[T]` 补齐 `to_vec`（`T: Clone`）、`as_slice`/`as_mut_slice`、`get`/`first`/`last` 及 `&[T]` 的 `IntoIterator`。
- **`Option` / `Result` 常用辅助方法**：补齐 `as_ref`/`as_mut`（词法借用，避免非 `Copy` 值移动）、`unwrap_or_else`/`unwrap_or_default`、`map_or`/`map_or_else`、`ok_or`/`ok_or_else`、`copied`/`cloned`、`flatten`/`transpose`/`zip`、`is_some_and`/`is_ok_and`/`is_err_and`；评估将 `expect`/`expect_err` 参数由拥有型 `string` 调整为 `&str`（涉及签名变更须写明迁移说明）。
- **集合与迭代器辅助能力**：为 `HashMap`/`BTreeMap`/`HashSet`/`BTreeSet`/`BinaryHeap` 补齐 `Clone`/`PartialEq`/`Eq` 及 `BTree*`/`BinaryHeap` 的 `Debug`，补充 `from([...])`、`keys`/`values` 借用迭代、`retain`、`pop_first`/`pop_last`、`BinaryHeap::peek`；为 `Iterator` 补齐 `zip`/`chain`/`flat_map`/`flatten`/`take_while`/`skip_while`/`copied`/`cloned`/`min`/`max`/`sum`/`reduce`/`find_map`/`partition`（并评估 `any`/`all`/`position` 对齐 `&mut self`）。
- 评估 `HashMap` / `BTreeMap` / `HashSet` 的借用查询（`get` / `get_mut`）与索引 place（遵守词法引用不逃逸规则）。
- 补充常用字符串解析（`FromStr` / `str::parse`）、拆分/修改辅助方法（`split_whitespace`、`rsplit`/`rsplit_once`、`as_bytes`、`char_indices`、`string::pop`/`truncate`/`with_capacity`）、格式化和 Unicode 操作（不引入隐式深拷贝），并评估将 `string` 成员转发收口到 `Deref<Target = str>`。
- 补齐 `Hasher` 的其他 Rust 风格方法。
- **标准库声明与原生桥接扩展**：
  - 扩展 `decl_rils` 原生桥接与回调宏改写范围：支持普通自由函数的可变参数、可变 receiver 内的脚本回调、按需惰性迭代器输入、其他方法 receiver 的原生桥接与引用/容器值转换，以及对缺少实现的导出方法报错。
  - 为 `Bound` 转换计划评估更长寿命的缓存与声明身份隔离，支持 Rust 递归 `Bound` 间接转换协议、共享 enum 非 Copy 字段显式借用表示、以及普通 enum 方法从预期返回类型补齐新增泛型参数。
  - 为标准库通用 `impl` 源模板扩展借用 receiver 与定义模块环境支持；支持带类型参数且无原生入口的 trait 默认方法。
  - 为 opaque Rust 包装内部子值设计统一的运行时引用遍历协议（不隐式提升词法引用生命周期）。
  - 按需评估 `Range` 的动态步进后端。

## 项目、依赖与库链接

- **`.rilslib` 公开声明表与动态链接**：源码依赖与二进制依赖使用相同的库身份、类型/trait 语义和符号导入；入口 `.rilsbc` 仅引用共享库而非内嵌依赖实现，覆盖缺失库、哈希/ABI 不匹配、重复库与跨库 trait impl 冲突。
- 在现有 `rils.toml` 源码路径依赖基础上，扩展二进制依赖声明、workspace 与锁定文件模型。
- 完善项目模块图的跨项目身份、循环诊断覆盖和可复现构建缓存。
- 评估外部 crate 注册、版本解析与离线依赖分发方案。

## Analyzer 与编辑器

- 增加 `codeAction`（快速修复与重构动作）等常用 LSP 能力。
- 优化大型项目中 `ModuleCache` 的常驻内存、结果复制与项目级调用检查开销，评估按需持久化前端分析快照。
- 按增量需求扩展局部声明、生成声明及重复 `impl` 头的跨修订精细身份匹配（同时校验修订与依赖）。
- 回归 VS Code 界面中 `HashSet<i32>` 行内提示悬停刷新行为（保持浮窗打开并将鼠标从 `HashSet` 移至 `i32`）。

## 宿主、部署与生态

- **下游绑定仓库跟进（0.5 发布后）**：同步升级独立仓库 [rils-lang/rils-capi](https://github.com/rils-lang/rils-capi) 与 `RilsForUnity` 接入 0.5 零装箱 `RawHostFn` / `VmInstance` 与新版 C ABI，按需补齐 `--strip` 裁剪字节码导出接口、C ABI 吞吐基准，并在性能目标冻结后评估宽松 CI 回归阈值。
- 宿主扩展能力：
  - 在现有 host value formatter 与输出回调之上增加日志级别，并允许宿主定制未知 host type 的 fallback 策略。
  - 编译后按实际 host imports 裁剪或外置运行时契约，避免完整 Unity manifest 在每个脚本资产中重复内嵌。
  - 在 `rils-capi` / `RilsForUnity` 中继续扩展 C ABI 生命周期/值交换/诊断能力，以及 Unity direct C# handler 的显式 override 层、enum/常量与超过 16 字节 struct transport。
- 工具链与部署：
  - 完善 CLI 的项目检查、模块图、Manifest 校验和诊断导出命令。
  - 提供标准库 API 目录和由 `rils_builtins` 生成的文档入口。
  - 继续扩展 `tools/rils-bench`（`python tools/benchmark.py`）的解释器、磁盘字节码与 Analyzer 基准场景。
  - 增加跨平台原生构建与发布矩阵，并明确各宿主的 ABI/字节码兼容策略。
  - 评估可选 Rust AOT 后端（不替代字节码验证、能力隔离与资源限制）。

## 建议迭代拆分

每项能力应从最新版本分支拉出独立短分支，满足验收条件后及时合回，避免在同一长期分支中堆叠无关改动：

1. **解释器与执行层边界收缩**：逐类迁移剩余类型/名称检查并收窄 `rils_execution` 公共边界。
2. **`.rilslib` 动态链接与依赖模型**：单独设计并实现 `.rilslib` 公开声明表、外部符号链接与 workspace/lockfile。

## 记录规则

- 新条目应说明用户场景、影响范围和必要的兼容性约束。
- 设计尚未确定时记录候选方案，不把讨论稿当作语言规范。
- 能力完成后更新对应的正式文档、变更日志和测试，并从本文件移除。
