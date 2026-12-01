# rils_stdlib

`rils_stdlib_macros` owns the declaration procedural macros; `rils_builtins_macros` generates the remaining module and prelude catalog. Native layout and element-read registrations are defined beside their Rust types as public `NATIVE_LAYOUT[_NAME]` and `NATIVE_ELEMENT[_NAME]` constants. `native_registry!("src/stdlib")` collects them into `src/native.rs` through the `rils_native` protocol.

Box/Rc/Weak select their Rust instances with `#[rils_native(opaque, RustTypePath)]`.
Generated layouts instantiate each language parameter as `DynamicValue` and do not resolve
indirect child layouts eagerly. Generated call adapters invoke the original Rust bodies,
including shared queries, consuming methods, cross-wrapper results and Option outputs.
The codec preserves child declarations through aggregate moves. Unconditional exported Clone
impls generate the corresponding borrowed hook, including Weak. The former `rc::native_storage`
helpers have been removed; Rust integrations use the standard-library wrappers and registrations.
Supported signature shapes and diagnostics are documented in the [macro guide](../rils_stdlib_macros/README.md).

Native formatting follows the same registration path through `NATIVE_FORMAT[_NAME]`.
`FormatRegistration::leaf::<T, Policy>()` reads an exact Rust leaf;
`projected::<Wrapper, T, Policy>()` uses one `LeafFormatPolicy<T>` for both the standalone
wrapper and its composed leaf. `with_type` restricts that physical mapping to its declared
Rils type, so another native type using the same Rust payload keeps its own methods.
`FormatRegistration::view(matches, format)` handles composed layouts and receives a child
visitor borrowed as `&dyn Fn`, which can retain the caller's declaration context.
All callbacks receive the shared `rils_syntax::format::FormatSpec`; the declaration
owns supported kinds, precision, signs and child formatting. The shared
`stdlib::fmt::finish_rendered` applies width, alignment and padding to rendered content.
`stdlib::fmt::format_arguments_with<T, E>` assembles placeholders using a caller-supplied
renderer and preserves its error type (`E: From<String>`), independent of execution values;
that renderer applies `finish_rendered` once. Aggregate policies pass only kind and alternate mode to
children. Numeric families generate these registrations from their existing declarations;
string, Option, Result and Vec register their policies beside their definitions.
`stdlib::fmt` registers structural policies for unit, tuples, arrays and nominal records
and variants. Execution supplies borrowed child access and custom native method dispatch.
`with_capability` adds declaration-owned format kinds and recursive child requirements;
`FormatRegistration::capability` registers semantic requirements without a renderer.
The frontend queries this metadata and resolves user traits by declaration identity;
registering a Rust renderer alone does not grant a language trait.

Formatter methods use `#[rils_context(public::handler::path)]`. The generated dispatcher
calls standard-library handlers through `rils_native::NativeCallContext`: checked reads,
short mutable access, layout resolution, projection, publication and generic trait/native
calls. Backend-owned values and callback errors stay in the backend. The standard library
owns derived Debug field traversal, variant selection, result validation and layout punctuation.
Callbacks run after releasing Rust mutable access; indentation is restored even on failure.
Borrowed nested views retain native method registrations and lexical reference owners.
Access is
borrowed throughout and does not require Clone or a temporary owned value. Builtin scalar
descriptors no longer duplicate `Display::fmt` handlers. Explicit custom native handlers
remain authoritative for their default rendering, including inside composed storage.

Rust integrations using the former public registration fields should switch to `view`,
and replace the callback's `bool` with `&FormatSpec`. Use `format_leaf` / `format_view` to
write into a Rust formatter or `render_leaf` / `render_view` to obtain text with explicit
errors; an absent registration returns `None`.

## Free functions

Ordinary `#[rils_fn]` functions receive an automatically generated Rust call bridge
from `#[decl_rils]`. `native::bridge::NativeBridge` supplies mapped leaf inputs and
a result sink; `NativeOutput::prepare` builds an `OutputPlan<T>` that moves Rust
results into the declared Rils layout. The same protocol serves numeric, string,
mapped primitive and finite-instance method results.
Public-field structs and unit, tuple and record enum variants derive this conversion
from the same declaration, including generic fields. Owned inputs use `NativeInput`
and consume the argument frame without Clone. Scalars, strings, Option/Result (including
Rust counterparts), pairs, Vec and finite native instances have standard decoders.
Add `#[rils_input]` to a public-field struct or enum to derive its ownership decoder;
recursive fields through Vec are supported. Input capability is explicit: an output-only
lazy iterator does not implicitly gain an input decoder. Private/opaque storage supplies
its own decoder beside the declaration.
Shared mapped inputs use `NativeBridge::with_ref` and `RilsHostType` for the duration of
the Rust call without copying the payload. Composed aggregates require checked views
through the storage/context protocols, not a Rust `&T` cast. Owned Display parameters
and variadic shared slices are supported; slice elements move into temporary Rust
storage owned by the call. Mutable-reference writeback remains unsupported here.

