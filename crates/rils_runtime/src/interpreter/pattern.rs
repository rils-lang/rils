use super::*;

mod native_enum;
mod native_record;
mod native_sum;

pub(super) fn pattern_matches(
    pattern: &Pattern,
    value: &Value,
    bindings: &mut Vec<(String, Value)>,
    environment: &EnvironmentRef,
) -> bool {
    if matches!(pattern, Pattern::Wildcard { .. }) {
        return true;
    }
    if let Some(matches) = native_sum::matches(pattern, value, bindings, environment, false) {
        return matches;
    }
    if let Pattern::Binding { name, span } = pattern
        && let Some(constructor) =
            variant_constructor(std::slice::from_ref(name), environment, *span)
    {
        return rils_execution::value::native_instance::enum_variant(value)
            .ok()
            .flatten()
            .is_some_and(|variant| {
                Rc::ptr_eq(&constructor.type_definition, &variant.definition)
                    && constructor.variant == variant.name()
                    && matches!(variant.declaration(), EnumVariant::Unit { .. })
            });
    }
    if let Some(matches) = native_record::matches(pattern, value, bindings, environment, false) {
        return matches;
    }
    if let Some(matches) = native_enum::matches(pattern, value, bindings, environment, false) {
        return matches;
    }
    match pattern {
        Pattern::Wildcard { .. } => true,
        Pattern::Binding { name, .. } => {
            bindings.push((name.clone(), value.clone()));
            true
        }
        Pattern::Literal { value: literal, .. } => {
            rils_frontend::constant_data::Scalar::from_literal(literal).is_some_and(|scalar| {
                let literal = rils_execution::constant_data::scalar_value(&scalar);
                crate::value::equality::literal_matches(&literal, value).unwrap_or(false)
            })
        }
        Pattern::TupleVariant { .. } | Pattern::Record { .. } | Pattern::Path { .. } => false,
    }
}

fn struct_type_matches(
    type_path: &[String],
    actual: &Rc<StructType>,
    environment: &EnvironmentRef,
) -> bool {
    matches!(
        execution::resolve_visible_declaration(type_path, environment, Span::default()),
        Ok(crate::value::Declaration::StructType(expected)) if Rc::ptr_eq(&expected, actual)
    )
}

fn variant_constructor(
    path: &[String],
    environment: &EnvironmentRef,
    span: Span,
) -> Option<Rc<VariantConstructor>> {
    if let Ok(binding) = execution::resolve_visible_path(path, environment, span) {
        return match binding {
            crate::value::Binding::Value(value) => value.as_callable::<VariantConstructor>(),
            _ => None,
        };
    }
    let canonical = environment.borrow().resolved_variant_path(path)?;
    let (variant, owner) = canonical.split_last()?;
    let crate::value::Declaration::EnumType(definition) = environment
        .borrow()
        .canonical_declaration(&owner.join("::"))?
    else {
        return None;
    };
    Some(Rc::new(VariantConstructor {
        type_definition: definition,
        variant: variant.clone(),
        environment: environment.clone(),
    }))
}

pub(super) fn statement_span(statement: &Stmt) -> Span {
    match statement {
        Stmt::Module { span, .. }
        | Stmt::Use { span, .. }
        | Stmt::Let { span, .. }
        | Stmt::Function { span, .. }
        | Stmt::Struct { span, .. }
        | Stmt::Enum { span, .. }
        | Stmt::TypeAlias { span, .. }
        | Stmt::Impl { span, .. }
        | Stmt::Trait { span, .. }
        | Stmt::While { span, .. }
        | Stmt::Loop { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Break { span, .. }
        | Stmt::Continue { span, .. } => *span,
        Stmt::Expr { expression, .. } => expression.span(),
    }
}
