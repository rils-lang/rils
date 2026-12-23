use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Generics, Path, parse_quote};

use crate::model::{FieldSpec, FieldsKind, StructSpec};

fn generics_with_bound(generics: &Generics, trait_path: &Path) -> Generics {
    let mut bounded = generics.clone();
    {
        let where_clause = bounded.make_where_clause();
        for param in &generics.params {
            if let syn::GenericParam::Type(tp) = param {
                let ident = &tp.ident;
                where_clause
                    .predicates
                    .push(parse_quote!(#ident: #trait_path));
            }
        }
    }
    bounded
}

pub(crate) fn expand_rils_type(spec: &StructSpec) -> TokenStream {
    let ident = &spec.ident;
    let krate = &spec.crate_path;
    let rils_name = &spec.rils_name;
    let trait_path: Path = parse_quote!(#krate::RilsType);
    let bounded = generics_with_bound(&spec.generics, &trait_path);
    let (impl_generics, ty_generics, where_clause) = bounded.split_for_impl();

    let type_args = spec.type_param_idents();
    let arguments_expr = if type_args.is_empty() {
        quote!(::std::vec::Vec::new())
    } else {
        quote!(::std::vec![#(<#type_args as #krate::RilsType>::rils_type()),*])
    };

    quote! {
        impl #impl_generics #krate::RilsType for #ident #ty_generics #where_clause {
            fn rils_type() -> #krate::Type {
                #krate::Type::Named {
                    name: ::std::borrow::ToOwned::to_owned(#rils_name),
                    arguments: #arguments_expr,
                }
            }
        }
    }
}

pub(crate) fn expand_into_rils_slot(spec: &StructSpec) -> TokenStream {
    let ident = &spec.ident;
    let krate = &spec.crate_path;
    let rils_name = &spec.rils_name;
    let trait_path: Path = parse_quote!(#krate::IntoRilsSlot);
    let bounded = generics_with_bound(&spec.generics, &trait_path);
    let (impl_generics, ty_generics, where_clause) = bounded.split_for_impl();

    let body = match &spec.fields {
        FieldsKind::Unit => empty_record_write_body(rils_name),
        FieldsKind::Named(fields) if fields.is_empty() => empty_record_write_body(rils_name),
        FieldsKind::Named(fields) => named_record_write_body(krate, rils_name, fields),
    };

    quote! {
        unsafe impl #impl_generics #krate::IntoRilsSlot for #ident #ty_generics #where_clause {
            unsafe fn write_to_slot(
                self,
                dst: *mut u8,
                layout: #krate::LayoutId,
                ctx: &mut dyn #krate::RawVmContext,
            ) -> ::core::result::Result<(), ::std::string::String> {
                #body
            }
        }
    }
}

pub(crate) fn expand_from_rils_slot(spec: &StructSpec) -> TokenStream {
    let ident = &spec.ident;
    let krate = &spec.crate_path;
    let rils_name = &spec.rils_name;
    let trait_path: Path = parse_quote!(#krate::FromRilsSlot);
    let bounded = generics_with_bound(&spec.generics, &trait_path);
    let (impl_generics, ty_generics, where_clause) = bounded.split_for_impl();

    let body = match &spec.fields {
        FieldsKind::Unit => empty_record_read_body(rils_name, quote!(Self)),
        FieldsKind::Named(fields) if fields.is_empty() => {
            empty_record_read_body(rils_name, quote!(Self {}))
        }
        FieldsKind::Named(fields) => named_record_read_body(krate, rils_name, fields),
    };

    quote! {
        unsafe impl #impl_generics #krate::FromRilsSlot for #ident #ty_generics #where_clause {
            unsafe fn read_from_slot(
                src: *mut u8,
                layout: #krate::LayoutId,
                ctx: &mut dyn #krate::RawVmContext,
            ) -> ::core::result::Result<Self, ::std::string::String> {
                #body
            }
        }
    }
}

pub(crate) fn expand_from_rils_ref(spec: &StructSpec) -> TokenStream {
    let ident = &spec.ident;
    let krate = &spec.crate_path;
    let rils_name = &spec.rils_name;
    let trait_path: Path = parse_quote!(#krate::FromRilsRef);
    let bounded = generics_with_bound(&spec.generics, &trait_path);
    let (impl_generics, ty_generics, where_clause) = bounded.split_for_impl();

    let body = match &spec.fields {
        FieldsKind::Unit => empty_record_ref_body(rils_name, quote!(Self)),
        FieldsKind::Named(fields) if fields.is_empty() => {
            empty_record_ref_body(rils_name, quote!(Self {}))
        }
        FieldsKind::Named(fields) => named_record_ref_body(krate, rils_name, fields),
    };

    quote! {
        unsafe impl #impl_generics #krate::FromRilsRef for #ident #ty_generics #where_clause {
            unsafe fn read_from_ref(
                target: *const u8,
                inner_layout: #krate::LayoutId,
                ctx: &mut dyn #krate::RawVmContext,
            ) -> ::core::result::Result<Self, ::std::string::String> {
                #body
            }
        }
    }
}

fn empty_record_write_body(rils_name: &str) -> TokenStream {
    quote! {
        let _ = dst;
        let ::core::option::Option::Some(__rils_count) = ctx.record_field_count(layout) else {
            return ::core::result::Result::Err(
                ::std::format!("layout mismatch: expected Rils struct `{}`", #rils_name)
            );
        };
        if __rils_count != 0 {
            return ::core::result::Result::Err(
                ::std::format!(
                    "layout mismatch for Rils struct `{}`: expected 0 fields, found {}",
                    #rils_name,
                    __rils_count
                )
            );
        }
        ::core::result::Result::Ok(())
    }
}

fn named_record_write_body(krate: &Path, rils_name: &str, fields: &[FieldSpec]) -> TokenStream {
    let field_count = fields.len();
    let field_idents: Vec<_> = fields.iter().map(|f| &f.ident).collect();
    let field_rils_names: Vec<_> = fields.iter().map(|f| f.rils_name.as_str()).collect();
    let field_tys: Vec<_> = fields.iter().map(|f| &f.ty).collect();
    let field_indices: Vec<usize> = (0..field_count).collect();

    quote! {
        let ::core::option::Option::Some(__rils_count) = ctx.record_field_count(layout) else {
            return ::core::result::Result::Err(
                ::std::format!("layout mismatch: expected Rils struct `{}`", #rils_name)
            );
        };
        if __rils_count != #field_count {
            return ::core::result::Result::Err(
                ::std::format!(
                    "layout mismatch for Rils struct `{}`: expected {} fields, found {}",
                    #rils_name,
                    #field_count,
                    __rils_count
                )
            );
        }
        let __rils_fields: [(#krate::LayoutId, u32); #field_count] = [
            #(
                ctx.record_field_layout(layout, #field_rils_names).ok_or_else(|| {
                    ::std::format!(
                        "layout mismatch for Rils struct `{}`: missing field `{}`",
                        #rils_name,
                        #field_rils_names
                    )
                })?,
            )*
        ];
        let Self { #(#field_idents,)* } = self;
        let mut __rils_written: usize = 0;
        #(
            let (__rils_fl, __rils_fo) = __rils_fields[#field_indices];
            if let ::core::result::Result::Err(__rils_err) = unsafe {
                <#field_tys as #krate::IntoRilsSlot>::write_to_slot(
                    #field_idents,
                    dst.add(__rils_fo as usize),
                    __rils_fl,
                    ctx,
                )
            } {
                for &(__rils_wl, __rils_wo) in __rils_fields[..__rils_written].iter().rev() {
                    unsafe { ctx.drop_slot_in_place(dst.add(__rils_wo as usize), __rils_wl) };
                }
                return ::core::result::Result::Err(__rils_err);
            }
            __rils_written += 1;
        )*
        let _ = __rils_written;
        ::core::result::Result::Ok(())
    }
}

fn empty_record_read_body(rils_name: &str, ctor: TokenStream) -> TokenStream {
    quote! {
        let ::core::option::Option::Some(__rils_count) = ctx.record_field_count(layout) else {
            unsafe { ctx.drop_slot_in_place(src, layout) };
            return ::core::result::Result::Err(
                ::std::format!("layout mismatch: expected Rils struct `{}`", #rils_name)
            );
        };
        if __rils_count != 0 {
            unsafe { ctx.drop_slot_in_place(src, layout) };
            return ::core::result::Result::Err(
                ::std::format!(
                    "layout mismatch for Rils struct `{}`: expected 0 fields, found {}",
                    #rils_name,
                    __rils_count
                )
            );
        }
        ::core::result::Result::Ok(#ctor)
    }
}

fn named_record_read_body(krate: &Path, rils_name: &str, fields: &[FieldSpec]) -> TokenStream {
    let field_count = fields.len();
    let field_idents: Vec<_> = fields.iter().map(|f| &f.ident).collect();
    let local_idents: Vec<_> = (0..field_count)
        .map(|i| format_ident!("__rils_field_{i}"))
        .collect();
    let field_rils_names: Vec<_> = fields.iter().map(|f| f.rils_name.as_str()).collect();
    let field_tys: Vec<_> = fields.iter().map(|f| &f.ty).collect();
    let field_indices: Vec<usize> = (0..field_count).collect();
    let next_indices: Vec<usize> = (1..=field_count).collect();

    quote! {
        let ::core::option::Option::Some(__rils_count) = ctx.record_field_count(layout) else {
            unsafe { ctx.drop_slot_in_place(src, layout) };
            return ::core::result::Result::Err(
                ::std::format!("layout mismatch: expected Rils struct `{}`", #rils_name)
            );
        };
        if __rils_count != #field_count {
            unsafe { ctx.drop_slot_in_place(src, layout) };
            return ::core::result::Result::Err(
                ::std::format!(
                    "layout mismatch for Rils struct `{}`: expected {} fields, found {}",
                    #rils_name,
                    #field_count,
                    __rils_count
                )
            );
        }
        let __rils_fields: [(#krate::LayoutId, u32); #field_count] = [
            #(
                match ctx.record_field_layout(layout, #field_rils_names) {
                    ::core::option::Option::Some(__rils_pair) => __rils_pair,
                    ::core::option::Option::None => {
                        unsafe { ctx.drop_slot_in_place(src, layout) };
                        return ::core::result::Result::Err(
                            ::std::format!(
                                "layout mismatch for Rils struct `{}`: missing field `{}`",
                                #rils_name,
                                #field_rils_names
                            )
                        );
                    }
                },
            )*
        ];
        #(
            let (__rils_fl, __rils_fo) = __rils_fields[#field_indices];
            let #local_idents = match unsafe {
                <#field_tys as #krate::FromRilsSlot>::read_from_slot(
                    src.add(__rils_fo as usize),
                    __rils_fl,
                    ctx,
                )
            } {
                ::core::result::Result::Ok(__rils_val) => __rils_val,
                ::core::result::Result::Err(__rils_err) => {
                    for &(__rils_rl, __rils_ro) in &__rils_fields[#next_indices..] {
                        unsafe { ctx.drop_slot_in_place(src.add(__rils_ro as usize), __rils_rl) };
                    }
                    return ::core::result::Result::Err(__rils_err);
                }
            };
        )*
        ::core::result::Result::Ok(Self {
            #(#field_idents: #local_idents,)*
        })
    }
}

fn empty_record_ref_body(rils_name: &str, ctor: TokenStream) -> TokenStream {
    quote! {
        let _ = target;
        let ::core::option::Option::Some(__rils_count) = ctx.record_field_count(inner_layout) else {
            return ::core::result::Result::Err(
                ::std::format!("layout mismatch: expected Rils struct `&{}`", #rils_name)
            );
        };
        if __rils_count != 0 {
            return ::core::result::Result::Err(
                ::std::format!(
                    "layout mismatch for Rils struct `&{}`: expected 0 fields, found {}",
                    #rils_name,
                    __rils_count
                )
            );
        }
        ::core::result::Result::Ok(#ctor)
    }
}

fn named_record_ref_body(krate: &Path, rils_name: &str, fields: &[FieldSpec]) -> TokenStream {
    let field_count = fields.len();
    let field_idents: Vec<_> = fields.iter().map(|f| &f.ident).collect();
    let local_idents: Vec<_> = (0..field_count)
        .map(|i| format_ident!("__rils_field_{i}"))
        .collect();
    let field_rils_names: Vec<_> = fields.iter().map(|f| f.rils_name.as_str()).collect();
    let field_tys: Vec<_> = fields.iter().map(|f| &f.ty).collect();

    quote! {
        let ::core::option::Option::Some(__rils_count) = ctx.record_field_count(inner_layout) else {
            return ::core::result::Result::Err(
                ::std::format!("layout mismatch: expected Rils struct `&{}`", #rils_name)
            );
        };
        if __rils_count != #field_count {
            return ::core::result::Result::Err(
                ::std::format!(
                    "layout mismatch for Rils struct `&{}`: expected {} fields, found {}",
                    #rils_name,
                    #field_count,
                    __rils_count
                )
            );
        }
        #(
            let (__rils_fl, __rils_fo) = ctx
                .record_field_layout(inner_layout, #field_rils_names)
                .ok_or_else(|| {
                    ::std::format!(
                        "layout mismatch for Rils struct `&{}`: missing field `{}`",
                        #rils_name,
                        #field_rils_names
                    )
                })?;
            let #local_idents = unsafe {
                <#field_tys as #krate::FromRilsRef>::read_from_ref(
                    target.add(__rils_fo as usize),
                    __rils_fl,
                    ctx,
                )?
            };
        )*
        ::core::result::Result::Ok(Self {
            #(#field_idents: #local_idents,)*
        })
    }
}
