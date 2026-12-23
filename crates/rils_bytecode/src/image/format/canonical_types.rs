//! Deduplicated, acyclic canonical type table for `.rilsbc` v9.
//!
//! Stores logical types only (no target-dependent sizes, alignments, or offsets).
//! Every child `TypeId` strictly precedes its parent so decoding is guaranteed acyclic.

use super::*;

const MAX_CANONICAL_TYPES: usize = 262_144;
const MAX_CANONICAL_TYPE_NODES: usize = 16_384;

enum EncodedCanonicalType {
    Unit,
    Bool,
    Integer(IntegerType),
    Float(FloatType),
    Char,
    String,
    Str,
    Tuple(Vec<usize>),
    Array {
        element: usize,
        length: usize,
    },
    Slice(usize),
    Reference {
        mutable: bool,
        inner: usize,
    },
    Function {
        parameters: Option<Vec<usize>>,
        return_type: usize,
    },
    Option(usize),
    Result(usize, usize),
    Named {
        name: String,
        arguments: Vec<usize>,
    },
    ConstUsize(usize),
}

#[derive(Default)]
pub(super) struct CanonicalTypeTable {
    entries: Vec<EncodedCanonicalType>,
    ids: HashMap<Type, usize>,
}

impl CanonicalTypeTable {
    pub(super) fn intern(&mut self, value: &Type) -> Result<usize> {
        self.intern_nested(value, 0)
    }

    fn intern_nested(&mut self, value: &Type, depth: usize) -> Result<usize> {
        if depth > MAX_NESTING {
            return Err(BytecodeFormatError::new(
                "canonical type nesting exceeds limit",
            ));
        }
        if let Some(&id) = self.ids.get(value) {
            return Ok(id);
        }
        let next = depth + 1;
        let encoded = match value {
            Type::Unit => EncodedCanonicalType::Unit,
            Type::Bool => EncodedCanonicalType::Bool,
            Type::Integer(kind) => EncodedCanonicalType::Integer(*kind),
            Type::Float(kind) => EncodedCanonicalType::Float(*kind),
            Type::Char => EncodedCanonicalType::Char,
            Type::String => EncodedCanonicalType::String,
            Type::Str => EncodedCanonicalType::Str,
            Type::Tuple(elements) => EncodedCanonicalType::Tuple(
                elements
                    .iter()
                    .map(|element| self.intern_nested(element, next))
                    .collect::<Result<_>>()?,
            ),
            Type::Array { element, length } => EncodedCanonicalType::Array {
                element: self.intern_nested(element, next)?,
                length: *length,
            },
            Type::Slice(element) => EncodedCanonicalType::Slice(self.intern_nested(element, next)?),
            Type::Reference { mutable, inner } => EncodedCanonicalType::Reference {
                mutable: *mutable,
                inner: self.intern_nested(inner, next)?,
            },
            Type::Function {
                parameters,
                return_type,
            } => EncodedCanonicalType::Function {
                parameters: parameters
                    .as_ref()
                    .map(|parameters| {
                        parameters
                            .iter()
                            .map(|parameter| self.intern_nested(parameter, next))
                            .collect::<Result<_>>()
                    })
                    .transpose()?,
                return_type: self.intern_nested(return_type, next)?,
            },
            Type::Option(inner) => EncodedCanonicalType::Option(self.intern_nested(inner, next)?),
            Type::Result(ok, error) => EncodedCanonicalType::Result(
                self.intern_nested(ok, next)?,
                self.intern_nested(error, next)?,
            ),
            Type::Named { name, arguments } => EncodedCanonicalType::Named {
                name: name.clone(),
                arguments: arguments
                    .iter()
                    .map(|argument| self.intern_nested(argument, next))
                    .collect::<Result<_>>()?,
            },
            Type::ConstUsize(length) => EncodedCanonicalType::ConstUsize(*length),
            Type::Unknown
            | Type::Variable(_)
            | Type::BoundVariable { .. }
            | Type::ConstrainedTrait { .. }
            | Type::ArrayParameter { .. }
            | Type::Associated { .. }
            | Type::IntegerVariable(_)
            | Type::FloatVariable(_)
            | Type::IntegerInference(_)
            | Type::FloatInference(_) => {
                return Err(BytecodeFormatError::new(format!(
                    "canonical type table cannot encode non-concrete type `{value}`"
                )));
            }
        };
        let id = self.entries.len();
        ensure_limit(id + 1, MAX_CANONICAL_TYPES, "canonical type table")?;
        self.entries.push(encoded);
        self.ids.insert(value.clone(), id);
        Ok(id)
    }

