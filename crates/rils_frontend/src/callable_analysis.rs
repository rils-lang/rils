//! Shared capture effects, callable provenance, and callable-contract checking.
use crate::{
    DefId, ExprId, SourceId, Span, Type,
    analysis::{AnalysisDiagnostic, DocumentAnalysis},
    ast::{Block, Expr, GenericParameter, Parameter, Program, Stmt},
    semantic::{
        CallableCapabilities, CallableKind, DeclarationTypeResolver, DefMap, ExpressionIdentityMap,
        ResolvedCall, TypeckResults,
    },
};
use std::collections::HashMap;

mod contracts;
mod expressions;
mod flow;
mod registry;
mod values;
use registry::{Function, Registry};
use values::{Facts, Place, State, Summary};

pub(crate) fn refresh(
    units: &[(SourceId, &[String], &Program)],
    declarations: &DeclarationTypeResolver,
    analysis: &mut DocumentAnalysis,
) {
    // Project analysis replaces provisional single-document results after all
    // source declarations and imports have acquired their canonical identities.
    analysis
        .diagnostics
        .retain(|d| !analysis.callable_diagnostics.contains(d));
    analysis.callable_diagnostics.clear();
    let derived_origins = declarations.derived_source_origins();
    let registry = Registry::new(units, &analysis.def_map, &derived_origins);
    analysis.typeck_results.function_signatures = registry
        .functions
        .iter()
        .filter_map(|(body, function)| {
            let signature = analysis
                .def_map
                .definition_at(function.name_span)?
                .inferred_type
                .as_ref()?;
            Some((*body, signature.clone()))
        })
        .collect();
    let mut summaries = HashMap::new();
    let mut bindings = HashMap::new();
    let mut final_result = None;
    for _ in 0..64 {
        let mut checker = Checker {
            registry: &registry,
            declarations,
            definitions: &analysis.def_map,
            types: &analysis.typeck_results,
            summaries: &summaries,
            previous_bindings: &bindings,
            next_summaries: HashMap::new(),
            next_bindings: HashMap::new(),
            expressions: HashMap::new(),
            diagnostics: Vec::new(),
            module: Vec::new(),
            current: None,
            effect: CallableKind::Shared,
            returns: Vec::new(),
            loops: Vec::new(),
        };
        for (_, module, program) in units {
            checker.module = module.to_vec();
            checker.statements(&program.statements, &mut State::default());
        }
        let stable = checker.next_summaries == summaries && checker.next_bindings == bindings;
        let next = std::mem::take(&mut checker.next_summaries);
        let next_bindings = std::mem::take(&mut checker.next_bindings);
        let result = (checker.diagnostics, checker.expressions);
        summaries = next;
        bindings = next_bindings;
        final_result = Some(result);
        if stable {
            break;
        }
    }
    let (diagnostics, expressions) = final_result.unwrap_or_default();
    analysis.typeck_results.callable_capabilities = CallableCapabilities {
        bodies: summaries
            .into_iter()
            .map(|(body, summary)| (body, summary.kind))
            .collect(),
        expressions,
        parameters: registry
            .functions
            .iter()
            .filter_map(|(body, function)| {
                let requirements = function
                    .parameters
                    .iter()
                    .map(|parameter| {
                        let Some(Type::Variable(name) | Type::BoundVariable { name, .. }) =
                            &parameter.type_annotation
                        else {
                            return None;
                        };
                        function
                            .generics
                            .iter()
                            .find(|generic| generic.name == *name)
                            .into_iter()
                            .flat_map(|generic| &generic.bounds)
                            .filter_map(|bound| {
                                match declarations.resolve(bound, &function.module) {
                                    Type::Named { name, .. }
                                        if !declarations.is_declared_type(&name) =>
                                    {
                                        rils_builtins::callable_trait_kind(&name)
                                    }
                                    _ => None,
                                }
                            })
                            .max()
                    })
                    .collect::<Vec<_>>();
                // Unconstrained declarations need no table. In particular,
                // synthetic derives can share spans but have different arity.
                requirements
                    .iter()
                    .any(Option::is_some)
                    .then_some((*body, requirements))
            })
            .collect(),
    };
    // Compiler-generated derives have no lexical captures. Their synthetic
    // expressions may share spans, so never feed them to source-place analysis.
    analysis.typeck_results.callable_capabilities.bodies.extend(
        registry
            .generated_bodies
            .iter()
            .map(|body| (*body, CallableKind::Shared)),
    );
    for body in &registry.generated_bodies {
        analysis
            .typeck_results
            .callable_capabilities
            .parameters
            .remove(body);
        analysis.typeck_results.function_signatures.remove(body);
    }
    analysis.callable_diagnostics = diagnostics;
    analysis
        .diagnostics
        .extend(analysis.callable_diagnostics.iter().cloned());
    analysis.sort_diagnostics();
}

struct Checker<'a> {
    registry: &'a Registry<'a>,
    declarations: &'a DeclarationTypeResolver,
    definitions: &'a DefMap,
    types: &'a TypeckResults,
    summaries: &'a HashMap<Span, Summary>,
    previous_bindings: &'a HashMap<DefId, Facts>,
    next_summaries: HashMap<Span, Summary>,
    next_bindings: HashMap<DefId, Facts>,
    expressions: HashMap<ExprId, CallableKind>,
    diagnostics: Vec<AnalysisDiagnostic>,
    module: Vec<String>,
    current: Option<Span>,
    effect: CallableKind,
    returns: Vec<Facts>,
    loops: Vec<(Vec<State>, Vec<State>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Owned,
    Shared,
    Mutable,
    Projection,
    Write,
}

impl Checker<'_> {
    fn id(&self, expression: &Expr) -> Option<ExprId> {
        self.registry.expressions.get(expression)
    }
    fn ty(&self, expression: &Expr) -> Type {
        self.id(expression)
            .and_then(|id| self.types.expression_type(id))
            .cloned()
            .unwrap_or(Type::Unknown)
    }
    fn definition(&self, expression: &Expr) -> Option<DefId> {
        self.id(expression)
            .and_then(|id| self.types.resolved_value(id))
            .or_else(|| self.definitions.resolution(expression.span()))
    }
    fn diagnostic(&mut self, message: impl Into<String>, span: Span) {
        let diagnostic = AnalysisDiagnostic::error(message, span);
        if !self.diagnostics.contains(&diagnostic) {
            self.diagnostics.push(diagnostic);
        }
    }
    fn bound_kind(&self, bound: &Type) -> Option<CallableKind> {
        let Type::Named { name, .. } = self.declarations.resolve(bound, &self.module) else {
            return None;
        };
        (!self.declarations.is_declared_type(&name))
            .then(|| rils_builtins::callable_trait_kind(&name))
            .flatten()
    }
}
