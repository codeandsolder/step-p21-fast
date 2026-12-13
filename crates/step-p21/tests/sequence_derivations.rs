//! Derived sequence observations preserve actual value equality.
use std::fmt::Write as _;
use step_p21::{error::Error, tables::TableInit};

step_p11_derive::inline_express!(
    r"
SCHEMA sequence_derivations;
    CONSTANT
        prefix : STRING := 'a';
        joined : STRING := prefix + 'é中';
        bit_value : BINARY := %01 + %1;
        text_count : INTEGER := LENGTH(joined);
        bit_count : INTEGER := BLENGTH(bit_value);
    END_CONSTANT;
    ENTITY text_calc;
        items : LIST [0:LENGTH(combined)] OF INTEGER;
        marker : STRING;
        pick : INTEGER;
    DERIVE
        combined : STRING := prefix + selected;
        selected : STRING := marker[pick:pick+1];
    END_ENTITY;
    ENTITY bit_calc;
        items : LIST [0:BLENGTH(combined)] OF INTEGER;
        marker : BINARY;
    DERIVE
        combined : BINARY := %01 + marker[2:3];
    END_ENTITY;
    ENTITY root;
        marker : STRING;
        items : LIST [0:LENGTH(marker)] OF INTEGER;
    END_ENTITY;
    ENTITY left_facet SUBTYPE OF (root);
        left_value : STRING;
    DERIVE
        SELF\root.marker : STRING := left_value;
    END_ENTITY;
    ENTITY right_facet SUBTYPE OF (root);
        right_value : STRING;
    DERIVE
        SELF\root.marker : STRING := right_value;
    END_ENTITY;
    ENTITY bit_root;
        marker : BINARY;
        items : LIST [0:BLENGTH(marker)] OF INTEGER;
    END_ENTITY;
    ENTITY bit_left SUBTYPE OF (bit_root);
    DERIVE
        SELF\bit_root.marker : BINARY := %01 + %1;
    END_ENTITY;
    ENTITY bit_right SUBTYPE OF (bit_root);
        right_value : BINARY;
    DERIVE
        SELF\bit_root.marker : BINARY := right_value;
    END_ENTITY;
    ENTITY bit_concat SUBTYPE OF (bit_root);
        first_bits : BINARY;
        last_bits : BINARY;
    DERIVE
        SELF\bit_root.marker : BINARY := first_bits + last_bits;
    END_ENTITY;
    ENTITY bit_slice SUBTYPE OF (bit_root);
        input_bits : BINARY;
        first_position : INTEGER;
        last_position : INTEGER;
    DERIVE
        SELF\bit_root.marker : BINARY := input_bits[first_position:last_position];
    END_ENTITY;
    TYPE text_type = STRING;
    END_TYPE;
    ENTITY target;
        marker : text_type;
    DERIVE
        combined : STRING := marker + '!';
    END_ENTITY;
    ENTITY remote_check;
        items : LIST [0:LENGTH(combined[2:3])] OF INTEGER;
        destination : target;
    DERIVE
        combined : STRING := destination.combined;
    END_ENTITY;
    ENTITY constant_observation;
        text_items : LIST [text_count:text_count] OF INTEGER;
        bit_items : LIST [bit_count:bit_count] OF INTEGER;
    END_ENTITY;
    ENTITY direct_observation;
        items : LIST [0:LENGTH(marker + prefix)] OF INTEGER;
        marker : STRING;
    END_ENTITY;
    ENTITY direct_bits;
        items : LIST [0:BLENGTH(marker + %01)] OF INTEGER;
        marker : BINARY;
    END_ENTITY;
    ENTITY self_qualified;
        items : LIST [0:LENGTH(combined[1:LENGTH(combined)])] OF INTEGER;
        marker : STRING;
    DERIVE
        combined : STRING := marker + 'x';
    END_ENTITY;
    ENTITY qualifier_cycle;
        items : LIST [0:LENGTH(combined)] OF INTEGER;
        marker : STRING;
    DERIVE
        combined : STRING := marker[1:count_hint];
        count_hint : INTEGER := LENGTH(combined);
    END_ENTITY;
    ENTITY cyclic;
        items : LIST [0:LENGTH(a)] OF INTEGER;
    DERIVE
        a : STRING := b + 'x';
        b : STRING := a;
    END_ENTITY;
END_SCHEMA;
"
);
use sequence_derivations::*;

#[test]
fn actual_sequence_derivations_support_literals_concatenation_and_qualifiers() {
    for (source, invalid) in [
        (
            "DATA; #1=TEXT_CALC((1,2,3),'aé中z',2); ENDSEC;",
            "DATA; #1=TEXT_CALC((1,2,3,4),'aé中z',2); ENDSEC;",
        ),
        (
            r#"DATA; #1=BIT_CALC((1,2,3,4),"15"); ENDSEC;"#,
            r#"DATA; #1=BIT_CALC((1,2,3,4,5),"15"); ENDSEC;"#,
        ),
    ] {
        let table: Tables = source.parse().unwrap();
        table.validate_references().unwrap();
        assert!(invalid.parse::<Tables>().is_err(), "{invalid}");
    }
}

