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
    sub_deserialize("F", &false).unwrap();

    let p = Parameter::Enumeration("UNKNOWN".to_string());
    assert!(bool::deserialize(&p).is_err());
}

#[test]
fn deserialize_logical() {
    sub_deserialize("T", &Logical::True).unwrap();
    sub_deserialize("F", &Logical::False).unwrap();
    sub_deserialize("U", &Logical::Unknown).unwrap();

    let p = Parameter::Enumeration("Q".to_string());
    assert!(Logical::deserialize(&p).is_err());
}

#[test]
fn boolean_and_logical_values_use_canonical_wire_labels() {
    use serde::Serialize;
    #[derive(Serialize)]
    struct Values {
        flag: bool,
        logical: Logical,
    }
    for (flag, logical, wire) in [
        (true, Logical::Unknown, "VALUES(.T.,.U.)"),
        (false, Logical::True, "VALUES(.F.,.T.)"),
        (true, Logical::False, "VALUES(.T.,.F.)"),
    ] {
        assert_eq!(
            step_p21::ast::ser::to_record(&Values { flag, logical }).unwrap(),
            wire.parse().unwrap()
        );
    }
    for label in ["TRUE", "FALSE", "UNKNOWN", "T_", "F_", "U_"] {
        let p = Parameter::Enumeration(label.to_owned());
        assert!(bool::deserialize(&p).is_err());
        assert!(Logical::deserialize(&p).is_err());
    }
}
