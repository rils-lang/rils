# Struct、Enum 与集合

空集合可从后续方法实参推导元素类型，例如 `let mut values = Vec::new(); values.push(42i32);`。内层同名变量独立推导；冲突的元素类型会报错。完整路径构造（如 `std::collections::BinaryHeap::new()`）同样接受绑定的类型标注。

通用拥有型迭代器使用 `Iter<T>`，通过 `Iterator` trait 提供 `map`、`filter`、`rev`、`collect`、`collect_vec` 等默认方法。字节码中的普通函数、绑定方法和捕获函数保留回调签名，泛型返回类型可由回调确定。

原生 `Option<T>` / `Result<T, E>` 的嵌套字段和模式绑定保留具体类型及原生存储。
拥有型模式先确认整条分支匹配成功，再移动绑定的非 Copy 负载；借用模式保持原对象的引用。
`?` 只传播错误分支，按当前函数返回声明建立目标 Result，例如
`Result<i32, Error>` 的 Err 可以传播到返回 `Result<string, Error>` 的函数。
`is_some/is_none/is_ok/is_err` 只读取标签，不要求负载实现 Clone。
用户 struct/enum 的 Copy 仍须显式实现，字段均为 Copy 不会自动赋予该能力。

函数返回的结构体可以直接读取字段，例如 `make().item.number` 或 `make().pair.1`。每条访问链只执行一次 `make()`。读取拥有型结构体的 Copy 字段会复制字段值，读取非 Copy 字段会将其移出。数组索引仍遵循元素的 Copy 限制。

通过引用取出值（包括 `*reference`）只允许 Copy 类型。字符串、集合和 RefCell 内的非 Copy 负载不会因为被借用而隐式克隆；观察时使用借用方法，需要独立副本时显式调用 `.clone()`，修改字段时通过可变引用写回。

`Some` 和 `None` 必须能确定完整的元素类型，构造失败不会回退为无类型的值。
类型标注、数组其他元素、比较另一侧、if 分支或方法实参可提供上下文，例如
`let absent: Option<i32> = None;` 和 `None.xor(Some(42))`。
独立的 `None` 或仅调用 `None.is_none()` 无法确定元素类型，会报错；请先提供类型标注。

`Ok` / `Err` 同样需要完整的 `Result<T, E>`，包括当前未激活的分支类型。类型可来自绑定、函数返回声明、if/match 的其他分支、泛型实参或 `?` 所在函数的返回类型；函数未写返回标注时也可从成功和错误分支共同推断。构造直接消费负载进入原生存储，不要求负载实现 Clone。无其他上下文的 `Ok(42)` 无法确定 `E`，`Err("missing")` 无法确定 `T`，都会报错。

```rust
let success: Result<i32, &str> = Ok(42);
let failure: Result<i32, &str> = Err("missing");
fn choose(flag: bool) {
    if flag { Ok(42) } else { Err("missing") }
}
```

[← 返回语言手册目录](README.md)

## Struct

Struct 可以使用命名字段，也可以声明为不保存状态的单位结构体：

```rust
struct Point {
    x: f64,
    y: f64,
}

let mut point: Point = Point {
    x: 3.0,
    y: 4.0,
};
// 同名局部变量可使用字段初始化简写（结构体与记录枚举变体均支持）：
let x = 1.0;
let y = 2.0;
let short = Point { x, y };

println!("{}", point.x);
point.x = 10.0;

struct Marker;
struct Empty {}
```

命名结构体字段遵循[模块可见性规则](08-modules-and-standard-library.md)。默认或 `pub(self)` 限于定义模块及其子模块，`pub(super)` 和 `pub(in 路径)` 可以向指定的祖先模块开放。`pub(crate)` 允许同一包内的其他模块访问，`pub` 允许依赖方访问。读取、赋值、借用、记录字面量和模式解构都检查字段权限。类型别名和重导出沿用字段声明的权限。

```rils
pub struct Reading {
    pub value: i32,
    pub(crate) timestamp: i64,
    checksum: u32,
}
```

其他模块可以读取 `reading.value`。要让它们创建带私有字段的 `Reading`，可以在定义模块提供公开构造方法。元组的数字字段始终公开，枚举变体的字段随变体一起可见。

`struct Marker;` 和零字段的 `struct Empty {}` 都是不保存字段的零大小名义类型。带字段 Struct
在构造时必须提供所有字段，不能提供未知字段，并且字段值必须符合声明类型。Struct 是名义类型：
字段相同但名字不同的两个 struct 不是同一种类型。
零字段值可写成 `(Marker {})`；括号用于将空记录构造与控制流的空块区分开。

普通 struct 和 enum 构造直接使用具体实例的原生布局；字段按所有权移入，无需 Clone。
外层类型标注会传入嵌套构造，例如 `Holder<i32>` 的 `Option<i32>` 字段可以直接写 `None`。
泛型参数即使没有出现在当前字段或变体中，也属于实例类型；构造时无法确定它的类型会报错，
应添加类型标注或明确的泛型参数。仅有 Copy 字段不自动获得 Copy，仍须显式实现。

字段是 place，可以直接赋值或局部借用。可写性由访问路径上的变量和引用决定：

```rust
let field = &mut point.x;
*field = 42.0;
```

多层字段同样适用，例如 `outer.inner.value = 42`。字段类型在赋值时检查；字段或其内部值
存在活动引用时，不能直接替换该字段。数组和 Vec 元素也使用同一套 place 规则。

### 递归类型与布局

struct 字段和 enum 的所有变体字段都参与内联大小检查，包含泛型包装、tuple、数组、
Option/Result、透明别名以及跨文件声明。以下声明会在静态阶段报错，即使没有构造实例：

```rust
struct Wrap<T> { value: T }
struct Bad { value: Wrap<Bad> }
enum BadEnum { Next(BadEnum), End }
struct Growing<T> { next: Growing<Vec<T>> }
```

