use super::*;

pub(super) fn write_place(writer: &mut Writer, place: &BytecodePlace) -> Result<()> {
    writer.index(place.local, "place local")?;
    writer.len(place.projections.len(), "place projections")?;
    for projection in &place.projections {
        match projection {
            BytecodeProjection::Field(name) => {
                writer.u8(0);
                writer.string(name)?;
            }
            BytecodeProjection::Index(register) => {
                writer.u8(1);
                writer.index(*register, "index register")?;
            }
            BytecodeProjection::RecordField { type_id, index } => {
                writer.u8(2);
                writer.index(*type_id, "record type")?;
                writer.index(*index, "record field")?;
            }
            BytecodeProjection::TupleField(index) => {
                writer.u8(3);
                writer.index(*index, "tuple field")?;
            }
            BytecodeProjection::Deref => {
                writer.u8(4);
            }
        }
    }
    Ok(())
}

pub(super) fn read_place(reader: &mut Reader<'_>) -> Result<BytecodePlace> {
    let local = reader.index()?;
    let count = reader.len()?;
    let mut projections = Vec::with_capacity(count);
    for _ in 0..count {
        projections.push(match reader.u8()? {
            0 => BytecodeProjection::Field(reader.string()?),
            1 => BytecodeProjection::Index(reader.index()?),
            2 => BytecodeProjection::RecordField {
                type_id: reader.index()?,
                index: reader.index()?,
            },
            3 => BytecodeProjection::TupleField(reader.index()?),
            4 => BytecodeProjection::Deref,
            value => {
                return Err(BytecodeFormatError::new(format!(
                    "invalid projection tag {value}"
                )));
            }
        });
    }
    Ok(BytecodePlace { local, projections })
}

pub(super) fn write_unary(value: UnaryOp) -> u8 {
    match value {
        UnaryOp::Negate => 0,
        UnaryOp::Not => 1,
        UnaryOp::Dereference => 2,
    }
}

pub(super) fn read_unary(value: u8) -> Result<UnaryOp> {
    match value {
        0 => Ok(UnaryOp::Negate),
        1 => Ok(UnaryOp::Not),
        2 => Ok(UnaryOp::Dereference),
        _ => Err(BytecodeFormatError::new(format!(
            "invalid unary operator {value}"
        ))),
    }
}

pub(super) fn write_binary(value: BinaryOp) -> u8 {
    match value {
        BinaryOp::Add => 0,
        BinaryOp::Subtract => 1,
        BinaryOp::Multiply => 2,
        BinaryOp::Divide => 3,
        BinaryOp::Remainder => 4,
        BinaryOp::Equal => 5,
        BinaryOp::NotEqual => 6,
        BinaryOp::Greater => 7,
        BinaryOp::GreaterEqual => 8,
        BinaryOp::Less => 9,
        BinaryOp::LessEqual => 10,
        BinaryOp::BitAnd => 11,
        BinaryOp::BitOr => 12,
        BinaryOp::BitXor => 13,
        BinaryOp::ShiftLeft => 14,
        BinaryOp::ShiftRight => 15,
    }
}

pub(super) fn read_binary(value: u8) -> Result<BinaryOp> {
    match value {
        0 => Ok(BinaryOp::Add),
        1 => Ok(BinaryOp::Subtract),
        2 => Ok(BinaryOp::Multiply),
        3 => Ok(BinaryOp::Divide),
        4 => Ok(BinaryOp::Remainder),
        5 => Ok(BinaryOp::Equal),
        6 => Ok(BinaryOp::NotEqual),
        7 => Ok(BinaryOp::Greater),
        8 => Ok(BinaryOp::GreaterEqual),
        9 => Ok(BinaryOp::Less),
        10 => Ok(BinaryOp::LessEqual),
        11 => Ok(BinaryOp::BitAnd),
        12 => Ok(BinaryOp::BitOr),
        13 => Ok(BinaryOp::BitXor),
        14 => Ok(BinaryOp::ShiftLeft),
        15 => Ok(BinaryOp::ShiftRight),
        _ => Err(BytecodeFormatError::new(format!(
            "invalid binary operator {value}"
        ))),
    }
}

