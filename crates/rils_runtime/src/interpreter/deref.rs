//! Runtime `core::ops::Deref` / `core::ops::DerefMut` resolution for the AST interpreter.

use super::{place::Place, *};

impl Interpreter {
    pub(super) fn place_value_type(
        &self,
        place: &Place,
        span: Span,
    ) -> Result<Option<Type>, RuntimeError> {
        match place {
            Place::Storage { slot, name } => slot
                .borrow()
                .with_value(|value| Ok(Type::of_value(value)))
                .map_err(|_| {
                    RuntimeError::new(format!("cannot access moved value `{name}`"), span)
                }),
            Place::NativeField { place, .. } => place
                .field_layout()
                .map(|layout| Some(layout.rils_type().clone()))
                .map_err(|message| RuntimeError::new(message, span)),
            Place::Reference { reference } => self.reference_value_type(reference, span),
            Place::DynamicIndexedElement { .. } => {
                let Some(reference) = place.projection_guard(span)? else {
                    return Ok(None);
                };
                self.reference_value_type(&reference, span)
            }
        }
    }

    fn reference_value_type(
        &self,
        reference: &Rc<ReferenceValue>,
        span: Span,
    ) -> Result<Option<Type>, RuntimeError> {
        if let Some(nested) = reference
            .projection_next()
            .map_err(|message| RuntimeError::new(message, span))?
        {
            let inner = nested
                .referent_type()
                .map_err(|message| RuntimeError::new(message, span))?;
            return Ok(Some(Type::Reference {
                mutable: nested.mutable,
                inner: Box::new(inner),
            }));
        }
        if reference.is_str_slice() {
            return Ok(Some(Type::Str));
        }
        let ty = reference
            .referent_type()
            .map_err(|message| RuntimeError::new(message, span))?;
        Ok(Some(ty))
    }

