# Impl、泛型与 Trait

[← 返回语言手册目录](README.md)

泛型函数体中的点号调用也会在声明处检查。例如 `fn items<I: Iterator>(it: I) { it.collect_vec(); }` 可以调用约束提供的默认方法。若省去 `I: Iterator` 中的约束，`it.collect_vec()` 会在方法名处报错，即使没有调用 `items`。

固有方法也遵循所属 `impl` 的约束。下面的 `read` 可以调用 `copied`，去掉 `U: Copy` 中的约束就会在 `item.copied()` 处报错。通过类型路径调用或取方法值时同样检查。省略关联函数的类型实参时，实参和预期返回类型都可以参与推导。

```rils
struct Wrap<T> { value: T }
impl<T: Copy> Wrap<T> {
    fn copied(&self) -> T { self.value }
}
fn read<U: Copy>(item: Wrap<U>) -> U { item.copied() }
```

标准库比较契约包括 `PartialEq<Rhs = Self>`、`Eq`、`PartialOrd<Rhs = Self>`、`Ord` 和 `Ordering`；算术契约包括 `Add/Sub/Mul/Div/Rem<Rhs = Self>`。`Eq` 要求 `PartialEq`。算术 trait 的关联类型 `Output` 可以不同于两侧操作数，显式投影可写作 `<T as Add<U>>::Output`。trait 方法默认实现可使用 trait 类型参数。用户类型可以实现这些 trait；结构体和枚举也可派生 `PartialEq`，其字段必须满足相应约束。有序集合与堆检查方法要求的 `Ord` 并调用对应实现，哈希集合调用 `Hash` 和 `PartialEq`，复制操作还检查 `Clone`。泛型比较和算术需要声明相应约束。全部整数与浮点的算术 trait、字符串的 `Add` 支持方法调用和 UFCS，执行与运算符相同的标准库实现。

```rils
fn subtract<T: Sub<U>, U>(left: T, right: U) -> T::Output {
    left - right
}

struct Wrapper<T> { value: T }
impl<T: Mul> Mul for Wrapper<T> {
    type Output = T::Output;
    fn mul(self, rhs: Self) -> T::Output { self.value * rhs.value }
}

let difference = subtract(20i32, 3i32);
let product = Wrapper { value: 6i32 } * Wrapper { value: 7i32 };
assert!(difference == 17 && product == 42);
```

单目运算对应 `core::ops::Neg` 和 `Not`，方法分别为 `neg(self)`、`not(self)`。同样允许 `Output` 不同于 `Self`，可以使用 `<T as Not>::Output` 投影；方法值、类型与 trait 别名保留具体实现身份。固有 `neg` / `not` 方法优先用于点号调用，单目运算符始终选择标准库 trait。

```rils
struct Flag { enabled: bool }
impl Not for Flag {
    type Output = bool;
    fn not(self) -> bool { !self.enabled }
}
fn invert<T: Not>(value: T) -> T::Output { !value }
let disabled: bool = invert(Flag { enabled: false });
assert!(disabled);
```

## Impl

Struct 和 enum 都可以拥有 `impl`：

```rust
impl Point {
    fn new(x: f64, y: f64) -> Self {
        Self { x: x, y: y }
    }

    fn origin() -> Self {
        Self::new(0.0, 0.0)
    }

    fn length_squared(self) -> f64 {
        self.x * self.x + self.y * self.y
    }
}

let point = Point::new(3.0, 4.0);
println!("{}", point.length_squared());
```

规则如下：

- 没有 `self` 参数的函数通过 `Type::function(...)` 调用。
- 实例方法的第一个参数必须是 `self`。
- 未标注的 `self` 自动视为当前名义类型。
- `Self` 在 impl 的类型标注、构造表达式和关联路径中表示当前具体类型，例如 `Self { ... }`
  与 `Self::new(...)`。
- receiver 支持 Rust 风格的 `self`、`mut self`、`&self` 和 `&mut self`。
- `self` 和 `mut self` 接收所有权；后者允许在方法内重新赋值 receiver。
- `&self` 和 `&mut self` 由方法调用自动借用，`&mut self` 要求实例绑定可变。
- 方法不能和 struct 字段或 enum variant 同名。
- 可以存在多个 `impl Type { ... }`，但不能重复定义方法。
- 固有 `impl` 中的方法与关联函数支持 Rust 风格可见性修饰符（`pub`、`pub(crate)`、`pub(super)`、`pub(self)`、`pub(in 路径)`）；未写修饰符时默认仅在声明所在模块及其子模块可见。trait 声明与 trait `impl` 内的项禁止添加可见性修饰符，始终继承对应 trait 与目标类型的可见性。

暂不支持关联常量。

## 泛型

函数、struct、enum、impl 和 impl 内的方法可以声明类型参数：

```rust
fn identity<T>(value: T) -> T {
    value
}

struct Pair<T, U> {
    first: T,
    second: U,
}

enum Outcome<T, E> {
    Ok(T),
    Err(E),
}

impl<T, U> Pair<T, U> {
    fn swap(self) -> Pair<U, T> {
        Pair {
            first: self.second,
            second: self.first,
        }
    }

    fn replace_first<V>(self, value: V) -> Pair<V, U> {
        Pair {
            first: value,
            second: self.second,
        }
    }
}
```

泛型参数通过函数实参、构造字段和 `self` 的实际类型推断。同一个类型变量多次出现时必须推断为兼容类型：

```rust
fn choose<T>(left: T, right: T) -> T {
    left
}

choose(1, 2);       // T = i32
choose(1, "wrong"); // 类型错误
```

无法从构造器立即推断的参数可以由外层标注补全：

```rust
struct Holder<T> {
    value: Option<T>,
}

let holder: Holder<i32> = Holder {
    value: None,
};
```

### 默认类型参数

struct、enum、trait 和类型别名可以声明尾部默认类型参数：

