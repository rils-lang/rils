//! Explicit MIR coercions (`&string -> &str` and `&[T; N]` / `&Vec<T>` -> `&[T]`).
//!
//! Ensures every MIR register has a unique static `Type` and target layout width
//! (16B `VmRef` vs 24B `VmStrRef` / `VmSliceRef`).

use rils_builtins::TypePattern;

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CoercionKind {
    Str,
    Slice { mutable: bool },
}

pub(super) fn coercion_kind(expected: &Type, actual: &Type) -> Option<CoercionKind> {
    match (expected, actual) {
        (
            Type::Reference {
                mutable: false,
                inner: exp_inner,
            },
            Type::Reference {
                inner: act_inner, ..
            },
        ) if matches!(exp_inner.as_ref(), Type::Str)
            && crate::types::is_str_coercible_owner(act_inner) =>
        {
            Some(CoercionKind::Str)
        }
        (
            Type::Reference {
                mutable: exp_mut,
                inner: exp_inner,
            },
            Type::Reference {
                mutable: act_mut,
                inner: act_inner,
            },
        ) if (!*exp_mut || *act_mut)
            && matches!(exp_inner.as_ref(), Type::Slice(_))
            && (matches!(act_inner.as_ref(), Type::Array { .. })
                || matches!(
                    act_inner.as_ref(),
                    Type::Named { name, arguments } if name == "Vec" && arguments.len() == 1
                )) =>
        {
            Some(CoercionKind::Slice { mutable: *exp_mut })
        }
        _ => None,
    }
}

pub(super) fn slice_element_type(ty: &Type) -> Option<Type> {
    let Type::Reference { inner, .. } = ty else {
        return None;
    };
    match inner.as_ref() {
        Type::Array { element, .. } => Some((**element).clone()),
        Type::Named { name, arguments } if name == "Vec" && arguments.len() == 1 => {
            Some(arguments[0].clone())
        }
        Type::Slice(element) => Some((**element).clone()),
        _ => None,
    }
}

fn receiver_key_is_string(ty: &Type) -> bool {
    let inner = match ty {
        Type::Reference { inner, .. } => inner.as_ref(),
        other => other,
    };
    matches!(
        inner,
        Type::Named { name, arguments }
            if matches!(name.as_str(), "HashMap" | "BTreeMap" | "HashSet" | "BTreeSet")
                && matches!(arguments.first(), Some(Type::String))
    )
}