Migration: implement `NativeBridge::input<T: NativeInput>(Value)` and `with_ref` instead
of `input<T: RilsHostType + Clone>(&Value)`. Generated helpers now take `Vec<Value>`.
Low-level `HostFunctionHandler` and `BytecodeHostHandler` also consume `Vec<Value>`;
existing Engine/BytecodeHost borrowed registration methods keep their public signatures.
Direct calls to ordinary standard functions and string methods with owned parameters use
`call_native_owned_symbol`. Scalar callbacks share these input/output protocols; erased
generic callback values move directly with their existing type witnesses. The old
execution-only `NativeValue` and numeric input traits are removed.

IO and filesystem functions use this path, including `Result`, optional error paths
and `Vec<string>` results. Error classification stays beside `std::io`. Execution
installs host functions and nominal types from the shared declarations; it does not
maintain an IO function table or rebuild errors. Host functions retain capability-checked
bytecode imports and output-handler overrides. The execution-owned `NativeOutput`
trait and its per-type implementations have been removed.

Plans compose child plans for Option, Result, pairs, vectors, public records and
enum variants. `Iter<T>` prepares its item conversion once and supplies a lazy
native generator; nested iterators and optional iterators preserve their complete
types after exhaustion. The backend supplies layouts, caches plans by Rust TypeId
within its declaration context, registers generator handles and publishes values.
Each iterator also prepares its `Option<Item>` result layout once. Conversion errors
occur when the affected item is requested; dropping a partial iterator drops its remaining inputs.

Custom Rust output mappings now implement `prepare(&impl OutputContext)` instead
of `into_native(self, layout)`. Request children with `context.plan::<T>()`, then
return `OutputPlan::new(layout, move |value, layout| ...)`. A child is an `OutputRef<T>`;
its fallible `layout()` is available after preparation. `OutputPlans` reserves entries
before preparing their converters, supporting recursive records/enums through Vec
and Iter, including mutual recursion and empty containers. External references own
the plan group; internal recursive edges are weak. Preparation failures and panics
roll back newly created entries so a later request can retry.

Before preparation, `NativeOutput::register` visits child types through
`context.register::<T>()`; generators register their independent layouts through
`register_generator`. Declaration macros and standard-library composites generate
this traversal automatically. Custom composite mappings must forward registration
to their children, and backends using `OutputPlans` must delegate both `register`
and `plan` to it. This ensures recursive layout snapshots include all generator
registrations regardless of field order.

Plans may capture child references and declaration/layout metadata, but must not
capture their execution context or runtime values. When a child reference escapes
in a lazy result, promote it with `child.retain()?` during conversion; `Iter<T>` does
this automatically. Retaining during preparation is rejected to prevent ownership
cycles. A pending plan cannot be executed or queried for its layout before it is
ready; recursive structural mappings only capture its reference at that stage.

Mark public Rust functions inside `#[decl_rils(std::fs)]` with `#[rils_fn]` to export their
signatures and documentation to Rils. Unmarked functions remain Rust helpers. The Rust body is
kept as the implementation; the execution adapter converts Rils values at the boundary. For
example, `src/stdlib/fs.rs` defines the filesystem functions and their native bodies together.
Exported parameter types are preserved, including `[T; N]` with `const N: usize` and
formatting bounds such as `T: std::fmt::Display`. Unsupported type forms are compile errors;
`rils_any` and `rils_ref_any` are removed. `#[rils_variadic]` remains the explicit variadic
contract used by formatting macros. `write` and `write_line` require `Display`; their native
argument conversion invokes Rils trait dispatch before passing rendered text to Rust.

## 显式导出声明

