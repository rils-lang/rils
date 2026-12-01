//! Resolve declared module re-exports without losing enum-member identity.
use crate::{BUILTIN_MODULES, BuiltinDeclaration, BuiltinKind, BuiltinMember, BuiltinMemberKind};

pub fn builtin_import(module: &str, name: &str) -> Option<&'static str> {
    BUILTIN_MODULES
        .iter()
        .find(|item| item.path == module)?
        .imports
        .iter()
        .find_map(|(binding, target)| (*binding == name).then_some(*target))
}

pub fn resolve_builtin_import(mut path: &str) -> &str {
    let mut visited = Vec::new();
    while !visited.contains(&path) {
        visited.push(path);
        let (module, name) = path.rsplit_once("::").unwrap_or(("prelude", path));
        let Some(target) = builtin_import(module, name) else {
            break;
        };
        path = target;
    }
    path
}

pub fn builtin_variant(
    path: &str,
) -> Option<(&'static BuiltinDeclaration, &'static BuiltinMember)> {
    let path = resolve_builtin_import(path);
    let (owner, name) = path.rsplit_once("::")?;
    let owner = crate::builtin(resolve_builtin_import(owner)).or_else(|| {
        let (module, name) = owner.rsplit_once("::")?;
        crate::builtin_module_members(module)
            .contains(&name)
            .then(|| crate::builtin(name))
            .flatten()
    })?;
    let member = owner.member(name)?;
    (owner.kind == BuiltinKind::Enum && member.kind == BuiltinMemberKind::Variant)
        .then_some((owner, member))
}