#[test]
fn same_length_text_derivations_must_reconcile_actual_values() {
    let source =
        "DATA; #1=(ROOT(*,(1,2)) LEFT_FACET('ab') RIGHT_FACET('ab')); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert!(
        source
            .replace("RIGHT_FACET('ab')", "RIGHT_FACET('cd')")
            .parse::<Tables>()
            .is_err()
    );
}

#[test]
fn binary_reconciliation_preserves_leading_zero_bits_and_bit_contents() {
    let source =
        r#"DATA; #1=(BIT_ROOT(*,(1,2,3)) BIT_LEFT() BIT_RIGHT("13")); ENDSEC;"#;
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert!(
        source
            .replace("\"13\"", "\"15\"")
            .parse::<Tables>()
            .is_err()
    );
}

#[test]
fn derived_sequence_graph_dependencies_resolve_atomically() {
    let mut table: Tables =
        "DATA; #1=REMOTE_CHECK((1,2),#2); ENDSEC;".parse().unwrap();
    table
        .append_data_section(&"DATA; #2=TARGET(#3); ENDSEC;".parse().unwrap())
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #3=TEXT_TYPE('ab'); #4=REMOTE_CHECK((1,2,3),#2); ENDSEC;"
                .parse()
                .unwrap()
        ),
        Err(Error::ReferencedNumericDomain { .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #3=TEXT_TYPE('ab'); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn sequence_derivation_cycles_are_rejected() {
    assert!("DATA; #1=CYCLIC((1)); ENDSEC;".parse::<Tables>().is_err());
}

#[test]
fn compound_sequence_expressions_are_usable_directly_in_bounds() {
    for (valid, invalid) in [
        (
            "DATA; #1=DIRECT_OBSERVATION((1,2,3),'é中'); ENDSEC;",
            "DATA; #1=DIRECT_OBSERVATION((1,2,3,4),'é中'); ENDSEC;",
        ),
        (
            r#"DATA; #1=DIRECT_BITS((1,2,3,4),"22"); ENDSEC;"#,
            r#"DATA; #1=DIRECT_BITS((1,2,3,4,5),"22"); ENDSEC;"#,
        ),
    ] {
        let table: Tables = valid.parse().unwrap();
        table.validate_references().unwrap();
        assert!(invalid.parse::<Tables>().is_err(), "{invalid}");
    }
}

// Independent wire encoding of a known small bit pattern, including leading
// zero bits. This does not use the implementation's packing or slicing API.
fn binary_literal(length: usize, value: u64) -> String {
    if length == 0 {
        return r#""0""#.to_owned();
    }
    let digits = length.div_ceil(4);
    let padding = digits * 4 - length;
    format!("\"{padding}{value:0digits$X}\"")
}

#[test]
fn packed_binary_concatenation_and_slicing_preserve_all_bit_alignments() {
    let mut source = String::from("DATA;");
    let mut id = 1;
    for left_len in 0..=17 {
        for right_len in 0..=17 {
            let left = 0x1_25a5 & ((1_u64 << left_len) - 1);
            let right = 0xd35b & ((1_u64 << right_len) - 1);
            let first = binary_literal(left_len, left);
            let last = binary_literal(right_len, right);
            let result = binary_literal(
                left_len + right_len,
                (left << right_len) | right,
            );
            write!(source, "#{id}=(BIT_ROOT(*,()) BIT_CONCAT({first},{last}) BIT_RIGHT({result}));").unwrap();
            id += 1;
        }
    }
    let bits = 0x1_25a5;
    let input = binary_literal(20, bits);
    for start in 0..20 {
        for count in 1..=20 - start {
            let expected =
                (bits >> (20 - start - count)) & ((1_u64 << count) - 1);
            let result = binary_literal(count, expected);
            write!(source, "#{id}=(BIT_ROOT(*,()) BIT_SLICE({input},{},{}) BIT_RIGHT({result}));", start+1, start+count).unwrap();
            id += 1;
        }
    }
    source.push_str("ENDSEC;");
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    let invalid = r#"DATA; #1=(BIT_ROOT(*,()) BIT_CONCAT("21","15") BIT_RIGHT("31")); ENDSEC;"#;
    assert!(invalid.parse::<Tables>().is_err());
}

#[test]
fn sequence_constants_fold_with_the_same_value_operations_as_runtime() {
    let source = "DATA; #1=CONSTANT_OBSERVATION((1,2,3),(1,2,3)); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert!(
        source
            .replace("((1,2,3),", "((1,2),")
            .parse::<Tables>()
            .is_err()
    );
    assert!(
        source
            .replace(",(1,2,3))", ",(1,2,3,4))")
            .parse::<Tables>()
            .is_err()
    );
}

#[test]
fn actual_derived_values_can_be_observed_by_their_own_qualifiers_without_a_cycle()
 {
    let source = "DATA; #1=SELF_QUALIFIED((1,2,3),'ab'); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert!(
        source
            .replace("((1,2,3),", "((1,2,3,4),")
            .parse::<Tables>()
            .is_err()
    );
    assert!(
        "DATA; #1=QUALIFIER_CYCLE((1),'ab'); ENDSEC;"
            .parse::<Tables>()
            .is_err()
    );
}
