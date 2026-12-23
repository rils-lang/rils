# Project dependencies and packaging

本文档记录 Rils 项目依赖库、prelude、Unity 资产导入和最终产物之间的关系。

## 依赖声明

项目通过 `rils.toml` 声明路径依赖：

```toml
[project]
name = "game"
src = "Assets/Res/rils-script"

[dependencies.rils_for_unity]
path = "Packages/com.rils-lang.rils-for-unity/Runtime/Rils"
prelude = true
```

依赖库自身可以提供项目配置，并必须提供库根 `lib.rils`（或通过 `[lib].path` 显式指定）：

```toml
[project]
name = "rils_for_unity"
src = "src"

[lib]
path = "src/lib.rils"     # 可选，默认为源码根下的 lib.rils
prelude = "src/prelude.rils"
```

`rils_project` 负责解析依赖路径、校验依赖名称与库根、收集源码根目录与宿主 Manifest，并记录 prelude 文件。编译器与 Analyzer 从每个依赖的 `lib.rils` 沿显式 `mod` 树加载依赖模块，并将其挂载在 `<dep_name>` 包根下；依赖项目中的 `main.rils` 与未挂接脚本绝不会被导出或加载。消费方直接以 `<dep_name>::...` 访问依赖库根公开导出的项及 `pub mod` 子模块，而依赖库内部（包括依赖的 `prelude.rils`）中的 `crate::` 始终指向该依赖自身的包根。

## 项目模式

项目根据库根与可执行入口组合工作：

- **仅可执行入口（`main.rils`）**：`main.rils` 位于根作用域，提供默认执行入口（script 或零参数 `fn main()`）；
- **仅库项目（`lib.rils` 或 `[lib].path`）**：`lib.rils` 位于根作用域，可被其他项目作为路径依赖引用，也可通过 `rils library compile` 打包为 `.rilslib`；
- **双目标项目（同时存在 `lib.rils` 与 `main.rils`）**：运行或编译 `main.rils` 时，本项目库根挂载为 `<project.name>`，供 `main.rils` 直接以 `<project.name>::...` 调用；执行 `rils library compile` 或被其他项目依赖时，仅加载 `lib.rils`，忽略 `main.rils`。

库项目被其他项目作为依赖加载时，其显式 `mod` 树会进入项目源码图并保持独立包边界与私有模块封装。

## Prelude

启用依赖的 `prelude = true` 后，项目加载阶段会读取依赖声明的 prelude，并将其注入用户项目的
根模块上下文。Prelude 不是普通的可寻址模块：编译器只注入一次，不会再以常规模块路径重复加载。
不过在 Unity 中，prelude 源文件仍会导入为可检查、可追踪依赖关系的 `RilsScriptAsset` 主资产；
以它触发导入时会编译完整库项目。

依赖 prelude 暴露的常用名称可以直接使用。例如 RilsForUnity 项目中的生命周期脚本无需手写
`use`：

```rils
#[derive(Default)]
pub struct PlayerBehaviour;

impl RilsBehaviour for PlayerBehaviour { /* lifecycle methods */ }
```

公开声明仍保留完整包路径身份，例如
`rils_for_unity::behaviour::RilsBehaviour`，供显式引用、诊断和 Analyzer 定位定义使用；依赖的 `prelude.rils` 内部重导出自身模块时应书写 `pub use crate::...`。

## Unity 资产边界

Unity 工作区中的每个 `.rils` 文件都会由 ScriptedImporter 导入为 `RilsScriptAsset` 主资产；脚本中每个被识别出的 `RilsBehaviour` 实现会生成一个 `RilsEntryAsset` 子资产。源码位于 `[lib]` 项目中也不会改变这一资产关系；编译器仍通过最近的 `rils.toml` 和 project dependency graph 自动解析同项目模块与源码依赖。

`[lib].prelude` 也是可正常选择的 `RilsScriptAsset`。它仍作为库的特殊根声明注入，不会同时以普通模块路径重复加入。