检查依据是泛型参数是否实际参与字段的内联布局，有限的 `Wrap<Wrap<i32>>` 合法；
不使用某个参数保存字段的类型，也不会仅因该参数出现递归名称而报错。
外部字节码的完整类型表也接受同一依赖检查，不能通过不使用非法类型或修改 opaque 标记跳过验证。
Rust 宿主直接调用 `RecordLayoutResolver` 时，依赖检查在展开具体字段布局前完成，
只报告所访问声明的问题；解析后作用域内的用户同名类型仍按其实际字段检查。
`Box<T>`、`Rc<T>`、`Weak<T>` 和单值存储包装提供间接布局，例如：

```rust
enum Tree<T> { Leaf(T), Branch(Box<Tree<T>>), Empty }
```

`Box<T>` 实现 `core::ops::Deref<Target = T>` 与 `core::ops::DerefMut`，支持 `*b` 读取 Copy 内容、`*b = value` 原位修改、`&*b`/`&mut *b` 借用以及自动解引用访问内部字段、索引与方法；消费取出所有权使用 `b.into_inner()`。

标准库集合的元素布局按需解析，支持递归 struct/enum、Map 条目和逐层改变泛型参数的类型，
不会为了构造空集合而展开无限的类型族。例如：

```rust
struct Node { value: i32, children: Vec<Node> }
let mut children: Vec<Node> = Vec::<Node>::new();
children.push(Node { value: 42, children: Vec::<Node>::new() });
let mut root = Node { value: 0, children: children };
let child = root.children.pop().unwrap();
child.value
```

固定数组与标准库 sequence 集合使用具体元素布局的连续负载；`Vec<i32>` 相邻元素相距
4 字节，容量为 N 的元素区占 N × 4 字节。字段初始化状态、部分 move 与借用租约放在
拥有者侧，元素不各自包含 `Value` 包装。消费式迭代接管原缓冲区，逐项移出。
这些属于进程内实现，不承诺与 Rust 对应类型 ABI 相同，也不改变 Rils 显式所有权和词法引用规则。
这些大小性质不改变 move、Copy、Clone 或词法引用规则，也不表示运行时能够遍历 opaque 包装内部的子值。

### Tuple、数组与 Vec

Tuple 使用 Rust 风格的语法和数字字段；单元素 tuple 必须保留尾逗号：

```rust
let mut pair: (i32, string) = (42, "answer".to_string());
pair.0 = 43;
let text = pair.1;
```

固定数组类型写作 `[T; N]`。数组字面量既支持元素列表，也支持要求元素为 `Copy` 的重复形式：
旧的 `Array<T>` 名称已移除；原有类型标注应改为包含长度的 `[T; N]`。

```rust
let mut values: [i32; 3] = [10, 20, 30];
values[1] = 21;
let item = &mut values[2];
*item = 31;

let zeroes = [0; 8];
```

函数可用 `&[T]` 借用固定数组或 `Vec<T>` 的元素视图，调用时传入 `&values`；
切片不包含固定长度，也不会移动或复制整个容器。`[T]` 是大小不确定的切片目标，不能直接用作拥有型变量、参数、返回值或字段；只通过词法局部的 `&[T]` / `&mut [T]` 访问。有所有权的可变长序列应使用 `Vec<T>`。

```rust
fn first(values: &[i32]) -> i32 { values[0] }
let values: [i32; 3] = [7, 8, 9];
let result = first(&values);
let tail: &[i32] = &values[1..3];
```

数组 `[T; N]`、`Vec<T>` 与切片 `&[T]`/`&mut [T]` 支持零拷贝区间子切片索引 `&xs[start..end]` 与 `&mut xs[start..end]`（区间起止为 `usize`，无后缀整数字面量自动推导为 `usize`；越界或 `start > end` 返回运行期错误；裸 `xs[start..end]` 按值使用会被静态拒绝）。子切片继续遵循词法借用、独占可变借用与 NLL 规则。

数组和切片可调用 `len()`、`is_empty()`、`contains()`、`get()`、`get_mut()`、`first()`、`first_mut()`、`last()`、`last_mut()`、`subslice(range)`、`subslice_mut(range)`、`split_first()`、`split_last()`、`split_at(mid)`、`iter()`、`iter_mut()` 与 `to_vec()`（要求 `T: Clone`，克隆元素构造新 `Vec<T>`）；切片 `[T]` 还提供底层 `slice(range) -> &[T]` 与 `slice_mut(range) -> &mut [T]`，固定数组 `[T; N]` 还提供 `as_slice() -> &[T]` 与 `as_mut_slice() -> &mut [T]`，`[string]` / `[&str]` 与 `[string; N]` / `[&str; N]` 还提供 `join(separator: &str) -> string`。`contains(&value)` 与 Vec 查询一样要求 `T: PartialEq`，逐项调用相等方法并在匹配后停止。拥有型数组 `[T; N]` 实现消费式 `IntoIterator<Item = T>`；共享/可变切片 `&[T]`、`&mut [T]` 与固定数组引用 `&[T; N]`、`&mut [T; N]`，以及 `&Vec<T>`/`&mut Vec<T>`、`&HashMap<K, V>`/`&mut HashMap<K, V>`、`&BTreeMap<K, V>`/`&mut BTreeMap<K, V>`、`&VecDeque<T>`/`&mut VecDeque<T>`、`&HashSet<T>`、`&BTreeSet<T>` 与 `&BinaryHeap<T>` 均实现了借用式 `IntoIterator`，可直接用于 `for x in &collection` / `for x in &mut collection`（在循环体内遵守词法借用与独占可变借用约束）。

数组和切片的成员分别来自标准库声明，不继承 `Vec` 的成员；`push()`、`clear()`、`truncate()` 等改变长度的方法不可用于数组或切片。固定数组的元素布局和长度保持不变。

