//! Numeric domain predicates can wait for referenced values without copying
//! entities.
use step_p21::{error::Error, tables::TableInit};

step_p11_derive::inline_express!(
    r"
SCHEMA graph_numeric;
    TYPE count_type = INTEGER;
    END_TYPE;
    TYPE count_alias = count_type;
    END_TYPE;
    TYPE text_type = STRING;
    END_TYPE;
    TYPE bit_type = BINARY;
    END_TYPE;
    TYPE number_list = LIST [0:?] OF INTEGER;
    END_TYPE;
    TYPE broad_text = STRING;
    END_TYPE;
    ENTITY widths;
        text : STRING(LENGTH(marker)) FIXED;
        bits : BINARY(BLENGTH(signature)) FIXED;
        marker : text_type;
        signature : bit_type;
    END_ENTITY;
    ENTITY measured;
        numbers : LIST [SIZEOF(samples):SIZEOF(samples)] OF INTEGER;
        samples : number_list;
    END_ENTITY;
    ENTITY computed;
        items : LIST [0:limit] OF INTEGER;
        count_hint : count_alias;
        adjustment : count_type;
    DERIVE
        doubled : INTEGER := count_hint * 2;
        limit : INTEGER := doubled + adjustment;
    END_ENTITY;
    ENTITY precision_check;
        measure : REAL(precision_hint);
        precision_hint : count_type;
    END_ENTITY;
    ENTITY root;
        label : broad_text;
    END_ENTITY;
    ENTITY narrowed SUBTYPE OF (root);
        SELF\root.label : STRING(max_width) FIXED;
        max_width : count_type;
    END_ENTITY;
    ENTITY optional_bound;
        items : LIST [0:limit] OF INTEGER;
        limit : OPTIONAL count_type;
    END_ENTITY;
END_SCHEMA;
"
);
use graph_numeric::*;

#[test]
fn referenced_observations_use_the_wire_value_not_the_reference_id() {
    let good = r#"DATA; #1=WIDTHS('abc',"01F",#2,#3); #2=TEXT_TYPE('aé中'); #3=BIT_TYPE("020"); #4=MEASURED((1,2),#5); #5=NUMBER_LIST((4,5)); ENDSEC;"#;
    // Both binary literals are eight bits, and text length is Unicode scalar
    // count.
    let table: Tables = good.parse().unwrap();
    table.validate_references().unwrap();
    for invalid in [
        good.replace("'abc'", "'abcd'"),
        good.replace(r#""01F""#, r#""01""#),
        good.replace("MEASURED((1,2),#5)", "MEASURED((1),#5)"),
    ] {
        assert!(
            matches!(
                invalid.parse::<Tables>(),
                Err(Error::ReferencedNumericDomain { .. })
            ),
            "{invalid}"
        );
    }
}

#[test]
fn alias_chains_and_derived_arithmetic_survive_section_boundaries() {
    let mut table: Tables = "DATA; #1=COMPUTED((1,2,3,4,5),#2,#3); ENDSEC;"
        .parse()
        .unwrap();
    table
        .append_data_section(
            &"DATA; #2=COUNT_ALIAS(#4); #3=COUNT_TYPE(1); ENDSEC;"
                .parse()
                .unwrap(),
        )
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #4=COUNT_TYPE(1); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #4=COUNT_TYPE(2); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
    let reversed: Tables = "DATA; #4=COUNT_TYPE(2); #3=COUNT_TYPE(1); #2=COUNT_ALIAS(#4); #1=COMPUTED((1,2,3,4,5),#2,#3); ENDSEC;".parse().unwrap();
    assert_eq!(table, reversed);
}

#[test]
fn narrowed_referred_value_can_depend_on_another_referred_value() {
    for source in [
        "DATA; #1=NARROWED(#2,#3); #2=BROAD_TEXT('abc'); #3=COUNT_TYPE(3); ENDSEC;",
        "DATA; #3=COUNT_TYPE(3); #2=BROAD_TEXT('abc'); #1=(ROOT(#2) NARROWED(#3)); ENDSEC;",
    ] {
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
    }
    let mut table: Tables =
        "DATA; #1=NARROWED(#2,#3); #2=BROAD_TEXT('abc'); ENDSEC;"
            .parse()
            .unwrap();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #3=COUNT_TYPE(2); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    table
        .append_data_section(
            &"DATA; #3=COUNT_TYPE(3); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn precision_and_indeterminate_bounds_keep_their_existing_semantics() {
    let table: Tables = "DATA; #1=PRECISION_CHECK(1.,#2); #2=COUNT_TYPE(15); #3=OPTIONAL_BOUND((1,2,3),$); ENDSEC;".parse().unwrap();
    table.validate_references().unwrap();
    for required in [0, 16] {
        let source = format!(
            "DATA; #1=PRECISION_CHECK(1.,#2); #2=COUNT_TYPE({required}); ENDSEC;"
        );
        assert!(matches!(
            source.parse::<Tables>(),
            Err(Error::ReferencedNumericDomain { .. })
        ));
    }
}
