//! Evaluate module data from syntax without executing user or host code.
use crate::{
    Span, Type,
    analysis::AnalysisDiagnostic,
    ast::{BindingKind, Expr, Literal},
    semantic::DeclarationTypeResolver,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub enum Scalar {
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
    String(String),
}
impl Scalar {
    pub(crate) fn to_literal(&self) -> Literal {
        match self {
            Self::Unit => Literal::Unit,
            Self::Bool(value) => Literal::Bool(*value),
            Self::I8(value) => Literal::I8(*value),
            Self::I16(value) => Literal::I16(*value),
            Self::I32(value) => Literal::I32(*value),
            Self::I64(value) => Literal::I64(*value),
            Self::I128(value) => Literal::I128(*value),
            Self::Isize(value) => Literal::Isize(*value),
            Self::U8(value) => Literal::U8(*value),
            Self::U16(value) => Literal::U16(*value),
            Self::U32(value) => Literal::U32(*value),
            Self::U64(value) => Literal::U64(*value),
            Self::U128(value) => Literal::U128(*value),
            Self::Usize(value) => Literal::Usize(*value),
            Self::Char(value) => Literal::Char(*value),
            Self::String(value) => Literal::String(value.clone()),
            Self::F32(value) => Literal::F32(*value),
            Self::F64(value) => Literal::F64(*value),
        }
    }

    pub fn from_literal(literal: &Literal) -> Option<Self> {
        Some(match literal {
            Literal::Unit => Self::Unit,
            Literal::Bool(v) => Self::Bool(*v),
            Literal::I8(v) => Self::I8(*v),
            Literal::I16(v) => Self::I16(*v),
            Literal::I32(v) => Self::I32(*v),
            Literal::I64(v) => Self::I64(*v),
            Literal::I128(v) => Self::I128(*v),
            Literal::Isize(v) => Self::Isize(*v),
            Literal::U8(v) => Self::U8(*v),
            Literal::U16(v) => Self::U16(*v),
            Literal::U32(v) => Self::U32(*v),
            Literal::U64(v) => Self::U64(*v),
            Literal::U128(v) => Self::U128(*v),
            Literal::Usize(v) => Self::Usize(*v),
            Literal::F32(v) => Self::F32(*v),
            Literal::F64(v) => Self::F64(*v),
            Literal::Char(v) => Self::Char(*v),
            Literal::String(v) => Self::String(v.clone()),
            Literal::Integer(_) | Literal::Float(_) => return None,
        })
    }
    pub fn ty(&self) -> Type {
        match self {
            Self::Unit => Type::Unit,
            Self::Bool(_) => Type::Bool,
            Self::I8(_) => Type::Integer(crate::IntegerType::I8),
            Self::I16(_) => Type::Integer(crate::IntegerType::I16),
            Self::I32(_) => Type::Integer(crate::IntegerType::I32),
            Self::I64(_) => Type::Integer(crate::IntegerType::I64),
            Self::I128(_) => Type::Integer(crate::IntegerType::I128),
            Self::Isize(_) => Type::Integer(crate::IntegerType::Isize),
            Self::U8(_) => Type::Integer(crate::IntegerType::U8),
            Self::U16(_) => Type::Integer(crate::IntegerType::U16),
            Self::U32(_) => Type::Integer(crate::IntegerType::U32),
            Self::U64(_) => Type::Integer(crate::IntegerType::U64),
            Self::U128(_) => Type::Integer(crate::IntegerType::U128),
            Self::Usize(_) => Type::Integer(crate::IntegerType::Usize),
            Self::F32(_) => Type::Float(crate::FloatType::F32),
            Self::F64(_) => Type::F64,
            Self::Char(_) => Type::Char,
            Self::String(_) => Type::str_ref(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DataSlot {
    pub ty: Type,
    pub mutable: bool,
    pub constant: bool,
    pub value: ConstantData,
}

#[derive(Clone, Debug)]
pub enum ConstantData {
    Scalar(Scalar),
    Tuple(Vec<Self>),
    Array(Vec<Self>),
}

impl ConstantData {
    pub fn matches_type(&self, ty: &Type) -> bool {
        match (self, ty) {
            (Self::Scalar(lit), ty) => lit.ty() == *ty,
            (Self::Tuple(fields), Type::Tuple(types)) => {
                fields.len() == types.len()
                    && fields
                        .iter()
                        .zip(types)
                        .all(|(field, ty)| field.matches_type(ty))
            }
            (Self::Array(fields), Type::Array { length, element }) => {
                fields.len() == *length && fields.iter().all(|field| field.matches_type(element))
            }
            _ => false,
        }
    }
    fn size(&self) -> usize {
        1 + match self {
            Self::Scalar(Scalar::String(s)) => s.len(),
            Self::Scalar(_) => 0,
            Self::Tuple(fields) | Self::Array(fields) => fields.iter().map(Self::size).sum(),
        }
    }
}

pub fn supports_type(ty: &Type) -> bool {
    match ty {
        Type::Unit | Type::Bool | Type::Char | Type::Integer(_) | Type::Float(_) => true,
        Type::Reference {
            mutable: false,
            inner,
        } if matches!(inner.as_ref(), Type::Str) => true,
        Type::Tuple(fields) => fields.iter().all(supports_type),
        Type::Array { element, .. } => supports_type(element),
        _ => false,
    }
}

type Folded = Result<ConstantData, AnalysisDiagnostic>;
type Results = BTreeMap<String, (Type, Folded)>;

#[derive(Clone, Debug)]
pub struct DataItem {
    pub owner: Vec<String>,
    pub span: Span,
    pub kind: BindingKind,
    pub mutable: bool,
    pub ty: Type,
    pub value: Folded,
    initializer: Expr,
}

#[derive(Clone, Default, Debug)]
pub(crate) struct DataDeclarations(std::sync::Arc<BTreeMap<String, DataItem>>);

impl DataDeclarations {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub(crate) fn items(&self) -> impl Iterator<Item = (&String, &DataItem)> {
        self.0.iter()
    }
    pub(crate) fn get(&self, path: &str) -> Option<(&str, &DataItem)> {
        self.0
            .get_key_value(path)
            .map(|(path, item)| (path.as_str(), item))
    }
    pub(crate) fn extend(&mut self, other: Self) {
        if !other.is_empty() {
            std::sync::Arc::make_mut(&mut self.0).extend(std::sync::Arc::unwrap_or_clone(other.0));
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn insert(
        &mut self,
        path: String,
        owner: &[String],
        span: Span,
        kind: BindingKind,
        mutable: bool,
        ty: &Type,
        initializer: &Expr,
    ) {
        std::sync::Arc::make_mut(&mut self.0).insert(
            path,
            DataItem {
                owner: owner.to_vec(),
                span,
                kind,
                mutable,
                ty: ty.clone(),
                initializer: initializer.clone(),
                value: Err(AnalysisDiagnostic::error(
                    "unevaluated data declaration",
                    span,
                )),
            },
        );
    }
    pub(crate) fn evaluate(&self, resolver: &DeclarationTypeResolver) -> Results {
        let mut evaluator = Evaluator {
            resolver,
            cache: BTreeMap::new(),
            active: Vec::new(),
        };
        for (path, item) in self.0.iter() {
            let _ = evaluator.item(path, item, item.span);
        }
        evaluator.cache
    }
    pub(crate) fn apply(&mut self, results: Results) {
        if results.is_empty() {
            return;
        }
        let items = std::sync::Arc::make_mut(&mut self.0);
        for (path, (ty, value)) in results {
            let item = items.get_mut(&path).unwrap();
            item.ty = ty;
            item.value = value;
        }
    }
}

struct Evaluator<'a> {
    resolver: &'a DeclarationTypeResolver,
    cache: Results,
    active: Vec<String>,
}

impl Evaluator<'_> {
    fn item(&mut self, path: &str, item: &DataItem, span: Span) -> Result<(), AnalysisDiagnostic> {
        if self.cache.contains_key(path) {
            return Ok(());
        }
        if let Some(start) = self.active.iter().position(|name| name == path) {
            let mut cycle = self.active[start..].to_vec();
            cycle.push(path.into());
            return Err(AnalysisDiagnostic::error(
                format!("constant dependency cycle: {}", cycle.join(" -> ")),
                span,
            ));
        }
        if self.active.len() >= 128 {
            return Err(AnalysisDiagnostic::error(
                "constant dependency nesting limit exceeded",
                span,
            ));
        }
        self.active.push(path.into());
        let ty = self.resolver.resolve(&item.ty, &item.owner);
        let value = if supports_type(&ty) {
            self.expression(&item.initializer, &ty, &item.owner, &mut 1_000_000)
        } else {
            Err(AnalysisDiagnostic::error(
                format!("unsupported constant data type `{ty}`"),
                item.span,
            ))
        };
        self.active.pop();
        self.cache.insert(path.into(), (ty, value));
        Ok(())
    }
    fn expression(
        &mut self,
        expr: &Expr,
        ty: &Type,
        owner: &[String],
        budget: &mut usize,
    ) -> Folded {
        let span = expr.span();
        let error = |message: String| AnalysisDiagnostic::error(message, span);
        let charge = |budget: &mut usize, count: usize| {
            *budget = budget
                .checked_sub(count)
                .ok_or_else(|| error("constant data exceeds the size limit".into()))?;
            Ok::<(), AnalysisDiagnostic>(())
        };
        charge(budget, 1)?;
        let mismatch = || {
            error(format!(
                "constant initializer does not match declared type `{ty}`"
            ))
        };
        match expr {
            Expr::Literal { value, .. } => {
                let value = crate::concretize_numeric_literal(value, Some(ty), span)
                    .map_err(|e| error(e.message))?;
                let scalar = Scalar::from_literal(&value).ok_or_else(mismatch)?;
                if scalar.ty() != *ty {
                    return Err(mismatch());
                }
                if let Scalar::String(s) = &scalar {
                    charge(budget, s.len())?;
                }
                Ok(ConstantData::Scalar(scalar))
            }
            Expr::Tuple { elements, .. } => {
                let Type::Tuple(types) = ty else {
                    return Err(mismatch());
                };
                if elements.len() != types.len() {
                    return Err(mismatch());
                }
                elements
                    .iter()
                    .zip(types)
                    .map(|(expr, ty)| self.expression(expr, ty, owner, budget))
                    .collect::<Result<_, _>>()
                    .map(ConstantData::Tuple)
            }
            Expr::Array {
                elements, repeat, ..
            } => {
                let Type::Array { element, length } = ty else {
                    return Err(mismatch());
                };
                if let Some(count) = repeat {
                    let ConstantData::Scalar(Scalar::Usize(count)) =
                        self.expression(count, &Type::USIZE, owner, budget)?
                    else {
                        return Err(mismatch());
                    };
                    if count != *length || elements.len() != 1 {
                        return Err(mismatch());
                    }
                    let value = self.expression(&elements[0], element, owner, budget)?;
                    charge(budget, value.size().saturating_mul(count.saturating_sub(1)))?;
                    Ok(ConstantData::Array(vec![value; count]))
                } else {
                    if elements.len() != *length {
                        return Err(mismatch());
                    }
                    elements
                        .iter()
                        .map(|expr| self.expression(expr, element, owner, budget))
                        .collect::<Result<_, _>>()
                        .map(ConstantData::Array)
                }
            }
            Expr::Variable { .. } | Expr::Path { .. } => {
                let name = match expr {
                    Expr::Variable { name, .. } => name.clone(),
                    Expr::Path { segments, .. } => segments.join("::"),
                    _ => unreachable!(),
                };
                let (path, item) = self.resolver.data_path(&name, owner).ok_or_else(|| {
                    error(format!(
                        "constant initializer requires a visible const, found `{name}`"
                    ))
                })?;
                if !matches!(item.kind, BindingKind::Const(_)) {
                    return Err(error(format!(
                        "constant initializer cannot read static `{path}`"
                    )));
                }
                self.item(path, item, span)?;
                let (actual, value) = &self.cache[path];
                let value = value.as_ref().map_err(Clone::clone)?;
                if actual != ty {
                    return Err(mismatch());
                }
                charge(budget, value.size())?;
                Ok(value.clone())
            }
            _ => Err(error(
                "constant initializer supports literals, tuples, fixed arrays and const references"
                    .into(),
            )),
        }
    }
}
