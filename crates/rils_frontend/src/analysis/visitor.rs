use super::*;

impl Analyzer {
    pub(super) fn macros(&mut self, program: &Program) {
        for definition in &program.macros {
            let definition_id = definition
                .name_span
                .map(|span| self.definition_only(&definition.name, span, SymbolKind::Macro));
            for span in &definition.references {
                self.result.symbols.push(SymbolOccurrence {
                    is_derive_generated: self.inside_derive,
                    external_function: None,
                    name: definition.name.clone(),
                    span: *span,
                    definition_span: definition.name_span,
                    symbol_id: None,
                    definition_id,
                    kind: SymbolKind::Macro,
                    is_definition: false,
                    inferred_type: None,
                    detail: None,
                    container: None,
                });
            }
        }
    }

    pub(super) fn statements(&mut self, statements: &[Stmt]) {
        for statement in statements {
            self.statement(statement);
        }
    }

    /// Forward module declarations are visible below ordinary lexical bindings.
    /// Keep this scope separate so visiting the actual declaration still detects duplicates.
    pub(super) fn module_statements(&mut self, statements: &[Stmt]) {
        let mut forward = HashMap::new();
        let mut bind_forward = |name: &str, entry: &ModuleExport| {
            if matches!(
                entry.kind,
                SymbolKind::Function | SymbolKind::Module | SymbolKind::Variable
            ) {
                forward.insert(
                    name.to_owned(),
                    Definition {
                        span: entry.span,
                        id: entry.definition_id,
                        canonical_path: Some(entry.canonical_path.clone()),
                        external_function: entry.external_function.clone(),
                        kind: entry.kind,
                        container: Some(SymbolContainer::Module(entry.module_path.clone())),
                    },
                );
            }
        };
        if let Some(entries) = self.module_exports.get(&self.module_path.join("::")) {
            for entry in entries.iter().filter(|entry| entry.span.is_some()) {
                bind_forward(&entry.name, entry);
            }
        }
        for statement in statements {
            if let Stmt::Use { imports, .. } = statement {
                for import in imports {
                    let targets = crate::exports::import_declarations_in_package(
                        &self.module_exports,
                        &self.declaration_types.packages,
                        &self.module_path,
                        import.span.source,
                        import,
                    )
                    .into_iter()
                    .map(|entry| {
                        let name = import.binding_name().unwrap_or(&entry.name);
                        // Catalog imports have a declaration identity even without a source span.
                        bind_forward(name, entry);
                        ImportedDeclaration {
                            name: name.into(),
                            canonical_path: entry.canonical_path.clone(),
                            kind: entry.kind,
                            external_function: entry.external_function.clone(),
                        }
                    })
                    .collect();
                    self.result.module_imports.insert(import.span, targets);
                }
            }
        }
        let index = self.scopes.len() - 1;
        self.scopes.insert(index, forward);
        let enclosing = std::mem::replace(&mut self.module_scope_start, index);
        self.statements(statements);
        self.module_scope_start = enclosing;
        self.scopes.remove(index);
    }