impl Builder<'_> {
    /// If `source` needs a `&string -> &str` or `&[T; N]`/`&Vec<T>` -> `&[T]` coercion
    /// to match `expected`, emits `CoerceStr` or `CoerceSlice` into a new register and returns it.
    pub(super) fn coerce_register(
        &mut self,
        source: Register,
        expected: &Type,
        span: Span,
    ) -> Register {
        let actual = &self.register_types[source];
        match coercion_kind(expected, actual) {
            Some(CoercionKind::Str) => {
                let destination = self.register_typed(Type::str_ref());
                self.emit(
                    MirInstruction::CoerceStr {
                        destination,
                        source,
                    },
                    span,
                );
                destination
            }
            Some(CoercionKind::Slice { mutable }) => {
                let destination = self.register_typed(expected.clone());
                self.emit(
                    MirInstruction::CoerceSlice {
                        destination,
                        source,
                        mutable,
                    },
                    span,
                );
                destination
            }
            None => source,
        }
    }

    /// Lower an instruction that produces `actual_ty` into `target`, automatically
    /// inserting `CoerceStr` / `CoerceSlice` if `target` already expects a fat slice type.
    pub(super) fn emit_into(
        &mut self,
        target: ResultTarget,
        actual_ty: Type,
        span: Span,
        emit: impl FnOnce(&mut Self, Register),
    ) {
        if let ResultTarget::Register(destination) = target {
            let expected = self.register_types[destination].clone();
            if let Some(kind) = coercion_kind(&expected, &actual_ty) {
                let tmp = self.register_typed(actual_ty);
                emit(self, tmp);
                match kind {
                    CoercionKind::Str => {
                        self.emit(
                            MirInstruction::CoerceStr {
                                destination,
                                source: tmp,
                            },
                            span,
                        );
                    }
                    CoercionKind::Slice { mutable } => {
                        self.emit(
                            MirInstruction::CoerceSlice {
                                destination,
                                source: tmp,
                                mutable,
                            },
                            span,
                        );
                    }
                }
                return;
            }
        }
        let destination = self.result_register(target, actual_ty);
        emit(self, destination);
    }

    /// Coerce arguments of a `CallNative` to match declared `&str` / `&[T]` / `KeyRef` parameters.
    pub(super) fn coerce_native_arguments(
        &mut self,
        symbol: &str,
        arguments: &mut [Register],
        span: Span,
    ) {
        if arguments.is_empty() {
            return;
        }
        if symbol.starts_with("core::str::str::") {
            arguments[0] = self.coerce_register(arguments[0], &Type::str_ref(), span);
        } else if symbol.starts_with("core::slice::slice::") {
            if let Some(elem) = slice_element_type(&self.register_types[arguments[0]]) {
                let mutable = rils_builtins::native_member(symbol).is_some_and(|member| {
                    member.receiver == Some(rils_builtins::ReceiverMode::Mutable)
                });
                let expected = Type::Reference {
                    mutable,
                    inner: Box::new(Type::Slice(Box::new(elem))),
                };
                arguments[0] = self.coerce_register(arguments[0], &expected, span);
            }
        } else if rils_builtins::builtin_function(symbol)
            .and_then(|declaration| declaration.entry)
            .is_some_and(|entry| entry.format == Some(0))
        {
            arguments[0] = self.coerce_register(arguments[0], &Type::str_ref(), span);
            return;
        }

        if let Some(member) = rils_builtins::native_member(symbol) {
            if member.receiver.is_some() {
                let receiver_ty = match &self.register_types[arguments[0]] {
                    Type::Reference { inner, .. } => (**inner).clone(),
                    other => other.clone(),
                };
                if let Some(Type::Function {
                    parameters: Some(expected_params),
                    ..
                }) =
                    rils_frontend::standard_library::builtin_member_type(&receiver_ty, member.name)
                {
                    for (i, expected) in expected_params.iter().enumerate() {
                        let arg_idx = 1 + i;
                        if arg_idx >= arguments.len() {
                            break;
                        }
                        arguments[arg_idx] =
                            self.coerce_register(arguments[arg_idx], expected, span);
                    }
                    return;
                }
            }
        }

        let (offset, params): (usize, &[TypePattern]) =
            if let Some(member) = rils_builtins::native_member(symbol) {
                let Some(sig) = member.signature else {
                    return;
                };
                (usize::from(member.receiver.is_some()), sig.parameters)
            } else if let Some(func) = rils_builtins::builtin_function(symbol)
                .or_else(|| rils_builtins::native_function(symbol))
            {
                let Some(sig) = func.signature else {
                    return;
                };
                (0, sig.parameters)
            } else {
                return;
            };

        let string_key_receiver =
            offset == 1 && receiver_key_is_string(&self.register_types[arguments[0]]);
        for (i, pattern) in params.iter().enumerate() {
            let arg_idx = offset + i;
            if arg_idx >= arguments.len() {
                break;
            }
            match pattern {
                TypePattern::Reference {
                    mutable: false,
                    inner: TypePattern::Str,
                } => {
                    arguments[arg_idx] =
                        self.coerce_register(arguments[arg_idx], &Type::str_ref(), span);
                }
                TypePattern::Reference {
                    mutable,
                    inner: TypePattern::Slice(_),
                } => {
                    if let Some(elem) = slice_element_type(&self.register_types[arguments[arg_idx]])
                    {
                        let expected = Type::Reference {
                            mutable: *mutable,
                            inner: Box::new(Type::Slice(Box::new(elem))),
                        };
                        arguments[arg_idx] =
                            self.coerce_register(arguments[arg_idx], &expected, span);
                    }
                }
                TypePattern::KeyRef(_) if string_key_receiver => {
                    arguments[arg_idx] =
                        self.coerce_register(arguments[arg_idx], &Type::str_ref(), span);
                }
                _ => {}
            }
        }
    }

    pub(super) fn coerce_binary_operands(
        &mut self,
        operator: crate::ast::BinaryOp,
        left: &mut Register,
        right: &mut Register,
        span: Span,
    ) {
        if operator == crate::ast::BinaryOp::Add && self.register_types[*left] == Type::String {
            *right = self.coerce_register(*right, &Type::str_ref(), span);
            return;
        }
        if matches!(
            operator,
            crate::ast::BinaryOp::Equal
                | crate::ast::BinaryOp::NotEqual
                | crate::ast::BinaryOp::Less
                | crate::ast::BinaryOp::LessEqual
                | crate::ast::BinaryOp::Greater
                | crate::ast::BinaryOp::GreaterEqual
        ) {
            let left_ty = self.register_types[*left].clone();
            let right_ty = self.register_types[*right].clone();
            if left_ty == Type::str_ref() {
                *right = self.coerce_register(*right, &Type::str_ref(), span);
            } else if right_ty == Type::str_ref() {
                *left = self.coerce_register(*left, &Type::str_ref(), span);
            }
        }
    }

    fn type_substitutions(
        generic_parameters: &[crate::ast::GenericParameter],
        expected: &Type,
    ) -> std::collections::HashMap<String, Type> {
        let mut substitutions = std::collections::HashMap::new();
        if let Type::Named { arguments, .. } = expected {
            for (param, arg) in generic_parameters.iter().zip(arguments) {
                substitutions.insert(param.name.clone(), arg.clone());
            }
        }
        substitutions
    }

    pub(super) fn coerce_record_fields(
        &mut self,
        type_id: crate::hir::TypeId,
        expected: &Type,
        variant: Option<&str>,
        fields: &mut [(String, Register)],
        span: Span,
    ) {
        let Some(def) = self.types.get(type_id) else {
            return;
        };
        let (generic_parameters, declared_fields) = match (def, variant) {
            (
                HirTypeDefinition::Struct {
                    generic_parameters,
                    fields,
                    ..
                },
                None,
            ) => (generic_parameters.as_slice(), fields.as_slice()),
            (
                HirTypeDefinition::Enum {
                    generic_parameters,
                    variants,
                    ..
                },
                Some(variant_name),
            ) => {
                let Some(found) = variants.iter().find(|v| v.name() == variant_name) else {
                    return;
                };
                match found {
                    crate::ast::EnumVariant::Record { fields, .. } => {
                        (generic_parameters.as_slice(), fields.as_slice())
                    }
                    _ => return,
                }
            }
            _ => return,
        };
        let subs = Self::type_substitutions(generic_parameters, expected);
        for (name, reg) in fields.iter_mut() {
            if let Some(decl) = declared_fields.iter().find(|f| f.name == *name) {
                let expected_field = decl.type_annotation.substitute(&subs);
                *reg = self.coerce_register(*reg, &expected_field, span);
            }
        }
    }

    pub(super) fn coerce_tuple_variant_fields(
        &mut self,
        type_id: crate::hir::TypeId,
        expected: &Type,
        variant: &str,
        fields: &mut [Register],
        span: Span,
    ) {
        let Some(HirTypeDefinition::Enum {
            generic_parameters,
            variants,
            ..
        }) = self.types.get(type_id)
        else {
            return;
        };
        let Some(found) = variants.iter().find(|v| v.name() == variant) else {
            return;
        };
        let crate::ast::EnumVariant::Tuple {
            fields: declared_fields,
            ..
        } = found
        else {
            return;
        };
        let subs = Self::type_substitutions(generic_parameters, expected);
        for (reg, decl) in fields.iter_mut().zip(declared_fields) {
            let expected_field = decl.substitute(&subs);
            *reg = self.coerce_register(*reg, &expected_field, span);
        }
    }
}
