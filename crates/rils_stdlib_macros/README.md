# rils_stdlib_macros

Procedural macros for Rust-backed Rils standard-library declarations. This crate owns `decl_rils`, declaration metadata, source, layout, native binding generation, and type-pattern parsing. Built-in module tree and prelude tables live statically in `rils_builtins`.

## Declaration-owned generic implementations

An exported `#[rils_impl]` on a bare bounded type parameter declares an ordinary
Rils implementation template. For example, the standard iterator relationship is
declared beside its traits:

```rust,ignore
#[rils_impl]
impl<I: Iterator> IntoIterator for I {
    type Item = <I as Iterator>::Item;
    type IntoIter = I;

    fn into_iter(self) -> I { self }
}
```

The aggregate metadata exports the complete source, namespace and implementation
identity in `rils_builtins::BUILTIN_IMPLS`. Bounds, associated types and method bodies
remain one declaration. The language executes and compiles these methods through
its ordinary function pipeline. No native callback or method-name adapter is emitted.

Rust already supplies the blanket implementation, so the macro emits private generic
validation functions instead of a conflicting Rust impl. These compile the declared
method bodies and check signatures and associated types against the existing Rust
trait. The current template form accepts one type parameter with positive inline
trait bounds, non-generic methods with owned `self` or `mut self` receivers, and
non-generic associated types. Shared/mutable-reference receivers and associated
functions are rejected until source bodies can bind the original receiver place.

Bodies can use method parameters, lexical locals, receiver method calls and ordinary
control flow. Non-local expression paths must start with `core::` or `std::`; implicit
module names and `self::`/`super::`/`crate::` paths are rejected. Body type annotations
may use the impl parameter, `Self`, primitives, or complete `core::`/`std::` paths,
including structural compositions. Match variants must be qualified; lowercase
binding patterns stay local to their arm. Closures, macros, local items, conditional
bindings and let-else are currently rejected. These restrictions prevent a copied
body from resolving names in its caller's module. Other unsupported forms fail at
the declaration; this facility does not enable user blanket impls.
Nominal `#[rils_impl]` declarations continue to generate their normal native bridges.

## Ordinary function bridges

`#[decl_rils(...)]` generates ordinary `#[rils_fn]` call helpers in the original Rust
module, so imported Rust types and function bodies keep their normal meaning. The
aggregate native registry collects those helpers without an IO-specific list. Helpers
validate arity, obtain mapped inputs through `NativeBridge`, invoke the original
function, then transfer its result through `NativeOutput`.

## Bound enum methods

Enums with exported methods or trait factories generate `BoundNative` mappings from
their declared variants and fields. The argument-free `#[rils_bound]` opts an otherwise passive
`#[rils_enum]` into the same conversion. Ordinary output/input declarations do not
implicitly require this capability. Plans bind the complete language type before
moving arguments; empty variants and inactive generic parameters keep their type
witnesses. The cache distinguishes both Rust representation and compatible concrete
layout within the current call context; plans are not shared across calls or
declaration environments.

Generated aliases stay in the declaration's Rust scope. The execution backend supplies
the owned generic carrier and its conversion; no list of enum names or special
Option/Result method paths is needed. Native method bodies, including generic callbacks,
run unchanged through those mapped representations. Conversion is temporary at the
call boundary and does not change the language value's native storage layout.

Shared receiver exports require `BoundBorrow` for their fields and invoke the original
method with real borrowed payloads. Generic fields map to their borrowed representations;
fixed fields need an identity borrowing mapping. A fixed non-Copy field without that
mapping is rejected rather than copied. Borrowed generic payloads cannot escape as owned
method results. Mutable receiver exports additionally generate `BoundRoundTrip` and
require reversible field mappings; owned-only exports do not impose that requirement.
Preflight validation errors leave the receiver unchanged. Method errors and unwinding
restore its current valid state, and result conversion happens after restoration.
This does not roll back method effects or introduce mutable-receiver script callbacks;
same-place mutable references remain permitted for sequential operations. Arbitrary
fallible `NativeInput`/`NativeOutput` implementations do not qualify as reversible
mappings merely by implementing both traits.