`src/stdlib/ops.rs` 导出泛型 `FnOnce<Args, Output>`、`FnMut<Args, Output>` 和
`Fn<Args, Output>` trait；`Args` 使用 tuple 表示参数列表。解释器按签名和捕获行为
检查回调约束。Rust 侧用于绑定的 marker trait 封闭在私有模块中，外部 crate 不能
为自己的类型实现这些导出 trait。Rust 回调继续使用原生的 `std::ops::Fn*` 约束；
导出自由函数的桥接器按具体函数签名生成适配闭包，不对参数个数预设固定上限。
Option/Result 的回调方法已直接在带 `FnOnce` 约束、返回普通 Rust 值的方法上使用
`#[export_rils]`；宏生成隐藏的可失败实现供运行时桥接调用。导出方法默认生成原生符号，
无需额外的后端标记。Vec、VecDeque、BinaryHeap、HashMap、BTreeMap、HashSet、BTreeSet
使用隐藏存储参数，方法体通过存储协议操作原生视图和拥有型游标；生成器按 receiver、参数与
返回签名调用原方法，Rust 检查它们是否满足转换接口。
构造也执行标准库方法体，执行边界提供具体结果布局；数组输入通过 `#[rils_param([T; N])]`
保留 Rils 签名。Map 的条目使用 `sequence((K, V))` 声明，生成的 `EntrySchema` 决定字段投影，
支持嵌套与重排；每个语言类型参数必须恰好出现一次。借用迭代器按声明产生引用或引用 tuple，
即使 K 与 V 实例化为同一类型，也保留各自参数身份。
键的 Hash/Ordered 策略、集合算法和名义 Eq + Hash 规则由标准库定义；执行层提供通用声明查询、
克隆、布局转换和受控存储访问。集合运算的两侧各自保留来源声明，结果合并所需元数据。
集合插入按实际写入的条目传递类型声明。替换已有键对应的值时，只传递新值的声明。
批量追加中途失败时，已写入的条目及其声明一起保留。
词法引用和结构修改保护由通用存储适配器维持。七类集合的 sequence 声明显式选择
`backend = rils_stdlib::storage::Contiguous`，共享按元素布局分配的连续缓冲区。
`Contiguous` 在标准库内实现容量增长、插入、移除、截断、交换与 drain；值层只提供
通用 `ValueBuffer` 槽位操作。`OwnedSequence` 流式传递拥有值，`OwnedElements` 接管原
缓冲区，不预先拆成逐元素包装。连续后端的固定头只保留布局、缓冲区指针、长度和租约；
首次写入时才创建缓冲区管理对象，后续插入复用其元素描述。迭代计数在首次借用迭代时建立。
哈希集合在缓冲区上按需建立索引，记录声明的键哈希与条目槽位。查找只在哈希相同的候选键上调用相等比较。
删除时末尾条目补入空位并更新对应槽号。宿主直接修改条目时，下一次键操作会按实际内容重建索引。
完整协议及 Rust 调用迁移说明见 [声明宏文档](../rils_stdlib_macros/README.md)。

Option/Result 的已有方法及工厂使用通用 `BoundNative` 转换计划。声明宏按变体和字段生成
拥有型拆装，原方法体继续留在标准库；执行层不再使用专用 `SumBridge`。有导出方法或
受支持 trait 工厂的枚举自动生成能力，其他枚举可在 `#[rils_enum]` 上增加无参数的
`#[rils_bound]`。泛型子值可以在调用边界临时使用执行层 carrier，标准库转换协议本身
不依赖 `Value`，语言持久存储仍为原生组合布局。

`BoundPlan<T>` 在移动前绑定完整语言类型和字段布局；`BoundPlans` 在当前调用上下文内
按 Rust 转换器与具体兼容布局复用，不跨调用或声明环境共享。空分支同样保留完整类型。
`BoundBorrow` 使用真实字段的借用视图；固定字段需要保持其 Rust 类型的借用映射，
当前 Copy 标量符合要求，固定非 Copy 字段不能依靠隐式 Clone 获得共享方法支持。
Rust 侧递归的 Bound 派生尚不支持，会要求间接 carrier；现有 IO `OutputPlans`
支持的 Vec/Iter 间接递归输出保持不变。

