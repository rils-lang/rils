//! Compare finite declaration graphs, including dormant sequence descendants.
use super::snapshot::{CopyDeclaration, Declarations, Payload};
use crate::Type;
use std::collections::HashSet;

pub(super) fn equivalent(left: &Declarations, right: &Declarations, ty: &Type) -> bool {
    let mut pending = vec![ty.clone()];
    let mut owners = HashSet::new();
    let mut copies = Vec::new();
    while let Some(ty) = pending.pop() {
        if !left.native.equivalent(&right.native, &ty)
            && !(left.ignores_native_registration(&ty) && right.ignores_native_registration(&ty))
        {
            return false;
        }
        match &ty {
            Type::Named { name, arguments } => {
                pending.extend(arguments.iter().cloned());
                if !owners.insert(name.clone()) {
                    continue;
                }
                if left.errors.check(name).is_err() || right.errors.check(name).is_err() {
                    return false;
                }
                let a = left.definitions.iter().find(|d| d.name == *name);
                let b = right.definitions.iter().find(|d| d.name == *name);
                match (a, b) {
                    (Some(a), Some(b)) => {
                        if a.parameters != b.parameters
                            || a.fields != b.fields
                            || a.opaque != b.opaque
                        {
                            return false;
                        }
                        copies.push((&a.copy, &b.copy, a.parameters.is_empty(), ty.clone()));
                        pending.extend(a.fields.iter().map(|(_, ty)| ty.clone()));
                    }
                    (None, None) => {
                        let a = left.enums.iter().find(|d| d.name == *name);
                        let b = right.enums.iter().find(|d| d.name == *name);
                        match (a, b) {
                            (Some(a), Some(b)) => {
                                if a.parameters != b.parameters || a.variants != b.variants {
                                    return false;
                                }
                                copies.push((
                                    &a.copy,
                                    &b.copy,
                                    a.parameters.is_empty(),
                                    ty.clone(),
                                ));
                                for (_, payload) in &a.variants {
                                    match payload {
                                        Payload::Unit => {}
                                        Payload::Tuple(fields) => {
                                            pending.extend(fields.iter().cloned())
                                        }
                                        Payload::Record(fields) => {
                                            pending.extend(fields.iter().map(|(_, ty)| ty.clone()))
                                        }
                                    }
                                }
                            }
                            (None, None) => {}
                            _ => return false,
                        }
                    }
                    _ => return false,
                }
            }
            Type::Tuple(fields) => pending.extend(fields.iter().cloned()),
            Type::Array { element, .. }
            | Type::ArrayParameter { element, .. }
            | Type::Slice(element)
            | Type::Option(element)
            | Type::Reference { inner: element, .. } => pending.push((**element).clone()),
            Type::Result(ok, error) => {
                pending.push((**ok).clone());
                pending.push((**error).clone());
            }
            Type::Function {
                parameters,
                return_type,
            } => {
                pending.extend(parameters.iter().flatten().cloned());
                pending.push((**return_type).clone());
            }
            _ => {}
        }
    }
    left.native
        .equivalent_families(&right.native, &owners, |ty| {
            left.ignores_native_registration(ty) && right.ignores_native_registration(ty)
        })
        && copies.into_iter().all(|(a, b, concrete, ty)| {
            if concrete {
                return a.allows(&ty) == b.allows(&ty);
            }
            match (a, b) {
                (CopyDeclaration::Fixed(a), CopyDeclaration::Fixed(b)) => a == b,
                (CopyDeclaration::Instances(a), CopyDeclaration::Instances(b)) => a == b,
                (CopyDeclaration::Declared(a), CopyDeclaration::Declared(b)) => {
                    a.layout_trait_contract(&owners) == b.layout_trait_contract(&owners)
                }
                _ => false,
            }
        })
}