数组元素必须同型，索引必须是 `usize`。无后缀整数字面量及由它初始化的绑定可从索引用法推导为 `usize`。索引表达式只复制 `Copy` 元素；非 Copy 元素不能
通过索引移出，但可以通过 `&values[index]` 或 `&mut values[index]` 局部借用。

`Vec<T>` 实现了 `PartialEq`（`T: PartialEq`）、`Eq`（`T: Eq`）、`Clone`（`T: Clone`）、`Hash`（`T: Hash`，长度前缀 + 逐元素哈希，可直接作为 `HashMap`/`HashSet` 键并参与 `#[derive(Clone, Eq, Hash)]`）、`Debug`（`T: Debug`）、`Default`、`IntoIterator`、`FromIterator`、`Extend` 与 `From`，提供常用构造、容量、借用视图与原地算法 API：

- **构造与容量**：`Vec::new()`、`Vec::with_capacity(capacity)`、`vec![...]`、`vec![val; n]`、`len()`、`is_empty()`、`capacity()`、`reserve(additional)`
- **增删与原地重排**：`push(value)`、`pop()`、`insert(index, value)`、`remove(index)`、`swap_remove(index)`、`truncate(length)`、`clear()`、`swap(a, b)`、`reverse()`、`sort()`（`T: Ord`，稳定排序）、`sort_by(compare)`（`FnMut<(&T, &T), Ordering>`，稳定排序，兼容非 `Copy`/非 `Clone` 元素）、`retain(predicate)`（`FnMut<(&T,), bool>`）、`dedup()`（`T: PartialEq`，移除相邻重复项）、`resize(new_len, value)`（`T: Clone`）
- **借用视图与文本拼接**：`as_slice() -> &[T]`、`as_mut_slice() -> &mut [T]`、`get(index)`、`get_mut(index)`、`first()`、`first_mut()`、`last()`、`last_mut()`、`subslice(range)`、`subslice_mut(range)`、`split_first()`、`split_last()`、`split_at(mid)`（返回受词法借用与 NLL 约束的引用或切片）；`Vec<string>` 与 `Vec<&str>` 还提供 `join(separator: &str) -> string`（支持字面量与 `&string` 自动强制）

```rust
let mut values = Vec::with_capacity(4usize);
values.push(20);
values.push(22);
values.sort();
let length = values.len();
let cap = values.capacity();
let slice: &[i32] = values.as_slice();
let head = slice.first();
let last = values.pop();

let copied = Vec::from([1, 2, 3]);
let list = vec![1, 2, 3];
let repeated = vec![0; 4];
```

`Vec::new()`、`Vec::with_capacity(n)` 与空的 `vec![]` 等未从实参确定元素类型的泛型集合构造，可通过类型标注、显式 turbofish（`Vec::<i32>::with_capacity(4)`）或后续如 `push(...)` 的使用点推导元素类型；若上下文仍无法确定类型，会在编译时报错。`vec![val; n]` 要求 `n: usize` 且元素类型实现 `Clone`。

`pop()` 返回 `Option<T>`。数组和 Vec 实现拥有型 `IntoIterator`，所以 `for value in values`
会消费容器。`values.iter()` 返回借用型 `Iter<&T>`，可通过 `next()` 或 `for` 读取元素，
不会消费容器：

```rust
{
    let values = [2, 3, 5];
    let mut sum = 0;
    for value in values.iter() {
        sum = sum + *value;
    }
    assert!(values.len() == 3usize);
}
```

借用迭代器和它产出的引用不能超过源集合的词法作用域。借用迭代期间不能结构修改集合；
`Vec`、`VecDeque`、数组 `[T; N]` 与切片 `[T]` 均提供共享借用迭代 `iter() -> Iter<&T>` 与可变借用迭代 `iter_mut() -> Iter<&mut T>`；
`HashMap` 与 `BTreeMap` 提供 `iter() -> Iter<(&K, &V)>`、`iter_mut() -> Iter<(&K, &mut V)>`（键保持不可变 `&K`，值可原位修改）以及 `keys() -> Iter<&K>`、`values() -> Iter<&V>`、`values_mut() -> Iter<&mut V>`；
`BinaryHeap`、`HashSet` 和 `BTreeSet` 提供共享借用迭代 `iter() -> Iter<&T>`，为保持堆/哈希/有序不变量不提供 `iter_mut()`。

## `&str`、`string` 与内建迭代器

字符串字面量默认类型为静态 `&str`（`Copy + Clone`，零堆分配）；`string` 是拥有型可变 UTF-8 字符串，通过 `"lit".to_string()`、`string::from("lit")`、`string::new()`、`string::with_capacity(n)` 或 `format!(...)` 构造，并提供：

- 切片借用与 `Deref`：`as_str(&self) -> &str`，以及 `impl core::ops::Deref<Target = str> for string`（支持 `&*s`、`Deref::deref(&s)`、`T: Deref<Target = str>` 泛型约束与自动解引用调用全部 `str` 方法）；`&string` 在参数、带标注 `let`、赋值与返回位点自动强制为 `&str`。
- 容量管理：`capacity(&self) -> usize`、`reserve(&mut self, usize)` 与 `shrink_to_fit(&mut self)`。
- UTF-8 安全原地修改：`push(&mut self, char)`、`push_str(&mut self, &str)`、`pop(&mut self) -> Option<char>`、`truncate(&mut self, usize)`、`insert(&mut self, usize, char)`、`insert_str(&mut self, usize, &str)`、`remove(&mut self, usize) -> char`、`split_off(&mut self, usize) -> string`、`retain<F: FnMut<(char,), bool>>(&mut self, F)` 与 `clear(&mut self)`；所有按字节索引的修改方法（`truncate`/`insert`/`insert_str`/`remove`/`split_off`）在越界或非 UTF-8 字符边界处返回运行时错误，不会导致宿主 panic。

