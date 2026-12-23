# 函数与闭包

[← 返回语言手册目录](README.md)

## 函数与闭包

省略参数或返回类型时，函数体必须提供足够的类型信息。检查器会合并显式 `return` 和块末尾表达式的类型，即使函数尚未被调用，也会报告未解出的类型。例如，只有递归调用的 `fn recurse() { recurse() }` 需要补写返回类型。

struct、enum、trait、impl、类型别名、模块和 use 是模块级声明；函数是唯一允许出现在函数体或
普通块中的声明，作为词法闭包使用。除此之外，表达式位置也直接支持 Rust 风格的匿名闭包表达式。

### 匿名闭包表达式

匿名闭包支持无参、多参、尾随逗号、显式参数/返回类型标注、`mut` 参数、单表达式体、块体以及 `move` 所有权捕获：

```rust
let zero = || 42;
let add: fn(i32, i32) -> i32 = |a, b| a + b;
let explicit = |x: i32| -> i32 {
    let y = x * 2;
    y + 1
};
let mut_param: fn(i32) -> i32 = |mut x| {
    x = x + 1;
    x
};
```

当匿名闭包作为回调传入函数/方法或绑定到带函数类型标注的 `let` 时，未标注的参数和返回类型会自动从调用上下文推导（`rils-analyzer` 同步显示参数 inlay hints）：

```rust
fn to_args(items: &[&str]) -> Vec<string> {
    items.iter().map(|item| item.to_string()).collect()
}

let nums = vec![1, 2, 3, 4];
let sum = nums.iter().fold(0, |acc, x| acc + *x);
```

独立出现且函数体与上下文均无法推导出参数类型时（如 `let f = |x| x;`），静态检查会报错，需要补充参数类型或目标函数签名。

匿名闭包的捕获语义按实际使用的自由变量分别检查：

- **非 `move` 闭包**：只读捕获推断为 `Fn`，修改外层 `mut` 绑定推断为 `FnMut`，消费非 `Copy` 绑定推断为 `FnOnce`；无捕获的匿名闭包可直接作为 `fn(...) -> ...` 使用。
- **`move` 闭包（`move |...| ...` / `move || ...`）**：在闭包创建时将捕获的非 `Copy` 外层绑定移入闭包自有存储（外层随后不可再使用），对 `Copy` 值则在创建时复制快照，与外层后续修改互不影响；适合返回逃逸当前作用域的闭包或在循环中构造彼此独立的闭包。
- **引用捕获限制**：与局部 `fn` 不同，匿名闭包仅按实际捕获的变量检查引用限制，因此外层作用域存在未捕获的 `&T` / `&[T]`（如参数 `items: &[&str]`）不会阻止使用无引用捕获的匿名闭包；但任何闭包仍禁止捕获局部引用（静态 `&str` 字面量允许捕获）。
- 闭包体与外层循环隔离，闭包内不能对外部循环使用 `break` / `continue`；闭包内的 `return` 与 `?` 仅作用于该闭包自身。

保存已有函数值、接收函数参数或接收其他作用域返回的闭包，不会捕获当前作用域，
因此可以在同一作用域创建局部引用或接收引用返回：

```rust
{
    let get = RefCell::<i32>::borrow_mut;
    let cell = RefCell::new(1);
    let first = get(&cell);
    let second = get(&cell);
    *first = 42;
    assert!(*second == 42);
}
```

当前局部 `fn` 声明会保留声明处及其父作用域的词法环境，即使函数体没有使用其中所有绑定。
因此，已有可见引用时不能声明局部函数，声明后也不能向这些被保留的作用域引入引用。
分支或循环中声明的函数同样参与检查；复制函数值或将其存入容器不会解除这一限制。
函数值返回的引用仍不能越过来源的作用域。

消费式方法（`self` receiver）可绑定为函数值，例如 `let finish = item.finish; finish()`。
绑定时移入 receiver；若 receiver 不是 Copy，该函数值也不是 Copy，不能通过 Clone 共享其所有权。
它可以先存入 tuple，再移动取出调用。捕获局部引用的借用方法值仍受引用捕获限制。

enum 的 tuple 变体可以作为构造函数值使用，例如 `let make = Message::Text; make("hello".to_string())`（当字段类型为 `string` 时；若字段为泛型参数也可直接传入 `&str`）。
调用会移入负载，unit 变体仍直接表示一个 enum 值。

### 标准库与宿主函数值

标准库和已声明签名的宿主函数可以保存、作为回调传递或从函数返回；`use` 别名、模块内
导入及跨文件函数返回保留原函数身份。解释器、VM 和加载后的字节码均支持，例如：

```rust
let read = std::fs::read_to_string;
let result = read("data.txt");
```

字节码中的函数值仍保留原来的宿主导入及 capability 要求。宿主必须提供匹配签名的绑定，
并授权相应能力；把函数存入变量或容器不会绕过链接检查。

可变参数函数需要由类型上下文确定固定签名。同一导入别名可以在不同取值处使用不同签名：

