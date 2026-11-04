//! Declaration-level inline size dependencies, independent of source ASTs and
//! concrete layout allocation. Native dependencies come from stdlib metadata.
use std::collections::{HashMap, HashSet};

use crate::Type;

mod graph;
pub use graph::LayoutDependencies;

#[derive(Clone, Debug)]
struct Definition {
    parameters: Vec<String>,
    fields: Vec<Type>,
}

#[derive(Default)]
pub struct LayoutDeclarations {
    definitions: HashMap<String, Definition>,
}

impl LayoutDeclarations {
    /// Callers must resolve nominal identities and reject duplicate declarations
    /// before building the graph. Incremental source analysis may replace a name.
    pub fn define(&mut self, name: String, parameters: Vec<String>, fields: Vec<Type>) {
        self.definitions
            .insert(name, Definition { parameters, fields });
    }

    pub fn dependencies(&self) -> LayoutDependencies {
        LayoutDependencies::new(&self.definitions)
    }
}
