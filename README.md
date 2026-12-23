# Rils

> [!WARNING]
> Rils 当前仍处于早期实验阶段（`0.x`）。语言语义、标准库、宿主 ABI 与 `.rilsbc` 字节码格式仍在快速演进，不同小版本之间可能存在破坏性变更，暂不建议用于对长期稳定性有强要求的生产环境。当前活跃维护版本线为 **`0.5.x`**，由于 `0.4` 到 `0.5` 架构与语义变动幅度较大，**`0.4.x` 分支已不再维护**。

Rils 是一门面向宿主嵌入的轻量脚本语言，采用 Rust 风格语法、
显式所有权和可验证的字节码执行模型。

- 使用 struct、enum、trait、泛型、闭包和集合组织脚本。
- 通过 Rust API（或独立仓库维护的 C API / Unity 集成）嵌入应用，支持解释执行与可验证字节码执行。
- 提供静态分析器（`rils-analyzer`）与 VS Code 插件支持。

## What's New in 0.5

`0.5.x` 是 Rils 迄今幅度最大的一次升级，从底层虚拟机到日常编写体验都进行了整体重构：

### 更接近 Rust 的日常编写体验

字符串字面量现默认为零拷贝 `&str`，并引入 Rust 风格的独占可变借用与 NLL 自动释放。语言层面补齐了显式 `mod` 模块树、匿名闭包与 `move` 捕获、模式解构与同作用域变量重绑定，配合 `std::env`、`std::process`、`std::time`、`std::path` 与统一权限控制，可以直接用 Rils 编写完整的命令行工具与工程脚本。

### 全新的线性栈字节码 VM 与强类型宿主接口

字节码引擎整体切换为零-`Value` 线性栈帧架构与原生标准库直调，`rils run` 默认改经字节码执行，同时提供增量编译与字节码自动裁剪。面向 Rust 宿主新增了可复用实例与零装箱强类型调用接口，更适合高频跨边界嵌入场景。

### 更实用的工程级编辑器体验

`rils-analyzer` 现已支持跨文件语义重命名、工作区符号检索、Markdown 文档注释（`///` / `//!`）与实时显式模块树解析，并对多文件项目的增量缓存与响应速度做了大幅优化。

完整变更与从 `0.4` 升级的迁移步骤见 [CHANGELOG](CHANGELOG.md)，当前语言规范见[语言手册](docs/language/README.md)。

## 快速开始

按照[安装说明](docs/installation.md)安装工具链，然后运行脚本或进入 REPL：

```console
rils --version
rils run examples/hello.rils
rils repl
```

`examples/hello.rils` 位于仓库及环境包的示例目录中；更多用法见[可运行示例](examples/README.md)。

## 嵌入应用

Rust 中可以直接求值，也可以先编译再执行：

```rust
let value: i32 = rils::eval("1 + 2 * 3")?.get_cloned()?;
let module = rils::compile("let value = 40; value + 2")?;
let value: i32 = module.execute()?.get_cloned()?;
```

详细接口、值的所有权和执行限制见 [Rust 嵌入](docs/rust-embedding.md)与 [Host Manifest](docs/host-manifest.md)。独立维护的下游集成参见
[rils-capi（C API 与 C#）](https://github.com/rils-lang/rils-capi)与 [RilsForUnity](https://github.com/rils-lang/RilsForUnity)。

## 文档

完整导航见[文档目录](docs/README.md)。常用入口：

- [语言手册](docs/language/README.md)
- [项目配置与模块](docs/project.md)
- [Analyzer 与编辑器](docs/analyzer.md)
- [开发与测试](docs/testing.md)
- [后续计划](TODO.md)
