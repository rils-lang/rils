//! Registered formatting of borrowed storage, independent of execution values.

use crate::NativeRegistry;
use rils_syntax::format::{FormatKind, FormatSpec};
use rils_value::{DynamicLayout, DynamicValueRef, NativeLeafRef};
use std::fmt;
mod render;

pub type FormatChild<'a> =
    &'a dyn Fn(DynamicValueRef<'_>, &mut fmt::Formatter<'_>, &FormatSpec) -> fmt::Result;
pub type NativeFormat = fn(
    &DynamicValueRef<'_>,
    &mut fmt::Formatter<'_>,
    &FormatSpec,
    FormatChild<'_>,
) -> Result<fmt::Result, String>;
type LeafFormat =
    fn(&NativeLeafRef<'_>, &mut fmt::Formatter<'_>, &FormatSpec) -> Result<fmt::Result, String>;

/// A declaration supplies content formatting; the caller owns width and alignment.
pub trait LeafFormatPolicy<T: ?Sized> {
    fn format(
        value: &T,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> Result<fmt::Result, String>;
}

pub struct FormatRegistration {
    operation: Operation,
    type_matches: fn(&rils_syntax::Type) -> bool,
    capability: Option<FormatCapability>,
}
/// Supported format kinds and recursive child requirements, owned by declarations.
pub type FormatCapability = fn(&rils_syntax::Type, FormatKind) -> Option<Vec<rils_syntax::Type>>;
enum Operation {
    Capability,
    Leaf {
        matches: fn(&NativeLeafRef<'_>) -> bool,
        format: LeafFormat,
    },
    View {
        matches: fn(&DynamicLayout) -> bool,
        format: NativeFormat,
    },
}

impl FormatRegistration {
    pub const fn capability(capability: FormatCapability) -> Self {
        Self {
            operation: Operation::Capability,
            type_matches: |_| false,
            capability: Some(capability),
        }
    }
    pub const fn with_capability(mut self, capability: FormatCapability) -> Self {
        self.capability = Some(capability);
        self
    }
    /// Register an exact Rust representation without copying its payload.
    pub const fn leaf<T: 'static, P: LeafFormatPolicy<T>>() -> Self {
        fn matches<T: 'static>(leaf: &NativeLeafRef<'_>) -> bool {
            leaf.is_rust_type::<T>()
        }
        fn format<T: 'static, P: LeafFormatPolicy<T>>(
            leaf: &NativeLeafRef<'_>,
            formatter: &mut fmt::Formatter<'_>,
            spec: &FormatSpec,
        ) -> Result<fmt::Result, String> {
            leaf.with_rust::<T, _>(|value| P::format(value, formatter, spec))?
        }
        Self {
            operation: Operation::Leaf {
                matches: matches::<T>,
                format: format::<T, P>,
            },
            type_matches: |_| true,
            capability: None,
        }
    }

    /// A wrapper and its composed leaf share the same declaration-owned policy.
    pub const fn projected<W: AsRef<T> + 'static, T: 'static, P: LeafFormatPolicy<T>>() -> Self {
        fn matches<W: 'static, T: 'static>(leaf: &NativeLeafRef<'_>) -> bool {
            leaf.is_rust_type::<W>() || leaf.is_rust_type::<T>()
        }
        fn format<W: AsRef<T> + 'static, T: 'static, P: LeafFormatPolicy<T>>(
            leaf: &NativeLeafRef<'_>,
            formatter: &mut fmt::Formatter<'_>,
            spec: &FormatSpec,
        ) -> Result<fmt::Result, String> {
            if leaf.is_rust_type::<T>() {
                leaf.with_rust::<T, _>(|value| P::format(value, formatter, spec))?
            } else {
                leaf.with_rust::<W, _>(|value| P::format(value.as_ref(), formatter, spec))?
            }
        }
        Self {
            operation: Operation::Leaf {
                matches: matches::<W, T>,
                format: format::<W, T, P>,
            },
            type_matches: |_| true,
            capability: None,
        }
    }

    pub const fn view(matches: fn(&DynamicLayout) -> bool, format: NativeFormat) -> Self {
        Self {
            operation: Operation::View { matches, format },
            type_matches: |_| true,
            capability: None,
        }
    }

    /// Restrict a physical mapping to the language type that declares it.
    pub const fn with_type(mut self, matches: fn(&rils_syntax::Type) -> bool) -> Self {
        self.type_matches = matches;
        self
    }
    /// Use Display for both modes when a declaration chooses the same spelling.
    pub const fn display<T: fmt::Display + 'static>() -> Self {
        Self::leaf::<T, DisplayPolicy>()
    }
    pub const fn of<T: fmt::Display + fmt::Debug + 'static>() -> Self {
        Self::leaf::<T, DisplayDebugPolicy>()
    }
}

