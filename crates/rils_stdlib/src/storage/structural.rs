//! Declaration-owned mappings for structural sequence receivers.
use rils_syntax::Type;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructuralSequence {
    Array {
        element: &'static str,
        length: &'static str,
    },
    Slice {
        element: &'static str,
    },
}

impl StructuralSequence {
    /// Language-level Self in a declaration, before substituting its parameters.
    pub fn type_pattern(self) -> Type {
        match self {
            Self::Array { element, length } => Type::ArrayParameter {
                element: Box::new(Type::Variable(element.into())),
                length: length.into(),
            },
            Self::Slice { element } => Type::Slice(Box::new(Type::Variable(element.into()))),
        }
    }

    /// Match the language type, independently of the backing storage.
    pub fn argument(self, ty: &Type) -> Option<&Type> {
        match (self, ty) {
            (
                Self::Array { .. },
                Type::Array { element, .. } | Type::ArrayParameter { element, .. },
            )
            | (Self::Slice { .. }, Type::Slice(element)) => Some(element),
            _ => None,
        }
    }

    pub fn bindings(self, ty: &Type) -> Option<Vec<(&'static str, Type)>> {
        let item = self.argument(ty)?.clone();
        Some(match self {
            Self::Array { element, length } => {
                let count = match ty {
                    Type::Array { length, .. } => Type::ConstUsize(*length),
                    Type::ArrayParameter { length, .. } => Type::Variable(length.clone()),
                    _ => unreachable!(),
                };
                vec![(element, item), (length, count)]
            }
            Self::Slice { element } => vec![(element, item)],
        })
    }
}
