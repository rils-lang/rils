# Rils Benchmarks

`rils-bench` is an opt-in benchmark tool. It measures public Rils APIs and deliberately does
not add benchmark-only hooks to the runtime. Its Rils workloads live as editable files in
`cases/`; the runner compiles those files during benchmark setup and supplies the workload as a
function argument. `cases/rils.toml` also declares the directory as an independent Rils project,
so workspace-wide Analyzer scans do not treat benchmark scripts as modules of the repository root.

Run it from the repository root through the `rils-scripts` entry point:

```console
rils run tools/rils-scripts -- benchmark vm-integer-loop
rils run tools/rils-scripts -- benchmark --list-scenarios
rils run tools/rils-scripts -- benchmark --suite 0.5-core --output target/benchmarks/baseline-0.5.json
rils run tools/rils-scripts -- benchmark --compare target/benchmarks/base.json target/benchmarks/head.json
```

### 0.5 Benchmark Matrix & Suites

`rils-bench` emits Schema v2 JSON (`min_ns`, `median_ns`, `p95_ns`, `max_ns`, `mean_ns`,
heap allocation counts/bytes, `median_peak_live_bytes`, OS process `rss_bytes`/`peak_rss_bytes`,
optional `storage` metrics, and per-phase `phases` for cold-start probes).

Curated suites (`--suite smoke`, `--suite 0.5-core`, `--suite 0.5-full`) cover:
- **Float arithmetic**: `vm-float-loop`, `vm-float-dot` (`--float-type f32|f64`)
- **Recursion & deep stacks**: `vm-fib-recursive`, `vm-deep-recursion`
- **Closures & higher-order callbacks**: `vm-closure-capture`, `vm-hof-callback`, `vm-native-callback`
- **Collections**: `vm-hash-map-counts`, `vm-hash-map-strings`, `vm-btree-map-ints`,
  `vm-btree-map-strings`, `vm-btree-set-ints`, `vm-vec-deque`, `vm-binary-heap`, `vm-vec-push`,
  `vm-record-vec-push`
- **Recursive tree resident memory**: `vm-recursive-tree` (reports retained heap bytes and traversal time)
- **Lifecycle & cold start**: `compile-small`, `compile-medium`, `load-record-fields`, `link-host`,
  `cold-start-probe` (runs fresh subprocesses in suites via `--cold-subprocess` / `--image-file`)
- **Rust host boundary**: `vm-host-call-scalars`, `vm-host-call-strings`, `host-call-script-loop`

For Analyzer latency and resident memory on multi-module workspaces:

```console
python tools/benchmark-analyzer.py --executable target/release/rils-analyzer --label baseline --include-large --large-modules 60
```

`rils run tools/rils-scripts -- benchmark vm-hash-map-counts --work 1000` runs 1000 read/update pairs
over 100 integer keys, then checks the weighted counts (49500). Timed executions reuse
the compiled module and build a fresh map on every iteration.

Use `vm-vec-push` and `vm-record-vec-push` with `--work 250`, `500`, `1000`, and
`2000` to compare how append time and allocations grow for integers and user-defined
records. Each run builds a fresh vector and checks its final length.

On Windows x64, appending 2,000 integers took 176.7 ms at `c6186d92` and 9.4 ms
with incremental declaration transfer. Appending 2,000 two-field records went
from 741.3 to 14.7 ms. These are medians of five executions of the same stripped
image after one warmup. Doubling the record count from 1,000 to 2,000 increased
time 2.2 times in the updated VM, compared with 3.9 times at the baseline.

`rils run tools/rils-scripts -- benchmark vm-record-borrows --work 2000` calls a script function
with `&mut Counter<i32>` and `&i32` on each iteration and checks the final field
value. It runs a stripped image. Use `vm-hash-map-counts` and
`vm-native-iterator-returns` to measure reference creation during standard-library calls.

On Windows x64, a stripped entry calling `run(2000)` from the record-borrow fixture
took 11.75 ms at `5801e40d` and 8.44 ms with reference layout reuse. Allocations
per execution dropped from 176,685 to 80,692. Using identical images for the
external HashMap counter and string-split loop gave 92.83 to 74.42 ms and
188.54 to 145.79 ms respectively. Timings are medians of nine warmed executions
per binary in alternating batches. Allocation counts were measured separately.

