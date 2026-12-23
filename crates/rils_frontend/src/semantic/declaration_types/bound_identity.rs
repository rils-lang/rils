//! Constraints attached to a parameter do not change that parameter's identity.
use crate::Type;

pub(super) fn same(left: &Type, right: &Type) -> bool {
    fn list(left: &[Type], right: &[Type]) -> bool {
        left.len() == right.len() && left.iter().zip(right).all(|(a, b)| same(a, b))
    }
    match (left, right) {
        (
            Type::Variable(a) | Type::BoundVariable { name: a, .. },
            Type::Variable(b) | Type::BoundVariable { name: b, .. },
        ) => a == b,
        (
            Type::Named {
                name: a,
                arguments: aa,
            },
            Type::Named {
                name: b,
                arguments: ba,
            },
        ) => a == b && list(aa, ba),
        (
            Type::ConstrainedTrait {
                name: a,
                arguments: aa,
                bindings: ab,
            },
            Type::ConstrainedTrait {
                name: b,
                arguments: ba,
                bindings: bb,
            },
        ) => {
            a == b
                && list(aa, ba)
                && ab.len() == bb.len()
                && ab
                    .iter()
                    .zip(bb)
                    .all(|((ak, av), (bk, bv))| ak == bk && same(av, bv))
        }
        (Type::Option(a), Type::Option(b)) | (Type::Slice(a), Type::Slice(b)) => same(a, b),
        (Type::Result(a, ae), Type::Result(b, be)) => same(a, b) && same(ae, be),
        (Type::Tuple(a), Type::Tuple(b)) => list(a, b),
        (
            Type::Array {
                element: a,
                length: al,
            },
            Type::Array {
                element: b,
                length: bl,
            },
        ) => al == bl && same(a, b),
        (
            Type::ArrayParameter {
                element: a,
                length: al,
            },
            Type::ArrayParameter {
                element: b,
                length: bl,
            },
        ) => al == bl && same(a, b),
        (
            Type::Reference {
                inner: a,
                mutable: am,
            },
            Type::Reference {
                inner: b,
                mutable: bm,
            },
        ) => am == bm && same(a, b),
        (
            Type::Function {
                parameters: a,
                return_type: ar,
            },
            Type::Function {
                parameters: b,
                return_type: br,
            },
        ) => {
            same(ar, br)
                && match (a, b) {
                    (Some(a), Some(b)) => list(a, b),
                    (None, None) => true,
                    _ => false,
                }
        }
        (
            Type::Associated {
                base: a,
                trait_name: at,
                trait_arguments: ata,
                name: an,
                arguments: aa,
            },
            Type::Associated {
                base: b,
                trait_name: bt,
                trait_arguments: bta,
                name: bn,
                arguments: ba,
            },
        ) => same(a, b) && at == bt && an == bn && list(ata, bta) && list(aa, ba),
        _ => left == right,
    }
}
