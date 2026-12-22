use crate::source::{SourceFile, Span};
use crate::types::Type;

/// Template-only type names accepted by built-in declaration generators.
/// They are not additional types in ordinary Rils source.
pub fn is_builtin_signature_placeholder(name: &str) -> bool {
    name == "integer" || (name.len() == 1 && name.as_bytes()[0].is_ascii_uppercase())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// Source ranges parsed with trusted language-package privileges.
    /// Retained per declaration so merging roots never grants privileges to user code.
    pub language_declaration_spans: Vec<Span>,
    pub statements: Vec<Stmt>,
    pub type_references: Vec<TypeReference>,
    pub macros: Vec<MacroSymbol>,
    /// Generated method bodies with distinct source identities.
    pub generated_sources: Vec<SourceFile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroSymbol {
    pub name: String,
    /// Native macro declarations have no definition in this source file.
    pub name_span: Option<Span>,
    pub references: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeReference {
    pub name: String,
    /// Path up to this segment; qualifiers may denote modules, terminal segments may not.
    pub path: Vec<String>,
    pub is_qualifier: bool,
    pub span: Span,
    pub definition_span: Option<Span>,
    pub is_builtin: bool,
    pub arguments: Vec<Type>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub mutable: bool,
    pub type_annotation: Option<Type>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenericParameter {
    pub is_const: bool,
    pub name: String,
    pub bounds: Vec<Type>,
    pub default: Option<Type>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedField {
    pub name: String,
    pub type_annotation: Type,
    pub span: Span,
}

/// Source visibility belongs to the struct declaration, independently of its storage layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructField {
    pub visibility: Visibility,
    pub field: NamedField,
}

impl std::ops::Deref for StructField {
    type Target = NamedField;

    fn deref(&self) -> &NamedField {
        &self.field
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub path: Vec<String>,
    pub arguments: Vec<Vec<String>>,
    pub span: Span,
}

impl Attribute {
    /// Returns whether this is a compiler-owned implementation marker.
    ///
    /// The marker is only accepted for trusted language packages and is used
    /// for declarations whose body is supplied by the compiler/runtime rather
    /// than by Rils source code.
    pub fn is_compiler_internal(&self) -> bool {
        self.path == ["compiler_internal"] && self.arguments.is_empty()
    }
}

pub fn has_compiler_internal_attribute(attributes: &[Attribute]) -> bool {
    attributes.iter().any(Attribute::is_compiler_internal)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnumVariant {
    Unit {
        name: String,
        span: Span,
    },
    Tuple {
        name: String,
        fields: Vec<Type>,
        span: Span,
    },
    Record {
        name: String,
        fields: Vec<NamedField>,
        span: Span,
    },
}

impl EnumVariant {
    pub fn name(&self) -> &str {
        match self {
            Self::Unit { name, .. } | Self::Tuple { name, .. } | Self::Record { name, .. } => name,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImplMethod {
    /// Lexical module of a copied source trait default, relative to the program root.
    pub definition_module: Option<Vec<String>>,
    pub visibility: Visibility,
    pub attributes: Vec<Attribute>,
    pub name: String,
    pub name_span: Span,
    pub generic_parameters: Vec<GenericParameter>,
    pub parameters: Vec<Parameter>,
    pub return_type: Option<Type>,
    pub body: Block,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraitMethod {
    pub attributes: Vec<Attribute>,
    pub name: String,
    pub name_span: Span,
    pub generic_parameters: Vec<GenericParameter>,
    pub parameters: Vec<Parameter>,
    pub return_type: Option<Type>,
    pub body: Option<Block>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssociatedType {
    pub name: String,
    pub name_span: Span,
    pub generic_parameters: Vec<GenericParameter>,
    pub value: Option<Type>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseImportKind {
    Single,
    Glob,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UseImport {
    pub path: Vec<String>,
    pub path_spans: Vec<Span>,
    pub alias: Option<String>,
    pub alias_span: Option<Span>,
    pub name_span: Span,
    pub kind: UseImportKind,
    pub span: Span,
}

impl UseImport {
    pub fn binding_name(&self) -> Option<&str> {
        match self.kind {
            UseImportKind::Single => self
                .alias
                .as_deref()
                .or_else(|| self.path.last().map(String::as_str)),
            UseImportKind::Glob => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Private,
    Public,
    Restricted(VisibilityScope),
}

impl Visibility {
    pub const fn is_public(&self) -> bool {
        matches!(self, Self::Public)
    }

    pub fn is_explicit(&self) -> bool {
        !matches!(self, Self::Private)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VisibilityScope {
    SelfModule,
    ParentModule,
    Crate,
    In(Vec<String>),
}

impl std::fmt::Display for Visibility {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Private => Ok(()),
            Self::Public => f.write_str("pub"),
            Self::Restricted(VisibilityScope::SelfModule) => f.write_str("pub(self)"),
            Self::Restricted(VisibilityScope::ParentModule) => f.write_str("pub(super)"),
            Self::Restricted(VisibilityScope::Crate) => f.write_str("pub(crate)"),
            Self::Restricted(VisibilityScope::In(path)) => write!(f, "pub(in {})", path.join("::")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindingKind {
    Local,
    Const(Visibility),
    Static(Visibility),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stmt {
    Module {
        visibility: Visibility,
        name: String,
        name_span: Span,
        statements: Option<Vec<Stmt>>,
        span: Span,
    },
    Use {
        visibility: Visibility,
        imports: Vec<UseImport>,
        span: Span,
    },
    Let {
        kind: BindingKind,
        pattern: Pattern,
        type_annotation: Option<Type>,
        initializer: Expr,
        else_branch: Option<Block>,
        span: Span,
    },
    Function {
        visibility: Visibility,
        attributes: Vec<Attribute>,
        name: String,
        name_span: Span,
        generic_parameters: Vec<GenericParameter>,
        parameters: Vec<Parameter>,
        return_type: Option<Type>,
        body: Block,
        span: Span,
    },
    Struct {
        visibility: Visibility,
        attributes: Vec<Attribute>,
        name: String,
        name_span: Span,
        generic_parameters: Vec<GenericParameter>,
        fields: Vec<StructField>,
        span: Span,
    },
    Enum {
        visibility: Visibility,
        attributes: Vec<Attribute>,
        name: String,
        name_span: Span,
        generic_parameters: Vec<GenericParameter>,
        variants: Vec<EnumVariant>,
        span: Span,
    },
    TypeAlias {
        visibility: Visibility,
        name: String,
        name_span: Span,
        generic_parameters: Vec<GenericParameter>,
        target: Type,
        span: Span,
    },
    Impl {
        generic_parameters: Vec<GenericParameter>,
        trait_name: Option<String>,
        trait_arguments: Vec<Type>,
        target: Type,
        associated_types: Vec<AssociatedType>,
        methods: Vec<ImplMethod>,
        span: Span,
    },
    Trait {
        visibility: Visibility,
        name: String,
        name_span: Span,
        generic_parameters: Vec<GenericParameter>,
        bounds: Vec<Type>,
        associated_types: Vec<AssociatedType>,
        methods: Vec<TraitMethod>,
        span: Span,
    },
    While {
        condition: Expr,
        body: Block,
        span: Span,
    },
    WhileLet {
        pattern: Pattern,
        value: Expr,
        body: Block,
        span: Span,
    },
    Loop {
        body: Block,
        span: Span,
    },
    For {
        pattern: Pattern,
        iterable: Expr,
        body: Block,
        span: Span,
    },
    Return {
        value: Option<Expr>,
        span: Span,
    },
    Break {
        value: Option<Expr>,
        span: Span,
    },
    Continue {
        span: Span,
    },
    Expr {
        expression: Expr,
        terminated: bool,
    },
}

impl Stmt {
    pub fn is_module_item(&self) -> bool {
        matches!(
            self,
            Stmt::Let {
                kind: BindingKind::Const(_) | BindingKind::Static(_),
                ..
            } | Stmt::Module { .. }
                | Stmt::Use { .. }
                | Stmt::Function { .. }
                | Stmt::Struct { .. }
                | Stmt::Enum { .. }
                | Stmt::TypeAlias { .. }
                | Stmt::Impl { .. }
                | Stmt::Trait { .. }
        )
    }

    pub fn span(&self) -> Span {
        match self {
            Self::Module { span, .. }
            | Self::Use { span, .. }
            | Self::Let { span, .. }
            | Self::Function { span, .. }
            | Self::Struct { span, .. }
            | Self::Enum { span, .. }
            | Self::TypeAlias { span, .. }
            | Self::Impl { span, .. }
            | Self::Trait { span, .. }
            | Self::While { span, .. }
            | Self::WhileLet { span, .. }
            | Self::Loop { span, .. }
            | Self::For { span, .. }
            | Self::Return { span, .. }
            | Self::Break { span, .. }
            | Self::Continue { span, .. } => *span,
            Self::Expr { expression, .. } => expression.span(),
        }
    }

    pub fn visibility(&self) -> Option<Visibility> {
        match self {
            Self::Let {
                kind: BindingKind::Const(visibility) | BindingKind::Static(visibility),
                ..
            }
            | Self::Module { visibility, .. }
            | Self::Use { visibility, .. }
            | Self::Function { visibility, .. }
            | Self::Struct { visibility, .. }
            | Self::Enum { visibility, .. }
            | Self::TypeAlias { visibility, .. }
            | Self::Trait { visibility, .. } => Some(visibility.clone()),
            _ => None,
        }
    }

    pub fn set_visibility(&mut self, value: Visibility) -> bool {
        let visibility = match self {
            Self::Let {
                kind: BindingKind::Const(visibility) | BindingKind::Static(visibility),
                ..
            }
            | Self::Module { visibility, .. }
            | Self::Use { visibility, .. }
            | Self::Function { visibility, .. }
            | Self::Struct { visibility, .. }
            | Self::Enum { visibility, .. }
            | Self::TypeAlias { visibility, .. }
            | Self::Trait { visibility, .. } => visibility,
            _ => return false,
        };
        *visibility = value;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Negate,
    Not,
    Dereference,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    BitAnd,
    BitOr,
    BitXor,
    ShiftLeft,
    ShiftRight,
    Equal,
    NotEqual,
    Greater,
    GreaterEqual,
    Less,
    LessEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogicalOp {
    And,
    Or,
}

#[derive(Clone, Debug)]
pub enum Literal {
    Unit,
    Bool(bool),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    I128(i128),
    Isize(isize),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
    Usize(usize),
    F32(f32),
    F64(f64),
    Char(char),
    Integer(i128),
    Float(f64),
    String(String),
}

// Syntax equality preserves the exact floating-point literal, including signed zero.
impl PartialEq for Literal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Unit, Self::Unit) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::I8(a), Self::I8(b)) => a == b,
            (Self::I16(a), Self::I16(b)) => a == b,
            (Self::I32(a), Self::I32(b)) => a == b,
            (Self::I64(a), Self::I64(b)) => a == b,
            (Self::I128(a), Self::I128(b)) => a == b,
            (Self::Isize(a), Self::Isize(b)) => a == b,
            (Self::U8(a), Self::U8(b)) => a == b,
            (Self::U16(a), Self::U16(b)) => a == b,
            (Self::U32(a), Self::U32(b)) => a == b,
            (Self::U64(a), Self::U64(b)) => a == b,
            (Self::U128(a), Self::U128(b)) => a == b,
            (Self::Usize(a), Self::Usize(b)) => a == b,
            (Self::Char(a), Self::Char(b)) => a == b,
            (Self::Integer(a), Self::Integer(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::F32(a), Self::F32(b)) => a.to_bits() == b.to_bits(),
            (Self::F64(a), Self::F64(b)) => a.to_bits() == b.to_bits(),
            (Self::Float(a), Self::Float(b)) => a.to_bits() == b.to_bits(),
            _ => false,
        }
    }
}

impl Eq for Literal {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    Wildcard {
        span: Span,
    },
    Rest {
        span: Span,
    },
    Binding {
        name: String,
        mutable: bool,
        span: Span,
    },
    At {
        name: String,
        name_span: Span,
        mutable: bool,
        pattern: Box<Pattern>,
        span: Span,
    },
    Or {
        patterns: Vec<Pattern>,
        span: Span,
    },
    Literal {
        value: Literal,
        span: Span,
    },
    Tuple {
        elements: Vec<Pattern>,
        span: Span,
    },
    Array {
        elements: Vec<Pattern>,
        span: Span,
    },
    TupleVariant {
        path: Vec<String>,
        fields: Vec<Pattern>,
        span: Span,
    },
    Record {
        path: Vec<String>,
        fields: Vec<(String, Pattern)>,
        field_spans: Vec<Span>,
        has_rest: bool,
        span: Span,
    },
    Path {
        path: Vec<String>,
        span: Span,
    },
}

impl Pattern {
    pub fn span(&self) -> Span {
        match self {
            Self::Wildcard { span }
            | Self::Rest { span }
            | Self::Binding { span, .. }
            | Self::At { span, .. }
            | Self::Or { span, .. }
            | Self::Literal { span, .. }
            | Self::Tuple { span, .. }
            | Self::Array { span, .. }
            | Self::TupleVariant { span, .. }
            | Self::Record { span, .. }
            | Self::Path { span, .. } => *span,
        }
    }

    pub fn simple_binding(&self) -> Option<(&str, Span, bool)> {
        match self {
            Self::Binding {
                name,
                mutable,
                span,
            } => Some((name.as_str(), *span, *mutable)),
            _ => None,
        }
    }

    pub fn for_each_binding(&self, f: &mut impl FnMut(&str, Span, bool)) {
        match self {
            Self::Binding {
                name,
                mutable,
                span,
            } => f(name, *span, *mutable),
            Self::At {
                name,
                name_span,
                mutable,
                pattern,
                ..
            } => {
                f(name, *name_span, *mutable);
                pattern.for_each_binding(f);
            }
            Self::Or { patterns, .. } => {
                for pattern in patterns {
                    pattern.for_each_binding(f);
                }
            }
            Self::Tuple { elements, .. }
            | Self::Array { elements, .. }
            | Self::TupleVariant {
                fields: elements, ..
            } => {
                for element in elements {
                    element.for_each_binding(f);
                }
            }
            Self::Record { fields, .. } => {
                for (_, field) in fields {
                    field.for_each_binding(f);
                }
            }
            Self::Wildcard { .. }
            | Self::Rest { .. }
            | Self::Literal { .. }
            | Self::Path { .. } => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub expression: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordField {
    pub name: String,
    pub name_span: Span,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expr {
    Literal {
        value: Literal,
        span: Span,
    },
    Variable {
        name: String,
        span: Span,
    },
    Path {
        segments: Vec<String>,
        span: Span,
    },
    /// A path with explicit type arguments, such as `Rc::<Node>::new`,
    /// `make::<bool>`, `Owner::method::<U>`, or `Owner::<T>::method::<U>`.
    GenericPath {
        segments: Vec<String>,
        owner_arguments: Vec<Type>,
        arguments: Vec<Type>,
        member_span: Span,
        span: Span,
    },
    QualifiedPath {
        target: Type,
        trait_name: String,
        trait_arguments: Vec<Type>,
        member: String,
        span: Span,
    },
    Member {
        object: Box<Expr>,
        name: String,
        arguments: Vec<Type>,
        span: Span,
    },
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
        span: Span,
    },
    Tuple {
        elements: Vec<Expr>,
        span: Span,
    },
    Array {
        elements: Vec<Expr>,
        repeat: Option<Box<Expr>>,
        span: Span,
    },
    Try {
        operand: Box<Expr>,
        span: Span,
    },
    RecordLiteral {
        path: Vec<String>,
        fields: Vec<RecordField>,
        span: Span,
    },
    Assign {
        target: Box<Expr>,
        value: Box<Expr>,
        span: Span,
    },
    Borrow {
        mutable: bool,
        target: Box<Expr>,
        span: Span,
    },
    Unary {
        operator: UnaryOp,
        operand: Box<Expr>,
        span: Span,
    },
    Cast {
        operand: Box<Expr>,
        target: Type,
        span: Span,
    },
    Binary {
        left: Box<Expr>,
        operator: BinaryOp,
        right: Box<Expr>,
        span: Span,
    },
    Logical {
        left: Box<Expr>,
        operator: LogicalOp,
        right: Box<Expr>,
        span: Span,
    },
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
        span: Span,
    },
    Call {
        callee: Box<Expr>,
        arguments: Vec<Expr>,
        span: Span,
    },
    If {
        condition: Box<Expr>,
        then_branch: Block,
        else_branch: Option<Box<Expr>>,
        span: Span,
    },
    IfLet {
        pattern: Box<Pattern>,
        value: Box<Expr>,
        then_branch: Block,
        else_branch: Option<Box<Expr>>,
        span: Span,
    },
    Match {
        value: Box<Expr>,
        arms: Vec<MatchArm>,
        span: Span,
    },
    Closure {
        is_move: bool,
        parameters: Vec<Parameter>,
        return_type: Option<Type>,
        body: Block,
        span: Span,
    },
    Block(Block),
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Self::Literal { span, .. }
            | Self::Variable { span, .. }
            | Self::Path { span, .. }
            | Self::GenericPath { span, .. }
            | Self::QualifiedPath { span, .. }
            | Self::Member { span, .. }
            | Self::Index { span, .. }
            | Self::Tuple { span, .. }
            | Self::Array { span, .. }
            | Self::Try { span, .. }
            | Self::RecordLiteral { span, .. }
            | Self::Assign { span, .. }
            | Self::Borrow { span, .. }
            | Self::Unary { span, .. }
            | Self::Cast { span, .. }
            | Self::Binary { span, .. }
            | Self::Logical { span, .. }
            | Self::Range { span, .. }
            | Self::Call { span, .. }
            | Self::If { span, .. }
            | Self::IfLet { span, .. }
            | Self::Match { span, .. }
            | Self::Closure { span, .. } => *span,
            Self::Block(block) => block.span,
        }
    }
}
