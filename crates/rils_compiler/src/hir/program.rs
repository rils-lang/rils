use super::*;

pub(crate) fn lower_with_host(
    program: &Program,
    host: &HostContract,
    analysis: &rils_frontend::analysis::DocumentAnalysis,
    sources: Vec<SourceFile>,
    entry: Option<rils_frontend::DefId>,
) -> Result<HirProgram, CompileError> {
    let units = [ProgramUnit {
        module_path: Vec::new(),
        program,
        source: SourceId::UNKNOWN,
    }];
    ProgramLowerer::new(&units, host, analysis, None)?.lower(
        &units,
        [("", program)],
        sources,
        entry,
    )
}

pub(crate) fn lower_project_with_host(
    syntax: &rils_frontend::ProjectSyntax,
    modules: &rils_frontend::ModuleGraph,
    host: &HostContract,
    analysis: &rils_frontend::analysis::DocumentAnalysis,
    sources: Vec<SourceFile>,
    entry: Option<rils_frontend::DefId>,
) -> Result<HirProgram, CompileError> {
    let root = syntax.root_program();
    let mut units = Vec::with_capacity(syntax.modules().len() + 1);
    if !root.statements.is_empty() {
        units.push(ProgramUnit {
            module_path: Vec::new(),
            program: &root,
            source: SourceId::UNKNOWN,
        });
    }
    units.extend(syntax.modules().filter_map(|(id, program)| {
        let module = modules.module(id)?;
        Some(ProgramUnit {
            module_path: module_path_segments(&module.path),
            program,
            source: module.source.unwrap_or(SourceId::UNKNOWN),
        })
    }));
    let mut initializers = vec![("", &root)];
    for (id, program) in syntax.modules_in_initialization_order(modules) {
        let module = modules.module(id).ok_or_else(|| {
            CompileError::new(
                "project module is missing from the module graph",
                program
                    .statements
                    .first()
                    .map(Stmt::span)
                    .unwrap_or_default(),
            )
        })?;
        initializers.push((&module.path, program));
    }
    ProgramLowerer::new(&units, host, analysis, Some(modules))?.lower(
        &units,
        initializers,
        sources,
        entry,
    )
}

pub(crate) fn lower_project_to_mir_with_cache(
    syntax: &rils_frontend::ProjectSyntax,
    modules: &rils_frontend::ModuleGraph,
    host: &HostContract,
    analysis: &rils_frontend::analysis::DocumentAnalysis,
    sources: Vec<SourceFile>,
    entry: Option<rils_frontend::DefId>,
    cache: Option<&mut crate::incremental::FunctionUnitCache>,
) -> Result<
    (
        crate::mir::MirProgram,
        crate::incremental::IncrementalLoweringStats,
    ),
    CompileError,
> {
    let root = syntax.root_program();
    let mut units = Vec::with_capacity(syntax.modules().len() + 1);
    if !root.statements.is_empty() {
        units.push(ProgramUnit {
            module_path: Vec::new(),
            program: &root,
            source: SourceId::UNKNOWN,
        });
    }
    units.extend(syntax.modules().filter_map(|(id, program)| {
        let module = modules.module(id)?;
        Some(ProgramUnit {
            module_path: module_path_segments(&module.path),
            program,
            source: module.source.unwrap_or(SourceId::UNKNOWN),
        })
    }));
    let mut initializers = vec![("", &root)];
    for (id, program) in syntax.modules_in_initialization_order(modules) {
        let module = modules.module(id).ok_or_else(|| {
            CompileError::new(
                "project module is missing from the module graph",
                program
                    .statements
                    .first()
                    .map(Stmt::span)
                    .unwrap_or_default(),
            )
        })?;
        initializers.push((&module.path, program));
    }
    ProgramLowerer::new(&units, host, analysis, Some(modules))?.lower_to_mir_with_cache(
        &units,
        initializers,
        sources,
        entry,
        cache,
    )
}

pub(super) struct ProgramUnit<'a> {
    pub(super) module_path: Vec<String>,
    pub(super) program: &'a Program,
    pub(super) source: SourceId,
}

fn module_path_segments(path: &str) -> Vec<String> {
    path.split("::")
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect()
}