`vm-string-split` splits the same five-piece string on each round.
`--split-operation` accepts `create`, `for-count`, `next-count`, `for-len` and
`next-len`. The explicit loops match the returned Option once per poll. The
count workloads expect 5 items per round and the length workloads expect 26 bytes.

```console
rils run tools/rils-scripts -- benchmark vm-string-split --split-operation for-len --work 10000
```

On Windows x64, two release VMs ran identical stripped images with 10,000
rounds. Each timing is the median of nine warmed executions, alternating binaries
in batches of three. Allocation counts come from a separate execution of each image.

| Split operation | At `c67e10d5` | With layout reuse and sum moves | Allocations before → after |
| --- | ---: | ---: | ---: |
| Create and drop | 17.36 ms | 12.10 ms | 400,909 → 260,922 |
| Count with `for` | 95.61 ms | 70.98 ms | 1,790,910 → 1,420,923 |
| Count with `next()` | 109.12 ms | 102.60 ms | 2,120,939 → 1,980,952 |
| Sum lengths with `for` | 105.80 ms | 93.15 ms | 1,990,926 → 1,620,936 |
| Sum lengths with `next()` | 160.28 ms | 146.11 ms | 2,770,955 → 2,430,965 |

Creating 10,000 cursors accounts for 139,987 fewer allocations in both count
controls. The `for` loop saves a further 230,000 because each of its 60,000
polls can reuse three empty declaration maps and each of the 50,000 yielded items moves
out of its Option without a temporary move-state table. The explicit count
loop only tests the tag with `Some(_)`.

The external `string_split.rilsbc` runs the loop at script scope. Its median
fell from 130.59 to 102.23 ms and cumulative allocated bytes from 232.48 to
166.68 MB. All runs returned 260,000. Peak live allocation rose by less than
1 KiB in the create and count controls and fell by about 1 KiB in the length controls.

All 14 combinations in the seven-source `vm-iterator-next` matrix also allocated
less with 500 rounds per run, ranging from 1.5% for explicit borrowed Map
iteration to 11.7% for a borrowed Vec with `for`. Elapsed time for the
borrowed Map `next()` case was 145.28 and 146.15 ms respectively.

In separate stack samples of the updated VM, the registered cursor method call
appeared in 40% of 1,498 explicit count samples and 28% of 1,679 explicit length
samples. Resolving the receiver's declaration owner appeared in 11% and 9%
respectively. Binding the `Some(part)` payload appeared in 9% of the length
samples. These inclusive stack counts overlap.

Measure the fixed public bytecode-call cost before evaluating loop changes:

```console
rils run tools/rils-scripts -- benchmark vm-empty-call
```

Compare the supported counter integer types with the same workload:

```console
rils run tools/rils-scripts -- benchmark vm-counter-loop --integer-type i32
rils run tools/rils-scripts -- benchmark vm-counter-loop --integer-type u32
rils run tools/rils-scripts -- benchmark vm-counter-loop --integer-type i64
rils run tools/rils-scripts -- benchmark vm-counter-loop --integer-type u64
rils run tools/rils-scripts -- benchmark vm-counter-loop --integer-type usize
```

The tool emits one JSON record containing wall-clock and allocation metrics. The Python wrapper
adds source revision and host metadata, then writes the record beneath `target/benchmarks/`.
Those machine-specific results include the case filename and source revision in their metadata;
they are generated artifacts and must not be committed.

Before running samples, the wrapper builds with Cargo and reads the executable path
from Cargo's artifact output, honoring the configured shared target directory. It checks
the adjacent `rils-bench.d` dependency file: local `crates/rils_*` and `tools/rils-bench`
sources must belong to the current checkout. An artifact retained from another checkout
or archived baseline causes a clear failure before execution or metadata is saved; the
wrapper never deletes build caches automatically. Rebuild the affected local packages
for the intended checkout before retrying. This checks artifact source paths, not a
content hash of the entire checkout; keep source snapshots for uncommitted comparisons.