Generic Rust trait bounds such as `Clone` or `PartialEq` require an explicit dynamic
trait bridge; the carrier's own Rust implementations do not establish language trait
behavior. Unsupported bounds are rejected. `Fn` family bounds use the existing
callback protocol; the supported `Display` use is limited to diagnostic formatting
in the generated fallible method body.

Recursive Rust Bound derivation still needs an indirect mapping protocol; recursive
binding currently reports that an indirect carrier is required. Ordinary `OutputPlans`
support for recursive Vec/Iter outputs is unchanged.
Language storage layouts, C ABI, and v9 bytecode encoding remain cleanly decoupled.

## Structural outputs

For ordinary `#[rils_struct]` declarations with public named fields and `#[rils_enum]`
declarations, the macro generates `NativeOutput` from declaration order and generic
parameters. Unit, tuple and named enum variants are supported. Private/opaque storage
needs its declared storage protocol or an explicit `NativeOutput` implementation
beside the declaration. An explicit implementation on the exported type takes
precedence over automatic generation. Composed outputs move their fields and require
neither Rust Clone nor intermediate execution Values. Generated `register` methods
traverse field types before layout snapshots are created, including recursive
fields. Generated `prepare` methods obtain child output references before resolving
the outer layout. The shared cache reserves forward references for recursive and
mutually recursive types. Variant payload layouts are prepared
once. Numeric/string methods, mapped primitives and finite instances use the same
standard-library protocol as ordinary free functions; execution emits no separate
per-type output trait implementations.

Owned parameters use `NativeInput` and consume `Vec<Value>` call frames. Scalars,
strings, Option/Result, pairs and Vec compose their declaration-owned decoders.
`#[rils_input]` on a public named-field `#[rils_struct]` or `#[rils_enum]` derives
the same conversion for generic and recursive records/variants. Field order, names,
types and active variants are checked; failed conversions drop moved and remaining
fields exactly once. The attribute takes no arguments and is removed from emitted Rust.
Special storage can supply an explicit decoder next to its declaration. Input derives
are opt-in so output-only types, including lazy generators, remain valid declarations.
Shared mapped parameters retain checked borrows through `NativeBridge::with_ref`;
their payloads need not implement Clone. Variadic slice elements move into a temporary
owned Rust vector. Actual Rust references require compatible mapped leaves; composed
records use existing storage/context views. Mutable-reference writeback is rejected.
Scalar callbacks share these conversions; generic callback values move directly.
Unsupported Rust bounds or output types fail at compilation rather than falling back
to hand-written execution adapters. `std` functions remain capability imports; their
canonical declaration path selects the generated bridge.

## Layout dependencies

`#[rils_fundamental]` on an exported `#[rils_struct]` declares orphan-rule locality
forwarding through its single language type parameter. The standard library uses it
for `Box<T>`: `Box<Local>` is local, while `Box<T>` does not cover the parameter `T`.
Ordinary containers do not forward locality. This marker has no storage, layout or
ownership effect and is stripped from Rust output. Arguments, duplicate markers,
non-struct items and declarations without exactly one language type parameter are rejected.

Type metadata carries `BuiltinLayout::Inline(fields)` or `BuiltinLayout::Independent`.
Named records include all fields, including private fields; enums include every variant.
Field patterns retain declared generic parameter identities even inside nested types.
The frontend solves which parameters affect inline size before checking nominal cycles,
without expanding an unbounded family of generic instances.

Existing sequence, slot and opaque mappings automatically supply `Independent` for the
outer representation. Primitive mappings do the same. Finite native instance mappings
retain their Rust field dependencies. Handwritten native handles such as `Iter<T>` use
`#[rils_layout(independent)]` on the `#[rils_struct]` declaration. Unmapped tuple storage
must supply this explicit contract; private fields alone never imply indirection.
Duplicate markers, unknown modes, exposed fields and competing storage/native mappings
are rejected. The marker is removed from emitted Rust code.

