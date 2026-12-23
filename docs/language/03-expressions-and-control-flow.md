# 表达式与控制流

[← 返回语言手册目录](README.md)

`<`、`<=`、`>`、`>=` 要求左操作数实现对应右侧类型的 `PartialOrd<Rhs>`，分别调用其 `lt`、`le`、`gt`、`ge` 方法并借用操作数，比较后仍可使用非 Copy 值。默认方法基于 `partial_cmp`；返回 `None` 表示不可比较，四种默认运算结果均为 `false`，例如浮点数与 `NaN` 比较。同型泛型比较声明 `T: PartialOrd`，异型比较声明 `T: PartialOrd<U>`；该约束同时提供 `PartialEq<U>`。`==` 和 `!=` 要求 `PartialEq<Rhs>`，分别调用 `eq` 和 `ne`，默认 `ne` 取反 `eq`。用户结构体和枚举可显式实现或派生 `PartialEq`；组合值比较递归调用元素的实现。

二元算术与位运算遵循 `core::ops` 的声明，结果类型来自实际 impl 的 `Output`，泛型函数需要相应约束：

| 运算符 | Trait | 方法 |
| --- | --- | --- |
| `+` | `Add<Rhs = Self>` | `add(self, rhs)` |
| `-` | `Sub<Rhs = Self>` | `sub(self, rhs)` |
| `*` | `Mul<Rhs = Self>` | `mul(self, rhs)` |
| `/` | `Div<Rhs = Self>` | `div(self, rhs)` |
| `%` | `Rem<Rhs = Self>` | `rem(self, rhs)` |
| `&` | `BitAnd<Rhs = Self>` | `bitand(self, rhs)` |
| `|` | `BitOr<Rhs = Self>` | `bitor(self, rhs)` |
| `^` | `BitXor<Rhs = Self>` | `bitxor(self, rhs)` |
| `<<` | `Shl<Rhs = Self>` | `shl(self, rhs)` |
| `>>` | `Shr<Rhs = Self>` | `shr(self, rhs)` |

这些二元运算消费两侧操作数，非 Copy 值不能在运算后继续使用。数值的 `a + b`、`a.add(b)`、`a & b`、`a.bitand(b)` 和 `<i32 as Add>::add(a, b)` 等写法执行相同标准库方法体；混合数值类型需要显式转换。按位运算 `&`、`|`、`^` 适用于全部 12 种整数类型以及 `bool`（非短路），移位运算 `<<`、`>>` 适用于全部 12 种整数类型且右侧移位量统一为 `u32`（无后缀右侧整数字面量自动推导为 `u32`，如 `1u64 << 3`；移位量达到或超过左侧位宽时按检查算术报 `integer overflow`，有符号右移执行算术右移、无符号右移执行逻辑右移）；浮点数不支持位运算与移位。整数溢出、整数和浮点除零（包括余数及负零除数）返回执行错误，浮点 NaN、无穷和有符号零保持 IEEE-754 行为。拥有型 `string` 实现 `Add<&str>`，`string + &str`（也接受 `string + &other_string`）消费左侧 `string` 并借用右侧切片；字面量拼接请使用 `format!(...)` 或 `"a".to_string() + "b"`。自定义固有方法仍优先于同名 trait 方法，运算符始终选择对应 trait。

单目 `-value` 调用 `core::ops::Neg::neg(self)`，`!value` 调用 `core::ops::Not::not(self)`，结果均来自实现的 `Output`。有符号整数与浮点支持 Neg，无符号整数不支持；bool 的 Not 返回逻辑反值，全部整数的 Not 返回同宽度按位反值，浮点不支持 Not。例如 `!0u8 == 255u8`、`!0i16 == -1i16`。整数最小值取负报溢出，浮点取负保留 NaN、无穷及正负零的符号语义。这两种操作消费操作数；自定义非 Copy 值运算后不能继续使用，泛型函数须声明相应 trait 约束。

```rils
fn invert<T: Not>(value: T) -> T::Output { !value }
let bits: u8 = invert(0u8);
assert!(bits == 255u8 && !false);
assert!((-20i32) == 20i32.neg());
assert!(<i16 as Neg>::neg(20i16) == -20i16);
```

## 表达式与分号

代码块最后一个没有分号的表达式是该块的值：

```rust
let value: i32 = {
    let left = 20;
    let right = 22;
    left + right
};
```

分号丢弃表达式的值，并让该语句产生 `()`。

运算符从高到低为：

