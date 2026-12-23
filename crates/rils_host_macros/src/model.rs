use std::collections::HashSet;

use syn::{Data, DeriveInput, Error, Fields, GenericParam, Generics, Ident, Path, Result, Type};

use crate::attrs::{parse_container_attrs, parse_field_attrs};

pub(crate) struct StructSpec {
    pub(crate) ident: Ident,
    pub(crate) generics: Generics,
    pub(crate) rils_name: String,
    pub(crate) crate_path: Path,
    pub(crate) fields: FieldsKind,
}

pub(crate) enum FieldsKind {
    Unit,
    Named(Vec<FieldSpec>),
}

pub(crate) struct FieldSpec {
    pub(crate) ident: Ident,
    pub(crate) rils_name: String,
    pub(crate) ty: Type,
}

impl StructSpec {
    pub(crate) fn parse(input: &DeriveInput) -> Result<Self> {
        let Data::Struct(data_struct) = &input.data else {
            return Err(Error::new_spanned(
                &input.ident,
                "Rils struct derives only support `struct` declarations",
            ));
        };

        for param in &input.generics.params {
            if let GenericParam::Lifetime(lt) = param {
                return Err(Error::new_spanned(
                    lt,
                    "Rils struct derives do not support lifetime parameters; use owned fields or `RefStr`",
                ));
            }
        }

        let container = parse_container_attrs(&input.attrs)?;
        let rils_name = container.name.unwrap_or_else(|| input.ident.to_string());

        let fields = match &data_struct.fields {
            Fields::Unit => FieldsKind::Unit,
            Fields::Named(named) => {
                let mut seen = HashSet::with_capacity(named.named.len());
                let mut specs = Vec::with_capacity(named.named.len());
                for field in &named.named {
                    let ident = field.ident.clone().ok_or_else(|| {
                        Error::new_spanned(field, "expected named field in struct")
                    })?;
                    let field_attrs = parse_field_attrs(&field.attrs)?;
                    let rils_field_name = field_attrs
                        .rename
                        .unwrap_or_else(|| strip_raw_ident(&ident.to_string()));
                    if !seen.insert(rils_field_name.clone()) {
                        return Err(Error::new_spanned(
                            field,
                            format!("duplicate Rils field name `{rils_field_name}`"),
                        ));
                    }
                    specs.push(FieldSpec {
                        ident,
                        rils_name: rils_field_name,
                        ty: field.ty.clone(),
                    });
                }
                FieldsKind::Named(specs)
            }
            Fields::Unnamed(unnamed) => {
                return Err(Error::new_spanned(
                    unnamed,
                    "Rils structs do not support tuple structs; use a named-field struct or unit struct",
                ));
            }
        };

        Ok(Self {
            ident: input.ident.clone(),
            generics: input.generics.clone(),
            rils_name,
            crate_path: container.crate_path,
            fields,
        })
    }

    pub(crate) fn type_param_idents(&self) -> Vec<&Ident> {
        self.generics
            .params
            .iter()
            .filter_map(|param| match param {
                GenericParam::Type(tp) => Some(&tp.ident),
                _ => None,
            })
            .collect()
    }
}

fn strip_raw_ident(name: &str) -> String {
    name.strip_prefix("r#").unwrap_or(name).to_owned()
}
