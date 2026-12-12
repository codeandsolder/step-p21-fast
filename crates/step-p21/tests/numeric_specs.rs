//! Numeric type specifications share one constant evaluator and retain domain
//! semantics.
use step_p21::{
    error::Error,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA numeric_specs;
    CONSTANT
        count_limit : INTEGER := base_count + 1;
        base_count : INTEGER := 2 ** 2;
        min_count : INTEGER := -7 DIV 3 + 4;
        max_count : INTEGER := 7 MOD -3 + 7;
        real_count : REAL := 7.9;
        fraction_count : INTEGER := (real_count - 0.1) DIV 2;
    END_CONSTANT;
    TYPE caption = STRING (count_limit) FIXED;
    END_TYPE;
    TYPE bits = BINARY ((count_limit + 1) DIV 2) FIXED;
    END_TYPE;
    TYPE measurement = REAL (count_limit + fraction_count);
    END_TYPE;
    TYPE excessive = REAL (16);
    END_TYPE;
    ENTITY sample;
        title : caption;
        flags : bits;
        measures : LIST [min_count:max_count] OF measurement;
        count_limit : INTEGER;
    END_ENTITY;
    ENTITY varying;
        count_limit : INTEGER;
        title : STRING(count_limit);
    END_ENTITY;
    ENTITY dynamic_precision;
        digits_required : INTEGER;
        measurement : REAL(digits_required);
    END_ENTITY;
    ENTITY wide;
        amount : excessive;
    END_ENTITY;
END_SCHEMA;
"
);
use numeric_specs::*;

const VALID: &str = r#"SAMPLE('abcde',"11",(1.23456789012345),7)"#;

#[test]
fn constants_and_arithmetic_determine_width_bounds_and_precision() {
    let table: Tables = format!("DATA; #1={VALID}; ENDSEC;").parse().unwrap();
    let value = EntityTable::<SampleHolder>::get_owned(&table, 1).unwrap();
    assert_eq!(value.title, Caption("abcde".to_owned()));
    assert_eq!(value.flags.0.bit_len(), 3);
    assert_eq!(value.measures, vec![Measurement(1.234_567_890_123_45)]);
    assert_eq!(value.count_limit, 7);
    // Precision describes the receiver's representation, not the lexical
    // length of the real token. Both spellings represent exactly one.
    for real in ["1.", "1.0000000000000000000", "1.0E0"] {
        let source = format!(
            "DATA; #1={}; ENDSEC;",
            VALID.replace("1.23456789012345", real)
        );
        let table: Tables = source.parse().unwrap();
        assert_eq!(
            EntityTable::<SampleHolder>::get_owned(&table, 1)
                .unwrap()
                .measures,
            vec![Measurement(1.0)]
        );
    }
}

#[test]
fn invalid_static_values_reject_the_entire_section() {
    let mut table: Tables =
        format!("DATA; #1={VALID}; ENDSEC;").parse().unwrap();
    for invalid in [
        VALID.replace("abcde", "abcd"),
        VALID.replace("abcde", "abcdef"),
        VALID.replace(r#""11""#, r#""21""#),
        VALID.replace("(1.23456789012345)", "()"),
        VALID.replace("(1.23456789012345)", "(1.,2.,3.,4.,5.,6.)"),
    ] {
        let section = format!("DATA; #2={VALID}; #3={invalid}; ENDSEC;")
            .parse()
            .unwrap();
        assert!(table.append_data_section(&section).is_err(), "{invalid}");
        assert_eq!(table.sample_holders().len(), 1);
    }
}

#[test]
fn attribute_dependent_specs_and_excessive_precision() {
    let table: Tables =
        "DATA; #1=VARYING(3,'abc'); #2=DYNAMIC_PRECISION(3,1.); ENDSEC;"
            .parse()
            .unwrap();
    assert_eq!(
        EntityTable::<VaryingHolder>::get_owned(&table, 1)
            .unwrap()
            .title,
        "abc"
    );
    assert_eq!(
        EntityTable::<DynamicPrecisionHolder>::get_owned(&table, 2)
            .unwrap()
            .measurement,
        1.0
    );
    for source in [
        "DATA; #1=VARYING(3,'abcd'); ENDSEC;",
        "DATA; #1=VARYING(0,''); ENDSEC;",
        "DATA; #1=DYNAMIC_PRECISION(0,1.); ENDSEC;",
    ] {
        assert!(source.parse::<Tables>().is_err(), "{source}");
    }
    for source in [
        "DATA; #1=WIDE(1.); ENDSEC;",
        "DATA; #1=DYNAMIC_PRECISION(16,1.); ENDSEC;",
    ] {
        let error = source.parse::<Tables>().err().unwrap();
        assert!(
            matches!(error, Error::EntityAttribute { source, .. } if matches!(*source, Error::UnsupportedRealPrecision { required: 16, supported: 15 }))
        );
    }
}
