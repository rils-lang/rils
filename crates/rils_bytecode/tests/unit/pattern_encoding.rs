use super::*;

#[test]
fn enum_pattern_identities_reject_retired_sum_pattern_tags() {
    for tag in 3..=6 {
        let bytes = [tag, 0];
        let error = values::read_pattern(&mut Reader::new(&bytes), &[])
            .expect_err("retired sum pattern tags must not load");
        assert!(error.message.contains("invalid pattern tag"), "{error}");
    }
}

#[test]
fn named_variant_and_record_pattern_tags_require_recompilation() {
    for tag in [7, 8, 9] {
        let error = values::read_pattern(&mut Reader::new(&[tag]), &[])
            .expect_err("old pattern paths cannot be decoded as slots");
        assert!(error.message.contains("recompile"), "{error}");
    }
}

#[test]
fn external_images_validate_nested_variant_operands_without_symbol_strings() {
    let module = crate::image::compile(include_str!(
        "../fixtures/enum_pattern_identities/positional.rils"
    ))
    .unwrap();
    let enum_index = |name| {
        module
            .types
            .iter()
            .position(|ty| matches!(ty, RuntimeType::Enum(decl) if decl.name == name))
            .unwrap() as u32
    };
    // Some(Event::Empty) has only two declaration indices per variant and one child count.
    let mut pattern = vec![12];
    pattern.extend(enum_index("Option").to_le_bytes());
    pattern.extend(1u32.to_le_bytes());
    pattern.extend(1u32.to_le_bytes());
    pattern.push(11);
    pattern.extend(enum_index("Event").to_le_bytes());
    pattern.extend(0u32.to_le_bytes());

    for image in [
        module.to_bytes().unwrap(),
        module.to_stripped_bytes().unwrap(),
    ] {
        let (sections, _) = decode_container(&image).unwrap();
        let functions = sections[&SECTION_FUNCTIONS];
        let offset = functions
            .windows(pattern.len())
            .position(|bytes| bytes == pattern)
            .unwrap();
        // Bad owner, out-of-range variant, and valid tuple slot encoded as a unit.
        for (operand, value) in [(14, u32::MAX), (18, u32::MAX), (18, 1)] {
            let mut invalid = functions.to_vec();
            invalid[offset + operand..offset + operand + 4].copy_from_slice(&value.to_le_bytes());
            let error = BytecodeModule::from_bytes(&replace_image_section(
                &image,
                SECTION_FUNCTIONS,
                &invalid,
            ))
            .err()
            .expect("invalid external pattern must not load");
            assert!(
                error.message.contains("invalid pattern match operands"),
                "{error}"
            );
        }
    }
}