可变 receiver 另要求已验证的 `BoundRoundTrip`，不能直接使用任意可失败的输入/输出
转换。临时编辑保留原 place 和引用记录，以 moved 状态表示空位，不写入 `None` 占位。
调用前校验失败不改 receiver；方法返回错误或发生 unwind 时写回其当前有效状态，
返回值转换在写回之后执行，不撤销方法已发生的修改。多个同 place 的 `&mut` 仍可
顺序使用，子投影仍阻止整体替换。本轮不增加可变 receiver 内的脚本回调。
显式 `panic!` 分支继续由宏生成隐藏的可失败实现。Rust 消费式或可变方法调用使用
`call_native_owned_symbol()`；共享查询仍可使用借用切片入口。

Option/Result 回调也从签名生成绑定后的输入/输出计划，直接调用宏生成的隐藏可失败方法体，
运行时不按 `map/and_then` 等名称定义语义。回调参数与结果按所有权传递，
共享谓词引用仅用于当前调用；返回 sum 保留完整布局及用户/标准库声明。
即使回调未执行，也要解析输出类型；缺失类型或布局直接报错。
Rust 使用 `call_native_symbol_with_callback(symbol, arguments, context, expected, callback)`，
其中参数和回调参数均为 `Vec<Value>`，泛型 sum 的 `expected` 应为完整返回类型。
自由函数回调共享这一拥有型传参协议，不复制非 Copy 参数或闭包捕获环境。

`#[export_rils]` 只可标在固有 impl 的方法上。Rust trait impl 必须在整个 impl 块上
标记 `#[rils_impl]`，由宏一并导出 trait 身份、方法和关联类型；trait 方法不能单独标记
`#[export_rils]`。结构体的已标记 trait impl 方法统一按签名生成调用桥，不再仅导出
Iterator / IntoIterator 方法；集合的 Default、Rc/Weak 的 Clone 也使用这条路径。
原生方法按导出的符号路径注册。宿主方法由 `#[export_rils]` 声明导出，并在调用边界适配参数和返回值。
未提供所需转换或适配器时，
桥接生成会在编译期间报错。例如 `Vec::is_empty` 由 `len()` 计算，并通过原生符号调用。
Rils 的 `IntoIterator` 与 Rust 一样声明 `Item` 和 `IntoIter`，标记后的 impl 会导出
这两个关联类型。`Vec::from` 由固有方法导出，其 Rust `From<[T; N]>` 实现保持内部使用。
trait impl 的导出方法签名从 Rust 方法签名和 impl 中的关联类型推导；例如
`std::option::Option<Self::Item>` 会根据 `type Item = T` 导出为 Rils 的 `Option<T>`。
trait 方法不使用 `#[rils_return]` 覆盖返回类型。`Range<T>` 已经实现
Rust `Iterator`，其 `IntoIterator` 来自 blanket impl；Rils 也在标准库声明中登记
`Iterator` 到 `IntoIterator` 的通用关系。Range 的整数实例由 `#[rils_instances(...)]` 声明，
宏统一生成布局、构造、Clone、相等、格式化与可变方法调用；执行层无需逐整数或逐方法注册。
集合的消费式迭代器持有对应存储后端的拥有型游标，并实现 Rust 的 `Iterator` trait；
执行层的 `OwnedElements` 按需移出条目，保留剩余元素遍历和析构。
`#[rils_trait]` 的方法体会导出为 Rils 默认方法，缺少重写的 impl 自动获得该实现。
共享前端按 trait 声明登记这些方法体，解释器和字节码复用相同查询；默认调用保留
trait 身份、具体 receiver 类型及关联类型，不按方法名猜测所属 trait。
已有固有方法、trait 覆盖方法和声明的原生入口仍使用其实现。字节码把需要的默认方法
编译为普通泛型函数，解释器按具体类型与 trait 实例缓存绑定后的函数。
`Iterator` 的适配算法沿用该通用路径，`Iter::next` 的底层推进适配仍待单独收拢。
旧数字调用操作码已移除，旧字节码需重新编译。

