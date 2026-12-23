# 值与类型

[← 返回语言手册目录](README.md)

> Rust 宿主侧的值读写、强类型函数调用与自定义结构映射请参见 [Rust 宿主嵌入 API](../rust-embedding.md)。

## 值和类型

| 类型 | 示例 |
| --- | --- |
| `()` | `()` |
| `bool` | `true`、`false` |
| `i8`～`i128`、`isize` | `42i8`、`-7i64`、`0o33`、`0x1b`、`0b1010_0101` |
| `u8`～`u128`、`usize` | `42u8`、`0o755_u32`、`0xFF_u8`、`1usize` |
| `f32`、`f64` | `3.14f32`、`1_000.25_5` |
| `char` | `'a'`、`'你'`、`'\n'`、`'\033'`、`'\x41'`、`'\u{1F600}'` |
| `&str` | `"hello\n"`、`r#"C:\path"#`（静态/借用 UTF-8 字符串切片，`Copy`） |
| `string` | `"hello".to_string()`、`string::from("hi")`、`format!(...)`（拥有型可变 UTF-8 字符串） |
| `&T` | 局部共享只读引用（`Copy + Clone`） |
| `&mut T` | 局部独占可写引用（`!Copy + !Clone`） |
| `Option<T>` | `Some(42)`、`None` |
| `fn(A, B) -> R` | 保留参数与返回值签名的函数 |
| `function` | 签名未知的兼容函数类型 |
| 名义类型 | 用户声明的 `struct` 和 `enum` |

Rils 没有 `nil` 或隐式空引用。`()` 表示计算完成但没有产生有意义的值；值缺失必须显式使用 `Option<T>`。

## 数值字面量与推导

整数类型完整支持 `i8`、`i16`、`i32`、`i64`、`i128`、`isize`、`u8`、`u16`、`u32`、`u64`、`u128` 和 `usize`；浮点类型为 `f32` 与 `f64`。无后缀整数默认 `i32`，无后缀浮点数默认 `f64`。不同具体数值类型之间不会隐式转换。

整数字面量支持十进制、二进制（`0b` / `0B`）、八进制（`0o` / `0O`）和十六进制（`0x` / `0X`），整数与浮点字面量均支持使用 `_` 作为数字分隔符（例如 `1_000_000`、`0b1010_0101u8`、`0o755_u32`、`0xdead_beef_u32`、`-0x80i8`、`-0o200i8`、`1_000.25_5f64`）。非十进制前缀后必须至少包含一位合法进制数字，且不支持非十进制浮点字面量。

无后缀字面量会先保留为待推导类型，并接受变量标注、函数参数、运算另一侧和索引用法等后续约束。例如索引要求 `usize`，因此下面的 `index` 会推导为 `usize`：

```rust
let values = [10, 20, 30];
let index = 1;
values[index]
```

旧的 `int` 与 `float` 类型名已经移除；迁移时应根据实际语义明确选择具体类型。

## 显式数值转换

整数可以使用 `expression as Target` 显式转换。当前只允许不会缩小可表示范围的整数转换；同符号
类型可以等宽或扩宽，无符号转有符号时目标必须更宽。例如：

```rust
let values = [10, 20, 30];
let index = 1_i32;
values[index as usize]
```

有符号整数转到等宽或更宽的无符号整数是允许的，但负值会产生带源码位置的运行时错误。
`usize as i32`、`i64 as i32` 等可能丢失信息的转换在静态检查阶段拒绝，即使某次运行中的具体值
碰巧可以放入目标类型。当前不支持整数与浮点数之间的 `as` 转换。

无损与可失败数值转换统一接入标准转换 trait `core::convert::{From, Into, TryFrom, TryInto}`（由 prelude 导出），浮点近似转换与位转换使用明确命名的方法：

