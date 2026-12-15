//! Binds declaration-exported trait bodies to native receivers.

use super::*;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub(in crate::interpreter) struct BuiltinDefaultKey {
    target: Type,
    trait_instance: Type,
    method: &'static str,
}

fn native_default_target(value: &Value) -> Option<Type> {
    if value.host_type_definition().ok()?.is_some() {
        return None;
    }
    let target = rils_execution::runtime_type::receiver_type(value)?;
    // Script implementations already contain expanded default bodies and must
    // retain their own declaration identity, including explicit overrides.
    match rils_execution::value::native_instance::value_definition(value).ok()? {
        Some(crate::value::Declaration::StructType(definition)) if !definition.opaque_native => {
            return None;
        }
        Some(crate::value::Declaration::EnumType(_))
            if rils_frontend::standard_library::builtin_type_arguments(&target).is_none_or(
                |(declaration, _)| declaration.kind != rils_builtins::BuiltinKind::Enum,
            ) =>
        {
            return None;
        }
        _ => {}
    }
    Some(target)
}

pub(in crate::interpreter) fn builtin_default_receiver(
    value: &Value,
    name: &str,
) -> Option<rils_builtins::ReceiverMode> {
    let target = native_default_target(value)?;
    rils_frontend::standard_library::builtin_default_method_for_type(&target, name)?
        .1
        .receiver
}

impl Interpreter {
    pub(in crate::interpreter) fn bind_builtin_default(
        &self,
        object: &Value,
        name: &str,
    ) -> Option<Value> {
        let target = native_default_target(object)?;
        let (trait_name, member) =
            rils_frontend::standard_library::builtin_default_method_for_type(&target, name)?;
        let required = Type::named(trait_name);
        let trait_instance = self
            .globals
            .borrow()
            .declaration_types()
            .trait_instance(&target, &required)
            .unwrap_or(required);
        self.bind_exported_trait_default(object, &trait_instance, member)
    }

    pub(in crate::interpreter) fn bind_qualified_builtin_default(
        &self,
        object: &Value,
        required: &Type,
        name: &str,
        environment: &EnvironmentRef,
    ) -> Option<Value> {
        let target = native_default_target(object)?;
        let Type::Named {
            name: owner,
            arguments,
        } = required
        else {
            return None;
        };
        let trait_name = rils_frontend::standard_library::builtin_trait_name(owner)?;
        let member = rils_builtins::builtin_member(trait_name, name)?;
        if member.required
            || member.native_symbol.is_some()
            || (member.receiver != Some(rils_builtins::ReceiverMode::Owned)
                && object.as_reference().is_none())
            || rils_frontend::standard_library::builtin_trait_member_for_type(
                &target, trait_name, name,
            )
            .is_some()
        {
            return None;
        }
        let implemented = if arguments.is_empty() {
            type_implements_trait(&target, owner, environment)
        } else {
            environment
                .borrow()
                .implements_declared_trait(&target, required)
        };
        if !implemented {
            return None;
        }
        let trait_instance = environment
            .borrow()
            .declaration_types()
            .trait_instance(&target, required)
            .unwrap_or_else(|| required.clone());
        self.bind_exported_trait_default(object, &trait_instance, member)
    }

