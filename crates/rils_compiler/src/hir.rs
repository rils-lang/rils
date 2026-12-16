use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
};

use crate::{
    HostContract, HostFunctionDeclaration, HostReceiver,
    ast::{Block, EnumVariant, Expr, Literal, Program, Stmt, UnaryOp},
    bytecode::CompileError,
    source::{SourceFile, SourceId, Span},
    types::{FunctionSignature, Type},
};

mod bound_calls;
mod builtin_impls;
mod call_expression;
mod captures;
mod construction;
mod defaults;
mod deref;
mod expression;
mod function;
mod function_ids;
mod function_values;
mod helpers;
mod import_values;
mod incremental_lower;
mod instance_obligations;
mod instance_traits;
mod instances;
mod ir;
mod literals;
mod local_functions;
mod module_bindings;
mod native_values;
mod paths;
mod places;
mod program;
mod signatures;
mod symbols;
mod trait_defaults;

pub use ir::*;
use literals::*;
pub(crate) use program::{
    lower_project_to_mir_with_cache, lower_project_with_host, lower_with_host,
};
use symbols::*;

fn overload_score(host: &HostContract, expected: &[Type], actual: &[Type]) -> Option<usize> {
    expected
        .iter()
        .zip(actual)
        .try_fold(0usize, |score, (expected, actual)| {
            if expected == actual {
                return Some(score);
            }
            if matches!(
                actual,
                Type::Unknown | Type::IntegerVariable(_) | Type::FloatVariable(_)
            ) {
                return Some(score + 100);
            }
            match (expected, actual) {
                (
                    Type::Named {
                        name: expected,
                        arguments: expected_arguments,
                    },
                    Type::Named {
                        name: actual,
                        arguments: actual_arguments,
                    },
                ) if expected_arguments.is_empty()
                    && actual_arguments.is_empty()
                    && host.is_type_assignable(expected, actual) =>
                {
                    Some(score + host.type_assignment_distance(expected, actual)?)
                }
                _ => None,
            }
        })
}

