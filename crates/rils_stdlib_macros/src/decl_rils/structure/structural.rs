//! Structural sequence identities, separate from nominal Rust wrapper names.
use super::*;

pub(super) struct Mapping {
    target: Type,
    element: syn::Ident,
    length: Option<syn::Ident>,
}

pub(super) fn mapping(item: &ItemStruct) -> syn::Result<Option<Mapping>> {
    let mut attributes = item
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("rils_target"));
    let Some(attribute) = attributes.next() else {
        return Ok(None);
    };
    if attributes.next().is_some() {
        return Err(Error::new_spanned(
            item,
            "duplicate structural target mapping",
        ));
    }
    if storage::kind(item)? != Some(storage::Kind::Sequence)
        || mapped_primitive::mapping(item)?.is_some()
        || !public_fields(item).is_empty()
    {
        return Err(Error::new_spanned(
            item,
            "structural target requires private sequence storage",
        ));
    }
    let target: Type = attribute.parse_args()?;
    let (element, length) = match &target {
        Type::Array(array) => {
            let syn::Expr::Path(length) = &array.len else {
                return Err(Error::new_spanned(
                    &array.len,
                    "structural array length must bind a const parameter",
                ));
            };
            let Some(length) = length.path.get_ident() else {
                return Err(Error::new_spanned(
                    length,
                    "expected a const parameter name",
                ));
            };
            (array.elem.as_ref(), Some(length.clone()))
        }
        Type::Slice(slice) => (slice.elem.as_ref(), None),
        _ => {
            return Err(Error::new_spanned(
                &target,
                "structural sequence target must be [T; N] or [T]",
            ));
        }
    };
    let parameters = storage::language_parameters(item)?;
    let [parameter] = parameters.as_slice() else {
        return Err(Error::new_spanned(
            item,
            "structural sequence needs one element parameter",
        ));
    };
    if !matches!(element, Type::Path(path) if path.path.is_ident(parameter))
        || length.as_ref() == Some(parameter)
        || storage::element_type(item)?.to_token_stream().to_string()
            != element.to_token_stream().to_string()
    {
        return Err(Error::new_spanned(
            &target,
            "structural target must use the declared storage element and a distinct length parameter",
        ));
    }
    Ok(Some(Mapping {
        target,
        element: parameter.clone(),
        length,
    }))
}

impl Mapping {
    pub(super) fn identity(&self) -> &'static str {
        if self.length.is_some() {
            "array"
        } else {
            "slice"
        }
    }

    pub(super) fn tokens(&self) -> proc_macro2::TokenStream {
        let element = self.element.to_string();
        if let Some(length) = &self.length {
            let length = length.to_string();
            quote!(rils_stdlib::storage::StructuralSequence::Array { element: #element, length: #length })
        } else {
            quote!(rils_stdlib::storage::StructuralSequence::Slice { element: #element })
        }
    }

    pub(super) fn target(&self) -> String {
        self.target.to_token_stream().to_string()
    }

    pub(super) fn name(&self) -> String {
        let element = &self.element;
        match &self.length {
            Some(length) => format!("[{element}; {length}]"),
            None => format!("[{element}]"),
        }
    }

    pub(super) fn generics(&self, mut generics: syn::Generics) -> syn::Generics {
        if let Some(length) = &self.length {
            generics
                .params
                .push(syn::parse_quote!(const #length: usize));
        }
        generics
    }
}

pub(super) fn validate(definition: &Definition) -> syn::Result<()> {
    let Some(mapping) = mapping(&definition.item)? else {
        return Ok(());
    };
    for method in definition
        .methods
        .iter()
        .chain(exported_trait_methods(definition).map(|(method, _)| method))
    {
        let Some(receiver) = method.sig.receiver() else {
            return Err(Error::new_spanned(
                method,
                "structural sequence mappings cannot export constructors",
            ));
        };
        if mapping.length.is_none()
            && (receiver.reference.is_none() || receiver.mutability.is_some())
        {
            return Err(Error::new_spanned(
                method,
                "unsized slice mappings only support shared borrowed receivers",
            ));
        }
        if mapping.length.is_none() {
            let result = method
                .attrs
                .iter()
                .find(|attr| attr.path().is_ident("rils_return"))
                .map(|attr| attr.parse_args::<Type>())
                .transpose()?;
            let result = result.as_ref().or(match &method.sig.output {
                ReturnType::Type(_, ty) => Some(ty.as_ref()),
                _ => None,
            });
            if result.is_some_and(|ty| owns_slice(ty, &definition.item.ident))
                || method.sig.inputs.iter().any(|argument| {
                    matches!(argument,
                    FnArg::Typed(argument) if owns_slice(&argument.ty, &definition.item.ident))
                })
            {
                return Err(Error::new_spanned(
                    method,
                    "unsized slice values must remain behind references",
                ));
            }
        }
        if let Some(length) = &mapping.length
            && method
                .sig
                .generics
                .params
                .iter()
                .any(|parameter| match parameter {
                    syn::GenericParam::Type(parameter) => parameter.ident == *length,
                    syn::GenericParam::Const(parameter) => parameter.ident == *length,
                    _ => false,
                })
        {
            return Err(Error::new_spanned(
                method,
                "method parameter shadows the structural array length",
            ));
        }
    }
    Ok(())
}

fn owns_slice(ty: &Type, wrapper: &syn::Ident) -> bool {
    match ty {
        Type::Reference(_) => false,
        Type::Slice(_) => true,
        Type::Array(array) => owns_slice(&array.elem, wrapper),
        Type::Tuple(tuple) => tuple.elems.iter().any(|ty| owns_slice(ty, wrapper)),
        Type::Paren(ty) => owns_slice(&ty.elem, wrapper),
        Type::Group(ty) => owns_slice(&ty.elem, wrapper),
        Type::Path(path) => path.path.segments.last().is_some_and(|segment| {
            // Associated backend output types are mapped by the language signature.
            if path.path.segments.len() == 1
                && (segment.ident == "Self" || segment.ident == *wrapper)
            {
                return true;
            }
            matches!(&segment.arguments, PathArguments::AngleBracketed(arguments)
                if arguments.args.iter().any(|argument| matches!(argument,
                    GenericArgument::Type(ty) if owns_slice(ty, wrapper))))
        }),
        _ => false,
    }
}
