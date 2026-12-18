# 标准能力、模块与 IO

[← 返回语言手册目录](README.md)

## 标准宏与函数

| 名称 | 类别 | 说明 |
| --- | --- | --- |
| `print!(format, values...)` | 宏 | 按 Rust 风格格式串输出，不换行，返回 `()` |
| `println!(format, values...)` | 宏 | 按 Rust 风格格式串输出并换行，返回 `()`；也支持空的 `println!()` |
| `format!(format, values...)` | 宏 | 按 Rust 风格格式串格式化并返回拥有型 `string`，按临时借用读取参数 |
| `assert!(condition, message?)` | 宏 | 要求布尔条件为真 |
| `assert_eq!(left, right, fmt?, args...)` | 宏 | 断言 `left == right`，借用两侧值且仅求值一次，失败时以 `Debug` 输出两侧值及可选格式消息 |
| `assert_ne!(left, right, fmt?, args...)` | 宏 | 断言 `left != right`，借用两侧值且仅求值一次，失败时以 `Debug` 输出两侧值及可选格式消息 |
| `matches!(expr, pat [if guard])` | 宏 | 检查表达式是否匹配模式（支持 `\|`、`@`、`..` 与 `if` 守卫）并返回 `bool` |
| `vec![elements...]` / `vec![val; n]` | 宏 | 从元素列表或重复 `Clone` 值构造 `Vec<T>` |

标准库不自动向全局环境提供普通函数；函数必须通过模块路径访问，或由用户显式 `use` 导入。
Prelude 可以引入类型、trait 和枚举变体，宏仍可直接调用。
`Some` / `None`、`Ok` / `Err` 是 `Option` / `Result` 的变体导入，也可写成
`Option::Some`、`Result::Ok`，并支持 `use core::result::Result::Ok as Success`。
`type_of` 已移除，语言没有可供反射的类型值；复制使用 `value.clone()` 或
`Clone::clone(&value)`，状态查询使用 `.is_some()`、`.is_none()`、`.is_ok()`、`.is_err()`。
对应的独立函数及旧模块导出均不再提供。

`print`、`println`、`format`、`assert`、`assert_eq`、`assert_ne`、`matches` 和 `vec` 是保留的内置宏名，不能由用户再次声明；不带 `!` 的旧函数
调用写法会被视为普通的未定义名称。所有宏调用均支持 `(...)`、`[...]` 与 `{...}` 三种分隔符。

`std::fs` 文件路径与写入内容接口统一接受 `&str`（同时接受 `&string` 自动强制）；`HashMap<string, V>`、`BTreeMap<string, V>`、`HashSet<string>` 与 `BTreeSet<string>` 的查询/删除方法（`contains_key`/`get_cloned`/`contains`/`remove`）支持直接传入 `&str` 或 `&string` 进行零分配查找。

也可通过 `std::io::print`、`std::io::println` 和 `core::assert` 调用对应函数，
其行为与宏共用标准库实现。格式宏会提前检查字面格式串，并临时借用待格式化参数；
普通函数调用仍遵循参数的所有权规则。`assert!` 接受一到两个参数，条件为假时，
可选消息通过 `Display` 格式化，未提供消息则报告 `assertion failed`。

随机数和 JSON 等能力以后应作为显式模块提供。

## 模块、可见性与 Prelude

文件最外层的可执行语句组成 script 的隐式入口。它可以调用同文件的函数和导入的库函数。

```rils
fn twice(n: i32) -> i32 { n + n }
let n = 21;
twice(n)
```

这个文件作为入口执行返回 42。`n` 属于入口的局部作用域，通过参数传给普通函数。可复用的声明放入 lib 文件后即可跨文件导入。只有声明的文件可以用零参数、无泛型的 `fn main()` 作为入口。项目的默认文件和显式执行方式见[项目模型](../project.md)。

标准库的 `core`、`std` 和 prelude 声明由静态内建目录（`rils_stdlib` / `rils_builtins`）统一提供并内嵌到工具链中，不再依赖外部磁盘声明包。
普通源码不能使用 `#[compiler_internal]` 绕过检查，也不能在类型签名中使用 `_`；用户泛型须显式声明，例如 `fn identity<T>(value: T) -> T`。

