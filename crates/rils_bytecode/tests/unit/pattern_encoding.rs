use super::*;

#[test]
fn enum_pattern_identities_reject_retired_sum_pattern_tags() {
    for tag in 3..=6 {
        let bytes = [tag, 0];
        let error = values::read_pattern(&mut Reader::new(&bytes))
            .expect_err("retired sum pattern tags must not load");
        assert!(error.message.contains("invalid pattern tag"), "{error}");
    }
}

#[test]
fn named_record_pattern_tag_requires_recompilation() {
    let error = values::read_pattern(&mut Reader::new(&[8]))
        .expect_err("an old field name must not be decoded as a slot");
    assert!(error.message.contains("recompile"), "{error}");
}
