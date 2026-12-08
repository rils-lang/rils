use std::collections::HashMap;

use crate::{
    ast::{BinaryOp, EnumVariant, GenericParameter, LogicalOp, NamedField, UnaryOp},
    source::{SourceFile, Span},
    types::{FloatType, FunctionSignature, IntegerType, Type},
};

pub type LocalId = usize;
pub type FunctionId = usize;
pub type TypeId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumericUnaryKind {
    Integer(IntegerType),
    Float(FloatType),
    Bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumericBinaryKind {
    Integer(IntegerType),
    Float(FloatType),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldAccess {
    BorrowShared,
    BorrowMut,
    Move,
}

pub struct HirPlace {
    pub local: LocalId,
    pub projections: Vec<HirProjection>,
}

pub enum HirProjection {
    Field { name: String, field_type: Type },
    RecordField { type_id: TypeId, index: usize },
    TupleField(usize),
    Index(Box<HirExpression>),
    Deref,
}

pub struct HirProgram {
    pub data: Vec<rils_frontend::constant_data::DataSlot>,
    pub module_slots: HashMap<rils_frontend::DefId, usize>,
    pub sources: Vec<SourceFile>,
    pub functions: Vec<HirFunction>,
    pub types: Vec<HirTypeDefinition>,
    pub iterators: HashMap<String, HirIteratorMethods>,
    pub trait_implementations: Vec<HirTraitImplementation>,
    pub entry: FunctionId,
}

#[derive(Clone)]
pub struct HirTraitImplementation {
    pub target: String,
    pub trait_name: String,
    pub source: crate::source::SourceId,
    pub methods: HashMap<String, FunctionId>,
    pub generic_methods: Vec<(String, FunctionId)>,
}

#[derive(Clone, Default)]
pub struct HirIteratorMethods {
    pub into_iter: Option<FunctionId>,
    pub next: Option<FunctionId>,
}

#[derive(Debug)]
pub enum HirTypeDefinition {
    Struct {
        name: String,
        opaque_native: bool,
        generic_parameters: Vec<GenericParameter>,
        fields: Vec<NamedField>,
    },
    Enum {
        name: String,
        generic_parameters: Vec<GenericParameter>,
        variants: Vec<EnumVariant>,
    },
}

pub struct HirFunction {
    pub module_locals: HashMap<usize, LocalId>,
    pub capability: rils_frontend::semantic::CallableKind,
    pub parameter_capabilities: Vec<Option<rils_frontend::semantic::CallableKind>>,
    pub name: String,
    pub exported: bool,
    pub parameter_count: usize,
    pub parameter_types: Vec<Type>,
    pub return_type: Type,
    pub capture_count: usize,
    pub captured_locals: Vec<LocalId>,
    pub local_count: usize,
    pub local_mutability: Vec<bool>,
    pub local_types: Vec<Type>,
    pub statements: Vec<HirStatement>,
    pub span: Span,
}

pub struct HirLetPattern {
    pub definitions: Vec<(LocalId, rils_frontend::DefId)>,
    pub pattern: HirPattern,
    pub scrutinee_type: Type,
    pub initializer: HirExpression,
    pub else_branch: Option<Vec<HirStatement>>,
    pub span: Span,
}

pub enum HirStatement {
    DefineFunction {
        local: LocalId,
        function: FunctionId,
        captures: Vec<LocalId>,
        span: Span,
    },
    Let {
        definition: Option<rils_frontend::DefId>,
        local: LocalId,
        initializer: HirExpression,
        span: Span,
    },
    LetPattern(Box<HirLetPattern>),
    While {
        condition: HirExpression,
        body: Vec<HirStatement>,
        span: Span,
    },
    Loop {
        body: Vec<HirStatement>,
        result_type: Type,
        span: Span,
    },
    For {
        binding: LocalId,
        iterable: HirExpression,
        iterator_type: Type,
        body: Vec<HirStatement>,
        span: Span,
    },
    Return {
        value: Option<HirExpression>,
        span: Span,
    },
    Break {
        value: Option<HirExpression>,
        span: Span,
    },
    Continue {
        span: Span,
    },
    DropLocal {
        local: LocalId,
        /// `true` for lexical scope-exit drops owned by the enclosing block;
        /// `false` for positional NLL early drops of outer or still-in-scope bindings.
        scope_exit: bool,
        span: Span,
    },
    Expression {
        expression: HirExpression,
        terminated: bool,
        span: Span,
    },
}

pub enum HirExpression {
    Literal {
        value: HirLiteral,
        span: Span,
    },
    Local {
        local: LocalId,
        span: Span,
    },
    Function {
        function: FunctionId,
        span: Span,
    },
    CreateClosure {
        function: FunctionId,
        captures: Vec<LocalId>,
        span: Span,
    },
    BindMethod {
        function: FunctionId,
        receiver: Box<HirExpression>,
        span: Span,
    },
    BorrowTemporary {
        value: Box<HirExpression>,
        mutable: bool,
        span: Span,
    },
    Reborrow {
        reference: Box<HirExpression>,
        mutable: bool,
        span: Span,
    },
    Place {
        place: HirPlace,
        span: Span,
    },
    ProjectTemporary {
        owner: Box<HirExpression>,
        projections: Vec<HirProjection>,
        borrow: Option<bool>,
        span: Span,
    },
    Assign {
        local: LocalId,
        value: Box<HirExpression>,
        span: Span,
    },
    AssignPlace {
        place: HirPlace,
        value: Box<HirExpression>,
        span: Span,
    },
    AssignDereference {
        reference: Box<HirExpression>,
        value: Box<HirExpression>,
        span: Span,
    },
    BorrowLocal {
        local: LocalId,
        mutable: bool,
        span: Span,
    },
    BorrowPlace {
        place: HirPlace,
        mutable: bool,
        span: Span,
    },
    Unary {
        operator: UnaryOp,
        operand: Box<HirExpression>,
        numeric: Option<NumericUnaryKind>,
        result_type: Type,
        span: Span,
    },
    Cast {
        operand: Box<HirExpression>,
        from: IntegerType,
        target: IntegerType,
        span: Span,
    },
    Binary {
        left: Box<HirExpression>,
        operator: BinaryOp,
        right: Box<HirExpression>,
        numeric: Option<NumericBinaryKind>,
        result_type: Type,
        span: Span,
    },
    Logical {
        left: Box<HirExpression>,
        operator: LogicalOp,
        right: Box<HirExpression>,
        span: Span,
    },
    Call {
        function: FunctionId,
        arguments: Vec<HirExpression>,
        span: Span,
    },
    CallValue {
        callee: Box<HirExpression>,
        arguments: Vec<HirExpression>,
        span: Span,
    },
    CallImport {
        name: String,
        signature: FunctionSignature,
        capability: String,
        arguments: Vec<HirExpression>,
        span: Span,
    },
    CallNative {
        symbol: String,
        return_type: Type,
        arguments: Vec<HirExpression>,
        span: Span,
    },
    IntoIterator {
        value: Box<HirExpression>,
        iterator_type: Type,
        span: Span,
    },
    ConstructRecord {
        type_id: TypeId,
        expected: Type,
        variant: Option<String>,
        fields: Vec<(String, HirExpression)>,
        span: Span,
    },
    ConstructTupleVariant {
        type_id: TypeId,
        expected: Type,
        variant: String,
        fields: Vec<HirExpression>,
        span: Span,
    },
    ConstructUnitVariant {
        type_id: TypeId,
        expected: Type,
        variant: String,
        span: Span,
    },
    Tuple {
        expected: Type,
        elements: Vec<HirExpression>,
        span: Span,
    },
    Array {
        expected: Type,
        elements: Vec<HirExpression>,
        repeat: Option<Box<HirExpression>>,
        span: Span,
    },
    Range {
        start: Box<HirExpression>,
        end: Box<HirExpression>,
        span: Span,
    },
    OptionNone {
        item_type: Type,
        span: Span,
    },
    OptionSome {
        value: Box<HirExpression>,
        item_type: Type,
        span: Span,
    },
    ResultOk {
        value: Box<HirExpression>,
        result_type: Type,
        span: Span,
    },
    ResultErr {
        value: Box<HirExpression>,
        result_type: Type,
        span: Span,
    },
    Try {
        operand: Box<HirExpression>,
        span: Span,
    },
    Match {
        value: Box<HirExpression>,
        scrutinee_type: Type,
        arms: Vec<HirMatchArm>,
        result_type: Type,
        span: Span,
    },
    If {
        condition: Box<HirExpression>,
        then_branch: Vec<HirStatement>,
        else_branch: Option<Box<HirExpression>>,
        result_type: Type,
        span: Span,
    },
    Block {
        statements: Vec<HirStatement>,
        result_type: Type,
        span: Span,
    },
}

pub struct HirMatchGuard {
    pub pattern: HirPattern,
    pub guard_refs: bool,
    pub condition: HirExpression,
    pub guard_locals: Vec<LocalId>,
    pub span: Span,
}

pub struct HirMatchArm {
    pub pattern: HirPattern,
    pub guard: Option<HirMatchGuard>,
    pub expression: HirExpression,
    pub span: Span,
}

pub type HirPattern = rils_frontend::semantic::MatchPattern<TypeId, LocalId, HirLiteral>;

pub use rils_frontend::constant_data::Scalar as HirLiteral;

pub(crate) fn instantiate_nominal_field_type(
    types: &[HirTypeDefinition],
    type_id: TypeId,
    variant: Option<usize>,
    native: Option<rils_builtins::SumBranch>,
    field_index: usize,
    owner_type: &Type,
) -> Type {
    if let Some(branch) = native {
        return match (branch, owner_type) {
            (rils_builtins::SumBranch::Some, Type::Option(item)) => (**item).clone(),
            (rils_builtins::SumBranch::Ok, Type::Result(ok, _)) => (**ok).clone(),
            (rils_builtins::SumBranch::Err, Type::Result(_, err)) => (**err).clone(),
            _ => Type::Unit,
        };
    }
    match (owner_type, variant) {
        (Type::Option(item), Some(1)) => return (**item).clone(),
        (Type::Result(ok, _), Some(0)) => return (**ok).clone(),
        (Type::Result(_, err), Some(1)) => return (**err).clone(),
        _ => {}
    }
    let arguments = match owner_type {
        Type::Named { arguments, .. } => arguments.as_slice(),
        _ => &[],
    };
    match types.get(type_id) {
        Some(HirTypeDefinition::Struct {
            generic_parameters,
            fields,
            ..
        }) if variant.is_none() => {
            let bindings: HashMap<String, Type> = generic_parameters
                .iter()
                .zip(arguments)
                .map(|(parameter, arg)| (parameter.name.clone(), arg.clone()))
                .collect();
            fields
                .get(field_index)
                .map(|field| field.type_annotation.substitute(&bindings))
                .unwrap_or(Type::Unit)
        }
        Some(HirTypeDefinition::Enum {
            generic_parameters,
            variants,
            ..
        }) => {
            let bindings: HashMap<String, Type> = generic_parameters
                .iter()
                .zip(arguments)
                .map(|(parameter, arg)| (parameter.name.clone(), arg.clone()))
                .collect();
            match variant.and_then(|v| variants.get(v)) {
                Some(EnumVariant::Tuple { fields, .. }) => fields
                    .get(field_index)
                    .map(|ty| ty.substitute(&bindings))
                    .unwrap_or(Type::Unit),
                Some(EnumVariant::Record { fields, .. }) => fields
                    .get(field_index)
                    .map(|field| field.type_annotation.substitute(&bindings))
                    .unwrap_or(Type::Unit),
                _ => Type::Unit,
            }
        }
        _ => Type::Unit,
    }
}