```rils
struct Slot<T = i32> { value: T }
enum Choice<T = i32, E = bool> { Value(T), Error(E) }
type Slots<T = i32> = Vec<Slot<T>>;

let number: Slot = Slot { value: 7 }; // Slot<i32>
let text = Slot { value: "text" };   // 从字段推断 Slot<&str>
let selected = Choice::<i32>::Value(8); // Choice<i32, bool>
```

类型标注和显式类型实参可以省略有默认值的尾部参数。默认值可以引用前面的参数，
例如 `struct Pair<T, U = Vec<T>>`；其中的类型名在声明所在模块解析，导入别名和调用处同名类型
不会改变含义。缺少必填参数、过多实参、循环默认展开和不满足 trait 约束都会报错。

未写类型实参的普通构造表达式继续由字段和上下文推断，默认值不覆盖推断结果。
无法推断时需要补充类型标注或显式实参。类型别名路径保留别名中固定的类型与默认值。
函数、impl、方法和关联类型的泛型列表暂不支持默认参数，const 参数也不支持默认值，
这些写法会在解析时明确报错。trait 的默认值还可以引用 `Self`。

### 泛型函数实例化

泛型自由函数和模块函数支持从实参、预期返回类型推断类型参数，也支持 `make::<bool>()` 显式指定参数。显式参数按声明顺序对应，冲突和 trait 约束不满足会报错。具体类型绑定在执行函数体之前建立，因此泛型体内可以调用 `T::default()` 或 `<T as Default>::default()`：

局部函数可以遮蔽模块或导入的同名函数。类型参数数量、声明顺序、参数类型和 trait 约束按实际解析到的函数检查；显式实例化的函数值也遵循相同规则。限定模块路径仍访问该模块的函数，别名和跨文件调用保留原始声明身份。

```rust
fn make<T: Default>() -> T { <T as Default>::default() }
let flag: bool = make();
let marker = make::<char>();
let factory = make::<i32>;
assert!(!flag && marker == '\0' && factory() == 0);
```

字节码编译器按具体类型生成并缓存函数实例，递归调用复用相同实例；未使用的模板不写入字节码。无法推断具体类型或递归不断产生新类型时，编译器报告带源码位置的错误。实例化复用普通函数、直接调用和现有字节码格式，不生成机器码，也不改变值的存储布局。

关联函数支持 `Box::<i32>::new(value)`、`Owner::<T>::method::<U>(...)`、`Owner::method::<U>(...)` 与 `Owner::<T>::method(...)`，实例方法同样支持方法级显式类型实参 turbofish（如 `iter.collect::<Vec<i32>>()`、`value.method::<U>(...)`，拒绝空的 `::<>`），也可在 `Box::new(value)` 或带目标类型标注的 `let v: Vec<i32> = (0..4).collect();` 中由实参和预期返回类型推导；跨模块路径、泛型类型别名、trait 方法、`Self::method::<U>` 与关联函数值均遵循同一规则。用户泛型 impl 的关联函数、receiver 方法、绑定方法值和 UFCS 调用共用实例缓存：impl 参数从 owner、receiver、实参或预期返回类型推导，方法参数从显式类型实参、调用实参和预期返回类型推导。具体绑定建立后，`Self::Item`、`T::Item` 和限定 trait 的关联类型投影由共享声明解析；同名投影不静默选择 trait。

局部泛型函数在字节码后端同样支持完整单态化与自由变量捕获分析；函数/impl/方法上的默认类型参数、显式生命周期参数和 `where` 暂不支持；引用生命周期由词法作用域自动推导。

具有原生入口的标准库关联方法可以作为函数值保存、传参和返回，解释器与字节码均支持：

```rust
type Scores<K> = HashMap<K, i32>;
let make = Scores::<string>::new;
let insert = Scores::<string>::insert;
let query = Scores::<string>::get_cloned;
let mut scores = make();
insert(&mut scores, "score".to_string(), 42);
assert!(query(&scores, "score").unwrap() == 42);
```

receiver 是函数的显式首参数，保留 `self`、`&self`、`&mut self` 的所有权语义；方法的 trait 约束在取得函数值时检查。
可用函数类型标注补全泛型，例如 `let make: fn() -> Vec<i32> = Vec::new`，
以及 `let transform: fn(Option<i32>, fn(i32) -> i32) -> Option<i32> = Option::<i32>::map`。
没有足够类型信息的 `let make = Vec::new` 不能编译为字节码；返回引用仍受词法作用域约束。

### Recursive structures and heap indirection

Recursive fields must pass through a fixed-size heap handle or container. The compiler treats `Box<T>`, `Vec<T>`, `HashMap<K, V>`, `HashSet<T>`, iterator handles, and `string` as heap-backed indirection. For example:

The built-in `Box<T>` has private storage. Use `Box::new(value)` or `Box::<T>::new(value)` to construct it, and `box.into_inner()` to consume it and recover the value. `Box { value: ... }` and `.value` cannot access its private storage.

```rust
struct Node {
    value: i32,
    next: Option<Box<Node>>,
    children: Vec<Node>,
}
```

The rule is based on the field layout, rather than requiring one specific type. Ordinary structs, tuples, fixed-size arrays, and `Option<Node>` remain inline and direct recursion reports an infinite-size error. Elements stored in heap containers still follow Rils explicit move rules.

### 类型别名

`type` 声明透明类型别名，可以带泛型参数，也可以引用另一个别名：

```rust
struct Box<T> {
    value: T,
}

type ValueBox<T> = Box<T>;
type IntBox = ValueBox<i32>;

let value: IntBox = Box { value: 42 };
```

别名不会创建新的名义类型，使用时会递归展开，并严格检查泛型实参数量。同一代码块内的
类型别名会先于其他声明注册，因此可以在声明位置之前用于函数、字段或变量类型。

标准库类型的关联调用可以省略别名的类型参数，由结果上下文或调用实参推断；别名中固定的
类型参数仍然生效。多层别名和导入别名使用同一规则：