1. 函数调用 `f(x)`、成员访问 `value.field` 和索引 `value[index]`
2. 后缀错误传播 `?`
3. 一元运算 `!`、`-`、`&`、`&mut`、`*`
4. 类型转换 `as`
5. `*`、`/`、`%`
6. `+`、`-`
7. `<<`、`>>`
8. `&`
9. `^`
10. `|`
11. `<`、`<=`、`>`、`>=`
12. `==`、`!=`
13. `&&`
14. `||`
15. 区间 `..`
16. 赋值 `=`

不同具体数值类型之间不会隐式转换；整数与浮点数混合计算前必须使用明确的转换入口。拥有型 `string` 可通过 `string + &str` 连接（或使用 `format!(...)` 格式化拼接）。整数运算检查溢出，除数为零产生运行时错误。

## 控制流

`if` 是表达式：

```rust
let label = if score >= 60 {
    "pass"
} else {
    "fail"
};
```

没有 `else` 且条件为假时结果为 `()`，而不是 `None`。

`if let` 与 `while let` 用于按模式条件执行分支或循环，支持 `else if let` / `else if` / `else` 链以及模式内 `mut` 绑定：

```rust
let label = if let Some(n) = opt {
    n
} else if let Ok(v) = res {
    v
} else {
    0
};

while let Some(item) = stack.pop() {
    println!("{}", item);
}
```

```rust
let mut index = 0;
while index < 3 {
    println!("{}", index);
    index = index + 1;
}
```

`for` 通过内置的 `Iterator` / `IntoIterator` trait 工作。可迭代值会先调用
`into_iter(self)`（如果实现了 `IntoIterator`），随后循环调用迭代器的
`next(&mut self)`，直到得到 `None`：

```rust
let mut total = 0;
for value in Range { current: 1, end: 4 } {
    total = total + value;
}
```

循环变量在每次迭代的新局部作用域中创建。`for` 循环头支持任意不可反驳模式解构与 `mut` 绑定（例如 `for (k, v) in map.iter()`、`for (i, x) in vec.iter().enumerate()`、`for Point { mut x, y } in points`、`for mut i in 0..5`）。

两个相同具体整数类型的值之间可以使用半开区间语法 `start..end`。结果是内置 `Range<T>`，实现了
`Iterator<Item = T>`，包含起点、不包含终点：

```rust
let mut total = 0;
for value in 0..5 {
    total = total + value;
}
// total == 10
```

区间两端必须是同一种整数类型；起点大于或等于终点时产生空区间。
也可以通过 `Range::from_bounds(start, end)` 构造相同的区间；`range.current()` 返回当前游标，
`clone()` 得到独立的迭代状态，`==` 比较当前游标与终点。支持的具体实例来自标准库声明。
`1..3` 的类型是 `Range<i32>`；显式指定其他整数类型时，泛型参数也会保留，例如
`1u8..3u8` 的类型是 `Range<u8>`。

`if` 与 `while` 的条件必须为 `bool`。数字、字符串、函数、`()`、`Option` 等值不会
进行隐式真值转换，以避免把“没有结果”或“可选值”静默解释为条件。

`loop` 创建无限循环，使用 `break` 退出、`continue` 开始下一次迭代。`break value` 会成为
循环语句的结果，因此可以通过块表达式接收：

```rust
let answer = {
    loop {
        break 42;
    }
};
```

`while` 和 `for` 同样支持 `break value` 与 `continue`。循环控制采用词法作用域，不能从循环中
声明的嵌套函数跨越函数边界。

## 错误与空值传播（`?`）

后缀 `?` 只能在函数体内使用，并要求操作数类型与当前函数返回类型同属 `Result` 或同属 `Option`（禁止混用 `Option` 与 `Result`）：

- 在返回 `Result<U, E_out>` 的函数中，对 `Result<T, E_in>` 使用 `?` 会在 `Ok(v)` 时解包出 `v`，在 `Err(e)` 时提前返回 `Err`；当 `E_in != E_out` 时要求 `E_out: From<E_in>` 并自动转换错误值。
- 在返回 `Option<U>` 的函数中，对 `Option<T>` 使用 `?` 会在 `Some(v)` 时解包出 `v`，在 `None` 时提前返回 `None`。
- 对非 `Result`/`Option` 值使用 `?`、在函数外使用 `?`，或在返回 `Option`/`()`/普通类型的函数中对 `Result` 使用 `?`（以及反之），均会在静态检查与编译阶段直接报错。
