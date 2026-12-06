use super::*;

pub(super) fn install_builtins(environment: &EnvironmentRef) {
    install_builtin_traits(environment);
    install_builtin_structs(environment);
    install_builtin_enums(environment);
    for declaration in rils_builtins::BUILTINS
        .iter()
        .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Primitive)
    {
        let ty = Type::from_primitive_name(declaration.path)
            .expect("primitive declaration has a concrete language type");
        environment.borrow_mut().define(
            declaration.path,
            crate::value::Declaration::BuiltinType(ty),
            false,
            None,
        );
    }
    crate::standard_library::install(environment);
    install_functions(environment);
    install_builtin_modules(environment);
    for name in rils_builtins::builtin_module_members("prelude") {
        if let Some(value) = builtin_variant(environment, name) {
            environment.borrow_mut().define(*name, value, false, None);
        }
    }
}

fn builtin_variant(environment: &EnvironmentRef, path: &str) -> Option<Value> {
    let (owner, variant) = rils_builtins::builtin_variant(path)?;
    let crate::value::Declaration::EnumType(definition) =
        environment.borrow().get_declaration(owner.path)?
    else {
        return None;
    };
    Some(Value::from_callable(Rc::new(VariantConstructor {
        type_definition: definition,
        variant: variant.name.into(),
        environment: environment.clone(),
    })))
}

fn install_functions(environment: &EnvironmentRef) {
    for declaration in rils_builtins::BUILTINS.iter().filter(|item| {
        item.kind == rils_builtins::BuiltinKind::Function
            && (item.native_symbol.is_some() || item.entry.is_some())
    }) {
        let signature =
            rils_frontend::standard_library::erased_standard_function_signature(declaration.path)
                .expect("native standard function has a signature");
        let arity = signature.parameters.as_ref().map(Vec::len);
        let (min_arity, max_arity) = declaration
            .entry
            .map_or((arity.unwrap_or(0), arity.unwrap_or(usize::MAX)), |entry| {
                (entry.min_arity, entry.max_arity)
            });
        let function = Value::from_callable(Rc::new(NativeFunction {
            binding_name: declaration.path,
            name: declaration.path,
            min_arity,
            max_arity,
            signature: Some(signature),
            body: NativeFunctionBody::Symbol(declaration.native_symbol.unwrap_or(declaration.path)),
        }));
        let mut environment = environment.borrow_mut();
        environment.define(declaration.path, function.clone(), false, None);
        if let Some(definition) = declaration.entry.and_then(|entry| entry.macro_definition) {
            environment.define(definition.target, function, false, None);
        }
    }
}

fn install_builtin_modules(environment: &EnvironmentRef) {
    let core = builtin_module(environment, "core");
    let std_definition = builtin_module(environment, "std");
    let prelude = builtin_module(environment, "prelude");
    environment
        .borrow_mut()
        .define("core", crate::value::Declaration::Module(core), false, None);
    environment.borrow_mut().define(
        "std",
        crate::value::Declaration::Module(std_definition),
        false,
        None,
    );
    environment.borrow_mut().define(
        "prelude",
        crate::value::Declaration::Module(prelude),
        false,
        None,
    );
}

fn builtin_module(environment: &EnvironmentRef, path: &str) -> Rc<ModuleValue> {
    let members = Environment::module_child(environment.clone());
    let mut public = HashSet::new();
    for &member in rils_builtins::builtin_module_members(path) {
        let child_path = format!("{path}::{member}");
        let value = if rils_builtins::BUILTIN_MODULES
            .iter()
            .any(|module| module.path == child_path)
            || !rils_builtins::builtin_module_members(&child_path).is_empty()
        {
            Some(crate::value::Binding::Declaration(
                crate::value::Declaration::Module(builtin_module(environment, &child_path)),
            ))
        } else {
            builtin_variant(environment, &child_path)
                .map(crate::value::Binding::Value)
                .or_else(|| {
                    environment
                        .borrow()
                        .binding(&child_path)
                        .or_else(|| {
                            environment
                                .borrow()
                                .binding(rils_builtins::resolve_builtin_import(&child_path))
                        })
                        .or_else(|| environment.borrow().binding(member))
                })
        };
        if let Some(value) = value {
            public.insert(member.to_owned());
            members.borrow_mut().define(member, value, false, None);
        }
    }
    Rc::new(ModuleValue {
        name: path.rsplit("::").next().unwrap_or(path).into(),
        members,
        public: RefCell::new(public),
    })
}

fn install_builtin_structs(environment: &EnvironmentRef) {
    for declaration in rils_frontend::standard_library::builtin_runtime_struct_declarations() {
        let mut associated_types: HashMap<String, HashMap<String, TypeAliasType>> = HashMap::new();
        for ((trait_name, name), target) in &declaration.associated_types {
            associated_types
                .entry(trait_name.clone())
                .or_default()
                .insert(
                    name.clone(),
                    TypeAliasType {
                        name: name.clone(),
                        generic_parameters: Vec::new(),
                        target: target.clone(),
                    },
                );
        }
        environment.borrow_mut().define(
            declaration.name,
            crate::value::Declaration::StructType(Rc::new(StructType {
                field_indices: Default::default(),
                name: declaration.name.into(),
                opaque_native: declaration.opaque_native,
                generic_parameters: declaration.generic_parameters.clone(),
                fields: declaration.fields.clone(),
                methods: Default::default(),
                trait_methods: Default::default(),
                copy_policy: Default::default(),
                trait_instances: Default::default(),
                implemented_traits: Default::default(),
                associated_types: RefCell::new(associated_types),
            })),
            false,
            None,
        );
    }
}