fn write_numeric_unary_kind(writer: &mut Writer, kind: MirNumericUnaryKind) {
    match kind {
        MirNumericUnaryKind::Bool => writer.u8(0),
        MirNumericUnaryKind::Integer(integer) => {
            writer.u8(1);
            writer.u8(write_integer_type(integer));
        }
        MirNumericUnaryKind::Float(float) => {
            writer.u8(2);
            writer.u8(write_float_type(float));
        }
    }
}

fn read_numeric_unary_kind(reader: &mut Reader<'_>) -> Result<MirNumericUnaryKind> {
    match reader.u8()? {
        0 => Ok(MirNumericUnaryKind::Bool),
        1 => Ok(MirNumericUnaryKind::Integer(read_integer_type(
            reader.u8()?,
        )?)),
        2 => Ok(MirNumericUnaryKind::Float(read_float_type(reader.u8()?)?)),
        value => Err(BytecodeFormatError::new(format!(
            "invalid numeric unary kind {value}"
        ))),
    }
}

fn write_field_access(access: MirFieldAccess) -> u8 {
    match access {
        MirFieldAccess::Move => 0,
        MirFieldAccess::BorrowShared => 1,
        MirFieldAccess::BorrowMut => 2,
    }
}

fn read_field_access(value: u8) -> Result<MirFieldAccess> {
    match value {
        0 => Ok(MirFieldAccess::Move),
        1 => Ok(MirFieldAccess::BorrowShared),
        2 => Ok(MirFieldAccess::BorrowMut),
        _ => Err(BytecodeFormatError::new(format!(
            "invalid field access mode {value}"
        ))),
    }
}

