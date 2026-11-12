//! Parse context-entry policies from trusted language declarations.
use proc_macro2::TokenStream;
use quote::quote;
use rils_syntax::ast::Attribute;

#[derive(Default)]
pub(crate) struct Entry {
    enabled: bool,
    macro_name: Option<String>,
    arity: Option<(usize, usize)>,
    format: Option<usize>,
    output: bool,
}

impl Entry {
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn attribute(&mut self, attribute: &Attribute) -> syn::Result<bool> {
        let args = &attribute.arguments;
        let invalid = || {
            syn::Error::new(
                proc_macro2::Span::call_site(),
                "invalid or duplicate entry policy",
            )
        };
        match attribute.path.as_slice() {
            [name] if name == "entry" && args.is_empty() && !self.enabled => self.enabled = true,
            [name]
                if name == "native_macro"
                    && self.macro_name.is_none()
                    && args.len() == 1
                    && args[0].len() == 1 =>
            {
                self.macro_name = Some(args[0][0].clone());
            }
            [name]
                if name == "arity"
                    && self.arity.is_none()
                    && args.len() == 2
                    && args.iter().all(|arg| arg.len() == 1) =>
            {
                let min = args[0][0].parse::<usize>().map_err(|_| invalid())?;
                let max = if args[1][0] == "unbounded" {
                    usize::MAX
                } else {
                    args[1][0].parse().map_err(|_| invalid())?
                };
                if min > max {
                    return Err(invalid());
                }
                self.arity = Some((min, max));
            }
            [name]
                if name == "format_args"
                    && self.format.is_none()
                    && args.len() == 1
                    && args[0].len() == 1 =>
            {
                self.format = Some(args[0][0].parse().map_err(|_| invalid())?);
            }
            [name] if name == "output" && args.is_empty() && !self.output => self.output = true,
            [name]
                if matches!(
                    name.as_str(),
                    "entry" | "native_macro" | "arity" | "format_args" | "output"
                ) =>
            {
                return Err(invalid());
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub(crate) fn tokens(&self, parameters: usize, variadic: bool) -> syn::Result<TokenStream> {
        if !self.enabled {
            if self.macro_name.is_some()
                || self.arity.is_some()
                || self.format.is_some()
                || self.output
            {
                return Err(syn::Error::new(
                    proc_macro2::Span::call_site(),
                    "entry policy requires #[entry]",
                ));
            }
            return Ok(quote!(None));
        }
        let (min, max) = self.arity.unwrap_or(if variadic {
            (0, usize::MAX)
        } else {
            (parameters, parameters)
        });
        if self.format.is_some_and(|index| index >= max) {
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                "format position exceeds entry arity",
            ));
        }
        if !variadic && (min != parameters || max != parameters) {
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                "entry arity conflicts with its fixed signature",
            ));
        }
        // The macro executes on the host; an unbounded arity belongs to the target.
        let max = if max == usize::MAX {
            quote!(usize::MAX)
        } else {
            quote!(#max)
        };
        let format = self
            .format
            .map_or_else(|| quote!(None), |index| quote!(Some(#index)));
        let macro_definition = self.macro_name.as_ref().map_or_else(|| quote!(None), |name| {
            let binding = format!("#rils_native_{name}");
            quote!(Some(rils_syntax::macros::NativeMacroDefinition { name: #name, target: #binding, min_arity: #min, max_arity: #max, format: #format }))
        });
        let output = self.output;
        Ok(
            quote!(Some(crate::BuiltinEntry { macro_definition: #macro_definition, min_arity: #min, max_arity: #max, format: #format, output: #output })),
        )
    }
}

#[cfg(test)]
#[path = "../tests/unit/entry.rs"]
mod tests;