pub(super) struct ProgramLowerer {
    pub(super) functions: HashMap<String, FunctionId>,
    pub(super) methods: HashMap<String, MethodInfo>,
    pub(super) types: TypeSymbols,
    pub(super) type_definitions: Vec<HirTypeDefinition>,
    pub(super) host_functions: HashMap<String, Vec<HostFunctionDeclaration>>,
    pub(super) host_methods: HashMap<String, Vec<HostFunctionDeclaration>>,
    pub(super) host_contract: HostContract,
    pub(super) expression_ids: rils_frontend::semantic::ExpressionIdentityMap,
    pub(super) typeck_results: rils_frontend::semantic::TypeckResults,
    pub(super) def_map: rils_frontend::semantic::DefMap,
    pub(super) declaration_types: rils_frontend::semantic::DeclarationTypeResolver,
    pub(super) resolved_definitions: HashMap<rils_frontend::DefId, MethodInfo>,
    pub(super) trait_callables: TraitCallables,
    pub(super) shared_projections:
        HashMap<rils_frontend::BodyId, Vec<rils_frontend::SharedProjectionConstraint>>,
}

impl ProgramLowerer {
    fn new(
        units: &[ProgramUnit<'_>],
        host: &HostContract,
        analysis: &rils_frontend::analysis::DocumentAnalysis,
        graph: Option<&rils_frontend::ModuleGraph>,
    ) -> Result<Self, CompileError> {
        let mut functions = HashMap::new();
        let mut types = TypeSymbols::default();
        let mut type_definitions = Vec::new();
        for declaration in rils_frontend::standard_library::builtin_struct_declarations() {
            types
                .names
                .insert(declaration.name.into(), type_definitions.len());
            type_definitions.push(HirTypeDefinition::Struct {
                name: declaration.name.into(),
                opaque_native: declaration.opaque_native,
                generic_parameters: declaration.generic_parameters.clone(),
                fields: declaration.fields.clone(),
            });
        }
        for declaration in rils_frontend::standard_library::builtin_enum_declarations() {
            types
                .names
                .insert(declaration.name.into(), type_definitions.len());
            type_definitions.push(HirTypeDefinition::Enum {
                name: declaration.name.into(),
                generic_parameters: declaration.generic_parameters.clone(),
                variants: declaration.variants.clone(),
            });
        }
        for declaration in host.types() {
            let Some(host_enum) = declaration.enum_definition.as_ref() else {
                continue;
            };
            let id = type_definitions.len();
            types.names.insert(declaration.name.clone(), id);
            if let Some(short_name) = declaration.name.rsplit("::").next() {
                types.names.entry(short_name.to_owned()).or_insert(id);
            }
            type_definitions.push(HirTypeDefinition::Enum {
                name: declaration.name.clone(),
                generic_parameters: Vec::new(),
                variants: host_enum.rils_variants(),
            });
        }
        for unit in units {
            for statement in &unit.program.statements {
                if let Some(declaration) = function_declaration(statement) {
                    let qualified = qualified_name(&unit.module_path, declaration.name);
                    let id = functions.values().copied().max().unwrap_or(0) + 1;
                    if functions.insert(qualified.clone(), id).is_some() {
                        return Err(CompileError::unsupported(
                            format!("duplicate function `{qualified}`"),
                            declaration.span,
                        ));
                    }
                    functions.entry(declaration.name.to_string()).or_insert(id);
                }
                let definition = match statement {
                    Stmt::Struct {
                        name,
                        attributes,
                        generic_parameters,
                        fields,
                        ..
                    } => Some(HirTypeDefinition::Struct {
                        name: rils_frontend::semantic::source_type_path(&unit.module_path, name),
                        opaque_native: rils_frontend::ast::has_compiler_internal_attribute(
                            attributes,
                        ),
                        generic_parameters: generic_parameters.clone(),
                        fields: fields.iter().map(|field| field.field.clone()).collect(),
                    }),
                    Stmt::Enum {
                        name,
                        generic_parameters,
                        variants,
                        ..
                    } => Some(HirTypeDefinition::Enum {
                        name: rils_frontend::semantic::source_type_path(&unit.module_path, name),
                        generic_parameters: generic_parameters.clone(),
                        variants: variants.clone(),
                    }),
                    _ => None,
                };
                if let Some(definition) = definition {
                    let name = match &definition {
                        HirTypeDefinition::Struct { name, .. }
                        | HirTypeDefinition::Enum { name, .. } => name.clone(),
                    };
                    let id = type_definitions.len();
                    types.names.insert(name, id);
                    if let Stmt::Struct { name_span, .. } | Stmt::Enum { name_span, .. } = statement
                    {
                        types.declarations.insert(*name_span, id);
                    }
                    if let Stmt::Struct { name, .. } | Stmt::Enum { name, .. } = statement {
                        types.names.entry(name.clone()).or_insert(id);
                    }
                    type_definitions.push(definition);
                }
            }
            collect_nested_symbols(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &mut functions,
                &mut types,
                &mut type_definitions,
            )?;
        }

        let programs = units
            .iter()
            .map(|unit| (unit.module_path.as_slice(), unit.program));
        let mut declaration_types = match graph {
            Some(graph) => rils_frontend::semantic::DeclarationTypeResolver::from_project_programs(
                programs, graph,
            ),
            None => rils_frontend::semantic::DeclarationTypeResolver::from_programs(programs),
        };
        declaration_types.extend_host_contract(host);
        let mut methods = HashMap::new();
        let mut next_method_id = functions.values().copied().max().unwrap_or(0) + 1;
        for unit in units {
            collect_method_symbols(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &mut next_method_id,
                &mut methods,
                &declaration_types,
            );
        }
        let mut declarations = Vec::new();
        for unit in units {
            declarations.extend(unit.program.statements.iter().filter_map(|statement| {
                let mut declaration = function_declaration(statement)?;
                declaration.qualified_name = qualified_name(&unit.module_path, declaration.name);
                Some((functions[&declaration.qualified_name], declaration))
            }));
            collect_nested_function_declarations(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &functions,
                &mut declarations,
            );
            collect_method_declarations(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &methods,
                &mut declarations,
                &declaration_types,
            );
        }
        let method_by_function = methods
            .values()
            .map(|method| (method.function, *method))
            .collect::<HashMap<_, _>>();
        let resolved_definitions = declarations
            .iter()
            .filter_map(|(function, declaration)| {
                let definition = declaration
                    .source_method
                    .as_ref()
                    .and_then(|method| analysis.def_map.method_resolution(method))
                    .or_else(|| analysis.def_map.resolution(declaration.name_span))?;
                let callable = method_by_function
                    .get(function)
                    .copied()
                    .unwrap_or(MethodInfo {
                        function: *function,
                        receiver: None,
                        source: declaration.name_span.source,
                    });
                Some((definition, callable))
            })
            .collect();
        let mut public_symbols = HashSet::new();
        for unit in units {
            collect_public_symbols(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &mut public_symbols,
            );
        }
        for unit in units {
            collect_use_aliases(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &mut functions,
                &mut types.names,
                &public_symbols,
                &analysis.module_imports,
            );
        }
        let mut host_functions = host.function_overloads();
        for unit in units {
            collect_host_use_aliases(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &mut host_functions,
            );
        }
        let host_methods = host.method_function_overloads();
        let mut expression_ids = rils_frontend::semantic::ExpressionIdentityMap::default();
        for unit in units {
            expression_ids.extend(rils_frontend::semantic::ExpressionIdentityMap::allocate(
                unit.program,
                unit.source,
            ));
        }
        let mut trait_callables = TraitCallables::new();
        for unit in units {
            collect_trait_callables(
                &unit.program.statements,
                &unit.module_path,
                &declaration_types,
                &methods,
                &mut trait_callables,
            );
        }
        super::signatures::resolve_field_types(&mut type_definitions, &declaration_types);
        Ok(Self {
            functions,
            methods,
            types,
            type_definitions,
            host_functions,
            host_methods,
            host_contract: host.clone(),
            expression_ids,
            typeck_results: analysis.typeck_results.clone(),
            def_map: analysis.def_map.clone(),
            declaration_types,
            resolved_definitions,
            trait_callables,
            shared_projections: analysis.generic_shared_projections.clone(),
        })
    }

    fn lower<'p>(
        self,
        units: &[ProgramUnit<'p>],
        initializers: impl IntoIterator<Item = (&'p str, &'p Program)>,
        sources: Vec<SourceFile>,
        entry: Option<rils_frontend::DefId>,
    ) -> Result<HirProgram, CompileError> {
        let initializers = initializers.into_iter().collect::<Vec<_>>();
        let (functions, data, module_slots, iterators, trait_implementations) =
            self.lower_bodies(units, &initializers, entry)?;
        Ok(HirProgram {
            data,
            module_slots,
            sources,
            functions,
            types: self.type_definitions,
            iterators,
            trait_implementations,
            entry: 0,
        })
    }

    #[allow(
        clippy::type_complexity,
        reason = "private helper separating the borrowed lowering phase from moving `type_definitions`"
    )]
    fn lower_bodies<'a>(
        &'a self,
        units: &[ProgramUnit<'a>],
        initializers: &[(&'a str, &'a Program)],
        entry: Option<rils_frontend::DefId>,
    ) -> Result<
        (
            Vec<HirFunction>,
            Vec<rils_frontend::constant_data::DataSlot>,
            HashMap<rils_frontend::DefId, usize>,
            HashMap<String, HirIteratorMethods>,
            Vec<HirTraitImplementation>,
        ),
        CompileError,
    > {
        for unit in units {
            reject_unchecked_callable_bounds(&unit.program.statements)?;
        }
        let mut declarations = Vec::new();
        for unit in units {
            declarations.extend(unit.program.statements.iter().filter_map(|statement| {
                let mut declaration = function_declaration(statement)?;
                declaration.qualified_name = qualified_name(&unit.module_path, declaration.name);
                Some((self.functions[&declaration.qualified_name], declaration))
            }));
            collect_nested_function_declarations(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &self.functions,
                &mut declarations,
            );
            collect_method_declarations(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                &self.methods,
                &mut declarations,
                &self.declaration_types,
            );
        }
        declarations.sort_by_key(|(id, _)| *id);
        let module_bindings =
            module_bindings::ModuleBindings::new(&self.declaration_types, &self.def_map, &[]);
        let generated = GeneratedFunctions {
            module_bindings: Rc::new(RefCell::new(module_bindings)),
            concrete_types: Rc::new(RefCell::new(HashSet::new())),
            callbacks: Rc::new(RefCell::new(HashSet::new())),
            trait_instances: Rc::new(RefCell::new(HashSet::new())),
            templates: Rc::new(
                declarations
                    .iter()
                    .filter(|(_, declaration)| !declaration.generic_parameters.is_empty())
                    .map(|(id, declaration)| (*id, declaration.clone()))
                    .collect(),
            ),
            shared_projections: Rc::new(self.shared_projections.clone()),
            instances: Rc::new(RefCell::new(HashMap::new())),
            native_instances: Rc::new(RefCell::new(HashMap::new())),
            import_instances: Rc::new(RefCell::new(HashMap::new())),
            import_records: Rc::new(RefCell::new(HashMap::new())),
            observer: Rc::new(RefCell::new(None)),
            instance_depth: Rc::new(Cell::new(0)),
            next_id: Rc::new(Cell::new(
                self.methods
                    .values()
                    .map(|method| method.function)
                    .chain(self.functions.values().copied())
                    .max()
                    .unwrap_or(0)
                    + 1,
            )),
            functions: Rc::new(RefCell::new(Vec::new())),
        };
        let mut lowered = Vec::with_capacity(self.functions.len() + 1);
        let mut entry_function = FunctionLowerer::new(
            &self.functions,
            &self.types,
            &self.type_definitions,
            &self.host_functions,
            &self.host_methods,
            &self.host_contract,
            &self.expression_ids,
            &self.typeck_results,
            &self.def_map,
            &self.declaration_types,
            &self.resolved_definitions,
            &self.trait_callables,
            generated.clone(),
        )
        .lower_entry(initializers.iter().copied())?;
        if let Some(entry) = entry {
            let function = self
                .resolved_definitions
                .get(&entry)
                .ok_or_else(|| {
                    CompileError::new(
                        "project entry has no lowered function identity",
                        Span::default(),
                    )
                })?
                .function;
            entry_function.statements.push(HirStatement::Expression {
                expression: HirExpression::Call {
                    function,
                    arguments: Vec::new(),
                    span: Span::default(),
                },
                terminated: false,
                span: Span::default(),
            });
            if let Some(Type::Function { return_type, .. }) = self
                .def_map
                .definition(entry)
                .and_then(|definition| definition.inferred_type.as_ref())
            {
                let resolved = self.declaration_types.resolve_canonical(return_type);
                if resolved.is_concrete_type() {
                    entry_function.return_type = resolved;
                }
            }
        }
        lowered.push((0, entry_function));

        for (id, declaration) in declarations {
            if !declaration.generic_parameters.is_empty() {
                continue;
            }
            lowered.push((
                id,
                FunctionLowerer::new(
                    &self.functions,
                    &self.types,
                    &self.type_definitions,
                    &self.host_functions,
                    &self.host_methods,
                    &self.host_contract,
                    &self.expression_ids,
                    &self.typeck_results,
                    &self.def_map,
                    &self.declaration_types,
                    &self.resolved_definitions,
                    &self.trait_callables,
                    generated.clone(),
                )
                .lower_function(declaration)?,
            ));
        }
        let mut trait_implementations = trait_implementations(&self.methods);
        for unit in units {
            collect_marker_trait_implementations(
                &unit.program.statements,
                &mut unit.module_path.clone(),
                unit.source,
                &mut trait_implementations,
                &self.declaration_types,
            );
        }
        for declaration in self
            .host_contract
            .types()
            .filter(|declaration| declaration.enum_definition.is_some())
        {
            trait_implementations.push(HirTraitImplementation {
                target: declaration.name.clone(),
                trait_name: "Copy".into(),
                source: units
                    .first()
                    .map_or(crate::SourceId::UNKNOWN, |unit| unit.source),
                methods: HashMap::new(),
                generic_methods: Vec::new(),
            });
        }
        let mut iterators = iterator_methods(&self.methods);
        let registry_lowerer = FunctionLowerer::new(
            &self.functions,
            &self.types,
            &self.type_definitions,
            &self.host_functions,
            &self.host_methods,
            &self.host_contract,
            &self.expression_ids,
            &self.typeck_results,
            &self.def_map,
            &self.declaration_types,
            &self.resolved_definitions,
            &self.trait_callables,
            generated.clone(),
        );
        registry_lowerer.instantiate_trait_tables(&mut iterators, &mut trait_implementations)?;
        let mut generated_functions = generated.functions.borrow_mut();
        generated_functions.sort_by_key(|(id, _)| *id);
        lowered.extend(generated_functions.drain(..));
        let lowered = function_ids::compact(lowered, &mut iterators, &mut trait_implementations)?;
        let data = std::mem::take(&mut generated.module_bindings.borrow_mut().data);
        let module_slots = std::mem::take(&mut generated.module_bindings.borrow_mut().slots);
        Ok((
            lowered,
            data,
            module_slots,
            iterators,
            trait_implementations,
        ))
    }
}

