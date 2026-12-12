//! EXPRESS labels are exact wire identities, independent of Rust inflection.
use serde::{Deserialize, Serialize};
use step_p21::{
    ast::{Parameter, Record, ser::to_record},
    tables::EntityTable,
};

step_p11_derive::inline_express!(
    r"
SCHEMA labels;
    TYPE style = ENUMERATION OF (a1, a_1, a__1, b_, b, a1_variant2);
    END_TYPE;
    TYPE alternate = ENUMERATION OF (a1);
    END_TYPE;
    TYPE selection = SELECT (style, alternate);
    END_TYPE;
    ENTITY sample;
        chosen_style : style;
        selected : selection;
        distinct_values : SET [1:?] OF style;
    END_ENTITY;
END_SCHEMA;
"
);
use labels::*;

#[derive(Serialize)]
struct WireValue<'a> {
    value: &'a Style,
}

#[test]
fn labels_survive_rust_name_collisions_and_roundtrip_exactly() {
    let labels = ["A1", "A_1", "A__1", "B_", "B", "A1_VARIANT2"];
    let mut decoded = Vec::new();
    for label in labels {
        let parameter: Parameter = format!(".{label}.").parse().unwrap();
        let value = Style::deserialize(&parameter).unwrap();
        assert!(!decoded.contains(&value), "{label}");
        assert_eq!(
            to_record(&WireValue { value: &value }).unwrap().parameter,
            Parameter::List(vec![parameter])
        );
        decoded.push(value);
    }
    for invalid in [".A___1.", ".B__.", ".A1VARIANT2."] {
        assert!(
            Style::deserialize(&invalid.parse::<Parameter>().unwrap()).is_err()
        );
    }
}

#[test]
fn select_enumerations_keep_declaring_type_and_parameter_shape() {
    let table: Tables = "DATA; #1=SAMPLE(.A1.,STYLE(.A_1.),(.A1.,.A_1.,.A__1.)); #2=SAMPLE(.B_.,ALTERNATE(.A1.),(.B_.,.B.)); ENDSEC;".parse().unwrap();
    let first = EntityTable::<SampleHolder>::get_owned(&table, 1).unwrap();
    assert_eq!(first.distinct_values.len(), 3);
    assert_eq!(
        first.selected,
        Selection::Style(
            Style::deserialize(&".A_1.".parse::<Parameter>().unwrap()).unwrap()
        )
    );
    let record: Record = "ALTERNATE(.A1.)".parse().unwrap();
    assert_eq!(
        SelectionHolder::deserialize(&record).unwrap(),
        SelectionHolder::Alternate(Alternate::A1)
    );
    let second = EntityTable::<SampleHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(second.selected, Selection::Alternate(Alternate::A1));
    for invalid in [
        "SAMPLE(.A___1.,STYLE(.A1.),(.A1.))",
        "SAMPLE(.A1.,ALTERNATE(.A_1.),(.A1.))",
        "SAMPLE(.A1.,STYLE(.A1.),(.A1.,.A1.))",
    ] {
        assert!(
            format!("DATA; #1={invalid}; ENDSEC;")
                .parse::<Tables>()
                .is_err(),
            "{invalid}"
        );
    }
}
