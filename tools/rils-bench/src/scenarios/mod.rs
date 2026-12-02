use std::{collections::BTreeMap, path::Path};

mod closures;
mod collections;
mod float;
mod headers;
mod host;
mod interpreter;
mod iterator;
mod lifecycle;
mod native_returns;
mod projection;
mod records;
mod recursion;
mod sequence;
mod tree;
mod vm;
pub(crate) use sequence::StorageMetrics;

use crate::args::{Args, Scenario};

type PhaseRunner = Box<dyn Fn() -> Result<BTreeMap<String, u128>, String>>;

pub(crate) struct Benchmark {
    pub(crate) name: &'static str,
    pub(crate) case: String,
    pub(crate) integer_type: Option<&'static str>,
    pub(crate) float_type: Option<&'static str>,
    pub(crate) image_bytes: Option<usize>,
    pub(crate) storage: Option<StorageMetrics>,
    pub(crate) phase_runner: Option<PhaseRunner>,
    run: Box<dyn Fn() -> Result<(), String>>,
}

impl Benchmark {
    #[cfg(test)]
    pub(crate) fn run(&self) -> Result<(), String> {
        self.run_sample().map(|_| ())
    }

    pub(crate) fn run_sample(&self) -> Result<Option<BTreeMap<String, u128>>, String> {
        if let Some(phase_runner) = &self.phase_runner {
            return phase_runner().map(Some);
        }
        (self.run)().map(|()| None)
    }
}

pub(crate) fn write_cold_start_image(path: &Path) -> Result<usize, String> {
    lifecycle::write_cold_start_image(path)
}

pub(crate) fn build(args: &Args) -> Result<Benchmark, String> {
    let scenario = args
        .scenario
        .ok_or_else(|| "a benchmark scenario is required".to_owned())?;
    let work = args.work;
    match scenario {
        Scenario::EmptyCall => vm::empty_call(work),
        Scenario::HashMapCounts => vm::hash_map_counts(work),
        Scenario::HashMapStrings => collections::benchmark(work, collections::Case::HashMapStrings),
        Scenario::BTreeMapInts => collections::benchmark(work, collections::Case::BTreeMapInts),
        Scenario::BTreeMapStrings => {
            collections::benchmark(work, collections::Case::BTreeMapStrings)
        }
        Scenario::BTreeSetInts => collections::benchmark(work, collections::Case::BTreeSetInts),
        Scenario::VecDequeOps => collections::benchmark(work, collections::Case::VecDequeOps),
        Scenario::BinaryHeapOps => collections::benchmark(work, collections::Case::BinaryHeapOps),
        Scenario::RecursiveTree => tree::benchmark(work),
        Scenario::VecPush => vm::vec_push(work, "push_integers", "vm-vec-push"),
        Scenario::RecordVecPush => vm::vec_push(work, "push_records", "vm-record-vec-push"),
        Scenario::RecordBorrows => vm::benchmark_image(
            "record_borrows.rils",
            work,
            "vm-record-borrows",
            true,
            false,
        ),
        Scenario::CounterLoop => vm::counter_loop(work, args.integer_type),
        Scenario::FamilyLoop => vm::family_loop(work, args.integer_type, false),
        Scenario::MixedFamilyLoop => vm::family_loop(work, args.integer_type, true),
        Scenario::IntegerLoop => vm::integer_loop(work),
        Scenario::FloatLoop => float::benchmark(work, args.float_type, float::Operation::Loop),
        Scenario::FloatDot => float::benchmark(work, args.float_type, float::Operation::Dot),
        Scenario::FibRecursive => recursion::fib_recursive(work),
        Scenario::DeepRecursion => recursion::deep_recursion(work),
        Scenario::ClosureCapture => closures::benchmark(work, closures::Case::ClosureCapture),
        Scenario::HofCallback => closures::benchmark(work, closures::Case::HofCallback),
        Scenario::NativeCallback => closures::benchmark(work, closures::Case::NativeCallback),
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
        Scenario::CompileSmall => lifecycle::compile_benchmark(work, lifecycle::CompileCase::Small),
        Scenario::CompileMedium => {
            lifecycle::compile_benchmark(work, lifecycle::CompileCase::Medium)
        }
        Scenario::LinkHost => lifecycle::link_host(work),
        Scenario::ColdStartProbe => lifecycle::cold_start_probe(work, args.image_file.as_deref()),
        Scenario::HostCallScalars => host::benchmark(work, host::Case::Scalars),
        Scenario::HostCallStrings => host::benchmark(work, host::Case::Strings),
        Scenario::HostCallScriptLoop => host::benchmark(work, host::Case::HostCallsScript),
        Scenario::VmInstanceCallLoop => host::benchmark(work, host::Case::VmInstanceCallLoop),
        Scenario::VmInstanceHandleLoop => host::benchmark(work, host::Case::VmInstanceHandleLoop),
        Scenario::TypedHostCallScalars => host::benchmark(work, host::Case::TypedScalars),
        Scenario::TypedHostCallStrings => host::benchmark(work, host::Case::TypedStrings),
        Scenario::VmTypedFnLoop => host::benchmark(work, host::Case::VmTypedFnLoop),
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
        Scenario::StringSplit => iterator::string_split(work, args.split_operation),
        Scenario::IteratorNext => {
            iterator::benchmark(work, args.iterator_source, args.iterator_call)
        }
        Scenario::InterpreterIteratorNext => {
            iterator::interpreter_benchmark(work, args.iterator_source, args.iterator_call)
        }
        Scenario::SequenceBuild => sequence::benchmark(work, sequence::Operation::Build),
        Scenario::SequenceIndex => sequence::benchmark(work, sequence::Operation::Index),
        Scenario::SequenceMutate => sequence::benchmark(work, sequence::Operation::Mutate),
        Scenario::SequenceIntoIter => sequence::benchmark(work, sequence::Operation::IntoIter),
        Scenario::SequenceEmptyHeaders => headers::benchmark(work),
        Scenario::StorageProjectionRead => {
            projection::benchmark(work, args.projection_depth, args.projection_storage, false)
        }
        Scenario::StorageProjectionWrite => {
            projection::benchmark(work, args.projection_depth, args.projection_storage, true)
        }
    }
}
