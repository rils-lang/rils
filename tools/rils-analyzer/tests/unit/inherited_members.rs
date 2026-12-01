use super::{Document, SourceId, analysis, diagnostics};
use std::collections::HashMap;

#[test]
fn analyzer_uses_inherited_signatures_and_reports_ambiguous_calls() {
    for (source, ambiguous) in [
        (include_str!("../fixtures/inherited_members.rils"), false),
        (
            include_str!("../fixtures/ambiguous_inherited_members.rils"),
            true,
        ),
    ] {
        let document = Document {
            version: None,
            editor: Default::default(),
            source_id: SourceId::new(1),
            text: source.into(),
            analysis: rils_frontend::analysis::analyze_with_source_id(
                source,
                SourceId::new(1),
                &HashMap::new(),
            )
            .map(std::sync::Arc::new),
        };
        let result = analysis(&document).unwrap();
        if ambiguous {
            let error = result
                .diagnostics
                .iter()
                .find(|d| d.message.contains("ambiguous"))
                .unwrap();
            assert_eq!(&source[error.span.start..error.span.end], "value.read");
            assert!(!diagnostics(source, &document.analysis).is_empty());
        } else {
            assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
            let end = source.find("value.read()").unwrap() + "value.read()".len();
            assert_eq!(
                result
                    .typeck_results
                    .expression_type_ending_at(document.source_id, end)
                    .map(|(_, ty)| ty),
                Some(&rils_frontend::Type::I32)
            );
        }
    }
}
