# 模式匹配与宏

[← 返回语言手册目录](README.md)

## 模式匹配

`match` 是表达式，返回被选中分支的值：

```rust
fn value_or_zero(value: Option<i32>) -> i32 {
    match value {
        Some(number) => number,
        None => 0,
    }
}
```

当前支持：

- `Some(pattern)` 与 `None`
- `Ok(pattern)` 与 `Err(pattern)`
- `_` 通配模式
- 标识符绑定（支持绑定级 `mut`，如 `mut x`、`mut whole @ (a, b)`、`Point { mut x, y }`）
- 常量模式，支持标量、元组和固定数组常量，例如 `OK`、`PAIR`、`codes::OK` 或通过 `use` 导入的别名
- `()`、布尔、整数、浮点数和字符串字面量
- 括号模式
- 元组模式，例如 `(a,)`、`(a, b)`
- 固定数组模式，例如 `[]`、`[a, b]`
- 嵌套模式，例如 `Some((1, [a, b]))`
- Struct 模式，例如 `Point { x, y }`、`Point { x, .. }`、`Point { .. }`
- Enum unit、tuple 和 record variant 模式，支持 `..` 省略剩余元素/字段
- `|` 或模式（支持前导 `|` 及嵌套 `Some(1 | 2)`、同绑定集合的 `Ok(x) | Err(x)`）
- `@` 绑定模式，例如 `n @ (1 | 2 | 3)`、`whole @ Point { x, .. }`
- `if` 模式守卫，例如 `Some(s) if s.len() > 3 => s`

数值模式根据待匹配值的类型推导无后缀字面量。整数模式推导为对应的整数类型，浮点模式推导为对应的浮点类型。例如 `match 1u8 { 1 => true, _ => false }` 返回 `true`。在 `Option<u8>` 中，`Some(1)` 里的 `1` 同样是 `u8`。带后缀的字面量和命名常量保留原有类型。匹配 `u8` 时，`256` 越界，`1i32` 类型不匹配，两者都会在模式处报错。重复分支按推导后的值检查。

`Some`、`None`、`Ok`、`Err` 是 prelude 引入的枚举变体，不是模式关键字。
简写、`use` 别名、跨模块重导出和限定路径使用同一套声明解析；透明类型别名也可用于变体路径。
显式导入的用户变体可以遮蔽同名 prelude 变体，字段类型与数量按实际声明检查：

```rust
enum Reply { Some(i32, i32), None }
use Reply::{Some, None};
let reply = Some(20, 22);
match reply {
    Some(left, right) => left + right,
    None => 0,
}
```

此时仍可用 `core::option::Option::Some(value)` 匹配标准库的变体。
导入的无字段变体（例如 `use Reply::None as Empty` 后的 `Empty`）只匹配该变体，
不会变成捕获任意值的变量绑定；未覆盖的分支仍会收到穷尽性诊断。

模式名解析到可见的 `const` 时，可以按常量值匹配 `()`、布尔、字符、整数、浮点数、字符串，以及由它们构成的元组和固定数组常量（含嵌套组合）。下面的 `classify(2)` 返回 `false`。

```rust
const OK: i32 = 1;
const PAIR: (u8, bool) = (7, true);
fn classify(code: i32) -> bool {
    match code { OK => true, _ => false }
}
```

短名遵循词法作用域。若局部变量或参数遮蔽了常量，同名标识符模式会创建分支绑定。要匹配被遮蔽的常量，可以写 `crate::OK`。常量别名、元组/数组常量与对应字面量按相同的值参与重复分支与穷尽性检查。`static` 和 `static mut` 不能用于模式。

元组模式按元素位置和长度匹配（单元素元组须写尾逗号 `(x,)`，以区别于括号模式 `(x)`）；固定数组模式要求 scrutinee 为定长数组 `[T; N]` 且元素个数与 `N` 一致（切片 `&[T]` 暂不支持数组模式）。匹配 `&tuple` / `&array` 与 `&mut tuple` / `&mut array` 时，绑定同样遵循借用投影与独占可变规则，并遵守词法引用防逃逸检查。