The initial `vm-integer-loop` scenario compiles once, warms up the bytecode VM, then measures
repeated execution of a fixed integer loop. It is intended to expose instruction-dispatch,
register, and frame-allocation regressions without including parse or compile time.

`vm-counter-loop` compares and increments a counter of the selected integer type. Its limit
must fit that type. For a million iterations at any of the twelve widths, use `vm-family-loop`.
It uses a `usize` counter and an accumulator bounded by `(x * 3 + 1) % 37`, which fits even
in `i8`. `vm-mixed-family-loop` runs the same loop with a user-defined record and a `Vec` in
the function and reads both at the end. Each sample checks its result against Rust.

```console
rils run tools/rils-scripts -- benchmark vm-family-loop --integer-type i8 --work 1000000
rils run tools/rils-scripts -- benchmark vm-mixed-family-loop --integer-type i8 --work 1000000
```

### Record construction, field reads and symbol stripping

```console
rils run tools/rils-scripts -- benchmark vm-record-fields --work 10000 --warmups 3 --iterations 9
rils run tools/rils-scripts -- benchmark vm-record-fields-stripped --work 10000 --warmups 3 --iterations 9
rils run tools/rils-scripts -- benchmark load-record-fields --work 10000 --warmups 3 --iterations 9
rils run tools/rils-scripts -- benchmark load-record-fields-stripped --work 10000 --warmups 3 --iterations 9
```

Each loop iteration reads two fields from the previous `Point`, constructs its replacement
in reverse declaration order and assigns it to the same local. Both images run the same
script and check that the final `x` equals the iteration count. The VM scenarios time a
public call on a preloaded module, including call setup and execution. The load scenarios
time decoding and verifying an in-memory image and dropping the module. Compilation, disk
I/O and the initial check of the script result are outside both measurements.

Use `ast-record-read` and `vm-record-read` to measure two field reads per iteration on
one record. The checksum must equal the iteration count. The corresponding
`ast-record-write` and `vm-record-write` cases assign both fields in place and check
their final difference. Use the same work, warmups and iterations as above. The AST
scenarios register the program once in a persistent Engine and time evaluation of
the short `run(count)` invocation, including its frontend analysis.

The `ast-record-match` and `vm-record-match` cases borrow an enum with a nested
struct. Each iteration rejects one arm on a literal, then reads a field bound
out of declaration order in the next arm. Both check the sum against the loop count.

```console
rils run tools/rils-scripts -- benchmark ast-record-match --work 10000 --warmups 3 --iterations 9
rils run tools/rils-scripts -- benchmark vm-record-match --work 10000 --warmups 3 --iterations 9
```

The variant-pattern workload matches a borrowed `Option<Event>`. Each iteration tries a unit
variant and a failing tuple literal before binding the second tuple field. All three scenarios
check that the returned sum equals the iteration count. VM runs load the full or stripped
image before timing, and report its serialized size in `image_bytes`.

```console
rils run tools/rils-scripts -- benchmark ast-variant-match --work 10000 --warmups 3 --iterations 9
rils run tools/rils-scripts -- benchmark vm-variant-match --work 10000 --warmups 3 --iterations 9
rils run tools/rils-scripts -- benchmark vm-variant-match-stripped --work 10000 --warmups 3 --iterations 9
```

The 2026-11-26 Windows x86-64 release comparison used the same workload on `34f29b92`
and the indexed variant implementation. Each time range gives the medians of two runs
with the revision order reversed. Allocation counts apply to the entire 10,000-iteration call.

| Backend | Baseline median | Indexed median | Allocations before → after | Image bytes before → after |
| --- | ---: | ---: | ---: | ---: |
| Interpreter | 242.0–243.9 ms | 220.9–222.3 ms | 3,466,790 → 3,256,814 | — |
| VM, full image | 220.0–220.4 ms | 201.2–207.0 ms | 3,340,735 → 3,130,735 | 5,147 → 5,051 |
| VM, stripped image | 218.3–222.5 ms | 200.5–204.6 ms | 3,340,735 → 3,130,735 | 2,732 → 2,636 |

