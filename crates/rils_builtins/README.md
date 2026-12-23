# rils_builtins

该 crate 是 Rils 发行版内建 API 的唯一静态描述层，不读取外部文件，也不包含解释器对象、AST 或
宿主回调。CLI、frontend、编译器、Analyzer、C API 和嵌入式 runtime 可以直接共享这些声明。

声明分为两部分：

- `BUILTINS` 描述 module、primitive、struct、enum、trait、function 及其成员；
- `INTEGER_INTRINSICS` 和 `FLOAT_INTRINSICS` 描述按规范符号路径调用的数值方法。

`TypePattern` 是独立于 frontend `Type` 的递归类型表达式，可表示泛型、嵌套名义类型、
Option/Result、tuple、函数和引用。`BuiltinBackend` 明确区分 runtime、intrinsic、host-backed 和纯
metadata 项，因此“编译器认识一个符号”不等同于“runtime 自己实现该符号”。

`BuiltinDeclaration.layout` 由同一标准库声明生成：`Inline(fields)` 保留所有内联字段依赖，
`Independent` 声明外层大小与对齐不依赖类型参数布局。共享前端据此检查泛型递归，
不按具体容器名称或字段可见性推断。该契约不提供子值遍历、Copy 或延迟子布局能力。

全部内建类型、trait、集合、数值、字符串与 IO/FS 的元信息均由 `rils_stdlib` 的 Rust 定义经
`#[decl_rils]` 与 `native_metadata_registry!` 生成；模块树、prelude 变体与重导出以及变参宏入口
（`assert!`、`format!`、`print!`、`println!`）集中定义在 `src/modules.rs` 中，不再维护外部
`stdlib/*.rils` 声明目录或 `rils_builtins_macros` 过程宏 crate。类型模式使用 `type_pattern!`，
原生方法与数值操作以声明中的规范符号路径定位。