Vec、VecDeque、BinaryHeap、HashMap、BTreeMap、HashSet 和 BTreeSet 的真实 Rust
`Default` impl 使用 `#[rils_impl]` 导出。方法体通过 `SequenceNew` 创建空存储，
不要求元素实现 Default；生成桥按无参、返回 Self 的签名调用同一方法体，
从完整预期类型保留集合的具体参数，不在执行层按集合名称另建默认构造目录。
`string` 同样用 `#[rils_impl] impl Default` 导出真实方法体。字符串生成器按签名
区分无 receiver 的关联函数与实例方法，保留 trait 身份；无参调用通过现有 NativeOutput
返回独立的非 Copy 字符串。源码类型别名归一化为 `Type::String`，原生导入的结果见证
必须是这个基础类型，不能用同名 `Type::Named` 或其他模块的类型替代。
整数与浮点类型族通过标记的 Rust `Default for Number<TNum>` 模板导出真实方法体，
为每个具体数值类型生成独立的 trait 成员符号。无参、返回 Self 的方法复用现有
constructor 入口，以完整预期类型选取并校验具体实例，再通过 NativeOutput 返回原生值；
不经过旧 intrinsic 的 receiver 推断，也不接受同名 nominal 类型或其他宽度的结果见证。
整数默认值为零，浮点默认值为正零，类型及 Copy 能力保持不变。
Option 的 `#[rils_impl] impl<T> Default` 也通过声明导出，直接执行 Rust 方法体返回 None，
不要求 T 实现 Default。enum 的无参 Self trait 工厂复用 typed constructor 和绑定后的枚举转换计划，
保留完整预期类型；带语言 trait 约束的工厂尚不导出，Clone 仍走原有语言 Clone 路径。
bool、char、unit 使用显式 `#[rils_primitive(语言类型, Rust包装路径)]` 映射，
Default 来自真实 Rust impl。生成桥接调用后将包装值转回现有原生负载，保持布局不变。
tuple/数组递归构造可以调用用户 Default；`DefaultPlan` 只保留结构递归与 trait 调用，
用户泛型函数体内 Default 调用的具体类型绑定仍需完善。

一个 `#[decl_rils(core::collections)]` 模块可以定义一个或多个导出项。类型和 trait
必须分别标记 `#[rils_struct]`、`#[rils_enum]`、`#[rils_trait]`；未标记的项仅供
Rust 实现使用。公开结构体字段进入 Rils 声明，固有方法仍需 `#[export_rils]`。
即使 trait 与类型都在同一模块，trait 实现也只有在 impl 块上标记
`#[rils_impl]` 后才登记到 Rils。

```rust
#[decl_rils(core::collections)]
mod native {
    #[rils_struct]
    pub struct BinaryHeap<
        T,
        #[rils_storage(sequence, rils_stdlib::stdlib::collections::BinaryHeap, backend = rils_stdlib::storage::Contiguous)]
        S = std::collections::BinaryHeap<T>,
    >(S, std::marker::PhantomData<T>);

    impl<T, S> BinaryHeap<T, S> {
        pub fn with_storage(storage: S) -> Self {
            Self(storage, std::marker::PhantomData)
        }
        pub fn into_storage(self) -> S { self.0 }
    }

    impl<T, S: rils_stdlib::storage::SequenceNew> BinaryHeap<T, S> {
        #[export_rils]
        pub fn new() -> Self { Self::with_storage(S::new()) }
    }
}
```

方法符号前缀及生成的 `.rils` 资源路径由 `decl_rils` 的模块路径和类型的
snake_case 名称组成，例如 `core::collections::binary_heap` 与
`core/collections/binary_heap.rils`。
derive 函数写作 `#[rils_derive(TraitName)]`，明确关联模块内标记导出的 trait。
无论模块中有多少定义，都必须显式标记导出的类型和 trait。数值家族使用
`primitive_integer_family!` / `primitive_float_family!` 预留宏声明内建原始类型。
`std` 模块下导出的宿主类型使用完整的 `std::...::Type` 路径登记，并以所属模块作为宿主能力；
`src/stdlib/io.rs` 的 `Error` 与 `ErrorKind` 因而继续由宿主提供运行时值。

此 crate 存放可信的 Rust 标准库定义源。`src/stdlib/option.rs` 和
`src/stdlib/result.rs` 使用 `#[decl_rils(core::...)]` 标注普通 Rust 模块，以类型、方法签名和 `#[export_rils]`
方法体定义原生实现。定义宏把同一份声明交给：

- `rils_builtins` 的静态元信息生成器；
- `rils_execution` 的共享原生 handler 生成器。解释器和 VM 均通过该共享 handler 执行。

标准库构建时通过 `stdlib_definitions!` 导出同一组声明，元数据与 `native_call_registry!` 分别消费
这些定义，自动汇集类型目录以及借用调用、拥有型调用、构造和脚本回调入口；依赖方无需读取
标准库源码目录，也不维护类型或方法模块名单。Formatter 的上下文调用由声明生成；
Iterator::next 的通用执行入口仍保留独立适配。

