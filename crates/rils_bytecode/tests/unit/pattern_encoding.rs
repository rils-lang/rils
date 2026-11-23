use super::*;

#[test]
fn enum_pattern_identities_reject_retired_sum_pattern_tags() {
    for tag in 3..=6 {
        let bytes = [tag, 0];
        let error = values::read_pattern(&mut Reader::new(&bytes))
            .err()
            .expect("retired sum pattern tags must not load");
        assert!(error.message.contains("invalid pattern tag"), "{error}");
    }
}
