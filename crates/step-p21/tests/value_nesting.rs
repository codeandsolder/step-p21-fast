use step_p21::{
    ast::{Anchor, Parameter, Record},
    parser::exchange::MAX_VALUE_NESTING,
};

#[test]
fn nested_values_have_a_shared_depth_budget() {
    for (open, close) in [("(", ")"), ("T(", ")"), ("T((", "))")] {
        let per_layer = open.matches('(').count();
        let limit = MAX_VALUE_NESTING / per_layer;
        let nested =
            |n: usize| format!("{}1{}", open.repeat(n), close.repeat(n));
        assert!(nested(limit).parse::<Parameter>().is_ok());
        let invalid = nested(limit + 1);
        assert!(invalid.parse::<Parameter>().is_err());
        assert!(format!("ENTITY({invalid})").parse::<Record>().is_err());
    }
}

#[test]
fn anchor_aggregates_have_the_same_depth_budget() {
    let nested = |n: usize| format!("<a>={}1{};", "(".repeat(n), ")".repeat(n));
    assert!(nested(MAX_VALUE_NESTING).parse::<Anchor>().is_ok());
    assert!(nested(MAX_VALUE_NESTING + 1).parse::<Anchor>().is_err());
    assert!(nested(20_000).parse::<Anchor>().is_err());
}

#[test]
fn deeply_nested_and_unterminated_parameters_return_errors() {
    assert!("(".repeat(20_000).parse::<Parameter>().is_err());
    assert!("T(".repeat(20_000).parse::<Parameter>().is_err());
}