    /// Invokes a single `core::ops::Deref::deref` or `core::ops::DerefMut::deref_mut` step
    /// on a non-reference place, returning `Ok(Ok(Place::Reference { .. }))` on success or
    /// `Ok(Err(place))` if the place's type does not implement `Deref`.
    pub(super) fn deref_trait_place_once(
        &mut self,
        place: Place,
        mutable: bool,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Result<Place, Place>, RuntimeError> {
        let Some(ty) = self.place_value_type(&place, span)? else {
            return Ok(Err(place));
        };
        if matches!(ty, Type::Reference { .. }) {
            return Ok(Err(place));
        }
        let (trait_name, method_name) = if mutable {
            ("DerefMut", "deref_mut")
        } else {
            ("Deref", "deref")
        };
        let is_declared = matches!(
            &ty,
            Type::Named { name, .. } if environment.borrow().declaration_types().is_declared_type(name)
        );
        if !is_declared
            && let Some(symbol) = rils_frontend::standard_library::builtin_trait_member_for_type(
                &ty,
                trait_name,
                method_name,
            )
            .and_then(|member| member.native_symbol)
        {
            if mutable && !place.is_mutable() {
                return Err(RuntimeError::new(
                    format!(
                        "cannot mutably dereference immutable `{}`",
                        place.description()
                    ),
                    span,
                ));
            }
            let receiver = place.borrow(mutable, span)?;
            let result = self.call_native_symbol(symbol, &[receiver], span)?;
            let reference = result.as_reference().ok_or_else(|| {
                RuntimeError::new(format!("`{symbol}` did not return a reference"), span)
            })?;
            return Ok(Ok(Place::Reference { reference }));
        }
        let (has_deref, has_deref_mut, required) = {
            let env = environment.borrow();
            let decls = env.declaration_types();
            let has_deref = decls.deref_target(&ty).is_some();
            if !has_deref {
                (false, false, Type::Unknown)
            } else {
                let has_deref_mut = decls.implements_deref_mut(&ty);
                let trait_name = if mutable { "DerefMut" } else { "Deref" };
                let req = Type::named(trait_name);
                let req = decls.trait_instance(&ty, &req).unwrap_or(req);
                (true, has_deref_mut, req)
            }
        };
        if !has_deref {
            return Ok(Err(place));
        }
        if mutable && !has_deref_mut {
            return Err(RuntimeError::new(
                format!("cannot mutably dereference type `{ty}` without `DerefMut`"),
                span,
            ));
        }
        if mutable && !place.is_mutable() {
            return Err(RuntimeError::new(
                format!(
                    "cannot mutably dereference immutable `{}`",
                    place.description()
                ),
                span,
            ));
        }
        let method_name = if mutable { "deref_mut" } else { "deref" };
        let Some(function) = environment
            .borrow()
            .source_trait_method(&ty, &required, method_name)
            .or_else(|| {
                let qualified = Type::named(if mutable {
                    "core::ops::DerefMut"
                } else {
                    "core::ops::Deref"
                });
                environment
                    .borrow()
                    .source_trait_method(&ty, &qualified, method_name)
            })
        else {
            return Err(RuntimeError::new(
                format!("type `{ty}` is missing `{required}::{method_name}` implementation"),
                span,
            ));
        };
        let receiver = place.borrow(mutable, span)?;
        let result =
            self.call_user_function_with_types(function, vec![receiver], span, None, &[])?;
        let reference = result.as_reference().ok_or_else(|| {
            RuntimeError::new(
                format!("`{required}::{method_name}` did not return a reference"),
                span,
            )
        })?;
        Ok(Ok(Place::Reference { reference }))
    }

    /// Peels any `Deref` / `DerefMut` trait layers (and nested `&`/`&mut` references) from `place`
    /// while `should_peel(&ty)` holds, returning the resulting `Place`.
    pub(super) fn peel_place_deref_traits(
        &mut self,
        mut place: Place,
        mutable: bool,
        should_peel: impl Fn(&Type) -> bool,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Place, RuntimeError> {
        let mut visited = HashSet::new();
        for _ in 0..32 {
            let Some(ty) = self.place_value_type(&place, span)? else {
                break;
            };
            if !should_peel(&ty) || !visited.insert(ty.to_string()) {
                break;
            }
            if matches!(ty, Type::Reference { .. }) {
                let peeled = environment
                    .borrow()
                    .declaration_types()
                    .peel_deref_chain(&ty);
                let mut only_refs = &ty;
                while let Type::Reference { inner, .. } = only_refs {
                    only_refs = inner;
                }
                if *only_refs == peeled {
                    break;
                }
                let reference = self.extract_place_reference(&place, span)?;
                let Some(reference) = reference else {
                    break;
                };
                let reference = if !place.is_mutable() && reference.mutable {
                    Rc::new(
                        reference
                            .reborrow(false)
                            .map_err(|message| RuntimeError::new(message, span))?,
                    )
                } else {
                    reference
                };
                place = Place::Reference { reference };
                continue;
            }
            match self.deref_trait_place_once(place, mutable, environment, span)? {
                Ok(next) => place = next,
                Err(unchanged) => {
                    place = unchanged;
                    break;
                }
            }
        }
        Ok(place)
    }

    /// When a member access `object.name` crosses one or more `Deref` / `DerefMut` trait layers,
    /// peels `object` down to the resolved target place and returns `(target_place, receiver_mode)`.
    pub(super) fn deref_member_receiver(
        &mut self,
        object: &Expr,
        name: &str,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Option<(Place, Option<rils_builtins::ReceiverMode>)>, RuntimeError> {
        let Some(object_ty) = self.constructor_type(object, environment)? else {
            return Ok(None);
        };
        let (target_ty, crossed_deref, mode) = {
            let env = environment.borrow();
            let decls = env.declaration_types();
            let (target, crossed) = decls.resolve_member_target(&object_ty, name);
            if !crossed {
                return Ok(None);
            }
            let mode = decls.member_receiver_mode(&object_ty, name, None);
            (target, crossed, mode)
        };
        if !crossed_deref {
            return Ok(None);
        }
        let mutable = matches!(mode, Some(rils_builtins::ReceiverMode::Mutable));
        let place = self.resolve_place_with_mutability(object, environment, span, true, mutable)?;
        let place =
            self.peel_place_deref_traits(place, mutable, |ty| *ty != target_ty, environment, span)?;
        Ok(Some((place, mode)))
    }

    /// Runtime `Deref` / `DerefMut` receiver resolution for an already-resolved `Place`
    /// (such as `paths[0].ends_with(...)` or a temporary expression whose static type was
    /// unavailable to `constructor_type`).
    pub(super) fn deref_place_member_receiver(
        &mut self,
        place: Place,
        name: &str,
        environment: &EnvironmentRef,
        span: Span,
    ) -> Result<Result<(Place, Option<rils_builtins::ReceiverMode>), Place>, RuntimeError> {
        let Some(object_ty) = self.place_value_type(&place, span)? else {
            return Ok(Err(place));
        };
        let (target_ty, crossed_deref, mode) = {
            let env = environment.borrow();
            let decls = env.declaration_types();
            let (target, crossed) = decls.resolve_member_target(&object_ty, name);
            if !crossed {
                return Ok(Err(place));
            }
            let mode = decls.member_receiver_mode(&object_ty, name, None);
            (target, crossed, mode)
        };
        if !crossed_deref {
            return Ok(Err(place));
        }
        let mutable = matches!(mode, Some(rils_builtins::ReceiverMode::Mutable));
        let place =
            self.peel_place_deref_traits(place, mutable, |ty| *ty != target_ty, environment, span)?;
        Ok(Ok((place, mode)))
    }
}
