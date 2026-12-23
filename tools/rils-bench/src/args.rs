use std::path::PathBuf;

use clap::{Parser, ValueEnum};
use serde::Serialize;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum Scenario {
    #[value(name = "vm-empty-call")]
    EmptyCall,
    #[value(name = "vm-counter-loop")]
    CounterLoop,
    #[value(name = "vm-family-loop")]
    FamilyLoop,
    #[value(name = "vm-mixed-family-loop")]
    MixedFamilyLoop,
    #[value(name = "vm-integer-loop")]
    IntegerLoop,
    #[value(name = "vm-modular-loop")]
    ModularLoop,
    #[value(name = "vm-float-loop")]
    FloatLoop,
    #[value(name = "vm-float-dot")]
    FloatDot,
    #[value(name = "vm-fib-recursive")]
    FibRecursive,
    #[value(name = "vm-deep-recursion")]
    DeepRecursion,
    #[value(name = "vm-closure-capture")]
    ClosureCapture,
    #[value(name = "vm-hof-callback")]
    HofCallback,
    #[value(name = "vm-native-callback")]
    NativeCallback,
    #[value(name = "vm-hash-map-counts")]
    HashMapCounts,
    #[value(name = "vm-hash-map-strings")]
    HashMapStrings,
    #[value(name = "vm-btree-map-ints")]
    BTreeMapInts,
    #[value(name = "vm-btree-map-strings")]
    BTreeMapStrings,
    #[value(name = "vm-btree-set-ints")]
    BTreeSetInts,
    #[value(name = "vm-vec-deque")]
    VecDequeOps,
    #[value(name = "vm-binary-heap")]
    BinaryHeapOps,
    #[value(name = "vm-recursive-tree")]
    RecursiveTree,
    #[value(name = "vm-vec-push")]
    VecPush,
    #[value(name = "vm-record-vec-push")]
    RecordVecPush,
    #[value(name = "vm-record-borrows")]
    RecordBorrows,
    #[value(name = "vm-record-fields")]
    RecordFields,
    #[value(name = "vm-record-read")]
    VmRecordRead,
    #[value(name = "vm-record-write")]
    VmRecordWrite,
    #[value(name = "ast-record-read")]
    AstRecordRead,
    #[value(name = "ast-record-write")]
    AstRecordWrite,
    #[value(name = "ast-record-match")]
    AstRecordMatch,
    #[value(name = "vm-record-match")]
    VmRecordMatch,
    #[value(name = "ast-variant-match")]
    AstVariantMatch,
    #[value(name = "vm-variant-match")]
    VmVariantMatch,
    #[value(name = "vm-variant-match-stripped")]
    VmVariantMatchStripped,
    #[value(name = "vm-variant-tag")]
    VmVariantTag,
    #[value(name = "vm-variant-miss")]
    VmVariantMiss,
    #[value(name = "vm-variant-bind")]
    VmVariantBind,
    #[value(name = "vm-record-fields-stripped")]
    RecordFieldsStripped,
    #[value(name = "load-record-fields")]
    LoadRecordFields,
    #[value(name = "load-record-fields-stripped")]
    LoadRecordFieldsStripped,
    #[value(name = "compile-small")]
    CompileSmall,
    #[value(name = "compile-medium")]
    CompileMedium,
    #[value(name = "link-host")]
    LinkHost,
    #[value(name = "cold-start-probe")]
    ColdStartProbe,
    #[value(name = "vm-host-call-scalars")]
    HostCallScalars,
    #[value(name = "vm-host-call-strings")]
    HostCallStrings,
    #[value(name = "host-call-script-loop")]
    HostCallScriptLoop,
    #[value(name = "vm-instance-call-loop")]
    VmInstanceCallLoop,
    #[value(name = "vm-instance-handle-loop")]
    VmInstanceHandleLoop,
    #[value(name = "vm-typed-host-call-scalars")]
    TypedHostCallScalars,
    #[value(name = "vm-typed-host-call-strings")]
    TypedHostCallStrings,
    #[value(name = "vm-typed-fn-loop")]
    VmTypedFnLoop,
    #[value(name = "vm-native-number-returns")]
    NativeNumberReturns,
    #[value(name = "vm-native-len")]
    NativeLen,
    #[value(name = "load-native-len")]
    LoadNativeLen,
    #[value(name = "vm-native-string-returns")]
    NativeStringReturns,
    #[value(name = "vm-native-iterator-returns")]
    NativeIteratorReturns,
    #[value(name = "vm-string-split")]
    StringSplit,
    #[value(name = "vm-iterator-next")]
    IteratorNext,
    #[value(name = "ast-iterator-next")]
    InterpreterIteratorNext,
    #[value(name = "sequence-build")]
    SequenceBuild,
    #[value(name = "sequence-index")]
    SequenceIndex,
    #[value(name = "sequence-mutate")]
    SequenceMutate,
    #[value(name = "sequence-into-iter")]
    SequenceIntoIter,
    #[value(name = "sequence-empty-headers")]
    SequenceEmptyHeaders,
    #[value(name = "storage-projection-read")]
    StorageProjectionRead,
    #[value(name = "storage-projection-write")]
    StorageProjectionWrite,
}

