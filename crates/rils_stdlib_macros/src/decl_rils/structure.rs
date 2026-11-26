//! Shared declaration generation for Rust-backed Rils structs.

use proc_macro::TokenStream;
use quote::{ToTokens, quote};
use syn::{
    Error, Fields, FnArg, GenericArgument, ImplItem, ImplItemFn, Item, ItemImpl, ItemMod,
    ItemStruct, Path, PathArguments, ReturnType, Type, fold::Fold,
};

use crate::type_patterns;

mod context_call;
pub(crate) mod cursor;
pub(crate) mod mapped_primitive;
mod metadata;
mod native;
mod requirements;
mod structural;
#[cfg(test)]
#[path = "../../tests/unit/structural_mapping.rs"]
mod structural_mapping_tests;
use metadata::metadata_tokens;
pub(in crate::decl_rils) mod fundamental;
pub(in crate::decl_rils) mod opaque;
mod opaque_call;
mod slot;
mod slot_call;
pub(super) mod storage;
mod vector;

pub(super) fn expand_native(path: Path, module: ItemMod) -> TokenStream {
    native::expand(path, module)
}

pub(super) fn registry_tokens(
    path: Path,
    module: ItemMod,
    cursors: &cursor::Catalog,
) -> syn::Result<Option<proc_macro2::TokenStream>> {
    native::registry_tokens(&Definition::parse(path, module)?, cursors)
}

pub(crate) mod instances;
mod layout;
pub(super) mod layout_contract;

pub(super) fn expand_layout(path: Path, module: ItemMod) -> TokenStream {
    Definition::parse(path, module)
        .and_then(|definition| layout::tokens(&definition))
        .unwrap_or_else(|error| error.into_compile_error())
        .into()
}

pub(crate) fn supports_layout(item: &ItemStruct) -> bool {
    if structural::mapping(item).ok().flatten().is_some() {
        return false;
    }
    has_opaque_mapping(item).unwrap_or(false)
        || instances::specification(item).ok().flatten().is_some()
        || layout::shape(item).is_some()
}

pub(crate) fn has_opaque_mapping(item: &ItemStruct) -> syn::Result<bool> {
    Ok(opaque::parameter(item)?.is_some() || slot::wrapper(item)?.is_some())
}

pub(crate) fn structural_sequence_identity(item: &ItemStruct) -> syn::Result<Option<&'static str>> {
    Ok(structural::mapping(item)?.map(|mapping| mapping.identity()))
}

#[derive(Clone)]
struct Definition {
    path: Path,
    item: ItemStruct,
    methods: Vec<ImplItemFn>,
    method_owners: std::collections::HashMap<String, syn::Generics>,
    traits: Vec<Path>,
    trait_impls: Vec<super::trait_impls::ConditionalImpl>,
    exported_impls: Vec<ItemImpl>,
}

pub(super) fn contains_struct(module: &ItemMod) -> bool {
    module
        .content
        .as_ref()
        .is_some_and(|(_, items)| items.iter().any(|item| matches!(item, Item::Struct(_))))
}

