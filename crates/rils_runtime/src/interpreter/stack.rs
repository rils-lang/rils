//! Guard statement execution, expression evaluation, and script calls before entering large frames.

const RED_ZONE: usize = 512 * 1024;
const SEGMENT: usize = 4 * 1024 * 1024;

pub(super) fn grow<R>(evaluate: impl FnOnce() -> R) -> R {
    stacker::maybe_grow(RED_ZONE, SEGMENT, evaluate)
}
