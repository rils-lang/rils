use std::collections::{HashMap, HashSet};

use rils_frontend::{ModuleGraph, ModuleId, ProjectSyntax};

use super::{Environment, Interpreter, ModuleValue, Rc, RefCell, RuntimeError, execution};
use crate::{ast::Stmt, source::Span};

impl Interpreter {
    pub(super) fn initialize_project_modules(
        &mut self,
        syntax: &ProjectSyntax,
        graph: &ModuleGraph,
    ) -> Result<HashMap<ModuleId, Rc<ModuleValue>>, RuntimeError> {
        let mut modules = HashMap::<ModuleId, Rc<ModuleValue>>::new();
        for data in graph.modules().filter(|data| !data.path.is_empty()) {
            let parent = data
                .parent
                .and_then(|id| graph.module(id))
                .and_then(|parent| {
                    if parent.path.is_empty() {
                        Some(self.globals.clone())
                    } else {
                        modules.get(&parent.id).map(|value| value.members.clone())
                    }
                })
                .ok_or_else(|| {
                    RuntimeError::new(
                        format!("module `{}` has no initialized parent", data.path),
                        Span::default(),
                    )
                })?;
            let name = data
                .path
                .rsplit("::")
                .next()
                .expect("non-root module")
                .to_owned();
            let module = Rc::new(ModuleValue {
                members: Environment::named_module_child(parent.clone(), &name),
                name,
                public: RefCell::default(),
            });
            parent.borrow_mut().define(
                module.name.clone(),
                crate::value::Declaration::Module(module.clone()),
                false,
                None,
            );
            modules.insert(data.id, module);
        }

        let order = module_initialization_order(syntax, graph)?;
        let mut bodies = Vec::new();
        for program in syntax.roots() {
            let globals = self.globals.clone();
            let prepared = self.prepare_module(&program.statements, &globals)?;
            bodies.push((program, globals, None, prepared));
        }
        for id in order {
            let program = syntax.module(id).expect("project syntax module");
            let module = modules.get(&id).ok_or_else(|| {
                RuntimeError::new("project module has no runtime environment", Span::default())
            })?;
            let prepared = self.prepare_module(&program.statements, &module.members)?;
            bodies.push((program, module.members.clone(), Some(module), prepared));
        }
        for (program, environment, module, mut prepared) in bodies {
            self.run_statements(
                &program.statements,
                environment.clone(),
                Some(&mut prepared),
            )?;
            if let Some(module) = module {
                let mut public = HashSet::new();
                for statement in &program.statements {
                    public.extend(execution::public_names(statement, &environment)?);
                }
                *module.public.borrow_mut() = public;
            }
        }
        Ok(modules)
    }
}

fn module_initialization_order(
    syntax: &ProjectSyntax,
    graph: &ModuleGraph,
) -> Result<Vec<ModuleId>, RuntimeError> {
    let modules = syntax
        .modules()
        .map(|(module, _)| module)
        .collect::<HashSet<_>>();
    let mut dependencies = HashMap::new();
    for (module, program) in syntax.modules() {
        let mut module_dependencies = Vec::new();
        for statement in &program.statements {
            let Stmt::Use { imports, .. } = statement else {
                continue;
            };
            for import in imports {
                let dependency = (1..=import.path.len()).rev().find_map(|length| {
                    graph
                        .resolve(module, &import.path[..length].join("::"))
                        .map(|module| module.id)
                });
                if let Some(dependency) = dependency
                    && dependency != module
                    && modules.contains(&dependency)
                    && !module_dependencies.contains(&dependency)
                {
                    module_dependencies.push(dependency);
                }
            }
        }
        dependencies.insert(module, module_dependencies);
    }

    let mut order = Vec::with_capacity(modules.len());
    let mut visited = HashSet::new();
    for (module, _) in syntax.modules() {
        visit(
            module,
            graph,
            &dependencies,
            &mut Vec::new(),
            &mut visited,
            &mut order,
        )?;
    }
    Ok(order)
}

fn visit(
    module: ModuleId,
    graph: &ModuleGraph,
    dependencies: &HashMap<ModuleId, Vec<ModuleId>>,
    visiting: &mut Vec<ModuleId>,
    visited: &mut HashSet<ModuleId>,
    order: &mut Vec<ModuleId>,
) -> Result<(), RuntimeError> {
    if visited.contains(&module) {
        return Ok(());
    }
    if let Some(start) = visiting.iter().position(|candidate| *candidate == module) {
        let mut cycle = visiting[start..]
            .iter()
            .filter_map(|module| graph.module(*module))
            .map(|module| module.path.clone())
            .collect::<Vec<_>>();
        cycle.push(
            graph
                .module(module)
                .map(|module| module.path.clone())
                .unwrap_or_else(|| "<unknown>".into()),
        );
        return Err(RuntimeError::new(
            format!("project module import cycle: {}", cycle.join(" -> ")),
            Span::default(),
        ));
    }
    visiting.push(module);
    if let Some(module_dependencies) = dependencies.get(&module) {
        for dependency in module_dependencies {
            visit(*dependency, graph, dependencies, visiting, visited, order)?;
        }
    }
    visiting.pop();
    visited.insert(module);
    order.push(module);
    Ok(())
}
