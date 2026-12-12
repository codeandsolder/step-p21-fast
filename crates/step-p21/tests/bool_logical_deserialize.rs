use serde::{Deserialize, de::DeserializeOwned};
use step_p21::{ast::*, primitive::*};

fn sub_deserialize<T>(param: &str, ans: &T) -> step_p21::error::Result<()>
where
    T: std::fmt::Debug + PartialEq + DeserializeOwned,
{
    let p = Parameter::Enumeration(param.to_string());
    let x: T = Deserialize::deserialize(&p)?;
    assert_eq!(&x, ans);
    Ok(())
}

#[test]
fn bool_deserialize() {
    sub_deserialize("T", &true).unwrap();
    sub_deserialize("TRUE", &true).unwrap();
    sub_deserialize("F", &false).unwrap();
    sub_deserialize("FALSE", &false).unwrap();

    let p = Parameter::Enumeration("UNKNOWN".to_string());
    assert!(bool::deserialize(&p).is_err());
}

#[test]
fn deserialize_logical() {
    sub_deserialize("T", &Logical::True).unwrap();
    sub_deserialize("TRUE", &Logical::True).unwrap();
    sub_deserialize("F", &Logical::False).unwrap();
    sub_deserialize("FALSE", &Logical::False).unwrap();
    sub_deserialize("U", &Logical::Unknown).unwrap();
    sub_deserialize("Unknown", &Logical::Unknown).unwrap();

    let p = Parameter::Enumeration("Q".to_string());
    assert!(Logical::deserialize(&p).is_err());
}