    pub(super) fn statement(&mut self, statement: &Stmt) {
        let first_symbol = self.result.symbols.len();
        let visibility = statement.visibility().filter(Visibility::is_explicit);
        match statement {
            Stmt::Module {
                name,
                name_span,
                statements,
                span,
                ..
            } => {
                if self.module_path.is_empty()
                    && self.declaration_types.packages.is_dependency(name)
                {
                    self.resolution_error(
                        format!("module `{name}` conflicts with dependency package `{name}`"),
                        *name_span,
                    );
                }
                self.define(name, *name_span, SymbolKind::Module);
                self.set_last_detail(format!("mod {name}"));
                if let Some(statements) = statements {
                    self.module_path.push(name.clone());
                    self.with_scope(*span, |analyzer| analyzer.module_statements(statements));
                    self.module_path.pop();
                }
            }
            Stmt::Use { imports, .. } => imports::analyze(self, imports),
            Stmt::Let {
                pattern,
                initializer,
                else_branch,
                kind,
                type_annotation,
                ..
            } => {
                if *kind != crate::ast::BindingKind::Local {
                    if let Some((name, name_span, mutable)) = pattern.simple_binding() {
                        if let Some((_, item)) =
                            self.declaration_types.data_path(name, &self.module_path)
                            && item.span == name_span
                            && let Err(error) = &item.value
                        {
                            self.result.data_diagnostics.push(error.clone());
                            self.result.diagnostics.push(error.clone());
                        }
                        self.expression(initializer);
                        self.define(name, name_span, SymbolKind::Variable);
                        if let Some(ty) = type_annotation {
                            let keyword = match kind {
                                crate::ast::BindingKind::Const(_) => "const",
                                _ if mutable => "static mut",
                                _ => "static",
                            };
                            self.set_last_container(SymbolContainer::Module(
                                self.module_path.join("::"),
                            ));
                            self.set_last_detail(format!("{keyword} {name}: {ty}"));
                        }
                    } else {
                        self.expression(initializer);
                    }
                } else {
                    self.expression(initializer);
                    if let Some(else_branch) = else_branch {
                        self.block(else_branch);
                    }
                    if let Some(resolved) = self.pattern(pattern) {
                        let id = self.pattern_ids.id(pattern);
                        self.result
                            .typeck_results
                            .resolved_patterns
                            .insert(id, resolved.into());
                    }
                }
            }
            Stmt::Function {
                attributes,
                name,
                name_span,
                generic_parameters,
                parameters,
                return_type,
                body,
                ..
            } => {
                let definition = self.define(name, *name_span, SymbolKind::Function);
                self.owner_ids.record_body(definition, body.span);
                self.set_last_container(SymbolContainer::Module(
                    self.module_path_for_definition(*name_span),
                ));
                self.set_last_detail(function_detail(
                    name,
                    generic_parameters,
                    parameters,
                    return_type.as_ref(),
                ));
                self.with_scope(body.span, |analyzer| {
                    for parameter in generic_parameters {
                        analyzer.define(&parameter.name, parameter.span, SymbolKind::Type);
                    }
                    for parameter in parameters {
                        analyzer.define(&parameter.name, parameter.span, SymbolKind::Parameter);
                    }
                    if !crate::ast::has_compiler_internal_attribute(attributes) {
                        analyzer.block_contents(body);
                    }
                });
            }
            Stmt::Struct {
                name,
                name_span,
                generic_parameters,
                fields,
                ..
            } => {
                self.define(name, *name_span, SymbolKind::Type);
                self.set_last_container(SymbolContainer::Module(
                    self.module_path_for_definition(*name_span),
                ));
                self.set_last_detail(struct_detail(name, generic_parameters, fields));
                for parameter in generic_parameters {
                    self.definition_only(&parameter.name, parameter.span, SymbolKind::Type);
                }
                for field in fields {
                    self.definition_only(&field.name, field.span, SymbolKind::Field);
                    self.set_last_detail(declared_field_detail(
                        &field.name,
                        &field.type_annotation,
                        Some(field.visibility.clone()),
                    ));
                    self.set_last_container(SymbolContainer::Type(name.clone()));
                    if let Some(symbol) = self.result.symbols.last_mut() {
                        symbol.inferred_type = Some(field.type_annotation.clone());
                    }
                }
            }
            Stmt::Enum {
                name,
                name_span,
                generic_parameters,
                variants,
                ..
            } => {
                self.define(name, *name_span, SymbolKind::Type);
                self.set_last_container(SymbolContainer::Module(
                    self.module_path_for_definition(*name_span),
                ));
                self.set_last_detail(enum_detail(name, generic_parameters, variants));
                for parameter in generic_parameters {
                    self.definition_only(&parameter.name, parameter.span, SymbolKind::Type);
                }
                for variant in variants {
                    let (variant_name, span) = enum_variant_name_and_span(variant);
                    self.definition_only(variant_name, span, SymbolKind::Variant);
                    self.set_last_detail(enum_variant_declaration(name, variant));
                    self.set_last_container(SymbolContainer::Type(name.clone()));
                    if let EnumVariant::Record { fields, .. } = variant {
                        for field in fields {
                            self.definition_only(&field.name, field.span, SymbolKind::Field);
                            self.set_last_detail(field_detail(&field.name, &field.type_annotation));
                            self.set_last_container(SymbolContainer::Type(format!(
                                "{name}::{variant_name}"
                            )));
                        }
                    }
                }
            }
            Stmt::Trait {
                name,
                name_span,
                generic_parameters,
                bounds,
                associated_types,
                methods,
                ..
            } => {
                self.define(name, *name_span, SymbolKind::Trait);
                self.set_last_container(SymbolContainer::Module(
                    self.module_path_for_definition(*name_span),
                ));
                self.set_last_detail(trait_detail(
                    name,
                    generic_parameters,
                    bounds,
                    associated_types,
                    methods,
                ));
                for parameter in generic_parameters {
                    self.definition_only(&parameter.name, parameter.span, SymbolKind::Type);
                }
                for associated in associated_types {
                    self.definition_only(&associated.name, associated.name_span, SymbolKind::Type);
                    self.set_last_detail(associated_type_detail(associated));
                    for parameter in &associated.generic_parameters {
                        self.definition_only(&parameter.name, parameter.span, SymbolKind::Type);
                    }
                }
                for method in methods {
                    self.definition_only(&method.name, method.name_span, SymbolKind::Method);
                    self.set_last_detail(trait_method_detail(method));
                    for parameter in &method.generic_parameters {
                        self.definition_only(&parameter.name, parameter.span, SymbolKind::Type);
                    }
                }
            }
            Stmt::TypeAlias {
                name,
                name_span,
                generic_parameters,
                ..
            } => {
                self.define(name, *name_span, SymbolKind::Type);
                self.set_last_container(SymbolContainer::Module(
                    self.module_path_for_definition(*name_span),
                ));
                let arguments = generic_parameters
                    .iter()
                    .map(|parameter| Type::Variable(parameter.name.clone()))
                    .collect::<Vec<_>>();
                let detail = self.type_alias_detail(name, &arguments, Some(*name_span));
                self.result
                    .symbols
                    .last_mut()
                    .expect("type alias definition symbol")
                    .detail = detail;
                for parameter in generic_parameters {
                    self.definition_only(&parameter.name, parameter.span, SymbolKind::Type);
                }
            }
            Stmt::Impl {
                generic_parameters,
                trait_name,
                target,
                associated_types,
                methods,
                span,
                ..
            } => {
                let enclosing_derive = self.inside_derive;
                self.inside_derive |= self.derived_origins.contains(span);
                if let Some(id) = self.declaration_types.identities.implementation(*span) {
                    self.owner_ids.record_impl(*span, id);
                } else {
                    self.owner_ids.allocate_impl(*span, self.source_id);
                }
                let self_type = match target {
                    Type::Named { name, .. } => Some(name.clone()),
                    _ => None,
                };
                for associated in associated_types {
                    self.definition_only(&associated.name, associated.name_span, SymbolKind::Type);
                    self.set_last_detail(associated_type_detail(associated));
                    for parameter in &associated.generic_parameters {
                        self.definition_only(&parameter.name, parameter.span, SymbolKind::Type);
                    }
                }
                self.with_scope(*span, |analyzer| {
                    for parameter in generic_parameters {
                        analyzer.define(&parameter.name, parameter.span, SymbolKind::Type);
                    }
                    for method in methods {
                        let definition = analyzer.definition_only(
                            &method.name,
                            method.name_span,
                            SymbolKind::Method,
                        );
                        analyzer.owner_ids.record_method(
                            crate::semantic::SourceMethodId::new(
                                *span,
                                trait_name.as_deref().unwrap_or_default(),
                                &method.name,
                            ),
                            definition,
                        );
                        analyzer.owner_ids.record_body(definition, method.body.span);
                        analyzer.set_last_detail(impl_method_detail(method));
                        if let Some(owner) = &self_type {
                            analyzer.set_last_container(SymbolContainer::Type(owner.clone()));
                        }
                        let self_definition = self_type
                            .as_ref()
                            .and_then(|name| analyzer.lookup(name).cloned());
                        let generic_definitions = generic_parameters
                            .iter()
                            .filter_map(|parameter| {
                                analyzer
                                    .lookup(&parameter.name)
                                    .cloned()
                                    .map(|definition| (parameter.name.clone(), definition))
                            })
                            .collect::<Vec<_>>();
                        analyzer.with_default_scope(
                            method.definition_module.as_deref(),
                            |analyzer| {
                                analyzer.with_scope(method.body.span, |analyzer| {
                                    analyzer
                                        .scopes
                                        .last_mut()
                                        .expect("scope exists")
                                        .extend(generic_definitions);
                                    for parameter in &method.generic_parameters {
                                        analyzer.define(
                                            &parameter.name,
                                            parameter.span,
                                            SymbolKind::Type,
                                        );
                                    }
                                    analyzer.self_types.push(self_type.clone());
                                    if let Some(definition) = self_definition {
                                        analyzer
                                            .scopes
                                            .last_mut()
                                            .expect("scope exists")
                                            .insert("Self".into(), definition);
                                    }
                                    for parameter in &method.parameters {
                                        analyzer.define(
                                            &parameter.name,
                                            parameter.span,
                                            SymbolKind::Parameter,
                                        );
                                    }
                                    if !crate::ast::has_compiler_internal_attribute(
                                        &method.attributes,
                                    ) {
                                        analyzer.block_contents(&method.body);
                                    }
                                    analyzer.self_types.pop();
                                });
                            },
                        );
                    }
                });
                self.inside_derive = enclosing_derive;
            }
            Stmt::While {
                condition, body, ..
            } => {
                self.expression(condition);
                self.block(body);
            }
            Stmt::WhileLet {
                pattern,
                value,
                body,
                ..
            } => {
                self.expression(value);
                self.with_scope(body.span, |analyzer| {
                    if let Some(resolved) = analyzer.pattern(pattern) {
                        let id = analyzer.pattern_ids.id(pattern);
                        analyzer
                            .result
                            .typeck_results
                            .resolved_patterns
                            .insert(id, resolved.into());
                    }
                    analyzer.block_contents(body);
                });
            }
            Stmt::Loop { body, .. } => self.block(body),
            Stmt::For {
                pattern,
                iterable,
                body,
                ..
            } => {
                self.expression(iterable);
                self.with_scope(body.span, |analyzer| {
                    if let Some(resolved) = analyzer.pattern(pattern) {
                        let id = analyzer.pattern_ids.id(pattern);
                        analyzer
                            .result
                            .typeck_results
                            .resolved_patterns
                            .insert(id, resolved.into());
                    }
                    analyzer.block_contents(body);
                });
            }
            Stmt::Return { value, .. } => {
                if let Some(value) = value {
                    self.expression(value);
                }
            }
            Stmt::Break { value, .. } => {
                if let Some(value) = value {
                    self.expression(value);
                }
            }
            Stmt::Continue { .. } => {}
            Stmt::Expr { expression, .. } => self.expression(expression),
        }
        if let Some(visibility) = visibility
            && let Some(symbol) = self.result.symbols.get_mut(first_symbol)
            && symbol.is_definition
            && let Some(detail) = &mut symbol.detail
        {
            *detail = format!("{visibility} {detail}");
        }
    }