The three functions in `cases/variant_probe.rils` use the same borrowed `Some(Event::Pair(7, 1))` and loop.
`vm-variant-tag` checks the two tags and ignores both fields. `vm-variant-miss` additionally compares the
first field with zero and takes the fallback arm. `vm-variant-bind` binds and reads the second field.
Each function checks that the final sum equals the requested work.

```console
rils run tools/rils-scripts -- benchmark vm-variant-miss --work 10000 --warmups 2 --iterations 7
```

The read-only probe comparison used the runtime at `17dc1083` as its baseline on Windows x86-64.
Time ranges are the medians for 10,000 iterations with the executable order reversed on the second run.
Allocations per loop iteration are the difference between the 10,000- and 1,000-iteration totals divided by 9,000.

| Scenario | Baseline median | Read-only probe median | Allocations per iteration |
| --- | ---: | ---: | ---: |
| VM, tags only | 51.1–51.5 ms | 29.0–29.3 ms | 76 → 36 |
| VM, nested literal miss | 81.8–82.3 ms | 34.0–34.2 ms | 126 → 41 |
| VM, successful binding | 116.1–117.2 ms | 93.2–96.4 ms | 175 → 135 |
| VM, combined match | 200.2–203.4 ms | 108.9–109.8 ms | 313 → 148 |
| VM, combined match, stripped | 201.9–202.9 ms | 112.5–112.8 ms | 313 → 148 |
| Interpreter, combined match | 225.4–228.2 ms | 129.9–131.0 ms | 321 → 156 |

The i32 counter-loop control used 137 allocations per invocation at both scales with both runtimes.
The combined VM case still peaked at 40,647 live bytes. Successful bindings retain the lexical
references needed by the arm body.

For an end-to-end comparison across revisions, compile `cases/vm_record_fields.rils` with
each revision's release CLI and run each image with its matching CLI. Use
`rils run --print-result <image>` to check the return value of 10,000. Older CLIs
that predate the flag print bytecode results by default. Alternate the revision order
across samples and record file sizes separately from elapsed time. These measurements
also include process startup and file I/O.

`vm-modular-loop` runs the i32 recurrence `x = (x * 17 + 11) % 1000003`, starting at 1,
with a separate loop counter. At 10,000 iterations its result must be 79,974;
at 1,000,000 it must be 169,550. This exercises
four arithmetic results and one comparison per iteration. Compilation, first-use metadata
initialization and process startup are outside the measurement; the public bytecode call's
verification, linking and frame setup remain included.

```console
rils run tools/rils-scripts -- benchmark vm-modular-loop --work 10000 --warmups 3 --iterations 11
rils run tools/rils-scripts -- benchmark vm-modular-loop --work 1000000 --warmups 3 --iterations 11
```

Compare allocation counts as well as time. Numeric codec selection is generated from the
stdlib declarations without constructing temporary layouts; warmed arithmetic on inline
numbers should not allocate per iteration. Run both `--work 1000` and `--work 10000` to
distinguish fixed call allocations from loop-dependent allocations. Keep a separate subprocess
benchmark when evaluating CLI startup; its total elapsed time is not pure VM execution time.

In 0.5.0, the bytecode VM executes on a unified zero-`Value` linear slab stack frame with
16-byte compact `VmOp` instructions, superinstruction fusion, 24-byte SSO `VmString`, and
3-tier `CallNativeRaw` static native stubs (no `DynamicValue` round-trip in hot paths).
Use `vm-modular-loop` for the original i32 workload, `vm-record-read` for field reads in the
loop, and `vm-native-len` for repeated native calls.

Historical pre-0.5 (v8 compact-frame) reference observations:

On 2026-11-27 the Windows release CLI ran the same million-iteration v8 image in
747.9 ms on `5004246b` and 56.9 ms with compact frames. These are medians of seven
interleaved process runs after two warmups. Both returned 169,550 at exactly 17,000,013
instructions. Reusing one image isolates frame execution from MIR instruction elimination.

