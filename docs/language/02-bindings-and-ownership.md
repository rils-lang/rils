# 变量、作用域与所有权

[← 返回语言手册目录](README.md)

已使用原生布局的 `Option<T>` / `Result<T, E>` 在赋值和可变引用写回时按目标布局消费新值，不要求非 Copy 内容实现 Clone。局部变量、字段及元组/数组元素在 move 后重新赋值仍保留其声明见证和注册操作；转换失败不会替换槽位内原有值。

透明类型别名不创建新的类型身份：参数、返回值、局部声明和字段中的别名按定义处展开，包括链式泛型别名。跨模块的同名类型保留各自的完整声明路径；为原生 `Option<T>` 字段或局部变量赋值 `None` 时，布局继续由目标的具体 `T` 决定。

局部绑定没有显式类型标注时，原生存储也使用前端推导结果；例如 `let value = Some(Item { value: 37 });` 在 Item 布局可解析时采用原生 Option。类型化元组和数组在初始化、函数参数及返回时递归应用具体声明；内部的 `Option<用户类型>` / `Result<用户类型, E>` 在布局可解析时采用原生存储。转换按所有权移动内容，不需要用户类型实现 Clone；嵌套元组和数组也适用。

## 变量与作用域

省略 `let` 的类型标注时，检查器会结合初始化式和后续使用确定完整类型。比如把 `Result<u8, string>` 的成功值与无后缀的 `0` 作为两个 `match` 分支，绑定会推导为 `u8`。检查结束时若仍缺少类型信息，即使绑定从未被读取，也会报错。可以写出所需类型，例如 `let pending: Option<u8> = None;`。泛型函数体仍可使用声明的类型参数。

变量默认不可变，并且声明时必须初始化：

```rust
let name = "Rils";
let mut count: i32 = 0;
count = count + 1;
```

局部 `let` 同样支持不可反驳模式解构（元组、定长数组、结构体、单变体枚举、通配符 `_` 与 `@` 绑定），以及需要处理可反驳模式的 `let ... else`（`else` 块必须通过 `return`、`break`、`continue` 或无限循环发散，且不能访问模式中引入的绑定）；模式中的每个绑定都可单独加 `mut`：

```rust
let (mut left, right) = (10, 20);
let Point { mut x, y } = point;
let Some(value) = opt else {
    return 0;
};
```

解构 `&mut` 结构体或元组（如 `let (a, b) = &mut pair;`、`let Point { x, y } = &mut p;`）会按不相交字段拆分可变借用，并在各子绑定 NLL 最后使用点释放原绑定；`let ... else` 匹配失败时会在进入 `else` 块前释放临时 scrutinee 持有的借用租约。`const` 与 `static` 仅允许单个标识符绑定且不支持 `else`。

同一作用域内与内部作用域均支持通过新的局部 `let` 遮蔽（重绑定）之前的局部绑定或函数/闭包参数，并允许改变类型与可变性（初始化表达式在建立新绑定前求值，如 `let a = 1; let a = a + 1; let a = "aa";`）；同作用域重复的 `const`、`static`、函数、类型声明、参数以及同一模式内的重复绑定仍会被拒绝。函数采用词法作用域，嵌套函数与闭包可以捕获外部绑定。

### 所有权、移动与局部引用

解释执行和编译共用源码所有权检查。`Engine::eval`、`Engine::eval_file` 也会在执行任何
脚本语句之前拒绝当前源码中已能静态确定的所有权错误，包括未调用函数体中的错误。
例如，借用 receiver 的绑定方法不能作为函数值传递；从迭代器取得的借用结果仍存活时，
不能消费该迭代器，需先结束借用所在的词法作用域。运行时仍校验实际值、投影和租约，
这不表示对跨次 `Engine::eval` 状态或所有泛型实例都已完成静态证明。