```rust
use core::num::{TryFromFloatError, TryFromIntError};

let widened: i64 = i64::from(42i32);
let widened_into: f64 = 1.5f32.into();
let flag_num: u8 = u8::from(true);
let narrowed: Result<i16, TryFromIntError> = i16::try_from(100usize);
let narrowed_into: Result<i16, TryFromIntError> = 100i64.try_into();
let from_float: Result<i32, TryFromFloatError> = i32::try_from(-3.9f64);
let approximate = 16_777_217i32.to_f32();
let widened_f = approximate.to_f64();
let bits: u32 = approximate.to_bits();
let restored: f32 = f32::from_bits(bits);
```

- **无损 `From` / `Into`**：
  - 同符号扩宽整数（如 `i8 -> i16/i32/i64/i128/isize`、`u8 -> u16/u32/u64/u128/usize`）与严格更宽的无符号转有符号（如 `u8 -> i16..i128/isize`、`u16 -> i32..i128`、`u32 -> i64/i128`、`u64 -> i128`）；
  - 精确无损的整数转浮点（`i8`/`u8`/`i16`/`u16` → `f32`/`f64`，`i32`/`u32` → `f64`）与 `f32 -> f64`；
  - `bool` 到全部 12 种整数类型（`false -> 0`、`true -> 1`）以及反身 `From<T> for T`；
  - 缩窄或会丢精度的组合（如 `i32::from(1i64)`、`f32::from(1i32)`）会在静态检查阶段拒绝。
- **可失败 `TryFrom` / `TryInto`**：
  - 任意整数到整数的 `T::try_from(value)` / `value.try_into()` 返回 `Result<T, core::num::TryFromIntError>`（`Underflow` / `Overflow`）；
  - `f32`/`f64` 到任意整数的 `T::try_from(value)` / `value.try_into()`（以及既有 `T::try_from_f32` / `T::try_from_f64`）返回 `Result<T, core::num::TryFromFloatError>`（`Nan` / `Infinite` / `OutOfRange`），向零截断小数部分并拒绝 `NaN`、无穷大以及超出目标整数范围的值；
  - `TryFromIntError` 与 `TryFromFloatError` 均为零堆分配 `Copy + Clone + PartialEq + Eq + Display + Debug` 枚举，因此 `Result<T, TryFromIntError>` 与 `Result<T, TryFromFloatError>` 同样满足 `Copy`。

整数还提供 `checked_add/sub/mul/div/rem`、`wrapping_add/sub/mul`、`saturating_add/sub/mul` 和
`overflowing_add/sub/mul`。普通运算符始终检查溢出；这些方法用于显式选择其他 Rust 风格行为。

整数方法的 `(T, bool)`、`Option<T>` 与 `Result<T, TryFromIntError>` / `Result<T, TryFromFloatError>` 返回值直接使用原生布局，
完整保留整数类型和 sum 的两侧类型，且均满足 `Copy`（副本字段独立）。
Rust 宿主可通过强类型 `TypedFn` / `FromRilsSlot` 或 `RilsValue` 接口读取这些结果。

整数也支持 `count_ones/count_zeros/leading_zeros/trailing_zeros`、`rotate_left/rotate_right`、
`pow`、`div_euclid/rem_euclid` 和有符号整数的 `abs`。`neg/abs/pow` 分别提供适用的
`checked_*`、`wrapping_*`、`saturating_*` 与 `overflowing_*` 形式；幂和旋转量使用 `u32`。
普通 `pow/abs/div_euclid/rem_euclid` 在溢出或除零时报告运行时错误。

每个整数类型提供 `MIN`、`MAX` 和返回 `u32` 的 `BITS` 关联常量，并支持
`swap_bytes/reverse_bits`。左移和右移可显式选择 `checked_shl/shr`、`wrapping_shl/shr` 或
`overflowing_shl/shr`；移位量统一使用 `u32`，checked 形式在移位量不小于位宽时返回 `None`。

