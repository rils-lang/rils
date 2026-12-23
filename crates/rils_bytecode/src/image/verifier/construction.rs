use super::*;
use crate::ast::EnumVariant;

impl BytecodeModule {
    pub(super) fn valid_aggregate_constructor(
        &self,
        instruction: &Instruction,
        expected: &Type,
    ) -> bool {
        if !self.valid_type(expected) || !expected.is_concrete_type() {
            return false;
        }
        match (instruction, expected) {
            (Instruction::BuildTuple { elements, .. }, Type::Tuple(types)) => {
                elements.len() == types.len()
            }
            (Instruction::BuildArray { elements, .. }, Type::Array { length, .. }) => {
                elements.len() == *length
            }
            (Instruction::BuildRepeatArray { .. }, Type::Array { .. }) => true,
            _ => false,
        }
    }

    pub(super) fn valid_constructor(
        &self,
        type_id: usize,
        arguments: &[Type],
        variant: Option<usize>,
        arity: usize,
    ) -> bool {
        let (parameters, fields) = match (self.types.get(type_id), variant) {
            (Some(RuntimeType::Struct(def)), None) if !def.opaque_native => {
                (def.generic_parameters.len(), def.fields.len())
            }
            (Some(RuntimeType::Enum(def)), Some(index)) => {
                let fields = match def.variants.get(index) {
                    Some(EnumVariant::Unit { .. }) => 0,
                    Some(EnumVariant::Record { fields, .. }) => fields.len(),
                    Some(EnumVariant::Tuple { fields, .. }) => fields.len(),
                    None => return false,
                };
                (def.generic_parameters.len(), fields)
            }
            _ => return false,
        };
        arguments.len() == parameters
            && fields == arity
            && arguments
                .iter()
                .all(|ty| self.valid_type(ty) && ty.is_concrete_type())
    }

    pub(super) fn valid_projected_field(
        &self,
        type_id: usize,
        variant: Option<usize>,
        field: usize,
    ) -> bool {
        match (self.types.get(type_id), variant) {
            (Some(RuntimeType::Struct(def)), None) if !def.opaque_native => {
                field < def.fields.len()
            }
            (Some(RuntimeType::Enum(def)), Some(index)) => match def.variants.get(index) {
                Some(EnumVariant::Tuple { fields, .. }) => field < fields.len(),
                Some(EnumVariant::Record { fields, .. }) => field < fields.len(),
                _ => false,
            },
            _ => false,
        }
    }
}
