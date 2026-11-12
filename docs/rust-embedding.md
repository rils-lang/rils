# Rust 嵌入

[← 返回文档目录](README.md)

根 crate `rils` 提供解释器与字节码后端的公共入口。最小用法：

```rust
let value: i32 = rils::eval("1 + 2 * 3")?.get_cloned()?;
let module = rils::compile("let value = 40; value + 2")?;
let value: i32 = module.execute()?.get_cloned()?;
```

这些片段用于可以传播错误的 Rust 调用上下文。`eval` 每次创建执行环境；需要在多次求值间
保留绑定或注册宿主能力时，使用 `Engine`。`compile` 返回可重复执行的 `BytecodeModule`，
也可通过 `to_bytes` / `from_bytes` 导出和加载经过验证的字节码。

字符串入口 `eval`、`compile` 不隐式读取模块文件。文件入口 `Engine::eval_file` 与
`compile_file` 使用相同的模块查找和循环检测规则，详见[项目模型](project.md)。
字节码的调用、加载、能力授权及兼容边界见[字节码设计](bytecode.md)。

## 访问执行结果

`eval`、`Engine::eval` 以及字节码 `execute` / `call` 返回 `RilsValue`，由它保留结果的存储和
声明上下文。调用方显式选择访问方式：

| 接口 | 行为 |
| --- | --- |
| `with_ref::<T, _>(callback)` | 在回调期间借用具有兼容 Rust 映射的叶子负载 |
| `with_native_view(callback)` | 按布局观察组合值、字段和活动分支，不复制整个负载 |
| `get_cloned::<T>()` | 显式取得 Rust 副本，要求 `T: Clone` |
| `into_owned::<T>()` | 消费句柄并尝试移出 Rust 值；失败时返回原句柄和错误 |
| `field(index)` | 借用脚本结构体字段，返回保持原记录存活的子句柄 |
| `struct_name()` / `field_name(index)` | 查询脚本结构体的声明名称 |

原生组合布局不承诺与 Rust 的同名 struct、enum 或集合 ABI 相同；不能把任意组合数据直接
当作 `&T`。基础标量和字符串可使用类型化访问，其他组合值通过原生视图及声明提供的转换访问。
借用字段句柄不授予移出原字段的所有权；非 Copy 值需要独立副本时必须显式 Clone。

底层 `Value` 用于执行层和宿主扩展，不能把对它的内部句柄复制等同于脚本负载的深拷贝。
其三类存储、原生构造与投影规则见[标准库原生调用与值存储](stdlib-native-dispatch.md)。

## 执行限制与输出

`Engine::set_max_steps`、`set_max_call_depth` 或 `set_execution_limits` 配置解释器的执行预算。
字节码使用 `BytecodeModule::execute_with_limits`，需要宿主能力时使用对应的
`execute_with_host_and_limits`。达到限制会返回执行错误。

使用 `Engine::set_output_handler` 接收脚本输出，使用 `reset_output_handler` 恢复默认处理。
宿主调用的授权、线程和跨语言所有权规则由宿主契约定义，不由输出处理器或值布局替代。

## 扩展宿主与标准库

解释器使用 `Engine::register_module_function` 或 `register_module_typed_function` 注册宿主函数；
字节码使用 `BytecodeHost` 与带宿主声明的编译入口。共享宿主类型与能力描述见
[Host Manifest](capi/host-manifest.md)，C/C# 集成见 [C API](capi/README.md)。

标准库扩展从声明生成语言签名、成员和调用桥接，不在执行层另写逐 API 的实现。
`NativeInput` 消费拥有型参数，`NativeOutput` 准备组合输出计划，共享输入保留受检借用。
公开字段 struct/enum、递归类型、回调和可变引用写回的具体支持范围，以及底层 Rust API 的
迁移步骤，见[原生桥接](stdlib-native-dispatch.md)、
[标准库声明](../crates/rils_stdlib/README.md)和[声明宏](../crates/rils_stdlib_macros/README.md)。