pub(super) fn write_instruction(
    writer: &mut Writer,
    canonical: &mut CanonicalTypeTable,
    value: &SpannedInstruction,
) -> Result<()> {
    if !writer.stripped() {
        writer.span(value.span)?;
    }
    let i = &value.instruction;
    match i {
        Instruction::LoadConstant {
            destination,
            constant,
        } => {
            writer.u8(0);
            writer.index(*destination, "destination")?;
            writer.index(*constant, "constant")?;
        }
        Instruction::LoadFunction {
            destination,
            function,
        } => {
            writer.u8(1);
            writer.index(*destination, "destination")?;
            writer.index(*function, "function")?;
        }
        Instruction::BindMethod {
            destination,
            function,
            receiver,
        } => {
            writer.u8(2);
            writer.index(*destination, "destination")?;
            writer.index(*function, "function")?;
            writer.index(*receiver, "receiver")?;
        }
        Instruction::BorrowTemporary {
            destination,
            source,
            mutable,
        } => {
            writer.u8(3);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            writer.bool(*mutable);
        }
        Instruction::Reborrow {
            destination,
            source,
            mutable,
        } => {
            writer.u8(4);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            writer.bool(*mutable);
        }
        Instruction::CoerceStr {
            destination,
            source,
        } => {
            writer.u8(59);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
        }
        Instruction::CoerceSlice {
            destination,
            source,
            mutable,
        } => {
            writer.u8(60);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            writer.bool(*mutable);
        }
        Instruction::CreateClosure {
            destination,
            function,
            captures,
        } => {
            writer.u8(5);
            writer.index(*destination, "destination")?;
            writer.index(*function, "function")?;
            writer.indices(captures)?;
        }
        Instruction::TakeLocal { destination, local } => {
            writer.u8(6);
            writer.index(*destination, "destination")?;
            writer.index(*local, "local")?;
        }
        Instruction::TakePlace { destination, place } => {
            writer.u8(7);
            writer.index(*destination, "destination")?;
            write_place(writer, place)?;
        }
        Instruction::StoreLocal { local, source } => {
            writer.u8(8);
            writer.index(*local, "local")?;
            writer.index(*source, "source")?;
        }
        Instruction::BindModuleLocal { local, slot } => {
            writer.u8(50);
            writer.index(*local, "local")?;
            writer.index(*slot, "module slot")?;
        }
        Instruction::InitLocal {
            local,
            source,
            module_slot,
        } => {
            if let Some(slot) = module_slot {
                writer.u8(49);
                writer.index(*slot, "module slot")?;
            } else {
                writer.u8(9);
            }
            writer.index(*local, "local")?;
            writer.index(*source, "source")?;
        }
        Instruction::DropLocal { local } => {
            writer.u8(10);
            writer.index(*local, "local")?;
        }
        Instruction::DropRegister { register } => {
            writer.u8(53);
            writer.index(*register, "register")?;
        }
        Instruction::BorrowLocal {
            destination,
            local,
            mutable,
        } => {
            writer.u8(11);
            writer.index(*destination, "destination")?;
            writer.index(*local, "local")?;
            writer.bool(*mutable);
        }
        Instruction::BorrowPlace {
            destination,
            place,
            mutable,
        } => {
            writer.u8(12);
            writer.index(*destination, "destination")?;
            write_place(writer, place)?;
            writer.bool(*mutable);
        }
        Instruction::Dereference {
            destination,
            source,
        } => {
            writer.u8(13);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
        }
        Instruction::FollowReference {
            destination,
            source,
        } => {
            writer.u8(48);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
        }
        Instruction::StoreDereference { reference, source } => {
            writer.u8(14);
            writer.index(*reference, "reference")?;
            writer.index(*source, "source")?;
        }
        Instruction::StorePlace { place, source } => {
            writer.u8(15);
            write_place(writer, place)?;
            writer.index(*source, "source")?;
        }
        Instruction::IntoIterator {
            destination,
            source,
        } => {
            writer.u8(16);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
        }
        Instruction::Unary {
            destination,
            operator,
            operand,
        } => {
            writer.u8(18);
            writer.index(*destination, "destination")?;
            writer.u8(write_unary(*operator));
            writer.index(*operand, "operand")?;
        }
        Instruction::NumericUnary {
            destination,
            operator,
            operand,
            kind,
        } => {
            writer.u8(54);
            writer.index(*destination, "destination")?;
            writer.u8(write_unary(*operator));
            writer.index(*operand, "operand")?;
            write_numeric_unary_kind(writer, *kind);
        }
        Instruction::Cast {
            destination,
            source,
            from,
            target,
        } => {
            writer.u8(42);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            writer.u8(write_integer_type(*from));
            writer.u8(write_integer_type(*target));
        }
        Instruction::Binary {
            destination,
            left,
            operator,
            right,
        } => {
            writer.u8(19);
            writer.index(*destination, "destination")?;
            writer.index(*left, "left")?;
            writer.u8(write_binary(*operator));
            writer.index(*right, "right")?;
        }
        Instruction::IntegerBinary {
            destination,
            left,
            operator,
            right,
            integer,
        } => {
            writer.u8(44);
            writer.index(*destination, "destination")?;
            writer.index(*left, "left")?;
            writer.u8(write_binary(*operator));
            writer.index(*right, "right")?;
            writer.u8(write_integer_type(*integer));
        }
        Instruction::FloatBinary {
            destination,
            left,
            operator,
            right,
            float,
        } => {
            writer.u8(55);
            writer.index(*destination, "destination")?;
            writer.index(*left, "left")?;
            writer.u8(write_binary(*operator));
            writer.index(*right, "right")?;
            writer.u8(write_float_type(*float));
        }
        Instruction::Call {
            destination,
            function,
            arguments,
        } => {
            writer.u8(20);
            writer.index(*destination, "destination")?;
            writer.index(*function, "function")?;
            writer.indices(arguments)?;
        }
        Instruction::CallValue {
            destination,
            callee,
            arguments,
        } => {
            writer.u8(21);
            writer.index(*destination, "destination")?;
            writer.index(*callee, "callee")?;
            writer.indices(arguments)?;
        }
        Instruction::CallImport {
            destination,
            import,
            arguments,
        } => {
            writer.u8(22);
            writer.index(*destination, "destination")?;
            writer.index(*import, "import")?;
            writer.indices(arguments)?;
        }
        Instruction::CallNative {
            destination,
            import,
            arguments,
        } => {
            writer.u8(46);
            writer.index(*destination, "destination")?;
            writer.index(*import, "native import")?;
            writer.indices(arguments)?;
        }
        Instruction::Construct {
            destination,
            type_id,
            arguments,
            variant,
            fields,
        } => {
            writer.u8(51);
            writer.index(*destination, "destination")?;
            writer.index(*type_id, "type")?;
            write_canonical_type_ids(writer, canonical, arguments, "constructor type arguments")?;
            writer.option_index(*variant, "variant")?;
            writer.indices(fields)?;
        }
        Instruction::BuildTuple {
            expected,
            destination,
            elements,
        } => {
            writer.u8(26);
            write_canonical_type_id(writer, canonical, expected, "tuple expected type")?;
            writer.index(*destination, "destination")?;
            writer.indices(elements)?;
        }
        Instruction::BuildArray {
            expected,
            destination,
            elements,
        } => {
            writer.u8(27);
            write_canonical_type_id(writer, canonical, expected, "array expected type")?;
            writer.index(*destination, "destination")?;
            writer.indices(elements)?;
        }
        Instruction::BuildRepeatArray {
            expected,
            destination,
            value,
            count,
        } => {
            writer.u8(28);
            write_canonical_type_id(writer, canonical, expected, "repeat array expected type")?;
            writer.index(*destination, "destination")?;
            writer.index(*value, "value")?;
            writer.index(*count, "repeat count")?;
        }
        Instruction::BuildRange {
            destination,
            start,
            end,
        } => {
            writer.u8(29);
            writer.index(*destination, "destination")?;
            writer.index(*start, "start")?;
            writer.index(*end, "end")?;
        }
        Instruction::BuildOptionNone {
            destination,
            item_type,
        } => {
            writer.u8(30);
            writer.index(*destination, "destination")?;
            write_canonical_type_id(writer, canonical, item_type, "option none item type")?;
        }
        Instruction::BuildOptionSome {
            destination,
            source,
            item_type,
        } => {
            writer.u8(31);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            write_canonical_type_id(writer, canonical, item_type, "option some item type")?;
        }
        Instruction::BuildResultOk {
            destination,
            source,
            result_type,
        } => {
            writer.u8(32);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            write_canonical_type_id(writer, canonical, result_type, "result ok type")?;
        }
        Instruction::BuildResultErr {
            destination,
            source,
            result_type,
        } => {
            writer.u8(33);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            write_canonical_type_id(writer, canonical, result_type, "result err type")?;
        }
        Instruction::TryResult {
            destination,
            source,
        } => {
            writer.u8(34);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
        }
        Instruction::ReadTag {
            destination,
            source,
            type_id,
        } => {
            writer.u8(56);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            writer.index(*type_id, "tag type")?;
        }
        Instruction::ProjectField {
            destination,
            source,
            type_id,
            variant,
            field,
            access,
        } => {
            writer.u8(57);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            writer.index(*type_id, "projected type")?;
            writer.option_index(*variant, "projected variant")?;
            writer.index(*field, "projected field")?;
            writer.u8(write_field_access(*access));
        }
        Instruction::ProjectElement {
            destination,
            source,
            index,
            access,
        } => {
            writer.u8(61);
            writer.index(*destination, "destination")?;
            writer.index(*source, "source")?;
            writer.index(*index, "projected element")?;
            writer.u8(write_field_access(*access));
        }
        Instruction::Jump { target } => {
            writer.u8(37);
            writer.index(*target, "jump target")?;
        }
        Instruction::Branch {
            condition,
            then_target,
            else_target,
        } => {
            writer.u8(38);
            writer.index(*condition, "condition")?;
            writer.index(*then_target, "then target")?;
            writer.index(*else_target, "else target")?;
        }
        Instruction::SwitchTag {
            tag,
            targets,
            default,
        } => {
            writer.u8(58);
            writer.index(*tag, "switch tag")?;
            writer.len(targets.len(), "switch targets")?;
            for &(discriminant, target) in targets {
                writer.u32(discriminant);
                writer.index(target, "switch target")?;
            }
            writer.index(*default, "switch default")?;
        }
        Instruction::IteratorNext {
            iterator,
            destination,
            some_target,
            none_target,
        } => {
            writer.u8(39);
            writer.index(*iterator, "iterator")?;
            writer.index(*destination, "destination")?;
            writer.index(*some_target, "some target")?;
            writer.index(*none_target, "none target")?;
        }
        Instruction::Return { source } => {
            writer.u8(40);
            writer.index(*source, "source")?;
        }
        Instruction::MatchFail => writer.u8(41),
    }
    Ok(())
}

