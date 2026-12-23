# Rils 文档

[项目介绍与快速开始](../README.md)提供最小入口；本目录按使用场景组织详细说明。
当前行为以对应专题为准，版本变化见 [CHANGELOG](../CHANGELOG.md)，未完成工作见 [TODO](../TODO.md)。

## 使用语言与工具

| 主题 | 内容 |
| --- | --- |
| [安装与环境包](installation.md) | 工具链安装、命令行运行与步数设置、版本切换及源码构建 |
| [语言手册](language/README.md) | 类型、所有权、函数、泛型、trait、集合、模块与 IO |
| [可运行示例](../examples/README.md) | 按主题组织的脚本示例 |
| [项目模型](project.md) | `rils.toml`、入口与模块加载 |
| [依赖与打包](project-dependencies-and-packaging.md) | 包依赖、prelude 与编译产物 |
| [Analyzer 与编辑器](analyzer.md) | 工作区分析、内建虚拟文档与编辑器能力 |

## 嵌入宿主

| 主题 | 内容 |
| --- | --- |
| [Rust 嵌入](rust-embedding.md) | 求值、编译、结果访问、执行限制与强类型宿主扩展 |
| [Host Manifest](host-manifest.md) | 宿主类型、方法和能力契约的二进制与交换格式 |

独立仓库维护的生态组件与宿主集成见 [rils-up](https://github.com/rils-lang/rils-up)（工具链管理器）、[rils-capi](https://github.com/rils-lang/rils-capi)（C ABI 与 C# 绑定）和 [RilsForUnity](https://github.com/rils-lang/RilsForUnity)（Unity 集成）。

## 实现与维护

| 主题 | 内容 |
| --- | --- |
| [编译器架构](compiler-architecture.md) | 编译流水线、crate 职责与迁移边界 |
| [字节码设计](bytecode.md) | 指令、验证、磁盘格式与执行边界 |
| [库产物](library-artifacts.md) | 预编译库格式与当前限制 |
| [标准库原生调用与值存储](stdlib-native-dispatch.md) | 声明驱动的桥接、布局、引用与 Rust API 迁移 |
| [开发与测试](testing.md) | 复用构建、筛选测试与工作区检查 |
| [性能测试](../tools/rils-bench/README.md) | 可重复的 release benchmark |
| [文档维护](documentation.md) | README、专题、变更记录与待办的分工 |
| [发布与分支流程](release-process.md) | 小任务收尾、分支合入与发布验证 |

标准库与宿主派生宏扩展细节继续放在其所属 crate 的文档中：
[标准库声明](../crates/rils_stdlib/README.md)、
[声明宏](../crates/rils_stdlib_macros/README.md)、
[内建目录](../crates/rils_builtins/README.md)、
[原生值与布局](../crates/rils_value/README.md)、
[宿主派生宏](../crates/rils_host_macros/README.md)。
