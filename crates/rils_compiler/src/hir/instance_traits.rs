//! Materialize dynamic trait entry points for concrete types seen by lowering.
use super::*;

pub(super) type CallbackRequirements = HashSet<(String, String, Vec<Type>)>;

impl FunctionLowerer<'_> {
    pub(super) fn remember_callbacks(
        &self,
        symbol: &str,
        arguments: &[&Expr],
        span: Span,
    ) -> Result<(), CompileError> {
        let argument_types = arguments
            .iter()
            .map(|argument| self.expression_type(argument))
            .collect::<Vec<_>>();
        self.remember_callback_types(symbol, &argument_types, span)
    }

    /// Record callback dependencies from either a call site or a native
    /// function value's concrete signature. Both use the same declarations.
    pub(super) fn remember_callback_types(
        &self,
        symbol: &str,
        arguments: &[Option<Type>],
        span: Span,
    ) -> Result<(), CompileError> {
        for (_, _, _, index) in rils_builtins::native_definitions::RECEIVER_CALLBACK_REQUIREMENTS
            .iter()
            .filter(|(native, _, _, _)| *native == symbol)
        {
            let ty = self.callback_argument_type(arguments, *index, span)?;
            self.remember_concrete_type(&ty);
        }
        for (_, trait_name, method, index) in
            rils_builtins::native_definitions::CALLBACK_REQUIREMENTS
                .iter()
                .filter(|(native, _, _, _)| *native == symbol)
        {
            let ty = self.callback_argument_type(arguments, *index, span)?;
            self.remember_concrete_type(&ty);
            let req = ((*trait_name).into(), (*method).into(), vec![ty]);
            self.generated.observe_callback(&req);
            self.generated.callbacks.borrow_mut().insert(req);
        }
        self.remember_iterator_adapter_types(symbol, arguments);
        self.remember_fixed_callbacks(symbol, span)
    }

    fn remember_iterator_adapter_types(&self, symbol: &str, arguments: &[Option<Type>]) {
        let Some(method) = symbol.strip_prefix("Iterator::") else {
            return;
        };
        let resolve_arg = |index: usize| {
            arguments
                .get(index)
                .and_then(Option::as_ref)
                .map(|ty| self.resolved_signature_type(ty))
                .filter(Type::is_concrete_type)
        };
        let remember_iterable = |iterable: &Type| {
            self.remember_concrete_type(iterable);
            let into_iter = self.declaration_types.resolve_canonical(&Type::Associated {
                base: Box::new(iterable.clone()),
                trait_name: Some("core::iter::IntoIterator".into()),
                trait_arguments: Vec::new(),
                name: "IntoIter".into(),
                arguments: Vec::new(),
            });
            if into_iter.is_concrete_type() && !matches!(into_iter, Type::Associated { .. }) {
                self.remember_concrete_type(&into_iter);
            }
        };
        if let Some(receiver_ty) = resolve_arg(0) {
            self.remember_concrete_type(&receiver_ty);
            match method {
                "min" | "max" => {
                    if let Some(item_ty) = rils_frontend::standard_library::iterator_item_type(
                        self.declaration_types,
                        &receiver_ty,
                    ) && item_ty.is_concrete_type()
                    {
                        self.remember_concrete_type(&item_ty);
                    }
                }
                "cloned" => {
                    if let Some(inner_ty) =
                        rils_frontend::standard_library::iterator_copied_or_cloned_item(
                            self.declaration_types,
                            &receiver_ty,
                            "cloned",
                        )
                        && inner_ty.is_concrete_type()
                    {
                        self.remember_concrete_type(&inner_ty);
                    }
                }
                "flatten" => {
                    if let Some(item_ty) = rils_frontend::standard_library::iterator_item_type(
                        self.declaration_types,
                        &receiver_ty,
                    ) && item_ty.is_concrete_type()
                    {
                        remember_iterable(&item_ty);
                    }
                }
                "zip" | "chain" => {
                    if let Some(other_ty) = resolve_arg(1) {
                        remember_iterable(&other_ty);
                    }
                }
                "flat_map" => {
                    if let Some(Type::Function { return_type, .. }) = resolve_arg(1)
                        && return_type.is_concrete_type()
                    {
                        remember_iterable(&return_type);
                    }
                }
                _ => {}
            }
        }
    }

    fn callback_argument_type(
        &self,
        arguments: &[Option<Type>],
        index: usize,
        span: Span,
    ) -> Result<Type, CompileError> {
        arguments
            .get(index)
            .and_then(Option::as_ref)
            .map(|ty| self.resolved_signature_type(ty))
            .map(|ty| match ty {
                Type::Reference { inner, .. } => *inner,
                other => other,
            })
            .filter(Type::is_concrete_type)
            .ok_or_else(|| {
                CompileError::new("native callback requires a concrete argument type", span)
            })
    }

    pub(super) fn remember_fixed_callbacks(
        &self,
        symbol: &str,
        span: Span,
    ) -> Result<(), CompileError> {
        for (_, trait_name, method, argument) in
            rils_builtins::native_definitions::FIXED_CALLBACK_REQUIREMENTS
                .iter()
                .filter(|(native, _, _, _)| *native == symbol)
        {
            let ty = self.resolved_signature_type(&Type::named(*argument));
            if !ty.is_concrete_type() {
                return Err(CompileError::new(
                    "native callback requires a concrete declared type",
                    span,
                ));
            }
            self.remember_concrete_type(&ty);
            let req = ((*trait_name).into(), (*method).into(), vec![ty]);
            self.generated.observe_callback(&req);
            self.generated.callbacks.borrow_mut().insert(req);
        }
        Ok(())
    }
    pub(super) fn remember_concrete_type(&self, ty: &Type) {
        self.remember_type(ty, &mut HashSet::new());
    }

    fn remember_type(&self, ty: &Type, ancestors: &mut HashSet<String>) {
        match ty {
            Type::Named { name, arguments } => {
                if ty.is_concrete_type() {
                    self.generated.observe_concrete_type(ty);
                    if !self
                        .generated
                        .concrete_types
                        .borrow_mut()
                        .insert(ty.clone())
                    {
                        return;
                    }
                    // HashMap/HashSet equality (including derived PartialEq) may re-hash keys via DefaultHasher.
                    if ((name == "HashMap" && arguments.len() == 2)
                        || (name == "HashSet" && arguments.len() == 1))
                        && self
                            .declaration_types
                            .implements_trait(&arguments[0], "core::hash::Hash")
                    {
                        let hasher = Type::named("DefaultHasher");
                        self.remember_type(&hasher, ancestors);
                        let req = ("core::hash::Hash".into(), "hash".into(), vec![hasher]);
                        self.generated.observe_callback(&req);
                        self.generated.callbacks.borrow_mut().insert(req);
                    }
                    // A field's concrete instance may never appear as an
                    // expression (for example, an inactive enum variant).
                    if ancestors.insert(name.clone()) {
                        for definition in self.type_definitions {
                            let (owner, parameters, fields) = match definition {
                                HirTypeDefinition::Struct {
                                    name,
                                    generic_parameters,
                                    fields,
                                    ..
                                } => (
                                    name,
                                    generic_parameters,
                                    fields
                                        .iter()
                                        .map(|field| &field.type_annotation)
                                        .collect::<Vec<_>>(),
                                ),
                                HirTypeDefinition::Enum {
                                    name,
                                    generic_parameters,
                                    variants,
                                } => (
                                    name,
                                    generic_parameters,
                                    variants
                                        .iter()
                                        .flat_map(|variant| match variant {
                                            crate::ast::EnumVariant::Unit { .. } => vec![],
                                            crate::ast::EnumVariant::Tuple { fields, .. } => {
                                                fields.iter().collect()
                                            }
                                            crate::ast::EnumVariant::Record { fields, .. } => {
                                                fields
                                                    .iter()
                                                    .map(|field| &field.type_annotation)
                                                    .collect()
                                            }
                                        })
                                        .collect(),
                                ),
                            };
                            if owner == name {
                                let bindings = parameters
                                    .iter()
                                    .map(|parameter| parameter.name.clone())
                                    .zip(arguments.iter().cloned())
                                    .collect();
                                for field in fields {
                                    self.remember_type(&field.substitute(&bindings), ancestors);
                                }
                            }
                        }
                        ancestors.remove(name);
                    }
                }
                for argument in arguments {
                    self.remember_type(argument, ancestors);
                }
            }
            Type::Reference { inner, .. } => {
                if ty.is_concrete_type()
                    && (matches!(inner.as_ref(), Type::Slice(_))
                        || self
                            .declaration_types
                            .implements_trait(ty, "core::iter::IntoIterator"))
                {
                    self.generated.observe_concrete_type(ty);
                    self.generated
                        .concrete_types
                        .borrow_mut()
                        .insert(ty.clone());
                }
                self.remember_type(inner, ancestors);
            }
            Type::Option(inner) | Type::Slice(inner) | Type::Array { element: inner, .. } => {
                self.remember_type(inner, ancestors);
            }
            Type::Tuple(items) => {
                for item in items {
                    self.remember_type(item, ancestors);
                }
            }
            Type::Result(ok, error) => {
                self.remember_type(ok, ancestors);
                self.remember_type(error, ancestors);
            }
            Type::Function {
                parameters,
                return_type,
            } => {
                for parameter in parameters.iter().flatten() {
                    self.remember_type(parameter, ancestors);
                }
                self.remember_type(return_type, ancestors);
            }
            _ => {}
        }
    }

    pub(super) fn instantiate_trait_tables(
        &self,
        iterators: &mut HashMap<String, HirIteratorMethods>,
        implementations: &mut Vec<HirTraitImplementation>,
    ) -> Result<(), CompileError> {
        let marker_templates = implementations
            .iter()
            .filter(|implementation| {
                implementation.methods.is_empty()
                    && matches!(implementation.trait_name.as_str(), "Eq" | "Hash" | "Copy")
            })
            .cloned()
            .collect::<Vec<_>>();
        // Generic markers are materialized by exact instance, just like methods.
        implementations.retain(|implementation| {
            !implementation.methods.is_empty()
                || !matches!(implementation.trait_name.as_str(), "Eq" | "Hash" | "Copy")
                || !self
                    .type_definitions
                    .iter()
                    .any(|definition| match definition {
                        HirTypeDefinition::Struct {
                            name,
                            generic_parameters,
                            ..
                        }
                        | HirTypeDefinition::Enum {
                            name,
                            generic_parameters,
                            ..
                        } => name == &implementation.target && !generic_parameters.is_empty(),
                    })
        });
        let mut templates = implementations
            .iter()
            .filter(|implementation| {
                implementation
                    .methods
                    .values()
                    .any(|id| self.generated.templates.contains_key(id))
            })
            .cloned()
            .collect::<Vec<_>>();
        templates.sort_by(|left, right| {
            (&left.target, &left.trait_name).cmp(&(&right.target, &right.trait_name))
        });
        implementations.retain(|implementation| {
            !implementation
                .methods
                .values()
                .any(|id| self.generated.templates.contains_key(id))
        });
        iterators.retain(|_, methods| {
            !methods
                .into_iter
                .into_iter()
                .chain(methods.next)
                .any(|id| self.generated.templates.contains_key(&id))
        });
        let mut visited = HashSet::new();
        let mut instantiated = HashSet::new();
        let mut observed = HashSet::new();
        loop {
            loop {
                let mut pending = self
                    .generated
                    .concrete_types
                    .borrow()
                    .iter()
                    .filter(|ty| !visited.contains(*ty))
                    .cloned()
                    .collect::<Vec<_>>();
                pending.sort_by_key(ToString::to_string);
                if pending.is_empty() {
                    break;
                }
                for target in pending {
                    visited.insert(target.clone());
                    self.instantiate_builtin_impls(&target, iterators, implementations)?;
                    for template in marker_templates
                        .iter()
                        .filter(|template| matches!(&target, Type::Named { name, .. } if template.target == *name))
                    {
                        if self
                            .declaration_types
                            .implements_trait(&target, &template.trait_name)
                            && !implementations.iter().any(|entry| {
                                entry.trait_name == template.trait_name
                                    && entry.target == target.to_string()
                            })
                        {
                            let mut entry = template.clone();
                            entry.target = target.to_string();
                            implementations.push(entry);
                        }
                    }
                    for template in &templates {
                        let Some(declaration) = template
                            .methods
                            .values()
                            .find_map(|id| self.generated.templates.get(id))
                        else {
                            continue;
                        };
                        let mut bindings = HashMap::new();
                        let expected = self
                            .signature_type(declaration.self_type.as_ref().expect("method owner"));
                        if crate::types::infer_generic_arguments(&expected, &target, &mut bindings)
                            .is_err()
                        {
                            continue;
                        }
                        let Some(required) = declaration
                            .trait_type
                            .as_ref()
                            .map(|ty| self.signature_type(ty).substitute(&bindings))
                        else {
                            continue;
                        };
                        let required = self
                            .declaration_types
                            .trait_instance(&target, &required)
                            .unwrap_or(required);
                        if !required.is_concrete_type()
                            || self.declaration_types.trait_obligation(&target, &required)
                                != rils_frontend::semantic::TraitObligation::Satisfied
                            || self.declaration_types.source_trait_method(
                                &target,
                                &required,
                                declaration.name,
                            ) != declaration.source_method
                        {
                            continue;
                        }
                        if implementations.iter().any(|entry| {
                            entry.target == target.to_string()
                                && entry.trait_name == required.to_string()
                        }) {
                            continue;
                        }
                        let mut implementation = template.clone();
                        implementation.target = target.to_string();
                        implementation.trait_name = required.to_string();
                        let mut methods = template.methods.iter().collect::<Vec<_>>();
                        methods.sort_by_key(|(name, _)| *name);
                        implementation.methods.clear();
                        for (member, id) in methods {
                            if let Some(declaration) = self.generated.templates.get(id) {
                                // A method with its own type parameters has no single dynamic entry.
                                if declaration.generic_parameters.len()
                                    != declaration.owner_parameter_count
                                {
                                    continue;
                                }
                                let expected = self.signature_type(
                                    declaration.self_type.as_ref().expect("method owner"),
                                );
                                if crate::types::infer_generic_arguments(
                                    &expected,
                                    &target,
                                    &mut HashMap::new(),
                                )
                                .is_err()
                                {
                                    continue;
                                }
                            }
                            let id = self.instantiate_with_owner(
                                *id,
                                &[],
                                None,
                                &[],
                                Some(&target),
                                self.generated
                                    .templates
                                    .get(id)
                                    .map_or(Span::default(), |declaration| declaration.name_span),
                            )?;
                            implementation.methods.insert(member.clone(), id);
                            match (template.trait_name.as_str(), member.as_str()) {
                                ("Iterator", "next") => {
                                    iterators.entry(target.to_string()).or_default().next = Some(id)
                                }
                                ("IntoIterator", "into_iter") => {
                                    iterators.entry(target.to_string()).or_default().into_iter =
                                        Some(id)
                                }
                                _ => {}
                            }
                        }
                        // Generic methods need call-site instantiation, but their
                        // concrete owner still implements the trait even when no
                        // single dynamic method entry can be emitted.
                        implementations.push(implementation);
                    }
                }
            }
            loop {
                let mut callbacks = self
                    .generated
                    .callbacks
                    .borrow()
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>();
                callbacks.sort_by_key(|(trait_name, member, arguments)| {
                    (trait_name.clone(), member.clone(), format!("{arguments:?}"))
                });
                let mut targets = self
                    .generated
                    .concrete_types
                    .borrow()
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>();
                targets.sort_by_key(ToString::to_string);
                let mut changed = false;
                for target in targets {
                    if !visited.contains(&target) {
                        continue;
                    }
                    for template in &templates {
                        for (trait_name, member, type_arguments) in &callbacks {
                            if template.trait_name != *trait_name
                                && !rils_frontend::standard_library::builtin_trait_name(
                                    &template.trait_name,
                                )
                                .is_some_and(|name| {
                                    Some(name)
                                        == rils_frontend::standard_library::builtin_trait_name(
                                            trait_name,
                                        )
                                })
                            {
                                continue;
                            }
                            let Some(id) = template.methods.get(member) else {
                                continue;
                            };
                            let Some(declaration) = self.generated.templates.get(id) else {
                                continue;
                            };
                            if declaration.generic_parameters.len()
                                - declaration.owner_parameter_count
                                != type_arguments.len()
                                || !self.declaration_types.implements_trait(&target, trait_name)
                                || self.declaration_types.source_trait_method(
                                    &target,
                                    &Type::named(trait_name),
                                    member,
                                ) != declaration.source_method
                                || !instantiated.insert((
                                    target.clone(),
                                    trait_name.clone(),
                                    member.clone(),
                                    type_arguments.clone(),
                                ))
                            {
                                continue;
                            }
                            let Some(entry_index) = implementations.iter().position(|entry| entry.target == target.to_string() && (entry.trait_name == *trait_name || rils_frontend::standard_library::builtin_trait_name(&entry.trait_name).is_some_and(|name| Some(name) == rils_frontend::standard_library::builtin_trait_name(trait_name)))) else { continue };
                            let function = self.instantiate_with_owner(
                                *id,
                                &[],
                                None,
                                type_arguments,
                                Some(&target),
                                declaration.name_span,
                            )?;
                            implementations[entry_index]
                                .generic_methods
                                .push((member.clone(), function));
                            changed = true;
                        }
                    }
                }
                if !changed {
                    break;
                }
            }
            self.instantiate_observed_traits(implementations, &mut observed)?;
            if self
                .generated
                .concrete_types
                .borrow()
                .iter()
                .all(|target| visited.contains(target))
            {
                break;
            }
        }
        Ok(())
    }
}
