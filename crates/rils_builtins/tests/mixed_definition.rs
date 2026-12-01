use rils_builtins::{
    BuiltinBackend, BuiltinDeclaration, BuiltinKind, BuiltinLayout, BuiltinMember,
    BuiltinMemberKind, BuiltinSignature, BuiltinTraitImpl, ReceiverMode, TypePattern,
};
use rils_stdlib_macros::{
    decl_rils, decl_rils_metadata, decl_rils_trait_impls, decl_rils_trait_metadata,
};

pub trait Tagged {
    fn tag(&self) -> i32;
}

pub trait Encoder {
    fn encode<Writer: Clone>(&self, writer: &mut Writer) -> Writer;
}

#[decl_rils(core::fixture)]
mod native {
    #[rils_struct]
    pub struct Sample {
        pub value: i32,
    }

    impl Sample {
        #[export_rils]
        pub fn new() -> Self {
            Self { value: 0 }
        }
    }

    #[rils_enum]
    pub enum Choice {
        None,
        Some(i32),
    }

    #[rils_trait]
    pub trait Tagged: super::Tagged {
        fn tag(&self) -> i32;
    }

    #[rils_trait]
    pub trait Encoder: super::Encoder {
        fn encode<Writer: Clone>(&self, writer: &mut Writer) -> Writer;
    }

    #[rils_impl]
    impl Tagged for Sample {
        fn tag(&self) -> i32 {
            self.value
        }
    }

    #[rils_struct]
    pub struct Generic<T> {
        pub value: T,
    }

    #[rils_impl]
    impl<T: Tagged> Tagged for Generic<T> {
        fn tag(&self) -> i32 {
            self.value.tag()
        }
    }
}

impl Encoder for native::Sample {
    fn encode<Writer: Clone>(&self, writer: &mut Writer) -> Writer {
        writer.clone()
    }
}

mod sample_metadata {
    use super::*;
    sample_definition!(decl_rils_metadata);
    sample_definition!(decl_rils_trait_impls);
}

mod choice_metadata {
    use super::*;
    choice_definition!(decl_rils_metadata);
}

mod tagged_metadata {
    use super::*;
    tagged_definition!(decl_rils_trait_metadata);
}

mod encoder_metadata {
    use super::*;
    encoder_definition!(decl_rils_trait_metadata);
}

mod generic_metadata {
    use super::*;
    generic_definition!(decl_rils_metadata);
    generic_definition!(decl_rils_trait_impls);
}

#[test]
fn trait_method_generics_keep_their_bounds_in_parameter_and_result_metadata() {
    let declaration = &encoder_metadata::DECLARATION;
    let method = declaration.member("encode").unwrap();
    let signature = method.signature.unwrap();
    const WRITER: TypePattern = TypePattern::BoundGeneric {
        name: "Writer",
        bounds: &[TypePattern::Named {
            path: "Clone",
            arguments: &[],
        }],
    };
    assert_eq!(method.type_parameters, &["Writer"]);
    assert_eq!(
        signature.parameters,
        &[TypePattern::Reference {
            mutable: true,
            inner: &WRITER,
        }]
    );
    assert_eq!(signature.result, WRITER);
    let source = declaration.source.unwrap();
    assert!(source.contains("fn encode < Writer : Clone >"));

    fn uses_bound<T: native::Encoder>() {}
    uses_bound::<native::Sample>();
}

#[test]
fn mixed_module_metadata_tracks_each_export_and_explicit_impl() {
    let sample = &sample_metadata::DECLARATION;
    let choice = &choice_metadata::DECLARATION;
    let tagged = &tagged_metadata::DECLARATION;
    assert_eq!(sample.kind, BuiltinKind::Struct);
    assert_eq!(choice.kind, BuiltinKind::Enum);
    assert_eq!(tagged.kind, BuiltinKind::Trait);
    assert_eq!(
        sample.member("value").unwrap().kind,
        BuiltinMemberKind::Field
    );
    assert_eq!(
        sample.member("new").unwrap().native_symbol,
        Some("core::fixture::sample::new")
    );
    assert_eq!(
        choice.member("Some").unwrap().kind,
        BuiltinMemberKind::Variant
    );
    assert_eq!(
        tagged.member("tag").unwrap().kind,
        BuiltinMemberKind::Method
    );
    assert_eq!(sample_metadata::TRAIT_IMPLS.len(), 1);
    assert_eq!(sample_metadata::TRAIT_IMPLS[0].trait_name, "Tagged");
    assert_eq!(sample.trait_impls, sample_metadata::TRAIT_IMPLS);
    assert!(choice.trait_impls.is_empty());
    assert!(tagged.trait_impls.is_empty());
    assert_eq!(
        generic_metadata::DECLARATION.trait_impls,
        generic_metadata::TRAIT_IMPLS,
    );
    assert_eq!(
        generic_metadata::TRAIT_IMPLS[0].requirements,
        &[("T", "Tagged")]
    );
    assert_eq!(Tagged::tag(&native::Sample::new()), 0);
    assert_eq!(
        Tagged::tag(&native::Generic {
            value: native::Sample::new()
        }),
        0
    );
    assert!(matches!(native::Choice::None, native::Choice::None));
    let native::Choice::Some(value) = native::Choice::Some(1) else {
        unreachable!();
    };
    assert_eq!(value, 1);
}
