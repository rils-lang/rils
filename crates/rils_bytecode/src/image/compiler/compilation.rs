use super::encoder::encode;
use super::*;

pub fn compile(source: &str) -> Result<BytecodeModule, CompileError> {
    encode(rils_compiler::compile(source)?)
}

pub fn compile_with_host(
    source: &str,
    host: &HostContract,
) -> Result<BytecodeModule, CompileError> {
    validate_contract_abi(host)?;
    encode(rils_compiler::compile_with_host(source, host)?)
}

#[cfg(test)]
pub(crate) fn compile_program_with_host_and_sources(
    program: &crate::ast::Program,
    host: &HostContract,
    sources: Vec<SourceFile>,
) -> Result<BytecodeModule, CompileError> {
    validate_contract_abi(host)?;
    encode(rils_compiler::compile_program_with_host_and_sources(
        program, host, sources,
    )?)
}

pub(crate) fn compile_program_with_host_and_session_incremental(
    host: &HostContract,
    session: &mut rils_frontend::CompilationSession,
    project: rils_frontend::ProjectId,
    unit_cache: Option<&mut rils_compiler::FunctionUnitCache>,
) -> Result<(BytecodeModule, rils_compiler::IncrementalLoweringStats), CompileError> {
    validate_contract_abi(host)?;
    let (mir, stats) = rils_compiler::compile_program_with_host_and_session_incremental(
        host, session, project, unit_cache,
    )?;
    Ok((encode(mir)?, stats))
}

fn validate_contract_abi(host: &HostContract) -> Result<(), CompileError> {
    if host.host_abi_version() != BYTECODE_HOST_ABI_VERSION {
        return Err(CompileError::new(
            format!(
                "host contract ABI {} is incompatible with bytecode host ABI {}",
                host.host_abi_version(),
                BYTECODE_HOST_ABI_VERSION
            ),
            Span::default(),
        ));
    }
    Ok(())
}