impl Definition {
    fn parse(path: Path, module: ItemMod) -> syn::Result<Self> {
        let (_, items) = module
            .content
            .as_ref()
            .ok_or_else(|| Error::new_spanned(&module, "standard-library module must be inline"))?;
        let mut structs = items.iter().filter_map(|item| match item {
            Item::Struct(item) => Some(item.clone()),
            _ => None,
        });
        let item = structs
            .next()
            .ok_or_else(|| Error::new_spanned(&module, "expected a struct"))?;
        if structs.next().is_some() {
            return Err(Error::new_spanned(&module, "expected exactly one struct"));
        }
        if let Fields::Unnamed(fields) = &item.fields
            && fields
                .unnamed
                .iter()
                .any(|field| matches!(field.vis, syn::Visibility::Public(_)))
        {
            return Err(Error::new_spanned(
                &item,
                "public tuple fields are not supported in Rils structs; use named fields",
            ));
        }
        let language_generics = storage::language_generics(&item)?;
        mapped_primitive::mapping(&item)?;
        let finite = instances::specification(&item)?.is_some();
        opaque::parameter(&item)?;
        let mut traits = super::trait_impls::parse(&item.attrs)?;
        if !traits.is_empty() && !item.generics.params.is_empty() {
            return Err(Error::new_spanned(
                &item,
                "generic types need a marked trait impl",
            ));
        }
        let mut methods = Vec::new();
        let mut method_owners = std::collections::HashMap::new();
        let mut trait_impls = Vec::new();
        let mut exported_impls = Vec::new();
        for implementation in items.iter().filter_map(|item| match item {
            Item::Impl(item) => Some(item),
            _ => None,
        }) {
            let Type::Path(target) = implementation.self_ty.as_ref() else {
                continue;
            };
            if target
                .path
                .segments
                .last()
                .is_none_or(|part| part.ident != item.ident)
            {
                continue;
            }
            storage::validate_impl_parameters(Some(&item), implementation)?;
            opaque::validate_impl(&item, implementation)?;
            if implementation.trait_.is_some() {
                let language_impl = storage::language_impl(&item, implementation)?;
                if let Some(mut parsed) = super::trait_impls::parse_impl(
                    &language_impl,
                    &item.ident,
                    &language_generics,
                    item.attrs
                        .iter()
                        .any(|attr| attr.path().is_ident("rils_struct")),
                )? {
                    if let Some(method) =
                        implementation.items.iter().find_map(|member| match member {
                            ImplItem::Fn(method)
                                if method
                                    .attrs
                                    .iter()
                                    .any(|attr| attr.path().is_ident("rils_return")) =>
                            {
                                Some(method)
                            }
                            _ => None,
                        })
                    {
                        return Err(Error::new_spanned(
                            method,
                            "trait impl return types are derived from the Rust signature and associated types; remove #[rils_return]",
                        ));
                    }
                    if finite {
                        parsed.requirements.clear();
                    }
                    if language_generics.params.is_empty() {
                        traits.push(super::trait_impls::implementation_path(&language_impl)?);
                    } else {
                        trait_impls.push(parsed);
                    }
                    exported_impls.push(language_impl);
                }
            }
            if implementation.trait_.is_some() {
                continue;
            }
            for member in &implementation.items {
                let ImplItem::Fn(method) = member else {
                    continue;
                };
                if !method
                    .attrs
                    .iter()
                    .any(|attr| attr.path().is_ident("export_rils"))
                {
                    continue;
                }
                if (implementation.trait_.is_none()
                    && !matches!(method.vis, syn::Visibility::Public(_)))
                    || method.block.stmts.is_empty()
                {
                    return Err(Error::new_spanned(
                        method,
                        "exported struct member requires a public Rust body",
                    ));
                }
                let mut method = method.clone();
                let owner = if finite {
                    language_generics.clone()
                } else {
                    requirements::project(&item, implementation, &mut method)?
                };
                method_owners.insert(method.sig.ident.to_string(), owner);
                methods.push(storage::language_method(&item, &method)?);
            }
        }
        if methods.is_empty()
            && exported_impls.is_empty()
            && !item
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("rils_struct"))
        {
            return Err(Error::new_spanned(
                &module,
                "definition needs a #[export_rils] method",
            ));
        }
        storage::validate_surface(&item, &methods)?;
        let mut names = std::collections::BTreeSet::new();
        for method in &methods {
            if !names.insert(method.sig.ident.to_string()) {
                return Err(Error::new_spanned(method, "duplicate exported method"));
            }
        }
        let definition = Self {
            path,
            item,
            methods,
            method_owners,
            traits,
            trait_impls,
            exported_impls,
        };
        mapped_primitive::validate(&definition)?;
        structural::validate(&definition)?;
        Ok(definition)
    }

    fn source(&self) -> syn::Result<String> {
        let mapping = mapped_primitive::mapping(&self.item)?;
        let name = mapping
            .as_ref()
            .map(|mapping| mapping.name.clone())
            .unwrap_or_else(|| self.item.ident.to_string());
        let type_parameters = storage::language_generics(&self.item)?
            .type_params()
            .map(|parameter| parameter.ident.to_string())
            .collect::<Vec<_>>();
        let generics = if type_parameters.is_empty() {
            String::new()
        } else {
            format!("<{}>", type_parameters.join(", "))
        };
        let structural = structural::mapping(&self.item)?;
        let target = structural
            .as_ref()
            .map(|mapping| mapping.target())
            .unwrap_or_else(|| format!("{name}{generics}"));
        let impl_generics = if let Some(mapping) = &structural {
            mapping
                .generics(storage::language_generics(&self.item)?)
                .to_token_stream()
                .to_string()
        } else {
            generics.clone()
        };
        let mut source = String::new();
        for line in super::documentation(&self.item.attrs).lines() {
            source.push_str(&format!("/// {line}\n"));
        }
        let opaque = opaque_native(&self.item);
        if opaque && mapping.is_none() && structural.is_none() {
            source.push_str("#[compiler_internal]\n");
        }
        let public_fields = public_fields(&self.item);
        if mapping.is_some() || structural.is_some() {
            // The mapping supplies the language identity without a nominal struct.
        } else if public_fields.is_empty() {
            source.push_str(&format!("pub struct {name}{generics};\n"));
        } else {
            source.push_str(&format!("pub struct {name}{generics} {{\n"));
            for field in public_fields {
                for line in super::documentation(&field.attrs).lines() {
                    source.push_str(&format!("    /// {line}\n"));
                }
                let field_name = field.ident.as_ref().expect("named public field");
                let ty = rils_field_type(&field.ty)?;
                source.push_str(&format!("    pub {field_name}: {ty},\n"));
            }
            source.push_str("}\n");
        }
        for method in &self.methods {
            let owner = self.method_owners[&method.sig.ident.to_string()].clone();
            let owner = structural
                .as_ref()
                .map(|mapping| mapping.generics(owner.clone()))
                .unwrap_or(owner);
            source.push_str(&format!("\nimpl{} {target} {{\n", owner.to_token_stream()));
            write_method(&mut source, method, None)?;
            source.push_str("}\n");
        }
        for implementation in &self.exported_impls {
            let trait_name = &implementation
                .trait_
                .as_ref()
                .expect("trait impl")
                .1
                .segments
                .last()
                .expect("trait path")
                .ident;
            source.push_str(&format!(
                "\nimpl{impl_generics} {trait_name} for {target} {{\n"
            ));
            for member in &implementation.items {
                match member {
                    ImplItem::Type(associated) => {
                        let ty = rils_field_type(&associated.ty)?;
                        source.push_str(&format!("    type {} = {ty};\n", associated.ident));
                    }
                    ImplItem::Fn(method) => {
                        write_method(&mut source, method, Some(implementation))?
                    }
                    _ => {}
                }
            }
            source.push_str("}\n");
        }
        Ok(source)
    }
}

