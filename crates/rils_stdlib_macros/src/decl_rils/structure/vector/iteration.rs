//! Iterator bridges selected by declared receiver and item shapes.
use super::*;

pub(super) fn supports(
    method: &ImplItemFn,
    parameters: &[syn::Ident],
    cursors: &cursor::Catalog,
) -> bool {
    let Some(receiver) = method.sig.receiver() else {
        return false;
    };
    if method.sig.inputs.len() != 1 || receiver.reference.is_none() {
        return false;
    }
    let receiver_mut = receiver.mutability.is_some();
    let Ok((output, _)) = signature::language_output(method) else {
        return false;
    };
    cursors
        .item_type(&output)
        .is_some_and(|item| borrowed_item(&item, parameters, receiver_mut) == Some(receiver_mut))
}

/// Validates that `ty` consists only of references to declared type parameters (and tuples thereof).
/// Returns `Some(has_mut)` when valid, or `None` if invalid (including any `&mut` when `!allow_mut`).
fn borrowed_item(ty: &Type, parameters: &[syn::Ident], allow_mut: bool) -> Option<bool> {
    match ty {
        Type::Reference(reference) => {
            let is_mut = reference.mutability.is_some();
            if is_mut && !allow_mut {
                return None;
            }
            signature::parameter(&reference.elem, parameters)?;
            Some(is_mut)
        }
        Type::Tuple(tuple) => {
            if tuple.elems.is_empty() {
                return None;
            }
            let mut has_mut = false;
            for elem in &tuple.elems {
                has_mut |= borrowed_item(elem, parameters, allow_mut)?;
            }
            Some(has_mut)
        }
        Type::Paren(ty) => borrowed_item(&ty.elem, parameters, allow_mut),
        Type::Group(ty) => borrowed_item(&ty.elem, parameters, allow_mut),
        _ => None,
    }
}

pub(super) fn owned(
    method: &ImplItemFn,
    implementation: Option<&ItemImpl>,
    parameters: &[syn::Ident],
    cursors: &cursor::Catalog,
) -> bool {
    if method.sig.inputs.len() != 1 || !method.sig.receiver().is_some_and(|r| r.reference.is_none())
    {
        return false;
    }
    let Some(implementation) = implementation else {
        return false;
    };
    if !implementation.trait_.as_ref().is_some_and(|(_, path, _)| {
        path.segments
            .last()
            .is_some_and(|segment| segment.ident == "IntoIterator")
    }) {
        return false;
    }
    let ReturnType::Type(_, output) = &method.sig.output else {
        return false;
    };
    let Ok(output) = normalize_trait_type(output, implementation) else {
        return false;
    };
    cursors
        .item_type(&output)
        .is_some_and(|item| owned_item(&item, parameters))
}

fn owned_item(ty: &Type, parameters: &[syn::Ident]) -> bool {
    signature::parameter(ty, parameters).is_some()
        || match ty {
            Type::Tuple(tuple) => {
                !tuple.elems.is_empty() && tuple.elems.iter().all(|ty| owned_item(ty, parameters))
            }
            Type::Paren(ty) => owned_item(&ty.elem, parameters),
            Type::Group(ty) => owned_item(&ty.elem, parameters),
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn borrowed_iteration_checks_every_declared_reference_parameter() {
        let parameters = [syn::parse_quote!(K), syn::parse_quote!(V)];
        for method in [
            syn::parse_quote!(
                #[rils_return(Traversal<&K>)]
                fn walk(&self) -> S::IterOutput<'_> {
                    todo!()
                }
            ),
            syn::parse_quote!(
                #[rils_return(Traversal<(&V, (&K, &V))>)]
                fn walk(&self) -> S::IterOutput<'_> {
                    todo!()
                }
            ),
            syn::parse_quote!(
                #[rils_return(Entries<&K, &V>)]
                fn walk(&self) -> S::IterOutput<'_> {
                    todo!()
                }
            ),
            syn::parse_quote!(
                #[rils_return(Traversal<&mut K>)]
                fn walk_mut(&mut self) -> S::IterMutOutput<'_> {
                    todo!()
                }
            ),
            syn::parse_quote!(
                #[rils_return(Traversal<(&K, &mut V)>)]
                fn walk_entries_mut(&mut self) -> S::IterMutOutput<'_> {
                    todo!()
                }
            ),
        ] {
            assert!(supports(&method, &parameters, &cursor::fixture_catalog()));
        }
        for method in [
            syn::parse_quote!(
                #[rils_return(Traversal<K>)]
                fn iter(&self) -> S::IterOutput<'_> {
                    todo!()
                }
            ),
            syn::parse_quote!(
                #[rils_return(Traversal<&Other>)]
                fn iter(&self) -> S::IterOutput<'_> {
                    todo!()
                }
            ),
            syn::parse_quote!(
                #[rils_return(Traversal<(&K, &mut V)>)]
                fn iter(&self) -> S::IterOutput<'_> {
                    todo!()
                }
            ),
            syn::parse_quote!(
                #[rils_return(Traversal<&K>)]
                fn iter(self) -> S::IterOutput<'static> {
                    todo!()
                }
            ),
            syn::parse_quote!(
                #[rils_return(Traversal<&K>)]
                fn iter(&mut self) -> S::IterOutput<'_> {
                    todo!()
                }
            ),
        ] {
            assert!(!supports(&method, &parameters, &cursor::fixture_catalog()));
        }
    }
}
