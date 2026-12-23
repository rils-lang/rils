//! Selection of declaration-owned trait defaults for native receiver types.

use super::*;
use std::sync::OnceLock;

type DefaultCandidate = (&'static str, &'static rils_builtins::BuiltinMember);

fn candidates_by_name() -> &'static HashMap<&'static str, Vec<DefaultCandidate>> {
    static CANDIDATES: OnceLock<HashMap<&'static str, Vec<DefaultCandidate>>> = OnceLock::new();
    CANDIDATES.get_or_init(|| {
        let mut candidates = HashMap::<_, Vec<_>>::new();
        for declaration in rils_builtins::BUILTINS {
            if declaration.kind != rils_builtins::BuiltinKind::Trait {
                continue;
            }
            for member in declaration.members {
                if member.kind == rils_builtins::BuiltinMemberKind::Method
                    && member.receiver.is_some()
                    && member.native_symbol.is_none()
                    && !member.required
                    && crate::builtin_trait_default(declaration.path, member.name).is_some()
                {
                    candidates
                        .entry(member.name)
                        .or_default()
                        .push((declaration.path, member));
                }
            }
        }
        candidates
    })
}

/// Eligible source defaults. Native implementations retain their ordinary call path.
pub fn builtin_trait_default_candidates(
    name: &str,
    mut satisfies: impl FnMut(&str) -> bool,
) -> Vec<(&'static str, &'static rils_builtins::BuiltinMember)> {
    candidates_by_name()
        .get(name)
        .into_iter()
        .flatten()
        .copied()
        .filter(|(trait_name, _)| satisfies(trait_name))
        .collect()
}

/// Resolves an unambiguous default after explicit receiver members have priority.
pub fn builtin_default_method_for_type(
    object: &Type,
    name: &str,
) -> Option<(&'static str, &'static rils_builtins::BuiltinMember)> {
    if builtin_member_for_type(object, name).is_some() {
        return None;
    }
    // Most calls do not name a source default; avoid any trait solver work.
    candidates_by_name().get(name)?;
    let object = match object {
        Type::Reference { inner, .. } => inner.as_ref(),
        object => object,
    };
    let resolver = crate::semantic::DeclarationTypeResolver::builtin_default();
    let candidates = builtin_trait_default_candidates(name, |trait_name| {
        resolver.implements_trait(object, trait_name)
    });
    match candidates.as_slice() {
        [candidate] => Some(*candidate),
        _ => None,
    }
}

fn native_default_candidates_by_name() -> &'static HashMap<&'static str, Vec<DefaultCandidate>> {
    static CANDIDATES: OnceLock<HashMap<&'static str, Vec<DefaultCandidate>>> = OnceLock::new();
    CANDIDATES.get_or_init(|| {
        let mut candidates = HashMap::<_, Vec<_>>::new();
        for declaration in rils_builtins::BUILTINS {
            if declaration.kind != rils_builtins::BuiltinKind::Trait {
                continue;
            }
            for member in declaration.members {
                if member.kind == rils_builtins::BuiltinMemberKind::Method
                    && member.receiver.is_some()
                    && member.native_bridge
                    && member.native_symbol.is_some()
                    && !member.required
                {
                    candidates
                        .entry(member.name)
                        .or_default()
                        .push((declaration.path, member));
                }
            }
        }
        candidates
    })
}

/// Inference can use a declared contract before literal or generic arguments are
/// concrete. Actual calls still require `builtin_default_method_for_type` or an
/// obligation query against the complete declaration environment.
pub(super) fn builtin_default_signature_owner(object: &Type, name: &str) -> Option<&'static str> {
    if let Some((owner, _)) = builtin_default_method_for_type(object, name) {
        return Some(owner);
    }
    if builtin_member_for_type(object, name).is_some() {
        return None;
    }
    if let Some(native_candidates) = native_default_candidates_by_name().get(name) {
        let target = match object {
            Type::Reference { inner, .. } => inner.as_ref(),
            object => object,
        };
        let matching: Vec<_> = if object.is_concrete_type() {
            let resolver = crate::semantic::DeclarationTypeResolver::builtin_default();
            native_candidates
                .iter()
                .copied()
                .filter(|(trait_name, _)| resolver.implements_trait(target, trait_name))
                .collect()
        } else {
            let (owner, _, _) = builtin_owner(object)?;
            let declaration = rils_builtins::builtin(owner)?;
            native_candidates
                .iter()
                .copied()
                .filter(|(trait_name, _)| builtin_declares_trait(declaration, trait_name))
                .collect()
        };
        if let [(owner, _)] = matching.as_slice() {
            return Some(*owner);
        }
    }
    if object.is_concrete_type() {
        return None;
    }
    let (owner, _, _) = builtin_owner(object)?;
    let declaration = rils_builtins::builtin(owner)?;
    let candidates = builtin_trait_default_candidates(name, |trait_name| {
        builtin_declares_trait(declaration, trait_name)
    });
    match candidates.as_slice() {
        [(owner, _)] => Some(*owner),
        _ => None,
    }
}