fn write_method(
    source: &mut String,
    method: &ImplItemFn,
    implementation: Option<&ItemImpl>,
) -> syn::Result<()> {
    for line in super::documentation(&method.attrs).lines() {
        source.push_str(&format!("    /// {line}\n"));
    }
    let mut signature = method.sig.clone();
    signature.inputs.pop_punct();
    signature.generics.where_clause = None;
    if let Some(implementation) = implementation {
        for argument in &mut signature.inputs {
            if let FnArg::Typed(argument) = argument {
                *argument.ty = normalize_trait_type(&argument.ty, implementation)?;
            }
        }
        if let ReturnType::Type(_, ty) = &mut signature.output {
            **ty = normalize_trait_type(ty, implementation)?;
        }
    }
    if let Some(attribute) = method
        .attrs
        .iter()
        .find(|attr| attr.path().is_ident("rils_return"))
    {
        let ty: Type = attribute.parse_args()?;
        signature.output = syn::parse_quote!(-> #ty);
    }
    let signature = signature
        .to_token_stream()
        .to_string()
        .replace("std :: fmt", "core :: fmt")
        .replace(" (", "(")
        .replace(" < ", "<")
        .replace(" >", ">")
        .replace("& self", "&self")
        .replace("& mut self", "&mut self")
        .replace("& mut", "&mut");
    source.push_str(&format!("    {signature} {{}}\n"));
    Ok(())
}

struct TraitTypeNormalizer<'a> {
    implementation: &'a ItemImpl,
}