    pub(super) fn expression(&mut self, expression: &Expr) {
        match expression {
            Expr::Literal { .. } => {}
            Expr::Variable { name, span } => {
                if !name.starts_with("#rils_") {
                    self.reference(name, *span);
                }
            }
            Expr::Path { segments, span } | Expr::GenericPath { segments, span, .. } => {
                if let Some(error) =
                    self.declaration_types
                        .script_access(&self.module_path, segments, *span)
                {
                    self.result.diagnostics.push(error);
                    return;
                }
                let path = segments.join("::");
                if let Some(inaccessible) = self
                    .declaration_types
                    .inaccessible_data(&path, &self.module_path)
                {
                    let diagnostic = AnalysisDiagnostic::error(
                        format!("data item `{inaccessible}` is private"),
                        *span,
                    );
                    self.result.visibility_diagnostics.push(diagnostic.clone());
                    self.result.diagnostics.push(diagnostic);
                    return;
                }
                if let Some((_, item)) = self.declaration_types.data_path(&path, &self.module_path)
                    && imports::path_export(
                        &self.module_exports,
                        &self.declaration_types.packages,
                        &self.module_path,
                        segments,
                    )
                    .is_none()
                {
                    let name = segments.last().unwrap();
                    self.result.symbols.push(SymbolOccurrence {
                        is_derive_generated: self.inside_derive,
                        name: name.clone(),
                        span: member_name_span(*span, name),
                        definition_span: Some(item.span),
                        kind: SymbolKind::Variable,
                        is_definition: false,
                        symbol_id: None,
                        definition_id: None,
                        external_function: None,
                        inferred_type: Some(item.ty.clone()),
                        detail: None,
                        container: Some(SymbolContainer::Module(item.owner.join("::"))),
                    });
                }
                if let Some((path, owner, definition_span)) = self
                    .declaration_types
                    .module_let(&segments.join("::"), &self.module_path)
                {
                    if owner != self.module_path {
                        let path = path.to_owned();
                        self.private_let_error(&path, *span);
                        return;
                    }
                    if let Expr::Path { .. } = expression
                        && let Some(name) = segments.last()
                        && path.rsplit("::").next() == Some(name)
                    {
                        self.result.symbols.push(SymbolOccurrence {
                            is_derive_generated: self.inside_derive,
                            name: name.clone(),
                            span: member_name_span(*span, name),
                            definition_span: Some(definition_span),
                            kind: SymbolKind::Variable,
                            is_definition: false,
                            symbol_id: None,
                            definition_id: None,
                            external_function: None,
                            inferred_type: None,
                            detail: None,
                            container: Some(SymbolContainer::Module(owner.join("::"))),
                        });
                    }
                }
                let semantic_segments = self
                    .expression_ids
                    .get(expression)
                    .and_then(|id| self.host_type_resolutions.expression_path(id))
                    .map(<[String]>::to_vec);
                let semantic_segments = semantic_segments.as_deref().unwrap_or(segments);
                self.associated_path(expression, semantic_segments);
                // Host type resolution canonicalizes imported paths (for
                // example `Color::new` becomes
                // `unity_engine::Color::new`). Record the type segment at its
                // actual source position so hover does not select the module
                // segment for an imported host type.
                if segments.len() > 1 {
                    for end in (1..segments.len()).rev() {
                        let candidate = segments[..=end].join("::");
                        if self.host_types.contains(&candidate) {
                            let type_span = source_path_segment_span(segments, end, *span);
                            let type_name = segments[end].clone();
                            self.result.symbols.push(SymbolOccurrence {
                                is_derive_generated: self.inside_derive,
                                external_function: None,
                                name: type_name.clone(),
                                span: type_span,
                                definition_span: None,
                                symbol_id: None,
                                definition_id: None,
                                kind: SymbolKind::Type,
                                is_definition: false,
                                inferred_type: Some(Type::named(candidate)),
                                detail: None,
                                container: None,
                            });
                            break;
                        }
                    }
                }
                if let Some(name) = segments.first() {
                    self.reference(
                        name,
                        Span::in_source(span.source, span.start, span.start + name.len()),
                    );
                }
                if segments.len() > 1
                    && let Some(export) = imports::path_export(
                        &self.module_exports,
                        &self.declaration_types.packages,
                        &self.module_path,
                        segments,
                    )
                {
                    let member = segments.last().expect("non-empty path");
                    let symbol_span = match expression {
                        Expr::GenericPath { member_span, .. } => *member_span,
                        _ => member_name_span(*span, member),
                    };
                    self.result.symbols.push(SymbolOccurrence {
                        is_derive_generated: self.inside_derive,
                        external_function: export.external_function,
                        name: member.clone(),
                        span: symbol_span,
                        definition_span: export.span,
                        symbol_id: None,
                        definition_id: export.definition_id,
                        kind: export.kind,
                        is_definition: false,
                        inferred_type: export.inferred_type,
                        detail: export.detail,
                        container: Some(SymbolContainer::Module(export.module_path)),
                    });
                }
                let qualified_name = semantic_segments.join("::");
                if let (Some(member), Some(signature)) =
                    (segments.last(), self.host_functions.get(&qualified_name))
                {
                    let parameters = signature
                        .parameters
                        .as_ref()
                        .map(|parameters| {
                            parameters
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_else(|| "...".into());
                    self.result.symbols.push(SymbolOccurrence {
                        is_derive_generated: self.inside_derive,
                        external_function: None,
                        name: member.clone(),
                        span: member_name_span(*span, member),
                        definition_span: None,
                        symbol_id: None,
                        definition_id: None,
                        kind: SymbolKind::Function,
                        is_definition: false,
                        inferred_type: Some(signature.as_type()),
                        detail: Some(format!(
                            "host fn {qualified_name}({parameters}) -> {}",
                            signature.return_type
                        )),
                        container: None,
                    });
                }
                if let Some((member, owner)) =
                    segments.split_last().filter(|(_, owner)| !owner.is_empty())
                {
                    let trait_name = owner.join("::");
                    let (arguments, symbol_span) = match expression {
                        Expr::GenericPath {
                            owner_arguments,
                            member_span,
                            ..
                        } => (owner_arguments.clone(), *member_span),
                        _ => (Vec::new(), member_name_span(*span, member)),
                    };
                    if let Some((kind, definition_span)) = self.record_trait_path(
                        symbol_span,
                        Type::Named {
                            name: trait_name.clone(),
                            arguments,
                        },
                        None,
                        member,
                    ) {
                        self.result.symbols.push(SymbolOccurrence {
                            is_derive_generated: self.inside_derive,
                            external_function: None,
                            name: member.clone(),
                            span: symbol_span,
                            definition_span,
                            symbol_id: None,
                            definition_id: None,
                            kind,
                            is_definition: false,
                            inferred_type: None,
                            detail: None,
                            container: None,
                        });
                    }
                }
                if let Some((member, owner_segments)) = semantic_segments
                    .split_last()
                    .filter(|(_, owner)| !owner.is_empty())
                {
                    let owner = if owner_segments == ["Self"] {
                        self.self_types.last().and_then(Clone::clone)
                    } else {
                        Some(owner_segments.join("::"))
                    };
                    let (owner_arguments, symbol_span) = match expression {
                        Expr::GenericPath {
                            owner_arguments,
                            member_span,
                            ..
                        } => (owner_arguments.as_slice(), *member_span),
                        _ => (&[][..], member_name_span(*span, member)),
                    };
                    let resolved_method = owner.and_then(|owner| {
                        self.inherent_methods
                            .get(member)
                            .and_then(|methods| methods.iter().find(|method| method.owner == owner))
                            .map(|method| {
                                (method.span, method.detail.clone(), method.owner.clone())
                            })
                            .or_else(|| {
                                self.declaration_types.associated_inherent_method_info(
                                    &owner,
                                    owner_arguments,
                                    &self.module_path,
                                    member,
                                )
                            })
                    });
                    if let Some((definition_span, detail, owner_name)) = resolved_method {
                        self.result.symbols.push(SymbolOccurrence {
                            is_derive_generated: self.inside_derive,
                            external_function: None,
                            name: member.clone(),
                            span: symbol_span,
                            definition_span: Some(definition_span),
                            symbol_id: None,
                            definition_id: None,
                            kind: SymbolKind::Method,
                            is_definition: false,
                            inferred_type: None,
                            detail: Some(detail),
                            container: Some(SymbolContainer::Type(owner_name)),
                        });
                    }
                }
                if !segments.is_empty() {
                    self.variant_symbol_for_path(semantic_segments, *span, true);
                }
            }
            Expr::QualifiedPath {
                target,
                trait_name,
                trait_arguments,
                member,
                span,
                ..
            } => {
                let Some((kind, definition_span)) = self.record_trait_path(
                    *span,
                    Type::Named {
                        name: trait_name.clone(),
                        arguments: trait_arguments.clone(),
                    },
                    Some(target),
                    member,
                ) else {
                    return;
                };
                self.result.symbols.push(SymbolOccurrence {
                    is_derive_generated: self.inside_derive,
                    external_function: None,
                    name: member.clone(),
                    span: member_name_span(*span, member),
                    definition_span,
                    symbol_id: None,
                    definition_id: None,
                    kind,
                    is_definition: false,
                    inferred_type: None,
                    detail: None,
                    container: None,
                });
            }
            Expr::Member {
                object, name, span, ..
            } => {
                self.expression(object);
                if let Some(receiver) = self.expression_ids.get(object) {
                    self.member_receivers
                        .insert(member_name_span(*span, name), receiver);
                }
                self.member_symbol(name, *span, SymbolKind::Field);
            }
            Expr::Index { object, index, .. } => {
                self.expression(object);
                self.expression(index);
            }
            Expr::Tuple { elements, .. } => {
                for element in elements {
                    self.expression(element);
                }
            }
            Expr::Array {
                elements, repeat, ..
            } => {
                for element in elements {
                    self.expression(element);
                }
                if let Some(repeat) = repeat {
                    self.expression(repeat);
                }
            }
            Expr::Try { operand, .. } => self.expression(operand),
            Expr::RecordLiteral { path, fields, span } => {
                if let Some(error) =
                    self.declaration_types
                        .script_access(&self.module_path, path, *span)
                {
                    self.result.diagnostics.push(error);
                }
                let semantic_path = self
                    .expression_ids
                    .get(expression)
                    .and_then(|id| self.host_type_resolutions.expression_path(id))
                    .map(<[String]>::to_vec);
                let semantic_path = semantic_path.as_deref().unwrap_or(path);
                if let Some(name) = path.first() {
                    self.reference(
                        name,
                        Span::in_source(span.source, span.start, span.start + name.len()),
                    );
                }
                let self_expanded;
                let resolved_path = if semantic_path.first().map(String::as_str) == Some("Self")
                    && let Some(self_type) = self.self_types.last().and_then(Option::as_deref)
                {
                    let mut expanded: Vec<String> =
                        self_type.split("::").map(str::to_owned).collect();
                    expanded.extend(semantic_path[1..].iter().cloned());
                    self_expanded = expanded;
                    self_expanded.as_slice()
                } else {
                    semantic_path
                };
                self.variant_symbol_for_path(resolved_path, *span, false);
                let owner = resolved_path.join("::");
                for field in fields {
                    if field.value.span() != field.name_span {
                        self.record_field_symbol(&owner, &field.name, field.name_span);
                    }
                    self.expression(&field.value);
                }
            }
            Expr::Assign { target, value, .. } => {
                self.expression(target);
                self.expression(value);
            }
            Expr::Borrow { target, .. } => self.expression(target),
            Expr::Unary { operand, .. } => self.expression(operand),
            Expr::Cast { operand, .. } => self.expression(operand),
            Expr::Binary { left, right, .. }
            | Expr::Logical { left, right, .. }
            | Expr::Range {
                start: left,
                end: right,
                ..
            } => {
                self.expression(left);
                self.expression(right);
            }
            Expr::Call {
                callee, arguments, ..
            } => {
                if let Expr::Member {
                    object, name, span, ..
                } = callee.as_ref()
                {
                    self.expression(object);
                    if let Some(receiver) = self.expression_ids.get(object) {
                        self.member_receivers
                            .insert(member_name_span(*span, name), receiver);
                    }
                    self.member_symbol(name, *span, SymbolKind::Method);
                } else {
                    self.expression(callee);
                    self.check_associated_call(callee);
                }
                self.record_method_call(expression, callee, arguments);
                for argument in arguments {
                    self.expression(argument);
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(condition);
                self.block(then_branch);
                if let Some(else_branch) = else_branch {
                    self.expression(else_branch);
                }
            }
            Expr::IfLet {
                pattern,
                value,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(value);
                self.with_scope(then_branch.span, |analyzer| {
                    if let Some(resolved) = analyzer.pattern(pattern) {
                        let id = analyzer.pattern_ids.id(pattern);
                        analyzer
                            .result
                            .typeck_results
                            .resolved_patterns
                            .insert(id, resolved.into());
                    }
                    analyzer.block_contents(then_branch);
                });
                if let Some(else_branch) = else_branch {
                    self.expression(else_branch);
                }
            }
            Expr::Match { value, arms, .. } => {
                self.expression(value);
                for arm in arms {
                    self.with_scope(arm.expression.span(), |analyzer| {
                        if let Some(pattern) = analyzer.pattern(&arm.pattern) {
                            let id = analyzer.pattern_ids.id(&arm.pattern);
                            analyzer
                                .result
                                .typeck_results
                                .resolved_patterns
                                .insert(id, pattern.into());
                        }
                        if let Some(guard) = &arm.guard {
                            analyzer.expression(guard);
                        }
                        analyzer.expression(&arm.expression);
                    });
                }
            }
            Expr::Closure {
                parameters, body, ..
            } => {
                self.with_scope(body.span, |analyzer| {
                    for parameter in parameters {
                        analyzer.define(&parameter.name, parameter.span, SymbolKind::Parameter);
                    }
                    analyzer.block_contents(body);
                });
            }
            Expr::Block(block) => self.block(block),
        }
    }

    pub(super) fn block(&mut self, block: &Block) {
        self.with_scope(block.span, |analyzer| analyzer.block_contents(block));
    }

    pub(super) fn block_contents(&mut self, block: &Block) {
        self.statements(&block.statements);
    }
}
