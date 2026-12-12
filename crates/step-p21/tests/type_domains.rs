//! EXPRESS structural domains and defined values at the wire boundary.
use step_p21::{
    error::Error,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA domains;
    TYPE short_text = STRING(3);
    END_TYPE;
    TYPE numbers = LIST [2:3] OF INTEGER;
    END_TYPE;
    TYPE alias_numbers = numbers;
    END_TYPE;
    TYPE choice = SELECT (short_text, numbers);
    END_TYPE;
    ENTITY node;
        n : INTEGER;
    END_ENTITY;
    ENTITY variable_array;
        upper_index : INTEGER;
        values : ARRAY [0:upper_index] OF INTEGER;
    END_ENTITY;
    ENTITY sample;
        text : STRING(2) FIXED;
        numbers : alias_numbers;
        refs : SET [1:2] OF node;
        bag_values : BAG [1:3] OF INTEGER;
        array_values : ARRAY [-2:0] OF OPTIONAL UNIQUE INTEGER;
        nested : LIST [1:?] OF UNIQUE SET [1:2] OF NUMBER;
        selected : choice;
    END_ENTITY;
END_SCHEMA;
"
);
use domains::*;

const VALID: &str =
    "SAMPLE('ab',(1,2),(#1,#2),(1,1,2),(1,$,2),((1,2),(3)),SHORT_TEXT('xyz'))";

#[test]
fn aggregate_shapes_and_defined_values_are_decoded() {
    let source = format!(
        "DATA; #1=NODE(1); #2=NODE(1); #3={VALID}; #4=NUMBERS((4,5)); #5=ALIAS_NUMBERS(#4); ENDSEC;"
    );
    let table: Tables = source.parse().unwrap();
    let sample = EntityTable::<SampleHolder>::get_owned(&table, 3).unwrap();
    assert_eq!(sample.text, "ab");
    assert_eq!(sample.numbers, AliasNumbers(Numbers(vec![1, 2])));
    assert_eq!(sample.refs.len(), 2);
    assert_eq!(sample.bag_values, vec![1, 1, 2]);
    assert_eq!(sample.array_values, vec![Some(1), None, Some(2)]);
    assert_eq!(sample.nested, vec![vec![1.0, 2.0], vec![3.0]]);
    assert_eq!(
        sample.selected,
        Choice::ShortText(Box::new(ShortText("xyz".to_owned())))
    );
    assert_eq!(
        EntityTable::<AliasNumbersHolder>::get_owned(&table, 5).unwrap(),
        AliasNumbers(Numbers(vec![4, 5]))
    );
}

#[test]
fn malformed_domains_fail_atomically() {
    let mut table: Tables =
        "DATA; #1=NODE(1); #2=NODE(2); ENDSEC;".parse().unwrap();
    for invalid in [
        VALID.replace("'ab'", "'a'"),
        VALID.replace("'ab'", "'abc'"),
        VALID.replace(",(1,2),", ",(1),"),
        VALID.replace(",(1,2),", ",(1,2,3,4),"),
        VALID.replace("(#1,#2)", "(#1,#1)"),
        VALID.replace("(#1,#2)", "()"),
        VALID.replace("(1,1,2)", "(1,1,2,3)"),
        VALID.replace("(1,$,2)", "(1,2)"),
        VALID.replace("(1,$,2)", "(1,$,1)"),
        VALID.replace("((1,2),(3))", "((1,2),(2.0,1.0))"),
        VALID.replace("((1,2),(3))", "((1,1.0),(3))"),
        VALID.replace("SHORT_TEXT('xyz')", "SHORT_TEXT('abcd')"),
        VALID.replace("SHORT_TEXT('xyz')", "NUMBERS((1))"),
    ] {
        let section = format!("DATA; #4=NODE(4); #5={invalid}; ENDSEC;")
            .parse()
            .unwrap();
        assert!(
            matches!(
                table.append_data_section(&section),
                Err(Error::EntityAttribute { .. })
            ),
            "{invalid}"
        );
        assert_eq!(table.node_holders().len(), 2);
        assert!(table.sample_holders().is_empty());
    }
    assert!("DATA; #1=NUMBERS((1)); ENDSEC;".parse::<Tables>().is_err());
    assert!(
        "DATA; #1=SHORT_TEXT('abcd'); ENDSEC;"
            .parse::<Tables>()
            .is_err()
    );
}

#[test]
fn typed_select_aggregate_and_unicode_width_are_valid() {
    let source = format!(
        "DATA; #1=NODE(1); #2=NODE(2); #3={}; ENDSEC;",
        VALID
            .replace("'ab'", "'é中'")
            .replace("SHORT_TEXT('xyz')", "NUMBERS((9,10))")
    );
    let table: Tables = source.parse().unwrap();
    let sample = EntityTable::<SampleHolder>::get_owned(&table, 3).unwrap();
    assert_eq!(sample.text, "é中");
    assert_eq!(
        sample.selected,
        Choice::Numbers(Box::new(Numbers(vec![9, 10])))
    );
}

#[test]
fn dynamic_array_bounds_follow_the_declared_index() {
    let table: Tables = "DATA; #1=VARIABLE_ARRAY(2,(1,2,3)); ENDSEC;"
        .parse()
        .unwrap();
    assert_eq!(
        EntityTable::<VariableArrayHolder>::get_owned(&table, 1)
            .unwrap()
            .values,
        vec![1, 2, 3]
    );
    for invalid in [
        "VARIABLE_ARRAY(2,(1,2))",
        "VARIABLE_ARRAY(-1,())",
        "VARIABLE_ARRAY(0,(1,2))",
    ] {
        let result = format!("DATA; #1={invalid}; ENDSEC;").parse::<Tables>();
        assert!(
            matches!(result, Err(Error::EntityAttribute { .. })),
            "{invalid}"
        );
    }
}

#[test]
fn string_width_applies_after_control_directive_decoding() {
    let source = format!(
        "DATA; #1=NODE(1); #2=NODE(2); #3={}; ENDSEC;",
        VALID.replace("'ab'", r"'\X2\00E94E2D\X0\'")
    );
    let table: Tables = source.parse().unwrap();
    assert_eq!(
        EntityTable::<SampleHolder>::get_owned(&table, 3)
            .unwrap()
            .text,
        "é中"
    );
}