内建虚拟文档与 Analyzer 集成细节见 [Analyzer 标准库与虚拟文档](../analyzer.md#标准库与虚拟文档)。

内联模块 `mod name { ... }` 和可导入的 lib 文件都只接受声明。用 `const` 定义常量，用 `static` 定义实例共享的数据，需要修改时写成 `static mut`。三种声明都要写明类型，可以使用 `pub`、限定路径和 `use` 别名。

```rils
mod counter {
    pub static mut COUNT: i32 = START;
    const START: i32 = 40;
    pub fn next() -> i32 { COUNT = COUNT + 1; COUNT }
}
use counter::COUNT as count;
assert!(counter::next() == 41);
count = 42;
```

初始化式在编译期求值，支持标量字面量、元组、固定数组（含 `[值; 次数]`）以及对其他 `const` 的引用。常量可在使用后声明；循环依赖会给出引用链。运算符（包括一元负号）、函数调用和对 `static` 的读取不能用于初始化。需要计算的初值可在入口函数中显式赋给 `static mut`。

每次使用 `const` 都能取得独立的拥有值。静态量在一个执行实例内共享，包括按名直接调用函数时；独立实例各有初值。读取非 Copy 静态量时可借用它，或显式调用 `.clone()`。可变静态量支持直接赋值、词法借用和可变方法。

私有函数和类型可在定义模块及其子模块中使用，从外部访问必须经过公开的成员或重导出。共享前端检查函数路径、跨模块类型构造和显式类型标注中的私有路径。公开别名在定义处展开。布局计算可以读取私有字段声明，字段的源码可见性仍由声明决定。

```rust
mod math {
    fn normalize(value: i32) -> i32 { value }

    pub fn add(left: i32, right: i32) -> i32 {
        normalize(left + right)
    }
}

use math::add as sum;
let answer = sum(20, 22);
```

私有函数检查覆盖直接调用、显式泛型调用、函数值和 `use` 导入，解释器与字节码编译器均在执行前拒绝非法访问。`use` 导入的绑定默认私有，即使原函数是 `pub`，外部也不能通过该私有别名调用它；`pub use` 可以重导出可访问的公开函数，包括通过模块内部的私有子模块组织的公开实现。通配导入只导入公开成员，不暴露私有函数。局部变量、参数和局部函数按正常词法规则遮蔽同名候选。

trait 默认方法中的自由名称按 trait 定义模块检查，因此可调用该模块的私有辅助函数；impl 或调用者所在模块不会获得这些私有函数的访问权限。内联模块、文件模块和项目模式共用这套规则，跨文件诊断保留实际访问位置。

标准库和宿主函数同样可以公开重导出：

```rust
mod api {
    pub use std::fs::try_exists as available;
}
mod facade {
    pub use crate::api::*;
}
use facade::available as exists;
let query = exists;
query("Cargo.toml").unwrap()
```

别名链保留原声明身份。上例编译后仍导入 `std::fs::try_exists`，宿主仍须授权 `std::fs`；
重导出不能授予额外权限。不同函数汇入同一个公开名称会报告歧义，同一个函数经过多条通配
路径汇合则保留一个身份。模块内部可以先用私有 `use` 为公开声明起别名，再显式 `pub use`
该别名；私有中间绑定本身不会成为公开成员。原声明为私有时，不能通过别名公开导出它。
缺失目标和没有声明来源的循环重导出仍被拒绝。

标准库类型与 trait 也使用同一套导出解析。例如可以公开一个容器别名，再经其他模块导入，
无需额外声明透明类型别名：

```rust
mod api { pub use core::collections::Vec as Items; }
mod facade { pub use crate::api::Items as Numbers; }
let mut values = facade::Numbers::<i32>::new();
values.push(42);
values[0]
```

`Option`、`Result` 等类型的别名保留原有表示和泛型参数；用户声明的同名类型保留独立身份。
同一原生声明经多条通配路径汇合时不会重复定义，不同类型汇入同一个名称则报告冲突。

枚举类型和三种变体均可经别名、分组及通配重导出。变体保留原 enum 身份，不变成普通函数或
类型；单元变体可直接作为值和模式，元组变体支持调用与构造器函数值，记录变体使用字段构造：

```rust
mod model { pub enum Event { Empty, Item(i32), Record { value: i32 } } }
mod api {
    use crate::model::Event as LocalEvent;
    pub use LocalEvent as Event;
    pub use LocalEvent::{Empty, Item as Value, Record};
}
use api::{Event, Empty, Value, Record};
fn score(event: Event) -> i32 {
    match event { Empty => 0, Value(value) => value, Record { value } => value }
}
score(Value(42))
```

模块、函数、固有 `impl` 方法、结构体、枚举、trait、类型别名、`const`、`static`、`use` 和命名结构体字段支持以下可见性。

| 写法 | 可以访问的范围 |
| --- | --- |
| 省略或 `pub(self)` | 定义模块及其子模块 |
| `pub(super)` | 父模块及其子模块，包括同一父模块下的兄弟模块 |
| `pub(in crate::area)` | 指定的祖先模块及其子模块 |
| `pub(crate)` | 当前包的所有模块 |
| `pub` | 任何能访问该声明路径的模块 |

`pub(in 路径)` 的路径以 `crate`、`self` 或 `super` 开头，必须指向当前模块或它的一个祖先。可以连续使用 `super`，越过包根会报错。路径依赖保留各自的包边界。`use` 可以在较小的范围内重导出声明，不能扩大原声明的权限。模块级 `let` 始终属于当前模块，不能添加可见性修饰符。

宿主按字节码函数的完整名称调用时，函数和路径上的每一级模块都需要是 `pub`。

Analyzer 复用这些身份提供签名、补全及项目内引用；存在可信声明源码时可跳到原定义，
没有源码的外部函数或类型不生成虚构的定义位置。

模块中的名义类型保留完整声明路径。例如 `model::Item` 在解释器和 VM 中拥有相同的类型身份；
`use model::Item as LocalItem` 不改变这个身份。
原生容器布局可以读取未导入的声明和内部私有字段类型，无需把这些名称公开给源码。

嵌套模块可以声明与外层同名的类型别名、struct、enum、trait 和子模块；同一作用域内的
重复声明仍会报错。模块内的相对路径优先解析当前模块的声明，例如内层和根模块都存在
`values` 时，内层的 `values::answer()` 使用内层函数及其签名；`crate::values::answer()`
显式访问根模块。不同模块的同名名义类型或 trait 仍是不同声明，不能相互替代。
方法直接调用、绑定方法及关联方法函数值均使用解析后的完整类型身份；trait 限定调用同时
保留 trait 身份，不会仅凭名称末段选中另一个模块或标准库类型的方法。
同名类型别名也可以具有不同的泛型参数数量；Analyzer 的定义和引用详情按各自声明展开，
不会把另一个模块的别名目标或参数数量用于当前名称。

根作用域和模块内的用户声明、显式导入可以遮蔽 prelude 的标准库短名称。需要同时使用标准库类型时，可通过显式导入别名区分：

```rust
mod custom {
    use core::collections::HashMap as NativeMap;
    pub struct HashMap { value: i32 }
    pub fn check() -> bool {
        let own = HashMap { value: 7 };
        let native = NativeMap::<i32, i32>::new();
        own.value == 7 && native.is_empty()
    }
}
assert!(custom::check());
```

类型一经解析，构造器结果、类型别名、泛型实参及函数签名就保留该身份，不会在使用处重新
按短名称绑定到本地声明。标准库方法的 trait 约束仍然适用。

根作用域和模块内的 `Option`、`Result` 同样按声明解析，可以是用户 struct、enum 或类型别名，
不必为 `impl Default for Option` 写额外限定路径。需要原生 sum 时，分别从
`core::option::Option`、`core::result::Result` 导入别名；泛型参数数量以实际声明为准，
例如用户 `Result<T>` 可以只有一个参数，而原生 `Result<T, E>` 仍要求两个参数。
用户类型和标准库类型具有独立身份；`crate::Option` 指向用户根声明，
`core::option::Option` 仍可显式访问标准库声明。同名 trait 也遵循这一规则，
例如本地 `Default` 与 `use core::default::Default as NativeDefault` 可以同时存在。
同一作用域的重复声明、声明与显式导入冲突仍会报错；宿主注册名称也不会被悄悄替换。
模块作用域中的 `use` 可以按名称导入稍后声明的类型、类型别名和 trait。例如，子模块可以
先写 `use super::Option as Local;`，父模块随后再定义自己的 `struct Option`。
此时 `Local` 指向父模块的声明。

模块级函数也可以在声明前调用。两个模块可以相互导入对方的函数，具名导入、`as` 别名和
`pub use path::*` 都保留原函数的身份。
导入标准库或宿主函数时，模块中位于 `use` 之前的代码也可以调用它或取得函数值。
例如，`use std::fs::try_exists as exists;` 让整个模块都能使用 `exists`，调用仍须满足原函数的能力要求。
需要输出、调用宿主或执行其他初始化操作时，将操作放入模块函数，由入口显式调用。

枚举变体的显式导入可以覆盖 prelude 的同名变体，构造表达式与模式使用相同声明。
`Some(...)`、`None`、`Ok(...)`、`Err(...)` 按当前可见的变体解析；导入别名、
重导出和限定路径也适用。详见[模式匹配](07-patterns-and-macros.md)。

推荐使用项目模式。在项目根目录放置 `rils.toml`，由包根（`lib.rils`、`main.rils` 或指定的独立入口文件）通过显式 `mod` 声明构建模块树，与 Rust 2018 模块规则保持一致：

```toml
[project]
name = "unity_game"
src = "Assets/Res/rils-script"

[host]
manifest_dirs = [".rils/manifest"] # 可选；未配置时也是默认目录
manifests = ["generated/extra.rilshm"] # 可选的额外 fragment
```

- **包根即顶层作用域**：`lib.rils`（或 `[lib].path`）是库包根，`main.rils` 是可执行入口根；两者本身不产生 `lib` 或 `main` 子模块。未通过 `mod` 挂接的同目录文件不会隐式加入模块树。
- **显式 `mod` 与可见性**：使用 `mod foo;`、`pub mod foo;`、`pub(crate) mod foo;`、`pub(super) mod foo;` 或 `pub(in ...) mod foo;` 将子文件纳入模块树，模块可见性完全由父模块的 `mod` 声明决定。库根可通过私有 `mod internal;` 搭配 `pub use crate::internal::PublicType;` 实现门面（facade）导出，对外隐藏内部子模块。
- **文件查找规则（Rust 2018）**：包根（`lib.rils` / `main.rils` / 独立入口）在源码根中查找 `<name>.rils` 或 `<name>/mod.rils`；目录模块 `foo/mod.rils` 在 `foo/` 下查找子模块；普通文件模块 `foo.rils` 在同名目录 `foo/` 下查找子模块；内联 `mod a { mod b; }` 在对应子目录 `a/` 下查找。同名 `.rils` 与 `mod.rils` 并存会报告歧义错误；不可把 script 文件作为模块加载。
- **包隔离与外部依赖路径**：`crate::` 始终指向**当前所在包**的包根，`self::` 指向当前模块，`super::` 返回父模块且不可越过当前包根。外部依赖包直接以包名访问（如 `use color::parse_color;`、`color::gradient::mix(...)`），禁止通过 `crate::color::...` 引用外部依赖，主包根也不得声明与直接依赖同名的模块。
- **双目标项目**：项目同时包含 `lib.rils` 与 `main.rils` 时，`main.rils` 可直接通过 `<project.name>::...` 引用本项目的库导出；而作为依赖被其他项目引入或执行 `rils library compile` 时，仅导出 `lib.rils`，绝不导出 `main.rils`。

模块可以重导出其他模块的公开声明：

```rils
pub use crate::origin::{compute as calculate, Data};
```

其他模块可继续 `pub use crate::relay::*;`，调用方从最终模块导入 `calculate` 或 `Data`。
Analyzer 的签名、字段信息、定义跳转和引用查找会沿公开重导出链追踪原声明；重导出不复制声明，
也不能将私有声明变为公开声明。同名候选来自不同声明时会报告歧义。当前编辑器重导出边界详见
[Analyzer 说明](../analyzer.md#当前边界)。

`project.name` 是稳定的包标识：当前包内部应使用 `crate::`，双目标项目的 `main.rils` 以及外部消费方直接通过包名引用库根。

`.rils/manifest/**/*.rilshm` 会按规范化路径排序并合并成一个逻辑 Host Contract。相同声明可以在
多个 fragment 中幂等出现；ABI/contract/module 版本、函数名称、签名或全局 function ID 冲突都会
使整个项目加载失败。旧的 `[host].manifest` 单文件配置继续兼容。

Host Manifest v5 可以声明命名宿主类型、opaque 对象单继承、固定布局 inline value、宿主 enum 和宿主函数 overload。类型路径可直接用于标注和推断，不需要在 Rils
源码中重复声明：

```rils
let object: unity_engine::GameObject = unity_engine::object::get();
let id = object.instance_id(); // instance_id 声明在 unity_engine::Object
```

宿主类型也遵循普通的 `use` 名称解析。显式导入、通配导入和 `as` 别名都会解析到 manifest 中的
完整类型身份，后续的类型推断、继承成员查找与 Analyzer 使用同一结果：

```rils
use unity_engine::*;

fn inspect(object: GameObject) {
    object.instance_id();
}
```

短名必须通过 `use` 进入当前作用域；多个通配导入带来同名宿主类型时会报告候选列表，必须改用
显式导入、别名或完整限定名，不能按导入顺序静默选择。

派生宿主类型可传给基类参数，并继承基类的 receiver 方法。它们在 Rils 中保持不同的逻辑类型，在
宿主 ABI 上则按 manifest 声明降级到 transport；对象使用 `HostHandle`，固定布局值使用
`InlineValue`。这不会改变 Rils
拥有型 struct/enum 的语义，也不允许脚本访问宿主 payload。

具体宿主类型也可作为 Option/Result、集合和泛型记录的字段进入原生组合存储；None 或未激活的 Result 分支同样保留完整类型声明。布局使用注册的 Copy 策略，借用读取保留同一宿主对象身份。Rust 的 `Engine::register_host_contract_types()` 与 `BytecodeHost::register_host_contract()` 从同一契约安装类型；C API 在冻结契约时自动接入。自定义 `register_native_type()` 类型默认非 Copy，其身份为完整模块路径（例如 `host::Item`）。

宿主 enum 是普通 Rils enum，可以构造枚举项、参与 `match`，也可以通过本地 trait `impl` 增加脚本侧方法（遵守孤儿规则，不能为宿主类型编写固有 `impl`）。
带 flags 标记的宿主 enum 仍保持 enum 身份，并自动实现内建 marker trait `BitFlags`；未知的组合位在
跨宿主调用时会保留。`match` 须用通配或变量绑定分支覆盖这些组合。底层整数仅用于 ABI 传输。

没有 `rils.toml` 时保留旧的单文件兼容模式：`mod name;` 依次查找同目录的 `name.rils` 与
`name/mod.rils`。项目模式只保留 `mod name { ... }` 作为局部内联模块，外部 `mod name;` 会给出
迁移诊断。字符串形式的 `Engine::eval` 和 `rils::compile` 始终不进行隐式文件访问。

`use path::item;` 以最后一段作为本地名字，`use path::item as alias;` 可显式改名。通配导入只引入
目标模块的公开直接成员，分组可以递归嵌套并在叶子处改名：

```rust
use crate::api::*;
use crate::model::{User, Role as UserRole, nested::{Config, Error}};
```

同一作用域中不同声明的导入重名会报告冲突，不会按照书写顺序静默覆盖；私有成员不会由 `*` 暴露。
`pub use` 支持单个名称、分组及通配重导出，共用声明身份、可见性和循环检查。

当前内置模块骨架为：

```text
core::{boxed, cell, clone, cmp, collections, convert, default, fmt, hash, iter, num, ops, option, path, rc, ref_cell, result, str, time, weak}
std::{collections, convert, env, fs, io, iter, num, path, process, str, time}
prelude
```

`core::convert`（`std::convert` 重导出）提供标准转换 trait `From`、`Into`、`TryFrom`、`TryInto`，`core::iter`（`std::iter` 重导出）提供 `Iterator`、`IntoIterator`、`Iter`、`Range`、`FromIterator`、`Extend` 与 `Sum<A = Self>`；`core::str`（`std::str` 重导出）提供 `FromStr`、`ParseBoolError` 与 `ParseCharError`；`core::num`（`std::num` 重导出）提供 `ParseIntError`、`ParseFloatError`、`TryFromIntError` 与 `TryFromFloatError`。除 `Sum`、`FromStr` 及上述解析/数值错误枚举遵循 Rust 标准库惯例需显式 `use` 引入外，其余常用 trait 均由 prelude 自动引入（`Iterator::sum()` 与 `str::parse()` 本身可直接点号调用）。

`core::option` 与 `core::result` 分别导出对应类型与枚举变体（`Some`/`None`/`Ok`/`Err`），并由 prelude 自动引入。取出值使用类型声明的方法 `value.unwrap()` 或 `value.unwrap_or(default)`；旧全局状态函数及独立 `unwrap`/`clone` 等导出已移除。`core::assert`、`core::format`、`std::io::{print, println, eprint, eprintln}` 提供运行时/宿主内置宏入口（`assert!`、`format!`、`print!`、`println!`、`eprint!`、`eprintln!`），`vec!`、`matches!`、`assert_eq!`、`assert_ne!` 则由 `rils_builtins` 统一声明并在语法层展开。

`core::boxed::Box<T>` 使用 `new` 构造、`into_inner` 消费取出，并实现 `core::ops::Deref<Target = T>` 与 `core::ops::DerefMut`：支持通过 `*b` 读取 Copy 内容、`*b = value` 原位替换内部值、`&*b`/`&mut *b` 显式借用内部存储，以及自动解引用访问字段、元组/集合索引与内部方法（同时遵守可变性、独占可变借用、NLL 释放与词法逃逸规则；非 Copy 值不能通过 `*b` 移出，消费取出请使用 `into_inner()`）。拥有型 `string` 同样实现 `core::ops::Deref<Target = str>`（支持 `&*s`、`Deref::deref(&s)`、`T: Deref<Target = str>` 与自动解引用调用全部 `str` 方法）。用户自定义类型同样可实现 `core::ops::Deref` / `core::ops::DerefMut`（包括 `type Target = str;` / `type Target = [T];`）以支持解引用与自动成员查找。`core::rc::Rc<T>`
使用 `new` 构造，`clone` 增加共享拥有者，`downgrade` 创建 `Weak<T>`；
Weak 也支持显式 `clone`，`upgrade` 在仍有拥有者时返回 `Some(Rc<T>)`，否则返回 `None`。
克隆 Rc/Weak 只复制句柄，不要求内部的 T 实现 Clone。

常用 Option、Result、Vec 和迭代器名字仍由 prelude 自动提供。`std::io::{print, println, eprint, eprintln}` 当前是底层函数；日常标准输出与标准错误输出仍推荐 `print!`、`println!`、`eprint!` 和 `eprintln!` 宏（均受 `"std::io"` 能力门控）。

格式串必须是编译期字符串字面量，占位符与参数数量会在宏展开期检查：

```rils
println!("name = {}, count = {}", name, count);
println!("state = {:?}", state);
println!("state = {:#?}", state);
println!("flags = {:#x}", flags);
println!("escaped braces: {{}}");
```

`{}` 使用 `Display`，`{:?}` 与 `{:#?}` 使用 `Debug`；后者启用多行漂亮输出。整数支持
`b`、`o`、`x`、`X`，浮点支持 `e`、`E`，并支持固定宽度、左右/居中对齐、填充、正号、
零填充和精度。格式化参数只会被临时借用，不会因为输出而 move 非 `Copy` 值。
Manifest 声明的 inline host value 与 handle 可以由嵌入宿主安装 formatter；Rils 会把逻辑
类型、portable value 和格式说明交给宿主，再对返回文本应用宽度与对齐。未识别的宿主类型
回退为 `<logical_type>`。
自定义类型可实现 `core::fmt::Display` 或 `core::fmt::Debug`，并通过传入的
`&mut core::fmt::Formatter` 的 `write_str` 方法产生文本；该方法返回
`Result<(), core::fmt::FormatError>`。

### IO 与文件系统

可失败的标准库 IO 使用 `std::io::Error`：

解释器与字节码均支持读取错误字段和匹配 `std::io::ErrorKind`，从 `.rilsbc` 加载后行为相同。
字节码执行仍需启用对应的 `std::io` / `std::fs` 宿主能力。

```rust
use std::io::Error;

fn load(path: &str) -> Result<string, Error> {
    std::fs::read_to_string(path)
}
```

`Error` 包含三个公开字段：

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `kind` | `ErrorKind` | 可用于模式匹配的错误分类 |
| `message` | `string` | 底层操作系统错误消息 |
| `path` | `Option<string>` | 文件操作的相关路径，控制台 IO 为 `None` |

`ErrorKind` 当前提供 `NotFound`、`PermissionDenied`、`AlreadyExists`、`InvalidInput`、
`InvalidData`、`TimedOut`、`Interrupted`、`UnexpectedEof`、`WriteZero` 和 `Other`。

`std::fs` 接口（路径与写入内容参数均为 `&str`，也自动接受 `&string` 与 `&PathBuf`）：

| 函数 | 返回类型 |
| --- | --- |
| `read_to_string(path: &str)` | `Result<string, Error>` |
| `read(path: &str)` | `Result<Vec<u8>, Error>`，读取文件原始字节 |
| `copy(from: &str, to: &str)` | `Result<u64, Error>`，复制文件内容与权限并返回复制字节数 |
| `write(path: &str, text: &str)` | `Result<(), Error>` |
| `append(path: &str, text: &str)` | `Result<(), Error>` |
| `try_exists(path: &str)` | `Result<bool, Error>` |
| `is_file(path: &str)` | `bool`，检测路径存在且指向常规文件（跟随符号链接） |
| `is_dir(path: &str)` | `bool`，检测路径存在且指向目录（跟随符号链接） |
| `canonicalize(path: &str)` | `Result<string, Error>`，解析为规范化绝对路径 |
| `read_dir(path: &str)` | `Result<Vec<string>, Error>`，路径按字符串排序 |
| `create_dir_all(path: &str)` | `Result<(), Error>` |
| `remove_file(path: &str)` | `Result<(), Error>` |
| `remove_dir(path: &str)` | `Result<(), Error>`，只删除空目录 |
| `remove_dir_all(path: &str)` | `Result<(), Error>`，递归删除目录及其全部内容 |

`std::io` 另外提供 `read_line()`、`write(value)`、`write_line(value)` 和 `flush()`，这些接口也
返回 `Result`。`read_line()` 与 Rust 一样保留读取到的换行符。相对文件路径以宿主进程当前目录
为基准。类型标注可以直接使用 `std::io::Error` 等完整限定类型路径，也可以先通过 `use` 导入。

### 进程环境与命令行参数（`std::env`）

`std::env` 提供只读的命令行参数、环境变量与工作目录查询，并受 `"std::env"` 宿主能力门控（CLI `rils run` 默认开放所有 `std::*` 能力，可通过 `rils.toml` `[permissions]` 或 `--allow-std` / `--deny-std` 限制；Rust 嵌入宿主 `BytecodeHost::standard()` 默认沙箱化，可调用 `enable_standard_env()` 或 `apply_std_permissions(&policy)` 授权；`Engine` 与 `BytecodeHost` 另支持作用域隔离的 `set_args` / `set_env_vars` 注入）：

| 函数 | 返回类型 | 说明 |
| --- | --- | --- |
| `args()` | `Vec<string>` | 当前执行的命令行参数列表（通过 CLI `rils run [PATH] -- <args...>` 运行时为 `[entry_path, args...]`） |
| `var(key: &str)` | `Result<string, std::env::VarError>` | 读取指定环境变量（接受 `&str` 与 `&string`） |
| `vars()` | `Vec<(string, string)>` | 按键名排序的当前 UTF-8 环境变量列表 |
| `current_dir()` | `Result<string, std::io::Error>` | 当前工作目录路径 |
| `current_exe()` | `Result<string, std::io::Error>` | 当前可执行文件的完整路径 |
| `temp_dir()` | `string` | 系统临时目录路径 |
| `os()` / `family()` / `arch()` | `string` | 运行期当前执行平台信息（主机无关、不固化进 `.rilsbc`、不受 `"std::env"` 权限限制） |
| `exe_suffix()` / `dll_prefix()` / `dll_suffix()` / `dll_extension()` | `string` | 运行期可执行文件与动态库前后缀（主机无关、不受 `"std::env"` 权限限制） |

`std::env::VarError` 为 `Copy + Clone + PartialEq + Eq + Hash + Debug + Display` 枚举（不注入 prelude），包含 `NotPresent` 与 `NotUnicode` 两个变体。

### 进程控制与子进程（`std::process`）

`std::process` 提供 Rust 风格的子进程创建、标准流重定向、管道交互与当前进程退出控制，受 `"std::process"` 宿主能力门控（含自由函数与 `Command`/`Child` 原生方法；不注入 prelude）：

| 项 | 签名 / 说明 |
| --- | --- |
| `id() -> u32` | 返回当前进程的 OS 进程 ID |
| `exit(code: i32) -> ()` | 以指定退出码立即终止当前 Rils 程序（结构化退出，不强杀嵌入宿主进程；CLI 以 `code` 退出且不输出错误诊断） |
| `abort() -> ()` | 以退出码 `134` 立即中止当前 Rils 程序（同样采用结构化退出信号） |
| `Stdio` | `Copy + Clone + PartialEq + Eq + Hash + Debug` 枚举：`Inherit`、`Piped`、`Null`，并提供 `Stdio::inherit()` / `piped()` / `null()` 构造辅助方法 |
| `ExitStatus` | `Clone + PartialEq + Eq + Hash + Display + Debug` 结构体：`success(&self) -> bool`、`code(&self) -> Option<i32>` |
| `Output` | `Clone + PartialEq + Eq + Debug` 结构体，含公开字段 `pub status: ExitStatus`、`pub stdout: Vec<u8>`、`pub stderr: Vec<u8>` |
| `Command` | 子进程构造器：`Command::new(&str)`、`arg(&mut self, &str) -> &mut Command`、`args(&mut self, &[&str]) -> &mut Command`、`current_dir(&mut self, &str)`、`env(&mut self, &str, &str)`、`env_remove(&mut self, &str)`、`env_clear(&mut self)`、`stdin/stdout/stderr(&mut self, Stdio)`、`get_program(&self) -> string`、`spawn(&mut self) -> Result<Child, std::io::Error>`、`status(&mut self) -> Result<ExitStatus, std::io::Error>`、`output(&mut self) -> Result<Output, std::io::Error>` |
| `Child` | 子进程句柄：`id(&self) -> u32`、`wait(&mut self) -> Result<ExitStatus, std::io::Error>`、`try_wait(&mut self) -> Result<Option<ExitStatus>, std::io::Error>`、`wait_with_output(self) -> Result<Output, std::io::Error>`、`kill(&mut self) -> Result<(), std::io::Error>`、`write_stdin(&mut self, &[u8])`、`write_stdin_str(&mut self, &str)`、`close_stdin(&mut self)`、`read_stdout(&mut self) -> Result<Vec<u8>, std::io::Error>`、`read_stderr(&mut self) -> Result<Vec<u8>, std::io::Error>` |

配合 `Output.stdout` / `Output.stderr` 与 `Child::read_stdout` / `read_stderr` 返回的 `Vec<u8>`，`string` 提供 `string::from_utf8(bytes: Vec<u8>) -> Result<string, std::io::Error>`（非法 UTF-8 返回 `ErrorKind::InvalidData`）与 `string::from_utf8_lossy(bytes: &[u8]) -> string`。

### 时间、时钟与休眠（`core::time` / `std::time`）

- **`core::time::Duration`（同时重导出为 `std::time::Duration`，主机无关、不受权限限制）**：`Copy + Clone + PartialEq + Eq + PartialOrd + Ord + Hash + Debug + Default + Add<Duration>`，提供 `new(secs: u64, nanos: u32)`、`zero()`、`from_secs` / `from_millis` / `from_micros` / `from_nanos` / `from_secs_f64` / `from_secs_f32`、`is_zero`、`as_secs`、`subsec_millis` / `subsec_micros` / `subsec_nanos`、`as_millis` / `as_micros` / `as_nanos`（`u128`）、`as_secs_f64` / `as_secs_f32` 以及 `checked_{add,sub,mul,div}` 与 `saturating_{add,sub,mul}`。
- **`std::time::Instant`（单调时钟，受 `"std::time"` 能力门控）**：`Copy + Clone + PartialEq + Eq + PartialOrd + Ord + Hash + Debug`，提供 `Instant::now()`、`elapsed()`、`duration_since`、`checked_duration_since`、`saturating_duration_since`、`checked_add` 与 `checked_sub`。
- **`std::time::SystemTime` 与 `SystemTimeError`（系统墙钟，受 `"std::time"` 能力门控）**：`SystemTime`（`Copy + Clone + PartialEq + Eq + PartialOrd + Ord + Hash + Debug`）提供 `now()`、`unix_epoch()`、`duration_since`、`elapsed`、`checked_add`、`checked_sub`；`SystemTimeError`（`Copy + Clone + PartialEq + Eq + Hash + Display + Debug`）提供 `duration(&self) -> Duration`。
- **`std::time::sleep(duration: Duration)`（受 `"std::time"` 能力门控）**：使当前执行线程至少休眠指定时长。

### 跨平台路径操作（`core::path` / `std::path`）

`core::path::PathBuf`（同时重导出为 `std::path::PathBuf`）与 `std::path::{main_separator, is_separator}` 均属于**纯词法、主机无关**的运行时能力，不触发文件系统调用、不受宿主权限限制；同时它们在**运行期**按实际执行平台（Windows / Unix）的路径规则工作，不会在编译为 `.rilsbc` 时写死编译机平台（同一份 `.rilsbc` 可跨 OS 运行）：

- **`PathBuf` 核心特性**：实现 `Clone + Default + PartialEq + Eq + PartialOrd + Ord + Hash + Display + Debug + Deref<Target = str> + From<&str> + From<string>`（以及 `From<PathBuf> for string`）。相等性、排序与哈希均按路径组件比较（例如 `PathBuf::from("a//b") == PathBuf::from("a/b")`）；因为实现 `Deref<Target = str>`，`&path_buf` 可直接传给 `std::fs::read_to_string(&p)`、`std::fs::is_file(&p)`、`std::process::Command::new(&p)` 等接收 `&str` 的接口，也可直接点号调用 `str` 方法。
- **构造与转换**：`PathBuf::new()`、`PathBuf::from(&str)` / `PathBuf::from(string)`、`as_str(&self) -> &str`、`into_string(self) -> string`、`is_empty(&self) -> bool`。
- **原地修改与不可变派生**：`push(&mut self, &str)`、`pop(&mut self) -> bool`、`set_file_name(&mut self, &str)`、`set_extension(&mut self, &str) -> bool`、`clear(&mut self)`、`join(&self, &str) -> PathBuf`、`with_file_name(&self, &str) -> PathBuf`、`with_extension(&self, &str) -> PathBuf`。
- **零拷贝片段与结构查询**：`parent(&self) -> Option<PathBuf>`、`file_name(&self) -> Option<&str>`、`file_stem(&self) -> Option<&str>`、`extension(&self) -> Option<&str>`、`is_absolute(&self) -> bool`、`is_relative(&self) -> bool`、`has_root(&self) -> bool`、`starts_with(&self, &str) -> bool`、`ends_with(&self, &str) -> bool`、`strip_prefix(&self, &str) -> Option<PathBuf>`、`components(&self) -> Vec<string>`、`ancestors(&self) -> Vec<PathBuf>`。
- **运行期平台分隔符函数**：`std::path::main_separator() -> char`（Windows 返回 `'\\'`，Unix 返回 `'/'`）与 `std::path::is_separator(ch: char) -> bool`。

### 标准库能力权限控制

所有带宿主副作用的标准库模块均对应显式 capability：`std::io`、`std::fs`、`std::env`、`std::process`、`std::time`（配置与 CLI 均同时接受短名 `io` / `fs` / `env` / `process` / `time`）：

- **CLI 默认开放且一致**：`rils run` 对 `.rils` 源码、项目目录和 `.rilsbc` 字节码默认开放全部 `std::*` 能力；可在 `rils.toml` 中通过 `[permissions]` 配置白名单 `allow = [...]` 或黑名单 `deny = [...]`（两者互斥），亦可通过 `rils run --allow-std <LIST>`（支持 `none`）或 `--deny-std <LIST>` 在运行时覆盖 `rils.toml` 配置。
- **Rust 嵌入宿主**：`Engine::set_std_permissions(StdPermissions)`、`BytecodeHost::apply_std_permissions(&StdPermissions)` 与 `BytecodeHost::with_std_permissions(&StdPermissions)` 统一应用同一策略模型；`BytecodeHost::standard()` 保持默认沙箱化，供嵌入宿主按需显式授权。

Rust 宿主可通过 `register_module`、`register_module_function` 注册多层模块和捕获状态的闭包。
`register_native_type` 返回类型句柄；句柄能创建封装 Rust payload 的值并注册实例方法。Rils
代码不能直接访问或下转 payload，只有宿主方法可以通过 `Value::host_payload<T>()` 读取它。
需要公开精确签名时可使用 `register_module_typed_function` 与 `register_typed_method`。签名会被
运行时用于参数和返回值校验；内置标准库的同一份签名也供类型推断和 Analyzer 使用。

### IO 输出的格式化约束

`std::io::write<T: Display>(value: T)` 和 `write_line<T: Display>(value: T)`
返回 `Result<(), std::io::Error>`。字符串、数值、布尔值等可直接输出；用户类型需要实现
`core::fmt::Display`。解释器和 VM 都调用该实现，格式化方法产生的执行错误会传回调用方。
数组、Vec、Option 等只有 Debug 表示的值不能直接传入；请先使用 `format!("{:?}", value)`。

Rust 导出签名不再使用 `rils_any` / `rils_ref_any` 将参数降为未知类型；不支持的导出类型
会在宏展开时报错。标准库关联函数通过导出声明的原生符号调用，不再使用 `#[rils_import(...)]`。
