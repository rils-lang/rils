//! Stateful native sources; declared methods own the language iterator behavior.
use std::rc::Rc;

use rils_value::{DynamicLayout, DynamicValue, OwnedElements};

use crate::{
    Type, Value,
    value::{
        BorrowedIndexedIteratorValue, NativeChildren,
        record_codec::{NativeRecordCodec, native::NativeChildState},
        storage::PreparedOption,
    },
};

enum Source {
    Owned(OwnedElements),
    Borrowed(BorrowedIndexedIteratorValue),
    // Only execution-owned, reference-free native generators use this path.
    Generated(rils_stdlib::native::bridge::NativeGenerator),
}

/// A fallible storage cursor, independent of the declaration that exposes it.
///
/// Its Rust `Result` carries a storage or conversion failure. A language Result
/// item is an ordinary DynamicValue and is never unwrapped by this protocol.
pub struct NativeCursor {
    source: Source,
    codec: Rc<NativeRecordCodec>,
    output: Rc<PreparedOption>,
    item_type: Type,
}

impl NativeCursor {
    pub fn from_native(
        items: Vec<DynamicValue>,
        item_layout: Rc<DynamicLayout>,
        codec: NativeRecordCodec,
    ) -> Result<Self, String> {
        Self::from_elements(OwnedElements::from_values(item_layout, items)?, codec)
    }

    pub fn from_elements(items: OwnedElements, codec: NativeRecordCodec) -> Result<Self, String> {
        let item_layout = items.item_layout().clone();
        Self::prepare(Source::Owned(items), item_layout, codec)
    }

    pub(crate) fn from_generator(
        items: rils_stdlib::native::bridge::NativeGenerator,
        item_layout: Rc<DynamicLayout>,
        codec: NativeRecordCodec,
    ) -> Result<Self, String> {
        Self::prepare(Source::Generated(items), item_layout, codec)
    }

    fn prepare(
        source: Source,
        item_layout: Rc<DynamicLayout>,
        codec: NativeRecordCodec,
    ) -> Result<Self, String> {
        let item_type = item_layout.rils_type().clone();
        if !item_type.is_concrete_type() {
            return Err("native cursor requires a complete element layout".into());
        }
        let codec = Rc::new(codec);
        let output = Rc::new(PreparedOption::from_shared_layout(
            item_layout,
            codec.clone(),
        )?);
        Ok(Self {
            source,
            codec,
            output,
            item_type,
        })
    }

    pub(crate) fn from_borrowed(source: BorrowedIndexedIteratorValue) -> Self {
        Self {
            codec: source.codec(),
            output: source.output_plan(),
            item_type: source.item_type(),
            source: Source::Borrowed(source),
        }
    }

    pub fn item_type(&self) -> &Type {
        &self.item_type
    }

    pub(crate) fn output_plan(&self) -> Rc<PreparedOption> {
        self.output.clone()
    }
}

impl Iterator for NativeCursor {
    type Item = Result<DynamicValue, String>;

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.source {
            Source::Owned(items) => items.next(),
            Source::Borrowed(items) => items.next_native().transpose(),
            Source::Generated(items) => items.next(),
        }
    }
}

impl NativeChildren<Value> for NativeCursor {
    fn visit_values(&self, visit: &mut dyn FnMut(&Value)) {
        match &self.source {
            Source::Owned(items) => {
                items
                    .any_remaining(|view| {
                        crate::value::runtime_layouts::visit_execution_handles(
                            view.clone(),
                            visit,
                        )?;
                        self.codec.any_native_child(
                            view,
                            &mut |value| {
                                visit(value);
                                false
                            },
                            NativeChildState::None,
                        )?;
                        Ok(false)
                    })
                    .expect("cursor retains valid native storage");
            }
            Source::Borrowed(items) => visit(&Value::from_reference(items.source.clone())),
            Source::Generated(_) => {}
        }
    }

    fn has_active_references(&self) -> bool {
        let Source::Owned(items) = &self.source else {
            return false;
        };
        items.has_active_references()
            || items
                .any_remaining(|view| {
                    self.codec.any_native_child(
                        view,
                        &mut Value::has_active_references,
                        NativeChildState::References,
                    )
                })
                .unwrap_or(true)
    }

    fn is_partially_moved(&self) -> bool {
        let Source::Owned(items) = &self.source else {
            return false;
        };
        items
            .any_remaining(|view| {
                Ok(view.is_partially_moved()?
                    || self.codec.any_native_child(
                        view,
                        &mut Value::is_partially_moved,
                        NativeChildState::Partial,
                    )?)
            })
            .unwrap_or(true)
    }
}