impl Fold for TraitTypeNormalizer<'_> {
    fn fold_type(&mut self, ty: Type) -> Type {
        if let Type::Path(path) = &ty {
            let associated = if let Some(qself) = &path.qself {
                matches!(qself.ty.as_ref(), Type::Path(base) if base.path.is_ident("Self"))
                    .then(|| path.path.segments.last().map(|segment| &segment.ident))
                    .flatten()
            } else if path.path.segments.len() == 2
                && path
                    .path
                    .segments
                    .first()
                    .is_some_and(|segment| segment.ident == "Self")
            {
                path.path.segments.last().map(|segment| &segment.ident)
            } else {
                None
            };
            if let Some(associated) = associated
                && let Some(value) = self
                    .implementation
                    .items
                    .iter()
                    .find_map(|item| match item {
                        ImplItem::Type(item) if item.ident == *associated => Some(&item.ty),
                        _ => None,
                    })
            {
                return self.fold_type(value.clone());
            }
        }
        let mut ty = syn::fold::fold_type(self, ty);
        if let Type::Path(path) = &mut ty
            && path.qself.is_none()
        {
            let full = path
                .path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>()
                .join("::");
            let mapped = match full.as_str() {
                "std::option::Option" | "core::option::Option" => Some("Option"),
                "std::result::Result" | "core::result::Result" => Some("Result"),
                "std::vec::Vec" | "alloc::vec::Vec" => Some("Vec"),
                "std::string::String" | "alloc::string::String" => Some("string"),
                _ => None,
            };
            if let Some(mapped) = mapped {
                let mut last = path
                    .path
                    .segments
                    .last()
                    .expect("type path segment")
                    .clone();
                last.ident = syn::parse_str(mapped).expect("mapped Rils type name");
                path.path = syn::parse_quote!(#last);
            }
        }
        ty
    }
}

fn normalize_trait_type(ty: &Type, implementation: &ItemImpl) -> syn::Result<Type> {
    Ok(TraitTypeNormalizer { implementation }.fold_type(ty.clone()))
}

fn public_fields(item: &ItemStruct) -> Vec<&syn::Field> {
    match &item.fields {
        Fields::Named(fields) => fields
            .named
            .iter()
            .filter(|field| matches!(field.vis, syn::Visibility::Public(_)))
            .collect(),
        _ => Vec::new(),
    }
}

fn opaque_native(item: &ItemStruct) -> bool {
    match &item.fields {
        Fields::Unit => false,
        Fields::Unnamed(_) => true,
        Fields::Named(fields) => fields
            .named
            .iter()
            .any(|field| !matches!(field.vis, syn::Visibility::Public(_))),
    }
}

fn rils_field_type(ty: &Type) -> syn::Result<String> {
    match ty {
        Type::Macro(value) if value.mac.path.is_ident("rils_type") => {
            let inner: Type = syn::parse2(value.mac.tokens.clone())?;
            rils_field_type(&inner)
        }
        Type::Path(value) if value.qself.is_none() => {
            let segments = &value.path.segments;
            let last = segments
                .last()
                .ok_or_else(|| Error::new_spanned(ty, "empty field type"))?;
            if segments
                .iter()
                .take(segments.len() - 1)
                .any(|segment| !matches!(segment.arguments, PathArguments::None))
            {
                return Err(Error::new_spanned(
                    ty,
                    "only the final field type segment may have type arguments",
                ));
            }
            let full = segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect::<Vec<_>>()
                .join("::");
            let name = match full.as_str() {
                "String" | "std::string::String" | "alloc::string::String" => "string",
                "std::option::Option" => "Option",
                "std::result::Result" => "Result",
                "std::vec::Vec" => "Vec",
                "std::collections::VecDeque" => "VecDeque",
                "std::collections::HashMap" => "HashMap",
                "std::collections::HashSet" => "HashSet",
                "std::collections::BTreeMap" => "BTreeMap",
                "std::collections::BTreeSet" => "BTreeSet",
                _ => full.as_str(),
            };
            let arguments = match &last.arguments {
                PathArguments::None => Vec::new(),
                PathArguments::AngleBracketed(args) => args
                    .args
                    .iter()
                    .map(|arg| match arg {
                        GenericArgument::Type(ty) => rils_field_type(ty),
                        _ => Err(Error::new_spanned(
                            arg,
                            "Rils fields only support type arguments",
                        )),
                    })
                    .collect::<syn::Result<Vec<_>>>()?,
                _ => return Err(Error::new_spanned(ty, "unsupported field type arguments")),
            };
            if arguments.is_empty() {
                Ok(name.to_owned())
            } else {
                Ok(format!("{name}<{}>", arguments.join(", ")))
            }
        }
        Type::Tuple(tuple) => {
            let fields = tuple
                .elems
                .iter()
                .map(rils_field_type)
                .collect::<syn::Result<Vec<_>>>()?;
            let trailing = if fields.len() == 1 { "," } else { "" };
            Ok(format!("({}{trailing})", fields.join(", ")))
        }
        Type::Array(array) => {
            let element = rils_field_type(&array.elem)?;
            let length = array.len.to_token_stream().to_string();
            Ok(format!("[{element}; {length}]"))
        }
        Type::Paren(value) => rils_field_type(&value.elem),
        Type::Group(value) => rils_field_type(&value.elem),
        Type::Reference(_) => Err(Error::new_spanned(
            ty,
            "Rils struct fields cannot directly contain references",
        )),
        _ => Err(Error::new_spanned(
            ty,
            "unsupported public Rils struct field type",
        )),
    }
}