只读查询、切片、字节视图、边界定位与解析方法定义在 `core::str::str` 上，经 `Deref<Target = str>` 对 `&str`、拥有型 `string`、多层 `Box<string>` 与用户 `Deref<Target = str>` 类型统一可用；`len()` 和 `find/rfind()` 返回 UTF-8 字节位置，Unicode 字符数量应通过 `chars().count()` 获取，不能把字节长度当成字符数量：

```rust
let bytes = "R世".len();          // 4
let characters = "R世".chars().count(); // 2
```

其中 `trim`/`trim_start`/`trim_end` 返回零拷贝 `&str`，`strip_prefix`/`strip_suffix`/`get(start..end)` 返回 `Option<&str>`，`split_once`/`rsplit_once` 返回 `Option<(&str, &str)>`，`as_bytes(&self) -> &[u8]` 返回零拷贝只读 UTF-8 字节切片（静态 `&str` 保持静态来源，局部 `string` 保持词法借用保护）；`is_char_boundary(usize) -> bool`、`floor_char_boundary(usize) -> usize` 与 `ceil_char_boundary(usize) -> usize` 提供 UTF-8 字符边界查询与向内/向外取整；`to_lowercase`/`to_uppercase`/`repeat`/`replace`/`to_string` 返回新的拥有型 `string`。

`chars()` 产生 `Iter<char>`，`char_indices()` 产生 `Iter<(usize, char)>`，`bytes()` 产生 `Iter<u8>`，`lines()`、`split(pattern)`、`rsplit(pattern)` 与 `split_whitespace()`（按 Unicode 空白拆分）产生零拷贝 `Iter<&str>`，`match_indices(pattern)` 产生零拷贝 `Iter<(usize, &str)>`；上述迭代器均按 Rust 借用语义仅绑定 receiver 来源（迭代器存活期间禁止移动或修改局部 `string`，并在最后使用点经 NLL 释放，不受临时 pattern 实参生命周期限制），且可直接用于 `for`。

### 字符串解析（`core::str::FromStr` 与 `str::parse`）

`core::str`（`std::str` 重导出，不自动注入 prelude）提供 `FromStr` trait 与结构化解析错误枚举 `ParseBoolError`、`ParseCharError`；`core::num`（`std::num` 重导出，不自动注入 prelude）同步导出结构化错误枚举 `ParseIntError`、`ParseFloatError`（连同既有 `TryFromIntError`、`TryFromFloatError`）：

- `ParseIntError`：`Empty`、`InvalidDigit`、`PosOverflow`、`NegOverflow`
- `ParseFloatError`：`Empty`、`Invalid`
- `ParseBoolError`：`Invalid`
- `ParseCharError`：`EmptyString`、`TooManyChars`

四个错误枚举均为 `Copy + Clone + PartialEq + Eq + Hash + Debug + Display`。标准库已为全部 12 种整数（`i8..i128`、`isize`、`u8..u128`、`usize`）、2 种浮点（`f32`、`f64`）、`bool`、`char` 与 `string` 实现 `FromStr`（因 Rils 不允许空枚举，`<string as FromStr>::Err` 为 `()`）。

`str::parse<F: core::str::FromStr>(&self) -> Result<F, <F as core::str::FromStr>::Err>` 支持方法级 turbofish（`"42".parse::<i32>()`）、由 `let` 类型标注或 `?` 返回上下文推导目标类型（`let n: Result<i32, ParseIntError> = "42".parse();`、`let x: i32 = s.parse()?;`）以及直接调用 `FromStr::from_str(s)` / `i32::from_str(s)`；用户自定义类型实现 `impl core::str::FromStr for MyType` 后自动接入 `str::parse`。

```rust
use core::num::ParseIntError;
use core::str::FromStr;

let n = "42".parse::<i32>();
let f: Result<f64, core::num::ParseFloatError> = "-1.5e2".parse();
let flag = "true".parse::<bool>();
```

`Iterator` 支持 `next/nth/count/last`，可通过 `take/skip/rev/enumerate/zip/chain/flat_map/flatten/take_while/skip_while/copied/cloned` 继续组成迭代器，通过
`map/filter/filter_map` 转换或筛选，通过 `fold/reduce/for_each/any/all/find/find_map/position/min/max/sum/partition` 聚合、查询与分区，通过
`collect<B: FromIterator<Self::Item>>(self) -> B` 收集为任意实现 `FromIterator` 的目标集合或 `string`（如 `let v: Vec<i32> = (0..4).collect();` 或 `(0..4).collect::<BTreeSet<i32>>()`），也继续提供 `collect_vec()` 便捷方法。实现 `Iterator` 时必须声明 `Item` 并实现 `next`；上述其他方法均提供默认行为，也可以在 impl 中按原签名重写。它们的元素类型由 `Item` 决定，不要求它是类型的第一个泛型参数。

- **短路可恢复查询（`&mut self`）**：与 `next`/`nth` 一致，`any`/`all`/`find`/`find_map`/`position` 均接收 `&mut self` 并在命中（或 `all` 遇到首个 `false`）后短路停止，调用结束后可继续对同一可变迭代器消费剩余元素；对临时表达式（如 `[1, 2, 3].into_iter().any(...)`）仍自动可变借用，对具名局部绑定则需声明为 `let mut it = ...`，UFCS 调用需传 `&mut it`。
- **惰性适配器约束**：`zip`/`chain`/`flat_map` 接受任意实现 `IntoIterator` 的集合、切片、数组、Range、迭代器或自定义类型（`chain` 要求 `Item` 相同）；`flatten` 要求 `Self::Item: IntoIterator`；`take_while` 在首次返回 `false` 后熔断（不再轮询后续元素），`skip_while` 在首个不满足元素后停止调用谓词并透传剩余元素；`copied` 要求 `Self::Item = &T` 且 `T: Copy`，`cloned` 要求 `Self::Item = &T` 且 `T: Clone`，均自动推导返回 `Iter<T>` 并在产出值前遵守源集合的词法借用与防逃逸规则。
- **聚合与分区**：`min`/`max` 要求 `Self::Item: Ord` 并遵循 Rust 标准库平手规则（`min` 返回首个最小值，`max` 返回最后一个最大值）；`reduce` 返回 `Option<Self::Item>`（空迭代器返回 `None`，单元素不调用回调）；`partition<B: Default + Extend<Self::Item>>` 返回 `(B, B)`；`sum<S: core::iter::Sum<Self::Item>>` 通过 `core::iter::Sum<A = Self>` 求和（14 种内建整数/浮点类型均已实现 `Sum<T>` 与 `Sum<&T>`，空迭代器返回 `0` / `0.0`，整数溢出与 `+` 保持一致）。`filter`/`find`/`take_while`/`skip_while`/`partition` 的谓词接收 `&T`，筛选拥有型非 Copy 元素时不需要 Clone。

