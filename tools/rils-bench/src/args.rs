use clap::{Parser, ValueEnum};

#[derive(Clone, Debug, ValueEnum)]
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
    #[value(name = "vm-hash-map-counts")]
    HashMapCounts,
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
    #[arg(value_enum)]
    pub(crate) scenario: Scenario,

    /// Number of unmeasured warm-up executions.
    #[arg(long, default_value_t = 3)]
    pub(crate) warmups: usize,

    /// Number of measured executions.
    #[arg(long, default_value_t = 20)]
    pub(crate) iterations: usize,

    /// VM loop iterations or native sequence elements in each sample.
    #[arg(long, default_value_t = 100_000)]
    pub(crate) work: usize,

    /// Integer type used by counter and family loops.
    #[arg(long, value_enum, default_value_t = IntegerType::I64)]
    pub(crate) integer_type: IntegerType,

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
