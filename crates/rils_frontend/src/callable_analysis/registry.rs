use super::*;

#[derive(Clone)]
pub(super) struct Function<'a> {
    pub name_span: Span,
    pub parameters: &'a [Parameter],
    pub generics: Vec<GenericParameter>,
    pub body: &'a Block,
    pub module: Vec<String>,
    pub return_type: Option<&'a Type>,
}

#[derive(Default)]
pub(super) struct Registry<'a> {
    pub functions: HashMap<Span, Function<'a>>,
    pub generated_bodies: Vec<Span>,
    pub names: HashMap<DefId, Span>,
    pub expressions: ExpressionIdentityMap,
}

impl<'a> Registry<'a> {
    pub fn new(units: &[(SourceId, &[String], &'a Program)], definitions: &DefMap) -> Self {
        let mut registry = Self::default();
        for (source, module, program) in units {
            registry
                .expressions
                .extend(ExpressionIdentityMap::allocate(program, *source));
            registry.statements(&program.statements, module, definitions);
        }
        registry
    }
    fn add(&mut self, function: Function<'a>, definitions: &DefMap) {
        if let Some(id) = definitions.resolution(function.name_span) {
            self.names.insert(id, function.body.span);
        }
        self.statements(&function.body.statements, &function.module, definitions);
        self.functions.insert(function.body.span, function);
    }
    fn statements(&mut self, statements: &'a [Stmt], module: &[String], definitions: &DefMap) {
        for statement in statements {
            match statement {
                Stmt::Function {
                    attributes,
                    name_span,
                    parameters,
                    generic_parameters,
                    return_type,
                    body,
                    ..
                } => {
                    if crate::ast::has_compiler_internal_attribute(attributes) {
                        self.generated_bodies.push(body.span);
                        continue;
                    }
                    self.add(
                        Function {
                            name_span: *name_span,
                            parameters,
                            generics: generic_parameters.clone(),
                            body,
                            module: module.to_vec(),
                            return_type: return_type.as_ref(),
                        },
                        definitions,
                    );
                }
                Stmt::Impl {
                    methods,
                    generic_parameters,
                    ..
                } => {
                    for method in methods {
                        if crate::ast::has_compiler_internal_attribute(&method.attributes) {
                            self.generated_bodies.push(method.body.span);
                            continue;
                        }
                        self.add(
                            Function {
                                name_span: method.name_span,
                                parameters: &method.parameters,
                                generics: generic_parameters
                                    .iter()
                                    .chain(&method.generic_parameters)
                                    .cloned()
                                    .collect(),
                                body: &method.body,
                                module: method
                                    .definition_module
                                    .clone()
                                    .unwrap_or_else(|| module.to_vec()),
                                return_type: method.return_type.as_ref(),
                            },
                            definitions,
                        );
                    }
                }
                Stmt::Module {
                    name,
                    statements: Some(children),
                    ..
                } => {
                    let mut module = module.to_vec();
                    module.push(name.clone());
                    self.statements(children, &module, definitions);
                }
                Stmt::Let { initializer, .. }
                | Stmt::Expr {
                    expression: initializer,
                    ..
                } => self.expression(initializer, module, definitions),
                Stmt::While {
                    condition, body, ..
                } => {
                    self.expression(condition, module, definitions);
                    self.statements(&body.statements, module, definitions);
                }
                Stmt::For { iterable, body, .. } => {
                    self.expression(iterable, module, definitions);
                    self.statements(&body.statements, module, definitions);
                }
                Stmt::Loop { body, .. } => self.statements(&body.statements, module, definitions),
                Stmt::Return {
                    value: Some(value), ..
                }
                | Stmt::Break {
                    value: Some(value), ..
                } => self.expression(value, module, definitions),
                _ => {}
            }
        }
    }
    fn expression(&mut self, expression: &'a Expr, module: &[String], definitions: &DefMap) {
        match expression {
            Expr::Block(block) => self.statements(&block.statements, module, definitions),
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(condition, module, definitions);
                self.statements(&then_branch.statements, module, definitions);
                if let Some(branch) = else_branch {
                    self.expression(branch, module, definitions);
                }
            }
            Expr::Match { value, arms, .. } => {
                self.expression(value, module, definitions);
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        self.expression(guard, module, definitions);
                    }
                    self.expression(&arm.expression, module, definitions);
                }
            }
            Expr::Call {
                callee, arguments, ..
            } => {
                self.expression(callee, module, definitions);
                for argument in arguments {
                    self.expression(argument, module, definitions);
                }
            }
            Expr::Binary { left, right, .. }
            | Expr::Logical { left, right, .. }
            | Expr::Range {
                start: left,
                end: right,
                ..
            }
            | Expr::Assign {
                target: left,
                value: right,
                ..
            }
            | Expr::Index {
                object: left,
                index: right,
                ..
            } => {
                self.expression(left, module, definitions);
                self.expression(right, module, definitions);
            }
            Expr::Member { object, .. }
            | Expr::Borrow { target: object, .. }
            | Expr::Unary {
                operand: object, ..
            }
            | Expr::Cast {
                operand: object, ..
            }
            | Expr::Try {
                operand: object, ..
            } => self.expression(object, module, definitions),
            Expr::Tuple { elements, .. } | Expr::Array { elements, .. } => {
                for element in elements {
                    self.expression(element, module, definitions);
                }
                if let Expr::Array {
                    repeat: Some(repeat),
                    ..
                } = expression
                {
                    self.expression(repeat, module, definitions);
                }
            }
            Expr::RecordLiteral { fields, .. } => {
                for field in fields {
                    self.expression(&field.value, module, definitions);
                }
            }
            _ => {}
        }
    }
}