struct DisplayPolicy;
struct DisplayDebugPolicy;
fn check_default_spec(spec: &FormatSpec) -> Result<(), String> {
    if !matches!(spec.kind, FormatKind::Display | FormatKind::Debug) {
        return Err("format kind is not supported by this native declaration".into());
    }
    if spec.kind == FormatKind::Display && spec.precision.is_some() {
        return Err("format precision is not supported by this native declaration".into());
    }
    Ok(())
}
impl<T: fmt::Display> LeafFormatPolicy<T> for DisplayPolicy {
    fn format(
        value: &T,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> Result<fmt::Result, String> {
        check_default_spec(spec)?;
        Ok(write!(formatter, "{value}"))
    }
}
impl<T: fmt::Display + fmt::Debug> LeafFormatPolicy<T> for DisplayDebugPolicy {
    fn format(
        value: &T,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> Result<fmt::Result, String> {
        check_default_spec(spec)?;
        Ok(match spec.kind {
            FormatKind::Debug if spec.alternate => write!(formatter, "{value:#?}"),
            FormatKind::Debug => write!(formatter, "{value:?}"),
            _ => write!(formatter, "{value}"),
        })
    }
}

impl NativeRegistry {
    pub fn format_requirements(
        &self,
        ty: &rils_syntax::Type,
        kind: FormatKind,
    ) -> Option<Vec<rils_syntax::Type>> {
        self.formats
            .iter()
            .find_map(|registration| (registration.capability?)(ty, kind))
    }
    pub fn format_leaf(
        &self,
        leaf: &NativeLeafRef<'_>,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
    ) -> Option<Result<fmt::Result, String>> {
        self.formats
            .iter()
            .filter(|registration| (registration.type_matches)(leaf.rils_type()))
            .find_map(|registration| match registration.operation {
                Operation::Leaf { matches, format } if matches(leaf) => {
                    Some(format(leaf, formatter, spec))
                }
                _ => None,
            })
    }
    pub fn format_view(
        &self,
        view: &DynamicValueRef<'_>,
        formatter: &mut fmt::Formatter<'_>,
        spec: &FormatSpec,
        child: FormatChild<'_>,
    ) -> Option<Result<fmt::Result, String>> {
        let layout = match view.layout() {
            Ok(layout) => layout,
            Err(error) => return Some(Err(error)),
        };
        let leaf = view.leaf().ok();
        self.formats
            .iter()
            .filter(|registration| (registration.type_matches)(layout.rils_type()))
            .find_map(|registration| match registration.operation {
                Operation::View { matches, format } if matches(&layout) => {
                    Some(format(view, formatter, spec, child))
                }
                Operation::Leaf { matches, format } => {
                    let leaf = leaf.as_ref()?;
                    matches(leaf).then(|| format(leaf, formatter, spec))
                }
                _ => None,
            })
    }
    pub fn render_leaf(
        &self,
        leaf: &NativeLeafRef<'_>,
        spec: &FormatSpec,
    ) -> Option<Result<String, String>> {
        render::render(|formatter| self.format_leaf(leaf, formatter, spec))
    }
    pub fn render_view(
        &self,
        view: &DynamicValueRef<'_>,
        spec: &FormatSpec,
        child: FormatChild<'_>,
    ) -> Option<Result<String, String>> {
        render::render(|formatter| self.format_view(view, formatter, spec, child))
    }
}
