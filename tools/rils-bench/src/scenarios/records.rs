use super::{Benchmark, interpreter, vm};
use rils_runtime::value::native_i32;

pub(super) enum Access {
    Read,
    Write,
    Match,
}

pub(super) fn benchmark(work: usize, access: Access, interpret: bool) -> Result<Benchmark, String> {
    let count = i32::try_from(work).map_err(|_| "work exceeds i32")?;
    let (case, ast_name, vm_name, expected) = match access {
        Access::Match => (
            "record_match.rils",
            "ast-record-match",
            "vm-record-match",
            count,
        ),
        Access::Read => (
            "record_read.rils",
            "ast-record-read",
            "vm-record-read",
            count,
        ),
        Access::Write => (
            "record_write.rils",
            "ast-record-write",
            "vm-record-write",
            i32::from(count > 0),
        ),
    };
    if interpret {
        return interpreter::benchmark(ast_name, case, count, expected);
    }
    vm::benchmark_case(
        case,
        "run",
        work,
        native_i32(count).into(),
        native_i32(expected).into(),
        vm_name,
        Some("i32"),
    )
}