`f32` 和 `f64` 提供 `is_nan/is_infinite/is_finite/is_normal` 与符号判断，支持
`floor/ceil/round/trunc/fract`、`abs/signum/copysign`、`sqrt/recip`、`ln/log2/log10/exp/exp2/powf/powi`、`min/max/clamp`、
`mul_add`、`to_f32/to_f64` 以及 IEEE-754 位表示互转（`f32::to_bits -> u32` / `f32::from_bits(u32)`、`f64::to_bits -> u64` / `f64::from_bits(u64)`）。`powi` 的指数类型为 `i32`；`clamp` 的边界包含 NaN 或 `min > max` 时报告运行时错误。浮点类型还提供
`MIN/MAX/EPSILON/MIN_POSITIVE/NAN/INFINITY/NEG_INFINITY` 关联常量。

`nil` 是保留的迁移错误，不能作为值使用：

```rust
let value = nil;
// error: `nil` has been removed; use `None` with an `Option<T>` type
```

## 字符串切片 `&str` 与拥有型 `string`

Rils 采用 Rust 风格的字符串分层：

- **默认字符串字面量为静态 `&str`**：`"hello"`、模块 `const`/`static` 中的字符串以及从静态 `&str` 切片得到的子串（如 `"  hi  ".trim()`）均具有静态来源，属于 `Copy + Clone`，可直接用于顶层绑定、`const`/`static`、`match` 模式、函数返回值（如 `Result<T, &str>`）与闭包捕获，全程零堆分配。
- **`str` 为 unsized 切片类型**：只能通过 `&str` 使用，禁止直接声明裸 `str` 值/参数、`&mut str`、在值位置或可变借用位置解引用 `*s`/`&mut *s`，也禁止在非泛型 `struct`/`enum` 中直接声明 `&str` 字段（允许在 `impl Deref` 关联类型值 `type Target = str;` 与 trait 约束 `Deref<Target = str>` 中书写，且允许对实现 `Deref<Target = str>` 的值执行共享借用解引用 `&*s`）。
- **拥有型 `string`**：需要堆上独立拥有或就地修改时使用 `string`，通过 `"lit".to_string()`、`string::from("lit")`、`string::new()`、`string::with_capacity(n)` 或 `format!(...)` 构造；提供 `as_str(&self) -> &str`、容量管理（`capacity`、`reserve`、`shrink_to_fit`）、安全 UTF-8 字符边界修改（`push`、`push_str`、`pop`、`truncate`、`insert`、`insert_str`、`remove`、`split_off`、`retain`、`clear`；非字符边界或越界索引返回运行时错误而不 panic）、`clone(&self) -> string` 与消费式拼接 `string + &str`（也支持 `string + &other_string`）。
- **通过 `Deref<Target = str>` 统一转发与隐式强制**：`string` 实现 `core::ops::Deref<Target = str>`，与用户自定义 `Deref<Target = str>` 类型及 `Box<string>` 共用同一套自动解引用链路，`core::str::str` 上的所有只读与切片方法（`len`、`is_empty`、`contains`、`starts_with`、`ends_with`、`find`、`rfind`、`trim`/`trim_start`/`trim_end`、`strip_prefix`/`strip_suffix`、`split_once`/`rsplit_once`、`get(start..end)`、`as_bytes`、`split`/`rsplit`/`split_whitespace`/`lines`/`chars`/`char_indices`/`bytes`/`match_indices`、`is_char_boundary`/`floor_char_boundary`/`ceil_char_boundary`、`parse`、`replace`/`repeat`/`to_lowercase`/`to_uppercase`/`to_string`）均通过 `Deref` 对 `&str`、拥有型 `string` 及 `Box<string>` 统一可用；`&string` 在参数、带标注 `let`、赋值、返回及 `string + &str` 位点自动强制为 `&str`；`string` 与 `&str` 支持直接 `==`/`!=`/`<`/`<=`/`>`/`>=` 比较。
- **来源与借用检查**：从局部 `string` 借出的 `&str` 或 `&[u8]`（如 `owned.as_str()`、`&*owned`、`owned.as_bytes()`、`owned.trim()`、`owned.split(",")`、`owned.rsplit(",")`、`owned.match_indices("a")`）遵循词法借用与 NLL 规则，不能从定义函数返回或被闭包捕获，存活期间禁止修改或移动原 `string`（静态字面量如 `"abc".as_bytes()` 具有静态来源，可返回）；`strip_prefix`/`strip_suffix`/`split_once`/`rsplit_once`/`split`/`rsplit`/`match_indices` 的结果仅依赖 receiver 的借用来源，不受临时 pattern 实参作用域限制。