pub(super) fn reject_unchecked_callable_bounds(statements: &[Stmt]) -> Result<(), CompileError> {
    for statement in statements {
        match statement {
            Stmt::Function { body, .. } => {
                reject_unchecked_callable_bounds(&body.statements)?;
            }
            Stmt::Impl {
                generic_parameters,
                methods,
                ..
            } => {
                reject_callable_parameters(generic_parameters)?;
                for method in methods {
                    reject_unchecked_callable_bounds(&method.body.statements)?;
                }
            }
            Stmt::Struct {
                generic_parameters, ..
            }
            | Stmt::Enum {
                generic_parameters, ..
            }
            | Stmt::TypeAlias {
                generic_parameters, ..
            } => {
                reject_callable_parameters(generic_parameters)?;
            }
            Stmt::Module {
                statements: Some(children),
                ..
            } => {
                reject_unchecked_callable_bounds(children)?;
            }
            Stmt::While { body, .. } | Stmt::Loop { body, .. } | Stmt::For { body, .. } => {
                reject_unchecked_callable_bounds(&body.statements)?;
            }
            _ => {}
        }
    }
    Ok(())
}

pub(super) fn reject_callable_parameters(
    parameters: &[rils_frontend::ast::GenericParameter],
) -> Result<(), CompileError> {
    for parameter in parameters {
        if parameter.bounds.iter().any(|bound| {
            matches!(bound, Type::Named { name, .. } if rils_stdlib::stdlib::ops::callable_trait_kind(name).is_some())
        }) {
            return Err(CompileError::unsupported(
                "callable bounds on type declarations and impl parameters are not supported by the bytecode backend yet",
                parameter.span,
            ));
        }
    }
    Ok(())
}