`()`、`bool`、整数、浮点数、函数与共享引用 `&T` 具备 `Copy` 能力；独占可变引用 `&mut T` 为 `!Copy + !Clone`（默认 move，仅在显式目标类型为 `&mut T` / `&T` 的强制位点执行隐式 reborrow）；Option/Result 等标准库容器
按其声明的 trait 约束判断。用户 struct/enum 只有显式 `impl Copy` 或 `#[derive(Copy)]`
且实现 `Clone` 后才可复制；还需全部字段（enum 的所有变体）都为 Copy。
仅含 Copy 字段、空类型或当前为 unit 变体不会自动获得 Copy。
其他值默认拥有唯一所有者，赋值、传参和返回会移动所有权：

```rust
let text = "hello".to_string();
let moved = text;
println!("{}", &moved); // 只借用 `moved`，不会 move
```

需要独立副本时必须显式克隆。`clone` 接受引用，因此不会移动原值：

```rust
let text = "hello".to_string();
let copied = text.clone();
```

静态字符串字面量 `"hello"` 及其经 `const`/`static` 传播的 `&str` 具有静态来源，属于 `Copy`，可直接存入顶层绑定、跨作用域返回或被闭包捕获；而从局部 `string` 借出的 `&str` 仍受下述词法借用与 NLL 约束。

`&T` 是局部只读（共享）引用，`&mut T` 是局部独占可写引用。Rils 采用 Rust 式独占可变借用规则（Aliasing XOR Mutability）：

- 同一 place 在同一存活区间内，可以同时存在任意多个 `&T`，或至多一个 `&mut T`，两者不能重叠；`&mut T` 存活期间原绑定被冻结，禁止通过原路径读、写、移动或再次借用。
- `&T` 实现 `Copy + Clone`；`&mut T` 不实现 `Copy` 也不实现 `Clone`（无类型标注的 `let r2 = r1;` 会移动 `r1`）。
- **隐式与显式 reborrow**：向期望 `&mut T` / `&T` 的参数、带类型标注的 `let`、赋值、`return`/`break`、`match` scrutinee 或方法 receiver 传入 `&mut T` 时自动执行 reborrow（无需手动 `&mut *r`），子借用期间父引用被冻结，子借用结束后恢复可用。
- **NLL 最后使用点释放**：引用借用的存活期止于其最后一次使用，而不必等待词法作用域结束；编译器与解释器会在最后使用点同步提前释放对应的运行时租约，因此可紧接着重新借用、移动或结构化修改原值。
- **不相交字段拆分与保守索引**：结构体具名字段（`&mut p.x` 与 `&mut p.y`）和元组下标字段（`&mut t.0` 与 `&mut t.1`）以及经 `&mut Pair` 拆分的字段引用互不冲突；数组与 `Vec` 索引借用（`&mut a[i]` 与 `&mut a[j]`）因索引为运行期值而按保守冲突处理。

```rust
fn add(value: &mut i32, delta: i32) {
    *value = *value + delta;
}

let mut answer = 0;
{
    let r = &mut answer;
    add(r, 20);      // 隐式 reborrow，调用结束后 r 仍可用
    add(r, 22);
    // r 的最后一次使用已结束（NLL），此后可直接读取或再次借用 answer
}
assert!(answer == 42);
```

原生容器中的用户记录同样支持多层字段与索引引用，例如 `&mut item.inner.count`、
`&mut item.items[0].count`；RefCell 借用、参数以及 `&self` / `&mut self` 方法 receiver
保留原对象与路径，写入会反映到容器原值。通过引用读取拥有型字段仍要求 Copy；借用非 Copy
字段应显式使用 `&` 或 `&mut`。存在后代字段引用时，不能替换其父字段。

不可变 tuple 中保存的 `&mut T` 仍可用于修改被引用的值或再借用其字段：

```rust
struct Item { value: i32 }
let mut item = Item { value: 1 };
let pair = (&mut item, 0);
pair.0.value = 41;
let field = &mut pair.0.value;
*field = 42;
```

可写性由实际访问路径决定。共享引用不能用于取出内部的 `&mut`，也不能取出包含可变引用的聚合值；需要读取时，可沿共享路径借用目标：

```rust
struct Item { value: i32 }
let mut item = Item { value: 42 };
{
    let pair = (&mut item, 0);
    let view = &pair;
    let read = &view.0.value;
    assert!(*read == 42);
    // let write = view.0;  // 共享路径不能取出可写引用
}
```