    pub(super) fn write(&self, writer: &mut Writer) -> Result<()> {
        ensure_limit(
            self.entries.len(),
            MAX_CANONICAL_TYPES,
            "canonical type table",
        )?;
        writer.len(self.entries.len(), "canonical type table")?;
        for entry in &self.entries {
            match entry {
                EncodedCanonicalType::Unit => writer.u8(0),
                EncodedCanonicalType::Bool => writer.u8(1),
                EncodedCanonicalType::Integer(kind) => {
                    writer.u8(2);
                    writer.u8(write_integer_type(*kind));
                }
                EncodedCanonicalType::Float(kind) => {
                    writer.u8(3);
                    writer.u8(write_float_type(*kind));
                }
                EncodedCanonicalType::Char => writer.u8(4),
                EncodedCanonicalType::String => writer.u8(5),
                EncodedCanonicalType::Tuple(elements) => {
                    writer.u8(6);
                    writer.indices(elements)?;
                }
                EncodedCanonicalType::Array { element, length } => {
                    writer.u8(7);
                    writer.index(*element, "canonical array element")?;
                    writer.index(*length, "array length")?;
                }
                EncodedCanonicalType::Slice(element) => {
                    writer.u8(8);
                    writer.index(*element, "canonical slice element")?;
                }
                EncodedCanonicalType::Reference { mutable, inner } => {
                    writer.u8(9);
                    writer.bool(*mutable);
                    writer.index(*inner, "canonical reference inner")?;
                }
                EncodedCanonicalType::Function {
                    parameters,
                    return_type,
                } => {
                    writer.u8(10);
                    writer.bool(parameters.is_some());
                    if let Some(parameters) = parameters {
                        writer.indices(parameters)?;
                    }
                    writer.index(*return_type, "canonical function return type")?;
                }
                EncodedCanonicalType::Option(inner) => {
                    writer.u8(11);
                    writer.index(*inner, "canonical option inner")?;
                }
                EncodedCanonicalType::Result(ok, error) => {
                    writer.u8(12);
                    writer.index(*ok, "canonical result ok")?;
                    writer.index(*error, "canonical result error")?;
                }
                EncodedCanonicalType::Named { name, arguments } => {
                    writer.u8(13);
                    writer.string(name)?;
                    writer.indices(arguments)?;
                }
                EncodedCanonicalType::ConstUsize(length) => {
                    writer.u8(14);
                    writer.index(*length, "const usize")?;
                }
                EncodedCanonicalType::Str => writer.u8(15),
            }
        }
        Ok(())
    }
}

pub(super) fn write_canonical_type_id(
    writer: &mut Writer,
    table: &mut CanonicalTypeTable,
    value: &Type,
    label: &str,
) -> Result<()> {
    let id = table.intern(value)?;
    writer.index(id, label)
}

pub(super) fn write_canonical_type_ids(
    writer: &mut Writer,
    table: &mut CanonicalTypeTable,
    values: &[Type],
    label: &str,
) -> Result<()> {
    writer.len(values.len(), label)?;
    for value in values {
        write_canonical_type_id(writer, table, value, label)?;
    }
    Ok(())
}

pub(super) fn read_canonical_type_id(
    reader: &mut Reader<'_>,
    table: &[Type],
    label: &str,
) -> Result<Type> {
    let id = reader.index()?;
    table.get(id).cloned().ok_or_else(|| {
        BytecodeFormatError::new(format!("{label} references unknown canonical type {id}"))
    })
}

pub(super) fn read_canonical_type_ids(
    reader: &mut Reader<'_>,
    table: &[Type],
    maximum: usize,
    label: &str,
) -> Result<Vec<Type>> {
    reader.collection_limited(
        |reader| read_canonical_type_id(reader, table, label),
        maximum,
        label,
    )
}

