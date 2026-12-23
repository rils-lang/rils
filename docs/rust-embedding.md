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

使用 `Engine::set_output_handler` / `reset_output_handler`（以及字节码宿主 `BytecodeHost::set_output_handler` / `reset_output_handler`）接收或恢复 `print!` / `println!` 标准输出；使用 `Engine::set_error_output_handler` / `reset_error_output_handler`（以及 `BytecodeHost::set_error_output_handler` / `reset_error_output_handler`）独立接收或恢复 `eprint!` / `eprintln!` 标准错误输出（默认写入 `stderr`）。
宿主调用的授权、线程和跨语言所有权规则由宿主契约定义，不由输出处理器或值布局替代。

## 扩展宿主与标准库

解释器使用 `Engine::register_module_function` 或 `register_module_typed_function` 注册宿主函数；
字节码使用 `BytecodeHost` 与带宿主声明的编译入口。共享宿主类型与能力描述见
[Host Manifest](host-manifest.md)，C/C# 绑定见独立仓库 [rils-lang/rils-capi](https://github.com/rils-lang/rils-capi)。

### 字节码可复用实例与强类型宿主 API（零 `Value` 装箱）

字节码宿主集成推荐将“校验与链接”同“反复调用”分离：`BytecodeModule::link(&host)` 一次完成验证、
布局构建与宿主绑定并产出可廉价克隆共享的 `LinkedBytecode`；`instantiate()` /
`instantiate_with_limits(...)` 创建持有独立 `static` 槽位与可复用栈帧的 `VmInstance`。

对于高频跨边界调用，优先使用基于 `RilsType` / `IntoRilsSlot` / `FromRilsSlot` 的强类型接口，
直接读写线性 `VmStack` 槽位、跳过 `Value` 与 `Vec<Value>` 装箱：

```rust
let mut host = rils::BytecodeHost::standard();
host.allow_capability("game::math");
host.register_typed("game::mix", "game::math", |a: i32, b: i32| a * 31 + b)?;
host.register_typed_fallible("game::div", "game::math", |a: i32, b: i32| {
    if b == 0 { Err("division by zero".into()) } else { Ok(a / b) }
})?;

let linked = module.link(&host)?;
let mut vm = linked.instantiate()?;
let step = vm.typed_fn::<(i32,), i32>("step")?;
let next: i32 = step.call(&mut vm, (1,))?;
```

| 接口 | 用途 |
| --- | --- |
| `LinkedBytecode::typed_fn::<Args, Ret>(name)` / `VmInstance::typed_fn` | 查找期一次校验签名与布局并返回 `TypedFn<Args, Ret>`；`Args` 使用元组（`()`、`(A,)`、`(A, B)` 等最多 8 参） |
| `TypedFn::call(&mut vm, args)` | 零 `Value` 装箱直接写入线性帧并读取返回值，支持标量、`String`（Rils `string`）、`&str`/`RefStr`（Rils `&str`）、`Option`/`Result`、元组、`[T; N]` 定长数组、`Vec<T>`、派生用户结构体与 `RilsValue` 混用 |
| `VmInstance::call_dynamic(name, &[RilsValue])` | 动态反射边界调用入口，用于未知签名或需按字段检查的脚本记录/枚举 |
| `BytecodeHost::register_typed` / `register_typed_fallible` | 编译期自动推导 `FunctionSignature` 的零装箱宿主函数注册，支持同函数名不同签名重载、`RefArg<T>`（`&T` 参数）与 `RefStr`（Rils `&str` 参数/返回值） |
| `BytecodeHost::register_raw_host_function` | 底层 `RawVmContext` + `RawSlot` 注册入口，供自定义宿主及下游 C ABI 直接对接线性槽位并支持同栈可重入调用 |
| `BytecodeHost::register_function` | 保留的动态反射注册入口，接收 `&[Value]` 并返回 `Result<Value, String>` |

#### 用户结构体强类型派生宏（`rils_host_macros`）

对于跨边界传递的自定义脚本 `struct`，可使用独立过程宏包 `rils_host_macros`（或在 `rils` 依赖上启用可选特性 `features = ["derive"]`，默认构建不引入额外过程宏依赖）自动派生 `RilsType`、`IntoRilsSlot`、`FromRilsSlot` 与 `FromRilsRef`：

```rust
use rils::{BytecodeHost, FromRilsRef, FromRilsSlot, IntoRilsSlot, RilsType};

#[derive(Debug, PartialEq, RilsType, IntoRilsSlot, FromRilsSlot, FromRilsRef)]
#[rils(name = "geom::Point")] // 可选，默认取 Rust 结构体名
struct Point {
    #[rils(rename = "x")]     // 可选，默认取字段名（自动去除 r# 前缀）
    x: i32,
    y: i32,
}
```

- 按字段名匹配目标平台 `Record` 布局（不要求 Rust 与脚本字段顺序一致），并校验字段总数与完整性；部分读写失败时自动逆序或逐个释放已写入/未读出的槽位，避免泄漏或重复释放。
- 支持具名字段结构体、单元/空结构体、泛型结构体、嵌套派生结构体以及 `[T; N]`、`Option<T>`、`Result<T, E>`、元组、`Vec<T>`、`RefStr` 与 `RilsValue` 字段；直接依赖 `rils_bytecode` 时可通过 `#[rils(crate = ::rils_bytecode)]` 指定路径。
- 详细属性与示例见 [`crates/rils_host_macros/README.md`](../crates/rils_host_macros/README.md)。

标准库扩展从声明生成语言签名、成员和调用桥接，不在执行层另写逐 API 的实现。
`NativeInput` 消费拥有型参数，`NativeOutput` 准备组合输出计划，共享输入保留受检借用。
公开字段 struct/enum、递归类型、回调和可变引用写回的具体支持范围，以及底层 Rust API 的
迁移步骤，见[原生桥接](stdlib-native-dispatch.md)、
[标准库声明](../crates/rils_stdlib/README.md)和[声明宏](../crates/rils_stdlib_macros/README.md)。
