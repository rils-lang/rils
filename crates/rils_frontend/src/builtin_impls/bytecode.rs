//! Ordinary generic function bodies for declaration-selected implementation calls.
use super::*;

pub fn append_bytecode_builtin_impls(program: &mut Program, owner_source: crate::SourceId) {
    for declaration in rils_builtins::BUILTIN_IMPLS {
        if builtin_impls().iter().find(|implementation| implementation.id == declaration.id).is_some_and(|implementation| {
            implementation.methods.iter().all(|method| {
                let function = builtin_impl_function_name(implementation.id, &method.name);
                program.statements.iter().any(|statement| matches!(statement, Stmt::Function { name, .. } if *name == function))
            })
        }) { continue; }
        let source = crate::trait_defaults::generated_source_id(
            "stdlib-impl",
            declaration.id,
            owner_source,
            &mut program.generated_sources,
        );
        let implementation = parse_impl(
            declaration.id,
            declaration.module,
            declaration.source,
            declaration.method_docs,
            source,
        );
        let bindings = HashMap::from([(String::from("Self"), implementation.target.clone())]);
        for declared_method in &implementation.methods {
            let function_name =
                builtin_impl_function_name(implementation.id, &declared_method.name);
            if program.statements.iter().any(|statement| matches!(statement, Stmt::Function { name, .. } if *name == function_name)) { continue; }
            let method = specialize_method(
                &implementation,
                &implementation.target,
                &declared_method.name,
                &bindings,
            )
            .expect("declared method");
            let mut generic_parameters = implementation.generic_parameters.clone();
            generic_parameters.extend(method.generic_parameters);
            program.statements.push(Stmt::Function {
                visibility: crate::ast::Visibility::Private,
                attributes: Vec::new(),
                name: function_name,
                name_span: method.name_span,
                generic_parameters,
                parameters: method.parameters,
                return_type: method.return_type,
                body: method.body,
                span: method.span,
            });
        }
    }
}