### 标准集合转换（`From` / `FromIterator` / `Extend`）

标准库集合、`string`、`Option<T>` 与 `Box<T>` 统一实现了 `From`、`FromIterator` 与 `Extend`：

- **`From` / `Into`**：
  - `string`：`From<&str>`、`From<&string>`、`From<char>`；
  - `Option<T>`：`From<T>`（包装为 `Some(value)`）；`Box<T>`：`From<T>`（等价 `Box::new(value)`）；
  - `Vec<T>`：`From<[T; N]>`、`From<&[T]>`（要求 `T: Clone`）、`From<VecDeque<T>>`、`From<BinaryHeap<T>>`；
  - `VecDeque<T>`：`From<[T; N]>`、`From<Vec<T>>`；
  - `BinaryHeap<T>`（`T: Ord`）：`From<[T; N]>`、`From<Vec<T>>`；
  - `HashMap<K, V>`（`K: Eq + Hash`）与 `BTreeMap<K, V>`（`K: Ord`）：`From<[(K, V); N]>`；
  - `HashSet<T>`（`T: Eq + Hash`）与 `BTreeSet<T>`（`T: Ord`）：`From<[T; N]>`。
- **`FromIterator`（配合 `Type::from_iter(...)` 或 `iter.collect::<B>()`）与 `Extend`（`collection.extend(iter)`）**：
  - `Vec<T>`、`VecDeque<T>`、`BinaryHeap<T>`（`T: Ord`）、`HashSet<T>`（`T: Eq + Hash`）、`BTreeSet<T>`（`T: Ord`）按元素类型 `T` 实现；
  - `HashMap<K, V>`（`K: Eq + Hash`）与 `BTreeMap<K, V>`（`K: Ord`）按键值对 `(K, V)` 实现；
  - `string` 对 `char`、`&str` 与 `string` 三种元素类型分别实现 `FromIterator` 与 `Extend`，可根据传入迭代器的 `Item` 类型自动消歧（如 `s.extend(['!', '?'])`、`s.extend(["a", "b"])`、`words.collect::<string>()`）。

```rust
let doubled = (1i32..5i32).collect::<Vec<i32>>();
let mut tags = BTreeSet::from([3, 1, 2]);
tags.extend([4, 2]);
let mut text = string::from("rils");
text.extend(['!', '?']);
```

除 `next/nth/any/all/find/find_map/position` 接收 `&mut self` 推进现有迭代器外，上述其余方法会消费 receiver。`take/skip/rev/enumerate/map/filter/filter_map/zip/chain/flat_map/flatten/take_while/skip_while/copied/cloned` 的返回类型是 `Iter<...>`，与产生的新迭代器一致，不再是原 receiver 的 `Self`。数组和 Vec 的拥有型 `into_iter()` 接管原有元素存储，并在调用 `next()` 时逐项移出；`iter()` / `iter_mut()` 借用元素，保留原集合的长度和索引。字符串的 `chars/bytes/lines/split` 与 `Iterator` 的上述 14 个适配器（不含 `rev`）均为按需惰性拉取适配器，不会在构造时预先收集元素；`last()` 与 `min()`/`max()` 也在 O(1) 额外空间内逐项扫描。目前仅 `rev()` 仍会在内部收集元素以便逆序产出。这些默认行为（含原生惰性适配器、`min`/`max` 原生默认与 Rils 默认方法体）由标准库的 trait 声明统一导出，解释器与字节码 VM 共享一致语义，并继续支持在用户 `impl Iterator` 中按原签名覆盖。

## VecDeque 与 BinaryHeap

`VecDeque<T>` 提供双端 `push_front/push_back`、`pop_front/pop_back`、`front_cloned/back_cloned`、
`iter()` 与 `iter_mut()`，适合队列。`VecDeque<T>::into_iter()` 返回 `core::collections::VecDequeIntoIter<T>`；`for` 也会消费队列，并从队首到队尾产出元素；`iter()` / `iter_mut()` 则按队首到队尾逻辑顺序借用元素而不消费队列。
`BinaryHeap<T>` 是最大优先队列，实现了 `Default`、`Clone`（`T: Clone`）、`Debug`（`T: Debug`，以 `[...]` 格式化）、`IntoIterator`、`FromIterator`、`Extend` 与 `From`（对齐 Rust 标准库惯例不实现 `PartialEq`/`Eq`），提供 `new/len/is_empty/push/pop/peek/peek_cloned/retain/clear/iter`；
`pop` 每次取出最大元素，`peek` 借用堆顶元素（返回受词法借用与 NLL 约束的 `Option<&T>`），`peek_cloned` 显式克隆堆顶，`retain(predicate)`（`FnMut<(&T,), bool>`）按谓词原地筛选并重建最大堆。排序操作（`push`/`pop`/`retain`）要求 `T: Ord`，`peek_cloned` 要求 `T: Clone`；可以使用实现这些 trait 的用户类型。`BinaryHeap<T>::into_iter()` 返回 `core::collections::BinaryHeapIntoIter<T>`，`iter()` 借用内部存储顺序的 `&T` 而不消费堆；`for` 也会消费堆，遍历顺序不保证排序；需要从大到小取值时使用 `pop`。
两个类型都可由 prelude 或 `std::collections` 访问。

