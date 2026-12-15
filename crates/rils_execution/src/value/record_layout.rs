//! Concrete native layouts derived from the existing user struct declarations.

use std::{collections::HashMap, rc::Rc};

use rils_value::DynamicLayout;

use crate::Type;

use super::{EnumType, StructType};

mod dependencies;
use dependencies::DeclarationErrors;

/// Validate a complete external declaration table, including unused types.
/// Standard library names in this table must match the generated native schema;
/// unlike resolved source scopes, duplicate or shadowing entries are invalid.
pub fn validate_layout_declarations<'a>(
    definitions: impl IntoIterator<Item = &'a StructType>,
    enums: impl IntoIterator<Item = &'a EnumType>,
) -> Result<(), String> {
    DeclarationErrors::collect(definitions, enums, true).validate()
}

mod contracts;
mod provider;
mod snapshot;
pub use provider::{NativeLayoutProvider, NativeLayoutSnapshot};
pub(super) use snapshot::fixed_layout;
use snapshot::{Declarations, EnumDeclaration, StructDeclaration};

/// Owns an immutable declaration snapshot and a cache of demanded layout nodes.
pub struct RecordLayoutResolver {
    context: rils_value::LayoutContext,
}

impl RecordLayoutResolver {
    pub fn new(definitions: &[Rc<StructType>]) -> Self {
        Self::with_enums(definitions, &[])
    }
    pub fn with_enums(definitions: &[Rc<StructType>], enums: &[Rc<EnumType>]) -> Self {
        Self::with_provider(definitions, enums, None)
    }
    pub fn with_provider(
        definitions: &[Rc<StructType>],
        enums: &[Rc<EnumType>],
        provider: Option<&dyn NativeLayoutProvider>,
    ) -> Self {
        Self::with_bound_layouts(definitions, enums, provider, HashMap::new())
    }

    /// Preserve already validated inline storage when composing another type.
    /// Callers must exclude layouts with deferred sequence descendants.
    pub(crate) fn with_bound_layouts(
        definitions: &[Rc<StructType>],
        enums: &[Rc<EnumType>],
        provider: Option<&dyn NativeLayoutProvider>,
        bound: HashMap<Type, Rc<DynamicLayout>>,
    ) -> Self {
        let mut shared_resolvers = Vec::new();
        let source = Declarations {
            bound,
            errors: DeclarationErrors::collect(
                definitions.iter().map(Rc::as_ref),
                enums.iter().map(Rc::as_ref),
                false,
            ),
            definitions: definitions
                .iter()
                .map(|definition| StructDeclaration::new(definition, &mut shared_resolvers))
                .collect(),
            enums: enums
                .iter()
                .map(|definition| EnumDeclaration::new(definition, &mut shared_resolvers))
                .collect(),
            native: provider
                .map(NativeLayoutProvider::snapshot)
                .unwrap_or_default(),
        };
        Self {
            context: rils_value::LayoutContext::new(Rc::new(source)),
        }
    }
    pub fn resolve(&mut self, ty: &Type) -> Result<Rc<DynamicLayout>, String> {
        self.context.resolve(ty)
    }
}