`Option` 和 `Result` 的所有成员方法均在这里定义。方法体是普通 Rust 代码，编辑器可按 Rust
语法分析；`#[export_rils]` 仅标记需要生成绑定的方法，宏展开时会移除此标记。
未标记的方法保留为普通 Rust 辅助方法，不进入 Rils 的元信息或运行时绑定。
内部定义可通过 `stdlib::prelude` 引用其他已定义的 Rust 标准库类型；这个模块只服务于 Rust 实现，不改变 Rils 侧的 prelude。
运行时适配器把 Rils 值转换为该 Rust 类型，然后调用真实的方法；解释器的回调适配器使用同一方法的可失败辅助实现。
`rils_builtins` 直接使用这些 Rust 定义生成
Option、Result、整数、浮点数和 string API 的静态元信息，不再从对应的 `.rils` 文件重新解析元信息。
Analyzer 目前仍加载未迁移的 `.rils` 语言包；已迁移的类型不再生成并提交重复源码。
导出宏可按需从 Rust 定义生成声明文本供解析测试使用，但不保存 `RILS_SOURCE` 常量。

整数类型使用 `primitive_integer_family!(i8, i16, i32, ..., usize)`
声明全部内建类型，并在 `impl<TNum> Number<TNum>` 中编写 `#[export_rils]` 方法。
宏在 Rust 侧生成一个 `Number<T>` 包装类型及各具体整数的实现；Rils 侧只生成
`impl i8`、`impl i32` 等原有类型的方法声明，不新增包装类型。有符号与无符号数的
`abs`、`saturating_neg` 等差异由内部适配 trait 处理。整数方法和常量的 `.rils`
声明从这份 Rust 定义生成；调用按声明中的规范符号路径分派。

`f32` 和 `f64` 复用数值族模板；`string` 使用普通 Rust 包装类型定义方法。
`string` 的拥有型迭代器结果通过原生绑定映射到 Rils 的 `Iterator<T>`。
`Rc<T>` 和 `Weak<T>` 的声明及 Rust 方法体集中在 `src/stdlib/rc.rs`，Rils 公开路径为
`core::rc::Rc` 和 `core::rc::Weak`；显式 opaque 映射生成参数和结果转换，执行这些方法体。
`Cell<T>` / `RefCell<T>` 的声明与方法体在 `src/stdlib/cell.rs`，公开路径为 `core::cell`。
隐藏后端参数通过 `#[rils_storage(slot(T), Rust类型路径)]` 声明单值存储；Rust 默认后端为
`std::cell::Cell<T>` / `std::cell::RefCell<T>`，Rils 后端为通用 `DynamicSlot`。
构造、Copy 读取、替换和借用分别使用 `SlotNew`、`SlotCopy`、`SlotReplace`、`SlotBorrow`，
调用按声明签名生成，不按 Cell/RefCell 或方法名称分派。Rust 构造需以 `Cell::<T>::new(...)`
等形式选择默认后端，仅提供结果类型不足以反推关联输出的后端；Rils 语法不变。
Rils 借用返回持有 owner、路径及租约的 `DynamicProjection`，多个可变投影可以并存；每次访问
只短暂借用 Rust 负载。普通替换拒绝存活租约，通过引用写入允许同一 place 的别名继续观察，
但不能替换有存活子投影或集合迭代租约的父值。投影保留原 receiver 的词法来源和声明上下文。
动态替换的关联输出保留旧值与方法指定的结果映射，在成功发布声明上下文后再完成取出或析构；
自定义原生值的析构回调可以观察完整的新上下文，失败替换不会发布输入的注册信息。
`Cell::get` 的隐藏后端要求 `SlotCopy<T>`，语言侧通过同一 impl 上的
`#[rils_where(T: Copy)]` 显式声明；宏不根据 Cell 或 SlotCopy 的名字猜测约束。
生成的每个固有方法保留自己的 impl 和方法约束，共享前端按 receiver 与调用签名实例化，
复用项目 trait 查询。`get` 在分析阶段检查 Copy，`set` 和 `replace` 不受该条件影响；
存储层继续防御直接原生调用中的非 Copy 读取。

