//! Derive checked enum mappings from declaration-order variants and fields.
use quote::{format_ident, quote};
use syn::{Fields, ItemEnum};

use super::super::{Definition, Tokens, declaration_identity};

fn constructor(variant: &syn::Variant, fields: &[Tokens]) -> Tokens {
    let name = &variant.ident;
    match &variant.fields {
        Fields::Unit => quote!(Self::#name),
        Fields::Unnamed(_) => quote!(Self::#name(#(#fields),*)),
        Fields::Named(names) => {
            let names = names.named.iter().map(|field| &field.ident);
            quote!(Self::#name { #(#names: #fields),* })
        }
    }
}

fn pattern(variant: &syn::Variant) -> (Tokens, Vec<syn::Ident>) {
    let fields = (0..variant.fields.len())
        .map(|index| format_ident!("field_{index}"))
        .collect::<Vec<_>>();
    let values = fields.iter().map(|name| quote!(#name)).collect::<Vec<_>>();
    (constructor(variant, &values), fields)
}

pub(super) fn implementation(definition: &Definition) -> syn::Result<Tokens> {
    let item = &definition.item;
    let owner = &item.ident;
    let parameters = item
        .generics
        .type_params()
        .map(|p| p.ident.to_string())
        .collect::<Vec<_>>();
    let (declaration, _) = declaration_identity(&definition.module, &owner.to_string());
    let field_types = item
        .variants
        .iter()
        .flat_map(|v| v.fields.iter())
        .map(|f| f.ty.clone())
        .collect::<Vec<_>>();
    let mut native_generics = item.generics.clone();
    for field in &field_types {
        native_generics
            .make_where_clause()
            .predicates
            .push(syn::parse_quote!(#field: ::rils_stdlib::native::bridge::BoundNative));
    }
    let (implementation, arguments, constraints) = native_generics.split_for_impl();
    let mut declarations = Vec::new();
    let mut prepare = Vec::new();
    let mut checks = Vec::new();
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    let mut output_checks = Vec::new();
    let mut plan_names = Vec::new();
    for (index, variant) in item.variants.iter().enumerate() {
        let name = variant.ident.to_string();
        let mut declared = Vec::new();
        let mut check_fields = Vec::new();
        let mut decode_fields = Vec::new();
        let mut encode_fields = Vec::new();
        let mut output_fields = Vec::new();
        let (pattern, bindings) = pattern(variant);
        for (position, field) in variant.fields.iter().enumerate() {
            let field_name = field
                .ident
                .as_ref()
                .map_or_else(|| position.to_string(), ToString::to_string);
            let field_type = super::types::language_type(&field.ty, &parameters)?;
            declared.push(quote!((#field_name, #field_type)));
            let plan = format_ident!("field_{index}_{position}");
            let field_ty = &field.ty;
            prepare.push(quote!(let #plan = context.plan::<#field_ty>(shape.field_layout(#index, #position)?)?;));
            let access = syn::Index::from(plan_names.len() + 1);
            check_fields.push(
                quote!(state.#access.validate(fields.next().expect("declared enum field"))?;),
            );
            decode_fields.push(
                quote!(state.#access.decode_checked(fields.next().expect("validated enum field"))),
            );
            let binding = &bindings[position];
            encode_fields.push(quote!(state.#access.encode_checked(#binding)));
            output_fields.push(quote!(state.#access.validate_output(#binding)?;));
            plan_names.push(plan);
        }
        declarations.push(quote!((#name, &[#(#declared),*])));
        let construct = constructor(variant, &decode_fields);
        checks.push(quote!(#index => { #(#check_fields)* Ok(()) }));
        reads.push(quote!(#index => #construct));
        writes
            .push(quote!(#pattern => state.0.construct_checked(#index, vec![#(#encode_fields),*])));
        output_checks.push(quote!(#pattern => { #(#output_fields)* Ok(()) }));
    }
    let borrowed = borrow_implementation(item, definition, &field_types)?;
    let mut roundtrip_generics = native_generics.clone();
    for field in &field_types {
        roundtrip_generics
            .make_where_clause()
            .predicates
            .push(syn::parse_quote!(#field: ::rils_stdlib::native::bridge::BoundRoundTrip));
    }
    let (roundtrip, _, roundtrip_constraints) = roundtrip_generics.split_for_impl();
    let roundtrip = definition.methods.iter().any(|method| method.sig.receiver().is_some_and(|receiver| receiver.reference.is_some() && receiver.mutability.is_some()))
        .then(|| quote!(impl #roundtrip ::rils_stdlib::native::bridge::BoundRoundTrip for #owner #arguments #roundtrip_constraints {}));
    Ok(quote! {
        impl #implementation ::rils_stdlib::native::bridge::BoundNative for #owner #arguments #constraints {
            fn bind(layout: std::rc::Rc<::rils_stdlib::native::bridge::DynamicLayout>, context: &impl ::rils_stdlib::native::bridge::BoundContext)
                -> std::result::Result<::rils_stdlib::native::bridge::BoundPlan<Self>, std::string::String> {
                let bindings = ::rils_stdlib::native::bridge::bind_parameters(layout.rils_type(), #declaration, &[#(#parameters),*])?;
                let _ = &bindings;
                let shape = std::rc::Rc::new(::rils_stdlib::native::bridge::EnumShape::bind(layout.clone(), &[#(#declarations),*])?);
                #(#prepare)*
                let state = (shape, #(#plan_names,)*);
                Ok(::rils_stdlib::native::bridge::BoundPlan::from_state(layout, state,
                    |state, value| { let (index, fields) = state.0.active_fields(value)?; let mut fields = fields.into_iter(); let _ = &mut fields; match index { #(#checks,)* _ => Err("enum variant is not declared".into()) } },
                    |state, value| { let (index, fields) = state.0.take_checked(value); let mut fields = fields.into_iter(); let _ = &mut fields; match index { #(#reads,)* _ => unreachable!("validated enum variant") } },
                    |state, value| { match value { #(#writes,)* } },
                    |state, value| { match value { #(#output_checks,)* } },
                ))
            }
        }
        #roundtrip
        #borrowed
    })
}

fn borrow_implementation(
    item: &ItemEnum,
    definition: &Definition,
    field_types: &[syn::Type],
) -> syn::Result<Tokens> {
    if !definition.methods.iter().any(|method| {
        method
            .sig
            .receiver()
            .is_some_and(|receiver| receiver.reference.is_some() && receiver.mutability.is_none())
    }) {
        return Ok(quote!());
    }
    let owner = &item.ident;
    let mut generics = item.generics.clone();
    let generic_names = item
        .generics
        .type_params()
        .map(|p| p.ident.clone())
        .collect::<Vec<_>>();
    for generic in &generic_names {
        generics
            .make_where_clause()
            .predicates
            .push(syn::parse_quote!(#generic: ::rils_stdlib::native::bridge::BoundBorrow));
    }
    for ty in field_types {
        if matches!(ty, syn::Type::Path(path) if generic_names.iter().any(|name| path.path.is_ident(name)))
        {
            continue;
        }
        // A fixed field keeps its Rust type in the borrowed enum. It needs an
        // explicit identity borrowing capability, never an implicit Clone.
        let borrowed = borrowed_type(ty, &generic_names);
        generics.make_where_clause().predicates.push(syn::parse_quote!(for<'__borrow> #ty: ::rils_stdlib::native::bridge::BoundBorrow<Borrowed<'__borrow> = #borrowed>));
    }
    let (implementation, arguments, constraints) = generics.split_for_impl();
    let borrowed_arguments = generic_names.iter().map(|name| quote!(<#name as ::rils_stdlib::native::bridge::BoundBorrow>::Borrowed<'__borrow>)).collect::<Vec<_>>();
    let borrowed = if borrowed_arguments.is_empty() {
        quote!(#owner)
    } else {
        quote!(#owner<#(#borrowed_arguments),*>)
    };
    let state_types = field_types
        .iter()
        .map(|ty| quote!(std::rc::Rc<::rils_stdlib::native::bridge::BoundPlan<#ty>>));
    let mut field_index = 1;
    let mut arms = Vec::new();
    for (index, variant) in item.variants.iter().enumerate() {
        let fields = variant.fields.iter().map(|field| {
            let ty = &field.ty;
            let access = syn::Index::from(field_index);
            field_index += 1;
            quote!(<#ty as ::rils_stdlib::native::bridge::BoundBorrow>::borrow(&state.#access, fields.next().expect("declared enum field"))?)
        }).collect::<Vec<_>>();
        let name = &variant.ident;
        let construct = match &variant.fields {
            Fields::Unit => quote!(#owner::#name),
            Fields::Unnamed(_) => quote!(#owner::#name(#(#fields),*)),
            Fields::Named(names) => {
                let names = names.named.iter().map(|f| &f.ident);
                quote!(#owner::#name { #(#names: #fields),* })
            }
        };
        arms.push(quote!(#index => Ok(#construct)));
    }
    Ok(quote! {
        impl #implementation ::rils_stdlib::native::bridge::BoundBorrow for #owner #arguments #constraints {
            type Borrowed<'__borrow> = #borrowed;
            fn borrow<'__borrow>(plan: &::rils_stdlib::native::bridge::BoundPlan<Self>, value: ::rils_stdlib::native::bridge::DynamicValueRef<'__borrow>)
                -> std::result::Result<Self::Borrowed<'__borrow>, std::string::String> {
                let state = plan.state::<(std::rc::Rc<::rils_stdlib::native::bridge::EnumShape>, #(#state_types,)*)>()?;
                let (index, fields) = state.0.active_fields(value)?;
                let mut fields = fields.into_iter();
                match index { #(#arms,)* _ => Err("enum variant is not declared".into()) }
            }
        }
    })
}

fn borrowed_type(ty: &syn::Type, parameters: &[syn::Ident]) -> syn::Type {
    use syn::fold::Fold;
    struct Borrow<'a>(&'a [syn::Ident]);
    impl Fold for Borrow<'_> {
        fn fold_type(&mut self, ty: syn::Type) -> syn::Type {
            if let syn::Type::Path(path) = &ty
                && self.0.iter().any(|parameter| path.path.is_ident(parameter))
            {
                return syn::parse_quote!(<#ty as ::rils_stdlib::native::bridge::BoundBorrow>::Borrowed<'__borrow>);
            }
            syn::fold::fold_type(self, ty)
        }
    }
    Borrow(parameters).fold_type(ty.clone())
}
