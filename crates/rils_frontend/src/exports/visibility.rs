//! Access belongs to the import binding; re-exportability belongs to its declaration.
use crate::ast::{Visibility, VisibilityScope};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportVisibility {
    Public,
    Module(Vec<String>),
}

impl ExportVisibility {
    pub fn from_declaration(visibility: Visibility, module: &[String]) -> Self {
        match visibility {
            Visibility::Public => Self::Public,
            Visibility::Private | Visibility::Restricted(VisibilityScope::SelfModule) => {
                Self::Module(module.to_vec())
            }
            Visibility::Restricted(VisibilityScope::ParentModule) => {
                Self::Module(module[..module.len().saturating_sub(1)].to_vec())
            }
            Visibility::Restricted(VisibilityScope::Crate) => Self::Module(Vec::new()),
        }
    }

    pub fn visible_from(&self, module: &[String]) -> bool {
        match self {
            Self::Public => true,
            Self::Module(owner) => module.starts_with(owner),
        }
    }

    pub(super) fn permits(&self, exported: &Self) -> bool {
        match exported {
            Self::Public => matches!(self, Self::Public),
            Self::Module(module) => self.visible_from(module),
        }
    }
}