```rust
let mut priorities: BinaryHeap<i32> = BinaryHeap::new();
priorities.push(2);
priorities.push(5);
let highest = priorities.pop(); // Some(5)
```

## BTreeMap

`BTreeMap<K, V>` 是按键排序的拥有型 Map，可从 prelude 或 `std::collections` 访问，实现了 `Default`、`Clone`（`K: Clone, V: Clone`）、`PartialEq`（`K: PartialEq, V: PartialEq`，按键序比较、不要求 `Ord`）、`Eq`（`K: Eq, V: Eq`）、`Debug`（`K: Debug, V: Debug`，以 `{k: v, ...}` 格式化）、`IntoIterator`、`FromIterator`、`Extend` 与 `From`。
支持 `new/len/is_empty/clear/contains_key/insert/get/get_mut/get_key_value/get_cloned/remove/retain`，
其中 `get(&self, key: &K) -> Option<&V>`、`get_mut(&mut self, key: &K) -> Option<&mut V>` 与 `get_key_value(&self, key: &K) -> Option<(&K, &V)>` 直接借用原条目而不克隆值，遵循词法引用不逃逸、独占可变借用与 NLL 释放规则（返回值仅绑定接收者 Map 生命周期，不受临时查询键实参限制；对 `string` 键支持 `&str` 与 `&string` 零分配查找）。`BTreeMap<K, V>` 同时支持下标索引 place（`map[&k]`、`map["lit"]`、`&map[&k]`、`&mut map[&k]`、`map[&k] = value`、`map[&k].field` 与链式 `nested[&k1][&k2]`）：值位置直接读取仅支持 `Copy` 值（非 `Copy` 值请借用或使用 `get`/`get_mut`），赋值仅原地更新已有键，缺失键统一返回运行时错误 `"no entry found for key"` 而不会静默插入；索引借用按整个容器保守检查并在索引完成后立即释放键引用。
`first_key_cloned/last_key_cloned` 返回两端键的显式克隆，`pop_first/pop_last` 原地移除并返回最小/最大键值对 `Option<(K, V)>`（不要求额外 trait 约束）；`into_iter()` 或直接用于 `for` 会消费 Map，
按键从小到大产生 `(K, V)`，返回的具体类型是 `core::collections::BTreeMapIntoIter<K, V>`。
`iter()`、`iter_mut()`、`keys()`、`values()`、`values_mut()` 分别按键序借用产出 `(&K, &V)`、`(&K, &mut V)`、`&K`、`&V` 与 `&mut V`，均不会消费 Map；`retain(predicate)`（`FnMut<(&K, &mut V), bool>`）按键序原地筛选并允许修改值，不要求 `K: Ord`。
键查找/插入/删除与下标索引要求 `K: Ord`，包括用户定义的 `Ord` 实现；`get_cloned` 要求 `V: Clone`，
两端键的克隆要求 `K: Clone`。浮点类型只实现偏序，不能直接用于这些有序键操作。

```rust
let mut scores: BTreeMap<string, i32> = BTreeMap::new();
scores.insert("b".to_string(), 2);
scores.insert("a".to_string(), 1);
let first = scores.first_key_cloned(); // Some("a".to_string())
for entry in scores {
    println!("{}: {}", entry.0, entry.1);
}
```

`BTreeSet<T>` 实现了 `Default`、`Clone`（`T: Clone`）、`PartialEq`（`T: PartialEq`，按升序比较、不要求 `Ord`）、`Eq`（`T: Eq`）、`Debug`（`T: Debug`，以 `{v, ...}` 格式化）、`IntoIterator`、`FromIterator`、`Extend` 与 `From`，提供
`new/len/is_empty/clear/get/contains/insert/remove/retain`、`first_cloned/last_cloned`、`pop_first/pop_last`（无额外 trait 约束），
以及 `is_subset/is_superset/is_disjoint/union/intersection/difference/symmetric_difference`。其中 `get(&self, value: &T) -> Option<&T>` 仅提供只读词法借用（不提供 `get_mut` 或下标索引以维护有序不变量；`string` 元素接受 `&str` / `&string` 零分配查找）。
集合运算返回新的拥有型 Set；`into_iter()` 返回 `core::collections::BTreeSetIntoIter<T>`，直接用于 `for` 也会消费 Set 并按升序遍历。
`iter()` 产生按升序排列的 `&T`，且保留原 Set。
集合关系查询要求 `T: Ord`，产生新集合的运算还要求 `T: Clone`。比较失败时，插入、删除和堆调整不会提交部分结构修改。

```rust
let mut values: BTreeSet<i32> = BTreeSet::new();
values.insert(3);
values.insert(1);
for value in values {
    println!("{}", value); // 1, 3
}
```

用户类型可以按自己的顺序排列。例如，下面的 `Ord` 让较大的编号排在前面：

```rust
#[derive(Clone)]
struct Rank { number: i32 }
impl Eq for Rank {}
impl PartialOrd for Rank {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(<Rank as Ord>::cmp(self, other))
    }
}
impl Ord for Rank {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.number > other.number { Ordering::Less }
        else if self.number < other.number { Ordering::Greater }
        else { Ordering::Equal }
    }
}
let mut ranks: BTreeSet<Rank> = BTreeSet::new();
ranks.insert(Rank { number: 1 });
ranks.insert(Rank { number: 2 });
let first = ranks.first_cloned().unwrap(); // first.number == 2
```

## HashMap 与 HashSet

