//! Apply the receiver selected by the shared declaration queries to its place.
use super::*;

impl Checker<'_> {
    pub(super) fn receiver_mode(
        &self,
        ty: Option<&Type>,
        method: &str,
        arguments: Option<&[Expr]>,
    ) -> Option<ReceiverMode> {
        let resolve = |ty: &Type| {
            self.declaration_types
                .resolve(&ty.substitute(&self.generic_assumptions), &self.module_path)
        };
        let receiver = resolve(ty?);
        let arguments = arguments.map(|arguments| {
            arguments
                .iter()
                .map(|argument| {
                    self.expression_types
                        .get(argument)
                        .map(resolve)
                        .unwrap_or(Type::Unknown)
                })
                .collect::<Vec<_>>()
        });
        self.declaration_types
            .member_receiver_mode(&receiver, method, arguments.as_deref())
    }

    pub(super) fn receiver_effect(
        &mut self,
        object: &Expr,
        method: &str,
        arguments: &[Expr],
    ) -> Option<ExpressionValue> {
        let mode = self.receiver_mode(self.expression_types.get(object), method, Some(arguments));
        let resolved_object = self.expression_types.get(object).map(|ty| {
            self.declaration_types
                .resolve(&ty.substitute(&self.generic_assumptions), &self.module_path)
        });
        let (target_ty, crossed_deref) = resolved_object
            .as_ref()
            .map(|ty| self.declaration_types.resolve_member_target(ty, method))
            .unzip();
        let crossed_deref = crossed_deref.unwrap_or(false);
        match mode {
            Some(ReceiverMode::Owned) if crossed_deref => {
                if let Some(target_ty) = target_ty
                    && !self.is_copy(&target_ty)
                {
                    self.diagnostic(
                        "cannot move a non-Copy value out of a reference",
                        object.span(),
                    );
                }
                Some(
                    if place_root(object).is_some() || self.data_place(object).is_some() {
                        if matches!(
                            self.expression_types.get(object),
                            Some(Type::Reference { .. })
                        ) {
                            self.implicit_reborrow_place(object, false)
                        } else {
                            self.borrow_place(object, false, object.span(), Some(object))
                        }
                    } else {
                        self.expression(object)
                    },
                )
            }
            Some(ReceiverMode::Owned) => Some(match object {
                Expr::Variable { name, .. } => self.take_variable(name, object),
                _ => self.expression(object),
            }),
            Some(mode @ (ReceiverMode::Shared | ReceiverMode::Mutable)) => Some(
                if place_root(object).is_some() || self.data_place(object).is_some() {
                    let mutable = mode == ReceiverMode::Mutable;
                    if mutable && crossed_deref {
                        if let Some(obj_ty) = resolved_object.as_ref() {
                            let mut current = obj_ty.clone();
                            let mut visited = std::collections::HashSet::new();
                            for _ in 0..32 {
                                if !visited.insert(current.to_string()) {
                                    break;
                                }
                                if let Type::Reference { inner, .. } = current {
                                    current = *inner;
                                    continue;
                                }
                                if self.declaration_types.has_direct_member(&current, method) {
                                    break;
                                }
                                let Some(next) = self.declaration_types.deref_target(&current)
                                else {
                                    break;
                                };
                                if !self.declaration_types.implements_deref_mut(&current) {
                                    self.diagnostic(
                                        format!(
                                            "cannot mutably dereference type `{current}` without `DerefMut`"
                                        ),
                                        object.span(),
                                    );
                                    break;
                                }
                                current = next;
                            }
                        }
                    }
                    // If `object` is itself a reference (`r: &mut T` / `r: &T`), calling a
                    // `&self` / `&mut self` method auto-derefs and reborrows `*r` rather than
                    // borrowing the binding slot `r` itself.
                    if matches!(
                        self.expression_types.get(object),
                        Some(Type::Reference { .. })
                    ) {
                        self.implicit_reborrow_place(object, mutable)
                    } else {
                        self.borrow_place(object, mutable, object.span(), Some(object))
                    }
                } else if matches!(object, Expr::Member { .. } | Expr::Index { .. }) {
                    let mut owner = self.projection_inputs(object);
                    if !self.projects_through_reference(object) || owner.reference_region.is_none()
                    {
                        let scope = self.scopes.last().expect("scope exists").region;
                        owner.reference_region = Some(self.regions.child(scope));
                    }
                    owner
                } else {
                    let mut owner = self.expression(object);
                    if !matches!(
                        self.expression_types.get(object),
                        Some(Type::Reference { .. })
                    ) {
                        let scope = self.scopes.last().expect("scope exists").region;
                        owner.reference_region = Some(self.regions.child(scope));
                    }
                    owner
                },
            ),
            None => {
                let callee = Expr::Member {
                    object: Box::new(object.clone()),
                    name: method.into(),
                    arguments: Vec::new(),
                    span: object.span(),
                };
                let value = self.expression(&callee);
                self.discard(value);
                None
            }
        }
    }

    fn projects_through_reference(&self, expression: &Expr) -> bool {
        if matches!(
            self.expression_types.get(expression),
            Some(Type::Reference { .. })
        ) {
            return true;
        }
        match expression {
            Expr::Member { object, .. } | Expr::Index { object, .. } => {
                self.projects_through_reference(object)
            }
            Expr::Unary {
                operator: UnaryOp::Dereference,
                ..
            } => true,
            _ => false,
        }
    }
}