On the same Windows x64 machine (Core Ultra 7 270K Plus), a comparison with `2541d639`
used identical v8 images, one warmup and five interleaved CLI timings per binary. With three
nested 100-step counters and a bounded accumulator of the same integer type, the eleven
additional integer types ran 12.1–19.1 times faster. The i32 median went from 54.7 to 52.3 ms.
In the original modular loop, adding one record or Vec read after the loop in the same
function gave medians of 52.0 and 51.9 ms, down from 690.5 and 688.0 ms.

Moving reads inside a 100,000-iteration loop gave 169.1 to 122.6 ms for two record fields
and 233.1 to 183.8 ms for the Vec indexing workload. In the warmed benchmark,
`vm-family-loop` and `vm-mixed-family-loop` at i32 took 26.1 and 26.2 ms for a million
iterations. Each scenario's allocation count stayed constant from 1,000 to 1,000,000 iterations.

The 2026-11-20 Windows release check of the equivalent 10,000-step top-level script
reduced warmed execution from 28.36 ms to 14.35 ms, allocations from 480,136 to 136,
and cumulative allocated bytes from 55,059,842 to 19,842. Both executions returned 79,974.
The same original bytecode was used for both versions; 11 warmed execution samples were
measured separately from allocation counting. Interleaved subprocess measurements (15 samples)
fell from 60.40 ms to 46.18 ms; cold declaration initialization remains a separate optimization.
These are machine-local observations, not cross-platform timing guarantees or CI thresholds.

The reusable function-call scenario above measured 138 allocations and 20,010 allocated bytes
at both 1,000 and 10,000 steps after this change. Its small fixed overhead differs from the
top-level entry API. Preserve this distinction when comparing historical measurements.

The subsequent native numeric bridge check on 2026-11-20 compared against `a7d391e4`
using identical workspace features and release profiles. The same shared target directory
was reused; no builds or tests overlapped sampling. `vm-modular-loop` at work=1,000,000,
warmups=2 and samples=7 was run twice with reversed executable order:

| Measurement | Before | After |
| --- | ---: | ---: |
| Million-step modular loop, first pair | 1426.77 ms | 808.25 ms |
| Million-step modular loop, reversed pair | 1392.35 ms | 816.03 ms |
| 10,000-step modular loop | 14.01 ms | 8.05 ms |
| Million-step top-level CLI, including startup | 1424.75 ms | 847.70 ms |

The function-call workload retained 138 allocations / 20,010 allocated bytes at both
10,000 and 1,000,000 steps. Counter-loop medians at work=100,000 fell by 31–38% across
i32/u32/i64/u64/usize; allocation counts, bytes and peak live bytes stayed unchanged
in every tested case. Empty-call and native-number-return controls showed no measured
slowdown in this run. The CLI comparison used identical precompiled bytecode, one warmup
and seven interleaved subprocess samples; every million-step execution returned 169,550.
These results isolate this bridge change, not the cost of compact typed registers or
future instruction optimizations. Raw JSON, source snapshots and binary hashes remain
under ignored `target/numeric-bridge/`; the numbers are not CI thresholds.

`vm-empty-call` uses the same public bytecode call path but returns its integer argument directly.
Compare it with `vm-counter-loop` to separate verifier, exported-function lookup, Host linking,
and frame setup from per-iteration execution cost.

Measure a single borrowed native method with the same image in both phases.

```console
rils run tools/rils-scripts -- benchmark vm-native-len --work 10000 --warmups 3 --iterations 9
rils run tools/rils-scripts -- benchmark load-native-len --work 10 --warmups 3 --iterations 21
```

`vm-native-len` loads the image once and checks `"x".len()` on every loop iteration.
`load-native-len` times decoding, verification, native linking and dropping the module.
Its initial execution validates the fixture outside the timed samples. Compare the
execution case to `vm-counter-loop --integer-type i32` at the same loop count.

On one Windows release build, prelinking reduced the 10,000-iteration length
loop from 30.77 ms to 20.62 ms and from 260,143 allocations to 230,144. Loading
the 3,873-byte image took 35.85 µs before and 36.30 µs after. These figures
use two batches per binary, alternating the baseline (`e784bf05`) and the
prelinked build, with three warmups and nine execution or 31 load samples per batch.

