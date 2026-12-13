//! Attribute-dependent domains read the complete entity's original wire slots.
use step_p21::{
    error::Error,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA dynamic_specs;
    CONSTANT margin : INTEGER := 2; END_CONSTANT;
    TYPE count_type = INTEGER;
    END_TYPE;
    ENTITY base;
        labels : LIST [1:count_hint+margin] OF STRING(count_hint);
        count_hint : count_type;
    END_ENTITY;
    ENTITY left_branch SUBTYPE OF (base);
        bits : BINARY (SELF\base.count_hint) FIXED;
    END_ENTITY;
    ENTITY right_branch SUBTYPE OF (base);
        weights : LIST [SIZEOF(labels):SIZEOF(labels)] OF NUMBER;
    END_ENTITY;
    ENTITY combined SUBTYPE OF (left_branch,right_branch);
        title : STRING (BLENGTH(bits) + LENGTH(marker)) FIXED;
        marker : STRING;
    END_ENTITY;
    ENTITY renamed_branch SUBTYPE OF (base);
        SELF\base.count_hint RENAMED length_hint : count_type;
        text : STRING (length_hint) FIXED;
        old_text : STRING (count_hint) FIXED;
    END_ENTITY;
    ENTITY optional_bound;
        values : LIST [0:limit] OF INTEGER;
        limit : OPTIONAL INTEGER;
    END_ENTITY;
    ENTITY mixed_math;
        values : LIST [0:ABS(n) + (factor DIV 2)] OF INTEGER;
        n : INTEGER;
        factor : REAL;
    END_ENTITY;
    ENTITY derived_bound;
        values : LIST [1:computed] OF INTEGER;
        DERIVE computed : INTEGER := 2;
    END_ENTITY;
    ENTITY unavailable;
        values : LIST [1:upper_limit] OF INTEGER;
        upper_limit : count_type;
    END_ENTITY;
    ENTITY arithmetic_error;
        values : LIST [0:10 DIV divisor] OF INTEGER;
        divisor : INTEGER;
    END_ENTITY;
END_SCHEMA;
"
);
use dynamic_specs::*;

const INTERNAL: &str = r#"COMBINED(('ab','c'),2,"21",(1.,2.),'aé中','中')"#;
const EXTERNAL: &str = r#"(RIGHT_BRANCH((1.,2.)) COMBINED('aé中','中') LEFT_BRANCH("21") BASE(('ab','c'),2))"#;

#[test]
fn both_mapping_formats_use_forward_and_inherited_slots() {
    let table: Tables = format!("DATA; #1={INTERNAL}; #2={EXTERNAL}; ENDSEC;")
        .parse()
        .unwrap();
    let first = EntityTable::<CombinedHolder>::get_owned(&table, 1).unwrap();
    let second = EntityTable::<CombinedHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.title, "aé中");
    assert_eq!(first.marker, "中");
    let table: Tables = "DATA; #1=RENAMED_BRANCH(('ab'),2,'xy','zz'); ENDSEC;"
        .parse()
        .unwrap();
    assert_eq!(
        EntityTable::<RenamedBranchHolder>::get_owned(&table, 1)
            .unwrap()
            .text,
        "xy"
    );
}

#[test]
fn dynamic_domains_fail_atomically_even_in_multileaf_instances() {
    let mut table: Tables =
        format!("DATA; #1={INTERNAL}; ENDSEC;").parse().unwrap();
    for invalid in [
        INTERNAL.replace("('ab','c')", "('abc','c')"),
        INTERNAL.replace("('ab','c'),2", "('ab','c'),1"),
        INTERNAL.replace(r#""21""#, r#""11""#),
        INTERNAL.replace("(1.,2.)", "(1.)"),
        EXTERNAL.replace("'aé中'", "'ab'"),
        r#"(BASE(('ab'),2) LEFT_BRANCH("21") RIGHT_BRANCH((1.,2.)))"#
            .to_owned(),
    ] {
        let section = format!("DATA; #2={INTERNAL}; #3={invalid}; ENDSEC;")
            .parse()
            .unwrap();
        assert!(table.append_data_section(&section).is_err(), "{invalid}");
        assert_eq!(table.combined_holders().len(), 1);
    }
    let table: Tables = r#"DATA; #1=(BASE(('ab'),2) LEFT_BRANCH("21") RIGHT_BRANCH((1.))); ENDSEC;"#.parse().unwrap();
    assert_eq!(
        EntityTable::<BaseAnyHolder>::matching_holders(&table, 1)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn dynamic_arithmetic_preserves_indeterminate_and_integer_semantics() {
    let table: Tables = "DATA; #1=OPTIONAL_BOUND((1,2,3),$); #2=MIXED_MATH((1,2,3,4),-2,4.9); ENDSEC;".parse().unwrap();
    assert_eq!(
        EntityTable::<OptionalBoundHolder>::get_owned(&table, 1)
            .unwrap()
            .values,
        vec![1, 2, 3]
    );
    assert_eq!(
        EntityTable::<MixedMathHolder>::get_owned(&table, 2)
            .unwrap()
            .values,
        vec![1, 2, 3, 4]
    );
    for invalid in [
        "OPTIONAL_BOUND((1,2,3),2)",
        "OPTIONAL_BOUND((),-1)",
        "MIXED_MATH((1,2,3,4,5),-2,4.9)",
        "ARITHMETIC_ERROR((),0)",
    ] {
        assert!(
            format!("DATA; #1={invalid}; ENDSEC;")
                .parse::<Tables>()
                .is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn derived_constant_bounds_are_evaluated() {
    let table: Tables =
        "DATA; #1=DERIVED_BOUND((1,2)); ENDSEC;".parse().unwrap();
    assert_eq!(
        EntityTable::<DerivedBoundHolder>::get_owned(&table, 1)
            .unwrap()
            .values,
        vec![1, 2]
    );
    assert!(
        "DATA; #1=DERIVED_BOUND((1,2,3)); ENDSEC;"
            .parse::<Tables>()
            .is_err()
    );
}

#[test]
fn referenced_bound_is_checked_when_its_target_arrives() {
    let table: Tables =
        "DATA; #1=UNAVAILABLE((1),#2); #2=COUNT_TYPE(2); ENDSEC;"
            .parse()
            .unwrap();
    table.validate_references().unwrap();
    let mut table: Tables =
        "DATA; #1=UNAVAILABLE((1,2),#2); ENDSEC;".parse().unwrap();
    assert!(matches!(
        table.validate_references(),
        Err(Error::DanglingReference { target: 2, .. })
    ));
    let before = table.clone();
    let invalid = "DATA; #2=COUNT_TYPE(1); ENDSEC;".parse().unwrap();
    assert!(matches!(
        table.append_data_section(&invalid),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #2=COUNT_TYPE(2); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}