fn install_builtin_enums(environment: &EnvironmentRef) {
    for declaration in rils_frontend::standard_library::builtin_runtime_enum_declarations() {
        let implemented_traits: std::collections::HashSet<String> =
            rils_builtins::builtin(declaration.name)
                .map(|builtin| {
                    builtin
                        .trait_impls
                        .iter()
                        .filter(|implementation| implementation.requirements.is_empty())
                        .map(|implementation| implementation.trait_name.to_owned())
                        .collect()
                })
                .unwrap_or_default();
        environment.borrow_mut().define(
            declaration.name,
            crate::value::Declaration::EnumType(Rc::new(EnumType {
                name: declaration.name.into(),
                host_definition: None,
                generic_parameters: declaration.generic_parameters.clone(),
                variants: declaration.variants.clone(),
                methods: Default::default(),
                trait_methods: Default::default(),
                copy_policy: Default::default(),
                trait_instances: Default::default(),
                implemented_traits: RefCell::new(implemented_traits),
                associated_types: Default::default(),
            })),
            false,
            None,
        );
    }
}

fn install_builtin_traits(environment: &EnvironmentRef) {
    let span = Span::default();
    let self_type = Type::named("Self");
    for declaration in rils_builtins::BUILTINS
        .iter()
        .filter(|declaration| declaration.kind == rils_builtins::BuiltinKind::Trait)
    {
        let source_trait = declaration
            .source
            .map(|source| {
                let tokens = rils_frontend::lexer::lex(source)
                    .expect("generated built-in trait source must lex");
                rils_frontend::parser::parse_builtin_declarations(tokens)
                    .expect("generated built-in trait source must parse")
            })
            .and_then(|program| {
                program
                    .statements
                    .into_iter()
                    .find_map(|statement| match statement {
                        crate::ast::Stmt::Trait {
                            methods,
                            generic_parameters,
                            bounds,
                            ..
                        } => Some((methods, generic_parameters, bounds)),
                        _ => None,
                    })
            })
            .unwrap_or_default();
        let (source_methods, source_generics, source_bounds) = source_trait;
        let associated_types = declaration
            .members
            .iter()
            .filter(|member| member.kind == rils_builtins::BuiltinMemberKind::AssociatedType)
            .map(|member| AssociatedType {
                name: member.name.into(),
                name_span: span,
                generic_parameters: Vec::new(),
                value: None,
                span,
            })
            .collect();
        let methods = declaration
            .members
            .iter()
            .filter(|member| {
                matches!(
                    member.kind,
                    rils_builtins::BuiltinMemberKind::Method
                        | rils_builtins::BuiltinMemberKind::AssociatedFunction
                )
            })
            .map(|member| {
                let Type::Function {
                    parameters: Some(parameters),
                    return_type,
                } = rils_frontend::standard_library::builtin_trait_member_type(
                    declaration.path,
                    &self_type,
                    member.name,
                )
                .expect("built-in trait methods have fixed signatures")
                else {
                    unreachable!("built-in trait methods have fixed signatures");
                };
                let mut parameters = parameters
                    .into_iter()
                    .enumerate()
                    .map(|(index, type_annotation)| Parameter {
                        name: format!("argument{index}"),
                        mutable: false,
                        type_annotation: Some(type_annotation),
                        span,
                    })
                    .collect::<Vec<_>>();
                if let Some(receiver) = member.receiver {
                    let type_annotation = match receiver {
                        rils_builtins::ReceiverMode::Owned => self_type.clone(),
                        rils_builtins::ReceiverMode::Shared => Type::Reference {
                            mutable: false,
                            inner: Box::new(self_type.clone()),
                        },
                        rils_builtins::ReceiverMode::Mutable => Type::Reference {
                            mutable: true,
                            inner: Box::new(self_type.clone()),
                        },
                    };
                    parameters.insert(
                        0,
                        Parameter {
                            name: "self".into(),
                            mutable: false,
                            type_annotation: Some(type_annotation),
                            span,
                        },
                    );
                }
                TraitMethod {
                    attributes: Vec::new(),
                    name: member.name.into(),
                    name_span: span,
                    generic_parameters: source_methods
                        .iter()
                        .find(|method| method.name == member.name)
                        .map(|method| method.generic_parameters.clone())
                        .unwrap_or_else(|| {
                            member
                                .type_parameters
                                .iter()
                                .map(|name| GenericParameter {
                                    is_const: false,
                                    name: (*name).into(),
                                    bounds: Vec::new(),
                                    default: None,
                                    span,
                                })
                                .collect()
                        }),
                    parameters,
                    return_type: Some(*return_type),
                    body: source_methods
                        .iter()
                        .find(|method| method.name == member.name)
                        .and_then(|method| method.body.clone()),
                    span,
                }
            })
            .collect();
        let definition = TraitType {
            name: declaration.path.into(),
            generic_parameters: source_generics,
            bounds: source_bounds,
            associated_types,
            methods,
        };
        let name = definition.name.clone();
        environment.borrow_mut().define(
            name,
            crate::value::Declaration::TraitType(Rc::new(definition)),
            false,
            None,
        );
    }
}
