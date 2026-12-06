# Rils 语言手册

本手册描述 Rils `0.5.0` 当前已经实现的语法与语义。示例默认可以由解释器执行；属于当前字节码
能力矩阵的语法也应在 VM 中得到相同结果。

Rils 借用 Rust 风格的表达式、所有权、独占可变借用、trait 和模块结构，但面向脚本与宿主嵌入场景，
不机械复制 Rust 的显式生命周期参数限制。

## 目录

1. [值与类型](01-values-and-types.md)
2. [变量、作用域与所有权](02-bindings-and-ownership.md)
3. [表达式与控制流（含算术 trait、Neg/Not、异型比较、受检数值运算与 Range）](03-expressions-and-control-flow.md)
4. [函数与闭包（含标准库与宿主函数值）](04-functions-and-closures.md)
5. [Struct、Enum 与集合（含泛型递归布局、空集合推导、迭代器和 Cell 方法约束）](05-data-types-and-collections.md)
6. [Impl、泛型与 Trait（含默认类型参数、算术重载、泛型父约束与关联类型投影）](06-impl-generics-and-traits.md)
7. [模式匹配与宏（含变体别名、声明身份与借用解构）](07-patterns-and-macros.md)
8. [标准能力、模块与 IO（含声明与枚举变体重导出、Prelude 名称遮蔽与静态内建标准库目录）](08-modules-and-standard-library.md)
9. [语法摘要](09-grammar-and-roadmap.md)

## 核心语义

- 非 Copy 值默认 move，复制非 Copy 值必须显式 Clone。
- `&T` 和 `&mut T` 是词法局部引用，采用 Rust 式独占可变借用（Aliasing XOR Mutability）：`&T` 为 `Copy + Clone`，`&mut T` 为 `!Copy + !Clone`；同一 place 在同一存活区间内可存在任意多个 `&T` 或至多一个 `&mut T`，配合 NLL 最后使用点自动释放、隐式/显式 reborrow 与结构体/元组不相交字段拆分借用。
- 来自参数的引用可以从函数返回；局部引用不能逃逸函数或词法作用域。泛型复合值可以携带引用，
  但不能超过引用来源的作用域。
- struct/enum 字段持有值的所有权，不能直接保存局部引用。
- 固有方法优先于 trait 方法；多个 trait 的同名候选会产生歧义。
- 普通 struct/enum 的实例、变体字段与直接模式绑定使用原生布局，泛型类型身份完整保留。
- tuple/数组字面量和默认值直接按完整类型构造原生布局；空数组也须有明确元素类型。
- 整数方法的 tuple、Option 和 Result 返回值直接使用原生布局，Copy 按完整类型判定。
- 标准库 sum 回调按所有权传递参数与结果，不要求 Clone；跳过回调也保留完整输出类型。
- 模块级 item 与块内闭包函数有明确边界。

## 文档状态

语言手册属于仓库开发文档，暂不包含在 crate 发布包中。项目模型、Analyzer 和字节码内部设计分别记录在
[project](../project.md)、[analyzer](../analyzer.md) 与 [bytecode](../bytecode.md)；它们不是
语言规范的一部分。
