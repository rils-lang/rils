//! Solve generic parameter dependencies before checking nominal cycles.
use super::*;

pub struct LayoutDependencies {
    parameters: HashMap<String, HashSet<usize>>,
    native_parameters: HashMap<&'static str, HashSet<usize>>,
    edges: HashMap<String, HashSet<String>>,
}

impl LayoutDependencies {
    pub(super) fn new(definitions: &HashMap<String, Definition>) -> Self {
        let mut graph = Self {
            parameters: definitions
                .keys()
                .map(|name| (name.clone(), HashSet::new()))
                .collect(),
            native_parameters: HashMap::new(),
            edges: HashMap::new(),
        };
        let native_fields = rils_builtins::BUILTINS
            .iter()
            .filter_map(|declaration| {
                let rils_builtins::BuiltinLayout::Inline(fields) = declaration.layout? else {
                    return None;
                };
                Some((
                    declaration,
                    fields
                        .iter()
                        .map(|field| crate::standard_library::resolve_type_pattern(*field))
                        .collect::<Vec<_>>(),
                ))
            })
            .collect::<Vec<_>>();
        // A finite, monotone fixed point: each declaration can only acquire one
        // dependency per parameter. No recursive instantiation or depth limit.
        loop {
            let mut changed = false;
            for (name, definition) in definitions {
                let mut dependencies = HashSet::new();
                for field in &definition.fields {
                    graph.walk(field, false, &mut |ty| {
                        if let Type::Variable(variable) | Type::BoundVariable { name: variable, .. } = ty
                            && let Some(index) = definition.parameters.iter().position(|name| name == variable)
                        { dependencies.insert(index); }
                    });
                }
                let previous = graph.parameters.entry(name.clone()).or_default();
                let count = previous.len();
                previous.extend(dependencies);
                changed |= previous.len() != count;
            }
            for (declaration, fields) in &native_fields {
                let mut dependencies = HashSet::new();
                for field in fields {
                    graph.walk(field, true, &mut |ty| {
                        if let Type::Variable(variable) | Type::BoundVariable { name: variable, .. } = ty
                            && let Some(index) = declaration.type_parameters.iter().position(|name| name == variable)
                        { dependencies.insert(index); }
                    });
                }
                let previous = graph.native_parameters.entry(declaration.path).or_default();
                let count = previous.len();
                previous.extend(dependencies);
                changed |= previous.len() != count;
            }
            if !changed {
                break;
            }
        }
        for (name, definition) in definitions {
            let mut edges = HashSet::new();
            for field in &definition.fields {
                graph.walk(field, false, &mut |ty| {
                    if let Type::Named { name, .. } = ty {
                        edges.insert(name.clone());
                    }
                });
            }
            graph.edges.insert(name.clone(), edges);
        }
        graph
    }

    /// Follow only arguments required for the outer layout. Wrap<Wrap<i32>>
    /// is finite, while a field of type Wrap<Bad> inside Bad is cyclic.
    fn walk(&self, ty: &Type, native: bool, visit: &mut impl FnMut(&Type)) {
        visit(ty);
        match ty {
            Type::Named { name, arguments } if !native && self.parameters.contains_key(name) => {
                if let Some(parameters) = self.parameters.get(name) {
                    for index in parameters {
                        if let Some(argument) = arguments.get(*index) {
                            self.walk(argument, native, visit);
                        }
                    }
                }
            }
            Type::Tuple(items) => {
                for item in items {
                    self.walk(item, native, visit);
                }
            }
            Type::Array { element, .. } | Type::ArrayParameter { element, .. } => {
                self.walk(element, native, visit)
            }
            // References and callables have fixed outer representations. Their
            // ownership and lexical reference constraints are checked separately.
            _ => {
                let builtin = match ty {
                    // External declarations can spell a native sum nominally.
                    // Size dependencies must not depend on its expression-level
                    // representation or whether an instance has native methods.
                    Type::Named { name, arguments } => {
                        crate::standard_library::builtin_named_declaration(name)
                            .map(|declaration| (declaration, arguments.iter().collect()))
                    }
                    _ => crate::standard_library::builtin_type_arguments(ty),
                };
                if let Some((declaration, arguments)) = builtin
                    && let Some(parameters) = self.native_parameters.get(declaration.path)
                {
                    for index in parameters {
                        if let Some(argument) = arguments.get(*index) {
                            self.walk(argument, native, visit);
                        }
                    }
                }
            }
        }
    }

    /// Whether a field's inline dependencies reach its containing declaration.
    pub fn reaches(&self, field: &Type, root: &str) -> bool {
        let mut pending = Vec::new();
        self.walk(field, false, &mut |ty| {
            if let Type::Named { name, .. } = ty {
                pending.push(name.clone());
            }
        });
        let mut visited = HashSet::new();
        while let Some(name) = pending.pop() {
            if name == root {
                return true;
            }
            if visited.insert(name.clone())
                && let Some(edges) = self.edges.get(&name)
            {
                pending.extend(edges.iter().cloned());
            }
        }
        false
    }
}