### 字符串/字符转义与原始字符串

普通字符串字面量 `"..."` 与字符字面量 `'...'` 共用以下转义序列：

- 常用单字符转义：`\n`、`\r`、`\t`、`\0`（NUL）、`\\`、`\'`、`\"`。字符串内可直接书写未转义的 `'`（`"'"`），字符字面量内可直接书写未转义的 `"`（`'"'`）。
- 7 位 ASCII 八进制转义：`\0`～`\177`（贪婪读取 1～3 位八进制数字 `0`～`7`，范围 `0o0..=0o177`，例如 `"\033[91mred\033[0m"`、`'\033'` 表示 ANSI ESC `0x1B`，`\0` 仍表示 NUL；超过 `\177` 会报词法错误）。
- 7 位 ASCII 十六进制转义：`\xNN`（固定 2 位十六进制，范围 `0x00..=0x7F`；非 ASCII 字符请使用 `\u{...}`）。
- Unicode 标量值转义：`\u{...}`（1～6 位十六进制，允许在首个十六进制数字后使用 `_` 分隔，例如 `'\u{1_F600}'`、`"中\u{4E2D}"`；拒绝空花括号、前导 `_`、超过 6 位、代理区 `0xD800..=0xDFFF` 以及大于 `0x10FFFF` 的码点）。
- 行尾续行转义（仅限普通字符串）：行尾反斜杠 `\` 紧接换行（LF 或 CRLF）会吞掉换行及其后连续的 ASCII 空白字符（空格、`\t`、`\n`、`\r`）；字符字面量不支持续行转义。

原始字符串字面量使用 `r"..."` 或带任意数量（至多 255 个）`#` 定界符的 `r#"..."#` / `r##"..."##`：

```rust
let path = r"C:\Users\rils\";
let json = r#"{"name": "Rils", "ok": true}"#;
let nested = r##"contains "# and ""##;
let joined = "hello \
    world";
```

- 原始字符串内容按字面保留，不解析任何反斜杠转义或续行；多行普通字符串与原始字符串中的源码 CRLF（`\r\n`）统一规范为 `\n`。
- 原始字符串同样生成静态 `&str`，可直接用于 `const`/`static`、`match` 模式、`format!`/`println!` 等格式化模板以及宏 `:lit` 片段；独立的 `r` 标识符（如 `let r = 1;`、`r + 1`）不受影响。

## 单元类型

空代码块、没有返回值的函数、带分号的表达式和 `while` 循环产生 `()`：

```rust
fn log(message: &str) -> () {
    println!("{}", message);
}

let result: () = log("hello");
```

`()` 不表示缺失值，也不能作为条件使用。

## Option

`Option<T>` 是内置的参数化类型：

```rust
let present: Option<i32> = Some(42);
let missing: Option<i32> = None;
```

`None` 本身没有足够信息推断 `T`，因此变量初始化为 `None` 时必须标注类型：

```rust
let missing = None;
// error: cannot infer the element type; declare it as Option<T>
```

普通变量不能在之后被赋值为 `Option`：

```rust
let mut count = 1;
count = None;
// error: declare the variable as Option<T>
```

`Some(value)` 可以推断元素类型：

```rust
let inferred = Some(42); // Option<i32>
```

当前内置操作如下：

