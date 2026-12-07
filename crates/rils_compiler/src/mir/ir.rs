use crate::{
    ast::{BinaryOp, UnaryOp},
    hir::{
        FieldAccess, FunctionId, HirIteratorMethods, HirLiteral, HirTraitImplementation,
        HirTypeDefinition, LocalId, NumericUnaryKind, TypeId,
    },
    source::{SourceFile, Span},
    types::{FloatType, IntegerType, Type},
};

pub use crate::hir::{FieldAccess as MirFieldAccess, NumericUnaryKind as MirNumericUnaryKind};

pub type BlockId = usize;
pub type Register = usize;
pub type ConstantId = usize;

#[derive(Clone)]
pub struct MirPlace {
    pub local: LocalId,
    pub projections: Vec<MirProjection>,
}

#[derive(Clone)]
pub enum MirProjection {
    Field(String),
    RecordField { type_id: TypeId, index: usize },
    TupleField(usize),
    Index(Register),
    Deref,
}

pub struct MirProgram {
    pub data: Vec<rils_frontend::constant_data::DataSlot>,
    pub sources: Vec<SourceFile>,
    pub functions: Vec<MirFunction>,
    pub types: Vec<HirTypeDefinition>,
    pub iterators: std::collections::HashMap<String, HirIteratorMethods>,
    pub trait_implementations: Vec<HirTraitImplementation>,
    pub entry: FunctionId,
}

#[derive(Clone)]
pub struct MirFunction {
    pub capability: rils_frontend::semantic::CallableKind,
    pub parameter_capabilities: Vec<Option<rils_frontend::semantic::CallableKind>>,
    pub name: String,
    pub exported: bool,
    pub blocks: Vec<BasicBlock>,
    pub constants: Vec<HirLiteral>,
    pub register_count: usize,
    pub register_types: Vec<Type>,
    pub local_count: usize,
    pub local_mutability: Vec<bool>,
    pub local_types: Vec<Type>,
    pub parameter_count: usize,
    pub parameter_types: Vec<Type>,
    pub return_type: Type,
    pub capture_count: usize,
    pub captured_locals: Vec<LocalId>,
    pub span: Span,
}

#[derive(Clone)]
pub struct BasicBlock {
    pub instructions: Vec<SpannedInstruction>,
    pub terminator: Option<SpannedTerminator>,
}

#[derive(Clone)]
pub struct SpannedInstruction {
    pub instruction: MirInstruction,
    pub span: Span,
}

