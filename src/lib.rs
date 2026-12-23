//! Public facade for the Rils toolchain.

pub use rils_bytecode::{
    BYTECODE_FORMAT_VERSION, BYTECODE_HOST_ABI_VERSION, BYTECODE_LANGUAGE_VERSION, BytecodeError,
    BytecodeFormatError, BytecodeHost, BytecodeImport, BytecodeModule, CompileError, FromRilsRef,
    FromRilsSlot, FunctionHandle, IncrementalBuildOutput, IncrementalBuildStats,
    IncrementalCacheStatus, IncrementalCompiler, IncrementalLibraryOutput, IntoRilsSlot, LayoutId,
    LibraryFormatError, LinkedBytecode, MAX_TYPED_ARGS, PruneMode, PruneOptions, PruneStats,
    RawCursorVTable, RawHostFn, RawLayoutView, RawNativeError, RawNativeFn, RawSlot, RawVmContext,
    RefArg, RefStr, RilsArgs, RilsHostArgs, RilsLibrary, RilsType, TypedFallibleHostHandler,
    TypedFn, TypedHostHandler, VmInstance, compile, compile_file, compile_file_cached,
    compile_file_with_host, compile_library, compile_library_cached, compile_with_host,
};
#[cfg(feature = "derive")]
pub use rils_host_macros::{FromRilsRef, FromRilsSlot, IntoRilsSlot, RilsType};
pub use rils_runtime::*;

#[cfg(test)]
mod tests;
