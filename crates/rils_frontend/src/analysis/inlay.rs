use super::{InlayTypeHint, SymbolKind};
use crate::{
    Span,
    semantic::DeclarationTypeResolver,
    standard_library,
    type_inference::RawTypeHint,
    types::{TypeNameKind, TypeWriter},
};
use std::{fmt, ops::Range};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum InlayTypeTarget {
    Source(Span),
    Builtin(&'static str),
    Parameter,
    Host(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayTypeLink {
    /// UTF-8 bytes in the displayed label, after shortening canonical paths.
    pub range: Range<usize>,
    pub target: InlayTypeTarget,
}

struct HintWriter<'a> {
    declarations: &'a DeclarationTypeResolver,
    hint: InlayTypeHint,
}

impl fmt::Write for HintWriter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.hint.label.push_str(s);
        Ok(())
    }
}

impl TypeWriter for HintWriter<'_> {
    fn name(&mut self, path: &str, kind: TypeNameKind) -> fmt::Result {
        use InlayTypeTarget::*;
        let start = self.hint.label.len();
        self.hint
            .label
            .push_str(self.declarations.display_name(path));
        let target = match kind {
            TypeNameKind::Builtin => standard_library::builtin_type_name(path).map(Builtin),
            TypeNameKind::Parameter => Some(Parameter),
            TypeNameKind::Nominal => self
                .declarations
                .inferred_declaration(path, SymbolKind::Type)
                .map(Source)
                .or_else(|| standard_library::builtin_type_name(path).map(Builtin))
                .or_else(|| {
                    self.declarations
                        .is_host_type(path)
                        .then(|| Host(path.to_owned()))
                }),
            TypeNameKind::Trait => self
                .declarations
                .inferred_declaration(path, SymbolKind::Trait)
                .map(Source)
                .or_else(|| standard_library::builtin_trait_name(path).map(Builtin)),
        };
        if let Some(target) = target {
            self.hint.links.push(InlayTypeLink {
                range: start..self.hint.label.len(),
                target,
            });
        }
        Ok(())
    }
}

impl InlayTypeHint {
    pub(super) fn from_inference(raw: RawTypeHint, declarations: &DeclarationTypeResolver) -> Self {
        let mut writer = HintWriter {
            declarations,
            hint: Self {
                position: raw.position,
                span: raw.span,
                label: raw.prefix.to_owned(),
                links: Vec::new(),
            },
        };
        raw.ty.write_type(&mut writer).expect("writing to a String");
        writer.hint
    }
}