#[derive(Serialize)]
pub(crate) struct ScenarioDescriptor {
    pub(crate) name: String,
    pub(crate) category: &'static str,
    pub(crate) default_work: usize,
}

impl Scenario {
    pub(crate) fn name(self) -> String {
        self.to_possible_value()
            .expect("all scenarios have CLI names")
            .get_name()
            .to_owned()
    }

    pub(crate) fn descriptor(self) -> ScenarioDescriptor {
        let (category, default_work) = match self {
            Self::EmptyCall
            | Self::CounterLoop
            | Self::FamilyLoop
            | Self::MixedFamilyLoop
            | Self::IntegerLoop
            | Self::ModularLoop => ("vm-scalar", 100_000),
            Self::FloatLoop | Self::FloatDot => ("vm-float", 50_000),
            Self::FibRecursive => ("vm-recursion", 20),
            Self::DeepRecursion => ("vm-recursion", 256),
            Self::ClosureCapture | Self::HofCallback | Self::NativeCallback => {
                ("vm-closures", 20_000)
            }
            Self::HashMapCounts
            | Self::HashMapStrings
            | Self::BTreeMapInts
            | Self::BTreeMapStrings
            | Self::BTreeSetInts
            | Self::VecDequeOps
            | Self::BinaryHeapOps
            | Self::VecPush
            | Self::RecordVecPush => ("vm-collections", 10_000),
            Self::RecursiveTree => ("vm-memory", 10),
            Self::RecordBorrows
            | Self::RecordFields
            | Self::RecordFieldsStripped
            | Self::VmRecordRead
            | Self::VmRecordWrite
            | Self::AstRecordRead
            | Self::AstRecordWrite
            | Self::AstRecordMatch
            | Self::VmRecordMatch
            | Self::AstVariantMatch
            | Self::VmVariantMatch
            | Self::VmVariantMatchStripped
            | Self::VmVariantTag
            | Self::VmVariantMiss
            | Self::VmVariantBind => ("vm-records", 50_000),
            Self::LoadRecordFields
            | Self::LoadRecordFieldsStripped
            | Self::LoadNativeLen
            | Self::CompileSmall
            | Self::CompileMedium
            | Self::LinkHost
            | Self::ColdStartProbe => ("lifecycle", 1),
            Self::HostCallScalars
            | Self::HostCallStrings
            | Self::HostCallScriptLoop
            | Self::VmInstanceCallLoop
            | Self::VmInstanceHandleLoop
            | Self::TypedHostCallScalars
            | Self::TypedHostCallStrings
            | Self::VmTypedFnLoop => ("host", 10_000),
            Self::NativeNumberReturns
            | Self::NativeLen
            | Self::NativeStringReturns
            | Self::NativeIteratorReturns
            | Self::StringSplit
            | Self::IteratorNext
            | Self::InterpreterIteratorNext => ("vm-native", 10_000),
            Self::SequenceBuild
            | Self::SequenceIndex
            | Self::SequenceMutate
            | Self::SequenceIntoIter
            | Self::SequenceEmptyHeaders
            | Self::StorageProjectionRead
            | Self::StorageProjectionWrite => ("storage", 50_000),
        };
        ScenarioDescriptor {
            name: self.name(),
            category,
            default_work,
        }
    }