变量绑定只存在于对应分支：

```rust
match Some(42) {
    Some(number) => number,
    None => 0,
}
```

复杂类型可以直接解构：

```rust
match &message {
    Message::Quit => "quit",
    Message::Move(x, y) => if *x == *y { "diagonal" } else { "move" },
    Message::Write { text } => text.as_str(),
}
```

Struct 和 enum 变体的具名模式可以按任意顺序书写字段，每个字段最多出现一次；需要忽略未列出的字段时，可在末尾使用 `..`（例如 `Point { x, .. }` 或 `Point { .. }`）。元组、固定数组与 tuple variant 模式同样支持在任意位置书写至多一个 `..`（例如 `(first, .., last)`、`[head, ..]`、`Event::Move(x, ..)`）。匹配 `&record` 时，字段绑定是指向原字段的局部共享引用；匹配 `&mut record` 时，字段绑定保留独占可变权限，允许原位修改并在分支结束或 NLL 最后使用点释放。匹配拥有型 record 时，在整个分支匹配成功后按字段的 Copy/move 规则取得绑定值。泛型字段保留实例的具体类型。

直接匹配原生 enum 的引用时，tuple/record 变体绑定也投影原字段，不先还原整个 enum。
拥有型 enum 模式先检查整条分支，再按字段的 Copy/move 规则取得绑定；失败分支不会消耗字段。
模式绑定及未返回的匹配引用在分支结束后释放，包括 break/continue 提前退出；被丢弃的临时匹配结果也释放引用。泛型 enum 模式从 scrutinee 的具体类型推导字段类型，
不按变体的末尾名称从其他 enum 选取声明。

原生 Option/Result 的借用模式直接检查分支标签，`Some` / `Ok` / `Err` 绑定投影原负载，
嵌套 sum、用户 struct/enum 及集合沿同一路径访问，不要求负载实现 Clone。
绑定保留引用来源和词法作用域；仍有子引用时不能替换整个父容器，子引用在分支结束或 NLL 最后使用点释放后可以替换，并遵守独占可变借用规则。
小型 Copy 容器保持内联存储；需要持久子值投影时才转移到共享原生存储，不复制负载。

普通表达式分支之间必须使用逗号。块、`if` 和嵌套 `match` 分支可以省略逗号：

```rust
match value {
    Some(number) => {
        println!("{}", number);
        number
    }
    None => 0,
}
```

分支按照从上到下的顺序选择第一个匹配项。独立静态分析会检查 `bool`、Option、Result 和已知用户
enum 的穷尽性，并报告重复或已被完整覆盖的不可达分支；未知或开放类型仍保守处理。VM 和解释器
都保留运行时非穷尽保护，建议开放类型使用 `_` 兜底。
宿主声明为 flags 的枚举可以携带未命名的位组合。列出所有命名变体后，仍须用 `_` 或变量绑定覆盖其余组合。
枚举的穷尽检查使用完整模块身份；同名枚举不会覆盖彼此的变体集合，导入别名和嵌套
`Option` / `Result` 仍检查实际枚举的全部变体。

穷尽检查也会合并不同分支对字段或元素的覆盖。例如，`Both(true, _)` 和 `Both(false, _)`
一起覆盖 `Both(bool, bool)` 的全部取值；`(true, _)` 与 `(_, false)` 匹配 `(bool, bool)` 时，诊断会指出缺少 `(false, true)`；固定数组 `[bool; 2]` 与空数组 `[T; 0]` 同样按元素参与穷尽与不可达分支检查。结构体解构同样按字段判断。`Some(Packet { code })`
覆盖每个携带 `Packet` 的 `Some`，而 `Some(Packet { code: 7 })` 只覆盖字段等于 `7` 的情况。
整数字段只列出部分字面量时，诊断用 `_` 表示该字段还有其他取值需要处理。

