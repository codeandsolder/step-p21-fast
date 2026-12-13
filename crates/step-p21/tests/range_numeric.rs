//! Numeric observations of inclusive STRING and BINARY ranges.
use step_p21::{error::Error, tables::TableInit};

step_p11_derive::inline_express!(
    r"
SCHEMA range_numeric;
    TYPE text_type = STRING;
    END_TYPE;
    TYPE bits_type = BINARY;
    END_TYPE;
    TYPE sequence_choice = SELECT (text_type,bits_type);
    END_TYPE;
    TYPE number_type = INTEGER;
    END_TYPE;
    ENTITY text_check;
        items : LIST [0:LENGTH(marker[first:last])] OF INTEGER;
        marker : text_type;
        first : INTEGER;
        last : INTEGER;
    END_ENTITY;
    ENTITY bit_check;
        items : LIST [0:BLENGTH(signature[first:last])] OF INTEGER;
        signature : bits_type;
        first : INTEGER;
        last : INTEGER;
    END_ENTITY;
    ENTITY nested_check;
        items : LIST [0:LENGTH(marker[2:4][first:last])] OF INTEGER;
        marker : text_type;
        first : INTEGER;
        last : INTEGER;
    END_ENTITY;
    ENTITY element_check;
        items : LIST [0:LENGTH(marker[first:last][2])] OF INTEGER;
        marker : text_type;
        first : INTEGER;
        last : INTEGER;
    END_ENTITY;
    ENTITY target;
        marker : sequence_choice;
        first : INTEGER;
        last : INTEGER;
    END_ENTITY;
    ENTITY remote_check;
        items : LIST [0:LENGTH(destination.marker[first:last])] OF INTEGER;
        destination : target;
        first : number_type;
        last : number_type;
    END_ENTITY;
    ENTITY optional_check;
        items : LIST [0:LENGTH(marker[first:last])] OF INTEGER;
        marker : OPTIONAL text_type;
        first : OPTIONAL INTEGER;
        last : INTEGER;
    END_ENTITY;
END_SCHEMA;
"
);
use range_numeric::*;

#[test]
fn ranges_are_inclusive_and_count_characters_or_bits() {
    for source in [
        "DATA; #1=TEXT_CHECK((1,2,3),'aé中😀z',2,4); ENDSEC;",
        r#"DATA; #1=BIT_CHECK((1,2,3),"15B",3,5); ENDSEC;"#,
        "DATA; #1=NESTED_CHECK((1,2),'aé中😀z',2,3); ENDSEC;",
    ] {
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        let invalid = source
            .replace("((1,2,3),", "((1,2,3,4),")
            .replace("((1,2),", "((1,2,3),");
        assert!(invalid.parse::<Tables>().is_err(), "{invalid}");
    }
}

#[test]
fn further_qualifiers_use_the_range_length_not_the_original_sequence() {
    let source = "DATA; #1=ELEMENT_CHECK((1),'abcdef',3,4); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert!(
        source
            .replace("((1),", "((1,2),")
            .parse::<Tables>()
            .is_err()
    );
    let table: Tables = "DATA; #1=ELEMENT_CHECK((1,2),'abcdef',3,3); ENDSEC;"
        .parse()
        .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn indeterminate_or_out_of_range_endpoints_propagate() {
    for source in [
        "DATA; #1=TEXT_CHECK((1,2,3),'abc',0,2); ENDSEC;",
        "DATA; #1=TEXT_CHECK((1,2,3),'abc',2,4); ENDSEC;",
        "DATA; #1=TEXT_CHECK((1,2,3),'abc',3,1); ENDSEC;",
        "DATA; #1=OPTIONAL_CHECK((1,2,3),$,1,2); ENDSEC;",
        "DATA; #1=OPTIONAL_CHECK((1,2,3),'abc',$,2); ENDSEC;",
    ] {
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
    }
}

#[test]
fn range_endpoints_are_lexical_and_references_are_atomic() {
    let mut table: Tables = "DATA; #1=REMOTE_CHECK((1,2,3),#2,#3,#4); ENDSEC;"
        .parse()
        .unwrap();
    table.append_data_section(&"DATA; #2=TARGET(#5,1,1); #3=NUMBER_TYPE(2); #4=NUMBER_TYPE(4); ENDSEC;".parse().unwrap()).unwrap();
    let before = table.clone();
    assert!(matches!(table.append_data_section(&"DATA; #5=TEXT_TYPE('abcdef'); #6=TEXT_CHECK((1,2),#5,1,1); ENDSEC;".parse().unwrap()), Err(Error::ReferencedNumericDomain { source_id: 6, .. })));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #5=TEXT_TYPE('aé中😀z'); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
    assert!(matches!("DATA; #1=REMOTE_CHECK((1,2,3,4),#2,#3,#4); #2=TARGET(TEXT_TYPE('abcdef'),1,1); #3=NUMBER_TYPE(2); #4=NUMBER_TYPE(4); ENDSEC;".parse::<Tables>(), Err(Error::ReferencedNumericDomain { source_id: 1, .. })));
}