Native method return conversion has three VM workloads:

```console
rils run tools/rils-scripts -- benchmark vm-native-number-returns --work 1000
rils run tools/rils-scripts -- benchmark vm-native-string-returns --work 1000
rils run tools/rils-scripts -- benchmark vm-native-iterator-returns --work 1000
```

The number case calls `overflowing_add` and `checked_add`, exercising a tuple,
an Option and scalar results. The string case trims text, strips a prefix and
checks the returned length. The iterator case splits a string into three pieces
per loop and validates every item. Compilation and first execution are outside
the measurements. Compare time and allocation counts using the same cases and
sample settings on both revisions; these are complete VM call measurements,
including loop/control overhead, rather than isolated converter timings.

The complete iterator path also has an explicit source/call matrix:

```console
rils run tools/rils-scripts -- benchmark vm-iterator-next --iterator-source borrowed-vec --iterator-call next --work 1000
rils run tools/rils-scripts -- benchmark vm-iterator-next --iterator-source borrowed-map --iterator-call for --work 1000
rils run tools/rils-scripts -- benchmark ast-iterator-next --iterator-source borrowed-vec --iterator-call for --work 100
```

`--iterator-source` accepts `owned-vec`, `borrowed-vec`, `borrowed-map`,
`borrowed-array`, `generator`, `range`, and `script`. `--iterator-call` selects
explicit `next()` calls (including Option inspection/unwrapping) or `for` dispatch.
Both consume eight items per work round and verify a checksum of `36 * work`.
The case filename records both selections in the JSON and result filename.

Timing includes one public VM invocation, iterator creation, consumption, item
access, loop control and destruction. Compilation and warm-up remain outside it.
Borrowed sources and the split input string are constructed once per invocation;
the eight Map inserts occur outside the repeated work loop. Owned Vec necessarily
constructs a fresh eight-element source each round. Generator splits eight pieces
whose lengths are 1 through 8; Range and a script Iterator yield 1 through 8.
These are end-to-end paths, not isolated `next()` or allocation-free storage timings.
`ast-iterator-next` reuses the same source/call matrix and checksum with a persistent
Engine. Source declarations are installed outside measurement; each sample evaluates
`run(work)` through the public API, so parsing and analysis of that short invocation
remain included. Do not compare its absolute timings with VM as pure dispatch costs.
Use `--work 1000` or more to amortize the one-time borrowed-source setup, compare
identical source/call settings across revisions, and normalize by `8 * work` yielded
items. Each round additionally polls once for exhaustion. Range and script provide
controls for changes limited to native Iter. Compare with `vm-empty-call` and the
existing native storage workloads; do not subtract their timings as if they had
identical setup costs.

The cursor declaration change was compared locally on Windows x86-64 in release
mode against `62039462`, with the same benchmark sources copied into the baseline
source snapshot. Both builds used the existing shared target directory; only local
release packages were refreshed between builds, and dependency source paths were
verified before saving the two executables. No builds or tests ran alongside samples.
With work=1000, warmups=3, iterations=10, the measured changes were:

| Source | `next` median time | `for` median time | `next` allocations | `for` allocations |
| --- | ---: | ---: | ---: | ---: |
| Owned Vec | -9.5% | -19.0% | -5.4% | -24.8% |
| Borrowed Vec | -25.9% | -66.0% | -29.0% | -71.3% |
| Borrowed Map | -25.4% | -67.2% | -28.0% | -62.7% |
| Borrowed array | -26.8% | -66.5% | -28.9% | -70.7% |
| Generator | +0.6% to +1.0% | -4.0% | +1.4% | -3.6% |
| Range | -0.8% | -2.1% | unchanged | unchanged |
| Script | -0.6% | see below | unchanged | unchanged |

