use super::*;
mod record;

impl Server {
    pub(super) fn completion(&self, params: &Value) -> Result<Value, AnyError> {
        let (_, document, offset) = self.document_and_offset(params)?;
        let host = self.host_for_source(document.source_id);
        let exports = self.external_exports_for_source(document.source_id);
        let prefix = completion_prefix(&document.text, offset);
        let current = self.editor_analysis(document);
        let tokens = document.tokens();
        let slot = tokens.and_then(|tokens| record::RecordSlot::at(tokens, offset, &prefix));
        let repaired = if current.is_none() {
            tokens.and_then(|tokens| record::recover(self, document, tokens, offset, slot.as_ref()))
        } else {
            None
        };
        let editor_analysis = current.or_else(|| repaired.as_ref().map(|view| &view.analysis));
        let declarations = || {
            repaired
                .as_ref()
                .map(|view| &view.declarations)
                .or_else(|| self.completion_declarations(document))
        };
        let file_module = self.document_module(document.source_id);
        let module_at = |at| {
            editor_analysis
                .and_then(|analysis| analysis.lexical_module(document.source_id, at))
                .unwrap_or(&file_module)
        };
        if let Some(slot) = slot {
            let owner = if slot.owner == "Self" || slot.owner.starts_with("Self::") {
                tokens
                    .and_then(|tokens| {
                        record::resolve_self_owner(tokens, slot.owner_offset, &slot.owner)
                    })
                    .unwrap_or_else(|| slot.owner.clone())
            } else {
                slot.owner.clone()
            };
            let Some(fields) = declarations().and_then(|decls| {
                decls.constructor_field_completions(
                    &owner,
                    module_at(slot.owner_offset),
                    document.source_id,
                )
            }) else {
                return Ok(json!([]));
            };
            let items = fields
                .into_iter()
                .filter(|(name, _, _)| name.starts_with(&prefix) && !slot.used.contains(name))
                .map(|(name, detail, span)| {
                    let mut item = declared_completion(&name, SymbolKind::Field, &detail);
                    attach_doc(
                        &mut item,
                        span.and_then(|span| self.symbol_doc(SymbolKind::Field, span)),
                    );
                    item
                })
                .collect::<Vec<_>>();
            return Ok(json!(items));
        }
        if matches!(
            params["context"]["triggerCharacter"].as_str(),
            Some("{" | ",")
        ) {
            return Ok(json!([]));
        }
        if let Some((dot_offset, member_prefix)) = method_completion_target(&document.text, offset)
        {
            let recovered;
            let (current_analysis, active_declarations) = if let Some(analysis) = editor_analysis {
                (Some(analysis), declarations())
            } else {
                let mut source = document.text.clone();
                source.insert_str(offset, "__rils_completion");
                recovered = self
                    .analyze_document_text(document.source_id, &source, &exports)
                    .ok()
                    .or_else(|| {
                        recover_member_completion_analysis(
                            self,
                            &exports,
                            &document.text,
                            dot_offset,
                            document.source_id,
                        )
                    });
                (
                    recovered.as_ref().map(|(analysis, _)| analysis),
                    recovered
                        .as_ref()
                        .map(|(_, decls)| decls)
                        .or_else(declarations),
                )
            };
            if let Some(receiver_type) = current_analysis.and_then(|analysis| {
                receiver_at_dot(analysis, document.source_id, &document.text, dot_offset)
            }) {
                let mut inherent_items = Vec::new();
                let lazy_completions = if current_analysis
                    .is_none_or(|analysis| !analysis.has_member_completions_for(receiver_type))
                {
                    active_declarations.map(|decls| {
                        rils_frontend::analysis::member_completions_for(decls, receiver_type)
                    })
                } else {
                    None
                };
                if let Some(analysis) = current_analysis {
                    let inherent_slice = lazy_completions.as_ref().map_or_else(
                        || analysis.inherent_completions(receiver_type),
                        |c| c.inherent.as_slice(),
                    );
                    let fields = lazy_completions.as_ref().map_or_else(
                        || analysis.declared_fields(receiver_type),
                        |c| c.fields.as_slice(),
                    );
                    let declared_traits = lazy_completions.as_ref().map_or_else(
                        || analysis.declared_trait_members(receiver_type),
                        |c| c.declared_traits.as_slice(),
                    );
                    let native_traits = lazy_completions.as_ref().map_or_else(
                        || analysis.native_trait_members(receiver_type),
                        |c| c.native_traits.as_slice(),
                    );
                    inherent_items.extend(inherent_slice.iter().filter_map(|(name, detail)| {
                        if !name.starts_with(&member_prefix) {
                            return None;
                        }
                        let access = active_declarations.and_then(|decls| {
                            decls.inherent_method_access(
                                receiver_type,
                                name,
                                module_at(dot_offset),
                                document.source_id,
                            )
                        });
                        if access.is_some_and(|(_, visible)| !visible) {
                            return None;
                        }
                        let mut item = json!({
                            "label": detail,
                            "filterText": name,
                            "insertText": name,
                            "kind": 2,
                            "detail": detail,
                        });
                        let span = active_declarations
                            .and_then(|decls| decls.inherent_method_span(receiver_type, name));
                        attach_doc(
                            &mut item,
                            span.and_then(|span| self.symbol_doc(SymbolKind::Method, span)),
                        );
                        Some(item)
                    }));
                    inherent_items.extend(
                        fields
                            .iter()
                            .filter(|(name, _)| name.starts_with(&member_prefix))
                            .filter_map(|(name, ty)| {
                                let index = name.parse::<usize>().ok();
                                let detail = if index.is_some() {
                                    rils_frontend::analysis::field_detail(name, ty)
                                } else {
                                    active_declarations?.visible_field_detail(
                                        receiver_type,
                                        name,
                                        ty,
                                        module_at(dot_offset),
                                        document.source_id,
                                    )?
                                };
                                let mut item =
                                    declared_completion(name, SymbolKind::Field, &detail);
                                if index.is_none() {
                                    let span = active_declarations.and_then(|decls| {
                                        decls.field_definition_span(receiver_type, name)
                                    });
                                    attach_doc(
                                        &mut item,
                                        span.and_then(|span| {
                                            self.symbol_doc(SymbolKind::Field, span)
                                        }),
                                    );
                                }
                                if let Some(index) = index {
                                    item["sortText"] = json!(format!("{index:020}"));
                                }
                                Some(item)
                            }),
                    );
                    // The shared signature has already substituted Self and
                    // associated types; prefer it to generated source symbols.
                    inherent_items.retain(|item| {
                        !declared_traits
                            .iter()
                            .any(|(_, name, _)| item["filterText"].as_str() == Some(name.as_str()))
                    });
                    inherent_items.extend(
                        declared_traits
                            .iter()
                            .chain(analysis.bound_trait_members_at(document.source_id, dot_offset))
                            .filter(|(_, name, _)| name.starts_with(&member_prefix))
                            .map(|(owner, name, signature)| {
                                let label = active_declarations
                                    .and_then(|decls| {
                                        decls.trait_completion_detail(owner, name, signature)
                                    })
                                    .unwrap_or_else(|| function_declaration(name, signature));
                                let mut item = json!({
                                    "label": label,
                                    "filterText": name,
                                    "insertText": name,
                                    "kind": 2,
                                    "detail": format!("{owner}::{name}"),
                                });
                                let span = active_declarations
                                    .and_then(|decls| decls.trait_member_span(owner, name));
                                attach_doc(
                                    &mut item,
                                    span.and_then(|span| self.symbol_doc(SymbolKind::Method, span)),
                                );
                                item
                            }),
                    );
                    inherent_items.extend(native_traits.iter().filter_map(|(owner, name)| {
                        if !name.starts_with(&member_prefix) {
                            return None;
                        }
                        let owner = rils_frontend::standard_library::builtin_trait_name(owner)?;
                        let member = rils_builtins::builtin_member(owner, name)?;
                        builtin_trait_member_completion(receiver_type, owner, member)
                    }));
                }
                let mut candidate_types = Vec::new();
                let mut current = receiver_type.clone();
                let mut is_outer = true;
                let mut seen_candidates = std::collections::HashSet::new();
                for _ in 0..32 {
                    if !seen_candidates.insert(current.to_string()) {
                        break;
                    }
                    candidate_types.push((current.clone(), is_outer));
                    is_outer = false;
                    let unwrapped = match &current {
                        Type::Reference { inner, .. } => inner.as_ref(),
                        other => other,
                    };
                    if let Some(next) =
                        active_declarations.and_then(|decls| decls.deref_target(unwrapped))
                    {
                        current = next;
                    } else if let Type::Named { name, arguments } = unwrapped
                        && matches!(name.as_str(), "Box" | "core::boxed::Box")
                        && arguments.len() == 1
                    {
                        current = arguments[0].clone();
                    } else if matches!(unwrapped, Type::String) {
                        current = Type::Str;
                    } else {
                        break;
                    }
                }
                for (candidate, outer) in &candidate_types {
                    let peeled_candidate = match candidate {
                        Type::Reference { inner, .. } => inner.as_ref(),
                        ty => ty,
                    };
                    if let Type::Named { name, arguments } = peeled_candidate
                        && arguments.is_empty()
                        && (name == "HostHandle" || host.host_type(name).is_some())
                    {
                        inherent_items.extend(host.receiver_methods(name).into_iter().filter_map(
                            |function| {
                                let (_, name) = function.name.rsplit_once("::")?;
                                name.starts_with(&member_prefix).then(|| {
                                    let detail = host_function_detail(name, function);
                                    json!({
                                        "label": detail,
                                        "filterText": name,
                                        "insertText": name,
                                        "kind": 2,
                                        "detail": detail,
                                        "documentation": {
                                            "kind": "markdown",
                                            "value": format!("Host method receiver: `{}`\n\nCapability: `{}`", function.receiver.unwrap().as_str(), function.capability)
                                        }
                                    })
                                })
                            },
                        ));
                    } else if peeled_candidate.is_integer() {
                        inherent_items.extend(
                            rils_builtins::INTEGER_INTRINSICS
                                .iter()
                                .filter(|item| {
                                    item.kind == rils_builtins::IntrinsicKind::Method
                                        && item.name.starts_with(&member_prefix)
                                })
                                .map(|item| intrinsic_completion(item, peeled_candidate)),
                        );
                    } else if peeled_candidate.is_float() {
                        inherent_items.extend(
                            rils_builtins::FLOAT_INTRINSICS
                                .iter()
                                .filter(|item| item.name.starts_with(&member_prefix))
                                .map(|item| intrinsic_completion(item, peeled_candidate)),
                        );
                        if let Some(owner) =
                            rils_frontend::standard_library::builtin_owner_name(peeled_candidate)
                            && let Some(declaration) = rils_builtins::builtin(owner)
                        {
                            inherent_items.extend(
                                declaration
                                    .members
                                    .iter()
                                    .filter(|member| {
                                        member.kind == rils_builtins::BuiltinMemberKind::Method
                                            && member.name.starts_with(&member_prefix)
                                            && rils_frontend::standard_library::builtin_member_for_type(
                                                candidate,
                                                member.name,
                                            )
                                            .is_some()
                                    })
                                    .filter_map(|member| {
                                        builtin_member_completion(peeled_candidate, member)
                                    }),
                            );
                        }
                    } else if let Some(owner) =
                        rils_frontend::standard_library::builtin_owner_name(candidate)
                    {
                        inherent_items.extend(
                            rils_builtins::builtin(owner)
                                .into_iter()
                                .flat_map(|declaration| declaration.members)
                                .filter(|member| {
                                    member.kind == rils_builtins::BuiltinMemberKind::Method
                                        && member.trait_name.is_none()
                                        && member.name.starts_with(&member_prefix)
                                        && (*outer
                                            || member.receiver
                                                != Some(rils_builtins::ReceiverMode::Owned))
                                        && rils_frontend::standard_library::builtin_member_for_type(
                                            candidate,
                                            member.name,
                                        )
                                        .is_some()
                                        && lazy_completions.as_ref().map_or_else(
                                            || {
                                                current_analysis.is_none_or(|analysis| {
                                                    analysis.builtin_member_available(
                                                        peeled_candidate,
                                                        member.name,
                                                    )
                                                })
                                            },
                                            |completions| {
                                                completions.builtin_member_available(
                                                    peeled_candidate,
                                                    member.name,
                                                )
                                            },
                                        )
                                })
                                .filter_map(|member| builtin_member_completion(candidate, member)),
                        );
                    }
                }
                inherent_items
                    .sort_by(|left, right| left["label"].as_str().cmp(&right["label"].as_str()));
                inherent_items.dedup_by(|left, right| left["label"] == right["label"]);
                return Ok(json!(inherent_items));
            }
            return Ok(json!([]));
        }
        let Some((qualifier, member_prefix)) = use_tree_completion_target(&document.text, offset)
            .or_else(|| completion_target(&document.text, offset))
        else {
            let recovered = editor_analysis.is_none().then(|| {
                recover_member_completion_analysis(
                    self,
                    &exports,
                    &document.text,
                    offset,
                    document.source_id,
                )
            });
            let items = unqualified_completions(
                self,
                editor_analysis.or_else(|| {
                    recovered
                        .as_ref()
                        .and_then(|opt| opt.as_ref().map(|(analysis, _)| analysis))
                }),
                document.source_id,
                &document.text,
                offset,
            );
            // An automatic list opened after `= ` can outlive this parse error.
            // Ask the client to query again as the user types the expression.
            if prefix.is_empty()
                && document.analysis.is_err()
                && params["context"]["triggerKind"] == 2
            {
                return Ok(json!({"isIncomplete": true, "items": items}));
            }
            return Ok(json!(items));
        };
        let owner_end = offset.saturating_sub(member_prefix.len() + 2);
        let qualifier = if qualifier == "Self" || qualifier.starts_with("Self::") {
            tokens
                .and_then(|tokens| record::resolve_self_owner(tokens, owner_end, &qualifier))
                .unwrap_or(qualifier)
        } else {
            qualifier
        };
        let resolved_qualifier = resolve_path_alias_at(&document.text, &qualifier, owner_end);
        let mut declared_items = declarations()
            .into_iter()
            .flat_map(|decls| {
                let mut items =
                    decls.path_completions(&qualifier, module_at(owner_end), document.source_id);
                if items.is_empty() && resolved_qualifier != qualifier {
                    items = decls.path_completions(
                        &resolved_qualifier,
                        module_at(owner_end),
                        document.source_id,
                    );
                }
                items
            })
            .filter(|(name, _, _, _)| name.starts_with(&member_prefix))
            .map(|(name, kind, detail, span)| {
                let mut item = declared_completion(&name, kind, &detail);
                attach_doc(&mut item, span.and_then(|span| self.symbol_doc(kind, span)));
                item
            })
            .collect::<Vec<_>>();
        let resolved = editor_analysis.and_then(|analysis| {
            analysis.builtin_associated_owner_at(document.source_id, owner_end)
        });
        let recovered = if resolved.is_none() && declared_items.is_empty() {
            let mut source = document.text.clone();
            source.insert_str(offset, "__rils_completion");
            if offset == document.text.len() {
                source.push(';');
            }
            self.analyze_document_text(document.source_id, &source, &exports)
                .ok()
        } else {
            None
        };
        let resolved = resolved.or_else(|| {
            recovered.as_ref().and_then(|(analysis, _)| {
                analysis.builtin_associated_owner_at(document.source_id, owner_end)
            })
        });
        if let Some(owner) = resolved
            && let Some((declaration, _)) =
                rils_frontend::standard_library::builtin_type_arguments(owner)
        {
            declared_items.extend(
                declaration
                    .members
                    .iter()
                    .filter(|member| {
                        matches!(
                            member.kind,
                            rils_builtins::BuiltinMemberKind::Constant
                                | rils_builtins::BuiltinMemberKind::AssociatedFunction
                                | rils_builtins::BuiltinMemberKind::Method
                        ) && member.name.starts_with(&member_prefix)
                    })
                    .filter_map(|member| builtin_member_completion(owner, member)),
            );
            if let Some(decls) = recovered
                .as_ref()
                .map(|(_, decls)| decls)
                .or_else(declarations)
            {
                declared_items.extend(
                    decls
                        .builtin_inherent_path_completions(owner)
                        .into_iter()
                        .filter(|(name, _, _)| name.starts_with(&member_prefix))
                        .map(|(name, detail, doc)| {
                            let mut item = json!({
                                "label": detail,
                                "filterText": name,
                                "insertText": name,
                                "kind": 2,
                                "detail": detail,
                            });
                            if !doc.is_empty() {
                                item["documentation"] = json!(doc);
                            }
                            item
                        }),
                );
            }
            declared_items.extend(builtin_associated_trait_completions(owner, &member_prefix));
            declared_items
                .sort_by(|left, right| left["label"].as_str().cmp(&right["label"].as_str()));
            declared_items.dedup_by(|left, right| left["filterText"] == right["filterText"]);
            return Ok(json!(declared_items));
        }
        if !declared_items.is_empty() {
            return Ok(json!(declared_items));
        }
        let qualifier = resolved_qualifier;
        if let Some(declaration) = host.host_type(&qualifier)
            && let Some(enum_definition) = &declaration.enum_definition
        {
            let items = enum_definition
                .variants
                .iter()
                .filter(|(name, _)| name.starts_with(&member_prefix))
                .map(|(name, raw)| {
                    let enum_kind = if enum_definition.flags {
                        format!(
                            "{} flags enum ({}, BitFlags)",
                            qualifier, enum_definition.underlying_type
                        )
                    } else {
                        format!("{} enum ({})", qualifier, enum_definition.underlying_type)
                    };
                    json!({
                        "label": name,
                        "filterText": name,
                        "insertText": name,
                        "kind": 20,
                        "detail": format!("{qualifier}::{name} = 0x{raw:x}"),
                        "documentation": {
                            "kind": "markdown",
                            "value": format!("`{enum_kind}`\n\nRaw value: `0x{raw:x}`")
                        },
                        "sortText": format!("0_{name}")
                    })
                })
                .collect::<Vec<_>>();
            return Ok(json!(items));
        }
        let nested_prefix = format!("{qualifier}::");
        let mut module_names = HashSet::new();
        let mut items = Vec::new();

        for child in rils_builtins::builtin_module_members(&qualifier) {
            if child.starts_with(&member_prefix) && module_names.insert((*child).to_owned()) {
                let path = format!("{qualifier}::{child}");
                let declaration = rils_builtins::builtin(&path)
                    .or_else(|| {
                        rils_builtins::builtin(rils_builtins::resolve_builtin_import(&path))
                    })
                    .or_else(|| rils_builtins::builtin(child));
                let kind = if rils_builtins::builtin_variant(&path).is_some() {
                    20
                } else {
                    declaration.map_or(9, |declaration| match declaration.kind {
                        rils_builtins::BuiltinKind::Module => 9,
                        rils_builtins::BuiltinKind::Function
                        | rils_builtins::BuiltinKind::Macro => 3,
                        rils_builtins::BuiltinKind::Trait => 8,
                        _ => 7,
                    })
                };
                let mut item = json!({
                    "label": child,
                    "kind": kind,
                    "detail": format!("built-in {}::{child}", qualifier),
                    "sortText": format!("0_{child}")
                });
                if let Some(doc) = declaration
                    .map(|declaration| declaration.documentation)
                    .filter(|doc| !doc.is_empty())
                    .or_else(|| rils_builtins::builtin_module_documentation(&path))
                {
                    item["documentation"] = json!({
                        "kind": "markdown",
                        "value": doc,
                    });
                }
                items.push(item);
            }
        }

        for module in host.modules() {
            let Some(remainder) = module.name.strip_prefix(&nested_prefix) else {
                continue;
            };
            let child = remainder.split("::").next().unwrap_or(remainder);
            if child.starts_with(&member_prefix) && module_names.insert(child.to_owned()) {
                let full_name = format!("{qualifier}::{child}");
                items.push(json!({
                    "label": child,
                    "kind": 9,
                    "detail": format!("host module {full_name}"),
                    "sortText": format!("0_{child}")
                }));
            }
        }
        for declaration in host.types() {
            let Some(remainder) = declaration.name.strip_prefix(&nested_prefix) else {
                continue;
            };
            let child = remainder.split("::").next().unwrap_or(remainder);
            if !child.starts_with(&member_prefix) || !module_names.insert(child.to_owned()) {
                continue;
            }
            let is_nested_module = remainder.contains("::");
            let full_name = format!("{qualifier}::{child}");
            items.push(json!({
                "label": child,
                "kind": if is_nested_module { 9 } else { 13 },
                "detail": if is_nested_module {
                    format!("host module {full_name}")
                } else {
                    format!("host type {full_name}")
                },
                "sortText": format!("0_{child}")
            }));
        }
        for function in host.functions() {
            let Ok((module, name)) = split_qualified_name(&function.name) else {
                continue;
            };
            if module != qualifier || !name.starts_with(&member_prefix) {
                continue;
            }
            let declaration = signature_declaration(name, &function.signature);
            items.push(json!({
                "label": declaration,
                "filterText": name,
                "insertText": name,
                "kind": 3,
                "detail": declaration,
                "documentation": {
                    "kind": "markdown",
                    "value": format!(
                        "```rils\n{}\n```\n\nHost capability: `{}`",
                        signature_declaration(&function.name, &function.signature),
                        function.capability
                    )
                },
                "sortText": format!("1_{name}")
            }));
        }
        let decls = declarations();
        let completion_exports = if exports.is_empty() {
            decls
                .as_ref()
                .map_or(exports.as_ref(), |decls| decls.module_exports())
        } else {
            &exports
        };
        crate::project_completion::add_project_completions(
            self,
            &crate::project_completion::ProjectCompletionQuery {
                current_source: document.source_id,
                exports: completion_exports,
                declarations: decls,
                current: module_at(owner_end),
                qualifier: &qualifier,
                member_prefix: &member_prefix,
            },
            &mut module_names,
            &mut items,
        );
        items.sort_by(|left, right| left["sortText"].as_str().cmp(&right["sortText"].as_str()));
        items.dedup_by(|left, right| left["label"] == right["label"]);
        Ok(json!(items))
    }
}

