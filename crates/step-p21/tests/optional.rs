use serde::Deserialize;
use step_p21::ast::*;

#[test]
fn deserialize_optional() {
    let p = Parameter::NotProvided;
    let x: Option<i32> = Deserialize::deserialize(&p).unwrap();
    assert_eq!(x, None);

    let p = Parameter::Integer(3);
    let x: Option<i32> = Deserialize::deserialize(&p).unwrap();
    assert_eq!(x, Some(3));
}

#[test]
fn unset_and_derived_parameters_have_distinct_serde_meaning() {
    use step_p21::primitive::AttributeValue;
    let derived = Parameter::Omitted;
    assert!(Option::<i32>::deserialize(&derived).is_err());
    assert_eq!(
        AttributeValue::<Option<i32>>::deserialize(&derived).unwrap(),
        AttributeValue::Derived
    );
    assert_eq!(
        AttributeValue::<Option<i32>>::deserialize(&Parameter::NotProvided)
            .unwrap(),
        AttributeValue::Value(None)
    );
    assert_eq!(
        AttributeValue::<i32>::deserialize(&Parameter::Integer(3)).unwrap(),
        AttributeValue::Value(3)
    );
    assert!(
        AttributeValue::<i32>::deserialize(&Parameter::NotProvided).is_err()
    );
}
