//! Bind a standard sum declaration to its native payload layout.
use rils_syntax::{
    Type,
    ast::{EnumVariant, GenericParameter},
};
use rils_value::{DynamicPathStep, DynamicValueRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SumBranch {
    None,
    Some,
    Ok,
    Err,
}

impl SumBranch {
    pub fn bind_enum(
        name: &str,
        parameters: &[GenericParameter],
        variants: &[EnumVariant],
    ) -> Vec<Self> {
        let arguments = parameters
            .iter()
            .map(|p| Type::Variable(p.name.clone()))
            .collect::<Vec<_>>();
        let Some(owner) = Type::from_builtin_name(name, &arguments) else {
            return Vec::new();
        };
        variants
            .iter()
            .map(|variant| {
                Self::from_declaration(&owner, variant)
                    .expect("native sum variant must have its declared layout")
            })
            .collect()
    }

    /// The declared payload parameter identifies the physical branch even if
    /// the source variants are reordered. The owner uses distinct generic parameters.
    fn from_declaration(owner: &Type, variant: &EnumVariant) -> Option<Self> {
        match (owner, variant) {
            (Type::Option(_), EnumVariant::Unit { .. }) => Some(Self::None),
            (Type::Option(item), EnumVariant::Tuple { fields, .. })
                if fields.as_slice() == std::slice::from_ref(item.as_ref()) =>
            {
                Some(Self::Some)
            }
            (Type::Result(ok, _), EnumVariant::Tuple { fields, .. })
                if fields.as_slice() == std::slice::from_ref(ok.as_ref()) =>
            {
                Some(Self::Ok)
            }
            (Type::Result(_, err), EnumVariant::Tuple { fields, .. })
                if fields.as_slice() == std::slice::from_ref(err.as_ref()) =>
            {
                Some(Self::Err)
            }
            _ => None,
        }
    }

    pub fn read(view: DynamicValueRef<'_>) -> Result<Option<Self>, String> {
        Ok(match view.layout()?.rils_type() {
            Type::Option(_) => Some(if view.option_is_some()? {
                Self::Some
            } else {
                Self::None
            }),
            Type::Result(_, _) => Some(match view.variant_index()? {
                0 => Self::Ok,
                1 => Self::Err,
                _ => return Err("Result has an invalid variant tag".into()),
            }),
            _ => None,
        })
    }

    pub fn payload_step(self) -> Result<DynamicPathStep, String> {
        match self {
            Self::Some => Ok(DynamicPathStep::Some),
            Self::Ok => Ok(DynamicPathStep::Variant(0)),
            Self::Err => Ok(DynamicPathStep::Variant(1)),
            Self::None => Err("None has no payload".into()),
        }
    }
}
