//! Copy eligibility for source declarations and verified compiled instances.
use std::{cell::RefCell, collections::HashSet, rc::Rc};

use rils_frontend::semantic::DeclarationTypeResolver;

use crate::Type;

#[derive(Clone, Default)]
pub enum CopyPolicy {
    /// Manually registered declarations retain their explicit nominal marker.
    #[default]
    Nominal,
    Declared(Rc<RefCell<DeclarationTypeResolver>>),
    Instances(HashSet<Type>),
}

impl CopyPolicy {
    pub fn allows(&self, ty: &Type, nominal: bool) -> bool {
        match self {
            Self::Nominal => nominal,
            Self::Declared(declarations) => declarations.borrow().implements_trait(ty, "Copy"),
            Self::Instances(types) => types.contains(ty),
        }
    }
}
