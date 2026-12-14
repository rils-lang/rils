//! Contract verification for `core::hash::Hasher` required and default methods.
use rils_builtins::{BuiltinMemberKind, ReceiverMode, TypePattern, builtin, native_member};

#[test]
fn hasher_trait_exports_all_rust_style_methods_with_exact_metadata() {
    let hasher = builtin("Hasher").expect("core::hash::Hasher declaration");
    assert_eq!(hasher.kind, rils_builtins::BuiltinKind::Trait);

    // Required methods stay required so existing `impl Hasher` blocks remain compatible.
    for (name, receiver, params, result) in [
        ("finish", ReceiverMode::Shared, &[][..], TypePattern::U64),
        (
            "write",
            ReceiverMode::Mutable,
            &[TypePattern::Reference {
                mutable: false,
                inner: &TypePattern::Slice(&TypePattern::U8),
            }][..],
            TypePattern::Unit,
        ),
    ] {
        let member = hasher
            .member(name)
            .unwrap_or_else(|| panic!("Hasher::{name} missing"));
        assert_eq!(member.kind, BuiltinMemberKind::Method);
        assert_eq!(member.receiver, Some(receiver));
        assert!(member.required, "Hasher::{name} must remain required");
        let sig = member.signature.expect("signature");
        assert_eq!(sig.parameters, params, "Hasher::{name}");
        assert_eq!(sig.result, result, "Hasher::{name}");
    }

    // All 14 Rust-style provided methods are optional native defaults with receiver callbacks.
    let named = |path| TypePattern::Named {
        path,
        arguments: &[],
    };
    let expected_defaults: &[(&str, TypePattern)] = &[
        ("write_u8", TypePattern::U8),
        ("write_u16", named("u16")),
        ("write_u32", TypePattern::U32),
        ("write_u64", TypePattern::U64),
        ("write_u128", named("u128")),
        ("write_usize", TypePattern::Usize),
        ("write_i8", named("i8")),
        ("write_i16", named("i16")),
        ("write_i32", named("i32")),
        ("write_i64", named("i64")),
        ("write_i128", named("i128")),
        ("write_isize", named("isize")),
        ("write_length_prefix", TypePattern::Usize),
        (
            "write_str",
            TypePattern::Reference {
                mutable: false,
                inner: &TypePattern::Str,
            },
        ),
    ];
    let receiver_callbacks = rils_builtins::native_definitions::RECEIVER_CALLBACK_REQUIREMENTS;

    for (name, param) in expected_defaults {
        let member = hasher
            .member(name)
            .unwrap_or_else(|| panic!("Hasher::{name} missing"));
        assert_eq!(member.kind, BuiltinMemberKind::Method, "Hasher::{name}");
        assert_eq!(
            member.receiver,
            Some(ReceiverMode::Mutable),
            "Hasher::{name}"
        );
        assert!(!member.required, "Hasher::{name} must have a default");
        assert!(
            member.native_bridge,
            "Hasher::{name} must use native_bridge"
        );
        let symbol = member
            .native_symbol
            .unwrap_or_else(|| panic!("Hasher::{name} missing native_symbol"));
        assert_eq!(symbol, format!("Hasher::{name}"));
        assert!(
            std::ptr::eq(native_member(symbol).unwrap(), member),
            "{symbol} must resolve in native_member"
        );
        let sig = member.signature.expect("signature");
        assert_eq!(sig.parameters, &[*param], "Hasher::{name}");
        assert_eq!(sig.result, TypePattern::Unit, "Hasher::{name}");
        assert!(
            receiver_callbacks.contains(&(symbol, "core::hash::Hasher", "write", 0)),
            "{symbol} must declare receiver callback on core::hash::Hasher::write"
        );
    }
}
