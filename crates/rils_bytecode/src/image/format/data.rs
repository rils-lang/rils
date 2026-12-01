//! Module data contains typed literal trees; decoding never runs an initializer.
use super::*;
use rils_frontend::constant_data::{ConstantData, DataSlot};

pub(super) fn write_slot(w: &mut Writer, item: &DataSlot) -> Result<()> {
    w.bool(item.mutable);
    w.bool(item.constant);
    write_type(w, &item.ty, 0)?;
    write_value(w, &item.value)
}
fn write_value(w: &mut Writer, value: &ConstantData) -> Result<()> {
    match value {
        ConstantData::Scalar(s) => {
            w.u8(0);
            write_literal(w, s)
        }
        ConstantData::Tuple(fields) => {
            w.u8(1);
            w.collection(fields, write_value)
        }
        ConstantData::Array(fields) => {
            w.u8(2);
            w.collection(fields, write_value)
        }
    }
}
pub(super) fn read_slot(r: &mut Reader<'_>) -> Result<DataSlot> {
    Ok(DataSlot {
        mutable: r.bool()?,
        constant: r.bool()?,
        ty: read_type(r)?,
        value: read_value(r)?,
    })
}
fn read_value(r: &mut Reader<'_>) -> Result<ConstantData> {
    r.nested(|r| {
        Ok(match r.u8()? {
            0 => ConstantData::Scalar(read_literal(r)?),
            1 => ConstantData::Tuple(r.collection(read_value)?),
            2 => ConstantData::Array(r.collection(read_value)?),
            _ => return Err(BytecodeFormatError::new("invalid constant data tag")),
        })
    })
}
