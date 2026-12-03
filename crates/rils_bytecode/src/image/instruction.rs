//! VM instruction operands; disk encoding lives in format/instruction.

use super::*;

#[derive(Clone)]
pub(super) enum Instruction {
    LoadConstant {
        destination: usize,
        constant: usize,
    },
    LoadFunction {
        destination: usize,
        function: usize,
    },
    BindMethod {
        destination: usize,
        function: usize,
        receiver: usize,
    },
    BorrowTemporary {
        destination: usize,
        source: usize,
        mutable: bool,
    },
    Reborrow {
        destination: usize,
        source: usize,
        mutable: bool,
    },
    CoerceStr {
        destination: usize,
        source: usize,
    },
    CoerceSlice {
        destination: usize,
        source: usize,
        mutable: bool,
    },
    CreateClosure {
        destination: usize,
        function: usize,
        captures: Vec<usize>,
    },
    TakeLocal {
        destination: usize,
        local: usize,
    },
    TakePlace {
        destination: usize,
        place: BytecodePlace,
    },
    StoreLocal {
        local: usize,
        source: usize,
    },
    BindModuleLocal {
        local: usize,
        slot: usize,
    },
    InitLocal {
        module_slot: Option<usize>,
        local: usize,
        source: usize,
    },
    DropLocal {
        local: usize,
    },
    DropRegister {
        register: usize,
    },
    BorrowLocal {
        destination: usize,
        local: usize,
        mutable: bool,
    },
    BorrowPlace {
        destination: usize,
        place: BytecodePlace,
        mutable: bool,
    },
    Dereference {
        destination: usize,
        source: usize,
    },
    FollowReference {
        destination: usize,
        source: usize,
    },
    StoreDereference {
        reference: usize,
        source: usize,
    },
    StorePlace {
        place: BytecodePlace,
        source: usize,
    },
    IntoIterator {
        destination: usize,
        source: usize,
    },
    Unary {
        destination: usize,
        operator: UnaryOp,
        operand: usize,
    },
    NumericUnary {
        destination: usize,
        operator: UnaryOp,
        operand: usize,
        kind: MirNumericUnaryKind,
    },
    Cast {
        destination: usize,
        source: usize,
        from: IntegerType,
        target: IntegerType,
    },
    Binary {
        destination: usize,
        left: usize,
        operator: BinaryOp,
        right: usize,
    },
    IntegerBinary {
        destination: usize,
        left: usize,
        operator: BinaryOp,
        right: usize,
        integer: IntegerType,
    },
    FloatBinary {
        destination: usize,
        left: usize,
        operator: BinaryOp,
        right: usize,
        float: FloatType,
    },
    Call {
        destination: usize,
        function: usize,
        arguments: Vec<usize>,
    },
    CallValue {
        destination: usize,
        callee: usize,
        arguments: Vec<usize>,
    },
    CallImport {
        destination: usize,
        import: usize,
        arguments: Vec<usize>,
    },
    CallNative {
        destination: usize,
        import: usize,
        arguments: Vec<usize>,
    },
    Construct {
        destination: usize,
        type_id: usize,
        arguments: Vec<Type>,
        variant: Option<usize>,
        /// Source expressions have already executed. Registers are in declaration order.
        fields: Vec<usize>,
    },
    BuildTuple {
        expected: Type,
        destination: usize,
        elements: Vec<usize>,
    },
    BuildArray {
        expected: Type,
        destination: usize,
        elements: Vec<usize>,
    },
    BuildRepeatArray {
        expected: Type,
        destination: usize,
        value: usize,
        count: usize,
    },
    BuildRange {
        destination: usize,
        start: usize,
        end: usize,
    },
    BuildOptionNone {
        destination: usize,
        item_type: Type,
    },
    BuildOptionSome {
        destination: usize,
        source: usize,
        item_type: Type,
    },
    BuildResultOk {
        destination: usize,
        source: usize,
        result_type: Type,
    },
    BuildResultErr {
        destination: usize,
        source: usize,
        result_type: Type,
    },
    TryResult {
        destination: usize,
        source: usize,
    },
    ReadTag {
        destination: usize,
        source: usize,
        type_id: usize,
    },
    ProjectField {
        destination: usize,
        source: usize,
        type_id: usize,
        variant: Option<usize>,
        field: usize,
        access: MirFieldAccess,
    },
    Jump {
        target: usize,
    },
    Branch {
        condition: usize,
        then_target: usize,
        else_target: usize,
    },
    SwitchTag {
        tag: usize,
        targets: Vec<(u32, usize)>,
        default: usize,
    },
    IteratorNext {
        iterator: usize,
        destination: usize,
        some_target: usize,
        none_target: usize,
    },
    Return {
        source: usize,
    },
    MatchFail,
}
