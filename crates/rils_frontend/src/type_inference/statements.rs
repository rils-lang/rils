//! Infer scoped statements and their explicit or inferred return types.

use super::*;

impl Inferencer<'_> {
    pub(super) fn statements(&mut self, statements: &[Stmt], returns: &mut Vec<Type>) -> Type {
        for statement in statements {
            self.declaration_types
                .collect_function_definition(statement, &self.module_path);
        }
        let mut result = Type::Unit;
        for statement in statements {
            result = self.statement(statement, returns);
            if !matches!(
                statement,
                Stmt::Expr {
                    terminated: false,
                    ..
                } | Stmt::Loop { .. }
                    | Stmt::While { .. }
                    | Stmt::WhileLet { .. }
                    | Stmt::For { .. }
            ) {
                result = Type::Unit;
            }
        }
        result
    }

    fn statement(&mut self, statement: &Stmt, returns: &mut Vec<Type>) -> Type {
        match statement {
            Stmt::Module {
                name,
                name_span,
                statements,
                ..
            } => {
                self.define_binding(
                    name,
                    *name_span,
                    Binding {
                        constructor: None,
                        ty: Type::Unknown,
                    },
                );
                if let Some(statements) = statements {
                    self.module_path.push(name.clone());
                    self.with_scope_value(|inferencer| inferencer.statements(statements, returns));
                    self.module_path.pop();
                }
                Type::Unit
            }
            Stmt::Use { imports, .. } => {
                for import in imports {
                    if import.kind == crate::ast::UseImportKind::Glob {
                        let prefix = format!("{}::", import.path.join("::"));
                        let mut bindings = self
                            .host_functions
                            .iter()
                            .filter_map(|(path, signature)| {
                                let name = path.strip_prefix(&prefix)?;
                                (!name.contains("::"))
                                    .then(|| (name.to_owned(), signature.as_type()))
                            })
                            .collect::<Vec<_>>();
                        for builtin in rils_builtins::BUILTINS.iter().filter(|builtin| {
                            builtin.path.starts_with(&prefix)
                                && !builtin.path[prefix.len()..].contains("::")
                        }) {
                            let name = builtin.path[prefix.len()..].to_owned();
                            let ty =
                                crate::standard_library::standard_function_signature(builtin.path)
                                    .map_or(Type::Unknown, |signature| signature.as_type());
                            bindings.push((name, ty));
                        }
                        let module = import.path.join("::");
                        for name in rils_builtins::builtin_module_members(&module) {
                            if let Some(ty) = crate::standard_library::standard_variant_type(
                                &format!("{module}::{name}"),
                            ) {
                                bindings.push(((*name).into(), ty));
                            }
                        }
                        if let Some(owner) =
                            rils_builtins::builtin(rils_builtins::resolve_builtin_import(&module))
                        {
                            for member in owner.members.iter().filter(|member| {
                                member.kind == rils_builtins::BuiltinMemberKind::Variant
                            }) {
                                if let Some(ty) = crate::standard_library::standard_variant_type(
                                    &format!("{module}::{}", member.name),
                                ) {
                                    bindings.push((member.name.into(), ty));
                                }
                            }
                        }
                        bindings.extend(
                            self.declaration_types
                                .imported_variants(&import.path, &self.module_path),
                        );
                        for (name, ty) in bindings {
                            let constructor =
                                self.imported_sum_constructor(&format!("{prefix}{name}"));
                            self.scopes
                                .last_mut()
                                .expect("scope exists")
                                .insert(name.clone(), Binding { constructor, ty });
                        }
                        continue;
                    }
                    let name = import.binding_name().expect("single use import");
                    let name_span = import.alias_span.unwrap_or(import.name_span);
                    let path_name = import.path.join("::");
                    let ty = self
                        .function_bindings
                        .external(name_span)
                        .map(|(_, ty)| ty.clone())
                        .or_else(|| {
                            self.declaration_types
                                .variant_value_type(&path_name, &self.module_path)
                        })
                        .or_else(|| {
                            self.declaration_types
                                .function(&path_name, &self.module_path)
                                .map(|function| function.signature)
                        })
                        .or_else(|| {
                            self.declaration_types
                                .imported_value_type(&self.module_path, &import.path)
                        })
                        .or_else(|| crate::standard_library::standard_variant_type(&path_name))
                        .unwrap_or(Type::Unknown);
                    self.define_binding(
                        name,
                        name_span,
                        Binding {
                            constructor: self.imported_sum_constructor(&path_name),
                            ty,
                        },
                    );
                }
                Type::Unit
            }
            Stmt::Let {
                pattern,
                type_annotation,
                initializer,
                else_branch,
                ..
            } => {
                let annotated_expected = type_annotation.as_ref().map(|ty| self.syntax_type(ty));
                let inferred = if matches!(initializer, Expr::Closure { .. })
                    && annotated_expected.is_some()
                {
                    self.infer_closure(initializer, annotated_expected.as_ref())
                } else {
                    self.expression(initializer, returns)
                };
                if let Some(expected) = &annotated_expected {
                    self.unify(&inferred, expected);
                    self.apply_expected_type(initializer, expected);
                }
                let ty = annotated_expected.unwrap_or(inferred);
                let resolved_ty = self.resolve_type(&ty);
                self.maybe_record_pattern_reborrow(initializer, pattern, &resolved_ty);
                if let Some(else_branch) = else_branch {
                    self.block(else_branch, returns);
                }
                let resolved_pat = self.patterns.resolved_pattern(&self.pattern_ids, pattern);
                if else_branch.is_none()
                    && let Some((name, name_span, mutable)) = resolved_pat.simple_binding()
                    && (mutable
                        || self
                            .declaration_types
                            .variant(name, &self.module_path)
                            .is_none())
                {
                    let name = name.to_owned();
                    self.define_binding(
                        &name,
                        name_span,
                        Binding {
                            constructor: None,
                            ty: ty.clone(),
                        },
                    );
                    if type_annotation.is_none() {
                        self.track_inferred_binding(
                            &name,
                            name_span,
                            initializer.span(),
                            Some(self.expression_ids.id(initializer)),
                        );
                        if !name.starts_with("#rils_") {
                            self.hint_sites.push(HintSite::Binding(name_span));
                        }
                    } else if !ty.is_type_witness() {
                        self.value_bindings
                            .push((name, name_span, initializer.span()));
                    }
                } else {
                    self.infer_pattern_with_hints(pattern, &ty, type_annotation.is_none());
                }
                Type::Unit
            }
            Stmt::Function {
                name,
                name_span,
                generic_parameters,
                parameters,
                return_type,
                body,
                ..
            } => {
                let bound_types = generic_parameters
                    .iter()
                    .filter(|parameter| !parameter.bounds.is_empty())
                    .map(|parameter| {
                        (
                            parameter.name.clone(),
                            Type::BoundVariable {
                                name: parameter.name.clone(),
                                bounds: parameter.bounds.clone(),
                            },
                        )
                    })
                    .collect::<HashMap<_, _>>();
                let parameter_types = parameters
                    .iter()
                    .map(|parameter| {
                        self.declaration_types.resolve_canonical(
                            &self
                                .optional_syntax_type(parameter.type_annotation.as_ref())
                                .substitute(&bound_types),
                        )
                    })
                    .collect::<Vec<_>>();
                let bounds = generic_parameters
                    .iter()
                    .map(|parameter| (parameter.name.clone(), parameter.bounds.clone()))
                    .collect();
                let declared_return = return_type.as_ref().map(|ty| {
                    self.syntax_type(&self.declaration_types.qualify_projections(
                        ty,
                        &bounds,
                        &self.module_path,
                    ))
                });
                let initial_return = declared_return.clone().unwrap_or_else(|| {
                    self.declaration_types
                        .function_by_definition(*name_span)
                        .and_then(|decl| match decl.signature {
                            Type::Function { return_type, .. } if *return_type != Type::Unknown => {
                                Some(*return_type)
                            }
                            _ => None,
                        })
                        .unwrap_or(Type::Unknown)
                });
                self.scopes.last_mut().expect("scope exists").insert(
                    name.clone(),
                    Binding {
                        constructor: None,
                        ty: Type::function(parameter_types.clone(), initial_return),
                    },
                );
                let resolved = self.with_scope_value(|inferencer| {
                    for parameter in generic_parameters {
                        inferencer.scopes.last_mut().expect("scope exists").insert(
                            parameter.name.clone(),
                            Binding {
                                constructor: None,
                                ty: Type::BoundVariable {
                                    name: parameter.name.clone(),
                                    bounds: parameter.bounds.clone(),
                                },
                            },
                        );
                    }
                    for parameter in parameters {
                        let ty =
                            inferencer.optional_syntax_type(parameter.type_annotation.as_ref());
                        inferencer.define_binding(
                            &parameter.name,
                            parameter.span,
                            Binding {
                                constructor: None,
                                ty,
                            },
                        );
                        if parameter.type_annotation.is_none() {
                            inferencer.track_inferred_binding(
                                &parameter.name,
                                parameter.span,
                                parameter.span,
                                None,
                            );
                        }
                    }
                    let saved_loops = std::mem::take(&mut inferencer.loop_breaks);
                    let mut explicit_returns = Vec::new();
                    let tail = inferencer.block_contents(body, &mut explicit_returns);
                    inferencer.loop_breaks = saved_loops;
                    let resolved = declared_return.clone().unwrap_or_else(|| {
                        inferencer.inferred_return(explicit_returns, tail, body.span)
                    });
                    inferencer.apply_function_return_type(body, &resolved);
                    resolved
                });
                let parameter_types = parameters
                    .iter()
                    .zip(parameter_types)
                    .map(|(parameter, ty)| {
                        if parameter.type_annotation.is_none() {
                            self.result.binding_types[&parameter.span].clone()
                        } else {
                            ty
                        }
                    })
                    .collect();
                let signature = Type::function(parameter_types, resolved.clone());
                let resolved_signature = self.resolve_type(&signature);
                if self
                    .declaration_types
                    .update_inferred_function_signature(*name_span, &resolved_signature)
                {
                    self.refined_declaration_signature = true;
                }
                self.result
                    .binding_types
                    .insert(*name_span, signature.clone());
                if return_type.is_none() {
                    self.hint_sites.push(HintSite::Return {
                        position: body.span.start,
                        name: *name_span,
                    });
                }
                if let Some(binding) = self.scopes.last_mut().and_then(|scope| scope.get_mut(name))
                {
                    binding.ty = signature;
                }
                Type::Unit
            }
            Stmt::Struct {
                name, name_span, ..
            }
            | Stmt::Enum {
                name, name_span, ..
            } => {
                let ty = self.syntax_type(&Type::named(name));
                self.scopes.last_mut().expect("scope exists").insert(
                    name.clone(),
                    Binding {
                        constructor: None,
                        ty: ty.clone(),
                    },
                );
                self.result.binding_types.insert(*name_span, ty);
                Type::Unit
            }
            Stmt::TypeAlias { .. } => Type::Unit,
            Stmt::Impl {
                target,
                trait_name,
                methods,
                generic_parameters,
                span,
                ..
            } => {
                let derived = self
                    .declaration_types
                    .derived_source_origins()
                    .contains(span);
                let target = self.syntax_type(target);
                for method in methods {
                    let saved_module = self.module_path.clone();
                    if let Some(module) = &method.definition_module {
                        self.module_path = module.clone();
                    }
                    self.with_scope_value(|inferencer| {
                        if method.definition_module.is_some() {
                            for (name, _, kind) in inferencer
                                .declaration_types
                                .lexical_symbols(&inferencer.module_path)
                            {
                                if kind == crate::analysis::SymbolKind::Function
                                    && let Some(declaration) = inferencer
                                        .declaration_types
                                        .function(&name, &inferencer.module_path)
                                {
                                    inferencer.scopes.last_mut().expect("scope exists").insert(
                                        name,
                                        Binding {
                                            constructor: None,
                                            ty: declaration.signature,
                                        },
                                    );
                                }
                            }
                        }
                        for parameter in generic_parameters.iter().chain(&method.generic_parameters)
                        {
                            inferencer.scopes.last_mut().expect("scope exists").insert(
                                parameter.name.clone(),
                                Binding {
                                    constructor: None,
                                    ty: Type::BoundVariable {
                                        name: parameter.name.clone(),
                                        bounds: parameter.bounds.clone(),
                                    },
                                },
                            );
                        }
                        inferencer.scopes.last_mut().expect("scope exists").insert(
                            "Self".into(),
                            Binding {
                                constructor: None,
                                ty: target.clone(),
                            },
                        );
                        let mut initial_parameter_types =
                            Vec::with_capacity(method.parameters.len());
                        for parameter in &method.parameters {
                            let ty = inferencer.impl_parameter_type(parameter, &target);
                            initial_parameter_types.push(ty.clone());
                            inferencer.define_binding(
                                &parameter.name,
                                parameter.span,
                                Binding {
                                    constructor: None,
                                    ty,
                                },
                            );
                            if parameter.name != "self" && parameter.type_annotation.is_none() {
                                inferencer.track_inferred_binding(
                                    &parameter.name,
                                    parameter.span,
                                    parameter.span,
                                    None,
                                );
                            }
                        }
                        let saved_loops = std::mem::take(&mut inferencer.loop_breaks);
                        let mut method_returns = Vec::new();
                        let tail = inferencer.block_contents(&method.body, &mut method_returns);
                        inferencer.loop_breaks = saved_loops;
                        let resolved = method
                            .return_type
                            .as_ref()
                            .map(|ty| resolve_impl_self(&inferencer.syntax_type(ty), &target))
                            .unwrap_or_else(|| {
                                inferencer.inferred_return(method_returns, tail, method.body.span)
                            });
                        inferencer.apply_function_return_type(&method.body, &resolved);
                        let parameter_types = method
                            .parameters
                            .iter()
                            .zip(initial_parameter_types)
                            .map(|(parameter, ty)| {
                                if parameter.name != "self" && parameter.type_annotation.is_none() {
                                    inferencer.result.binding_types[&parameter.span].clone()
                                } else {
                                    ty
                                }
                            })
                            .collect();
                        if !derived {
                            let method_signature =
                                Type::function(parameter_types, resolved.clone());
                            let resolved_method_signature =
                                inferencer.resolve_type(&method_signature);
                            inferencer
                                .result
                                .binding_types
                                .insert(method.name_span, method_signature);
                            if inferencer
                                .declaration_types
                                .update_inferred_inherent_method_signature(
                                    method.name_span,
                                    &resolved_method_signature,
                                )
                            {
                                inferencer.refined_declaration_signature = true;
                            }
                            if let Type::Named {
                                name: owner_name, ..
                            } = &target
                                && let Some(definition) = inferencer.types.get_mut(owner_name)
                                && let Some(existing) = definition.methods.get_mut(
                                    &crate::semantic::SourceMethodId::new(
                                        *span,
                                        trait_name.as_deref().unwrap_or_default(),
                                        &method.name,
                                    ),
                                )
                                && let (
                                    Type::Function {
                                        parameters: Some(existing_params),
                                        return_type: existing_return,
                                    },
                                    Type::Function {
                                        parameters: Some(inferred_params),
                                        return_type: inferred_return,
                                    },
                                ) = (existing, &resolved_method_signature)
                            {
                                if **existing_return == Type::Unknown
                                    && **inferred_return != Type::Unknown
                                {
                                    **existing_return = (**inferred_return).clone();
                                }
                                let offset = usize::from(
                                    method
                                        .parameters
                                        .first()
                                        .is_some_and(|parameter| parameter.name == "self"),
                                );
                                if let Some(non_self) = inferred_params.get(offset..)
                                    && non_self.len() == existing_params.len()
                                {
                                    for (slot, inferred) in existing_params.iter_mut().zip(non_self)
                                    {
                                        if *slot == Type::Unknown && *inferred != Type::Unknown {
                                            *slot = inferred.clone();
                                        }
                                    }
                                }
                            }
                        }
                        if method.return_type.is_none() {
                            inferencer.hint_sites.push(HintSite::Return {
                                position: method.body.span.start,
                                name: method.name_span,
                            });
                        }
                    });
                    self.module_path = saved_module;
                }
                Type::Unit
            }
            Stmt::Trait { methods, .. } => {
                for method in methods {
                    if let Some(return_type) = &method.return_type {
                        self.result.binding_types.insert(
                            method.name_span,
                            Type::function(
                                method
                                    .parameters
                                    .iter()
                                    .map(|parameter| {
                                        self.optional_syntax_type(
                                            parameter.type_annotation.as_ref(),
                                        )
                                    })
                                    .collect(),
                                self.syntax_type(return_type),
                            ),
                        );
                    }
                }
                Type::Unit
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.expression(condition, returns);
                self.loop_breaks.push(Some(Vec::new()));
                self.block(body, returns);
                self.merge_loop_breaks()
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                let value_type = self.expression(value, returns);
                let resolved_value_type = self.resolve_type(&value_type);
                self.maybe_record_pattern_reborrow(value, pattern, &resolved_value_type);
                self.loop_breaks.push(Some(Vec::new()));
                self.with_scope_value(|inferencer| {
                    inferencer.infer_pattern(pattern, &value_type);
                    inferencer.block_contents(body, returns);
                });
                self.merge_loop_breaks()
            }
            Stmt::Loop { body, .. } => {
                self.loop_breaks.push(Some(Vec::new()));
                self.with_scope_value(|inferencer| inferencer.block_contents(body, returns));
                self.merge_loop_breaks()
            }
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                let iterable_type = self.expression(iterable, returns);
                let item_type = self.iterable_item_type(&iterable_type);
                if item_type == Type::Unknown {
                    let ty = self.resolve_type(&iterable_type);
                    if ty.is_type_witness()
                        && !self
                            .declaration_types
                            .implements_trait(&ty, "core::iter::IntoIterator")
                    {
                        let span = iterable.span();
                        let error = crate::analysis::AnalysisDiagnostic::error(
                            format!(
                                "type `{ty}` does not implement `core::iter::IntoIterator::into_iter`"
                            ),
                            span,
                        );
                        self.result.inference_diagnostics.push((span, error));
                    }
                }
                self.loop_breaks.push(Some(Vec::new()));
                self.with_scope_value(|inferencer| {
                    let resolved_pat = inferencer
                        .patterns
                        .resolved_pattern(&inferencer.pattern_ids, pattern);
                    if let Some((binding, binding_span, mutable)) = resolved_pat.simple_binding()
                        && (mutable
                            || inferencer
                                .declaration_types
                                .variant(binding, &inferencer.module_path)
                                .is_none())
                    {
                        let binding = binding.to_owned();
                        inferencer.define_binding(
                            &binding,
                            binding_span,
                            Binding {
                                constructor: None,
                                ty: item_type.clone(),
                            },
                        );
                        inferencer.track_inferred_binding(
                            &binding,
                            binding_span,
                            iterable.span(),
                            None,
                        );
                        inferencer.hint_sites.push(HintSite::Binding(binding_span));
                    } else {
                        inferencer.infer_pattern(pattern, &item_type);
                    }
                    inferencer.block_contents(body, returns);
                });
                self.merge_loop_breaks()
            }
            Stmt::Return { value, .. } => {
                let return_type = if let Some(value) = value {
                    self.expression(value, returns)
                } else {
                    Type::Unit
                };
                returns.push(return_type);
                Type::Unit
            }
            Stmt::Break { value, .. } => {
                let ty = value
                    .as_ref()
                    .map(|value| self.expression(value, returns))
                    .unwrap_or(Type::Unit);
                if let Some(Some(breaks)) = self.loop_breaks.last_mut() {
                    breaks.push(ty);
                }
                Type::Unit
            }
            Stmt::Continue { .. } => Type::Unit,
            Stmt::Expr {
                expression,
                terminated,
                ..
            } => {
                let ty = self.expression(expression, returns);
                if *terminated
                    && !ty.is_type_witness()
                    && (matches!(expression, Expr::Tuple { .. } | Expr::Array { .. })
                        || self.sum_constructor(expression).is_some())
                {
                    self.require_value_type(expression, "expression");
                }
                ty
            }
        }
    }

    fn merge_loop_breaks(&mut self) -> Type {
        let breaks = self.loop_breaks.pop().flatten().unwrap_or_default();
        let mut iter = breaks.into_iter();
        let Some(mut ty) = iter.next() else {
            return Type::Unit;
        };
        for next in iter {
            if let Some(merged) = self.merge_inferred_types(&ty, &next) {
                ty = merged;
            } else {
                ty = Type::Unknown;
                break;
            }
        }
        ty
    }

    pub(super) fn block(&mut self, block: &Block, returns: &mut Vec<Type>) -> Type {
        self.with_scope_value(|inferencer| inferencer.block_contents(block, returns))
    }

    pub(super) fn block_contents(&mut self, block: &Block, returns: &mut Vec<Type>) -> Type {
        self.statements(&block.statements, returns)
    }
}