```rust
type Scores<K> = HashMap<K, i32>;
let mut scores: Scores<string> = Scores::new();
Scores::insert(&mut scores, "answer".to_string(), 42);
let answer = Scores::get_cloned(&scores, "answer").unwrap();
```

也可写 `Scores::<string>::get_cloned(...)`。调用仍须满足目标方法的 trait 约束；例如
泛型函数执行插入时需要 `K: Eq + Hash`。这一推断不放宽类型标注中的泛型参数数量检查。

数值别名的关联常量与实际类型一致，导入别名和跨模块重导出也适用：

```rust
type Number = i8;
type Count = Number;
let maximum: Number = Count::MAX;
let bits: u32 = Count::BITS;
let convert: fn(i32) -> Result<Number, core::num::TryFromIntError> = Count::try_from;
let sum = Count::add(2i8, 3i8);
assert!(maximum == 127i8 && bits == 8u32 && convert(4).unwrap() == 4i8 && sum == 5i8);
```

浮点别名同样支持 `MIN/MAX/EPSILON/MIN_POSITIVE/NAN/INFINITY/NEG_INFINITY`。常量是值，
不带调用括号；`Number::MAX()` 会报错。用户类型不会因名称相同而获得标准库成员。
这里使用的是标准库声明的常量，用户 `impl` 和 trait 内的关联常量声明仍未开放。

## Trait

Trait 声明一组必须实现的方法签名：

```rust
trait Describe {
    fn describe(self) -> &str;
}

trait Duplicate {
    fn duplicate(self) -> Self;
}
```

Trait 方法可以用分号声明为必需方法，也可以提供默认方法体。`Self` 表示正在实现该 trait 的具体类型：

```rils
trait Score {
    fn score(self) -> i32;
    fn doubled(self) -> i32 { self.score() * 2 }
}
```

实现 `Score` 时只需定义 `score`；如需不同的行为，可以在 impl 中重写 `doubled`。

以下 trait 由运行时预先声明，用户不能同名重定义：

```rust
trait Copy: Clone {}

trait Clone {
    fn clone(&self) -> Self;
}

trait Iterator {
    type Item;
    fn next(&mut self) -> Option<Self::Item>;
    // count、collect_vec、take 等方法由标准库 trait 定义提供默认方法体。
}

trait IntoIterator {
    type Item;
    type IntoIter;
    fn into_iter(self) -> Self::IntoIter;
}

trait From<T> {
    fn from(value: T) -> Self;
}

trait Into<T> {
    fn into(self) -> T;
}

trait TryFrom<T> {
    type Error;
    fn try_from(value: T) -> Result<Self, Self::Error>;
}

trait TryInto<T> {
    type Error;
    fn try_into(self) -> Result<T, Self::Error>;
}

trait FromIterator<A> {
    fn from_iter<I: IntoIterator<Item = A>>(iter: I) -> Self;
}

trait Extend<A> {
    fn extend<I: IntoIterator<Item = A>>(&mut self, iter: I);
}
```

Trait 可以声明一个或多个 supertrait。实现该 trait 的类型必须同时实现所有 supertrait：

```rust
trait Behaviour: Default + Clone {
}
```

父约束保留完整类型参数、模块路径和导入别名。例如：

```rust
trait Ordered<Rhs>: core::cmp::PartialOrd<Rhs> {}
fn precedes<T: Ordered<U>, U>(left: &T, right: &U) -> bool {
    *left < *right
}
```

这里 `T: Ordered<U>` 同时提供 `PartialOrd<U>` 和 `PartialEq<U>` 的约束及方法，不能用另一种右操作数的实现代替。`PartialOrd` 省略参数时仍为 `PartialOrd<Self>`。同一类型实现多个不同右操作数的 trait 后，普通同名成员可能产生歧义，应使用 `<Left as PartialOrd<Right>>::lt(&left, &right)`；比较运算符根据两侧类型确定实例。

Trait 可以声明必需关联类型，也可以使用 `=` 提供默认类型。关联类型及默认值均可带泛型参数：

```rust
trait Factory {
    type Item<T> = Box<T>;
    fn make(self) -> Self::Item<i32>;
}

impl Iterator for Counter {
    type Item = i32;

    fn next(&mut self) -> Option<i32> {
        // ...
    }
}
```

没有默认值的关联类型必须在 trait impl 中定义。关联类型会参与方法参数和返回类型校验。

跨模块实现 trait 时，检查会跟随导入别名和重导出找到原声明。trait 签名里的类型在 trait 定义模块解析，impl 签名里的类型在 impl 定义模块解析，再比较实际类型身份；两个模块中的同名 struct 不能互相替代。缺失方法、父 trait 或签名不匹配的诊断指向对应 impl 所在文件。通过另一别名再次实现同一 trait 仍属于重复 impl。
泛型函数、方法和类型别名可写 `T::Item`。解析首先检查 `T` 声明的 bound（包含父 trait），唯一提供 `Item` 的 trait 决定投影归属，然后才替换调用处的具体类型。实际类型实现的其他 trait 不会混入该投影的候选。

例如 `fn read<T: Source>(value: T) -> T::Item` 中的 `Item` 来自 `Source`。若声明为 `T: Source + Other` 且两个 trait 都声明 `Item`，应写 `<T as Source>::Item`。缺少相应 bound 或声明歧义时，即使泛型函数未被调用也会报告诊断。该规则同样适用于函数体局部标注和 `type Output<T: Source> = T::Item`，跨模块导入的 trait 别名保留原声明身份。
可以使用完全限定投影消除歧义：

```rust
let left: <Both as Left>::Item = 1;
let right: <Both as Right>::Item = "right";
```