Generator `next` was repeated with reversed executable order. Script `for` changed
from +10.6% in the first pair to -0.7% in the reversed-order repeat, so its timing is
inconclusive; its allocation counts, bytes and peak were identical. The existing
`vm-native-iterator-returns` scenario (work=5000, warmups=3, iterations=15) improved
by 2.0% and 3.0% in two pairs, with allocations -2.4% and allocated bytes -3.4%.
These local samples are observations, not release thresholds or universal speedups.

Caching also has a live-memory tradeoff: borrowed Map `next` peak grew from 79,702
to 104,289 bytes, and Map `for` from 87,450 to 91,514 bytes, despite lower total
allocated bytes. Tuple/reference layout and output metadata remain alive with the
cursor; attributing the exact peak increase requires allocation profiling. Borrowed
Vec and array peaks decreased. The JSON records and executable hashes remain local
under `target/benchmarks/iterator-*` and are not committed.

The standard-library blanket impl change was compared against `0e2104cc` on
2026-11-13, using the same release configuration, Windows x86-64, shared target,
and verified dependency source roots. The seven-source matrix used work=1000,
warmups=3 and iterations=15. Explicit `next()` timings changed by -0.4% to +1.2%;
allocation counts differed by only 1 to 39 allocations per invocation, not per
iteration, and peak live bytes were identical. The owned Vec `next` result uses
an isolated repeat because its initial pair overlapped another benchmark.

Executing the declared `IntoIterator` body adds observable conversion costs:

| Source | `for` median time | `for` allocations | `for` allocated bytes |
| --- | ---: | ---: | ---: |
| Owned Vec | +5.6% | +4.5% | +3.6% |
| Borrowed Vec | +14.4% to +14.8% | +23.5% | +18.1% |
| Borrowed Map | +8.6% to +10.5% | +12.3% | +12.3% |
| Borrowed array | +13.2% to +13.3% | +20.0% | +17.6% |
| Generator | -0.5% | +2.3% | +1.8% |
| Range | +2.6% | +4.8% | +4.1% |
| Script | -0.2% | +0.4% | +0.2% |

The borrowed `for` cases were repeated; allocation metrics were identical.
The separate `vm-native-iterator-returns` case (work=5000, warmups=3,
iterations=15) changed by +2.2% and +5.3% in two pairs with reversed executable
order; allocations increased 3.6%, allocated bytes 3.1% and peak live bytes 2.4%.
These eight-item rounds emphasize conversion overhead. Source inspection points
to ordinary call setup, ownership checks and returned-value processing; borrowed
cursor checks construct temporary reference descriptors, while owned cursor checks
can traverse remaining elements. These are not isolated per-operation measurements
or evidence of strictly constant conversion cost. Generic call and reference
metadata optimizations remain follow-up work; the declared method body must still
execute. Raw results and executable hashes remain in local
`target/benchmarks/blanket-*` files and are not committed.

The qualified `for` dispatch fix was compared against `0cf76fb1` on 2026-11-16
on Windows x86-64. Both snapshots used the same benchmark harness, shared target
and release configuration; local dependency roots and executable hashes were
checked. No builds or tests overlapped measurement. All seven sources were tested
with `next` and `for` in both AST and VM modes (28 cases), work=100, warmups=2 and
iterations=9. The AST `for` changes were:

| Source | Median time | Allocations | Allocated bytes |
| --- | ---: | ---: | ---: |
| Owned Vec | -9.6% | -11.9% | -16.4% |
| Borrowed Vec | -9.1% to +2.5% | -16.1% | -21.1% |
| Borrowed Map | -10.0% | -15.5% | -19.7% |
| Borrowed array | -10.0% to +12.1% | -16.1% | -21.1% |
| Generator | -6.4% | -7.8% | -9.3% |
| Range | -15.1% | -16.7% | -23.4% |
| Script | -41.2% | -42.9% | -32.6% |