pub(super) fn read_instruction(
    reader: &mut Reader<'_>,
    canonical: &[Type],
) -> Result<SpannedInstruction> {
    let span = if reader.stripped {
        Span::default()
    } else {
        reader.span()?
    };
    let instruction = match reader.u8()? {
        0 => Instruction::LoadConstant {
            destination: reader.index()?,
            constant: reader.index()?,
        },
        1 => Instruction::LoadFunction {
            destination: reader.index()?,
            function: reader.index()?,
        },
        2 => Instruction::BindMethod {
            destination: reader.index()?,
            function: reader.index()?,
            receiver: reader.index()?,
        },
        3 => Instruction::BorrowTemporary {
            destination: reader.index()?,
            source: reader.index()?,
            mutable: reader.bool()?,
        },
        4 => Instruction::Reborrow {
            destination: reader.index()?,
            source: reader.index()?,
            mutable: reader.bool()?,
        },
        5 => Instruction::CreateClosure {
            destination: reader.index()?,
            function: reader.index()?,
            captures: reader.indices()?,
        },
        6 => Instruction::TakeLocal {
            destination: reader.index()?,
            local: reader.index()?,
        },
        7 => Instruction::TakePlace {
            destination: reader.index()?,
            place: read_place(reader)?,
        },
        8 => Instruction::StoreLocal {
            local: reader.index()?,
            source: reader.index()?,
        },
        50 => Instruction::BindModuleLocal {
            local: reader.index()?,
            slot: reader.index()?,
        },
        tag @ (9 | 49) => Instruction::InitLocal {
            module_slot: if tag == 49 {
                Some(reader.index()?)
            } else {
                None
            },
            local: reader.index()?,
            source: reader.index()?,
        },
        10 => Instruction::DropLocal {
            local: reader.index()?,
        },
        53 => Instruction::DropRegister {
            register: reader.index()?,
        },
        11 => Instruction::BorrowLocal {
            destination: reader.index()?,
            local: reader.index()?,
            mutable: reader.bool()?,
        },
        12 => Instruction::BorrowPlace {
            destination: reader.index()?,
            place: read_place(reader)?,
            mutable: reader.bool()?,
        },
        13 => Instruction::Dereference {
            destination: reader.index()?,
            source: reader.index()?,
        },
        14 => Instruction::StoreDereference {
            reference: reader.index()?,
            source: reader.index()?,
        },
        15 => Instruction::StorePlace {
            place: read_place(reader)?,
            source: reader.index()?,
        },
        16 => Instruction::IntoIterator {
            destination: reader.index()?,
            source: reader.index()?,
        },
        18 => Instruction::Unary {
            destination: reader.index()?,
            operator: read_unary(reader.u8()?)?,
            operand: reader.index()?,
        },
        54 => Instruction::NumericUnary {
            destination: reader.index()?,
            operator: read_unary(reader.u8()?)?,
            operand: reader.index()?,
            kind: read_numeric_unary_kind(reader)?,
        },
        19 => Instruction::Binary {
            destination: reader.index()?,
            left: reader.index()?,
            operator: read_binary(reader.u8()?)?,
            right: reader.index()?,
        },
        20 => Instruction::Call {
            destination: reader.index()?,
            function: reader.index()?,
            arguments: reader.indices()?,
        },
        21 => Instruction::CallValue {
            destination: reader.index()?,
            callee: reader.index()?,
            arguments: reader.indices()?,
        },
        22 => Instruction::CallImport {
            destination: reader.index()?,
            import: reader.index()?,
            arguments: reader.indices()?,
        },
        51 => Instruction::Construct {
            destination: reader.index()?,
            type_id: reader.index()?,
            arguments: read_canonical_type_ids(
                reader,
                canonical,
                MAX_COLLECTION_ITEMS,
                "constructor type arguments",
            )?,
            variant: reader.option_index()?,
            fields: reader.indices()?,
        },
        26 => Instruction::BuildTuple {
            expected: read_canonical_type_id(reader, canonical, "tuple expected type")?,
            destination: reader.index()?,
            elements: reader.indices()?,
        },
        27 => Instruction::BuildArray {
            expected: read_canonical_type_id(reader, canonical, "array expected type")?,
            destination: reader.index()?,
            elements: reader.indices()?,
        },
        28 => Instruction::BuildRepeatArray {
            expected: read_canonical_type_id(reader, canonical, "repeat array expected type")?,
            destination: reader.index()?,
            value: reader.index()?,
            count: reader.index()?,
        },
        29 => Instruction::BuildRange {
            destination: reader.index()?,
            start: reader.index()?,
            end: reader.index()?,
        },
        30 => Instruction::BuildOptionNone {
            destination: reader.index()?,
            item_type: read_canonical_type_id(reader, canonical, "option none item type")?,
        },
        31 => Instruction::BuildOptionSome {
            destination: reader.index()?,
            source: reader.index()?,
            item_type: read_canonical_type_id(reader, canonical, "option some item type")?,
        },
        32 => Instruction::BuildResultOk {
            destination: reader.index()?,
            source: reader.index()?,
            result_type: read_canonical_type_id(reader, canonical, "result ok type")?,
        },
        33 => Instruction::BuildResultErr {
            destination: reader.index()?,
            source: reader.index()?,
            result_type: read_canonical_type_id(reader, canonical, "result err type")?,
        },
        34 => Instruction::TryResult {
            destination: reader.index()?,
            source: reader.index()?,
        },
        56 => Instruction::ReadTag {
            destination: reader.index()?,
            source: reader.index()?,
            type_id: reader.index()?,
        },
        57 => Instruction::ProjectField {
            destination: reader.index()?,
            source: reader.index()?,
            type_id: reader.index()?,
            variant: reader.option_index()?,
            field: reader.index()?,
            access: read_field_access(reader.u8()?)?,
        },
        61 => Instruction::ProjectElement {
            destination: reader.index()?,
            source: reader.index()?,
            index: reader.index()?,
            access: read_field_access(reader.u8()?)?,
        },
        37 => Instruction::Jump {
            target: reader.index()?,
        },
        38 => Instruction::Branch {
            condition: reader.index()?,
            then_target: reader.index()?,
            else_target: reader.index()?,
        },
        58 => {
            let tag = reader.index()?;
            let targets = reader.collection(|reader| Ok((reader.u32()?, reader.index()?)))?;
            let default = reader.index()?;
            Instruction::SwitchTag {
                tag,
                targets,
                default,
            }
        }
        39 => Instruction::IteratorNext {
            iterator: reader.index()?,
            destination: reader.index()?,
            some_target: reader.index()?,
            none_target: reader.index()?,
        },
        40 => Instruction::Return {
            source: reader.index()?,
        },
        41 => Instruction::MatchFail,
        42 => Instruction::Cast {
            destination: reader.index()?,
            source: reader.index()?,
            from: read_integer_type(reader.u8()?)?,
            target: read_integer_type(reader.u8()?)?,
        },
        44 => Instruction::IntegerBinary {
            destination: reader.index()?,
            left: reader.index()?,
            operator: read_binary(reader.u8()?)?,
            right: reader.index()?,
            integer: read_integer_type(reader.u8()?)?,
        },
        55 => Instruction::FloatBinary {
            destination: reader.index()?,
            left: reader.index()?,
            operator: read_binary(reader.u8()?)?,
            right: reader.index()?,
            float: read_float_type(reader.u8()?)?,
        },
        46 => Instruction::CallNative {
            destination: reader.index()?,
            import: reader.index()?,
            arguments: reader.indices()?,
        },
        48 => Instruction::FollowReference {
            destination: reader.index()?,
            source: reader.index()?,
        },
        59 => Instruction::CoerceStr {
            destination: reader.index()?,
            source: reader.index()?,
        },
        60 => Instruction::CoerceSlice {
            destination: reader.index()?,
            source: reader.index()?,
            mutable: reader.bool()?,
        },
        value => {
            return Err(BytecodeFormatError::new(format!(
                "invalid instruction opcode {value}"
            )));
        }
    };
    Ok(SpannedInstruction { instruction, span })
}
