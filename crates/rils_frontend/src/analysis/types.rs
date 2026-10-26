use super::*;

impl Analyzer {
    pub(super) fn type_references(&mut self, program: &Program) {
        let hash_key_types = collect_hash_key_types(&program.statements);
        for reference in &program.type_references {
            let key_type = match reference.name.as_str() {
                "HashMap" => reference.arguments.first(),
                "HashSet" => reference.arguments.first(),
                _ => None,
            };
            if let Some(key_type) = key_type
                && !hash_key_type_supported(
                    &self.expand_type(key_type, &mut HashSet::new()),
                    &hash_key_types,
                )
            {
                self.result.diagnostics.push(AnalysisDiagnostic::error(
                    format!("type `{key_type}` does not implement Eq + Hash"),
                    reference.span,
                ));
            }
            if reference.is_qualifier || reference.path.len() > 1 {
                self.qualified_type_reference(reference, program);
                continue;
            }
            let resolved_name = self
                .self_type_references
                .get(&reference.span)
                .map_or(reference.name.as_str(), String::as_str);
            let imported = self
                .lookup(resolved_name)
                .filter(|definition| {
                    matches!(definition.kind, SymbolKind::Type | SymbolKind::Trait)
                })
                .cloned();
            let resolved = reference
                .definition_span
                .or_else(|| imported.as_ref().and_then(|definition| definition.span))
                .or_else(|| {
                    self.result
                        .symbols
                        .iter()
                        .find(|symbol| {
                            symbol.is_definition
                                && symbol.name == resolved_name
                                && matches!(symbol.kind, SymbolKind::Type | SymbolKind::Trait)
                        })
                        .map(|symbol| symbol.span)
                });
            let definition_id = imported
                .as_ref()
                .filter(|definition| definition.span == resolved)
                .and_then(|definition| definition.id)
                .or_else(|| {
                    self.result
                        .symbols
                        .iter()
                        .find(|symbol| {
                            symbol.is_definition
                                && Some(symbol.span) == resolved
                                && matches!(symbol.kind, SymbolKind::Type | SymbolKind::Trait)
                        })
                        .and_then(|symbol| symbol.symbol_id)
                });
            if resolved.is_none()
                && !reference.is_builtin
                && !self.lookup(resolved_name).is_some_and(|definition| {
                    matches!(definition.kind, SymbolKind::Type | SymbolKind::Trait)
                })
                && !self.host_type_segments.contains(&reference.name)
            {
                self.result.diagnostics.push(AnalysisDiagnostic::error(
                    format!("undefined type or trait `{}`", reference.name),
                    reference.span,
                ));
            }
            self.result.symbols.push(SymbolOccurrence {
                name: reference.name.clone(),
                span: reference.span,
                definition_span: resolved,
                symbol_id: None,
                definition_id,
                kind: SymbolKind::Type,
                is_definition: false,
                inferred_type: None,
                detail: self
                    .type_alias_detail(&reference.name, &reference.arguments)
                    .or_else(|| {
                        self.module_exports
                            .values()
                            .flatten()
                            .find(|export| Some(export.span) == resolved)
                            .and_then(|export| export.detail.clone())
                    }),
                container: self
                    .lookup(resolved_name)
                    .and_then(|definition| definition.container.clone()),
            });
        }
    }

