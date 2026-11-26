use super::{Declarations, Value, place};
use rils_execution::{
    patterns::{Nominal, PatternContext, matches},
    value::native_i32,
};
use rils_frontend::semantic::MatchPattern;

struct Context;

impl PatternContext for Context {
    type Owner = &'static str;
    type Literal = i32;

    fn owner_matches(&self, expected: &&str, actual: Nominal<'_>) -> Result<bool, String> {
        Ok(matches!(actual, Nominal::Struct(decl) if decl.name == *expected))
    }

    fn literal_value(&self, literal: &i32) -> Result<Value, String> {
        Ok(native_i32(*literal).into())
    }
}

#[test]
fn probing_an_owned_subtree_checks_partial_moves_and_releases_the_read() {
    use MatchPattern::{Literal, Record, Wildcard};
    let declarations = Declarations::fixture();
    let value = declarations.record(
        "Outer",
        vec![],
        vec![("inner", declarations.owned("original"))],
    );
    let outer = |child: MatchPattern<&'static str, (), i32>| Record {
        owner: "Outer",
        variant: None,
        fields: vec![(0, child)],
    };
    let inspect = outer(Record {
        owner: "Owned",
        variant: None,
        fields: vec![(0, Wildcard), (1, Literal(42))],
    });
    assert!(matches(&Context, &inspect, &value).unwrap());
    let text = place(&value).field("inner").unwrap().field("text").unwrap();
    let saved = text.take().unwrap();
    assert!(matches(&Context, &outer(Wildcard), &value).unwrap());
    assert!(
        matches(&Context, &inspect, &value)
            .unwrap_err()
            .contains("partially moved")
    );
    text.assign(saved).unwrap();
    assert!(matches(&Context, &inspect, &value).unwrap());
}
