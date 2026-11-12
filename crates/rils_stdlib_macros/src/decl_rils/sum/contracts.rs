//! Rust carrier capabilities must not impersonate language generic trait bounds.
use syn::{
    Generics, ImplItemFn, ItemEnum, ItemImpl, Type, TypeParamBound, WherePredicate, fold::Fold,
};

pub(in crate::decl_rils) fn validate(
    item: &ItemEnum,
    implementation: &ItemImpl,
    method: &ImplItemFn,
) -> syn::Result<()> {
    let parameters = item
        .generics
        .type_params()
        .chain(method.sig.generics.type_params())
        .map(|parameter| parameter.ident.to_string())
        .collect::<Vec<_>>();
    let error_display = panic_formatting_only(method);
    for generics in [
        &item.generics,
        &implementation.generics,
        &method.sig.generics,
    ] {
        validate_generics(generics, &parameters, error_display)?;
    }
    Ok(())
}

fn validate_generics(
    generics: &Generics,
    names: &[String],
    error_display: bool,
) -> syn::Result<()> {
    for parameter in generics.type_params() {
        for bound in &parameter.bounds {
            validate_bound(bound, error_display)?;
        }
    }
    if let Some(clause) = &generics.where_clause {
        for predicate in &clause.predicates {
            if let WherePredicate::Type(predicate) = predicate
                && has_parameter(&predicate.bounded_ty, names)
            {
                for bound in &predicate.bounds {
                    validate_bound(bound, error_display)?;
                }
            }
        }
    }
    Ok(())
}

fn validate_bound(bound: &TypeParamBound, error_display: bool) -> syn::Result<()> {
    if error_display && let TypeParamBound::Trait(bound) = bound {
        let path = bound
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect::<Vec<_>>();
        if matches!(path.as_slice(), [root, module, name] if (root == "std" || root == "core") && module == "fmt" && name == "Display")
            && matches!(bound.modifier, syn::TraitBoundModifier::None)
            && bound.lifetimes.is_none()
        {
            return Ok(());
        }
    }
    Err(syn::Error::new_spanned(
        bound,
        "generic enum native methods require a dynamic trait bridge for this bound; carrier Rust traits do not implement language trait semantics",
    ))
}

fn has_parameter(ty: &Type, names: &[String]) -> bool {
    struct Find<'a>(&'a [String], bool);
    impl Fold for Find<'_> {
        fn fold_type(&mut self, ty: Type) -> Type {
            if matches!(&ty, Type::Path(path) if path.path.is_ident("Self") || self.0.iter().any(|name| path.path.is_ident(name)))
            {
                self.1 = true;
            }
            syn::fold::fold_type(self, ty)
        }
    }
    let mut find = Find(names, false);
    find.fold_type(ty.clone());
    find.1
}

fn panic_formatting_only(method: &ImplItemFn) -> bool {
    // Formatting inside an explicitly converted panic keeps its established
    // error-message semantics. Calls/macros outside it need a trait-aware bridge.
    struct Inspect {
        panic: bool,
        other: bool,
    }
    impl Fold for Inspect {
        fn fold_expr(&mut self, expression: syn::Expr) -> syn::Expr {
            if let syn::Expr::Macro(expression) = &expression
                && expression.mac.path.is_ident("panic")
            {
                self.panic = true;
                return syn::Expr::Macro(expression.clone());
            }
            if matches!(
                expression,
                syn::Expr::Call(_)
                    | syn::Expr::MethodCall(_)
                    | syn::Expr::Macro(_)
                    | syn::Expr::Closure(_)
                    | syn::Expr::Async(_)
            ) {
                self.other = true;
            }
            syn::fold::fold_expr(self, expression)
        }
        fn fold_stmt(&mut self, statement: syn::Stmt) -> syn::Stmt {
            if let syn::Stmt::Macro(statement) = &statement
                && statement.mac.path.is_ident("panic")
            {
                self.panic = true;
                return syn::Stmt::Macro(statement.clone());
            }
            if matches!(statement, syn::Stmt::Macro(_) | syn::Stmt::Item(_)) {
                self.other = true;
            }
            syn::fold::fold_stmt(self, statement)
        }
    }
    let mut inspect = Inspect {
        panic: false,
        other: false,
    };
    inspect.fold_block(method.block.clone());
    inspect.panic && !inspect.other
}

#[cfg(test)]
#[path = "../../../tests/unit/enum_bound_contracts.rs"]
mod tests;