因此多个 Rils 项目可以放在同一个 Unity 工作区中，只要各自拥有独立的 `rils.toml` 和源码根目录。开发期不要求先把源码依赖手工导出成 `.rilslib`。

## 编译与最终产物

当前编译流程是项目级模块合并：

```text
用户脚本
  + 主项目模块
  + 依赖库模块
  + 依赖 prelude
        ↓
统一编译为当前入口 bytecode
        ↓
RilsScriptAsset
  └─ 0..N RilsEntryAsset
```

这意味着：

- 依赖库源码不需要复制到 Unity Player；
- `rils.toml` 不需要随 Player 发布；
- 依赖库中参与编译的代码会进入使用它的 bytecode 产物；
- Player 默认只加载 bytecode，不要求恢复 Rils 源码目录；
- 每个 entry 子资产共享主资产中的 bytecode 与 host manifest，不重复内嵌大块数据。

这与 Rust 的“依赖先编译，再链接”在最终部署效果上相近，但当前 Rils 仍采用模块合并式 bytecode，而不是独立库文件链接。

## 增量导入要求

依赖库源码或依赖配置变化时，所有依赖它的用户脚本都应重新导入。Unity importer 除了追踪显式 `mod` 文件外，还需要追踪：

- 项目 `rils.toml`；
- 依赖库的 `rils.toml`；
- 依赖库源码文件；
- 依赖库 prelude。

这是 Unity 增量导入正确性的必要条件，后续应通过 `DependsOnSourceAsset` 或等价机制补齐。

## 后续优化

`0.5.0` 已落地项目与依赖源码的内容哈希缓存（`IncrementalCompiler`、CLI `--cache-dir`、Tier 1 `.rilsbc`/`.rilslib` 产物缓存与 Tier 2 `.rilsmir` 逐函数 MIR 缓存）以及字节码可达性裁剪（`--prune` / `--prune-library` / `BytecodeModule::prune`，详见 [bytecode.md](bytecode.md)）。后续可以继续增加：

- 多个用户脚本共享的独立依赖字节码与二进制 `.rilslib` 链接器；
- Unity 构建阶段统一生成并复用依赖产物。

这些优化不能改变依赖解析、SourceId、模块路径和 prelude 注入的语义。

## 宿主扩展包边界（预留）

依赖库包可以在自身 `rils.toml` 中通过 `[host]` 贡献 `.rilshm` Host Manifest（或在未显式配置路径时沿用依赖根下的默认 `.rils/manifest/` 发现规则），并可选声明 `capabilities = [...]` 表达所需的宿主能力。主项目加载时会自动：

- 将依赖贡献的 `.rilshm` 按稳定顺序合并到 `Project::host_manifests()`，供编译器、增量构建指纹、`rils host-manifest link` 与 `rils-analyzer` 共同消费；
- 将主项目与依赖声明的能力去重汇总到 `Project::required_capabilities()`，同时保留各依赖的 `ProjectDependency::{host_manifests, required_capabilities}` 归属信息；
- **严格区分声明与授权**：`[host].capabilities` 仅作为声明性元数据，不会在运行期自动向 `BytecodeHost` 或 `Engine` 授予任何权限。

这一分层模型为后续原生能力扩展（DLC）预留稳定边界：扩展包由“`.rilshm` 宿主契约 + `capabilities` 声明 + 纯 Rils 包装层（源码或 `.rilslib`）”组成；底层原生实现始终留在 `.rilslib` 之外（嵌入宿主由 Rust/C# 宿主按契约实现，独立运行时的可选动态插件加载器留待后续版本在 `.rilslib` 动态链接就绪后叠加）。

## 可分发库产物

库项目可以使用 `rils library compile` 显式导出 `.rilslib`，格式与当前能力边界见
[Rils 库产物](library-artifacts.md)。开发期的路径依赖仍直接使用源码并自动参与项目编译；二进制
依赖声明和入口到共享库的动态链接仍属于下一阶段，不会在尚未具备链接语义时静默回退为内嵌依赖。