fn unqualified_completions(
    server: &Server,
    document_analysis: Option<&DocumentAnalysis>,
    source_id: SourceId,
    source: &str,
    offset: usize,
) -> Vec<Value> {
    let prefix = completion_prefix(source, offset);
    let mut items = Vec::new();
    let mut names = HashSet::new();

    for keyword in [
        "as", "break", "const", "continue", "crate", "else", "enum", "false", "fn", "for", "if",
        "impl", "in", "let", "loop", "macro", "match", "mod", "mut", "pub", "return", "self",
        "static", "struct", "super", "trait", "true", "type", "use", "while",
    ] {
        if keyword.starts_with(&prefix) && names.insert(keyword.to_owned()) {
            items.push(json!({
                "label": keyword,
                "filterText": keyword,
                "insertText": keyword,
                "kind": 14,
                "detail": "Rils keyword",
                "sortText": format!("0_{keyword}"),
            }));
        }
    }
    for definition in rils_builtins::STANDARD_NATIVE_MACROS {
        let macro_name = format!("{}!", definition.name);
        if macro_name
            .trim_end_matches('!')
            .starts_with(prefix.trim_end_matches('!'))
            && names.insert(macro_name.to_owned())
        {
            let mut item = json!({
                "label": macro_name,
                "filterText": macro_name,
                "insertText": macro_name,
                "kind": 3,
                "detail": "built-in macro",
                "sortText": format!("1_{macro_name}"),
            });
            if let Some(declaration) = rils_builtins::macro_declaration(definition.name)
                && !declaration.documentation.is_empty()
            {
                item["documentation"] = json!({
                    "kind": "markdown",
                    "value": declaration.documentation,
                });
            }
            items.push(item);
        }
    }
    if let Some(analysis) = document_analysis {
        for symbol in analysis.visible_names(source_id, offset) {
            if symbol.is_non_prelude_builtin
                || !symbol.name.starts_with(&prefix)
                || !names.insert(symbol.name.clone())
            {
                continue;
            }
            let label = if symbol.kind == SymbolKind::Macro {
                format!("{}!", symbol.name)
            } else {
                symbol.name.clone()
            };
            let mut item = json!({
                "label": label,
                "filterText": symbol.name,
                "insertText": label,
                "kind": completion_kind(symbol.kind),
                "sortText": format!("2_{}", symbol.name),
            });
            if let Some(detail) = symbol.detail {
                item["detail"] = json!(detail);
            }
            let doc = if symbol.kind == SymbolKind::Module {
                let dep_doc = symbol
                    .canonical_path
                    .as_deref()
                    .filter(|path| !path.contains("::"))
                    .and_then(|crate_name| server.dependency_crate_doc(source_id, crate_name));
                dep_doc.or_else(|| {
                    let target_source = symbol
                        .canonical_path
                        .as_deref()
                        .and_then(|path| server.module_source_by_path(source_id, path));
                    server.module_doc(target_source, symbol.definition_span)
                })
            } else {
                symbol
                    .definition_span
                    .and_then(|span| server.symbol_doc(symbol.kind, span))
            };
            attach_doc(&mut item, doc);
            items.push(item);
        }
    }
    items.sort_by(|left, right| left["sortText"].as_str().cmp(&right["sortText"].as_str()));
    items
}

