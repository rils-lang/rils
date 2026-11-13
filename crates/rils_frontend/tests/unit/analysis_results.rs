use super::*;
use crate::{HostTypeResolutionError, SourceId};

#[test]
fn host_finalization_preserves_source_order_with_and_without_resolution_errors() {
    let first =
        AnalysisDiagnostic::error("first source", Span::in_source(SourceId::new(1), 100, 105));
    let second =
        AnalysisDiagnostic::error("second source", Span::in_source(SourceId::new(2), 0, 5));
    let host = AnalysisDiagnostic::error("host type", Span::in_source(SourceId::new(1), 10, 15));
    for include_host in [false, true] {
        let mut analysis = DocumentAnalysis {
            diagnostics: vec![second.clone(), first.clone(), first.clone()],
            ownership_diagnostics: vec![second.clone(), first.clone(), first.clone()],
            ..DocumentAnalysis::default()
        };
        analysis.sort_diagnostics();
        let errors = if include_host {
            vec![HostTypeResolutionError {
                message: host.message.clone(),
                span: host.span,
            }]
        } else {
            Vec::new()
        };
        crate::analysis::append_host_type_resolution_errors(&mut analysis, errors);
        let mut expected = Vec::new();
        if include_host {
            expected.push(host.clone());
        }
        expected.extend([first.clone(), second.clone()]);
        assert_eq!(analysis.diagnostics, expected);
        assert_eq!(
            analysis.ownership_diagnostics,
            [first.clone(), second.clone()]
        );
    }
}
