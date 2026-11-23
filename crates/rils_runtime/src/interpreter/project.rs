use std::collections::{HashMap, HashSet};

use rils_frontend::{ModuleGraph, ModuleId, ProjectSyntax};

use super::{Environment, Interpreter, ModuleValue, Rc, RefCell, RuntimeError, execution};
use crate::source::Span;

impl Interpreter {
    pub(super) fn initialize_project_modules(
        &mut self,
        syntax: &ProjectSyntax,
        graph: &ModuleGraph,
        imports: &rils_frontend::analysis::ModuleImports,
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

        let mut bodies = Vec::new();
        for program in syntax.roots() {
            let globals = self.globals.clone();
            let prepared = self.prepare_module(&program.statements, &globals)?;
            bodies.push((program, globals, None, prepared));
        }
        for (id, program) in syntax.modules_in_initialization_order(graph) {
            let module = modules.get(&id).ok_or_else(|| {
                RuntimeError::new("project module has no runtime environment", Span::default())
            })?;
            let prepared = self.prepare_module(&program.statements, &module.members)?;
            bodies.push((program, module.members.clone(), Some(module), prepared));
        }
        for (program, environment, module, prepared) in &mut bodies {
            Self::link_module_imports(
                &program.statements,
                environment,
                module.map(|value| value.as_ref()),
                prepared,
                imports,
            )?;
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
