# 安装与环境包

Rils 的 GitHub Release 为常用桌面和服务器平台提供预编译工具链环境包，独立版本管理器 `rils-up`
由 [rils-lang/rils-up](https://github.com/rils-lang/rils-up) 仓库单独发布。普通用户不需要安装 Rust、
Cargo 或克隆源码仓库。

## 下载

推荐从 [rils-up Releases](https://github.com/rils-lang/rils-up/releases) 下载对应平台的 `rils-up`
可执行文件（Linux/macOS 赋予执行权限并重命名为 `rils-up`），随后安装当前稳定版 Rils 工具链：

```console
rils-up install stable
```

安装完成后请将提示的 `~/.rils/bin` 目录加入 `PATH`。此后使用固定的 `rils-up` 命令管理多版本：

```console
rils-up update
rils-up install 0.4.0
rils-up default 0.4.0
rils-up list
```

常用管理命令：

| 命令 | 作用 |
| --- | --- |
| `rils-up install <version>` | 下载并校验指定版本；首次安装会自动成为默认版本 |
| `rils-up update` | 安装最新稳定版并将其设为全局默认版本 |
| `rils-up default <version>` | 切换全局默认版本，不重新下载 |
| `rils-up list` | 列出本机安装的全部版本 |
| `rils-up which [rils-analyzer]` | 显示当前选择的真实可执行文件及版本 |
| `rils-up uninstall <version>` | 删除非默认版本 |
| `rils-up home` | 显示 Rils 安装目录 |
| `rils-up self update` | 从 [rils-lang/rils-up](https://github.com/rils-lang/rils-up/releases) 更新全局管理器和代理 |

也可以直接从 [Rils Releases](https://github.com/rils-lang/rils/releases) 下载与系统匹配的离线工具链归档：

| 系统 | 架构 | 文件名后缀 |
| --- | --- | --- |
| Windows | x86_64 | `windows-x86_64.zip` |
| Linux | x86_64 | `linux-x86_64.tar.gz` |
| Linux | aarch64 | `linux-aarch64.tar.gz` |
| macOS | Intel | `macos-x86_64.tar.gz` |
| macOS | Apple Silicon | `macos-aarch64.tar.gz` |

每个 Release 同时提供 `SHA256SUMS`。下载后可用系统自带或常用的 SHA-256 工具核对归档，确保文件
与 Release 中记录的摘要一致。

## 配置命令

环境包包含以下目录：

```text
rils-<version>-<platform>/
├── bin/
│   ├── rils
│   └── rils-analyzer
├── docs/
├── examples/
├── README.md
├── CHANGELOG.md
└── LICENSE
```

Windows 可将解压目录中的 `bin` 添加到用户 `PATH`；Linux 和 macOS 可以把该目录加入 shell 的
`PATH`，或将两个可执行文件复制到已有的用户级命令目录。配置完成后验证：

```console
rils --version
```

运行脚本和启动交互环境：

```console
rils run examples/hello.rils
rils run --interpreter examples/hello.rils
rils repl
```

`rils run` 对 `.rils` 源码文件与项目目录默认先编译为字节码并在 VM 上执行，以获得更好的运行性能；如需以 AST 参考解释器执行以排查语义差异，可显式传入 `--interpreter`（仅支持源码与项目目录，不适用于 `.rilsbc` 字节码）。

VS Code 插件的正式平台包会自带匹配的 Analyzer；只有其他编辑器或自定义 LSP 客户端需要直接配置
`rils-analyzer` 命令。

### 命令行输出

运行源码、项目目录或字节码时，程序写入标准输出的内容会直接出现在终端。

- 当入口（如 `fn main() -> Result<(), E>`）返回 `Result::Err(err)` 时，与 Rust 保持一致：CLI 会按 `core::fmt::Debug`（存在脚本 `Debug` 实现时调用之，否则回退结构化调试格式）将 `Error: <err>` 输出到标准错误，并以非零状态码退出（即使传入 `--print-result` 也不会把 `Err(...)` 打印到标准输出）。
- 成功执行后（含返回 `Result::Ok(...)`），默认静默退出；需要同时查看入口的返回值时，加上 `--print-result`，CLI 会将非 `()` 返回值追加到标准输出并在末尾换行。REPL 默认回显每次输入的非 `()` 结果。

```console
rils run --print-result examples/hello.rils
rils run --print-result path/to/project
rils run --print-result scripts/main.rilsbc
```

### 向脚本传递命令行参数

使用 `--` 可将尾随参数透传给脚本的 `std::env::args()`（`args[0]` 为入口文件路径，后续元素为 `--` 后的参数）：

```console
rils run app.rils -- --pattern foo src/
rils run path/to/project -- hello world
rils run -- --flag 1
```

### 命令行执行步数

CLI 默认将步数预算设为平台的 `usize::MAX`，不再使用原来的 100 万步上限。64 位程序的默认值
约为 `1.84 × 10^19` 步，适用于需要持续运行的脚本和性能测试。这个设置覆盖源码、项目目录、
字节码及 REPL。

需要限额时，传入正整数 `--max-steps N`；参数可以放在子命令前后：

```console
rils --max-steps 1000000 run examples/hello.rils
rils run scripts/main.rilsbc --max-steps 1000000
rils run path/to/project --max-steps 1000000
rils repl --max-steps 1000000
```

每次执行独立计算预算，REPL 每次输入重新计数。解释器步骤和 VM 指令的计数粒度不同，
相同源码在两条执行路径中消耗的步数不保证一致。`0`、负数和超出平台范围的参数会被拒绝。
调用深度仍使用默认的 1024；[Rust 嵌入 API](rust-embedding.md#执行限制与输出)的默认预算仍为
100 万步，由宿主自行配置。需要保留旧 CLI 步数行为时，显式传入 `--max-steps 1000000`。

## 切换版本

`rils-up` 使用独立版本并全局只安装一份，不属于任何 Rils toolchain。`PATH` 中的 `rils` 和
`rils-analyzer` 是它安装的固定代理，真实工具链位于 `.rils/toolchains/<version>/bin`：

```text
~/.rils/
├── bin/
│   ├── rils-up
│   ├── rils
│   └── rils-analyzer
├── settings.toml
└── toolchains/
    ├── 0.4.0/bin/
    │   ├── rils
    │   └── rils-analyzer
    └── 0.4.1/bin/
        ├── rils
        └── rils-analyzer
```

切换默认版本只会原子更新 `.rils/settings.toml`，下一次启动命令时代理会选择新的真实可执行文件。
已经运行的 REPL、脚本和 Analyzer 不受中途切换影响。

`rils-up self update` 只更新全局管理器，不安装、删除或切换任何 Rils toolchain。Windows 会启动下载
的新管理器作为辅助进程，在当前进程退出后替换 `rils-up.exe`；若 Analyzer 正在占用旧代理，管理器
保持现有代理可用，并在后续不再占用时刷新。Linux 和 macOS 直接使用原子文件替换。

在项目根目录固定版本：

```console
rils-up override set 0.4.0
```

这会写入 `.rils-version`。选择顺序为 `RILS_TOOLCHAIN` 环境变量、从当前目录向上找到的最近
`.rils-version`、全局默认版本。也可以仅为一次命令选择版本：

```console
rils +0.5.0 run script.rils
```

## 从源码构建

从源码构建和维护发布包属于仓库开发流程，需要 Rust 工具链。普通 Rils 项目不应依赖 Cargo，也
不应把仓库内部的构建命令写入用户使用说明。维护者可参阅[发布与分支流程](release-process.md)。