`HashMap<K, V>` 和 `HashSet<T>` 位于 prelude，也可通过 `std::collections` 访问。键或集合元素须满足
`Eq + Hash`；基础类型、组合类型及实现相应 trait 的用户 struct/enum 均可使用。用户类型可派生
`PartialEq, Eq, Hash`，也可手写实现。约束由各方法的标准库声明提供：

| 操作 | 条件 |
| --- | --- |
| `new`、`default`、`len`、`is_empty`、`clear`、`iter`、`iter_mut`、`keys`、`values`、`values_mut`、`retain`、`into_iter` | 不要求键实现 `Eq`、`Hash` 或 `Clone` |
| `Clone` | Map 要求 `K: Clone, V: Clone`；Set 要求 `T: Clone`（不要求 `Eq + Hash`） |
| `PartialEq` / `Eq` | Map 要求 `K: Eq + Hash` 且 `V: PartialEq`（`Eq` 要求 `V: Eq`）；Set 要求 `T: Eq + Hash`（与插入顺序无关） |
| `Debug`（`{:?}` / `{:#?}`） | Map 要求 `K: Debug, V: Debug`（`{k: v}`）；Set 要求 `T: Debug`（`{v}`） |
| Map 的 `insert`、`remove`、`contains_key`、`get`、`get_mut`、`get_key_value` 与下标索引 `map[&k]` | `K: Eq + Hash` |
| Map 的 `get_cloned` | `K: Eq + Hash` 且 `V: Clone` |
| Map 的 `keys_cloned` / `values_cloned` | 分别要求 `K: Clone` / `V: Clone` |
| Set 的 `insert`、`remove`、`get`、`contains` 及集合关系查询 | `T: Eq + Hash` |
| Set 的 `union`、`intersection`、`difference`、`symmetric_difference` | `T: Eq + Hash + Clone` |

因此可以构造空的 `HashMap<f64, i32>` 并查询长度，但不能调用其键操作。泛型函数即使尚未调用，
也必须声明所用方法要求的 bound；例如插入函数需要 `K: Eq + Hash`。绑定方法值、限定调用及
类型别名使用同一检查。用户定义的同名类型或 trait 不会获得标准库能力；嵌套 `Option<f64>`
也不会因为当前值为 `None` 就绕过键约束。

`HashMap<K, V>::into_iter()` 返回 `core::collections::HashMapIntoIter<K, V>`，逐项移出键值对；`HashSet<T>::into_iter()` 返回 `core::collections::HashSetIntoIter<T>`，逐项移出元素。
两种容器都提供 `iter()`：Map 产生 `(&K, &V)`，Set 产生 `&T`；哈希容器的遍历顺序不保证固定。
借用迭代器或其产出的引用仍存活时，不能结构修改原集合。投影的比较、原生集合键查询和 Rust 借用读取持有原条目的共享访问 guard，不复制键或值。原生组合投影保留布局与声明上下文，访问冲突、已移出值或失效条目返回错误。Map/Set 的消费式迭代直接移动键和值，独占字符串与原生复合键不重建负载；若 Map 含已移出的 value，或集合正被借用/访问，则在取出条目前报错并保留集合内容。

原生 Map/Set 的 `get` / `get_mut` / `get_key_value`、`contains_key` / `contains`、`get_cloned`、`remove` 以及 Map 下标索引直接借用查询键，
支持 Option/Result、tuple、数组及合法用户类型的组合，不要求查询键实现 Clone。
`get_cloned` 仍需复制返回值。查询检查完整键类型，用户 struct/enum 仍须实现 `Eq + Hash`；
字段可 Copy 不会自动使用户类型成为 Copy。哈希集合调用键的 `Hash`，哈希相同时再调用
`PartialEq`；相等的键必须产生相同的哈希。Map 对相等键插入新值时保留原键。
集合保存条目的哈希，并用哈希表定位候选键。哈希分布均匀时，查找平均只需常数次探测；
大量键发生碰撞时，仍需逐一比较候选键。键存放期间应保持参与 `Hash` 和 `Eq` 的状态稳定。
从一批已有条目构造的集合在首次键操作时建立索引。

Rust 宿主通过原生视图或词法投影观察集合。查询身份包含完整类型，例如不同整数宽度、
`None::<i32>` 与 `None::<string>` 不混用；类型不匹配会报错。键策略由标准库提供，执行层
只保留布局、声明和访问凭据；旧 `HashKey` / `KeyIdentity` 接口已删除。复制返回值和集合运算
按声明执行显式 Clone，借用查询与显示不复制原负载。
集合的方法调用和借用迭代器创建直接读取原 receiver；方法执行期间保留局部槽位、
索引元素或外层 Map 条目的来源 guard，集合运算同时保留两个输入的来源 guard。
集合借用遵循 Rils 的独占可变借用与 NLL 最后使用点释放规则，顺序可变操作在前一个 `&mut` 结束后即可继续。
宿主直接调用修改方法须传入可变引用；条目或类型元数据的访问冲突返回错误，
Map 删除在取出条目前检查返回类型元数据和原生布局，布局检查失败保留原条目。
HashMap/BTreeMap 的 `insert/get_cloned/remove`、BTreeMap 的 `first_key_cloned/last_key_cloned`
及 BTreeSet 的 `first_cloned/last_cloned` 直接返回原生 Option，完整元素类型及描述符在集合变空后仍保留。
替换/删除移动原负载；带 `cloned` 的接口仍要求 Clone。`None<T>` 的 Copy 能力同样取决于 T 的显式能力。
借用迭代器的 `next()` 返回原生 `Option`，Map 的借用条目是原生引用 tuple；
两者都保留引用的完整类型及词法来源，不复制键或值。复制这些返回值只复制引用句柄，
最后一个引用释放前仍禁止结构修改源集合。可以直接对条目的借用值调用方法，例如
`entry.1.read()`；方法仍访问原值。未知元素类型在推进游标或返回 `None` 前报错。
独立原生 tuple/array 保留稳定字段所有者，Copy 后替换字段不会修改原值；引用字段仍指向同一个来源。原生 tuple 从 Option/Result 解包、序列取出或字段移出后也保持原生布局与声明身份，支持嵌套字段的 move、恢复和引用写回。原生数组的解包和字段移出也保持原生存储；支持索引与赋值、词法引用、`len/is_empty/contains`、`iter/into_iter` 及 `Vec::from`。索引不能移出非 Copy 元素，消费式迭代和数组转 Vec 可以转移它们的所有权。空数组保留元素声明，原生 `[T; 0]` 只有 T 为 Copy 才可复制。tuple/数组字面量及内建默认值也直接按完整类型构造原生布局，包括泛型实例、空数组和嵌套引用；未能推断元素类型的 `[]` 必须补充类型上下文。宿主函数的返回值参与组合构造时，也需要注册明确签名；Rust 宿主读写复合值的公开入口见 [Rust 宿主嵌入 API](../rust-embedding.md)。