pub(super) fn expand_source(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => match definition.source() {
            Ok(source) => quote!(#source).into(),
            Err(error) => error.into_compile_error().into(),
        },
        Err(error) => error.into_compile_error().into(),
    }
}

pub(super) fn expand_metadata(path: Path, module: ItemMod) -> TokenStream {
    let definition = match Definition::parse(path, module) {
        Ok(value) => value,
        Err(error) => return error.into_compile_error().into(),
    };
    match metadata_tokens(&definition) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

fn exported_trait_methods(
    definition: &Definition,
) -> impl Iterator<Item = (&ImplItemFn, &ItemImpl)> {
    definition.exported_impls.iter().flat_map(|implementation| {
        implementation
            .items
            .iter()
            .filter_map(move |member| match member {
                ImplItem::Fn(method) => Some((method, implementation)),
                _ => None,
            })
    })
}

pub(super) fn expand_trait_impls(path: Path, module: ItemMod) -> TokenStream {
    match Definition::parse(path, module) {
        Ok(definition) => {
            let name = mapped_primitive::mapping(&definition.item)
                .expect("validated mapping")
                .map(|mapping| mapping.name)
                .unwrap_or_else(|| definition.item.ident.to_string());
            let (type_name, _) = super::declaration_identity(&definition.path, &name);
            let implementations =
                super::trait_impls::tokens(&type_name, &definition.traits, &definition.trait_impls);
            quote!(pub const TRAIT_IMPLS: &[crate::BuiltinTraitImpl] = #implementations;).into()
        }
        Err(error) => error.into_compile_error().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_struct_storage_stays_hidden_and_methods_export() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                pub struct Range<T> { current: T, end: T }
                impl<T> Range<T> {
                    #[export_rils]
                    pub fn new() -> Self { loop {} }
                    #[export_rils]
                    pub fn next(&mut self) -> Option<T> { loop {} }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::range), module).unwrap();
        let source = definition.source().unwrap();
        assert!(source.contains("pub struct Range<T>;"));
        assert!(source.contains("#[compiler_internal]\npub struct Range<T>;"));
        assert!(source.contains("fn new() -> Self"));
        assert!(source.contains("fn next(&mut self) -> Option<T>"));
        assert!(!source.contains("current"));
        assert!(metadata_tokens(&definition).is_ok());
    }

    #[test]
    fn trait_impl_exports_its_identity_and_associated_type() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                #[rils_struct]
                #[rils_layout(independent)]
                pub struct Iter<T>(std::vec::IntoIter<T>);
                #[rils_impl]
                impl<T> std::iter::Iterator for Iter<T> {
                    type Item = T;
                    fn next(&mut self) -> std::option::Option<Self::Item> {
                        self.0.next()
                    }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::iter), module).unwrap();
        let source = definition.source().unwrap();
        assert!(source.contains("impl<T> Iterator for Iter<T>"));
        assert!(source.contains("type Item = T;"));
        assert!(source.contains("fn next(&mut self) -> Option<T>"));
        let tokens = rils_syntax::lex(&source).unwrap();
        rils_syntax::parser::parse_builtin_declarations(tokens).unwrap();
        let metadata = metadata_tokens(&definition).unwrap().to_string();
        assert!(metadata.contains("TypePattern :: Option"));
        assert!(metadata.contains("TypePattern :: Generic"));
        assert!(metadata.contains("trait_name : Some (\"Iterator\")"));
    }

    #[test]
    fn trait_impl_rejects_return_override() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                #[rils_struct]
                #[rils_layout(independent)]
                pub struct Iter<T>(std::vec::IntoIter<T>);
                #[rils_impl]
                impl<T> std::iter::Iterator for Iter<T> {
                    type Item = T;
                    #[rils_return(Option<T>)]
                    fn next(&mut self) -> std::option::Option<Self::Item> {
                        self.0.next()
                    }
                }
            }
        };
        let error = Definition::parse(syn::parse_quote!(core::iter), module)
            .err()
            .expect("trait return override must be rejected");
        assert!(error.to_string().contains("remove #[rils_return]"));
    }

    #[test]
    fn into_iterator_impl_exports_the_rils_associated_type() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                #[rils_struct]
                #[rils_layout(independent)]
                pub struct Vec<T>(std::vec::Vec<T>);
                #[rils_impl]
                impl<T> std::iter::IntoIterator for Vec<T> {
                    type Item = T;
                    type IntoIter = Iter<T>;
                    fn into_iter(self) -> Self::IntoIter { loop {} }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::vec), module).unwrap();
        let source = definition.source().unwrap();
        assert!(source.contains("impl<T> IntoIterator for Vec<T>"));
        assert!(source.contains("type IntoIter = Iter<T>;"));
        assert!(source.contains("type Item = T;"));
        assert!(source.contains("fn into_iter(self) -> Iter<T>"));
        let tokens = rils_syntax::lex(&source).unwrap();
        rils_syntax::parser::parse_builtin_declarations(tokens).unwrap();
        let metadata = metadata_tokens(&definition).unwrap().to_string();
        assert!(metadata.contains("TypePattern :: Named"));
        assert!(metadata.contains("path : \"Iter\""));
    }

    #[test]
    fn public_fields_are_exported_with_rils_types() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                pub struct Record<T> {
                    /// An integer value.
                    pub value: rils_type![i32],
                    pub text: std::string::String,
                    pub optional: std::option::Option<T>,
                    hidden: T,
                }
                impl<T> Record<T> {
                    #[export_rils]
                    pub fn new(value: i32, text: String) -> Self { loop {} }
                }
            }
        };
        let definition = Definition::parse(syn::parse_quote!(core::record), module).unwrap();
        let source = definition.source().unwrap();
        assert!(source.contains("pub value: i32,"));
        assert!(source.contains("pub text: string,"));
        assert!(source.contains("pub optional: Option<T>,"));
        let metadata = metadata_tokens(&definition).unwrap().to_string();
        assert!(
            metadata.contains("TypePattern :: Generic (\"T\")"),
            "{metadata}"
        );
        assert!(!source.contains("hidden:"));
        assert!(source.contains("#[compiler_internal]\npub struct Record<T>"));
        assert!(source.contains("/// An integer value."));
        let tokens = rils_syntax::lex(&source).unwrap();
        rils_syntax::parser::parse_builtin_declarations(tokens).unwrap();
        let metadata = metadata_tokens(&definition).unwrap().to_string();
        assert!(metadata.contains("name : \"value\""));
        assert!(metadata.contains("name : \"text\""));
        assert!(metadata.contains("name : \"optional\""));
        assert!(!metadata.contains("name : \"hidden\""));
    }

    #[test]
    fn public_tuple_fields_are_rejected() {
        let module: ItemMod = syn::parse_quote! {
            mod native {
                pub struct Record(pub i32);
                impl Record {
                    #[export_rils]
                    pub fn new(value: i32) -> Self { Self(value) }
                }
            }
        };
        assert!(Definition::parse(syn::parse_quote!(core::record), module).is_err());
    }
}