| 构造与方法 | 结果 |
| --- | --- |
| `Some(value)` | 构造包含值的 Option |
| `None` | 不包含值的 Option |
| `option.is_some()` / `option.is_none()` | 判断是否包含值或为空（共享借用，不移动） |
| `option.is_some_and(fn)` | 消费 `self`，存在值且谓词返回 `true` 时为 `true`（`None` 短路不执行回调） |
| `option.as_ref()` / `option.as_mut()` | 词法借用转为 `Option<&T>` / `Option<&mut T>`，不移动非 `Copy` 值，遵守独占可变借用、NLL 释放与防逃逸规则 |
| `option.unwrap()` | 取出值，`None` 时产生错误 |
| `option.unwrap_or(fallback)` | 取出值或返回同类型默认值 |
| `option.unwrap_or_else(fn)` | 仅在 `None` 时惰性调用回调计算默认值 |
| `option.unwrap_or_default()` | 取出值，或在 `None` 时返回 `T::default()`（要求 `T: Default`） |
| `option.expect(message)` | 取出值，`None` 时使用给定的 `&str` 消息报错（支持字面量与 `&string` 自动强制） |
| `option.take()` | 移出值并将原 Option 置为 `None` |
| `option.or(other)` / `option.xor(other)` | 选择备用 Option 或仅保留恰好一个 `Some` |
| `option.replace(value)` | 替换值并返回替换前的 Option |
| `option.map(fn)` | 仅对 `Some` 中的值执行转换 |
| `option.map_or(default, fn)` / `option.map_or_else(default_fn, fn)` | 对 `Some` 应用转换，对 `None` 返回默认值或惰性计算默认值 |
| `option.ok_or(error)` / `option.ok_or_else(fn)` | 将 `Option<T>` 转为 `Result<T, E>`（`ok_or_else` 仅在 `None` 时构造错误） |
| `option.and_then(fn)` | 仅对 `Some` 调用返回 Option 的函数，并展平结果 |
| `option.or_else(fn)` | 仅对 `None` 调用零参数备用函数 |
| `option.filter(fn)` | 以 `&T` 调用谓词，仅在返回 `true` 时保留 `Some` |
| `option.copied()` / `option.cloned()` | 对 `Option<&T>` / `Option<&mut T>` 分别按 `T: Copy` 或 `T: Clone` 转为 `Option<T>` |
| `option.flatten()` | 将 `Option<Option<T>>` 展平为 `Option<T>` |
| `option.transpose()` | 将 `Option<Result<T, E>>` 转置为 `Result<Option<T>, E>` |
| `option.zip(other)` | 两侧均为 `Some` 时返回 `Some((left, right))`，否则返回 `None` |

Option/Result 的消费式方法遵守显式所有权，非 Copy 内容无需 Clone 即可移出。

原生组合值的 Display/Debug 直接读取借用视图，不因输出而移动或复制 payload。
嵌套字符串在 Debug 输出中保留引号；含非 Clone 字段的记录和 Vec 也可沿字段视图输出。
标准库注册各类型的格式化操作，未登记格式化的原生叶子显示其类型占位。

原生 Option/Result、记录、enum 和 Vec 的相等比较直接读取活动负载及字段视图，
不为比较重建旧值或复制内容。Vec 逐项比较并保留元素顺序；Vec、数组和切片的
`contains(&value)` 要求元素实现 `PartialEq`，按顺序调用元素的相等方法，在找到匹配项时停止。
查询借用原元素与查询值，非 Copy、非 Clone 的记录也可作为查询参数；引用元素比较被引用的值。
数值比较由标准库生成注册，保留 NaN 不等于自身、正负零相等的浮点规则。比较不增加隐式 Clone，
比较操作数按借用读取；其他表达式实参仍遵守现有所有权规则。比较方法中的错误、无法读取的已移出字段或缺少比较注册的叶子明确报错。

`Option::take/replace` 支持局部变量、结构体字段及集合元素中的 Option，并通过原生路径
写回；独占可变借用通过 NLL 最后使用点释放与 reborrow 支持顺序写入，有存活子引用时不能替换父 Option。

Option 不参与隐式真值转换。推荐使用模式匹配：

```rust
match user {
    Some(value) => println!("{}", value),
    None => println!("not found"),
}
```

直接写 `if user` 会产生运行时错误。简单表达式可以使用 `user.is_some()`、`user.is_none()`、`user.unwrap()` 或 `user.unwrap_or(default)`。

### Result 与错误传播

`Result<T, E>` 是内置的成功/失败类型，使用 `Ok(value)` 和 `Err(error)` 构造：