    pub(super) fn type_alias_detail(&self, name: &str, arguments: &[Type]) -> Option<String> {
        let alias = self.type_aliases.get(name)?;
        if alias.parameters.len() != arguments.len() {
            return None;
        }
        let expanded = self.expand_type_alias(name, arguments, &mut HashSet::new())?;
        let arguments = if arguments.is_empty() {
            String::new()
        } else {
            format!(
                "<{}>",
                arguments
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        Some(format!("type {name}{arguments} = {expanded}"))
    }

    pub(super) fn set_last_detail(&mut self, detail: String) {
        self.result
            .symbols
            .last_mut()
            .expect("definition symbol")
            .detail = Some(detail);
    }

    pub(super) fn set_last_container(&mut self, container: SymbolContainer) {
        let symbol = self.result.symbols.last_mut().expect("definition symbol");
        symbol.container = Some(container.clone());
        if symbol.is_definition
            && let Some(definition) = self
                .scopes
                .last_mut()
                .and_then(|scope| scope.get_mut(&symbol.name))
        {
            definition.container = Some(container);
        }
    }

    pub(super) fn module_path_for_definition(&self, span: Span) -> String {
        if let Some(module) = self.definition_modules.get(&span) {
            return module.clone();
        }
        if self.module_path.is_empty() {
            "crate".into()
        } else {
            self.module_path.join("::")
        }
    }

    pub(super) fn expand_type_alias(
        &self,
        name: &str,
        arguments: &[Type],
        visiting: &mut HashSet<String>,
    ) -> Option<Type> {
        let alias = self.type_aliases.get(name)?;
        if alias.parameters.len() != arguments.len() || !visiting.insert(name.into()) {
            return None;
        }
        let substitutions = alias
            .parameters
            .iter()
            .cloned()
            .zip(arguments.iter().cloned())
            .collect::<HashMap<_, _>>();
        let expanded = self.expand_type(&alias.target.substitute(&substitutions), visiting);
        visiting.remove(name);
        Some(expanded)
    }

    pub(super) fn expand_type(&self, ty: &Type, visiting: &mut HashSet<String>) -> Type {
        match ty {
            Type::Named { name, arguments } => {
                let arguments = arguments
                    .iter()
                    .map(|argument| self.expand_type(argument, visiting))
                    .collect::<Vec<_>>();
                self.expand_type_alias(name, &arguments, visiting)
                    .unwrap_or_else(|| Type::Named {
                        name: name.clone(),
                        arguments,
                    })
            }
            Type::Option(inner) => Type::Option(Box::new(self.expand_type(inner, visiting))),
            Type::Result(ok, error) => Type::Result(
                Box::new(self.expand_type(ok, visiting)),
                Box::new(self.expand_type(error, visiting)),
            ),
            Type::Tuple(elements) => Type::Tuple(
                elements
                    .iter()
                    .map(|element| self.expand_type(element, visiting))
                    .collect(),
            ),
            Type::Array { element, length } => Type::Array {
                element: Box::new(self.expand_type(element, visiting)),
                length: *length,
            },
            Type::Reference { mutable, inner } => Type::Reference {
                mutable: *mutable,
                inner: Box::new(self.expand_type(inner, visiting)),
            },
            Type::Function {
                parameters,
                return_type,
            } => Type::Function {
                parameters: parameters.as_ref().map(|parameters| {
                    parameters
                        .iter()
                        .map(|parameter| self.expand_type(parameter, visiting))
                        .collect()
                }),
                return_type: Box::new(self.expand_type(return_type, visiting)),
            },
            Type::Associated {
                base,
                trait_name,
                name,
                arguments,
            } => Type::Associated {
                base: Box::new(self.expand_type(base, visiting)),
                trait_name: trait_name.clone(),
                name: name.clone(),
                arguments: arguments
                    .iter()
                    .map(|argument| self.expand_type(argument, visiting))
                    .collect(),
            },
            other => other.clone(),
        }
    }

    pub(super) fn lookup(&self, name: &str) -> Option<&Definition> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    pub(super) fn with_scope(&mut self, span: Span, action: impl FnOnce(&mut Self)) {
        self.scopes.push(HashMap::new());
        self.glob_imports.push(false);
        action(self);
        self.record_scope(span);
        self.glob_imports.pop();
        self.scopes.pop();
    }
}

impl Analyzer {
    fn qualified_type_reference(
        &mut self,
        reference: &crate::ast::TypeReference,
        program: &Program,
    ) {
        fn module_at(statements: &[Stmt], module: &[String], span: Span) -> Option<Vec<String>> {
            for statement in statements {
                if let Stmt::Module {
                    name,
                    statements: Some(children),
                    ..
                } = statement
                {
                    let mut child = module.to_vec();
                    child.push(name.clone());
                    if let Some(found) = module_at(children, &child, span) {
                        return Some(found);
                    }
                }
            }
            statements
                .iter()
                .any(|statement| {
                    let range = statement.span();
                    range.source == span.source
                        && range.start <= span.start
                        && span.end <= range.end
                })
                .then(|| module.to_vec())
        }
        let module = module_at(&program.statements, &self.module_path, reference.span)
            .unwrap_or_else(|| self.module_path.clone());
        let resolved_type = self.declaration_types.resolve(
            &Type::Named {
                name: reference.path.join("::"),
                arguments: reference.arguments.clone(),
            },
            &module,
        );
        let resolved_projection = match &resolved_type {
            Type::Named { name, .. } => self.declaration_types.is_declared_type(name),
            Type::Associated { .. } | Type::Unknown => false,
            ty => ty.is_concrete_type(),
        };
        let export =
            imports::path_export(&self.module_exports, &module, &reference.path).or_else(|| {
                let path = self
                    .declaration_types
                    .resolve(&Type::named(reference.path.join("::")), &module);
                let Type::Named { name, .. } = path else {
                    return None;
                };
                imports::path_export(
                    &self.module_exports,
                    &[],
                    &name.split("::").map(str::to_owned).collect::<Vec<_>>(),
                )
            });
        let export = export.filter(|export| {
            matches!(export.kind, SymbolKind::Type | SymbolKind::Trait)
                || reference.is_qualifier && export.kind == SymbolKind::Module
        });
        let declared = self
            .declaration_types
            .type_path_symbol(&reference.path.join("::"), &module)
            .filter(|(_, kind)| {
                matches!(kind, SymbolKind::Type | SymbolKind::Trait)
                    || reference.is_qualifier && *kind == SymbolKind::Module
            });
        let local = (reference.path.len() == 1)
            .then(|| {
                self.result
                    .visible_names(reference.span.source, reference.span.start)
            })
            .into_iter()
            .flatten()
            .find(|name| {
                name.name == reference.name
                    && (matches!(name.kind, SymbolKind::Type | SymbolKind::Trait)
                        || reference.is_qualifier && name.kind == SymbolKind::Module)
            });
        let anchor =
            reference.is_qualifier && matches!(reference.name.as_str(), "crate" | "self" | "super");
        if export.is_none()
            && declared.is_none()
            && !resolved_projection
            && local.is_none()
            && !reference.is_builtin
            && !anchor
            && !self.host_type_segments.contains(&reference.name)
        {
            self.result.diagnostics.push(AnalysisDiagnostic::error(
                format!(
                    "undefined {} `{}`",
                    if reference.is_qualifier {
                        "type path qualifier"
                    } else {
                        "type or trait"
                    },
                    reference.path.join("::")
                ),
                reference.span,
            ));
        }
        self.result.symbols.push(SymbolOccurrence {
            name: reference.name.clone(),
            span: reference.span,
            definition_span: export
                .as_ref()
                .map(|export| export.span)
                .or_else(|| declared.map(|(span, _)| span))
                .or_else(|| local.as_ref().and_then(|local| local.definition_span)),
            symbol_id: None,
            definition_id: export
                .as_ref()
                .and_then(|export| export.definition_id)
                .or_else(|| {
                    declared.and_then(|(span, _)| {
                        self.result
                            .symbols
                            .iter()
                            .find(|symbol| symbol.is_definition && symbol.span == span)
                            .and_then(|symbol| symbol.symbol_id)
                    })
                })
                .or_else(|| local.as_ref().and_then(|local| local.definition_id)),
            kind: export
                .as_ref()
                .map(|export| export.kind)
                .or_else(|| declared.map(|(_, kind)| kind))
                .or_else(|| local.as_ref().map(|local| local.kind))
                .unwrap_or(if reference.is_qualifier {
                    SymbolKind::Module
                } else {
                    SymbolKind::Type
                }),
            is_definition: false,
            inferred_type: None,
            detail: export.as_ref().and_then(|export| export.detail.clone()),
            container: export.map(|export| SymbolContainer::Module(export.module_path)),
        });
    }
}
