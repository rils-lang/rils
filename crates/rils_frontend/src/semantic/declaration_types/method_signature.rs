//! Instantiate editor call signatures in the method's declaring scope.
use super::*;
use crate::{
    Span,
    analysis::{MethodHover, SelectedMethod, impl_method_detail},
    ast::ImplMethod,
    types::FunctionSignature,
};
use rils_builtins::ReceiverMode;

#[derive(Clone, Debug)]
pub(super) struct InherentMethod {
    pub receiver: Option<ReceiverMode>,
    definition: Span,
    signature: Type,
    generics: Vec<String>,
    detail: String,
}

impl From<&ImplMethod> for InherentMethod {
    fn from(method: &ImplMethod) -> Self {
        Self {
            receiver: receivers::source_receiver(&method.parameters),
            definition: method.name_span,
            signature: signature_template(
                &method.parameters,
                method.return_type.clone().unwrap_or(Type::Unknown),
            ),
            generics: method
                .generic_parameters
                .iter()
                .map(|p| p.name.clone())
                .collect(),
            detail: impl_method_detail(method),
        }
    }
}

impl DeclarationTypeResolver {
    pub(super) fn trait_call_signature(
        &self,
        method: &crate::ast::TraitMethod,
        required: &Type,
        self_type: &Type,
        dot: bool,
        arguments: &[Type],
        result: Option<&Type>,
    ) -> Option<(FunctionSignature, HashMap<String, Type>)> {
        let generics: Vec<_> = method
            .generic_parameters
            .iter()
            .map(|p| p.name.clone())
            .collect();
        let declared = signature_template(
            &method.parameters,
            method.return_type.clone().unwrap_or(Type::Unit),
        );
        let inferred = method_bindings(&declared, &generics, arguments, result);
        let resolved = self.instantiated_trait_member(required, self_type, &method.name, &inferred);
        let source_receiver_included = resolved.is_some()
            && matches!(required, Type::Named { name, .. } if self.traits.contains_key(name));
        let mut call = call_signature(
            resolved.unwrap_or_else(|| declared.substitute(&inferred)),
            result,
        )?;
        if let Some(mode) = self.trait_receiver_mode(required, &method.name)
            && let Some(parameters) = &mut call.parameters
        {
            if source_receiver_included && dot {
                parameters.remove(0);
            }
            if !source_receiver_included && !dot {
                parameters.insert(
                    0,
                    match mode {
                        ReceiverMode::Owned => self_type.clone(),
                        ReceiverMode::Shared | ReceiverMode::Mutable => Type::Reference {
                            mutable: mode == ReceiverMode::Mutable,
                            inner: Box::new(self_type.clone()),
                        },
                    },
                );
            }
        }
        Some((call, inferred))
    }

    pub(super) fn inherent_call(
        &self,
        target: &Type,
        member: &str,
        arguments: &[Type],
        result: Option<&Type>,
    ) -> Option<SelectedMethod> {
        let mut methods = self.inherent_methods.iter().filter_map(|decl| {
            let (method, bindings) = decl.matching_method(self, target, member)?;
            method.receiver?;
            Some((decl, method, bindings))
        });
        let (decl, method, mut bindings) = methods.next()?;
        if methods.next().is_some() {
            return None;
        }
        bindings.insert("Self".into(), target.clone());
        let signature = self.resolve(&method.signature, &decl.module);
        let inferred = method_bindings(&signature, &method.generics, arguments, result);
        bindings.extend(inferred);
        let signature = self.resolve_canonical(&signature.substitute(&bindings));
        Some(SelectedMethod {
            self_type: Some(target.clone()),
            trait_type: None,
            hover: MethodHover {
                owner: self.method_owner_path(target),
                detail: method.detail.clone(),
                documentation: "",
            },
            definition: Some(method.definition),
            signature: call_signature(signature, result)?,
        })
    }
}

fn signature_template(parameters: &[crate::ast::Parameter], result: Type) -> Type {
    Type::function(
        parameters
            .iter()
            .filter(|p| p.name != "self")
            .map(|p| p.type_annotation.clone().unwrap_or(Type::Unknown))
            .collect(),
        result,
    )
}

/// Infer just the method's own variables. Caller variables and owner arguments
/// can have identical spellings and are not inference variables here.
fn method_bindings(
    signature: &Type,
    generics: &[String],
    arguments: &[Type],
    result: Option<&Type>,
) -> HashMap<String, Type> {
    let mut inferred = HashMap::new();
    if !generics.is_empty()
        && let Type::Function {
            parameters: Some(parameters),
            return_type,
        } = signature
    {
        let inputs = parameters.iter().zip(arguments);
        let output = result.map(|ty| (return_type.as_ref(), ty));
        for (expected, actual) in inputs.chain(output).filter(|(_, ty)| ty.is_type_witness()) {
            if crate::types::infer_generic_arguments(expected, actual, &mut inferred).is_err() {
                return HashMap::new();
            }
        }
        inferred.retain(|name, ty| generics.contains(name) && ty.is_type_witness());
    }
    inferred
}

fn call_signature(ty: Type, result: Option<&Type>) -> Option<FunctionSignature> {
    let Type::Function {
        parameters,
        return_type,
    } = ty
    else {
        return None;
    };
    let return_type = if !return_type.is_concrete_type() {
        result
            .filter(|ty| ty.is_type_witness())
            .cloned()
            .unwrap_or(*return_type)
    } else {
        *return_type
    };
    Some(FunctionSignature {
        parameters,
        return_type,
    })
}