fn completion_prefix(source: &str, offset: usize) -> String {
    let end = floor_char_boundary(source, offset.min(source.len()));
    let before = &source[..end];
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, character)| *character == '_' || character.is_alphanumeric())
        .last()
        .map_or(before.len(), |(index, _)| index);
    before[start..].to_owned()
}

fn completion_kind(kind: SymbolKind) -> u32 {
    match kind {
        SymbolKind::Variable | SymbolKind::Parameter => 6,
        SymbolKind::Function | SymbolKind::Macro => 3,
        SymbolKind::Type => 7,
        SymbolKind::Trait => 8,
        SymbolKind::Method => 2,
        SymbolKind::Field => 5,
        SymbolKind::Variant => 20,
        SymbolKind::Module => 9,
    }
}

fn attach_doc(item: &mut Value, doc: Option<String>) {
    if let Some(doc) = doc {
        item["documentation"] = doc_comments::markdown_doc(&doc);
    }
}

fn declared_completion(name: &str, kind: SymbolKind, detail: &str) -> Value {
    json!({"label": name, "filterText": name, "insertText": name,
           "kind": completion_kind(kind), "detail": detail})
}

fn builtin_associated_trait_completions(owner: &Type, prefix: &str) -> Vec<Value> {
    let mut items = Vec::new();
    let owner_key = match owner {
        Type::String => Some("string"),
        Type::Option(_) => Some("Option"),
        Type::Result(_, _) => Some("Result"),
        Type::Named { name, .. } => rils_frontend::standard_library::builtin_type_name(name),
        _ => None,
    };
    if "from".starts_with(prefix) {
        let label = "fn from(value: T) -> Self";
        items.push(json!({
            "label": label,
            "filterText": "from",
            "insertText": "from",
            "kind": 3,
            "detail": "core::convert::From::from",
        }));
    }
    if "from_iter".starts_with(prefix) {
        let supports_from_iter = owner_key.is_some_and(|key| {
            rils_frontend::builtin_impls().iter().any(|implementation| {
                let impl_key = match &implementation.target {
                    Type::String => Some("string"),
                    Type::Option(_) => Some("Option"),
                    Type::Result(_, _) => Some("Result"),
                    Type::Named { name, .. } => {
                        rils_frontend::standard_library::builtin_type_name(name)
                    }
                    _ => None,
                };
                impl_key == Some(key)
                    && implementation
                        .methods
                        .iter()
                        .any(|method| method.name == "from_iter")
            })
        });
        if supports_from_iter {
            let label = "fn from_iter<I: IntoIterator<Item = A>>(iter: I) -> Self";
            items.push(json!({
                "label": label,
                "filterText": "from_iter",
                "insertText": "from_iter",
                "kind": 3,
                "detail": "core::iter::FromIterator::from_iter",
            }));
        }
    }
    items
}

