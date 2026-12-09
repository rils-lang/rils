use crate::types::Type;

#[derive(Clone, Debug, PartialEq)]
pub enum DefaultPlan {
    Tuple(Vec<DefaultPlan>),
    Array {
        element: Box<DefaultPlan>,
        element_type: Type,
        length: usize,
    },
    TraitCall(Type),
}

pub fn default_plan(ty: &Type) -> Option<DefaultPlan> {
    Some(match ty {
        Type::Tuple(elements) => DefaultPlan::Tuple(
            elements
                .iter()
                .map(default_plan)
                .collect::<Option<Vec<_>>>()?,
        ),
        Type::Array { element, length } => DefaultPlan::Array {
            element: Box::new(default_plan(element)?),
            element_type: element.as_ref().clone(),
            length: *length,
        },
        Type::Option(_)
        | Type::Unit
        | Type::Bool
        | Type::Char
        | Type::Integer(_)
        | Type::Float(_)
        | Type::String
        | Type::Named { .. }
        | Type::Variable(_)
        | Type::BoundVariable { .. } => DefaultPlan::TraitCall(ty.clone()),
        Type::Reference { .. }
        | Type::Slice(_)
        | Type::Str
        | Type::Function { .. }
        | Type::Result(_, _)
        | Type::Associated { .. }
        | Type::IntegerVariable(_)
        | Type::FloatVariable(_)
        | Type::IntegerInference(_)
        | Type::FloatInference(_)
        | Type::ArrayParameter { .. }
        | Type::ConstUsize(_)
        | Type::ConstrainedTrait { .. }
        | Type::Unknown => return None,
    })
}

#[cfg(test)]
#[path = "../tests/unit/default.rs"]
mod tests;