fn format_host_candidates(candidates: &[HostFunctionDeclaration]) -> String {
    candidates
        .iter()
        .map(|candidate| {
            format!(
                "  {}({}) -> {}",
                candidate.name,
                candidate
                    .signature
                    .parameters
                    .as_ref()
                    .expect("host signatures are fixed")
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                candidate.signature.return_type
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn collect_host_use_aliases(
    statements: &[Stmt],
    prefix: &mut Vec<String>,
    declarations: &rils_frontend::semantic::DeclarationTypeResolver,
    functions: &mut HashMap<String, Vec<HostFunctionDeclaration>>,
) {
    for statement in statements {
        match statement {
            Stmt::Use { imports, .. } => {
                for import in imports {
                    let pkg_root = declarations.package_root_for(prefix, import.span.source);
                    let candidates = use_resolution_candidates(prefix, &pkg_root, &import.path);
                    if import.kind == crate::ast::UseImportKind::Glob {
                        let declarations = functions
                            .iter()
                            .filter_map(|(name, declaration)| {
                                let member = candidates
                                    .iter()
                                    .find_map(|candidate| immediate_path_member(name, candidate))?;
                                Some((member.to_owned(), declaration.clone()))
                            })
                            .collect::<Vec<_>>();
                        for (name, declaration) in declarations {
                            functions.insert(qualified_name(prefix, &name), declaration);
                        }
                        continue;
                    }
                    let declarations = candidates
                        .iter()
                        .find_map(|candidate| functions.get(candidate))
                        .cloned();
                    if let Some(declarations) = declarations {
                        functions.insert(
                            qualified_name(prefix, import.binding_name().expect("single import")),
                            declarations,
                        );
                    }
                }
            }
            Stmt::Module {
                name,
                statements: Some(module_statements),
                ..
            } => {
                prefix.push(name.clone());
                collect_host_use_aliases(module_statements, prefix, declarations, functions);
                prefix.pop();
            }
            _ => {}
        }
    }
}

type ImportRecordMap = HashMap<FunctionId, (String, FunctionSignature, String, Type)>;

#[derive(Clone)]
struct GeneratedFunctions<'a> {
    module_bindings: Rc<RefCell<module_bindings::ModuleBindings>>,
    concrete_types: Rc<RefCell<HashSet<Type>>>,
    trait_instances: Rc<RefCell<HashSet<(Type, Type)>>>,
    callbacks: Rc<RefCell<instance_traits::CallbackRequirements>>,
    templates: Rc<HashMap<FunctionId, FunctionDeclaration<'a>>>,
    shared_projections:
        Rc<HashMap<rils_frontend::BodyId, Vec<rils_frontend::SharedProjectionConstraint>>>,
    instances: Rc<RefCell<instances::FunctionInstances>>,
    native_instances: Rc<RefCell<native_values::NativeFunctionInstances>>,
    import_instances: Rc<RefCell<import_values::ImportFunctionInstances>>,
    import_records: Rc<RefCell<ImportRecordMap>>,
    observer: Rc<RefCell<Option<crate::incremental::FunctionSideEffects>>>,
    instance_depth: Rc<Cell<usize>>,
    next_id: Rc<Cell<FunctionId>>,
    functions: Rc<RefCell<Vec<(FunctionId, HirFunction)>>>,
}

impl GeneratedFunctions<'_> {
    fn observe_concrete_type(&self, ty: &Type) {
        if let Some(observer) = self.observer.borrow_mut().as_mut() {
            observer.concrete_types.push(ty.clone());
        }
    }

    fn observe_callback(&self, req: &(String, String, Vec<Type>)) {
        if let Some(observer) = self.observer.borrow_mut().as_mut() {
            observer.callbacks.push(req.clone());
        }
    }

    fn observe_trait_instance(&self, pair: &(Type, Type)) {
        if let Some(observer) = self.observer.borrow_mut().as_mut() {
            observer.trait_instances.push(pair.clone());
        }
    }
}

#[derive(Default)]
struct TypeSymbols {
    names: HashMap<String, TypeId>,
    declarations: HashMap<Span, TypeId>,
}

#[derive(Clone)]
enum ScopedBinding<'a> {
    Local(LocalId),
    GuardRef(LocalId),
    DirectFunction(FunctionId),
    GenericTemplate(Rc<local_functions::LocalGenericTemplate<'a>>),
}

struct FunctionLowerer<'a> {
    functions: &'a HashMap<String, FunctionId>,
    types: &'a TypeSymbols,
    type_definitions: &'a [HirTypeDefinition],
    host_functions: &'a HashMap<String, Vec<HostFunctionDeclaration>>,
    host_methods: &'a HashMap<String, Vec<HostFunctionDeclaration>>,
    host_contract: &'a HostContract,
    expression_ids: &'a rils_frontend::semantic::ExpressionIdentityMap,
    pattern_ids: &'a rils_frontend::semantic::PatternIdentityMap,
    typeck_results: &'a rils_frontend::semantic::TypeckResults,
    def_map: &'a rils_frontend::semantic::DefMap,
    declaration_types: &'a rils_frontend::semantic::DeclarationTypeResolver,
    resolved_definitions: &'a HashMap<rils_frontend::DefId, MethodInfo>,
    trait_callables: &'a TraitCallables,
    namespace: String,
    self_type: Option<Type>,
    return_type: Option<Type>,
    scopes: Vec<HashMap<String, ScopedBinding<'a>>>,
    mutable: Vec<bool>,
    local_types: Vec<Type>,
    in_function: bool,
    has_module_graph: bool,
    capture_count: usize,
    generated: GeneratedFunctions<'a>,
    type_bindings: HashMap<String, Type>,
    type_bounds: HashMap<String, Vec<Type>>,
    captured: HashSet<LocalId>,
    module_locals: HashMap<usize, LocalId>,
    local_by_def_span: HashMap<Span, LocalId>,
}