```rust
fn load(success: bool) -> Result<i32, &str> {
    if success { Ok(42) } else { Err("load failed") }
}
```

可以用 `Ok(pattern)` / `Err(pattern)` 解构，也可以使用方法
`value.is_ok()`、`value.is_err()`、`value.unwrap()`、`value.unwrap_or(default)`。`is_ok()` 与 `is_err()` 共享借用变量，
不会移动 Result；`unwrap()` 与 `unwrap_or()` 消费接收者。

旧全局函数 `unwrap(value)`、`unwrap_or(value, default)` 及其 `core::option` / `core::result`
导出已移除，分别迁移为 `value.unwrap()`、`value.unwrap_or(default)`。方法调用保留 Option 或 Result
的声明身份，不按同名方法猜测接收者类型。

也可以使用声明类型限定的方法路径，例如 `Option::unwrap(value)`、
`Result::map(value, transform)` 或 `core::result::Result::unwrap(value)`；
接收者作为第一个参数，解释器与字节码使用同一声明和实现。

Result 还提供 `expect(message: &str)`、`expect_err(message: &str)`（均接受 `&str` 字面量与自动强制的 `&string`）、`ok`/`err`/`unwrap_err`、`as_ref`/`as_mut`（词法借用转为 `Result<&T, &E>` / `Result<&mut T, &mut E>`）、`unwrap_or_else`/`unwrap_or_default`（要求 `T: Default`）、`copied`/`cloned`（针对 `Result<&T, E>` / `Result<&mut T, E>`，分别要求 `T: Copy` / `T: Clone`）、`flatten`（针对 `Result<Result<T, E>, E>`）、`transpose`（针对 `Result<Option<T>, E>`）、`is_ok_and`/`is_err_and`，以及拥有型高阶方法 `map`/`map_or`/`map_or_else`/`map_err`/`and_then`/`or_else`。`map`/`map_or`/`and_then`/`is_ok_and` 只在 `Ok` 分支调用转换或谓词，`map_err`/`or_else`/`unwrap_or_else`/`is_err_and` 只在 `Err` 分支调用回调，`map_or_else` 仅执行匹配分支的回调；未选中的回调不会执行。方法级泛型会从回调参数和返回类型推断，例如 `Result<i32, string>.map(fn(i32) -> usize)` 的结果是 `Result<usize, string>`。

`?` 只能在函数内使用。操作数为 `Ok(value)` 时表达式结果是内部值；操作数为 `Err(error)`
时立即从当前函数返回错误分支，后续表达式不会执行。传播只保留错误类型，成功类型由当前函数的
返回标注决定，因此 `Result<string, E>` 可以在返回 `Result<(), E>` 的函数中使用 `?`：

```rust
fn add_two(success: bool) -> Result<i32, &str> {
    let value = load(success)?;
    Ok(value + 2)
}
```

当操作数的错误类型 `E_in` 与当前函数声明的返回错误类型 `E_out` 不一致时，`?` 会自动查找并调用
`<E_out as core::convert::From<E_in>>::from` 进行转换（支持用户自定义 `impl From`、数值无损拓宽以及标准库内置实现，包括 `From<&str> for string`、`From<std::io::Error> for string` 与 `From<std::env::VarError> for string`）；同类型传播则继续走单指令快路径。顶层使用 `?`、对非 Result 使用 `?`，或 `E_out` 未实现 `From<E_in>` 都会在静态检查阶段报错。

## 类型标注

变量、参数和返回值支持可选类型标注：

```rust
let mut count: i32 = 0;

fn find_positive(value: i32) -> Option<i32> {
    if value > 0 {
        Some(value)
    } else {
        None
    }
}
```

标注会在以下位置执行运行时校验：

- 变量初始化
- 可变变量赋值
- 函数参数传递
- 函数返回
- `Option<T>` 和 `Result<T, E>` 内部值

没有标注的绑定会从初始化值和后续受约束用法推断类型，但 Option 与普通值之间不会隐式转换。`Some(value)` 创建的变量会保留推断出的 `Option<T>` 类型。