Borrowed Vec/array `for` and array/script `next` were repeated with reversed
executable order. Their allocation metrics repeated exactly, but the borrowed
`for` timing gains are inconclusive; array `next` also moved from +11.3% to -0.2%.
AST native explicit `next` allocations increased by less than 0.02%, and script
explicit `next` by 0.37%. AST `for` peak live bytes increased from 154,961 to 159,665
for native sources and from 158,310 to 159,814 for script; public invocation
analysis remains included, so these peaks cannot be attributed solely to cursor
binding. VM allocation counts, bytes and peaks were identical in all 14 cases;
median time changes ranged from -4.1% to +3.6%. These local observations are not
performance thresholds. Raw JSON and hashes are in ignored
`target/benchmarks/iterator-next-*` files.

Native continuous storage can be measured independently of script dispatch:

```console
rils run tools/rils-scripts -- benchmark sequence-build --work 10000
rils run tools/rils-scripts -- benchmark sequence-index --work 10000
rils run tools/rils-scripts -- benchmark sequence-mutate --work 10000
rils run tools/rils-scripts -- benchmark sequence-into-iter --work 10000
```

These scenarios use `i32`; `--work` is the number of elements. Build includes construction
and destruction. Index reads a prepared sequence outside the timed setup. Mutate includes
construction and 64 insert/remove pairs at the middle. Into-iter includes construction,
draining and consuming the cursor. Every read workload verifies the expected result.

The additional `storage` object reports adjacent element stride, occupied element span,
retained heap bytes (including spare capacity and metadata), and header size. It measures
public leaf addresses without dereferencing unchecked pointers. For the contiguous backend
the occupied span is `length * 4`, while capacity allocation is separately verified by the
storage tests. Total operation allocations also include temporary conversions, projections
and descriptor checks; they are not the count of allocations retained by the sequence.
The Python wrapper records whether the working tree is dirty alongside the base revision.

For a historical comparison, run the same workload, release profile, work, warmups and
sample count against an isolated checkout/archive of the baseline. Adapt only benchmark
imports and constructor syntax if its public API differs, and record that adaptation with
the baseline revision. Keep JSON results under `target/benchmarks/`; they are local artifacts,
not a performance release threshold. Avoid running tests/builds during timed samples.

The fixed cost of empty containers has a separate workload:

```console
rils run tools/rils-scripts -- benchmark sequence-empty-headers --work 10000
rils run tools/rils-scripts -- benchmark sequence-build --work 1
rils run tools/rils-scripts -- benchmark sequence-build --work 4
rils run tools/rils-scripts -- benchmark sequence-build --work 17
```

`sequence-empty-headers` builds an inline array of empty sequence headers. Its work count is
the number of containers, and its occupied span comes from the array's physical layout.
The retained-byte metric includes each header's lease metadata; it does not include the
temporary boundary values used during construction. Timings and total allocations do include
those temporaries. This workload exposes header costs that a single large vector hides.
Header size is a process-local implementation detail, not an ABI guarantee.

For an uncommitted baseline, retain its complete source snapshot and a hash alongside the
compiled benchmark executable before changing runtime code. Merely recording the shared
base commit does not identify the two different working-tree implementations.

Borrowed reads and writes can be compared across arrays, sequences and nested record fields:

```console
rils run tools/rils-scripts -- benchmark storage-projection-read --work 10000 --projection-storage sequence --projection-depth 0
rils run tools/rils-scripts -- benchmark storage-projection-write --work 10000 --projection-storage sequence --projection-depth 3
rils run tools/rils-scripts -- benchmark storage-projection-read --work 10000 --projection-storage array --projection-depth 8
```

Both projection scenarios prepare storage outside the timed samples. `--projection-depth`
selects 0..=32 single-field record layers beneath each element; the index adds one more path
step. Test depths 0, 3 and 8 to cover a single index, an inline nested path and a spilled path.
`--projection-storage` accepts `array` or `sequence`, and the JSON case records both settings.
Reads sum the actual stored integers. Writes negate each integer in place, alternating the
expected sign each execution and checking the sum. Setup and destruction are excluded;
these are native storage operations, not complete script/VM workloads.

Compare allocation counts and bytes as well as elapsed time. Array and nested field accesses
can still allocate temporary layout handles even when their paths fit inline. Keep the existing
build, mutate and into-iter scenarios as controls, and alternate baseline/candidate execution
order over several rounds before judging small timing changes. There is no timing CI threshold.
