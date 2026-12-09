//! Lower declaration-selected trait bodies through ordinary generic functions.

use super::*;

impl<'a> FunctionLowerer<'a> {
    pub(super) fn resolved_trait_default_call(
        &mut self,
        call: &'a Expr,
    ) -> Result<Option<HirExpression>, CompileError> {
        let Some(id) = self.expression_ids.get(call) else {
            return Ok(None);
        };
        match self.typeck_results.resolved_call(id) {
            Some(rils_frontend::semantic::ResolvedCall::TraitDefault {
                trait_name,
                method,
                receiver,
            }) => self
                .trait_default_call(call, trait_name, method, *receiver)
                .map(Some),
            Some(rils_frontend::semantic::ResolvedCall::BuiltinImpl {
                implementation,
                method,
                receiver,
                ..
            }) => {
                let name = rils_frontend::builtin_impl_function_name(implementation, method);
                self.declared_body_call(call, &name, *receiver).map(Some)
            }
            _ => Ok(None),
        }
    }

    pub(super) fn trait_default_call(
        &mut self,
        call: &'a Expr,
        trait_name: &str,
        method: &str,
        receiver: rils_builtins::ReceiverMode,
    ) -> Result<HirExpression, CompileError> {
        let name = rils_frontend::builtin_default_function_name(trait_name, method);
        self.declared_body_call(call, &name, Some(receiver))
    }

    pub(super) fn declared_body_call(
        &mut self,
        call: &'a Expr,
        name: &str,
        receiver: Option<rils_builtins::ReceiverMode>,
    ) -> Result<HirExpression, CompileError> {
        let Expr::Call {
            callee,
            arguments,
            span,
        } = call
        else {
            unreachable!("trait default resolution belongs to a call")
        };
        let explicit = match callee.as_ref() {
            Expr::Member { arguments, .. } | Expr::GenericPath { arguments, .. } => {
                arguments.as_slice()
            }
            _ => &[],
        };
        let function = self.symbol_id(self.functions, name).ok_or_else(|| {
            CompileError::unsupported(
                format!("exported declaration `{name}` has no compiled body"),
                *span,
            )
        })?;
        let Some(receiver) = receiver else {
            let actual = arguments
                .iter()
                .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown))
                .collect::<Vec<_>>();
            let function = self.instantiate_function(
                function,
                &actual,
                self.expression_type(call).as_ref(),
                explicit,
                *span,
            )?;
            let lowered = arguments
                .iter()
                .map(|argument| self.expression(argument))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(HirExpression::Call {
                function,
                arguments: lowered,
                span: *span,
            });
        };
        let (object, member_name, arguments, implicit_receiver) = match callee.as_ref() {
            Expr::Member { object, name, .. } => (
                object.as_ref(),
                Some(name.as_str()),
                arguments.as_slice(),
                true,
            ),
            Expr::Path { .. } | Expr::GenericPath { .. } | Expr::QualifiedPath { .. } => {
                let (object, arguments) = arguments.split_first().ok_or_else(|| {
                    CompileError::new("trait default call requires a receiver", *span)
                })?;
                (object, None, arguments, false)
            }
            _ => {
                return Err(CompileError::unsupported(
                    "trait default call requires a method or qualified trait path",
                    *span,
                ));
            }
        };
        let mut object_type = self.expression_type(object).unwrap_or(Type::Unknown);
        if receiver == rils_builtins::ReceiverMode::Mutable
            && matches!(object_type, Type::Reference { mutable: false, .. })
        {
            return Err(CompileError::new(
                "mutable trait method cannot borrow through a shared reference",
                object.span(),
            ));
        }
        if !implicit_receiver
            && receiver != rils_builtins::ReceiverMode::Owned
            && !matches!(object_type, Type::Reference { .. })
        {
            return Err(CompileError::new(
                "trait path calls require an explicit receiver reference",
                object.span(),
            ));
        }
        if implicit_receiver && receiver != rils_builtins::ReceiverMode::Owned {
            if let Some(member_name) = member_name {
                let (resolved, _) = self
                    .declaration_types
                    .resolve_member_target(&object_type, member_name);
                object_type = resolved;
            }
            while let Type::Reference { inner, .. } = object_type {
                object_type = *inner;
            }
            object_type = Type::Reference {
                mutable: receiver == rils_builtins::ReceiverMode::Mutable,
                inner: Box::new(object_type),
            };
        }
        let mut actual = vec![object_type];
        actual.extend(
            arguments
                .iter()
                .map(|argument| self.expression_type(argument).unwrap_or(Type::Unknown)),
        );
        let function = self.instantiate_function(
            function,
            &actual,
            self.expression_type(call).as_ref(),
            explicit,
            *span,
        )?;
        let object = if implicit_receiver {
            let receiver_mode = match receiver {
                rils_builtins::ReceiverMode::Owned => ReceiverMode::Owned,
                rils_builtins::ReceiverMode::Shared => ReceiverMode::Reference { mutable: false },
                rils_builtins::ReceiverMode::Mutable => ReceiverMode::Reference { mutable: true },
            };
            let param_depth = self
                .generated
                .functions
                .borrow()
                .iter()
                .find(|(id, _)| *id == function)
                .and_then(|(_, hir)| hir.parameter_types.first())
                .map(helpers::reference_depth)
                .unwrap_or_else(|| helpers::reference_depth(&actual[0]));
            let target_depth = match receiver_mode {
                ReceiverMode::Owned => param_depth,
                ReceiverMode::Reference { .. } => param_depth.saturating_sub(1),
            };
            if let Some(member_name) = member_name {
                self.method_receiver_for_member(object, member_name, receiver_mode, target_depth)?
            } else {
                self.method_receiver_for_depth(object, receiver_mode, target_depth)?
            }
        } else {
            self.expression(object)?
        };
        let mut lowered = vec![object];
        lowered.extend(
            arguments
                .iter()
                .map(|argument| self.expression(argument))
                .collect::<Result<Vec<_>, _>>()?,
        );
        Ok(HirExpression::Call {
            function,
            arguments: lowered,
            span: *span,
        })
    }
}
