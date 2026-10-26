//! Recursive result conversion preserves the instantiated language type.

use super::*;

pub(super) fn scalar_leaf(ty: &Type, parameters: &[syn::Ident]) -> bool {
    if is_parameter(ty, parameters) {
        return false;
    }
    if let Type::Path(path) = ty
        && let Some(segment) = path.path.segments.last()
        && segment.ident == "Option"
        && let PathArguments::AngleBracketed(arguments) = &segment.arguments
        && let Some(GenericArgument::Type(inner)) = arguments.args.first()
    {
        return scalar_leaf(inner, parameters);
    }
    is_scalar(ty)
}

pub(super) fn tokens(
    ty: &Type,
    parameters: &[syn::Ident],
    value: Tokens,
    expected: Tokens,
) -> syn::Result<Tokens> {
    if is_parameter(ty, parameters) {
        return Ok(quote!(call.dynamic(#value, #expected)));
    }
    if let Type::Path(path) = ty {
        let segment = path.path.segments.last().expect("type path");
        if segment.ident == "Option" {
            let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
                return Err(Error::new_spanned(
                    ty,
                    "Option result requires one type argument",
                ));
            };
            let type_arguments = arguments.args.iter().collect::<Vec<_>>();
            let [GenericArgument::Type(inner)] = type_arguments.as_slice() else {
                return Err(Error::new_spanned(
                    ty,
                    "Option result requires one type argument",
                ));
            };
            let child = tokens(inner, parameters, quote!(value), quote!(inner_type))?;
            return Ok(quote! {{
                let expected = #expected;
                let crate::Type::Option(inner_type) = expected else {
                    return Err("opaque result does not match its declared Option type".into());
                };
                let child = match #value {
                    rils_stdlib::stdlib::option::Option::Some(value) => Some(#child?),
                    rils_stdlib::stdlib::option::Option::None => None,
                };
                call.option(expected, child)
            }});
        }
        if path.path.is_ident("Self")
            || matches!(segment.arguments, PathArguments::AngleBracketed(_))
        {
            return Ok(quote!(call.opaque(#value, #expected)));
        }
    }
    if is_scalar(ty) {
        return Ok(quote!(call.scalar(#value, #expected)));
    }
    Err(Error::new_spanned(
        ty,
        "opaque result must be an owned type parameter, native value, mapped wrapper or Option",
    ))
}
