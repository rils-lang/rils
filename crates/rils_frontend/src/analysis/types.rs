use super::*;

impl Analyzer {
    pub(super) fn type_references(&mut self, program: &Program) {
        if program.type_references.is_empty() {
            return;
        }
        let has_inline_modules = program.statements.iter().any(|statement| {
            matches!(
                statement,
                Stmt::Module {
                    statements: Some(_),
                    ..
                }
            )
        });
        let mut defs_by_id = HashMap::new();
        let mut defs_by_span = HashMap::new();
        let mut type_def_ids = HashMap::new();
        let mut any_def_ids = HashMap::new();
        let mut def_containers = HashMap::new();
        for (idx, symbol) in self.result.symbols.iter().enumerate() {
            if !symbol.is_definition {
                continue;
            }
            if let Some(id) = symbol.symbol_id {
                defs_by_id.entry(id).or_insert(idx);
                any_def_ids.entry(symbol.span).or_insert(id);
                if matches!(symbol.kind, SymbolKind::Type | SymbolKind::Trait) {
                    type_def_ids.entry(symbol.span).or_insert(id);
                }
            }
            defs_by_span.entry(symbol.span).or_insert(idx);
            if let Some(container) = &symbol.container {
                def_containers
                    .entry(symbol.span)
                    .or_insert_with(|| container.clone());
            }
        }
        let base_module = self.module_path.clone();
        for reference in &program.type_references {
            let module_buf;
            let module: &[String] = if has_inline_modules {
                module_buf = module_at(&program.statements, &base_module, reference.span);
                module_buf.as_deref().unwrap_or(&base_module)
            } else {
                &base_module
            };
            if !reference.is_qualifier
                && let Some(error) =
                    self.declaration_types
                        .script_access(module, &reference.path, reference.span)
            {
                self.result.diagnostics.push(error);
            }
            if !reference.is_qualifier
                && reference.definition_span.is_none()
                && let Some((minimum, expected)) = self
                    .declaration_types
                    .type_parameter_range(&reference.path.join("::"), module)
                && !(minimum..=expected).contains(&reference.arguments.len())
            {
                let diagnostic = AnalysisDiagnostic::error(
                    format!(
                        "`{}` expects {} type arguments, found {}",
                        reference.path.join("::"),
                        if minimum == expected {
                            expected.to_string()
                        } else {
                            format!("{minimum}..={expected}")
                        },
                        reference.arguments.len()
                    ),
                    reference.span,
                );
                self.result
                    .generic_type_diagnostics
                    .push(diagnostic.clone());
                self.result.diagnostics.push(diagnostic);
            }
            if reference.is_qualifier || reference.path.len() > 1 {
                self.qualified_type_reference(
                    reference,
                    module,
                    &defs_by_id,
                    &defs_by_span,
                    &any_def_ids,
                );
                continue;
            }
            let resolved_name = self
                .self_type_references
                .get(&reference.span)
                .map_or(reference.name.as_str(), String::as_str);
            let imported = self
                .result
                .lookup_visible_name(
                    reference.span.source,
                    reference.span.start,
                    resolved_name,
                    &defs_by_id,
                    &defs_by_span,
                )
                .filter(|definition| {
                    matches!(definition.kind, SymbolKind::Type | SymbolKind::Trait)
                });
            let (resolved, kind) = if let Some(span) = reference.definition_span {
                (Some(span), SymbolKind::Type)
            } else if let Some(binding) = &imported {
                (binding.definition_span, binding.kind)
            } else {
                self.declaration_types
                    .type_path_symbol(resolved_name, module)
                    .filter(|(_, kind)| matches!(kind, SymbolKind::Type | SymbolKind::Trait))
                    .map_or((None, SymbolKind::Type), |(span, kind)| (Some(span), kind))
            };
            let definition_id = imported
                .as_ref()
                .filter(|definition| definition.definition_span == resolved)
                .and_then(|definition| definition.definition_id)
                .or_else(|| resolved.and_then(|span| type_def_ids.get(&span).copied()));
            if resolved.is_none()
                && !reference.is_builtin
                && imported.is_none()
                && !self.host_types.contains(&reference.name)
                && !self.host_signature_types.contains(&reference.name)
            {
                self.resolution_error(
                    format!("undefined type or trait `{}`", reference.name),
                    reference.span,
                );
                continue;
            }
            let export = resolved.and_then(|span| self.export_lookup.get_by_span(span));
            self.result.symbols.push(SymbolOccurrence {
                is_derive_generated: self.inside_derive,
                external_function: None,
                name: reference.name.clone(),
                span: reference.span,
                definition_span: resolved,
                symbol_id: None,
                definition_id,
                kind,
                is_definition: false,
                inferred_type: imported
                    .as_ref()
                    .filter(|binding| {
                        kind == SymbolKind::Trait && binding.definition_span == resolved
                    })
                    .and_then(|binding| binding.inferred_type.clone()),
                detail: self
                    .type_alias_detail(&reference.name, &reference.arguments, resolved)
                    .or_else(|| export.and_then(|export| export.detail.clone())),
                container: resolved
                    .and_then(|span| def_containers.get(&span).cloned())
                    .or_else(|| {
                        export.map(|export| SymbolContainer::Module(export.module_path.clone()))
                    }),
            });
        }
    }