基础标量、函数、引用及标准库声明的条件 Copy 容器（例如 `Option<T>`）遵循各自的 trait 实现。
用户 struct/enum 必须显式声明 `impl Copy` 或 `#[derive(Copy)]`；即使所有字段都为 Copy，
空结构体或当前为 unit 变体的 enum 也不会自动获得 Copy，未声明的值仍按 move 处理。
Copy 还要求实现其父 trait `Clone`，通常一起写 `#[derive(Clone, Copy)]`。
检查以整个类型为准：struct 的全部字段、enum 所有变体的全部字段都必须为 Copy，
嵌套用户类型也必须各自显式实现 Copy。解释器、VM、加载后的字节码及原生布局遵循同一规则。
命名类型的 `Clone` bound 和 `.clone()` 方法也要求显式实现 `Clone`；
显式复制拥有型值使用 `value.clone()` 或 `Clone::clone(&value)`，类型须实现 `Clone`。

Struct 和 enum 可通过 `#[derive(Clone)]` 生成逐字段调用 `Clone` 的实现；enum 支持 unit、tuple 和 record 变体。
`#[derive(Copy)]` 生成标记实现，并继续检查所有字段是否为 Copy。两种派生可以组合使用：

```rils
#[derive(Clone, Copy)]
struct Point { x: i32, y: i32 }
```

这两种派生都支持泛型 struct 和 enum 的 unit、tuple 与 record 变体。派生器保留类型参数原有约束，
并分别增加 `T: Clone` 或 `T: Copy`，生成普通条件 impl；需要更宽松的条件时可手写实现。

```rils
#[derive(Clone, Copy)]
struct Holder<T> { value: T }

fn duplicate<T: Copy>(value: T) -> (T, T) { (value, value) }
let value = Holder { value: 21 };
let pair = duplicate(value);
value.value + pair.0.value
```

`Holder<i32>` 可复制，`Holder<string>` 仍按 move 处理。即使类型参数未出现在字段中，显式声明的
条件也必须满足；enum 检查全部变体。泛型函数体不能因为某次传入的是整数，就省略重复读取所需的
`Copy` 约束；可以改用引用、增加 `T: Copy`，或使用 `T: Clone` 与显式 `.clone()`。

