use super::*;

impl BytecodeModule {
    pub(super) fn link_native_imports(&mut self) -> Result<(), BytecodeError> {
        self.native_targets = self
            .native_imports
            .iter()
            .map(|import| {
                crate::runtime_builtins::LinkedNative::resolve(&import.symbol).ok_or_else(|| {
                    BytecodeError::new(
                        format!("native method `{}` is unavailable", import.symbol),
                        Span::default(),
                    )
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(())
    }
}

impl BytecodeNativeImport {
    pub(super) fn matches_erased(&self, erased: &FunctionSignature) -> bool {
        if !self.signature.return_type.is_concrete_type() {
            return false;
        }
        if let Some((declaration, target)) = rils_builtins::intrinsic_by_symbol(&self.symbol) {
            return self.matches_intrinsic(declaration, target);
        }
        parameters_match_erased(&self.signature, erased)
            && matches_erased_type(&erased.return_type, &self.signature.return_type)
    }

    fn matches_intrinsic(
        &self,
        declaration: &rils_builtins::IntrinsicDeclaration,
        target: Option<IntegerType>,
    ) -> bool {
        let Some(actual_params) = &self.signature.parameters else {
            return false;
        };
        if !actual_params.iter().all(Type::is_concrete_type) {
            return false;
        }
        let is_float = rils_builtins::FLOAT_INTRINSICS
            .iter()
            .any(|item| item.symbol == declaration.symbol);
        let expected_type = if is_float {
            let Some(&Type::Float(float)) = actual_params.first() else {
                return false;
            };
            rils_frontend::standard_library::float_intrinsic_type(declaration, float)
        } else {
            let integer = if let Some(target) = target {
                target
            } else if let Some(&Type::Integer(integer)) = actual_params.first() {
                integer
            } else {
                return false;
            };
            rils_frontend::standard_library::integer_intrinsic_type(declaration, integer)
        };
        let Type::Function {
            parameters: Some(mut expected_params),
            return_type: expected_return,
        } = expected_type
        else {
            return false;
        };
        if declaration.kind == rils_builtins::IntrinsicKind::Method {
            expected_params.insert(0, actual_params[0].clone());
        }
        expected_params.len() == actual_params.len()
            && expected_params
                .iter()
                .zip(actual_params)
                .all(|(expected, actual)| matches_erased_type(expected, actual))
            && matches_erased_type(&expected_return, &self.signature.return_type)
    }

    pub(super) fn valid_callback_specialization(&self, erased: &FunctionSignature) -> bool {
        if !rils_builtins::requires_native_callback(&self.symbol)
            || !parameters_match_erased(&self.signature, erased)
            || !self.signature.return_type.is_concrete_type()
        {
            return false;
        }
        if let Some((owner, member)) = rils_builtins::native_member_owner(&self.symbol)
            && member
                .signature
                .is_some_and(|signature| signature.result == rils_builtins::TypePattern::SelfType)
        {
            return rils_frontend::standard_library::builtin_owner_name(
                &self.signature.return_type,
            )
            .and_then(rils_builtins::builtin)
            .is_some_and(|result_owner| std::ptr::eq(owner, result_owner));
        }
        matches_erased_type(&erased.return_type, &self.signature.return_type)
    }

    pub(super) fn specialized_self_factory_type(&self) -> Option<&Type> {
        (self.signature.parameters.as_deref() == Some(&[])
            && self.signature.return_type.is_concrete_type()
            && rils_frontend::standard_library::empty_native_self_factory_result_matches(
                &self.symbol,
                &self.signature.return_type,
            ))
        .then_some(&self.signature.return_type)
    }
}

fn parameters_match_erased(actual: &FunctionSignature, erased: &FunctionSignature) -> bool {
    let (Some(actual_params), Some(erased_params)) = (&actual.parameters, &erased.parameters)
    else {
        return false;
    };
    actual_params.len() == erased_params.len()
        && actual_params
            .iter()
            .zip(erased_params)
            .all(|(actual, erased)| {
                actual.is_concrete_type() && matches_erased_type(erased, actual)
            })
}

fn same_builtin_name(expected: &str, actual: &str) -> bool {
    if expected == actual {
        return true;
    }
    let (Some(left), Some(right)) = (
        rils_builtins::builtin(expected),
        rils_builtins::builtin(actual),
    ) else {
        return false;
    };
    std::ptr::eq(left, right)
}

fn matches_erased_type(erased: &Type, actual: &Type) -> bool {
    match (erased, actual) {
        (
            Type::Unknown
            | Type::Variable(_)
            | Type::BoundVariable { .. }
            | Type::Associated { .. },
            _,
        ) => true,
        (Type::Slice(expected), Type::Slice(actual))
        | (
            Type::Slice(expected),
            Type::Array {
                element: actual, ..
            },
        )
        | (
            Type::ArrayParameter {
                element: expected, ..
            },
            Type::Array {
                element: actual, ..
            },
        ) => matches_erased_type(expected, actual),
        (
            Type::Reference {
                mutable: expected_mut,
                inner: expected,
            },
            Type::Reference {
                mutable: actual_mut,
                inner: actual,
            },
        ) => (!*expected_mut || *actual_mut) && matches_erased_type(expected, actual),
        (Type::Tuple(expected), Type::Tuple(actual)) => {
            expected.len() == actual.len()
                && expected
                    .iter()
                    .zip(actual)
                    .all(|(e, a)| matches_erased_type(e, a))
        }
        (
            Type::Array {
                element: expected,
                length: expected_len,
            },
            Type::Array {
                element: actual,
                length: actual_len,
            },
        ) => expected_len == actual_len && matches_erased_type(expected, actual),
        (Type::Option(expected), Type::Option(actual)) => matches_erased_type(expected, actual),
        (Type::Result(expected_ok, expected_err), Type::Result(actual_ok, actual_err)) => {
            matches_erased_type(expected_ok, actual_ok)
                && matches_erased_type(expected_err, actual_err)
        }
        (
            Type::Named {
                name: expected_name,
                arguments: expected_args,
            },
            Type::Named {
                name: actual_name,
                arguments: actual_args,
            },
        ) => {
            same_builtin_name(expected_name, actual_name)
                && expected_args.len() == actual_args.len()
                && expected_args
                    .iter()
                    .zip(actual_args)
                    .all(|(e, a)| matches_erased_type(e, a))
        }
        (
            Type::Function {
                parameters: expected_params,
                return_type: expected_ret,
            },
            Type::Function {
                parameters: actual_params,
                return_type: actual_ret,
            },
        ) => {
            expected_params.as_ref().is_none_or(|ep| {
                actual_params.as_ref().is_some_and(|ap| {
                    ep.len() == ap.len()
                        && ep.iter().zip(ap).all(|(e, a)| matches_erased_type(e, a))
                })
            }) && matches_erased_type(expected_ret, actual_ret)
        }
        _ => erased == actual,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/native_import.rs"]
mod tests;
