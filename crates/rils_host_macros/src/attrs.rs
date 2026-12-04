use syn::{Attribute, Error, Expr, ExprLit, ExprPath, Lit, Path, Result, Token, parse_quote};

pub(crate) struct ContainerAttrs {
    pub(crate) name: Option<String>,
    pub(crate) crate_path: Path,
}

pub(crate) struct FieldAttrs {
    pub(crate) rename: Option<String>,
}

pub(crate) fn parse_container_attrs(attrs: &[Attribute]) -> Result<ContainerAttrs> {
    let mut name: Option<String> = None;
    let mut crate_path: Option<Path> = None;

    for attr in attrs {
        if !attr.path().is_ident("rils") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                if name.is_some() {
                    return Err(meta.error("duplicate `#[rils(name = ...)]` attribute"));
                }
                let value = meta.value()?;
                let lit: Lit = value.parse()?;
                let Lit::Str(s) = lit else {
                    return Err(Error::new_spanned(
                        lit,
                        "`#[rils(name = ...)]` expects a string literal",
                    ));
                };
                let parsed = s.value();
                if parsed.trim().is_empty() {
                    return Err(Error::new_spanned(
                        s,
                        "`#[rils(name = ...)]` cannot be empty",
                    ));
                }
                name = Some(parsed);
                Ok(())
            } else if meta.path.is_ident("crate") {
                if crate_path.is_some() {
                    return Err(meta.error("duplicate `#[rils(crate = ...)]` attribute"));
                }
                let value = meta.value()?;
                let expr: Expr = value.parse()?;
                let parsed = match expr {
                    Expr::Path(ExprPath {
                        path, qself: None, ..
                    }) => path,
                    Expr::Lit(ExprLit {
                        lit: Lit::Str(s), ..
                    }) => s.parse::<Path>()?,
                    other => {
                        return Err(Error::new_spanned(
                            other,
                            "`#[rils(crate = ...)]` expects a module path or path string literal",
                        ));
                    }
                };
                crate_path = Some(parsed);
                Ok(())
            } else {
                Err(meta.error(
                    "unsupported `#[rils(...)]` container attribute; expected `name` or `crate`",
                ))
            }
        })?;
    }

    Ok(ContainerAttrs {
        name,
        crate_path: crate_path.unwrap_or_else(|| parse_quote!(::rils)),
    })
}

pub(crate) fn parse_field_attrs(attrs: &[Attribute]) -> Result<FieldAttrs> {
    let mut rename: Option<String> = None;

    for attr in attrs {
        if !attr.path().is_ident("rils") {
            continue;
        }
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("rename") {
                if rename.is_some() {
                    return Err(meta.error("duplicate `#[rils(rename = ...)]` attribute"));
                }
                let value = meta.value()?;
                let lit: Lit = value.parse()?;
                let Lit::Str(s) = lit else {
                    return Err(Error::new_spanned(
                        lit,
                        "`#[rils(rename = ...)]` expects a string literal",
                    ));
                };
                let parsed = s.value();
                if parsed.trim().is_empty() {
                    return Err(Error::new_spanned(
                        s,
                        "`#[rils(rename = ...)]` cannot be empty",
                    ));
                }
                rename = Some(parsed);
                Ok(())
            } else {
                let _ = meta.input.peek(Token![=]);
                Err(meta.error("unsupported `#[rils(...)]` field attribute; expected `rename`"))
            }
        })?;
    }

    Ok(FieldAttrs { rename })
}