    pub(super) fn type_alias_detail(
        &self,
        name: &str,
        arguments: &[Type],
        definition: Option<Span>,
    ) -> Option<String> {
        let path = self.type_aliases.get(&definition?)?;
        let alias = Type::Named {
            name: path.clone(),
            arguments: arguments.to_vec(),
        };
        let expanded = self.declaration_types.resolve(&alias, &[]);
        if expanded == alias {
            return None;
        }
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

    pub(super) fn lookup(&self, name: &str) -> Option<&Definition> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    pub(super) fn with_scope(&mut self, span: Span, action: impl FnOnce(&mut Self)) {
        self.scopes.push(HashMap::new());
        action(self);
        self.record_scope(span);
        self.scopes.pop();
    }
}

impl Analyzer {
    fn qualified_type_reference(
        &mut self,
        reference: &crate::ast::TypeReference,
        module: &[String],
        defs_by_id: &HashMap<SymbolId, usize>,
        defs_by_span: &HashMap<Span, usize>,
        any_def_ids: &HashMap<Span, SymbolId>,
    ) {
        let resolved_type = self.declaration_types.resolve(
            &Type::Named {
                name: reference.path.join("::"),
                arguments: reference.arguments.clone(),
            },
            module,
        );
        let resolved_projection = match &resolved_type {
            Type::Named { name, .. } => self.declaration_types.is_declared_type(name),
            Type::Associated { .. } | Type::Unknown => false,
            ty => ty.is_concrete_type(),
        };
        let export = imports::path_export(
            &self.module_exports,
            &self.declaration_types.packages,
            module,
            &reference.path,
        )
        .or_else(|| {
            let path = self
                .declaration_types
                .resolve(&Type::named(reference.path.join("::")), module);
            let Type::Named { name, .. } = path else {
                return None;
            };
            imports::path_export(
                &self.module_exports,
                &self.declaration_types.packages,
                self.declaration_types.packages.package_root(module),
                &name.split("::").map(str::to_owned).collect::<Vec<_>>(),
            )
        });
        let export = export.filter(|export| {
            matches!(export.kind, SymbolKind::Type | SymbolKind::Trait)
                || reference.is_qualifier && export.kind == SymbolKind::Module
        });
        let declared = self
            .declaration_types
            .type_path_symbol(&reference.path.join("::"), module)
            .filter(|(_, kind)| {
                matches!(kind, SymbolKind::Type | SymbolKind::Trait)
                    || reference.is_qualifier && *kind == SymbolKind::Module
            });
        let local = (reference.path.len() == 1)
            .then(|| {
                self.result.lookup_visible_name(
                    reference.span.source,
                    reference.span.start,
                    &reference.name,
                    defs_by_id,
                    defs_by_span,
                )
            })
            .flatten()
            .filter(|name| {
                matches!(name.kind, SymbolKind::Type | SymbolKind::Trait)
                    || reference.is_qualifier && name.kind == SymbolKind::Module
            });
        let anchor =
            reference.is_qualifier && matches!(reference.name.as_str(), "crate" | "self" | "super");
        if export.is_none()
            && declared.is_none()
            && !resolved_projection
            && local.is_none()
            && !reference.is_builtin
            && !anchor
            && !self
                .host_signature_types
                .contains(&reference.path.join("::"))
            && !(reference.is_qualifier
                && self
                    .host_signature_types
                    .iter()
                    .any(|name| name.starts_with(&format!("{}::", reference.path.join("::")))))
        {
            self.resolution_error(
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
            );
            return;
        }
        self.result.symbols.push(SymbolOccurrence {
            is_derive_generated: self.inside_derive,
            external_function: None,
            name: reference.name.clone(),
            span: reference.span,
            definition_span: export
                .as_ref()
                .and_then(|export| export.span)
                .or_else(|| declared.map(|(span, _)| span))
                .or_else(|| local.as_ref().and_then(|local| local.definition_span)),
            symbol_id: None,
            definition_id: export
                .as_ref()
                .and_then(|export| export.definition_id)
                .or_else(|| declared.and_then(|(span, _)| any_def_ids.get(&span).copied()))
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
            inferred_type: export
                .as_ref()
                .and_then(|export| export.inferred_type.clone()),
            detail: export.as_ref().and_then(|export| export.detail.clone()),
            container: export.map(|export| SymbolContainer::Module(export.module_path)),
        });
    }
}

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
            range.source == span.source && range.start <= span.start && span.end <= range.end
        })
        .then(|| module.to_vec())
}