HashMap/HashSet 的键操作同样通过 `#[rils_where(K: Eq + Hash)]` 或 `T` 的对应条件声明，
复制查询与集合运算另外声明实际复制的参数为 `Clone`。前端不再按集合名字扫描类型标注，
也不再单独维护键类型名单：构造、长度、清空和迭代保持无键约束，方法调用和绑定方法值使用
共享声明查询。运行时的 `storage::KeyPolicy` 继续验证直接原生调用，并保留完整键身份。
Rust 包装类型通过 `Deref` / `DerefMut` 访问底层容器或句柄；拥有型转换使用 `From` / `Into`。

原生类型的 trait 映射目前支持 `Clone`、`Copy`、`Default`、`Eq`、`Hash` 和 `BitFlags`。无条件实现标在类型或数值族声明上，
例如 `#[rils_impl(Clone)]`；带约束的实现标在对应的 Rust trait `impl` 上，
例如 `#[rils_impl] impl<T: Clone> Clone for Option<T> { ... }`。
`Copy` 的实现同理使用 `impl<T: Copy> Copy for Option<T> {}`，且必须同时登记 `Clone`。
宏从 impl 的泛型 bound 生成条件元信息，Rust 编译器检查实际 trait 实现；
未标记的辅助 trait impl 仍只在 Rust 内部使用。条件元信息支持泛型参数上的
`Clone`、`Copy`、`Default`、`Eq`、`Hash` bound，可写在参数或 `where` 子句中；
脚本侧条件 impl 的检查和执行使用共享声明查询；用户 blanket impl 与特化仍未开放。

基础 trait 的 Rils 声明集中位于 `src/stdlib/traits.rs`，
各自使用 `#[decl_rils(core::...)] mod` 定义。trait 的限定父 trait 路径绑定对应 Rust trait；
其他父 trait 写入 Rils 的继承关系。模块内未标记的辅助函数保留为普通 Rust 函数。
可选的 `#[rils_derive(TraitName)]` 函数也定义在该模块内，接收类型声明 AST 并返回生成的 impl。
可通过 `#[rils_derive(TraitName, fields(core::path::Trait))]` 声明每个字段需满足的 trait，
也可以列出多个 trait。共享前端在解析字段的声明身份后验证约束，trait 查询递归保留这些约束；
`Eq` 和 `Hash` 使用该协议，不再在语法阶段枚举支持的字段类型。
需要检查同一作用域声明时，可增加第二个参数 `scope: &[Stmt]`；这是该词法作用域尚未展开的声明，
不包含外层或其他模块。单参数生成器保持原有写法。`Debug` 的生成器及字段检查位于
`src/stdlib/fmt/derive.rs`，通过 `core::fmt` 的 `#[rils_derive(Debug)]` 登记，语法层不再特殊识别它。
生成器可使用 `rils_syntax::rils_quote! { ... }` 写 Rils 语法，使用
`rils_quote_tokens!` 组装片段，支持 `#name` 插值与 `#(#items),*` 列表展开；
派生展开时自动将解析错误定位到被派生的声明。当前 `Debug`、`Clone` 支持泛型 struct 和 enum，
`Copy` 支持泛型 struct 和 enum，`Eq`、`Hash` 当前支持非泛型 struct 和 enum，`Default` 支持 struct；条件 impl 按具体参数的约束检查。
`BitFlags` 只由宿主 flags enum 自动实现，不提供脚本侧 derive。
`rils_syntax_macros` 在构建时从标准库定义模块收集带 `#[rils_derive(TraitName)]` 的函数，生成静态注册表；
新增 trait 派生不需要再维护一份独立的名称列表。
同一声明生成内建 trait 元信息；已迁移的 trait 不再保留对应的 `core/*.rils` 文件。

导出带回调的自由函数时，只需在返回普通 Rust 值的函数上标记 `#[rils_fn]`，
并用 `F: FnMut(A) -> B` 等约束描述回调。生成器由这一份实现推导 Rils 的
`fn(A) -> B` 参数及返回值，为任意参数位置和多个回调生成 Rils 函数值到 Rust 闭包的桥接；
宏还生成隐藏的可失败实现，在直接调用回调的地方传播运行错误。当前只改写直接回调调用；
`return`、嵌套闭包和表达式宏会被明确拒绝。普通参数和结果可使用类型泛型、标量与 unit；
引用和容器的通用转换仍需扩展。`core::ops` 中的 `apply_twice`、`combine`、`chain`
分别示范状态回调、双参数回调及两个回调。