```rust
use std::io::println as line;
let plain: fn(&str) -> () = line;
let formatted: fn(&str, i32) -> () = line;
plain("ready");
formatted("value:{}", 42);
```

Host Contract 提供重载时，编译器按完整函数签名选择唯一候选，包括参数和返回类型；
没有匹配项、有歧义或无法确定固定签名时，在函数路径处报告诊断。已取出的函数值具有固定
签名，后续调用不会按实参重新选择重载。

标准库和宿主函数可以通过 `pub use` 重导出，再保存、传参或返回。跨文件别名、模块别名和
通配重导出保留原函数身份、签名与 capability；宿主重载集合在具体调用或函数值上下文中选择，
不会因重导出而退化为另一个无类型的入口。示例见[模块、可见性与 Prelude](08-modules-and-standard-library.md#模块可见性与-prelude)。

### 函数体与类型

内建数值方法查找会沿嵌套引用解析目标类型。标准库方法返回的 `Self` 保留 receiver 类型，关联构造函数则从实参推导泛型参数；例如 `let mut next = range.clone()` 和 `let owner = core::rc::Rc::new(value)` 通常无需额外类型标注。

函数体最后一个无分号表达式是隐式返回值，也可以使用 `return`：

```rust
fn absolute(value: i32) -> i32 {
    if value < 0 {
        return -value;
    }
    value
}
```

声明为 `Option<T>` / `Result<T, E>` 的函数返回值在子类型布局可解析时使用组合原生存储；泛型参数可从调用实参确定，即使返回的是 `None` 或 `Err`。`return`、`?`、`match`、回调组合器及迭代器返回的非 Copy 内容继续按所有权移动，无需隐式 Clone。引用与函数值已有原生叶子布局；引用返回仍受来源和词法作用域限制。

嵌套函数捕获声明位置的环境：

```rust
fn make_counter() {
    let mut count: i32 = 0;

    fn next() -> i32 {
        count = count + 1;
        count
    }

    next
}
```

函数类型使用 `fn(参数类型...) -> 返回类型`，箭头右结合：

```rust
fn make_value() -> fn() -> i32 {
    fn value() -> i32 {
        42
    }
    value
}

let getter: fn() -> i32 = make_value();
let result: i32 = getter();
```

因此 `make_value` 的完整类型是 `fn() -> fn() -> i32`。调用一次得到
`fn() -> i32`，再次调用得到 `i32`。没有显式返回标注时，分析器会从尾表达式和
`return` 推导签名；函数作为变量、参数或返回值时仍保留该信息。

泛型调用保留从实参确定的类型参数，参数 move 后仍可用于构造泛型 struct/enum。
返回的嵌套函数也保留这些词法类型信息；之后调用时，泛型 unit 变体或零字段记录仍具有正确的具体类型。

旧的 `function` 类型继续表示“可以调用，但参数和返回类型未知”的函数值，主要用于
原生函数和兼容已有代码。新代码应优先使用精确的 `fn(...) -> ...`。

需要给回调加泛型约束时，可用 `FnOnce<Args, Output>`、`FnMut<Args, Output>` 或
`Fn<Args, Output>`。三者分别表示允许消费捕获值、允许修改捕获值、只读调用；
`Args` 是参数 tuple，零参数写为 `()`，单参数写为 `(T,)`。详情见
[Impl、泛型与 Trait](06-impl-generics-and-traits.md)。

函数值可以存入采用原生组合布局的 `Option<fn(...) -> ...>`、`Result<fn(...) -> ..., E>`、
`Vec<fn(...) -> ...>` 和泛型字段。移入、移出或复制函数句柄保留同一调用目标与捕获状态；
不会复制闭包的捕获环境。引用不能被闭包捕获，这一限制仍然适用。

标准库 Option/Result 的 `map`、`map_err`、`and_then` 和 `or_else` 可接收具有匹配
`fn(...) -> ...` 签名的 Rils 函数或闭包。`Option::filter` 接收 `fn(&T) -> bool`，
只在有值时以共享引用调用谓词。解释器和字节码 VM 都会在当前调用上下文中
执行回调，因此捕获值、运行错误的位置以及执行预算会沿用调用方的语义。
回调参数和返回值按所有权移动，用户 struct/enum 无需实现 Clone；共享谓词不会复制负载。
原生输出保留所有泛型实参，即使 `None` 或 Result 的另一分支使回调未执行，
仍须能从签名和调用上下文推导完整输出类型；缺失类型或布局会报错。

导出的自由函数也能通过标准库声明接收回调。`core::ops::apply_twice(value, callback)`
按顺序调用两次 `fn(T) -> T`，可用于带可变捕获状态的闭包；
`core::ops::combine(left, right, callback)` 接收两个参数的回调；
`core::ops::chain(first, value, second)` 依次执行两个回调。回调可以处在普通参数之前
或之后，参数类型与结果类型从调用处推断。解释器、字节码 VM 和加载后的字节码
使用同一份导出声明与原生桥接。
