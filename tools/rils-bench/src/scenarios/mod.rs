mod headers;
mod interpreter;
mod iterator;
mod native_returns;
mod projection;
mod records;
mod sequence;
mod vm;
pub(crate) use sequence::StorageMetrics;

use crate::args::{IntegerType, IteratorCall, IteratorSource, ProjectionStorage, Scenario};

pub(crate) struct Benchmark {
    pub(crate) name: &'static str,
    pub(crate) case: String,
    pub(crate) integer_type: Option<&'static str>,
    pub(crate) image_bytes: Option<usize>,
    pub(crate) storage: Option<StorageMetrics>,
    run: Box<dyn Fn() -> Result<(), String>>,
}

impl Benchmark {
    pub(crate) fn run(&self) -> Result<(), String> {
        (self.run)()
    }
}

pub(crate) fn build(
    scenario: Scenario,
    work: usize,
    integer_type: IntegerType,
    projection_storage: ProjectionStorage,
    projection_depth: usize,
    iterator_source: IteratorSource,
    iterator_call: IteratorCall,
) -> Result<Benchmark, String> {
    match scenario {
        Scenario::EmptyCall => vm::empty_call(work),
        Scenario::HashMapCounts => vm::hash_map_counts(work),
        Scenario::VecPush => vm::vec_push(work, "push_integers", "vm-vec-push"),
        Scenario::RecordVecPush => vm::vec_push(work, "push_records", "vm-record-vec-push"),
        Scenario::RecordBorrows => vm::benchmark_image(
            "record_borrows.rils",
            work,
            "vm-record-borrows",
            true,
            false,
        ),
        Scenario::CounterLoop => vm::counter_loop(work, integer_type),
        Scenario::FamilyLoop => vm::family_loop(work, integer_type, false),
        Scenario::MixedFamilyLoop => vm::family_loop(work, integer_type, true),
        Scenario::IntegerLoop => vm::integer_loop(work),
        Scenario::RecordFields => vm::benchmark_image(
            "vm_record_fields.rils",
            work,
            "vm-record-fields",
            false,
            false,
        ),
        Scenario::VmRecordRead => records::benchmark(work, records::Access::Read, false),
        Scenario::VmRecordWrite => records::benchmark(work, records::Access::Write, false),
        Scenario::AstRecordRead => records::benchmark(work, records::Access::Read, true),
        Scenario::AstRecordWrite => records::benchmark(work, records::Access::Write, true),
        Scenario::AstRecordMatch => records::benchmark(work, records::Access::Match, true),
        Scenario::VmRecordMatch => records::benchmark(work, records::Access::Match, false),
        Scenario::AstVariantMatch => {
            let count = i32::try_from(work).map_err(|_| "work exceeds i32")?;
            interpreter::benchmark("ast-variant-match", "variant_match.rils", count, count)
        }
        Scenario::VmVariantMatch => {
            vm::benchmark_image("variant_match.rils", work, "vm-variant-match", false, false)
        }
        Scenario::VmVariantMatchStripped => vm::benchmark_image(
            "variant_match.rils",
            work,
            "vm-variant-match-stripped",
            true,
            false,
        ),
        Scenario::VmVariantTag => vm::variant_probe(work, "tag", "vm-variant-tag"),
        Scenario::VmVariantMiss => vm::variant_probe(work, "miss", "vm-variant-miss"),
        Scenario::VmVariantBind => vm::variant_probe(work, "bind", "vm-variant-bind"),
        Scenario::RecordFieldsStripped => vm::benchmark_image(
            "vm_record_fields.rils",
            work,
            "vm-record-fields-stripped",
            true,
            false,
        ),
        Scenario::LoadRecordFields => vm::benchmark_image(
            "vm_record_fields.rils",
            work,
            "load-record-fields",
            false,
            true,
        ),
        Scenario::LoadRecordFieldsStripped => vm::benchmark_image(
            "vm_record_fields.rils",
            work,
            "load-record-fields-stripped",
            true,
            true,
        ),
        Scenario::ModularLoop => vm::modular_loop(work),
        Scenario::NativeLen => {
            vm::benchmark_image("native_len.rils", work, "vm-native-len", false, false)
        }
        Scenario::LoadNativeLen => {
            vm::benchmark_image("native_len.rils", work, "load-native-len", false, true)
        }
        Scenario::NativeNumberReturns => {
            native_returns::benchmark(work, native_returns::Case::Number)
        }
        Scenario::NativeStringReturns => {
            native_returns::benchmark(work, native_returns::Case::String)
        }
        Scenario::NativeIteratorReturns => {
            native_returns::benchmark(work, native_returns::Case::Iterator)
        }
        Scenario::IteratorNext => iterator::benchmark(work, iterator_source, iterator_call),
        Scenario::InterpreterIteratorNext => {
            iterator::interpreter_benchmark(work, iterator_source, iterator_call)
        }
        Scenario::SequenceBuild => sequence::benchmark(work, sequence::Operation::Build),
        Scenario::SequenceIndex => sequence::benchmark(work, sequence::Operation::Index),
        Scenario::SequenceMutate => sequence::benchmark(work, sequence::Operation::Mutate),
        Scenario::SequenceIntoIter => sequence::benchmark(work, sequence::Operation::IntoIter),
        Scenario::SequenceEmptyHeaders => headers::benchmark(work),
        Scenario::StorageProjectionRead => {
            projection::benchmark(work, projection_depth, projection_storage, false)
        }
        Scenario::StorageProjectionWrite => {
            projection::benchmark(work, projection_depth, projection_storage, true)
        }
    }
}
