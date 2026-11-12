use super::*;

impl Checker<'_> {
    pub(super) fn collect_nominals(&mut self, statements: &[Stmt]) {
        for statement in statements {
            match statement {
                Stmt::Module {
                    name,
                    statements: Some(statements),
                    ..
                } => {
                    self.module_path.push(name.clone());
                    self.collect_nominals(statements);
                    self.module_path.pop();
                }
                Stmt::Impl {
                    target,
                    trait_name,
                    methods,
                    ..
                } => {
                    let Type::Named { name, .. } =
                        self.declaration_types.resolve(target, &self.module_path)
                    else {
                        continue;
                    };
                    if let Some(trait_name) = trait_name
                        .as_deref()
                        .and_then(crate::standard_library::builtin_trait_name)
                    {
                        for member in rils_builtins::builtin(trait_name)
                            .into_iter()
                            .flat_map(|declaration| declaration.members)
                        {
                            if crate::builtin_trait_default(trait_name, member.name).is_none() {
                                continue;
                            }
                            let Some(receiver) = member.receiver else {
                                continue;
                            };
                            let mode = match receiver {
                                rils_builtins::ReceiverMode::Owned => ReceiverMode::Owned,
                                rils_builtins::ReceiverMode::Shared => {
                                    ReceiverMode::Borrowed { mutable: false }
                                }
                                rils_builtins::ReceiverMode::Mutable => {
                                    ReceiverMode::Borrowed { mutable: true }
                                }
                            };
                            self.receivers
                                .insert((name.clone(), member.name.into()), mode);
                        }
                    }
                    for method in methods {
                        let Some(receiver) = method
                            .parameters
                            .first()
                            .filter(|parameter| parameter.name == "self")
                        else {
                            continue;
                        };
                        let mode = match &receiver.type_annotation {
                            Some(Type::Reference { mutable, .. }) => {
                                ReceiverMode::Borrowed { mutable: *mutable }
                            }
                            _ => ReceiverMode::Owned,
                        };
                        self.receivers
                            .insert((name.clone(), method.name.clone()), mode);
                        if trait_name.is_none() {
                            self.inherent_receivers
                                .insert((name.clone(), method.name.clone()), mode);
                        }
                    }
                }
                _ => {}
            }
        }
    }
}