fn recover_member_completion_analysis(
    server: &Server,
    exports: &rils_frontend::exports::ExportTable,
    source: &str,
    dot_offset: usize,
    source_id: SourceId,
) -> Option<(DocumentAnalysis, DeclarationTypeResolver)> {
    source[..dot_offset]
        .match_indices(';')
        .map(|(index, _)| index + 1)
        .rev()
        .find_map(|end| {
            let candidate = close_open_delimiters(&source[..end]);
            server
                .analyze_document_text(source_id, &candidate, exports)
                .ok()
        })
}

fn close_open_delimiters(source: &str) -> String {
    let mut delimiters = Vec::new();
    let bytes = source.as_bytes();
    let mut index = 0;
    let mut previous_is_ident = false;
    while index < bytes.len() {
        let ch = source[index..].chars().next().expect("valid char boundary");
        let ch_len = ch.len_utf8();
        if ch == '/' && bytes.get(index + 1) == Some(&b'/') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            previous_is_ident = false;
            continue;
        }
        if ch == 'r' && !previous_is_ident {
            let rest = &bytes[index + 1..];
            let hashes = rest.iter().take_while(|&&byte| byte == b'#').count();
            if rest.get(hashes) == Some(&b'"') {
                index += 1 + hashes + 1;
                while index < bytes.len() {
                    if bytes[index] == b'"'
                        && bytes.len() - (index + 1) >= hashes
                        && bytes[index + 1..index + 1 + hashes]
                            .iter()
                            .all(|&byte| byte == b'#')
                    {
                        index += 1 + hashes;
                        break;
                    }
                    index += 1;
                }
                previous_is_ident = false;
                continue;
            }
        }
        if ch == '"' || ch == '\'' {
            let quote = ch as u8;
            index += 1;
            let mut escaped = false;
            while index < bytes.len() {
                let byte = bytes[index];
                index += 1;
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == quote {
                    break;
                }
            }
            previous_is_ident = false;
            continue;
        }
        match ch {
            '(' => delimiters.push(')'),
            '[' => delimiters.push(']'),
            '{' => delimiters.push('}'),
            ')' | ']' | '}' if delimiters.last() == Some(&ch) => {
                delimiters.pop();
            }
            _ => {}
        }
        previous_is_ident = ch == '_' || ch.is_alphanumeric();
        index += ch_len;
    }
    let mut completed = source.to_owned();
    completed.extend(delimiters.into_iter().rev());
    completed
}
