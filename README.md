# Rils

> [!WARNING]
> Rils 当前仍处于早期实验阶段（`0.x`）。语言语义、标准库、Rust/C ABI、Host Manifest 与 `.rilsbc` 字节码格式仍在快速演进，不同小版本之间可能存在破坏性变更，暂不建议用于对长期稳定性有强要求的生产环境。

Rils（Rust-Inspired Lightweight Script）是一门面向宿主嵌入的轻量脚本语言，采用 Rust 风格语法、
显式所有权和可验证的字节码执行模型。

- 使用 struct、enum、trait、泛型和集合组织脚本。
- 通过 Rust API 或 C API 嵌入应用，支持解释执行与编译后的字节码执行。
- 提供静态分析器、VS Code 支持，以及独立的 Unity 集成。

当前支持范围见[语言手册](docs/language/README.md)，版本变化见 [CHANGELOG](CHANGELOG.md)。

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
