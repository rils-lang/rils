//! Pair the declaration's receiver and parameter names with the instantiated call type.
use crate::{standard_library, types::Type};
use rils_builtins::{BuiltinMember, IntrinsicDeclaration, IntrinsicKind, ReceiverMode};

pub struct NativeMethod {
    name: &'static str,
    receiver: Option<ReceiverMode>,
    trait_name: Option<&'static str>,
    parameter_names: &'static [&'static str],
    pub(crate) generics: &'static [&'static str],
    pub(crate) ty: Type,
    pub(crate) documentation: &'static str,
}

impl NativeMethod {
    pub fn member(member: &BuiltinMember, ty: Type) -> Option<Self> {
        Some(Self {
            name: member.name,
            receiver: member.receiver,
            trait_name: member.trait_name,
            parameter_names: member.signature?.parameter_names,
            generics: member.type_parameters,
            ty,
            documentation: member.documentation,
        })
    }

    pub fn intrinsic(member: &IntrinsicDeclaration, target: &Type) -> Self {
        Self {
            name: member.name,
            // Numeric intrinsic methods take their primitive receiver by value.
            receiver: (member.kind == IntrinsicKind::Method).then_some(ReceiverMode::Owned),
            trait_name: None,
            parameter_names: member.signature.parameter_names,
            generics: &[],
            ty: standard_library::intrinsic_type(member, target.clone()),
            documentation: member.documentation,
        }
    }

    pub(crate) fn inherent(target: &Type, name: &str) -> Option<Self> {
        Self::on_type(target, name)
            .filter(|method| method.receiver.is_some() && method.trait_name.is_none())
    }

    pub(crate) fn on_type(target: &Type, name: &str) -> Option<Self> {
        let intrinsic = match target {
            Type::Integer(_) => rils_builtins::integer_method(name),
            Type::Float(_) => rils_builtins::float_method(name),
            _ => None,
        };
        if let Some(intrinsic) = intrinsic {
            return Some(Self::intrinsic(intrinsic, target));
        }
        let member = standard_library::builtin_member_for_type(target, name)?;
        Self::member(member, standard_library::builtin_member_type(target, name)?)
    }

    pub fn detail(&self) -> String {
        let Type::Function {
            parameters,
            return_type,
        } = &self.ty
        else {
            return self.name.to_owned();
        };
        let mut inputs = Vec::new();
        if let Some(receiver) = self.receiver {
            inputs.push(match receiver {
                ReceiverMode::Owned => "self".into(),
                ReceiverMode::Shared => "&self".into(),
                ReceiverMode::Mutable => "&mut self".into(),
            });
        }
        if let Some(parameters) = parameters {
            inputs.extend(
                parameters
                    .iter()
                    .zip(self.parameter_names)
                    .map(|(ty, name)| format!("{name}: {ty}")),
            );
        } else {
            inputs.push("...".into());
        }
        let generics = if self.generics.is_empty() {
            String::new()
        } else {
            format!("<{}>", self.generics.join(", "))
        };
        format!(
            "fn {}{generics}({}) -> {return_type}",
            self.name,
            inputs.join(", ")
        )
    }
}
