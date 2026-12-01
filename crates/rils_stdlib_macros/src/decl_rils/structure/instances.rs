//! Finite native instance declarations; no owner or method names select behavior.
use super::*;
use proc_macro2::TokenStream as Tokens;
use syn::{
    Ident, Token,
    parse::{Parse, ParseStream},
    punctuated::Punctuated,
};

mod calls;
pub(super) use calls::tokens as call_tokens;

struct Mapping {
    kind: Ident,
    wrapper: Path,
}
impl Parse for Mapping {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let kind = input.parse()?;
        input.parse::<Token![,]>()?;
        Ok(Self {
            kind,
            wrapper: input.parse()?,
        })
    }
}

pub(crate) struct Specification {
    pub wrapper: Path,
    pub parameter: Ident,
    pub arguments: Vec<Type>,
}

pub(crate) fn specification(item: &ItemStruct) -> syn::Result<Option<Specification>> {
    let mappings = item
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("rils_native"))
        .collect::<Vec<_>>();
    let selections = item
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("rils_instances"))
        .collect::<Vec<_>>();
    let mapping = mappings
        .first()
        .map(|a| a.parse_args::<Mapping>())
        .transpose()?;
    let Some(mapping) = mapping.filter(|m| m.kind == "instantiated") else {
        if !selections.is_empty() {
            return Err(Error::new_spanned(
                item,
                "struct instance selection requires an instantiated native mapping",
            ));
        }
        return Ok(None);
    };
    if mappings.len() != 1 || selections.len() != 1 {
        return Err(Error::new_spanned(
            item,
            "instantiated mapping requires exactly one native mapping and instance list",
        ));
    }
    if !item.attrs.iter().any(|a| a.path().is_ident("rils_struct"))
        || storage::parameter(item)?.is_some()
    {
        return Err(Error::new_spanned(
            item,
            "instantiated mapping requires a Rils struct without a storage backend",
        ));
    }
    let parameters = item.generics.type_params().collect::<Vec<_>>();
    if parameters.len() != 1
        || item.generics.params.len() != 1
        || item.generics.where_clause.is_some()
    {
        return Err(Error::new_spanned(
            &item.generics,
            "finite instance mapping currently requires one type parameter",
        ));
    }
    if mapping
        .wrapper
        .segments
        .iter()
        .any(|s| !matches!(s.arguments, PathArguments::None))
    {
        return Err(Error::new_spanned(
            &mapping.wrapper,
            "instance wrapper path must omit generic arguments",
        ));
    }
    if item
        .fields
        .iter()
        .any(|f| matches!(f.vis, syn::Visibility::Public(_)))
    {
        return Err(Error::new_spanned(
            item,
            "native instances cannot expose Rust fields",
        ));
    }
    let arguments = selections[0]
        .parse_args_with(Punctuated::<Type, Token![,]>::parse_terminated)?
        .into_iter()
        .collect::<Vec<_>>();
    if arguments.is_empty() {
        return Err(Error::new_spanned(
            selections[0],
            "instance list cannot be empty",
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for argument in &arguments {
        let name = argument.to_token_stream().to_string();
        // Exact primitive witnesses keep the initial finite mapping independent of recursive layouts.
        if !is_scalar(argument) {
            return Err(Error::new_spanned(
                argument,
                "instance arguments must be native scalar types",
            ));
        }
        if !seen.insert(name) {
            return Err(Error::new_spanned(argument, "duplicate native instance"));
        }
    }
    Ok(Some(Specification {
        wrapper: mapping.wrapper,
        parameter: parameters[0].ident.clone(),
        arguments,
    }))
}

fn is_scalar(ty: &Type) -> bool {
    matches!(
        ty.to_token_stream().to_string().as_str(),
        "()" | "bool"
            | "char"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "usize"
            | "f32"
            | "f64"
    )
}

pub(super) fn language_type(name: &str, argument: &Type) -> Tokens {
    let name_of_argument = argument.to_token_stream().to_string().replace(' ', "");
    quote!(rils_syntax::Type::Named {
        name: #name.into(),
        arguments: vec![rils_syntax::Type::from_primitive_name(#name_of_argument).expect("validated native scalar instance")],
    })
}

pub(super) fn metadata(definition: &Definition) -> syn::Result<Tokens> {
    let Some(specification) = specification(&definition.item)? else {
        return Ok(quote!(&[]));
    };
    let name = definition.item.ident.to_string();
    let patterns = specification
        .arguments
        .iter()
        .map(|a| {
            let argument = type_patterns::tokens(a)?;
            Ok(quote!(TypePattern::Named { path: #name, arguments: &[#argument] }))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    Ok(quote!(&[#(#patterns),*]))
}

pub(super) fn syntax_metadata(definition: &Definition) -> syn::Result<Tokens> {
    let mut entries = Vec::new();
    let mut roles = std::collections::HashSet::new();
    for attribute in definition
        .item
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("rils_syntax"))
    {
        let parts = attribute
            .parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)?
            .into_iter()
            .collect::<Vec<_>>();
        let [role, method] = parts.as_slice() else {
            return Err(Error::new_spanned(
                attribute,
                "syntax binding requires a role and constructor",
            ));
        };
        if !roles.insert(role.to_string()) {
            return Err(Error::new_spanned(role, "duplicate syntax role"));
        }
        if !definition.methods.iter().any(|m| m.sig.ident == *method && m.sig.receiver().is_none() && matches!(&m.sig.output, ReturnType::Type(_, ty) if matches!(ty.as_ref(), Type::Path(p) if p.path.is_ident("Self")))) {
            return Err(Error::new_spanned(method, "syntax entry must name an exported Self constructor"));
        }
        let role = role.to_string();
        let symbol = format!(
            "{}::{method}",
            definition
                .path
                .to_token_stream()
                .to_string()
                .replace(' ', "")
        );
        entries.push(quote!((#role, #symbol)));
    }
    Ok(quote!(&[#(#entries),*]))
}

pub(crate) fn registrations(
    item: &ItemStruct,
    declarations: &[Item],
) -> syn::Result<(Vec<Tokens>, Vec<Tokens>)> {
    let Some(specification) = specification(item)? else {
        return Ok((Vec::new(), Vec::new()));
    };
    let wrapper = &specification.wrapper;
    let equality = declarations.iter().any(|i| matches!(i, Item::Impl(i)
        if i.attrs.iter().any(|a| a.path().is_ident("rils_impl"))
        && matches!(i.self_ty.as_ref(), Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == item.ident))
        && i.trait_.as_ref().is_some_and(|(_, p, _)| p.segments.last().is_some_and(|s| s.ident == "PartialEq"))));
    let display = item
        .attrs
        .iter()
        .find(|a| a.path().is_ident("rils_format"))
        .map(|a| {
            let mode: Ident = a.parse_args()?;
            if mode != "display" {
                return Err(Error::new_spanned(
                    a,
                    "finite instance formatting currently accepts display",
                ));
            }
            Ok(true)
        })
        .transpose()?
        .unwrap_or(false);
    let mut equalities = Vec::new();
    let mut formats = Vec::new();
    for argument in &specification.arguments {
        let rust = quote!(#wrapper<#argument>);
        if equality {
            equalities.push(quote!(rils_native::EqualityRegistration::of::<#rust>()));
        }
        if display {
            formats.push(quote!(rils_native::FormatRegistration::display::<#rust>()
            .with_type(|ty| ty == &<#rust as rils_native::NativeInstance>::native_type())
            .with_capability(|ty, kind| (ty == &<#rust as rils_native::NativeInstance>::native_type()
                && matches!(kind, rils_syntax::format::FormatKind::Display | rils_syntax::format::FormatKind::Debug)).then(Vec::new))));
        }
    }
    Ok((equalities, formats))
}

pub(in crate::decl_rils) fn implementations(path: Path, module: ItemMod) -> syn::Result<Tokens> {
    let definition = Definition::parse(path, module)?;
    let Some(specification) = specification(&definition.item)? else {
        return Ok(quote!());
    };
    let name = definition.item.ident.to_string();
    let wrapper = &specification.wrapper;
    let implementations = specification.arguments.iter().map(|argument| {
        let ty = language_type(&name, argument);
        quote! {
            impl rils_native::NativeInstance for #wrapper<#argument> {
                fn native_type() -> rils_syntax::Type { #ty }
            }
            impl rils_stdlib::native::bridge::NativeInput for #wrapper<#argument> {
                fn input_type() -> rils_syntax::Type { #ty }
                fn decode(value: rils_value::DynamicValue) -> std::result::Result<Self, std::string::String> {
                    rils_stdlib::native::bridge::check_input::<Self>(&value)?;
                    value.into_rust::<Self>().map_err(|error| error.1)
                }
            }
            impl rils_stdlib::native::bridge::NativeOutput for #wrapper<#argument> {
                fn output_type() -> rils_syntax::Type { #ty }
                fn prepare(context: &impl rils_stdlib::native::bridge::OutputContext) -> std::result::Result<rils_stdlib::native::bridge::OutputPlan<Self>, std::string::String> {
                    Ok(rils_stdlib::native::bridge::OutputPlan::new(context.layout(&Self::output_type())?, |value, layout| rils_value::DynamicValue::from_rust(layout, value)))
                }
            }
        }
    });
    Ok(quote!(#(#implementations)*))
}

pub(super) fn layout_tokens(definition: &Definition) -> syn::Result<Option<Tokens>> {
    let Some(specification) = specification(&definition.item)? else {
        return Ok(None);
    };
    let wrapper = &specification.wrapper;
    let name = definition.item.ident.to_string();
    let clone = definition
        .trait_impls
        .iter()
        .any(|i| i.trait_name == "Clone");
    let mut layouts = Vec::new();
    let mut clones = Vec::new();
    for argument in &specification.arguments {
        let ty = quote!(#wrapper<#argument>);
        layouts.push(quote! {
            if ty == &<#ty as rils_native::NativeInstance>::native_type() {
                return Some(Ok(<#ty as rils_native::NativeInstance>::native_layout()));
            }
        });
        if clone {
            clones.push(quote! {
                if view.layout()?.rils_type() == &<#ty as rils_native::NativeInstance>::native_type() {
                    return rils_value::DynamicValue::from_rust(view.layout()?, view.with_rust::<#ty, _>(Clone::clone)?);
                }
            });
        }
    }
    Ok(Some(quote! {
        pub fn matches(ty: &crate::Type) -> bool {
            matches!(ty, crate::Type::Named { name, .. } if name == #name)
        }
        pub fn layout(ty: &crate::Type, _: &rils_value::LayoutContext) -> Option<Result<std::rc::Rc<rils_value::DynamicLayout>, String>> {
            if !matches(ty) { return None; }
            #(#layouts)*
            Some(Err(format!("unsupported declared native instance {ty}")))
        }
        pub fn clone_borrowed(view: rils_value::DynamicValueRef<'_>) -> Result<rils_value::DynamicValue, String> {
            #(#clones)*
            Err(format!("{} has no declared native Clone", view.layout()?.rils_type()))
        }
    }))
}

pub(super) struct Substitute<'a> {
    pub parameter: &'a Ident,
    pub argument: &'a Type,
}
impl Fold for Substitute<'_> {
    fn fold_type(&mut self, ty: Type) -> Type {
        if matches!(&ty, Type::Path(path) if path.path.is_ident(self.parameter)) {
            self.argument.clone()
        } else {
            syn::fold::fold_type(self, ty)
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/native_instances.rs"]
mod tests;