pub(super) fn read_canonical_types(reader: &mut Reader<'_>) -> Result<Vec<Type>> {
    let count = reader.len()?;
    ensure_limit(count, MAX_CANONICAL_TYPES, "canonical type table")?;
    if count > reader.remaining() {
        return Err(BytecodeFormatError::new(
            "canonical type count exceeds remaining section bytes",
        ));
    }
    let mut types: Vec<Type> = Vec::with_capacity(count);
    let mut depths: Vec<usize> = Vec::with_capacity(count);
    let mut weights: Vec<usize> = Vec::with_capacity(count);

    let resolve_child = |id: usize,
                         types: &[Type],
                         depths: &[usize],
                         weights: &[usize]|
     -> Result<(Type, usize, usize)> {
        if id >= types.len() {
            return Err(BytecodeFormatError::new(format!(
                "canonical type child {id} must precede its parent"
            )));
        }
        Ok((types[id].clone(), depths[id], weights[id]))
    };

    for _ in 0..count {
        let (ty, depth, weight) = match reader.u8()? {
            0 => (Type::Unit, 1, 1),
            1 => (Type::Bool, 1, 1),
            2 => (Type::Integer(read_integer_type(reader.u8()?)?), 1, 1),
            3 => (Type::Float(read_float_type(reader.u8()?)?), 1, 1),
            4 => (Type::Char, 1, 1),
            5 => (Type::String, 1, 1),
            6 => {
                let ids = reader.indices()?;
                let mut elements = Vec::with_capacity(ids.len());
                let mut max_depth = 0usize;
                let mut total_weight = 1usize;
                for id in ids {
                    let (child, d, w) = resolve_child(id, &types, &depths, &weights)?;
                    max_depth = max_depth.max(d);
                    total_weight = total_weight.saturating_add(w);
                    elements.push(child);
                }
                (Type::Tuple(elements), max_depth + 1, total_weight)
            }
            7 => {
                let id = reader.index()?;
                let length = reader.index()?;
                let (element, d, w) = resolve_child(id, &types, &depths, &weights)?;
                (
                    Type::Array {
                        element: Box::new(element),
                        length,
                    },
                    d + 1,
                    w.saturating_add(1),
                )
            }
            8 => {
                let id = reader.index()?;
                let (element, d, w) = resolve_child(id, &types, &depths, &weights)?;
                (Type::Slice(Box::new(element)), d + 1, w.saturating_add(1))
            }
            9 => {
                let mutable = reader.bool()?;
                let id = reader.index()?;
                let (inner, d, w) = resolve_child(id, &types, &depths, &weights)?;
                (
                    Type::Reference {
                        mutable,
                        inner: Box::new(inner),
                    },
                    d + 1,
                    w.saturating_add(1),
                )
            }
            10 => {
                let mut max_depth = 0usize;
                let mut total_weight = 1usize;
                let parameters = if reader.bool()? {
                    let ids = reader.indices()?;
                    let mut list = Vec::with_capacity(ids.len());
                    for id in ids {
                        let (child, d, w) = resolve_child(id, &types, &depths, &weights)?;
                        max_depth = max_depth.max(d);
                        total_weight = total_weight.saturating_add(w);
                        list.push(child);
                    }
                    Some(list)
                } else {
                    None
                };
                let ret_id = reader.index()?;
                let (return_type, rd, rw) = resolve_child(ret_id, &types, &depths, &weights)?;
                max_depth = max_depth.max(rd);
                total_weight = total_weight.saturating_add(rw);
                (
                    Type::Function {
                        parameters,
                        return_type: Box::new(return_type),
                    },
                    max_depth + 1,
                    total_weight,
                )
            }
            11 => {
                let id = reader.index()?;
                let (inner, d, w) = resolve_child(id, &types, &depths, &weights)?;
                (Type::Option(Box::new(inner)), d + 1, w.saturating_add(1))
            }
            12 => {
                let ok_id = reader.index()?;
                let err_id = reader.index()?;
                let (ok, od, ow) = resolve_child(ok_id, &types, &depths, &weights)?;
                let (err, ed, ew) = resolve_child(err_id, &types, &depths, &weights)?;
                (
                    Type::Result(Box::new(ok), Box::new(err)),
                    od.max(ed) + 1,
                    ow.saturating_add(ew).saturating_add(1),
                )
            }
            13 => {
                let name = reader.string()?;
                let ids = reader.indices()?;
                let mut arguments = Vec::with_capacity(ids.len());
                let mut max_depth = 0usize;
                let mut total_weight = 1usize;
                for id in ids {
                    let (child, d, w) = resolve_child(id, &types, &depths, &weights)?;
                    max_depth = max_depth.max(d);
                    total_weight = total_weight.saturating_add(w);
                    arguments.push(child);
                }
                (Type::Named { name, arguments }, max_depth + 1, total_weight)
            }
            14 => (Type::ConstUsize(reader.index()?), 1, 1),
            15 => (Type::Str, 1, 1),
            tag => {
                return Err(BytecodeFormatError::new(format!(
                    "invalid canonical type tag {tag}"
                )));
            }
        };
        if depth > MAX_NESTING {
            return Err(BytecodeFormatError::new(
                "canonical type nesting exceeds limit",
            ));
        }
        if weight > MAX_CANONICAL_TYPE_NODES {
            return Err(BytecodeFormatError::new(
                "canonical type expanded size exceeds limit",
            ));
        }
        types.push(ty);
        depths.push(depth);
        weights.push(weight);
    }
    Ok(types)
}
