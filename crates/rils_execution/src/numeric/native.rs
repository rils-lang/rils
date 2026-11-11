//! Declaration-generated numeric calls and their shared conversion protocol.
pub(super) mod integer {
    use rils_stdlib_macros::decl_rils_native;
    rils_stdlib::integer_definition!(decl_rils_native);
}

pub(super) mod float {
    use rils_stdlib_macros::decl_rils_native;
    rils_stdlib::float_definition!(decl_rils_native);
}
