//! Metadata shared by nominal structs and explicitly mapped primitives.

use super::*;

pub(super) fn metadata_tokens(definition: &Definition) -> syn::Result<proc_macro2::TokenStream> {
    let source = definition.source()?;
    let mapping = mapped_primitive::mapping(&definition.item)?;
    let structural = structural::mapping(&definition.item)?;
    let name = structural
        .as_ref()
        .map(|mapping| mapping.name())
        .or_else(|| mapping.as_ref().map(|mapping| mapping.name.clone()))
        .unwrap_or_else(|| definition.item.ident.to_string());
    let opaque_native = mapping.is_none() && opaque_native(&definition.item);
    let structural_sequence = structural
        .as_ref()
        .map(|mapping| {
            let target = mapping.tokens();
            quote!(Some(#target))
        })
        .unwrap_or_else(|| quote!(None));
    let layout = if structural.is_some() {
        quote!(None)
    } else {
        let layout = super::layout_contract::tokens(&definition.item)?;
        quote!(Some(#layout))
    };
    let kind = if mapping.is_some() {
        quote!(crate::BuiltinKind::Primitive)
    } else {
        quote!(crate::BuiltinKind::Struct)
    };
    let (path, backend) = super::super::declaration_identity(&definition.path, &name);
    let implementations =
        super::super::trait_impls::tokens(&path, &definition.traits, &definition.trait_impls);
    let native_instances = super::instances::metadata(definition)?;
    let syntax_constructors = super::instances::syntax_metadata(definition)?;
    let finite = super::instances::specification(&definition.item)?.is_some();
    let cursor = storage::kind(&definition.item)? == Some(storage::Kind::Cursor);
    let docs = super::super::documentation(&definition.item.attrs);
    let module = &definition.path;
    let language_generics = storage::language_generics(&definition.item)?;
    let type_parameters = language_generics
        .type_params()
        .map(|parameter| parameter.ident.to_string())
        .collect::<Vec<_>>();
    let fields = public_fields(&definition.item)
        .into_iter()
        .map(|field| {
            let name = field
                .ident
                .as_ref()
                .expect("named public field")
                .to_string();
            let docs = super::super::documentation(&field.attrs);
            let rils_ty = rils_field_type(&field.ty)?;
            let parsed_ty: Type = syn::parse_str(&rils_ty)?;
            let value_type = type_patterns::with_generics(&parsed_ty, &language_generics)?;
            Ok(quote! {
                crate::BuiltinMember {
                    name: #name,
                    kind: crate::BuiltinMemberKind::Field,
                    trait_name: None,
                    signature: None,
                    value_type: Some(#value_type),
                    receiver: None,
                    native_symbol: None,
                    native_bridge: false,
                    required: false,
                    borrows_from_receiver_only: false,
                    type_parameters: &[],
                    documentation: #docs,
                }
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let methods = definition
        .methods
        .iter()
        .map(|method| (method, None))
        .chain(
            exported_trait_methods(definition)
                .map(|(method, implementation)| (method, Some(implementation))),
        )
        .map(|(method, implementation)| {
            let method_name = method.sig.ident.to_string();
            let trait_name = implementation
                .and_then(|item| item.trait_.as_ref())
                .and_then(|(_, path, _)| path.segments.last())
                .map(|segment| {
                    let name = segment.ident.to_string();
                    quote!(Some(#name))
                })
                .unwrap_or_else(|| quote!(None));
            let method_docs = super::super::documentation(&method.attrs);
            let id_path = if mapping.is_some() {
                mapped_primitive::symbol(definition, method, implementation)
            } else if super::context_call::handler(method)?.is_some() {
                super::context_call::symbol(module, method, implementation)
            } else {
                format!(
                    "{}::{method_name}",
                    quote!(#module).to_string().replace(' ', "")
                )
            };
            let native_bridge = finite
                || cursor
                || mapping.is_some()
                || super::context_call::handler(method)?.is_some();
            let (kind, receiver_mode, parameter_start) =
                if let Some(receiver) = method.sig.receiver() {
                    let mode = if receiver.reference.is_some() {
                        if receiver.mutability.is_some() {
                            quote!(crate::ReceiverMode::Mutable)
                        } else {
                            quote!(crate::ReceiverMode::Shared)
                        }
                    } else {
                        quote!(crate::ReceiverMode::Owned)
                    };
                    (
                        quote!(crate::BuiltinMemberKind::Method),
                        quote!(Some(#mode)),
                        1,
                    )
                } else {
                    (
                        quote!(crate::BuiltinMemberKind::AssociatedFunction),
                        quote!(None),
                        0,
                    )
                };
            let names = crate::decl_rils::parameter_names(&method.sig);
            let is_key_ref = method
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("rils_key_ref"));
            let borrows_from_receiver_only = method
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("rils_receiver_only_borrow"));
            let parameters = method
                .sig
                .inputs
                .iter()
                .skip(parameter_start)
                .enumerate()
                .map(|(index, input)| match input {
                    FnArg::Typed(parameter) => {
                        let ty = if let Some(implementation) = implementation {
                            normalize_trait_type(&parameter.ty, implementation)?
                        } else {
                            *parameter.ty.clone()
                        };
                        if is_key_ref
                            && index == 0
                            && let Type::Reference(reference) = &ty
                            && reference.mutability.is_none()
                            && let Type::Path(path) = reference.elem.as_ref()
                            && let Some(ident) = path.path.get_ident()
                        {
                            let key_name = ident.to_string();
                            return Ok(quote!(TypePattern::KeyRef(#key_name)));
                        }
                        type_patterns::with_generics(&ty, &method.sig.generics)
                    }
                    _ => Err(Error::new_spanned(input, "unexpected receiver")),
                })
                .collect::<syn::Result<Vec<_>>>()?;
            let result_type = method
                .attrs
                .iter()
                .find(|attr| attr.path().is_ident("rils_return"))
                .map(|attr| attr.parse_args::<Type>())
                .transpose()?;
            let result = if let Some(ty) = result_type.as_ref() {
                type_patterns::tokens(ty)?
            } else {
                match &method.sig.output {
                    ReturnType::Default => quote!(TypePattern::Unit),
                    ReturnType::Type(_, ty) => {
                        let ty = if let Some(implementation) = implementation {
                            normalize_trait_type(ty, implementation)?
                        } else {
                            *ty.clone()
                        };
                        type_patterns::tokens(&ty)?
                    }
                }
            };
            let generics = method
                .sig
                .generics
                .type_params()
                .map(|parameter| parameter.ident.to_string())
                .collect::<Vec<_>>();
            Ok(quote! {
                crate::BuiltinMember {
                    name: #method_name,
                    trait_name: #trait_name,
                    kind: #kind,
                    signature: Some(crate::BuiltinSignature {
                        parameter_capabilities: &[],
                        parameter_names: &[#(#names),*],
                        parameters: &[#(#parameters),*],
                        result: #result,
                        variadic: false,
                    }),
                    value_type: None,
                    receiver: #receiver_mode,
                    native_symbol: Some(#id_path),
                    native_bridge: #native_bridge,
                    required: true,
                    borrows_from_receiver_only: #borrows_from_receiver_only,
                    type_parameters: &[#(#generics),*],
                    documentation: #method_docs,
                }
            })
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let fundamental = super::fundamental::declared(&definition.item)?;
    Ok(quote! {
        use crate::TypePattern;
        pub const DECLARATION: crate::BuiltinDeclaration = crate::BuiltinDeclaration {
            structural_sequence: #structural_sequence,
            path: #path,
            kind: #kind,
            opaque_native: #opaque_native,
            fundamental: #fundamental,
            layout: #layout,
            native_instances: #native_instances,
            entry: None,
            syntax_constructors: #syntax_constructors,
            source: Some(#source),
            supertraits: &[],
            trait_impls: #implementations,
            type_parameters: &[#(#type_parameters),*],
            members: &[#(#fields,)* #(#methods),*],
            signature: None,
            native_symbol: None,
            backend: #backend,
            documentation: #docs,
        };
    })
}
