//! Reject source bodies that would depend on the consuming module's namespace.
//! This is a deliberately small lexical check, not a second name resolver.

use std::collections::HashSet;

use syn::{Error, Expr, FnArg, ImplItemFn, Pat, Path, Stmt, Type, fold::Fold};

pub(super) fn validate(method: &ImplItemFn, parameters: &[String]) -> syn::Result<()> {
    let mut check = Scope {
        names: vec![HashSet::from([String::from("self")])],
        parameters: parameters.iter().cloned().collect(),
        error: None,
    };
    for argument in &method.sig.inputs {
        if let FnArg::Typed(argument) = argument {
            check.binding(&argument.pat);
        }
    }
    check.fold_block(method.block.clone());
    check.error.map_or(Ok(()), Err)
}

struct Scope {
    names: Vec<HashSet<String>>,
    parameters: HashSet<String>,
    error: Option<Error>,
}

impl Scope {
    fn reject(&mut self, tokens: impl quote::ToTokens, message: &str) {
        if self.error.is_none() {
            self.error = Some(Error::new_spanned(tokens, message));
        }
    }

    fn absolute(path: &Path) -> bool {
        path.segments.len() > 1
            && path.segments.first().is_some_and(|segment| {
                let name = segment.ident.to_string();
                name == "core"
                    || name == "std"
                    || rils_syntax::types::Type::from_primitive_name(&name).is_some()
            })
    }

    fn external(&mut self, path: &Path) {
        if !Self::absolute(path) {
            self.reject(
                path,
                "source body non-local paths must be fully qualified with core:: or std::",
            );
        }
        self.fold_path(path.clone());
    }

    fn binding(&mut self, pattern: &Pat) {
        match pattern {
            Pat::Ident(pattern) if pattern.subpat.is_none() => {
                self.names
                    .last_mut()
                    .expect("scope")
                    .insert(pattern.ident.to_string());
            }
            Pat::Type(pattern) => {
                self.fold_type(*pattern.ty.clone());
                self.binding(&pattern.pat);
            }
            Pat::Tuple(pattern) => {
                for item in &pattern.elems {
                    self.binding(item);
                }
            }
            Pat::TupleStruct(pattern) => {
                self.external(&pattern.path);
                for item in &pattern.elems {
                    self.binding(item);
                }
            }
            Pat::Struct(pattern) => {
                self.external(&pattern.path);
                for field in &pattern.fields {
                    self.binding(&field.pat);
                }
            }
            Pat::Path(pattern) => self.external(&pattern.path),
            Pat::Reference(pattern) => self.binding(&pattern.pat),
            Pat::Paren(pattern) => self.binding(&pattern.pat),
            Pat::Slice(pattern) => {
                for item in &pattern.elems {
                    self.binding(item);
                }
            }
            Pat::Wild(_) | Pat::Lit(_) | Pat::Rest(_) => {}
            _ => self.reject(pattern, "unsupported source body binding pattern"),
        }
    }
}

impl Fold for Scope {
    fn fold_block(&mut self, mut block: syn::Block) -> syn::Block {
        self.names.push(HashSet::new());
        for statement in &mut block.stmts {
            match statement {
                Stmt::Local(local) => {
                    if let Some(initializer) = &mut local.init {
                        *initializer.expr = self.fold_expr(*initializer.expr.clone());
                        if initializer.diverge.is_some() {
                            self.reject(&*local, "source bodies do not support let-else bindings");
                        }
                    }
                    self.binding(&local.pat);
                }
                Stmt::Expr(expression, _) => {
                    *expression = self.fold_expr(expression.clone());
                }
                Stmt::Item(_) | Stmt::Macro(_) => self.reject(
                    &*statement,
                    "source bodies do not support local items or macros",
                ),
            }
        }
        self.names.pop();
        block
    }

    fn fold_expr(&mut self, expression: Expr) -> Expr {
        match expression {
            Expr::ForLoop(mut expression) => {
                expression.expr = Box::new(self.fold_expr(*expression.expr));
                self.names.push(HashSet::new());
                self.binding(&expression.pat);
                expression.body = self.fold_block(expression.body);
                self.names.pop();
                Expr::ForLoop(expression)
            }
            Expr::Match(mut expression) => {
                expression.expr = Box::new(self.fold_expr(*expression.expr));
                for arm in &mut expression.arms {
                    self.names.push(HashSet::new());
                    if let Pat::Ident(pattern) = &arm.pat
                        && pattern
                            .ident
                            .to_string()
                            .chars()
                            .next()
                            .is_some_and(char::is_uppercase)
                    {
                        self.reject(
                            pattern,
                            "source body unit variants must use fully qualified core::/std:: paths",
                        );
                    }
                    self.binding(&arm.pat);
                    if let Some((_, guard)) = &mut arm.guard {
                        **guard = self.fold_expr(*guard.clone());
                    }
                    *arm.body = self.fold_expr(*arm.body.clone());
                    self.names.pop();
                }
                Expr::Match(expression)
            }
            Expr::Struct(expression) => {
                self.external(&expression.path);
                syn::fold::fold_expr(self, Expr::Struct(expression))
            }
            expression @ (Expr::Closure(_)
            | Expr::Macro(_)
            | Expr::Let(_)
            | Expr::Async(_)
            | Expr::Const(_)
            | Expr::Unsafe(_)) => {
                self.reject(&expression,
                    "source bodies do not support closures, macros, conditional bindings or special blocks");
                expression
            }
            expression => syn::fold::fold_expr(self, expression),
        }
    }

    fn fold_expr_path(&mut self, expression: syn::ExprPath) -> syn::ExprPath {
        let local = expression.qself.is_none()
            && expression.path.get_ident().is_some_and(|name| {
                self.names
                    .iter()
                    .rev()
                    .any(|scope| scope.contains(&name.to_string()))
            });
        if !local {
            self.external(&expression.path);
        }
        syn::fold::fold_expr_path(self, expression)
    }

    fn fold_type(&mut self, ty: Type) -> Type {
        match &ty {
            Type::Path(path) => {
                let simple = path.qself.is_none()
                    && path.path.get_ident().is_some_and(|name| {
                        let name = name.to_string();
                        self.parameters.contains(&name)
                            || name == "Self"
                            || rils_syntax::types::Type::from_primitive_name(&name).is_some()
                    });
                if !simple && !Self::absolute(&path.path) {
                    self.reject(path,
                        "source body types must be primitives, declared generic parameters, Self, or fully qualified core::/std:: paths");
                }
            }
            Type::Reference(_)
            | Type::Tuple(_)
            | Type::Array(_)
            | Type::Slice(_)
            | Type::Paren(_)
            | Type::Group(_)
            | Type::BareFn(_)
            | Type::Infer(_) => {}
            _ => self.reject(&ty, "unsupported source body type annotation"),
        }
        syn::fold::fold_type(self, ty)
    }
}
