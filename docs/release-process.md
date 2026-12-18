# 发布与分支流程

本仓库采用版本分支承载迭代、短生命周期分支承载具体改动的流程。目标是让 `main` 始终对应已经
完成版本集成和发布验证的基线，同时让 ABI、Host Manifest、字节码格式和编辑器产物在版本分支内
逐步稳定下来。

## 分支约定

- `main` 是完成版本迭代后用于发包的稳定分支。不得直接在其上开发功能或修复。
- `develop/<major>.<minor>` 是对应版本的集成分支，例如 `develop/0.4`。该版本的 feature、fix 和
  docs 分支都必须从它拉出，完成后也合并回同一版本分支。
- `feature/<topic>` 用于用户可见能力或较大改动，`fix/<topic>` 用于常规修复，`docs/<topic>` 用于
  纯文档改动。短分支不得绕过版本分支直接合并到 `main`。
- 每个短分支在开始时应有单一主题和可验证的完成边界。达到原定目标并通过相应门禁后应及时合回
  版本分支；“继续清理”“继续优化”之类没有自然终点的工作不得作为阻塞合并的退出条件。
- 开发中发现的后续优化、相邻重构和新能力应记录到 `TODO.md`，再从最新版本分支拉出独立短分支。
  除非它们是当前改动引入的回归或缺少它们就无法保证当前目标正确，否则不得持续扩张已有 feature
  分支。已经明显超出单一主题的历史分支优先原地冻结范围、完成验证并合入，不为整理外观而进行
  高风险的提交历史重写。
- 功能冻结后，版本分支只接受 RC 修复、版本元数据、CHANGELOG、文档、绑定生成、发布脚本和产物
  验证，不再合入新功能或大范围重构。
- 已发布版本的补丁从对应 tag 创建 `hotfix/<major>.<minor>.<patch>`。修复发布后须同步回 `main`，
  并合入仍在维护的后续版本分支，避免重新引入问题。

## 小任务收尾与分支职责检查

每完成一个可独立验收的小任务，都检查一次当前分支的使命是否已经完成；修复、文档整理和
测试收尾也适用，不等到用户再次询问“下一步做什么”才判断。

1. 对照分支的原定目标与完成边界，核对已有提交和未提交改动；分支名只作提示，不能代替目标。
2. 确认当前目标所需的实现、文档、迁移说明和验证齐备。区分阻止当前目标成立的回归与可以
   独立推进的后续事项；后者进入 `TODO.md`，不持续扩张当前分支。
3. 目标尚未完成时，在任务汇报中指出具体剩余项；已完成时，明确说明完成依据、验证结果、
   目标版本分支及仍需处理的提交或合入准备。
4. 已完成的 feature 应提出合回对应 `develop/<major>.<minor>`，询问用户是否合并。先完成已
   授权的工作，使确认面向可审阅的改动；已有明确授权时直接按授权执行，不重复询问。
   未获授权时保留当前分支，不自动合入或推送。

合入后，新的主题从更新后的版本分支另开短分支。不要把“继续清理”或尚未设为验收门槛的
优化项当作 feature 永远不能结束的理由。文档整理遵循[文档维护规范](documentation.md)。

## 日常合入

每个短分支在合入对应版本分支前至少应完成与改动范围相称的测试。语言语义、编译后端或 Analyzer 改动
必须执行：

```console
cargo fmt --check
rils run tools/rils-scripts -- generate-test-suites --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

VS Code 插件改动还必须执行：

```console
npm run check --prefix editors/vscode-rils
```

C API / C#（[rils-lang/rils-capi](https://github.com/rils-lang/rils-capi)）、`rils-up`（[rils-lang/rils-up](https://github.com/rils-lang/rils-up)）与 RilsForUnity 均作为独立工程维护，各自运行其绑定生成、构建和冒烟测试，不随核心仓库版本自动变更。

合入前还应确认工作区干净、目标版本分支没有尚未整合的更新，并核对分支新增的后续事项已经进入
`TODO.md`。纯内部重构不需要为了收尾制造用户可见 changelog；如果改动实际影响了语法、公共 API、
ABI、磁盘格式或迁移方式，则必须同步 `CHANGELOG.md` 和对应正式文档。

## 发布流程

1. 在 `develop/<major>.<minor>` 版本分支冻结功能范围并完成 RC 修复、文档与迁移说明。破坏性语法、
   类型、ABI 或磁盘格式变更必须在
   `CHANGELOG.md` 给出迁移步骤。
2. 获得明确同意后，统一更新主 crate、本地 `rils_*` crate、Analyzer 和编辑器插件的版本；不要因
   本地构建或重新打包自行递增版本号。
3. 执行完整发布门禁：Rust workspace 检查（`fmt`/`rils run tools/rils-scripts -- generate-test-suites --check`/`test`/`clippy`）、
   `tools/tests` 单元测试以及 VS Code 检查与打包验证。发布脚本生成的 `target/` 与 `dist/` 均为生成物，
   不提交到 Git。
4. 使用 `python tools/package-rils.py` 在当前平台生成本地环境包；完整发布验证使用
   `rils run tools/rils-scripts -- release-rils`。这些是维护者入口，面向 Rils 用户的文档只使用已安装的 `rils`
   或其他 `rils-xxx` 命令，不要求 Cargo 或 Rust 工具链。
5. 需要候选验证时，在版本分支创建 annotated tag `vX.Y.Z-rc.N`，触发多平台环境包和 GitHub
   prerelease 验收。
6. 所有门禁及产物验收通过后，将版本分支合并回 `main`，在最终 release commit 创建 annotated tag
   `vX.Y.Z` 并推送。GitHub Actions 会构建 Windows、Linux 和 macOS 环境包，生成统一的
   `SHA256SUMS`，并将全部产物附加到同一个 GitHub Release。
7. 发布 crates 或编辑器市场包仍属于独立外部操作，需明确授权。版本分支可保留用于该小版本后续
   hotfix，并将修复同步回 `main` 和后续版本分支。

## 版本与兼容性

- 主 crate、主项目依赖的本地 crate、Analyzer 和 VS Code 插件以主项目版本为基线保持一致。
- `rils-up` 在独立仓库 [rils-lang/rils-up](https://github.com/rils-lang/rils-up) 中使用独立版本线维护并全局只安装一份；
  Rils 主仓库发版只产出纯 toolchain 环境包（`rils`、`rils-analyzer`、文档与示例），不重复携带
  `rils-up`。`rils-up self update` 从 `rils-lang/rils-up` Release 选择带 `SHA256SUMS` 的最高稳定资产。
- `CHANGELOG.md` 的 `Unreleased` 只记录尚未发布的内容；正式发布时仅归档该版本实际完成的用户可见
  变更。
- Host Manifest、C ABI 与 `.rilsbc` 的版本独立维护。它们发生不兼容变化时，release notes 必须说明
  是否需要重导出 Manifest、重新编译字节码/Unity `.bytes`，以及宿主侧库的成套升级要求。