`Independent` describes size and alignment only. It does not provide child traversal,
ownership, Copy or lifetime rules, nor does it promise deferred child layout resolution.
Sequence storage declarations separately generate deferred element layouts, including
tuple entries for multiple parameters. Layout factories accept `&rils_value::LayoutContext`:
`resolve(ty)` demands an inline child, while `defer(ty)` records a dependency without
materializing it. `DynamicLayout::sequence_deferred` only constructs the outer header.
This supports recursive collections and growing generic arguments without type-name
branches in execution. The declared native backend now controls the actual element storage.

Custom execution providers now return an owned `NativeLayoutSnapshot` containing concrete
layout handles and optional static factory registrations. Snapshots must not capture
runtime environments or method closures. The layout domain owns immutable node data;
internal edges do not retain the domain, and exported child handles do. `sequence_item()`
returns `Result<Rc<DynamicLayout>, String>` and may resolve its deferred child. Use
`is_sequence()` or `sequence_item_type()` for inspection without resolution. `option_item()`
and `variant_alternatives()` return owned handles as well. Custom `LayoutSource` implementations
must prove finite declaration equivalence to accept values from distinct sources.

## Registered derives

`#[rils_derive(TraitName)]` binds a generator to an exported trait in the same declaration
module. Its Rust function accepts `&Stmt` and returns `Result<Option<QuotedStatement>, ParseError>`.
An optional second argument, `&[Stmt]`, receives the unexpanded lexical scope for declaration
checks. The macro adapts one-argument handlers to the shared scoped callback. Debug uses this
same registry; neither its expansion nor its field policy is supplied by the syntax crate.

An optional `fields(core::path::Trait, ...)` argument declares trait obligations for every field,
for example `#[rils_derive(Eq, fields(core::cmp::Eq))]`. The shared frontend resolves field
types and validates these requirements for every struct field and enum variant, including
nested derived implementations. An empty field list is rejected; omit `fields` for no requirements.

## Automatic native call aggregation

`native_registry!` discovers exported declarations inside the stdlib package and exports
the aggregate `stdlib_definitions!` callback. Execution invokes
`rils_stdlib::stdlib_definitions!(native_call_registry)` to generate its entry points;
it does not read dependency source files or assume sibling Cargo package directories.
Declaration identity and impl selection are shared with `decl_rils`; the existing native
bridge generators determine which borrowed,
owned, typed-constructor and callback entry points are emitted. Supported declarations and
free callback functions therefore require no additional runtime module or dispatch lists.
Invalid signatures in a supported bridge remain compile errors. The execution catalogue
tests verify that declared members and callback functions have callable entry points.

Exported methods and supported trait declarations or impls can select `#[rils_context(public::handler::path)]` when their
implementation needs execution services. The handler is generic over `NativeCallContext`
and accepts `(&mut C, &[C::Value]) -> Result<C::Value, C::Error>`. Generated dispatch keeps
the declared symbol and checks arity, including the receiver. The marker is rejected on
unexported methods and unsupported owner bridges (including enums
and the specialized string bridge); it must occur only once. The public handler
path must be accessible from the consuming execution crate. It owns method semantics;
the execution context supplies checked storage access and generic trait/native calls.
Formatter uses this path, including derived Debug traversal and script callbacks.

For a function declared directly in the shared Rils prelude, a declaration module can
register `#[rils_context_entry(function_name, public::handler::path)]`. This adds no
language declaration: the generated bridge resolves the native symbol from the existing
function metadata and delegates to the handler. The handler validates its arguments.
Duplicate entries for the same function are rejected.

A contextual trait method can declare a generic script callback dependency with
`#[rils_callback(core::hash::Hash, hash, 1)]`. The last argument selects the source
method argument whose type supplies the callback method's type argument; indices include
the receiver. Currently this form requires one method type parameter and an argument of
that type or a reference to it. The metadata registry derives the callback requirement
from the declaration, and the bytecode compiler materializes concrete script instances.
Sequence-context methods may instead declare a fixed type with
`#[rils_callback_fixed(core::hash::Hash, hash, core::hash::DefaultHasher)]`;
the compiler records the dependency for both direct calls and native function values.

