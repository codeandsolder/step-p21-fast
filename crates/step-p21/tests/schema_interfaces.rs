//! Imported constants retain declaration identity and lexical scope.
use step_p21::tables::EntityTable;

step_p11_derive::inline_express!(
    r"
    SCHEMA consumer;
        REFERENCE FROM origin (total AS imported_total, other AS imported_other);
        CONSTANT
            base : INTEGER := 2;
            total : INTEGER := base + imported_total + imported_other;
        END_CONSTANT;
        TYPE caption = STRING (total) FIXED; END_TYPE;
        ENTITY sample;
            title : caption;
            base : INTEGER;
            dynamic : STRING(base) FIXED;
        END_ENTITY;
    END_SCHEMA;
    SCHEMA origin;
        REFERENCE FROM third (base AS foreign_base, scalar AS foreign_scalar);
        CONSTANT
            base : INTEGER := 5;
            total : INTEGER := base + 1;
            other : foreign_scalar := foreign_base;
        END_CONSTANT;
    END_SCHEMA;
    SCHEMA third;
        CONSTANT base : scalar := 3; END_CONSTANT;
        TYPE scalar = INTEGER; END_TYPE;
    END_SCHEMA;
"
);

#[test]
fn imported_constants_are_evaluated_in_the_defining_schema() {
    use consumer::*;
    let table: Tables = "DATA; #1=SAMPLE('123456789ab',3,'abc'); ENDSEC;"
        .parse()
        .unwrap();
    let value = EntityTable::<SampleHolder>::get_owned(&table, 1).unwrap();
    assert_eq!(value.title, Caption("123456789ab".to_owned()));
    for invalid in [
        "DATA; #1=SAMPLE('123456789a',3,'abc'); ENDSEC;",
        "DATA; #1=SAMPLE('123456789ab',3,'ab'); ENDSEC;",
    ] {
        assert!(invalid.parse::<Tables>().is_err(), "{invalid}");
    }
}