标准库方法的条件同样参与共享静态检查。例如 `Cell<T>::get()` 要求 `T: Copy`，
`fn read<T: Copy>(cell: &Cell<T>) -> T { cell.get() }` 可以使用；省略 bound 时，
即使函数尚未被调用也会报告错误。类型别名和类型限定调用保留同一约束，
`Cell<T>::set`、`replace` 不要求 Copy。详见 [Cell](05-data-types-and-collections.md#cell)。

struct 和 enum 可使用 `#[derive(PartialEq, Eq, Hash)]` 作为 `HashMap` 的键或 `HashSet` 的元素。
每个字段都必须实现对应的 trait，包括 enum 所有变体中的字段。字段类型先按声明作用域解析，
因此类型别名、嵌套 `Option` / `Result` 和实现相应 trait 的用户类型都可参与；同名用户类型
不会被当作标准库类型。泛型类型的派生为类型参数增加相应的 trait 条件，具体实例仍须满足
字段约束；浮点数和引用不能满足 `Eq` / `Hash`。`Hash` 和 `Eq` 必须同时存在才能用作哈希键；
哈希集合使用用户定义的 `Hash` 与 `PartialEq`；相等的键必须产生相同的哈希。
`Hash::hash<H: Hasher>(&self, state: &mut H)` 可向哈希状态写入数据；
`core::hash::Hasher` 以 `write(&mut self, bytes: &[u8])` 和 `finish(&self) -> u64` 为必需方法，并提供
14 个与 Rust 标准库对齐的默认方法：`write_u8` / `write_u16` / `write_u32` / `write_u64` / `write_u128` / `write_usize`、
`write_i8` / `write_i16` / `write_i32` / `write_i64` / `write_i128` / `write_isize`、`write_length_prefix(&mut self, len: usize)`
与 `write_str(&mut self, s: &str)`（`&string` 可自动强制为 `&str`）。
`core::hash::DefaultHasher::new()` 创建标准哈希状态，用户也可自行实现 `Hasher`（只需实现 `finish` 与 `write`，其余默认方法均可继承或按需重写：
`write_u*` 默认按本机字节序调用 `write`，`write_i*` 按二进制补码位模式委托给对应 `write_u*`，
`write_length_prefix` 委托给 `write_usize`，`write_str` 依次调用 `write(s.as_bytes())` 与 `write_u8(0xff)`）。
派生 `Hash` 与内建类型的 `Hash::hash` 会按字段及具体 `Hasher` 类型分派到对应 `write_*` 实现，枚举还会写入变体标识；
支持 `h.write_*`、`Hasher::write_*`、`<T as Hasher>::write_*`、`T::write_*` 与泛型约束 `H::write_*` 调用，解释器、VM 和加载后的字节码采用相同语义。不应依赖哈希结果跨版本保持不变。
`BitFlags` 只由宿主 manifest 中标记为 flags 的 enum 自动实现；脚本 enum 当前没有位值语义，不能派生或手写实现该 trait。
整数类型实现 `Clone`、`Copy`、`Default`、`Eq`、`Hash`；浮点类型实现 `Clone`、`Copy`、`Default`，
但不实现 `Eq`、`Hash`；`string` 实现 `Clone`、`Default`、`Eq`、`Hash`，不实现 `Copy`。

使用 Rust 风格的 `impl Trait for Type`：

```rust
struct Point {
    x: i32,
    y: i32,
}

impl Describe for Point {
    fn describe(self) -> &str {
        "point"
    }
}
```

Trait impl 会验证：

- 所有必需方法均已实现
- 没有声明 trait 之外的额外方法
- 参数数量和参数类型一致
- `self` 的位置一致
- 返回类型一致，包括 `Self`
- 同一个 trait 不会对同一类型重复实现
- 遵守孤儿规则：本地 trait 可以为内建、结构类型及外部类型实现；外部 trait 则要求 Self 或某个 trait 类型参数是本地类型，且它之前不能出现未被覆盖的类型参数

项目内不同模块共享同一套 coherence 检查。通过 `use`、alias 或完整模块路径指向同一 trait 和
目标类型时，只允许一个 impl；不同模块中仅短名称相同的声明保持不同身份。内建类型、内建 trait
和 Host 类型属于外部身份。引用透传本地性；标准库显式将 `Box<T>` 标记为同样透传，
因此 `&Local`、`Box<Local>` 算本地，`Vec<Local>` 不算。普通容器覆盖其类型参数，
引用和 Box 不覆盖：`impl<T> Add<Local> for Vec<T>` 满足孤儿规则，
`impl<T> Add<Local> for Box<T>` 不满足。未来外部库声明也遵循同一规则。

例如本地 `trait Score { fn score(&self) -> i32; }` 可以有
`impl Score for bool { fn score(&self) -> i32 { if *self { 1 } else { 0 } } }`。
点号调用、泛型约束调用及 UFCS 共享完整的 Self 与 trait 身份；
`Vec<i32>` 和 `Vec<bool>` 可以有不同的实现，泛型头部可能相交的实现仍会被拒绝。
切片 `[T]` 可作为 impl 目标，实际使用仍须经过 `&[T]` 或 `&mut [T]`，不能成为拥有型值。
固有 `impl Type` 仅允许当前项目声明的 struct/enum；扩展内建或宿主类型应声明本地 trait。
用户裸类型参数目标的 blanket impl 与封闭的 callable trait 实现仍不开放。

## Default 与派生

`Default` 是 prelude 中的内建 trait，关联函数签名为 `fn default() -> Self`。基础标量的默认值分别是数值零、`false`、`'\0'`、空字符串和 `()`；tuple 与数组逐元素取默认值，`Option<T>` 默认为 `None`。`Vec<T>`、`VecDeque<T>`、`BinaryHeap<T>`、`HashMap<K, V>`、`BTreeMap<K, V>`、`HashSet<T>` 和 `BTreeSet<T>` 默认为空集合，不要求元素或键值类型实现 Default。引用、函数、`Result<T, E>` 和宿主对象没有隐式默认值。

字符串默认值可以直接调用关联函数，也支持类型别名和 trait 导入别名：

```rust
use core::default::Default as Empty;
type Text = string;

let direct = string::default();
let aliased = <Text as Empty>::default();
assert!(direct.is_empty() && aliased.is_empty());
```

这些调用执行标准库的字符串 Default 方法，生成独立的空字符串。tuple、数组和派生字段中的字符串也逐项构造，不需要 Clone；字符串仍为非 Copy 值，赋值、传参和返回遵循 move 规则。解释器、VM 与加载后的字节码使用相同语义。

全部整数宽度与 `f32`、`f64` 同样支持关联调用、UFCS 及类型和 trait 别名，且保留具体数值类型。整数默认值是零，浮点默认值是正零；这些值仍为 Copy：

```rust
type Small = i16;
let count = Small::default();
let real = <f32 as Default>::default();
assert!(count == 0i16);
assert!(real == 0.0f32 && real.is_sign_positive());
```

数值 Default 使用标准库类型族的 Rust trait 方法，tuple、数组和派生字段也通过同一入口构造；解释器、VM 与加载后的字节码保持一致。

Option 同样支持关联调用、UFCS 和别名，返回值保留完整元素类型。元素不必实现 Default，
因此 `Option<fn(i32) -> i32>`、`Option<Result<T, E>>` 或包含自定义非 Default 类型的 Option 也可默认构造：

```rust
let text: Option<string> = Option::default();
let number = Option::<i32>::default();
let callable = <Option<fn(i32) -> i32> as Default>::default();
assert!(text.is_none() && number.is_none() && callable.is_none());
```

这些调用和派生字段中的 Option 都执行标准库的同一 Rust Default 方法。

Struct 可以使用 Rust 风格派生：

```rust
#[derive(Default)]
struct Settings {
    enabled: bool,
    retries: i32,
}

let settings = <Settings as Default>::default();
```

tuple、数组以及派生的字段默认值会递归调用实际类型的 Default 实现；数组为每个元素单独构造默认值，不需要 Copy 或 Clone：

```rust
struct Seed { value: i32 }
impl Default for Seed {
    fn default() -> Self { Seed { value: 41 } }
}

#[derive(Default)]
struct State {
    pair: (Seed, Vec<Seed>),
    seeds: [Seed; 2],
    queue: VecDeque<Seed>,
}

let mut state = <State as Default>::default();
state.seeds[0].value = 42;
assert!(state.seeds[1].value == 41);
assert!(state.pair.0.value == 41 && state.pair.1.is_empty());
assert!(state.queue.is_empty());

type Seeds = Vec<Seed>;
let values = Seeds::default();
assert!(values.is_empty());
```

类型别名的关联调用会保留目标声明与具体泛型实参，也支持泛型别名和模块限定路径，例如 `type Items<T> = Vec<T>` 后调用 `Items::<Seed>::default()`。导入别名和 UFCS 使用同一声明身份。用户类型即使命名为 Vec、HashMap 等，也必须自行实现 Default，不会自动获得标准库集合的默认值。

派生生成器由 Rust 标准库的 `Default` 定义模块注册，在前端生成普通的 `impl Default`，因此解释器、字节码编译器和 Analyzer 使用同一模型。每个字段类型都必须实现 `Default`，否则诊断会指向对应字段。同一类型不能同时派生并显式实现 `Default`。派生模型为泛型字段记录所需的 `Default` bound，并在具体实例调用时检查。

bool、char 和 unit 的关联 Default 调用同样使用标准库实现，类型别名与 trait 别名保持原类型：

```rils
let flag = bool::default();
let marker = char::default();
let empty = <() as Default>::default();
assert!(!flag && marker == '\0' && empty == ());
```

用户泛型函数和 impl 方法体内的 `T::default()` 和 `<T as Default>::default()` 可使用实参、owner、显式类型参数或预期返回类型建立的具体绑定；解释器、VM 与加载后的字节码行为一致。

Trait 方法保留其 trait 身份。同一类型可以实现多个带同名方法的 trait；普通方法调用只有在
候选唯一时才会自动选择，否则必须使用 UFCS：

```rust
Left::value(&both);
<Both as Right>::value(&both);
```

`Type::method(receiver, ...)` 可调用固有方法或唯一的 trait 方法；多个 trait 同名时必须指定 trait。
固有方法始终优先于同名 trait 方法。类型路径和 UFCS 不执行接收器自动借用，因此 `&self` 和
`&mut self` 方法需要显式传入引用。
用户定义的 trait 也可以写成 `let result = Left::value(&both);`。当接收类型和 trait 实例已确定时，`result` 的类型由该方法的返回类型推导。
`Iterator::next(&mut iterator)`、`Clone::clone(&value)` 等 trait 路径调用可在解释器和字节码 VM 中使用；
标准库原生方法按 trait 导出符号分派，脚本类型则调用其对应的 trait impl。
标准库默认方法同样支持 trait 路径、导入别名和 UFCS，例如
`Iterator::count([1, 2].into_iter())`、`<Iter<i32> as Iterator>::nth(&mut iterator, 1)`。
它们与方法语法执行同一份默认方法体；接收类型的显式 trait 实现可覆盖默认行为。

标准库 trait 的原生方法也可以使用方法语法，包括满足约束的 `Option<T>`、`Result<T, E>`、tuple 和数组。例如 `value.hash(&mut state)` 会借用 `value`，并通过字段的 `Hash` 实现处理嵌套用户类型；与 `<Type as Hash>::hash(&value, &mut state)` 使用同一实现。

泛型参数支持一个或多个 trait bound：

```rust
fn describe<T: Describe>(value: T) -> &str {
    value.describe()
}

fn combine<T: Left + Right>(value: T) -> i32 {
    value.left() + value.right()
}
```

Struct、enum、函数、固有 impl 和方法的泛型参数都可以带 bound。泛型 trait impl 支持无条件实现与参数约束：

```rust
impl<T> Describe for Wrapper<T> {
    fn describe(self) -> &str {
        "wrapper"
    }
}
```

```rust
impl<T: Clone> Clone for Wrapper<T> {
    fn clone(&self) -> Self {
        Wrapper { value: self.value.clone() }
    }
}
```

只有具体 `T` 满足约束时，`Wrapper<T>` 才实现 `Clone`。约束可递归经过用户类型、tuple、数组和标准库容器，trait 的模块身份及类型实参参与匹配。关联类型解析和字节码动态方法登记也检查条件。查询缓存限于一次求解，循环或过深的约束不会被当成成功。

实现匹配只绑定该 `impl` 声明的类型和 const 参数，不能把调用方尚未确定的泛型参数改成某个具体类型。例如 `impl Inspect for Wrapper<i32>` 不能证明任意 `Wrapper<T>` 实现 `Inspect`。重复出现的参数必须对应同一类型或数组长度；引用可变性、数组与切片、函数参数列表也参与身份判断。调用参数的类型推断和允许的引用／切片转换仍在调用处处理，不用于证明不同类型拥有同一个 trait 实现。

若 impl 的部分参数只能从方法实参确定，例如跨类型比较中的右侧类型，调用处先补齐这些参数，再检查完整 trait 约束。调用方与 impl 中同名的泛型参数保持各自身份，关联类型和方法选择不会借此获得未声明的约束。

同一 trait 与名义类型仍只允许一个 impl；目前不按约束区分重叠或互斥的多个实现，也不支持特化。
条件 `Copy impl` 与所有权分析共用约束查询，要求在声明的假设下全部字段为 Copy、父 trait Clone 成立。
`impl Copy for Holder<i32>` 这类特化目标仍不支持；应声明 `impl<T: Copy> Copy for Holder<T>`。
`where` 与用户 blanket impl 也暂不支持。

标准库提供一项通用实现：任何实现 `Iterator` 的类型同时实现 `IntoIterator`，
`Item` 为其 `Iterator::Item`，`IntoIter` 为该类型自身，`into_iter(self)` 直接返回自身。因此自定义迭代器只需实现
`Iterator`，即可用于 `for`、调用 `.into_iter()` 或通过
`<MyIterator as IntoIterator>::into_iter(value)` 调用。再为同一类型显式实现
`IntoIterator` 会与这项通用实现冲突。当前用户代码仍不能声明新的 blanket trait impl。
这项实现的约束、关联类型和方法体来自同一标准库声明；泛型参数只有 `I: Iterator`
约束时，也可使用 `IntoIterator` 及其关联类型。调用实际方法体，固有同名方法仍优先于
方法语法中的 trait 候选；`for` 始终选择标准的 `IntoIterator` 实现，并用标准
`Iterator::next` 推进。类型的同名固有方法或其他 trait 的 `next` 不参与循环推进选择；
显式 `.next()` 则仍遵循普通方法解析规则。
显式实现 `IntoIterator` 时需声明 `Item` 和 `IntoIter`；`IntoIter` 必须实现 `Iterator`，
且 `Item` 必须与 `IntoIter` 的 `Iterator::Item` 一致。

### 关联类型等式约束与标准转换 / 收集 Trait

Trait bound 支持关联类型等式约束（如 `I: IntoIterator<Item = T>`、`I: Iterator<Item = i32>`），可用于函数、方法、结构体、枚举及 `impl` 的泛型参数，并参与泛型类型参数反向推导与关联类型投影解析：

```rils
fn collect_all<T, I: Iterator<Item = T>, B: FromIterator<T>>(iter: I) -> B {
    iter.collect()
}

struct Pipe<I: Iterator<Item = i32>> {
    iter: I,
}
```

标准库从 `core::convert`（`std::convert` 与 prelude 重导出）提供 `From<T>`、`Into<T>`、`TryFrom<T>` 与 `TryInto<T>`，并内置三项标准 blanket impl：

- `impl<T> From<T> for T`（反身转换，`from(value)` 原样返回）
- `impl<T, U: From<T>> Into<U> for T`（实现 `From<T> for U` 自动获得 `T::into() -> U`）
- `impl<T, U: TryFrom<T>> TryInto<U> for T`（`type Error = <U as TryFrom<T>>::Error`，自动获得 `T::try_into() -> Result<U, Error>`）

用户类型通常只需实现 `From` 或 `TryFrom` 即可自动使用 `.into()`、`.try_into()`（配合 `?`）与 `T: Into<U>` / `T: TryInto<U>` 泛型约束；与标准 blanket impl 重叠的实现（例如手写 `impl From<Local> for Local`，或在已有 `From<T> for U` 时再写 `impl Into<U> for T`）会在静态一致性检查阶段拒绝。无法从目标上下文推断类型时（如裸 `let x = 1i32.into();`、`let x = (0..3).collect();`）会在静态检查报错，需要补充类型标注或方法 turbofish。

`core::iter`（`std::iter` 与 prelude 重导出）同时提供 `FromIterator<A>`、`Extend<A>` 与 `Iterator::collect<B: FromIterator<Self::Item>>(self) -> B`。标准库集合、`string`、`Option<T>`、`Box<T>` 与数值类型均已接入上述 trait；自定义类型实现 `FromIterator` / `Extend` 后同样可接入 `.collect::<MyType>()`、`iter.partition::<MyType, _>(...)` 与泛型 `C: Extend<T>`。`core::iter::Sum<A = Self>`（由 `core::iter` 与 `std::iter` 导出、不自动注入 prelude，与 Rust 标准库保持一致）为 14 种内建数值类型提供拥有型与共享借用求和实现（`Sum<T>` 与 `Sum<&T>`），用户类型亦可通过 `use core::iter::Sum;` 实现自定义 `impl Sum` / `impl Sum<T>` 并直接接入 `Iterator::sum`。

`core::str::FromStr`（由 `core::str` 与 `std::str` 导出，不自动注入 prelude）声明关联错误类型 `type Err;` 与 `fn from_str(s: &str) -> Result<Self, Self::Err>;`；标准库已为全部 12 种整数、2 种浮点、`bool`、`char` 与 `string`（`Err = ()`）实现 `FromStr`，用户类型实现 `FromStr` 后可直接配合 `str::parse`（支持 turbofish、期望返回类型推导与 `?`）及 `FromStr::from_str(...)` 使用。

关联类型值（`type Target = str;`）与 trait 约束中的关联类型等式绑定（如 `T: core::ops::Deref<Target = str>`、`T: Deref<Target = [u8]>`）允许绑定 unsized 切片类型 `str` 与 `[T]`；`string` 通过内置 `impl core::ops::Deref for string { type Target = str; ... }` 将只读字符串方法转发统一纳入标准 `Deref` 协议，支持 `&*s`、`Deref::deref(&s)` 与泛型 `T: Deref<Target = str>`，同时保持禁止在值位置解引用 `*s` 或可变借用 `&mut *s` 的 unsized 约束。

Trait 本身也可以声明类型参数，impl 必须给出相同数量的类型实参，方法签名按这些实参检查：

```rils
trait Transform<T> {
    fn apply(self, value: T) -> T;
}

struct Echo { value: i32 }
impl Transform<i32> for Echo {
    fn apply(self, value: i32) -> i32 { value }
}
```

标准库从 `core::ops` 导出 `FnOnce<Args, Output>`、`FnMut<Args, Output>`、
`Fn<Args, Output>`，其中 `Args` 是参数 tuple。`Fn` 可用于需要 `FnMut` 或
`FnOnce` 的位置，`FnMut` 可用于需要 `FnOnce` 的位置。精确函数类型还必须与约束中的
参数和返回类型相同。参数 tuple 不限制为 0～4 项：

```rils
fn invoke<T, F: Fn<(T,), T>>(value: T, callback: F) -> T {
    callback(value)
}
```

共享前端在执行或编译前核对回调的参数、返回类型和捕获行为，Analyzer 使用同一诊断。只读捕获可满足 `Fn`，
修改捕获值的函数满足 `FnMut` 和 `FnOnce`，消费非 `Copy` 捕获值的函数只满足
`FnOnce`。不带捕获的普通函数满足全部三种约束。当前分类对不能证明可重复调用的
情况采取保守结果；函数类型本身仍只记录签名，不能单独证明捕获行为。
这三个 trait 由标准库封闭，不能用 `impl FnOnce/FnMut/Fn for 自定义类型` 手写实现。
`FnOnce` 约束只保证一次调用：调用会消费回调，后续使用以及循环中可能重复消费会在静态阶段报错。
互斥分支可以各调用一次。需要重复调用时，声明 `FnMut` 或 `Fn` 约束；这些约束允许重复调用，
但不代表泛型参数可以按值复制。函数签名 `fn(...) -> ...` 不包含捕获能力；未知来源不能证明满足 `Fn` 或 `FnMut`，直接调用时仍由实际函数值检查是否已经消费。
函数值的能力随赋值、返回和字段投影传播；解释器和 VM 还在调用边界检查能力，并共享一次性调用状态以防止别名重复消费。

泛型自由函数、方法、类型声明（`struct`、`enum`、`type` 别名）以及固有/trait `impl` 级别的 `Fn*` 约束均支持解释执行、编译及字节码保存加载，复用现有具体类型实例化。
显式类型实参（例如 `invoke::<i32, fn(i32) -> i32>` 或 `BoxedFn::<fn(i32) -> i32>::twice`）只确定签名，不会移除调用能力要求；类型声明与 `impl` 上的 `Fn*` 约束会在构造、别名标注、模式匹配与调用边界统一检查签名和捕获能力，同时拒绝通过借用调用 `FnOnce` 字段。
普通 trait bound 使用共享声明查询检查。原生回调桥接同时保留 Rust 声明的调用能力要求：
`core::ops::apply_twice` 要求 `FnMut`，Option/Result 的现有回调方法要求 `FnOnce`。
直接调用由共享前端检查，函数别名仍在原生入口检查实际能力；检查发生在方法体执行前，不因当前分支未调用回调而省略。
传递未知来源的 `fn(...) -> ...` 回调给需要重复调用的原生函数时，应将转发参数改为带 `FnMut` 或 `Fn` 约束的泛型参数。
更多 receiver 与引用、容器转换仍在完善。

`Debug` 是内建格式化 trait，Struct 与 enum 可以通过派生生成结构化调试表示：

```rils
#[derive(Default, Debug)]
struct State<T> {
    value: T,
}

#[derive(Debug)]
enum Message {
    Empty,
    Text(string),
}

println!("state = {:?}", state);
println!("state = {:#?}", state);
```

派生会递归检查字段并为泛型参数补充 `Debug` bound；字段格式化会继续调用字段类型自己的
`Debug::fmt`。`Display` 表示面向用户的稳定文本形式，不会自动派生。自定义实现通过
`Formatter::write_str` 写入结果：

```rils
impl core::fmt::Display for Point {
    fn fmt(
        &self,
        formatter: &mut core::fmt::Formatter,
    ) -> Result<(), core::fmt::FormatError> {
        formatter.write_str("point")
    }
}
```

`Formatter` 由格式化宏临时提供，不能由脚本自行构造或保存。解释器和字节码 VM 都会在 `{}`、
`{:?}` 处调用实际 trait 实现；`#[derive(Debug)]` 也使用同一分派通路。

格式化检查按实际 trait 声明解析；用户定义的同名 `Debug` 不等同于 `core::fmt::Debug`，
模块内与内建集合同名的类型也不会自动获得集合的格式化能力。泛型方法体使用 impl 和方法
各自声明的约束，例如在 `impl<T: Debug> Wrapper<T>` 中可对 `T` 使用 `{:?}`；缺少约束时
即使方法尚未调用也会报告错误。

当前暂不支持：

- trait 对象和 `dyn Trait`
- 关联常量
- `where` 子句
- 用户 blanket impl 和特化

条件 impl 已支持。对具体 receiver，先按泛型实参检查每个实现的 bound，再选择同名方法的签名和
调用目标；固有方法优先于 trait 方法。只有一个 trait 候选满足条件时使用该实现，多个满足时报告
歧义，需使用 `<Type as Trait>::method` 明确选择。全部不满足时报告缺失约束。
类型别名和显式 owner 实参路径采用同样的规则，例如 `Alias::method(&value)` 和
`Holder::<i32>::method(&value)`。

所有权检查也按选中的声明确定 receiver：`self` 消费非 Copy 值，`&self` 共享借用，
`&mut self` 要求可变访问。不同条件 trait 的同名方法不会因 impl 声明顺序而互相覆盖；
若类型参数需要从方法实参推断，先补全 trait 实例再判断。绑定方法值遵循同一选择结果：
拥有型 receiver 会移入函数值，借用型 receiver 不能被绑定方法值捕获。

具体类型的关联投影同样只使用满足约束的实现，例如 `Alias::Item`；多个可用定义不会因为最终
类型相同而合并。泛型函数、方法和别名中的 `T::Item` 则先按声明的 bound 确定所属 trait；多个 bound
提供同名项时写为 `<T as Trait>::Item`。父 trait 的方法和关联函数也通过同一继承查询选择；同一声明经过菱形继承的多个路径只算一个候选，不同 trait 即使签名相同也不能静默合并。

例如 `trait Child: Parent {}` 配合 `fn read<T: Child>(value: T)`，可在函数中调用 `value.read()`，也可用 `T::create()` 调用 `Parent` 声明的关联函数。调用身份来自 bound，不会被具体类型上其他 trait 的同名方法改变。共享/可变引用 receiver、父 trait 默认方法和显式实例化的泛型函数值使用相同规则。

trait 默认方法支持跨文件声明、导入别名和重导出。项目模块加载完成后统一补齐未显式实现的方法；方法体中的自由名称和签名中的类型名仍在 trait 定义模块解析，`Self` 和关联类型则代入当前 impl。调用文件的同名函数不会改变默认方法的行为，显式实现始终覆盖默认方法。`impl api::Trait for Type` 可直接使用模块路径；路径前缀表示模块，末段必须是类型或 trait，模块本身不能用作类型。

内联模块及嵌套模块遵循同一规则，即使安装 impl 时定义模块仍在初始化，默认方法也绑定到该模块的真实环境。方法体可以使用定义模块中的私有辅助函数、导入别名和 `self::` / `super::` 路径；这些名称不会被 impl 所在模块的同名声明替换，辅助函数的可见性声明保持不变。

嵌套关联类型目前可写显式限定形式 `<<T as Outer>::Item as Inner>::Item`，也可以放入类型别名。具体实例化后逐层归约；内层缺少约束或有多个候选时，即使声明未被调用也会诊断。关联项约束推导、未限定链式投影和泛型聚合字段仍有待完善。

### 数组签名中的 const 长度参数

函数和方法签名支持 `const N: usize`，在 `[T; N]` 中保留长度关系，调用时从数组实参推导。
同一调用中重复使用的 `T` 和 `N` 必须一致；数组不能被整数、字符串或其他容器替代。

```rils
fn first<const N: usize>(values: [i32; N]) -> i32 { values[0] }
let value = first([1, 2, 3]);
```

当前 const 参数支持范围是数组签名与调用推导，不包含 const 表达式计算、函数体中的 const
值读取、默认 const 参数或显式 const 实参。`Vec::from` 等数组转集合构造统一通过标准库
`impl<T, const N: usize> From<[T; N]> for Vec<T>` 提供，不再使用 `_` 放宽输入类型。
