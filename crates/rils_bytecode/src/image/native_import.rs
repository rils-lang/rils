use super::*;

impl BytecodeModule {
    pub(super) fn verify_and_link_native(mut self) -> Result<Self, BytecodeError> {
        self.verify()?;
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
        Ok(self)
    }
}

impl BytecodeNativeImport {
    pub(super) fn valid_callback_specialization(&self, erased: &FunctionSignature) -> bool {
        if !rils_builtins::requires_native_callback(&self.symbol)
            || self.signature.parameters != erased.parameters
            || !self.signature.return_type.is_type_witness()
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
        rils_frontend::types::merge_types(&erased.return_type, &self.signature.return_type)
            .is_some()
    }

    pub(super) fn specialized_self_factory_type(&self) -> Option<&Type> {
        (self.signature.parameters.as_deref() == Some(&[])
            && rils_frontend::standard_library::empty_native_self_factory_result_matches(
                &self.symbol,
                &self.signature.return_type,
            ))
        .then_some(&self.signature.return_type)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/native_import.rs"]
mod tests;