```rust
let mut scores: HashMap<string, i32> = HashMap::new();
let player = string::from("alice");
scores.insert(player.clone(), 42);
let borrowed = scores.get("alice");     // Option<&i32>，零分配 &str 查找，也接受 &player
if let Some(v) = scores.get_mut("alice") {
    *v = *v + 1;
}
scores["alice"] = 50;                   // 原位更新已有键；缺失键返回运行时错误 "no entry found for key"
let current = scores["alice"];          // 50（仅 Copy 值可直接按值读取）
let previous = scores.remove(&player);  // Option<i32>

let mut tags: HashSet<string> = HashSet::new();
tags.insert("player".to_string());
let found = tags.get("player");         // Option<&string>（Set 仅提供只读 get，不支持 get_mut 或索引）
```

Map 提供 `len/is_empty/clear/contains_key/insert/get/get_mut/get_key_value/get_cloned/remove/retain`、下标索引 place（`map[&k]`、`&map[&k]`、`&mut map[&k]`、`map[&k] = v`、`map[&k].field`、`nested[&k1][&k2]`）以及借用迭代器 `iter`/`iter_mut`/`keys`/`values`/`values_mut`。Map value 可以在局部作用域中携带引用；`get`/`get_mut`/`get_key_value` 与索引借用均只绑定接收者 Map 生命周期（不受临时查询键限制）、按整个容器保守检查借用冲突并在 NLL 最后使用点释放租约；`get_cloned` 返回对应值的副本（引用值会复制引用本身）。`keys_cloned`、`values_cloned` 和消费 Map 的 `into_iter` 分别产生键、值以及 `(K, V)` 的拥有型迭代器；`string` 键的查询、索引与删除均接受 `&str`（以及 `&string`）实现零分配查找。

Set 还提供只读借用查询 `get(&self, value: &T) -> Option<&T>`（为维护哈希/有序不变量不提供 `get_mut` 或下标索引）、`retain`、`is_subset/is_superset/is_disjoint` 与 `union/intersection/difference/symmetric_difference`。集合代数返回新的拥有型 Set。Map 和 Set 都可直接用于 `for`（消费集合）或通过 `iter()` 借用遍历。

## Cell

`Cell<T>` 使用内部可变性，提供 `new`、`get`、`set` 和 `replace`。
`get()` 仅适用于实现 `Copy` 的值；非 `Copy` 值可用 `replace()` 取出旧值。
这一条件来自标准库声明，由共享前端在执行或编译前检查，Analyzer 使用相同诊断。
类型别名、`Cell::get(&cell)` 和显式类型参数同样受此约束。泛型函数即使没有被调用，
也必须声明所需 bound：

```rust
fn read<T: Copy>(cell: &Cell<T>) -> T { cell.get() }
```

`Cell<string>` 可以构造、`set` 和 `replace`，调用 `get` 则会静态报错。
直接原生调用仍保留存储层的 Copy 防御检查。

`RefCell<T>` 提供 `new`、`borrow`、`borrow_mut` 和 `replace`，通过共享接收者 `&self` 提供内部可变性；其动态借用投影观察同一份内部存储，非 Copy 内容不能通过解引用隐式取出。
存在借用时 `replace` 会失败。若内部值的字段、集合元素或嵌套 `RefCell` 内容仍被引用，也不能替换父值；
借用迭代器同样阻止整个集合被替换，这些限制在相关引用离开作用域后解除。

## Enum

Enum 支持 unit、tuple 和 record 三类 variant：

```rust
enum Message {
    Quit,
    Move(i32, i32),
    Write { text: string },
}

let quit = Message::Quit;
let movement = Message::Move(10, 20);
let text = Message::Write { text: "hello".to_string() };
```

空 variant 应写成 unit variant；空 record variant 暂不支持。Tuple 和 record variant 的内容会按照声明类型检查。

通过类型别名构造变体时，别名中固定的类型参数同样约束每个字段。例如，给定
`enum Reading<T> { Value(T) }` 和 `type IntReading = Reading<i32>;`，
`IntReading::Value(42)` 合法，`IntReading::Value("")` 会在字符串实参处报告类型错误。

普通用户 struct/enum 的独立实例使用原生组合布局。Enum 保留活动变体标签，各变体字段按声明布局存放；
泛型实例保留具体类型，例如 `Choice<i32>`。Rust 宿主读写与构造脚本结构体的公开方式（`TypedFn`、`IntoRilsSlot`/`FromRilsSlot`、`#[derive(RilsType, ...)]` 以及 `RilsValue::with_native_view()` / `RilsValue::field()`）见 [Rust 宿主嵌入 API](../rust-embedding.md)。

字段为 Copy 不会自动使 enum 成为 Copy，包括 unit 变体。只有显式实现 `Copy`，并且所有变体的
全部字段都满足 Copy，整个 enum 才可复制；非 Copy 值仍默认 move，复制必须显式 Clone。