读取和投影引用时最多跟随 256 层嵌套引用；超过限制或遇到循环引用时会报错。

`&mut T` 本身不再实现 `Copy` 或 `Clone`，因此含 `&mut T` 的聚合类型（如 `Option<&mut T>`、`(&mut T, i32)`）也不满足 `Copy` / `Clone` 约束；共享路径下的字段投影与标准库 `Clone` 同样禁止取出或复制 `&mut T`。解析时保留 trait 身份，同名固有方法或用户 trait 不会被当成标准库 `Clone`。已知逐字段复制的标准组合类型
和派生实现按实际字段检查，不把未存储的泛型参数当作字段；用户手写 Clone 可以选择不复制含引用的字段，
其方法体按实际访问检查。类型级检查不区分 `Option` 当前是否为 `None`。

`Option` 和 `Result` 克隆活动分支，tuple 和数组逐项调用元素的 `Clone`，包括嵌套用户类型的手写实现；
`VecDeque::front_cloned/back_cloned` 及 Hash/BTree 集合中使用上下文的克隆操作也会分派元素实现。
这些操作保留共享访问权限，并校验返回值的布局。`HashMap::keys_cloned/values_cloned` 也按键或值的声明
调用 `Clone`，返回独立的拥有型迭代器。引用作为克隆值时保留引用层级和身份。

模块级泛型自由函数中的共享投影或已知逐字段 `Clone` 调用，可能在声明处尚无法确定引用权限。字节码编译器会在函数
具体实例化后再次检查，并把诊断定位到函数体中对应的表达式；跨文件调用也保留原始文件位置。例如：

```rust
fn read<T: Copy>(input: &(T,)) -> T { input.0 }

fn example() {
    let mut number = 1;
    let pair = (&mut number,);
    // let write = read(&pair); // 具体的 T 是 &mut i32，不能从共享路径取出
}
```

泛型方法、局部泛型函数和未能解析的类型尚未全部覆盖实例化后的静态诊断。解释器没有字节码实例化阶段，对可遍历的
值继续在运行时检查；opaque 标准库值和宿主对象的内部子值尚无统一遍历协议，不能假定这些内部引用
都能被运行时检查。

Rust 宿主的 `RilsValue::field()` 可直接借用带声明上下文的原生用户记录，并保留原对象与词法路径；字段名和类型查询不会复制非 Copy 负载。`with_ref::<i32, _>()` 等读取按实际叶子布局处理组合字段与独立包装值，借用字段 handle 不能通过 `into_owned` 移出。普通脚本 struct/enum 已使用原生构造与字段投影，支持字段 move、部分 move 检查和恢复；宿主访问方式见 [Rust 嵌入](../rust-embedding.md)。

引用当前受以下限制：

- 不能成为全局绑定，不能被闭包捕获。
- 可以存入 `Option<&T>`、`Result<&T, E>`、`Vec<&T>`、tuple、array、HashMap value
  以及泛型 struct/enum 实例，但这些值仍不能跨越引用本身的词法作用域。
- 来自函数参数的引用可以作为函数返回值；来自函数局部值的引用不能返回。
- 直接声明为 `&T` / `&mut T` 的 struct/enum 字段仍被禁止；泛型字段实例可以携带引用。
- 可以引用局部变量、多层 struct 字段，以及通过引用访问的字段。
- 引用存在期间，所有者不能被移动、整体替换，或在有 `&mut` 存活时被原路径读写或再次借用；NLL 在引用最后使用点自动释放借用与运行时租约。
- 创建 `&mut` 需要可写的访问路径，例如 `let mut` 绑定的字段或已有 `&mut` 指向的字段；共享引用不能提供可写路径。

引用不会延长目标生命周期，也不需要显式生命周期参数；生命周期由词法作用域和引用来源自动推导。

这些规则也适用于原生组合存储中的引用。`Option<&mut T>`、`Vec<&mut T>` 和泛型字段实例
保存引用句柄及其词法租约；复制引用继续指向同一个来源，不会复制被引用的值。作用域检查沿实际
存活的布局字段和分支追踪来源，因此把局部引用放入 Option、Result 或用户记录后仍不能返回。
