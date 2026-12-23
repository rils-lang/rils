use super::*;

#[derive(Clone)]
pub(super) struct Function<'a> {
    pub name_span: Span,
    pub parameters: &'a [Parameter],
    pub generics: Vec<GenericParameter>,
    pub owner_type: Option<Type>,
    pub body: &'a Block,
    pub module: Vec<String>,
    pub return_type: Option<&'a Type>,
}

#[derive(Clone)]
pub(super) struct TypeDecl {
    pub generics: Vec<GenericParameter>,
    pub fields: Vec<(String, Type)>,
    pub variants: HashMap<String, VariantDecl>,
    pub module: Vec<String>,
}

#[derive(Clone)]
pub(super) enum VariantDecl {
    Unit,
    Tuple(Vec<Type>),
    Record(Vec<(String, Type)>),
}

#[derive(Default)]
pub(super) struct Registry<'a> {
    pub functions: HashMap<Span, Function<'a>>,
    pub types: HashMap<String, TypeDecl>,
    pub generated_bodies: Vec<Span>,
    pub names: HashMap<DefId, Span>,
    pub expressions: ExpressionIdentityMap,
    pub patterns: crate::semantic::PatternIdentityMap,
}

impl<'a> Registry<'a> {
    pub fn new(
        units: &[(SourceId, &[String], &'a Program)],
        definitions: &DefMap,
        derived_origins: &std::collections::HashSet<Span>,
    ) -> Self {
        let mut registry = Self::default();
        for (source, module, program) in units {
            registry
                .expressions
                .extend(ExpressionIdentityMap::allocate(program, *source));
            registry
                .patterns
                .extend(crate::semantic::PatternIdentityMap::allocate(
                    program, *source,
                ));
            registry.statements(&program.statements, module, definitions, derived_origins);
        }
        registry
    }
    fn add(
        &mut self,
        function: Function<'a>,
        source_method: Option<&crate::semantic::SourceMethodId>,
        definitions: &DefMap,
        derived_origins: &std::collections::HashSet<Span>,
    ) {
        if let Some(id) = source_method
            .and_then(|method| definitions.method_resolution(method))
            .or_else(|| definitions.resolution(function.name_span))
        {
            self.names.insert(id, function.body.span);
        }
        self.statements(
            &function.body.statements,
            &function.module,
            definitions,
            derived_origins,
        );
        self.functions.insert(function.body.span, function);
    }
    fn statements(
        &mut self,
        statements: &'a [Stmt],
        module: &[String],
        definitions: &DefMap,
        derived_origins: &std::collections::HashSet<Span>,
    ) {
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
                            owner_type: None,
                            body,
                            module: module.to_vec(),
                            return_type: return_type.as_ref(),
                        },
                        None,
                        definitions,
                        derived_origins,
                    );
                }
                Stmt::Struct {
                    name,
                    generic_parameters,
                    fields,
                    ..
                } => {
                    let canonical = if module.is_empty() {
                        name.clone()
                    } else {
                        format!("{}::{name}", module.join("::"))
                    };
                    self.types.insert(
                        canonical,
                        TypeDecl {
                            generics: generic_parameters.clone(),
                            fields: fields
                                .iter()
                                .map(|field| (field.name.clone(), field.type_annotation.clone()))
                                .collect(),
                            variants: HashMap::new(),
                            module: module.to_vec(),
                        },
                    );
                }
                Stmt::Enum {
                    name,
                    generic_parameters,
                    variants,
                    ..
                } => {
                    let canonical = if module.is_empty() {
                        name.clone()
                    } else {
                        format!("{}::{name}", module.join("::"))
                    };
                    let variants = variants
                        .iter()
                        .map(|variant| match variant {
                            crate::ast::EnumVariant::Unit { name, .. } => {
                                (name.clone(), VariantDecl::Unit)
                            }
                            crate::ast::EnumVariant::Tuple { name, fields, .. } => {
                                (name.clone(), VariantDecl::Tuple(fields.clone()))
                            }
                            crate::ast::EnumVariant::Record { name, fields, .. } => (
                                name.clone(),
                                VariantDecl::Record(
                                    fields
                                        .iter()
                                        .map(|field| {
                                            (field.name.clone(), field.type_annotation.clone())
                                        })
                                        .collect(),
                                ),
                            ),
                        })
                        .collect();
                    self.types.insert(
                        canonical,
                        TypeDecl {
                            generics: generic_parameters.clone(),
                            fields: Vec::new(),
                            variants,
                            module: module.to_vec(),
                        },
                    );
                }
                Stmt::Impl {
                    target,
                    trait_name,
                    methods,
                    generic_parameters,
                    span,
                    ..
                } => {
                    let derived = derived_origins.contains(span);
                    for method in methods {
                        if derived
                            || crate::ast::has_compiler_internal_attribute(&method.attributes)
                        {
                            self.generated_bodies.push(method.body.span);
                            continue;
                        }
                        let source_method = crate::semantic::SourceMethodId::new(
                            *span,
                            trait_name.as_deref().unwrap_or_default(),
                            &method.name,
                        );
                        self.add(
                            Function {
                                name_span: method.name_span,
                                parameters: &method.parameters,
                                generics: generic_parameters
                                    .iter()
                                    .chain(&method.generic_parameters)
                                    .cloned()
                                    .collect(),
                                owner_type: Some(target.clone()),
                                body: &method.body,
                                module: method
                                    .definition_module
                                    .clone()
                                    .unwrap_or_else(|| module.to_vec()),
                                return_type: method.return_type.as_ref(),
                            },
                            Some(&source_method),
                            definitions,
                            derived_origins,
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
                    self.statements(children, &module, definitions, derived_origins);
                }
                Stmt::Let {
                    initializer,
                    else_branch,
                    ..
                } => {
                    self.expression(initializer, module, definitions, derived_origins);
                    if let Some(else_branch) = else_branch {
                        self.statements(
                            &else_branch.statements,
                            module,
                            definitions,
                            derived_origins,
                        );
                    }
                }
                Stmt::Expr { expression, .. } => {
                    self.expression(expression, module, definitions, derived_origins)
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    self.expression(condition, module, definitions, derived_origins);
                    self.statements(&body.statements, module, definitions, derived_origins);
                }
                Stmt::WhileLet { value, body, .. } => {
                    self.expression(value, module, definitions, derived_origins);
                    self.statements(&body.statements, module, definitions, derived_origins);
                }
                Stmt::For { iterable, body, .. } => {
                    self.expression(iterable, module, definitions, derived_origins);
                    self.statements(&body.statements, module, definitions, derived_origins);
                }
                Stmt::Loop { body, .. } => {
                    self.statements(&body.statements, module, definitions, derived_origins)
                }
                Stmt::Return {
                    value: Some(value), ..
                }
                | Stmt::Break {
                    value: Some(value), ..
                } => self.expression(value, module, definitions, derived_origins),
                _ => {}
            }
        }
    }
    fn expression(
        &mut self,
        expression: &'a Expr,
        module: &[String],
        definitions: &DefMap,
        derived_origins: &std::collections::HashSet<Span>,
    ) {
        match expression {
            Expr::Closure {
                parameters,
                return_type,
                body,
                span,
                ..
            } => self.add(
                Function {
                    name_span: *span,
                    parameters,
                    generics: Vec::new(),
                    owner_type: None,
                    body,
                    module: module.to_vec(),
                    return_type: return_type.as_ref(),
                },
                None,
                definitions,
                derived_origins,
            ),
            Expr::Block(block) => {
                self.statements(&block.statements, module, definitions, derived_origins)
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(condition, module, definitions, derived_origins);
                self.statements(
                    &then_branch.statements,
                    module,
                    definitions,
                    derived_origins,
                );
                if let Some(branch) = else_branch {
                    self.expression(branch, module, definitions, derived_origins);
                }
            }
            Expr::IfLet {
                value,
                then_branch,
                else_branch,
                ..
            } => {
                self.expression(value, module, definitions, derived_origins);
                self.statements(
                    &then_branch.statements,
                    module,
                    definitions,
                    derived_origins,
                );
                if let Some(branch) = else_branch {
                    self.expression(branch, module, definitions, derived_origins);
                }
            }
            Expr::Match { value, arms, .. } => {
                self.expression(value, module, definitions, derived_origins);
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        self.expression(guard, module, definitions, derived_origins);
                    }
                    self.expression(&arm.expression, module, definitions, derived_origins);
                }
            }
            Expr::Call {
                callee, arguments, ..
            } => {
                self.expression(callee, module, definitions, derived_origins);
                for argument in arguments {
                    self.expression(argument, module, definitions, derived_origins);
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
                self.expression(left, module, definitions, derived_origins);
                self.expression(right, module, definitions, derived_origins);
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
            } => self.expression(object, module, definitions, derived_origins),
            Expr::Tuple { elements, .. } | Expr::Array { elements, .. } => {
                for element in elements {
                    self.expression(element, module, definitions, derived_origins);
                }
                if let Expr::Array {
                    repeat: Some(repeat),
                    ..
                } = expression
                {
                    self.expression(repeat, module, definitions, derived_origins);
                }
            }
            Expr::RecordLiteral { fields, .. } => {
                for field in fields {
                    self.expression(&field.value, module, definitions, derived_origins);
                }
            }
            _ => {}
        }
    }
}