#[derive(Clone)]
pub enum MirInstruction {
    LoadConstant {
        destination: Register,
        constant: ConstantId,
    },
    LoadFunction {
        destination: Register,
        function: FunctionId,
    },
    BindMethod {
        destination: Register,
        function: FunctionId,
        receiver: Register,
    },
    BorrowTemporary {
        destination: Register,
        source: Register,
        mutable: bool,
    },
    Reborrow {
        destination: Register,
        source: Register,
        mutable: bool,
    },
    CoerceStr {
        destination: Register,
        source: Register,
    },
    CoerceSlice {
        destination: Register,
        source: Register,
        mutable: bool,
    },
    CreateClosure {
        destination: Register,
        function: FunctionId,
        captures: Vec<LocalId>,
    },
    TakeLocal {
        destination: Register,
        local: LocalId,
    },
    TakePlace {
        destination: Register,
        place: MirPlace,
    },
    StoreLocal {
        local: LocalId,
        source: Register,
    },
    BindModuleLocal {
        local: LocalId,
        slot: usize,
    },
    InitLocal {
        module_slot: Option<usize>,
        local: LocalId,
        source: Register,
    },
    DropLocal {
        local: LocalId,
    },
    DropRegister {
        register: Register,
    },
    BorrowLocal {
        destination: Register,
        local: LocalId,
        mutable: bool,
    },
    BorrowPlace {
        destination: Register,
        place: MirPlace,
        mutable: bool,
    },
    Dereference {
        destination: Register,
        source: Register,
    },
    /// Follow an intermediate reference in a nested dereference expression.
    FollowReference {
        destination: Register,
        source: Register,
    },
    StoreDereference {
        reference: Register,
        source: Register,
    },
    StorePlace {
        place: MirPlace,
        source: Register,
    },
    IntoIterator {
        destination: Register,
        source: Register,
    },
    Unary {
        destination: Register,
        operator: UnaryOp,
        operand: Register,
    },
    NumericUnary {
        destination: Register,
        operator: UnaryOp,
        operand: Register,
        kind: NumericUnaryKind,
    },
    Cast {
        destination: Register,
        source: Register,
        from: IntegerType,
        target: IntegerType,
    },
    Binary {
        destination: Register,
        left: Register,
        operator: BinaryOp,
        right: Register,
    },
    IntegerBinary {
        destination: Register,
        left: Register,
        operator: BinaryOp,
        right: Register,
        integer: IntegerType,
    },
    FloatBinary {
        destination: Register,
        left: Register,
        operator: BinaryOp,
        right: Register,
        float: FloatType,
    },
    Call {
        destination: Register,
        function: FunctionId,
        arguments: Vec<Register>,
    },
    CallValue {
        destination: Register,
        callee: Register,
        arguments: Vec<Register>,
    },
    CallImport {
        destination: Register,
        name: String,
        signature: crate::types::FunctionSignature,
        capability: String,
        arguments: Vec<Register>,
    },
    CallNative {
        destination: Register,
        symbol: String,
        parameter_types: Vec<Type>,
        return_type: Type,
        arguments: Vec<Register>,
    },
    ConstructRecord {
        destination: Register,
        type_id: TypeId,
        expected: Type,
        variant: Option<String>,
        fields: Vec<(String, Register)>,
    },
    ConstructTupleVariant {
        destination: Register,
        type_id: TypeId,
        expected: Type,
        variant: String,
        fields: Vec<Register>,
    },
    ConstructUnitVariant {
        destination: Register,
        type_id: TypeId,
        expected: Type,
        variant: String,
    },
    BuildTuple {
        expected: Type,
        destination: Register,
        elements: Vec<Register>,
    },
    BuildArray {
        expected: Type,
        destination: Register,
        elements: Vec<Register>,
    },
    BuildRepeatArray {
        expected: Type,
        destination: Register,
        value: Register,
        count: Register,
    },
    BuildRange {
        destination: Register,
        start: Register,
        end: Register,
    },
    BuildOptionNone {
        destination: Register,
        item_type: Type,
    },
    BuildOptionSome {
        destination: Register,
        source: Register,
        item_type: Type,
    },
    BuildResultOk {
        destination: Register,
        source: Register,
        result_type: Type,
    },
    BuildResultErr {
        destination: Register,
        source: Register,
        result_type: Type,
    },
    TryResult {
        destination: Register,
        source: Register,
    },
    ReadTag {
        destination: Register,
        source: Register,
        type_id: TypeId,
    },
    ProjectField {
        destination: Register,
        source: Register,
        type_id: TypeId,
        variant: Option<usize>,
        field: usize,
        access: FieldAccess,
    },
    ProjectElement {
        destination: Register,
        source: Register,
        index: usize,
        access: FieldAccess,
    },
}

#[derive(Clone)]
pub struct SpannedTerminator {
    pub terminator: MirTerminator,
    pub span: Span,
}

#[derive(Clone)]
pub enum MirTerminator {
    Goto(BlockId),
    Branch {
        condition: Register,
        then_block: BlockId,
        else_block: BlockId,
    },
    SwitchTag {
        tag: Register,
        targets: Vec<(u32, BlockId)>,
        default: BlockId,
    },
    IteratorNext {
        iterator: Register,
        destination: Register,
        some_block: BlockId,
        none_block: BlockId,
    },
    MatchFail,
    Return(Register),
}