    fn bind_exported_trait_default(
        &self,
        object: &Value,
        required: &Type,
        member: &'static rils_builtins::BuiltinMember,
    ) -> Option<Value> {
        let Type::Named {
            name: trait_name,
            arguments: trait_arguments,
        } = required
        else {
            return None;
        };
        let trait_name = rils_frontend::standard_library::builtin_trait_name(trait_name)?;
        let trait_instance = Type::Named {
            name: trait_name.into(),
            arguments: trait_arguments.clone(),
        };
        let name = member.name;
        let receiver_mode = member.receiver?;
        if matches!(receiver_mode, rils_builtins::ReceiverMode::Mutable)
            && object
                .as_reference()
                .is_some_and(|reference| !reference.mutable)
        {
            return None;
        }
        let receiver = match receiver_mode {
            rils_builtins::ReceiverMode::Owned => object.clone(),
            rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable
                if object.as_reference().is_none() =>
            {
                let mutable = matches!(receiver_mode, rils_builtins::ReceiverMode::Mutable);
                let storage = Rc::new(RefCell::new(
                    crate::environment::StorageSlot::uninitialized(mutable),
                ));
                storage.borrow_mut().initialize(object.clone());
                Value::from_reference(Rc::new(ReferenceValue::new_storage(storage, mutable)))
            }
            _ => object.clone(),
        };
        let object = &receiver;
        let object_type = rils_execution::runtime_type::receiver_type(object)?;
        let key = BuiltinDefaultKey {
            target: object_type.clone(),
            trait_instance,
            method: name,
        };
        if let Some(function) = self.builtin_default_functions.borrow().get(&key).cloned() {
            return Some(Value::from_callable(Rc::new(BoundMethod {
                receiver: Rc::new(object.clone()),
                function,
            })));
        }
        let method = rils_frontend::specialize_builtin_trait_default(
            &key.trait_instance,
            &object_type,
            name,
        )?;
        let Type::Function {
            parameters: Some(argument_types),
            return_type,
        } = rils_frontend::standard_library::builtin_trait_member_type(
            trait_name,
            &object_type,
            name,
        )?
        else {
            return None;
        };
        let bindings = rils_builtins::builtin(trait_name)?
            .type_parameters
            .iter()
            .map(|name| (*name).to_owned())
            .zip(trait_arguments.iter().cloned())
            .collect::<HashMap<_, _>>();
        let argument_types = argument_types
            .into_iter()
            .map(|ty| ty.substitute(&bindings));
        let return_type = return_type.substitute(&bindings);
        let mut parameters = method.parameters.clone();
        let mut argument_types = argument_types;
        for parameter in &mut parameters {
            if parameter.name == "self" {
                parameter.type_annotation = Some(match receiver_mode {
                    rils_builtins::ReceiverMode::Owned => object_type.clone(),
                    rils_builtins::ReceiverMode::Shared | rils_builtins::ReceiverMode::Mutable => {
                        Type::Reference {
                            mutable: receiver_mode == rils_builtins::ReceiverMode::Mutable,
                            inner: Box::new(object_type.clone()),
                        }
                    }
                });
            } else {
                parameter.type_annotation = Some(argument_types.next()?);
            }
        }
        let live_declarations = self.globals.borrow().declaration_types();
        let mut generic_parameters = method.generic_parameters.clone();
        for parameter in &mut generic_parameters {
            parameter.bounds = parameter
                .bounds
                .iter()
                .map(|bound| live_declarations.resolve_canonical(bound))
                .collect();
        }
        let body = method.body.clone().expect("default method has a body");
        let program = crate::ast::Program {
            statements: vec![crate::ast::Stmt::Function {
                visibility: crate::ast::Visibility::Private,
                attributes: Vec::new(),
                name: method.name.clone(),
                name_span: method.name_span,
                generic_parameters: generic_parameters.clone(),
                parameters: parameters.clone(),
                return_type: Some(return_type.clone()),
                span: body.span,
                body,
            }],
            language_declaration_spans: Vec::new(),
            type_references: Vec::new(),
            macros: Vec::new(),
            generated_sources: Vec::new(),
        };
        let analysis = self.analyze_program(&program);
        let crate::ast::Stmt::Function { body, .. } = &program.statements[0] else {
            unreachable!()
        };
        let function_body = Rc::new(body.clone());
        let ids = Rc::new(
            rils_frontend::semantic::ExpressionIdentityMap::allocate(&program, body.span.source)
                .for_cloned_block(body, &function_body),
        );
        let pattern_ids = Rc::new(
            rils_frontend::semantic::PatternIdentityMap::allocate(&program, body.span.source)
                .for_cloned_block(body, &function_body),
        );
        let function = Rc::new(UserFunction {
            invocation: Default::default(),
            owner_type: None,
            owner_parameter_count: 0,
            name: format!("{}::{name}", key.trait_instance),
            generic_parameters,
            parameters,
            return_type: Some(return_type),
            body: function_body,
            closure: self.globals.clone(),
            semantic_expression_ids: Some(ids),
            semantic_pattern_ids: Some(pattern_ids),
            typeck_results: Some(Rc::new(analysis.typeck_results)),
        });
        self.builtin_default_functions
            .borrow_mut()
            .insert(key, function.clone());
        Some(Value::from_callable(Rc::new(BoundMethod {
            receiver: Rc::new(object.clone()),
            function,
        })))
    }
}