When a context handler may invoke a trait method on a receiver or its nested values,
`#[rils_callback_receiver(core::clone::Clone, clone, 0)]` declares that dependency.
The index selects the method receiver. The declaration is supported on contextual
trait methods and exported sequence-context methods; compilation records concrete
receiver and nested types for direct calls and native function values. Unlike
`rils_callback`, it does not supply a generic argument to the callback method.

Native iterator advancement uses `cursor(T)` storage declarations and generated
`Iterator` registrations. It executes the stdlib method body while preserving trait
identity, so an inherent method named `next` keeps its own generated bridge. See the
[cursor protocol](../../docs/stdlib-native-dispatch.md#游标声明与推进).
Range uses the finite native-instance protocol below. Its dynamic stepping backend remains deferred.
Numeric families retain their existing intrinsic methods and constants, while marked
Rust trait templates export static Self factories through the existing typed
constructor entry point and consuming methods through owned argument frames. Each
concrete primitive has its own member symbol; factories require an exact expected-type
witness. Arguments may be Self or Copy scalars (integers, floats, bool and char), and
associated types may resolve to Self. The bridge calls the Rust method and uses
NativeOutput. Explicit `panic!` branches reuse the fallible body transformation and
become bridge errors; checked arithmetic and zero checks live in the stdlib bodies.
The primitive fast path calls the same fallible methods. The generator does not select
arithmetic behavior by method name or provide a separate implementation of the operator.
Inherent numeric methods use the same fallible transformation; overflow and invalid
clamp bounds are checked in their stdlib bodies. Integer intrinsic declarations without
a receiver select their instance from the explicit target type, independently of the
method name.

String trait impls retain associated type bindings and support `self`, `mut self` and
`&self`. Consuming methods move string payloads through the owned call frame; the
stdlib `Add` body provides concatenation for operators, method calls and UFCS.

Enum declarations export marked zero-argument trait factories returning Self through the
same typed constructor interface and the declaration-generated bound enum conversion.
Source, metadata and calls retain trait identity, and calls use Rust UFCS. Generic item
types come from the complete expected sum type; no item Default bound is introduced.
Factories with language trait requirements or unsupported signatures are rejected.
Receiver trait methods remain capability metadata until a language-aware bridge exists;
in particular, this does not replace language Clone with the internal Value clone.

## Automatic declaration metadata aggregation

`rils_stdlib::stdlib_definitions!(native_metadata_registry)` consumes the same exported
module stream as native call aggregation. The metadata consumer selects marked types,
traits and free functions through the existing declaration exporters, and includes each
numeric family's declared primitives. Unmarked Rust helpers are excluded. Adding an
export needs no separate type list, function list or fixed declaration count.

The consumer emits `DECLARATIONS` and the numeric-family modules named by their declaration
paths (`integer` and `float`), including their intrinsic and constant metadata. Other
per-type and per-function modules are implementation details; callers query
`rils_builtins::native_definitions::DECLARATIONS` or `rils_builtins::builtin(path)`.
The final `BUILTINS` table is a single static slice, preserving declaration identity
between enumeration and lookup.

## Explicit primitive mapping

`#[rils_struct] #[rils_primitive(bool, rils_stdlib::stdlib::primitives::Bool)]`
maps a concrete Rust tuple wrapper with one private `bool` field to the language
primitive. `char` and `()` use the same protocol. Mappings belong to `core`, have no
generic parameters and cannot also declare opaque storage. The macro generates
`From` conversions in both directions, canonical primitive metadata, trait-owned
symbols and NativeOutput conversion through the existing raw payload bridge.
The wrapper does not become a new runtime storage layout.

Exported methods currently must be non-generic associated functions returning Self,
with Self or Copy primitive parameters. Trait calls use Rust UFCS; validation rejects
receivers, borrowed parameters and return overrides. Constructors check exact result
types and arity before invoking the body. bool, char and unit Default are real stdlib
implementations using this bridge. Unsupported signatures fail during expansion.

## Finite native instances

A Rust generic wrapper can declare an exact set of compiled representations:

```rust,ignore
#[rils_struct]
#[rils_native(instantiated, rils_stdlib::stdlib::range::Range)]
#[rils_instances(i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize)]
#[rils_syntax(range, from_bounds)]
#[rils_format(display)]
pub struct Range<T> { current: T, end: T }
```

The initial protocol accepts one type parameter instantiated with native scalar types.
Each instance implements `NativeInstance` and owns an exact Rust layout. Generated
metadata lists the same supported language instances; Rust validates the original impl
bounds for every emitted call. Duplicate/empty instance sets, unsupported arguments,
public fields and simultaneous storage mappings produce declaration errors.

Exported static constructors return Self and infer their instance from scalar inputs or
an expected result. Shared and mutable receivers access original storage; inputs may be
scalars or `&Self`, and outputs may be scalars, Self or Rust Option of those types.
Method-level generics and owned receivers are currently rejected. Marked Clone and
PartialEq impls supply borrowed cloning and equality; `rils_format(display)` selects the
existing borrowed Display policy for Display and Debug. Algorithms stay in Rust methods.

`rils_syntax(role, method)` selects an exported constructor used by a language syntax
form. Frontend checks, interpreter and VM resolve the entry through shared declaration
metadata. Range syntax therefore does not maintain an execution-layer integer list.

## Explicit opaque storage

An indirect Rust wrapper can select its native representation explicitly:

```rust,ignore
#[rils_struct]
#[rils_native(opaque, rils_stdlib::stdlib::basic::Box)]
pub struct Box<T>(std::boxed::Box<T>);
```

The path names the public Rust wrapper without generic arguments. Generated storage uses
that wrapper with `DynamicValue` for each language parameter, including multiple parameters.
Zero-parameter wrappers are also supported. The macro generates `OpaqueNative`, layout and
element registrations beside the declaration. Layout validates the complete language type
without resolving indirect child layouts, so recursive types can be instantiated lazily.
Public fields, constrained erased parameters, lifetime/const parameters and a simultaneous
sequence marker are rejected. Rust-only impls may retain their own bounds.

Native calls execute the original Rust methods. Conversion follows the signature: owning
receivers move the mapped wrapper, shared zero-argument methods borrow it, and static methods
returning `Self` use the typed constructor entry point. Inputs may be owned language parameters,
`Self` or scalar values. Outputs may be a language parameter, scalar, `Self`, another mapped
generic wrapper, or nested `Option` of those shapes. Generic bindings come from the declaration,
receiver, inputs and expected result; even an empty Option retains its concrete result type.
Method type parameters, mutable receivers, shared methods with extra arguments and unsupported
conversion shapes produce diagnostics. No wrapper or method name selects behavior.

Exported unconditional Rust `Clone` impls generate the borrowed clone hook; the dynamic child
does not need Rust `Clone`. Owning output conversion preserves child declaration metadata.
This mapping is used by Box/Rc/Weak. Cell/RefCell use the single-value storage protocol
below; opaque mapping alone does not supply Copy constraints or reference projections.

## Single-value storage and reference projections

A wrapper declares one indirect language value with a hidden storage parameter:

```rust,ignore
#[rils_struct]
pub struct Cell<
    T,
    #[rils_storage(slot(T), rils_stdlib::stdlib::cell::Cell)]
    S = std::cell::Cell<T>,
>(S, std::marker::PhantomData<T>);
```

`slot(T)` requires exactly one language parameter, a trailing backend with a Rust default,
and a wrapper path without generic arguments. Public fields are rejected. Source and
metadata omit the backend. Native layout stores `Wrapper<DynamicValue, DynamicSlot>`
through the generated `OpaqueNative` implementation; it validates the complete outer type
without resolving the indirect element layout, allowing recursive declarations.

`SlotNew`, `SlotReplace`, `SlotCopy` and `SlotBorrow` let the original wrapper methods run
with either their ordinary Rust backend or `DynamicSlot`. Associated output types preserve
fallible native operations; `SlotBorrow` uses lifetime-indexed output types. Methods use
`#[rils_return(...)]` to expose their language results. The generated bridge selects calls
from signatures: `T -> Self`, `&self` with owned `T -> ()/T`, `&self -> T`, and
`&self -> &T/&mut T`. It does not select behavior by wrapper or method name.

Native Copy output checks the stored layout when called. Reference outputs carry a
`DynamicProjection` token into the common execution reference boundary. Projection leases keep the source alive and block replacing a borrowed value while active
(`DynamicSlot` itself allows interior-mutability projections for `RefCell`, whereas language-level
`&mut T` enforces exclusive mutable borrowing). The bridge retains declaration
metadata when an owned input replaces the stored value. These rules do not introduce
additional frontend checks for Rust backend bounds.

The dynamic `SlotReplace` output retains the previous value and the method's result
mapping until the bridge publishes the successful mutation's declaration context.
Only then does `finish()` run that mapping, including `set`'s disposal of the old value.
User-defined destructors therefore observe the updated metadata. Rejected mutations
do not publish declarations acquired from their inputs.

## Exported inherent method requirements

Struct inherent exports retain type-parameter trait bounds from the Rust impl and
method, including `where T: Trait` clauses. The generator normalizes these into
the existing Rils inline bounds and emits each method with its own owner constraints.
It does not require new Rils `where` syntax or make other methods inherit those bounds.
Predicates on compound types, higher-ranked bounds and optional bounds are rejected.
Rust `'static` bounds remain implementation details and never extend Rils lexical references.

A hidden storage parameter's Rust bounds are removed from the language signature.
Declare their language preconditions explicitly on the inherent impl or exported method:

```rust,ignore
#[rils_where(T: Copy)]
impl<T, S: rils_stdlib::storage::SlotCopy<T>> Cell<T, S> {
    #[export_rils]
    #[rils_return(T)]
    pub fn get(&self) -> S::CopyOutput { self.0.copy() }
}
```

`#[rils_where(...)]` adds language constraints without imposing Rust `Copy` on the
erased `DynamicValue` representation. It requires an exported storage-backed inherent
method or impl; its predicates cannot mention the hidden backend. There is no built-in
mapping from `SlotCopy` or method names. Generated source is also the input for the
frontend's cached method contracts. Receiver and call types instantiate those contracts,
then the shared project trait query checks them for analysis and both execution entries.
Native storage still validates Copy on direct low-level calls.

## Implementation-only sequence storage

An exported collection declares its language type parameters followed by one implementation-only Rust storage parameter:

```rust,ignore
#[rils_struct]
pub struct Vec<
    T,
    #[rils_storage(sequence, rils_stdlib::stdlib::collections::vector::Vec, backend = rils_stdlib::storage::Contiguous)]
    S = std::vec::Vec<T>,
>(S, std::marker::PhantomData<T>);
```

The marker supplies the public Rust receiver path and explicitly selects the native backend with `backend = RustPath`. This argument is required for sequence declarations and is rejected for slot declarations. The hidden storage parameter needs a Rust default; it is omitted from generated Rils source, catalog type parameters, and trait declaration matching. It must not appear in generated Rils signatures or public fields. Rust-only constructors and storage bounds remain ordinary Rust code.

Declarations with multiple language type parameters specify their stored entry type explicitly:

```rust,ignore
#[rils_struct]
pub struct Map<
    K,
    V,
    #[rils_storage(sequence((K, V)), crate::Map, backend = rils_stdlib::storage::Contiguous)]
    S = std::collections::HashMap<K, V>,
>(S, std::marker::PhantomData<(K, V)>);
```

The explicit element may be a language type parameter or a tuple of those parameters, including nested or reordered tuples. Every language parameter must occur exactly once; omitted and repeated parameters are rejected. Source, metadata, associated type projection, and generated layouts preserve every language parameter and omit only the trailing backend. Tuple fields retain numeric names (`0`, `1`, ...), so `(K, V)` has the same entry layout as the existing native maps. Omitting the element expression is supported only with one language type parameter. The generated `EntrySchema` describes these parameter positions for argument conversion, output layouts, and borrowed iterator projections. Parameter identity is retained even when different parameters instantiate to the same concrete type.

The receiver provides `with_storage(S) -> Self`. Generated calls specialize owned language parameters to `DynamicValue` and storage to validated `SharedAccess` or `MutableAccess<DeclaredBackend>` views. `SequenceRead` supplies length metadata, including indexed reads of fixed arrays; calls between query methods execute normally. No method body is copied into the execution crate, and no method-name registration is needed.

The generic call adapter handles shared or mutable receivers, `usize` arguments, owned language parameters and owned `Self` inputs. Results may be `()`, `bool`, `usize`, a language parameter, `Option<parameter>`, or an owning iterator of a parameter. Borrowed element inputs, shared `Self` inputs and `Self` results require a declared sequence-context handler. The native specialization is checked against the required Rust output representation; `#[rils_return(...)]` preserves the language signature when Rust returns an associated backend output. Input mappings use `#[rils_param(...)]` as described below. Backend types cannot leak into public fields or exported language signatures.

`SequenceTruncate` supplies suffix removal. Its `TruncateOutput` is `()` for Rust Vec and `Result<(), String>` for Rils mutable views. Standard-library `clear` calls `truncate(0)` using the same method bodies on both backends. Borrow checks and destruction remain in the storage implementation; the execution bridge requires a mutable reference and rejects fixed arrays.

`SequenceTransfer<T>` covers push, insert, pop, remove, and swap-remove. Rust Vec keeps its existing return types; Rils storage uses `DynamicValue` transfers and fallible results. Signatures with owned element inputs require an owned argument frame. Arguments are decoded before obtaining the mutable view, in declaration order; conversion or mutation failures release consumed inputs normally. The execution adapter retains the receiver, converts elements, and wraps output values, including the concrete element layout of an empty Option. It does not choose collection operations by name.

Borrowed language-parameter arguments retain their original query value and declaration context. `SequenceSearch<T>` uses a context-backed storage implementation to project elements and call the declared `PartialEq`; it preserves short-circuiting and comparison errors for vectors, arrays, and borrowed slices. Hash and ordered collection operations likewise call declared trait implementations. Methods needing callbacks use `#[rils_sequence_context(handler)]` to invoke their standard-library body with an owned call context and declaration-generated entry schema. The generic context supplies projections, trait calls, cloning and short-lived mutable storage access; comparison finishes before structural changes are committed.

Owned `Self` inputs also use the generated mutable-call path. The call frame retains each owned container and lends its mutable view only during the method call; aliases of the receiver, borrowed inputs, and incompatible layouts are rejected before mutation. `SequenceExtend` moves elements between storage backends, so `Vec::extend(&mut self, other: Self)` executes its declared body without a method-name branch, an argument-type override, or a temporary element array. Source and destination borrow checks precede element transfer.

Shared zero-argument methods declaring an iterator of references execute their bodies through `SequenceIter`. Its lifetime-indexed output preserves Rust borrows. The language item shape may contain nested tuples of shared references, such as `(&K, &V)`; projections combine the declared type-parameter identity with `EntrySchema`, rather than guessing fields from concrete types. The execution backend retains the lexical source, codec, and structural-mutation lease. These methods use borrowed dispatch. Direct Rust dispatch should use `requires_owned_native_call(symbol)` to select the appropriate call entry point.

Storage-backed exported trait impls can include the hidden backend parameter. Bounds directly on that parameter remain Rust-only; bounds on language parameters remain part of the declaration. An associated type can specify its language representation at its definition:

```rust,ignore
#[rils_impl]
impl<T, S: SequenceIntoIter> IntoIterator for Vec<T, S> {
    #[rils_associated(T)]
    type Item = S::Item;
    #[rils_associated(Iter<T>)]
    type IntoIter = S::IntoIter;
    fn into_iter(self) -> Self::IntoIter { self.0.into_iter() }
}
```

The source and metadata use the associated language type, while Rust retains `S::IntoIter`. Backend types cannot leak through trait requirements, associated language types, or method signatures. Duplicate overrides and overrides outside exported storage-backed trait impls are rejected; trait method return overrides remain forbidden.

Owning zero-argument `IntoIterator` methods execute the original body using `SequenceIntoIter`. The native call prepares an `OwnedElements` cursor after ownership and borrow checks; its Rust item is `Result<DynamicValue, String>`, preserving lazy failures at the execution boundary without changing the declared language item type. The body must return `OwnedElements`; the adapter checks its entry layout and retains its codec and declared iterator type. Arrays, Vec, VecDeque, BinaryHeap, HashMap, BTreeMap, HashSet, and BTreeSet share this path. The cursor is never converted to an opaque generator, so remaining-element traversal, lexical references, and destruction stay intact. These protocols do not change the physical Rils storage layout.

`VecDeque<T, S>` reuses the sequence backend marker. `SequenceDeque<T>` supplies double-ended transfers, and `SequenceClone` supplies endpoint cloning through the shared access view and its generic clone service. Empty outputs retain the concrete element type and clone failures propagate. No deque method names are registered in the macro or execution adapter.

`BinaryHeap<T, S>` uses `SequenceHeap<T>` for priority operations and `SequenceClear` for clearing. Its standard-library backend performs heap algorithms through the declared comparison contract; the Rust backend requires `T: Ord`. Contextual priority operations share the sequence schema and trait callbacks with ordered maps and sets.

Map and Set operations are implemented by standard-library capabilities such as `MapInsert`, `MapSearch`, `MapClone`, `MapKeys`, `MapValues`, `SetInsert`, `SetRelations`, and `SetAlgebra`. Entry construction and extraction follow the declaration schema, including reordered or nested layouts. Two-container operations retain each operand's own services and merge the metadata needed by the result. Set algebra selects identities before cloning and preserves the right operand's value for equal keys. The old `native_collections` helper module and keyed method-name dispatcher have been removed; use `with_storage` and these capabilities for a custom backend.

Static methods returning `Self` can construct a sequence with either no input or one owned array. `SequenceNew` supplies an empty backend. `SequenceFromArray<T>::Array<N>` supplies the array input representation, whose `ArrayInput::build` transfers its elements and wraps the result. A parameter can project its Rust backend type into its Rils declaration:

```rust,ignore
#[export_rils]
#[rils_return(Self)]
pub fn from<const N: usize>(
    #[rils_param([T; N])] values: S::Array<N>,
) -> <S::Array<N> as ArrayInput>::Output<Self> {
    ArrayInput::build(values, Self::with_storage)
}
```

`rils_param` is allowed only on exported inherent method parameters of a storage-backed type; duplicate mappings, receiver mappings, and backend leakage are rejected. Generated source and metadata use the mapped type, while Rust keeps the original signature. Native array construction specializes the erased Rust length to zero; the actual length lives in the owning input cursor. Therefore constructor bodies and where clauses cannot mention that const parameter: query the backend input when length is needed. Other const-dependent constructor signatures are rejected.

The execution boundary resolves the result layout, retains declaration metadata, and validates constructor inputs and outputs. It calls the original method with `OwnedSequence` storage; it does not implement `Vec::from` or bypass a migrated `new` method. Constructors have a typed owned entry point. Rust callers using the default backend may need to specify `Vec::<T>::new()` / `Vec::<T>::from(...)`, `HashMap::<K, V>::new()`, or annotate the result type, because storage is now generic. This applies to all seven collection families.

### Native sequence backend registration

The selected backend implements `rils_value::SequenceBackend` and, for mutating methods,
`rils_stdlib::storage::SequenceStorage`. The macro registers its header layout, typed builder,
destructor, indexed views and lease ledger. Native calls carry this backend type through
`Call::mutable::<B, _>`; no runtime table of collection method names is generated.
`SequenceBackend` is unsafe to implement: shared/mutable views must identify the same owned
slot and initialization state, and mutations must honor leases before invalidating paths.

The standard `Contiguous` backend stores payload bytes using one element layout and checked
stride, with sparse ownership state and lease entries outside those bytes. Empty headers
keep the deferred element dependency; they do not resolve recursive children prematurely.
Backend identity participates in cross-domain compatibility even if two headers have equal
size. Backend pointers and Rust `TypeId` are process-local and are not serialized in `.rilsbc` (v9).
