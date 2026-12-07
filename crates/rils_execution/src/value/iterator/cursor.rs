//! Stateful native sources; declared methods own the language iterator behavior.
use std::rc::Rc;

use rils_value::{DynamicLayout, DynamicValue, OwnedElements};

use crate::{
    Type, Value,
    runtime_builtins::{NativeCallError, NativeCallbacks, NativeOwnedContext},
    value::{
        BorrowedIndexedIteratorValue, NativeChildren,
        record_codec::{NativeRecordCodec, native::NativeChildState},
        storage::PreparedOption,
    },
};

use super::LazyAdapter;

enum Source {
    Owned(OwnedElements),
    Borrowed(BorrowedIndexedIteratorValue),
    // Only execution-owned, reference-free native generators use this path.
    Generated(rils_stdlib::native::bridge::NativeGenerator),
    Lazy(Box<LazyAdapter>),
}

/// A fallible storage cursor, independent of the declaration that exposes it.
///
/// Its Rust `Result` carries a storage or conversion failure. A language Result
/// item is an ordinary DynamicValue and is never unwrapped by this protocol.
pub struct NativeCursor {
    source: Source,
    output: Rc<PreparedOption>,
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
        let output = Self::prepare_output(items.item_layout().clone(), codec)?;
        Ok(Self {
            source: Source::Owned(items),
            output: Rc::new(output),
        })
    }

    pub(crate) fn from_generator(
        items: rils_stdlib::native::bridge::NativeGenerator,
        output: &PreparedOption,
    ) -> Self {
        Self {
            source: Source::Generated(items),
            output: Rc::new(output.for_new_owner()),
        }
    }

    pub(crate) fn prepare_output(
        item_layout: Rc<DynamicLayout>,
        codec: NativeRecordCodec,
    ) -> Result<PreparedOption, String> {
        if !item_layout.rils_type().is_concrete_type() {
            return Err("native cursor requires a complete element layout".into());
        }
        PreparedOption::from_layout(item_layout, codec)
    }

    pub(crate) fn from_borrowed(source: BorrowedIndexedIteratorValue) -> Self {
        Self {
            output: source.output_plan(),
            source: Source::Borrowed(source),
        }
    }

    pub(crate) fn from_lazy(adapter: LazyAdapter, output: PreparedOption) -> Self {
        Self {
            source: Source::Lazy(Box::new(adapter)),
            output: Rc::new(output),
        }
    }

    /// Constructs a lazy `NativeCursor` using declaration metadata from `context`.
    pub fn from_lazy_with_context(
        adapter: LazyAdapter,
        item_ty: &Type,
        context: &NativeOwnedContext,
    ) -> Result<Self, String> {
        let option_ty = Type::Option(Box::new(item_ty.clone()));
        let output = PreparedOption::new(&context.storage(), &option_ty, None)?;
        Ok(Self::from_lazy(adapter, output))
    }

    pub fn is_lazy(&self) -> bool {
        matches!(self.source, Source::Lazy(_))
    }

    pub fn item_type(&self) -> &Type {
        self.output.item_type()
    }

    pub(crate) fn output_plan(&self) -> Rc<PreparedOption> {
        self.output.clone()
    }

    /// Advances the cursor and returns the next item as a `Value`, supporting re-entrant lazy adapters.
    pub fn next_value_with_callbacks<E>(
        &mut self,
        declarations: &NativeOwnedContext,
        callbacks: &mut impl NativeCallbacks<E>,
    ) -> Result<Option<Value>, NativeCallError<E>> {
        match &mut self.source {
            Source::Owned(items) => match items.next() {
                Some(Ok(dv)) => self
                    .output
                    .codec()
                    .from_native(dv)
                    .map(Some)
                    .map_err(NativeCallError::Bridge),
                Some(Err(err)) => Err(NativeCallError::Bridge(err)),
                None => Ok(None),
            },
            Source::Borrowed(items) => {
                match items.next_native().map_err(NativeCallError::Bridge)? {
                    Some(dv) => self
                        .output
                        .codec()
                        .from_native(dv)
                        .map(Some)
                        .map_err(NativeCallError::Bridge),
                    None => Ok(None),
                }
            }
            Source::Generated(items) => match items.next() {
                Some(Ok(dv)) => self
                    .output
                    .codec()
                    .from_native(dv)
                    .map(Some)
                    .map_err(NativeCallError::Bridge),
                Some(Err(err)) => Err(NativeCallError::Bridge(err)),
                None => Ok(None),
            },
            Source::Lazy(adapter) => {
                let item_type = self.output.item_type().clone();
                adapter.next_value(&item_type, declarations, callbacks)
            }
        }
    }

    /// Advances the cursor and packs the result into a native `Option<Item>` `Value`.
    pub fn next_option_with_callbacks<E>(
        &mut self,
        declarations: &NativeOwnedContext,
        callbacks: &mut impl NativeCallbacks<E>,
    ) -> Result<Value, NativeCallError<E>> {
        if self.is_lazy() {
            let item = self.next_value_with_callbacks(declarations, callbacks)?;
            self.output
                .for_new_owner()
                .construct(item)
                .map_err(NativeCallError::Bridge)
        } else {
            let item = self.next().transpose().map_err(NativeCallError::Bridge)?;
            self.output
                .construct_native(item)
                .map_err(NativeCallError::Bridge)
        }
    }
}

impl Iterator for NativeCursor {
    type Item = Result<DynamicValue, String>;

    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.source {
            Source::Owned(items) => items.next(),
            Source::Borrowed(items) => items.next_native().transpose(),
            Source::Generated(items) => items.next(),
            Source::Lazy(_) => Some(Err(
                "lazy iterator requires execution callback context".into()
            )),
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
                        self.output.codec().any_native_child(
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
            Source::Lazy(adapter) => adapter.visit_values(visit),
        }
    }

    fn has_active_references(&self) -> bool {
        match &self.source {
            Source::Owned(items) => {
                items.has_active_references()
                    || items
                        .any_remaining(|view| {
                            self.output.codec().any_native_child(
                                view,
                                &mut Value::has_active_references,
                                NativeChildState::References,
                            )
                        })
                        .unwrap_or(true)
            }
            Source::Lazy(adapter) => adapter.has_active_references(),
            Source::Borrowed(_) | Source::Generated(_) => false,
        }
    }

    fn is_partially_moved(&self) -> bool {
        match &self.source {
            Source::Owned(items) => items
                .any_remaining(|view| {
                    Ok(view.is_partially_moved()?
                        || self.output.codec().any_native_child(
                            view,
                            &mut Value::is_partially_moved,
                            NativeChildState::Partial,
                        )?)
                })
                .unwrap_or(true),
            Source::Lazy(adapter) => adapter.is_partially_moved(),
            Source::Borrowed(_) | Source::Generated(_) => false,
        }
    }
}
