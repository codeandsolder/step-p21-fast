//! Check the shared `TableInit` generator for positional maps and holder
//! variants.

use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::BuildHasherDefault,
};

use step_p21::{ast::Record, error::Error, tables::EntityTable};
use step_p21_derive::{Holder, TableInit};

#[derive(Debug, Clone, PartialEq, Eq, Holder)]
#[holder(table = PositionalTable)]
#[holder(eq)]
#[holder(field = 0)]
#[holder(generate_deserialize)]
pub struct Alpha {
    pub value: i64,
}

#[derive(Debug, Clone, PartialEq, Holder)]
#[holder(table = PositionalTable)]
#[holder(field = 1)]
#[holder(generate_deserialize)]
pub struct Beta {
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Holder)]
#[holder(table = PositionalTable)]
#[holder(field = 2)]
#[holder(generate_deserialize)]
pub struct Measurement(pub i64, pub f64);

#[derive(Default, TableInit)]
pub struct PositionalTable(
    pub HashMap<u64, AlphaHolder, BuildHasherDefault<DefaultHasher>>,
    pub HashMap<u64, BetaHolder>,
    pub HashMap<u64, MeasurementHolder>,
);

#[test]
fn positional_table_dispatch_and_reference_resolution() {
    let table: PositionalTable =
        "DATA; #1=ALPHA(10); #2=BETA(2.5); #3=MEASUREMENT(7,3.5); ENDSEC;"
            .parse()
            .expect("valid data section");
    assert_eq!(table.0.get(&1), Some(&AlphaHolder { value: 10 }));
    assert_eq!(table.1.get(&2), Some(&BetaHolder { value: 2.5 }));
    assert_eq!(table.2.get(&3), Some(&MeasurementHolder(7, 3.5)));
    assert_eq!(
        EntityTable::<AlphaHolder>::get_owned(&table, 1).expect("entity 1"),
        Alpha { value: 10 },
    );
    assert_eq!(
        EntityTable::<MeasurementHolder>::get_owned(&table, 3)
            .expect("entity 3"),
        Measurement(7, 3.5),
    );
}

#[test]
fn positional_table_reports_unknown_entities_without_panicking() {
    let result = "DATA; #1=GAMMA(1); ENDSEC;".parse::<PositionalTable>();
    assert!(matches!(result, Err(Error::UnknownEntityName { .. })));
}

#[test]
fn positional_table_rejects_complex_entities_with_an_error() {
    let result =
        "DATA; #1=(ALPHA(1) BETA(2.5)); ENDSEC;".parse::<PositionalTable>();
    assert!(matches!(result, Err(Error::UnsupportedComplexEntity(1))));
}

#[test]
fn named_and_tuple_visitors_report_truncated_sequences() {
    let named: Record = "ALPHA()".parse().expect("valid empty record");
    let tuple: Record =
        "MEASUREMENT(1)".parse().expect("valid truncated record");
    let named_error =
        <AlphaHolder as step_p21::serde::Deserialize>::deserialize(&named);
    let tuple_error =
        <MeasurementHolder as step_p21::serde::Deserialize>::deserialize(
            &tuple,
        );
    assert!(named_error.is_err());
    assert!(tuple_error.is_err());
}

#[test]
fn entity_ids_must_be_unique_across_distinct_table_fields() {
    // STEP instance identifiers are file-wide, not scoped to entity types.
    let result =
        "DATA; #1=ALPHA(10); #1=BETA(2.5); ENDSEC;".parse::<PositionalTable>();
    assert!(matches!(result, Err(Error::DuplicatedEntity(1))));
}

#[test]
fn entity_ids_must_be_unique_across_appended_sections() {
    use step_p21::{ast::DataSection, tables::TableInit};

    for duplicate_id in ["#1", "#0001"] {
        let mut table = PositionalTable::default();
        table
            .append_data_section(
                &"DATA; #1=ALPHA(10); ENDSEC;"
                    .parse::<DataSection>()
                    .unwrap(),
            )
            .unwrap();
        let duplicate = format!("DATA; {duplicate_id}=BETA(2.5); ENDSEC;")
            .parse::<DataSection>()
            .unwrap();
        assert!(matches!(
            table.append_data_section(&duplicate),
            Err(Error::DuplicatedEntity(1))
        ));
        assert_eq!(table.0.get(&1), Some(&AlphaHolder { value: 10 }));
        assert!(table.1.is_empty());
    }
}

#[derive(Default, TableInit)]
struct NamedTable {
    arbitrary_storage: HashMap<u64, AlphaHolder>,
    other_storage: HashMap<u64, BetaHolder>,
}

#[test]
fn failed_sections_leave_both_table_shapes_unchanged() {
    use step_p21::{ast::DataSection, tables::TableInit as _};
    let initial: DataSection = "DATA; #1=ALPHA(10); ENDSEC;".parse().unwrap();
    let mut positional = PositionalTable::from_data_section(&initial).unwrap();
    let mut named = NamedTable::from_data_section(&initial).unwrap();
    for invalid in [
        "DATA; #2=BETA(2.5); #1=ALPHA(20); ENDSEC;",
        "DATA; #2=BETA(2.5); #3=ALPHA(); ENDSEC;",
        "DATA; #2=BETA(2.5); #3=GAMMA(1); ENDSEC;",
        "DATA; #2=BETA(2.5); #3=(ALPHA(1) BETA(2.5)); ENDSEC;",
        "DATA; #2=BETA(2.5); #2=ALPHA(20); ENDSEC;",
    ] {
        let section = invalid.parse().unwrap();
        assert!(positional.append_data_section(&section).is_err());
        assert!(named.append_data_section(&section).is_err());
        assert_eq!(positional.0.len(), 1);
        assert_eq!(named.arbitrary_storage.len(), 1);
        assert_eq!(positional.0.get(&1), Some(&AlphaHolder { value: 10 }));
        assert_eq!(
            named.arbitrary_storage.get(&1),
            Some(&AlphaHolder { value: 10 })
        );
        assert!(positional.1.is_empty());
        assert!(named.other_storage.is_empty());
    }
    let valid = "DATA; #2=BETA(2.5); ENDSEC;".parse().unwrap();
    positional.append_data_section(&valid).unwrap();
    named.append_data_section(&valid).unwrap();
    assert_eq!(positional.1.get(&2), Some(&BetaHolder { value: 2.5 }));
    assert_eq!(
        named.other_storage.get(&2),
        Some(&BetaHolder { value: 2.5 })
    );
}

type AlphaMap = HashMap<u64, AlphaHolder>;

#[derive(Default, TableInit)]
struct AliasTable(AlphaMap, HashMap<u64, step_p21::as_holder!(Beta)>);

#[test]
fn tuple_dispatch_accepts_type_aliases_and_holder_macros() {
    let table: AliasTable =
        "DATA; #1=ALPHA(4); #2=BETA(5.5); ENDSEC;".parse().unwrap();
    assert_eq!(table.0.get(&1), Some(&AlphaHolder { value: 4 }));
    assert_eq!(table.1.get(&2), Some(&BetaHolder { value: 5.5 }));
}

#[derive(Default, TableInit)]
struct AmbiguousTable {
    first: AlphaMap,
    second: AlphaMap,
}

#[test]
fn duplicate_wire_names_are_rejected_before_hydration() {
    let result = "DATA; #1=ALPHA(4); ENDSEC;".parse::<AmbiguousTable>();
    assert!(matches!(result, Err(Error::DuplicateEntityName("ALPHA"))));
}