`|` 或模式要求所有备选分支绑定完全相同的变量名集合且类型与 `mut` 可变性一致，同一模式内不允许重复绑定同名变量；嵌套在结构中的无绑定或模式（如 `Some(1 | 2)`）同样支持。`@` 绑定允许在解构子模式的同时绑定整体值；对拥有型非 Copy 值不允许同时按值移出非 Copy 子绑定，对 `&mut` 借用不允许在绑定整体可变引用的同时再绑定内部子引用（以遵守独占可变借用）。

`if` 模式守卫表达式必须求值为 `bool`。守卫求值期间，当前分支的模式绑定处于只读借用视图，禁止在守卫中移出非 Copy 绑定或通过绑定执行可变借用/写操作；若守卫返回 `false`，拥有型 scrutinee 保持完好并继续尝试后续备选分支或下一条分支。带守卫的分支不计入穷尽覆盖（但若已被之前的无守卫分支完全覆盖，仍会报告不可达警告）。

### 模式语法糖与不可反驳解构

除 `match` 外，同一套模式语法、类型推导、所有权与借用规则也适用于以下位置：

- **`if let`**：按单个可反驳或不可反驳模式匹配表达式，可接 `else if let`、`else if` 或 `else` 分支；带 `else` 时作为表达式返回分支合并类型，不带 `else` 时结果为 `()`。匹配失败时在进入 `else` 分支前释放 scrutinee 持有的借用租约。
- **`while let`**：每轮重新求值 scrutinee 并在模式匹配时进入循环体，匹配失败则结束循环；支持 `break` 与 `continue`。
- **`let ... else`**：模式匹配成功后将绑定引入当前作用域；匹配失败则先释放 scrutinee 借用再执行 `else` 块。静态分析强制 `else` 块必须发散（例如 `return`、`break`、`continue` 或无限 `loop`），且 `else` 块内不能引用该模式引入的绑定。
- **不可反驳 `let` 与 `for` 解构**：不带 `else` 的 `let`（如 `let (a, mut b) = pair;`、`let [head, .., tail] = arr;`、`let Point { mut x, y } = pt;`、`let Single::Only(v) = s;`）和 `for`（如 `for (k, v) in map.iter()`、`for Point { mut x, y } in pts`）使用与 `match` 相同的穷尽性检查验证模式不可反驳，若存在未覆盖情形则给出缺失模式见证报错。

带 `mut` 的标识符模式（如 `mut x`、`Point { mut x }`、`mut whole @ pat`）始终绑定局部变量，不会解析为无字段枚举变体或常量；`mut` 不能直接修饰 `_`、路径或结构体字段名后带子模式的写法（应写作 `Point { x: mut px }`）。

## 函数式宏

宏在解析 AST 之前按 token tree 展开，不是运行时函数。使用 `macro` 在顶层声明，
调用时可以使用 `name!(...)`、`name![...]` 或 `name!{...}` 三种分隔符；多分支宏的匹配器同样支持 `(...)`、`[...]` 或 `{...}`，并与调用处的分隔符种类无关。一个宏可以包含多个匹配分支，按书写顺序选择第一个完整匹配的分支：

```rust
macro choose_larger {
    ($value:lit) => { $value }
    [$left:expr, $right:expr] => {
        if ($left) > ($right) { ($left) } else { ($right) }
    }
}

let answer = choose_larger![21, 42];
```

捕获必须声明片段类型：

- `$value:expr`：一个能够被完整解析的表达式，包括块表达式和其他宏调用。
- `$value:lit`：整数、浮点数、字符串、布尔值或 `()` 字面量。
- `$name:ident`：单个普通标识符，不接受关键字。

匹配器中的 `$($element:expr),*` 表示以逗号分隔的零个或多个元素，`+` 表示一个或多个。
分隔符可以省略，也可以换成其他单个 token。展开模板使用相同形式：

```rust
macro bindings {
    ($($name:ident = $value:expr),*) => {
        $(let $name = $value;)*
    }
}

bindings!(left = 20, right = 22)
left + right
```

