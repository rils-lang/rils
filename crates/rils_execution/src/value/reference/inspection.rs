//! Referents are inspected while their original storage stays borrowed.

use super::super::borrowed::{Read, with_raw_read, with_referent};
use super::{ReferenceTarget, ReferenceValue};

impl super::Value {
    /// Inspect a host declaration through storage or references without cloning its value.
    pub fn host_type_definition(
        &self,
    ) -> Result<Option<std::rc::Rc<super::super::HostType>>, String> {
        with_referent(self, |read| read.host_type_definition())?
    }
}

impl Read<'_> {
    pub(crate) fn host_type_definition(
        &self,
    ) -> Result<Option<std::rc::Rc<super::super::HostType>>, String> {
        use super::super::HostObject;
        use std::rc::Rc;
        match self {
            Read::Host(object) => Ok(Some(object.type_definition.clone())),
            Read::View(view) if view.layout()?.is_rust_type::<Rc<HostObject>>() => {
                view.with_rust::<Rc<HostObject>, _>(|object| Some(object.type_definition.clone()))
            }
            Read::Leaf(leaf) if leaf.is_rust_type::<Rc<HostObject>>() => {
                leaf.with_rust::<Rc<HostObject>, _>(|object| Some(object.type_definition.clone()))
            }
            _ => Ok(None),
        }
    }
}

impl ReferenceValue {
    pub(crate) fn referent_type(&self) -> Result<crate::Type, String> {
        self.with_referent_type(Clone::clone)
    }

    pub(crate) fn with_referent_type<R>(
        &self,
        inspect: impl FnOnce(&crate::Type) -> R,
    ) -> Result<R, String> {
        let map = |ty: &crate::Type| {
            if self.slice_view
                && let Some(sliced) = slice_referent_type(ty)
            {
                inspect(&sliced)
            } else {
                inspect(ty)
            }
        };
        if let ReferenceTarget::External(external) = &self.target {
            let ty = external.referent_type()?;
            return Ok(map(&ty));
        }
        self.with_borrowed_target(|value| match value {
            Read::View(view) => Ok(map(view.layout()?.rils_type())),
            Read::Leaf(leaf) => Ok(map(leaf.rils_type())),
            Read::Str(_) => Ok(map(&crate::Type::Str)),
            Read::Host(object) => Ok(map(&crate::Type::named(&object.type_definition.name))),
        })?
    }

    pub(crate) fn accepts_referent(&self, expected: &crate::Type) -> Result<bool, String> {
        if self.slice_view {
            let actual = self.referent_type()?;
            return Ok(crate::types::merge_types(expected, &actual).is_some());
        }
        self.with_borrowed_target(|value| match value {
            Read::View(view) => super::super::runtime_layouts::accepts_view(view, expected),
            Read::Leaf(leaf) => Ok(crate::types::merge_types(expected, leaf.rils_type()).is_some()),
            Read::Str(_) => Ok(crate::types::merge_types(expected, &crate::Type::Str).is_some()),
            Read::Host(object) => Ok(crate::runtime_type::accepts_host(expected, object)),
        })?
    }

    /// Inspect one reference target, preserving any reference stored inside it.
    pub fn with_borrowed_target<R>(
        &self,
        callback: impl for<'a> FnOnce(Read<'a>) -> R,
    ) -> Result<R, String> {
        match &self.target {
            ReferenceTarget::Storage(target) => target
                .try_borrow()
                .map_err(|_| "reference target is already mutably accessed".to_owned())?
                .with_value(|value| with_raw_read(value, callback)),
            ReferenceTarget::DynamicIndexedElement { .. } | ReferenceTarget::DynamicField(_) => {
                self.with_native_view(|view| callback(Read::View(view)))
            }
            ReferenceTarget::External(external) => {
                let value = external.snapshot()?;
                with_raw_read(&value, callback)
            }
            ReferenceTarget::StrSlice { base, start, end } => match base {
                super::StrBacking::Static(text) => Ok(callback(Read::Str(&text[*start..*end]))),
                super::StrBacking::Reference(source) => {
                    source.with_str(|full| callback(Read::Str(&full[*start..*end])))
                }
            },
        }
    }
}

fn slice_referent_type(ty: &crate::Type) -> Option<crate::Type> {
    match ty {
        crate::Type::Slice(element)
        | crate::Type::Array { element, .. }
        | crate::Type::ArrayParameter { element, .. } => Some(crate::Type::Slice(element.clone())),
        crate::Type::Named { name, arguments } if name == "Vec" && arguments.len() == 1 => {
            Some(crate::Type::Slice(Box::new(arguments[0].clone())))
        }
        _ => None,
    }
}
