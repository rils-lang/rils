//! Resolve cursor outputs from the complete declaration set before generating calls.
use std::collections::BTreeMap;

use super::*;

#[derive(Default)]
pub(crate) struct Catalog {
    declarations: BTreeMap<String, Declaration>,
}

struct Declaration {
    parameters: Vec<syn::Ident>,
    item: Type,
}

impl Catalog {
    pub(crate) fn from_modules(modules: &[(Path, ItemMod)]) -> syn::Result<Self> {
        let mut catalog = Self::default();
        for (path, module) in modules {
            catalog.add_module(path, module)?;
        }
        Ok(catalog)
    }

    /// A type callback already carries the selected declaration's full path.
    pub(crate) fn from_definition(path: &Path, module: &ItemMod) -> syn::Result<Self> {
        let mut catalog = Self::default();
        if let Some((_, items)) = &module.content {
            for item in items {
                match item {
                    Item::Struct(item) => catalog.add_declaration(path, item)?,
                    Item::Mod(context) if context.ident == "__rils_cursor_declarations" => {
                        let namespace = context
                            .attrs
                            .iter()
                            .find(|attribute| attribute.path().is_ident("rils_cursor_namespace"))
                            .ok_or_else(|| {
                                Error::new_spanned(
                                    context,
                                    "cursor context requires its declaration namespace",
                                )
                            })?
                            .parse_args::<Path>()?;
                        catalog.add_module(&namespace, context)?;
                    }
                    _ => {}
                }
            }
        }
        Ok(catalog)
    }

    pub(crate) fn add_module(&mut self, path: &Path, module: &ItemMod) -> syn::Result<()> {
        for declaration in super::super::super::export_module::native_declarations(path, module)? {
            let super::super::super::export_module::NativeDeclaration::Type { path, module } =
                declaration
            else {
                continue;
            };
            let Some((_, items)) = &module.content else {
                continue;
            };
            for item in items {
                let Item::Struct(item) = item else {
                    continue;
                };
                self.add_declaration(&path, item)?;
            }
        }
        Ok(())
    }

    fn add_declaration(&mut self, path: &Path, item: &ItemStruct) -> syn::Result<()> {
        if storage::kind(item)? != Some(storage::Kind::Cursor) {
            return Ok(());
        }
        let (name, _) = super::super::super::declaration_identity(path, &item.ident.to_string());
        if self
            .declarations
            .insert(
                name,
                Declaration {
                    parameters: storage::language_parameters(item)?,
                    item: storage::element_type(item)?,
                },
            )
            .is_some()
        {
            return Err(Error::new_spanned(item, "duplicate cursor declaration"));
        }
        Ok(())
    }

    pub(crate) fn item_type(&self, ty: &Type) -> Option<Type> {
        let Type::Path(path) = ty else {
            return None;
        };
        if path.qself.is_some() {
            return None;
        }
        let name = path
            .path
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect::<Vec<_>>()
            .join("::");
        let declaration = self.declarations.get(&name)?;
        let PathArguments::AngleBracketed(arguments) = &path.path.segments.last()?.arguments else {
            return None;
        };
        let arguments = arguments
            .args
            .iter()
            .map(|argument| match argument {
                GenericArgument::Type(ty) => Some(ty.clone()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        if arguments.len() != declaration.parameters.len() {
            return None;
        }
        Some(
            Substitute {
                parameters: &declaration.parameters,
                arguments: &arguments,
            }
            .fold_type(declaration.item.clone()),
        )
    }
}

struct Substitute<'a> {
    parameters: &'a [syn::Ident],
    arguments: &'a [Type],
}

impl Fold for Substitute<'_> {
    fn fold_type(&mut self, ty: Type) -> Type {
        if let Type::Path(path) = &ty
            && path.qself.is_none()
            && let Some(index) = self
                .parameters
                .iter()
                .position(|parameter| path.path.is_ident(parameter))
        {
            return self.arguments[index].clone();
        }
        syn::fold::fold_type(self, ty)
    }
}