    pub(crate) fn all_descriptors() -> Vec<ScenarioDescriptor> {
        Self::value_variants()
            .iter()
            .copied()
            .map(Self::descriptor)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum FloatType {
    F32,
    F64,
}

impl FloatType {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum IteratorSource {
    OwnedVec,
    BorrowedVec,
    BorrowedMap,
    BorrowedArray,
    Generator,
    Range,
    Script,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum IteratorCall {
    Next,
    For,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum SplitOperation {
    Create,
    ForCount,
    NextCount,
    ForLen,
    NextLen,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(crate) enum ProjectionStorage {
    Array,
    Sequence,
}

impl ProjectionStorage {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Array => "array",
            Self::Sequence => "sequence",
        }
    }
}

macro_rules! integer_types {
    ($(($variant:ident, $ty:ty, $native:ident)),*) => {
        #[derive(Clone, Copy, Debug, ValueEnum)]
        pub(crate) enum IntegerType { $($variant),* }

        impl IntegerType {
            pub(crate) fn name(self) -> &'static str {
                match self { $(Self::$variant => stringify!($ty)),* }
            }

            pub(crate) fn value(self, number: usize) -> Result<rils_runtime::Value, String> {
                match self {
                    $(Self::$variant => <$ty>::try_from(number).ok()
                        .map(|n| rils_runtime::value::$native(n).into())),*
                }.ok_or_else(|| format!("{number} does not fit in {}", self.name()))
            }
        }
    };
}
rils_stdlib::with_integer_primitives!(integer_types);

#[derive(Debug, Parser)]
#[command(
    name = "rils-bench",
    about = "Repeatable performance benchmarks for Rils"
)]
pub(crate) struct Args {
    /// Scenario to measure.
    #[arg(
        value_enum,
        required_unless_present_any = ["list_scenarios", "write_cold_start_image"]
    )]
    pub(crate) scenario: Option<Scenario>,

    /// Print the supported scenario catalog as JSON and exit.
    #[arg(long)]
    pub(crate) list_scenarios: bool,

    /// Compile the cold-start probe bytecode image to the given path and exit.
    #[arg(long)]
    pub(crate) write_cold_start_image: Option<PathBuf>,

    /// Precompiled .rilsbc image path used by cold-start-probe.
    #[arg(long)]
    pub(crate) image_file: Option<PathBuf>,

    /// Number of unmeasured warm-up executions.
    #[arg(long, default_value_t = 3)]
    pub(crate) warmups: usize,

    /// Number of measured executions.
    #[arg(long, default_value_t = 20)]
    pub(crate) iterations: usize,

    /// VM loop iterations or workload scale in each sample.
    #[arg(long, default_value_t = 100_000)]
    pub(crate) work: usize,

    /// Integer type used by counter and family loops.
    #[arg(long, value_enum, default_value_t = IntegerType::I64)]
    pub(crate) integer_type: IntegerType,

    /// Float type used by vm-float-loop and vm-float-dot.
    #[arg(long, value_enum, default_value_t = FloatType::F64)]
    pub(crate) float_type: FloatType,

    /// Aggregate used by storage-projection-read/write.
    #[arg(long, value_enum, default_value_t = ProjectionStorage::Sequence)]
    pub(crate) projection_storage: ProjectionStorage,

    /// Number of record fields below each aggregate element (0..=32).
    #[arg(long, default_value_t = 0)]
    pub(crate) projection_depth: usize,

    /// Source used by vm-iterator-next; every iterator yields eight items.
    #[arg(long, value_enum, default_value_t = IteratorSource::BorrowedVec)]
    pub(crate) iterator_source: IteratorSource,

    /// Explicit next calls or the for-loop iterator instruction.
    #[arg(long, value_enum, default_value_t = IteratorCall::Next)]
    pub(crate) iterator_call: IteratorCall,

    /// Work performed on each five-piece split in vm-string-split.
    #[arg(long, value_enum, default_value_t = SplitOperation::ForLen)]
    pub(crate) split_operation: SplitOperation,
}