同一次重复中的多个捕获会按位置同步展开，并且必须具有相同长度。当前不支持嵌套重复。
宏展开分支的最外层 `{ ... }` 是模板边界，不会成为结果的一部分；需要产生块表达式时，
应在模板中再写一层 `{ ... }`。

当前宏具有以下规则：

- 宏声明只能位于顶层，但可以在声明之前调用。
- 宏调用支持 `(...)`、`[...]`、`{...}` 三种分隔符；内置宏使用 `{...}` 调用时可直接在语句位置省略尾部分号（如 `assert_eq! { a, b }`、`println! { "done" }`）。
- 分支匹配必须消费调用分隔符内的全部 token；没有分支匹配时产生语法诊断。
- token 替换不会自动添加括号；表达式参数通常应在模板中写成 `($value)` 以保持优先级。
- 展开支持嵌套和递归宏，最大展开深度为 64，超过限制会显示展开链。
- 未知捕获、重复捕获、不一致的重复长度和未知宏都会产生语法诊断。
- 用户宏当前是非卫生宏：模板中直接写出的名字可能捕获调用位置的绑定；内置语法宏（`vec!`、`matches!`、`assert_eq!`、`assert_ne!`）使用内部卫生绑定，不与用户变量冲突也不泄漏到编辑器符号或行内提示中。
- 旧的单分支写法 `macro name($value) { ... }` 仍然兼容，其中参数按未分类 token 匹配。
- 暂不支持嵌套重复、更多片段类型和过程宏。

### 常用内置语法宏

除 `print!`、`println!`、`format!`、`assert!` 之外，Rils 还内置以下常用语法宏（支持 `(...)`、`[...]`、`{...}` 分隔符与可选尾逗号）：

- **`vec![]` / `vec![a, b, ...]` / `vec![val; n]`**：快速构造 `core::collections::Vec<T>`。空形式 `vec![]` 需要上下文或类型标注确定元素类型；重复形式 `vec![val; n]` 对 `val` 与 `n: usize` 各求值一次，要求 `T: Clone`（`n == 0` 仍求值一次 `val` 并返回空 `Vec<T>`，`n == 1` 直接移动无需克隆，`n > 1` 克隆 `n - 1` 次并移动原值）。
- **`matches!(expr, pat)` / `matches!(expr, pat if guard)`**：按与 `match` 相同的完整模式语法（支持 `|`、`@`、`..` 与 `if` 守卫）判断值是否匹配并返回 `bool`。
- **`assert_eq!(left, right)` / `assert_eq!(left, right, "fmt", args...)`** 与 **`assert_ne!(left, right)` / `assert_ne!(left, right, "fmt", args...)`**：对两侧表达式各求值一次并通过共享借用比较（不会移走非 `Copy` 局部绑定），要求满足 `PartialEq` 与 `Debug`。断言失败时按 `Debug` 输出 `left` 与 `right`；可选自定义格式消息在展开期校验格式串、在前端校验格式 trait，并仅在失败分支惰性求值。

### Rust 宿主转发宏

`rils_forward_macro!` 可以把一个 Rust 原生函数注册为 Rils 函数式宏。辅助宏会创建一个
不可从普通 Rils 源码命名的内部调用目标，并自动生成接受零个或多个 `expr` 参数的转发宏：

```rust
fn host_log(values: &[rils::Value]) -> Result<rils::Value, String> {
    for value in values {
        eprintln!("{value}");
    }
    Ok(rils::Value::from(rils::value::native_unit()))
}

let mut engine = rils::Engine::new();
rils::rils_forward_macro!(engine, log, 0, usize::MAX, host_log)?;
engine.eval(r#"log!("hello", 42)"#)?;
```

参数依次为 Engine、Rils 宏名、最小参数数量、最大参数数量和原生函数。原生函数必须是
`fn(&[Value]) -> Result<Value, String>`，也可以使用不捕获环境的闭包。Rust 宏本身不能作为
运行时函数指针传入；需要在这个原生函数中调用对应的 Rust `println!` 等宏。辅助宏生成的
Rils matcher 是 `$($argument:expr),*`，参数数量在宏展开时按注册声明检查。
