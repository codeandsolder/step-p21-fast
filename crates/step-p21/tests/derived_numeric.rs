//! Numeric derivations use logical identity and the complete instance layout.
use step_p21::{
    error::Error,
    primitive::AttributeValue,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA derivations;
    ENTITY root;
        cap : INTEGER;
        entries : LIST [0:cap] OF INTEGER;
    DERIVE
        adjusted : INTEGER := cap + 1;
    END_ENTITY;
    ENTITY producer SUBTYPE OF (root);
        hint : INTEGER;
    DERIVE
        SELF\root.cap : INTEGER := hint;
    END_ENTITY;
    ENTITY refined SUBTYPE OF (producer);
    DERIVE
        SELF\root.cap : INTEGER := hint + 1;
        SELF\root.adjusted : INTEGER := cap + 2;
    END_ENTITY;
    ENTITY observer SUBTYPE OF (root);
        labels : LIST [adjusted:adjusted] OF STRING(cap);
    END_ENTITY;
    ENTITY combined SUBTYPE OF (refined,observer);
    END_ENTITY;
    ENTITY alternate SUBTYPE OF (root);
    DERIVE
        SELF\root.cap : INTEGER := 9;
    END_ENTITY;
    ENTITY reconciled SUBTYPE OF (producer,alternate);
    DERIVE
        SELF\root.cap : INTEGER := hint + 2;
    END_ENTITY;
    ENTITY calculations;
        data : LIST [1:final_count] OF NUMBER;
        n : INTEGER;
        factor : REAL;
    DERIVE
        final_count : INTEGER := doubled + (scaled DIV 2);
        scaled : REAL := factor * 2;
        doubled : INTEGER := n * 2;
    END_ENTITY;
    ENTITY numeric_root;
        total : NUMBER;
        data : LIST [0:total MOD 2] OF INTEGER;
    END_ENTITY;
    ENTITY integral_branch SUBTYPE OF (numeric_root);
        n : INTEGER;
    DERIVE
        SELF\numeric_root.total : INTEGER := n;
    END_ENTITY;
    ENTITY real_branch SUBTYPE OF (numeric_root);
        x : REAL;
    DERIVE
        SELF\numeric_root.total : REAL := x;
    END_ENTITY;
    ENTITY cyclic;
        data : LIST [1:a] OF INTEGER;
    DERIVE
        a : INTEGER := b + 1;
        b : INTEGER := a + 1;
    END_ENTITY;
    ENTITY unsupported;
        data : LIST [0:computed] OF INTEGER;
    DERIVE
        computed : INTEGER := SIZEOF([1,2]);
    END_ENTITY;
END_SCHEMA;
"
);
use derivations::*;

#[test]
fn original_slots_and_most_specific_derived_values_coexist() {
    let source = "DATA; #1=ROOT(2,(1,2)); #2=PRODUCER(*,(1,2),2); #3=REFINED(*,(1,2,3),2); #4=COMBINED(*,(1,2,3),2,('a','ab','abc','b','c')); #5=(OBSERVER(('a','ab','abc','b','c')) ROOT(*,(1,2,3)) REFINED() COMBINED() PRODUCER(2)); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    assert_eq!(
        EntityTable::<RootHolder>::get_owned(&table, 1).unwrap().cap,
        AttributeValue::Value(2)
    );
    assert_eq!(
        EntityTable::<ProducerHolder>::get_owned(&table, 2)
            .unwrap()
            .root
            .cap,
        AttributeValue::Derived
    );
    assert_eq!(
        EntityTable::<RefinedHolder>::get_owned(&table, 3)
            .unwrap()
            .producer
            .root
            .entries,
        vec![1, 2, 3]
    );
    let first = EntityTable::<CombinedHolder>::get_owned(&table, 4).unwrap();
    let second = EntityTable::<CombinedHolder>::get_owned(&table, 5).unwrap();
    assert_eq!(first, second);
    assert_eq!(first.observer.labels.len(), 5);
}

#[test]
fn sibling_projection_uses_derivations_from_other_facets() {
    let source = "DATA; #1=(ROOT(*,(1,2,3)) PRODUCER(2) REFINED() OBSERVER(('a','ab','abc','b','c'))); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    assert_eq!(
        EntityTable::<ObserverHolder>::get_owned(&table, 1)
            .unwrap()
            .labels
            .len(),
        5
    );
    assert_eq!(
        EntityTable::<RefinedHolder>::get_owned(&table, 1)
            .unwrap()
            .producer
            .root
            .entries
            .len(),
        3
    );
    assert_eq!(
        EntityTable::<RootAnyHolder>::matching_holders(&table, 1)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn incomparable_overrides_are_not_chosen_by_iteration_order() {
    for record in [
        "(ROOT(*,(1)) PRODUCER(2) ALTERNATE())",
        "(ALTERNATE() PRODUCER(2) ROOT(*,(1)))",
    ] {
        let error = format!("DATA; #1={record}; ENDSEC;")
            .parse::<Tables>()
            .err()
            .unwrap();
        assert!(
            matches!(error, Error::EntityAttribute { source, .. } if matches!(*source, Error::AmbiguousDerivedAttribute(_)))
        );
    }
    // Independent redeclarations may agree. There is one logical value,
    // not one per branch.
    let table: Tables =
        "DATA; #1=(ROOT(*,(1,2,3)) PRODUCER(9) ALTERNATE()); ENDSEC;"
            .parse()
            .unwrap();
    assert_eq!(
        EntityTable::<ProducerHolder>::get_owned(&table, 1)
            .unwrap()
            .root
            .entries
            .len(),
        3
    );
    let table: Tables = "DATA; #1=RECONCILED(*,(1,2,3,4),2); ENDSEC;"
        .parse()
        .unwrap();
    assert_eq!(
        EntityTable::<ReconciledHolder>::get_owned(&table, 1)
            .unwrap()
            .producer
            .root
            .entries
            .len(),
        4
    );
}

#[test]
fn chained_derivations_and_errors_preserve_atomic_ingestion() {
    let mut table: Tables =
        "DATA; #1=CALCULATIONS((1,2,3,4,5,6),2,2.9); ENDSEC;"
            .parse()
            .unwrap();
    assert_eq!(
        EntityTable::<CalculationsHolder>::get_owned(&table, 1)
            .unwrap()
            .data
            .len(),
        6
    );
    let error = "DATA; #2=CYCLIC((1)); ENDSEC;"
        .parse::<Tables>()
        .err()
        .unwrap();
    assert!(
        matches!(error, Error::EntityAttribute { source, .. } if matches!(*source, Error::CyclicDerivedAttribute(_)))
    );
    let error = "DATA; #2=UNSUPPORTED((1)); ENDSEC;"
        .parse::<Tables>()
        .err()
        .unwrap();
    assert!(
        matches!(error, Error::EntityAttribute { source, .. } if matches!(*source, Error::UnsupportedDerivation(_)))
    );
    for invalid in [
        "REFINED(*,(1,2,3,4),2)",
        "COMBINED(*,(1,2,3),2,('a','b','c','d'))",
        "CALCULATIONS((1,2,3,4,5,6,7),2,2.9)",
        "CYCLIC((1))",
    ] {
        let section = format!("DATA; #2=ROOT(1,(1)); #3={invalid}; ENDSEC;")
            .parse()
            .unwrap();
        assert!(table.append_data_section(&section).is_err(), "{invalid}");
        assert!(table.root_holders().is_empty());
        assert_eq!(table.calculations_holders().len(), 1);
    }
}

#[test]
fn agreement_is_exact_across_integer_and_real_representations() {
    let source = "DATA; #1=(NUMERIC_ROOT(*,()) INTEGRAL_BRANCH(9007199254740992) REAL_BRANCH(9007199254740992.)); #2=(REAL_BRANCH(-0.) NUMERIC_ROOT(*,()) INTEGRAL_BRANCH(0)); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    assert_eq!(
        EntityTable::<NumericRootAnyHolder>::matching_holders(&table, 1)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        EntityTable::<NumericRootAnyHolder>::matching_holders(&table, 2)
            .unwrap()
            .len(),
        2
    );
    let error = "DATA; #1=(NUMERIC_ROOT(*,()) INTEGRAL_BRANCH(9007199254740993) REAL_BRANCH(9007199254740992.)); ENDSEC;".parse::<Tables>().err().unwrap();
    assert!(
        matches!(error, Error::EntityAttribute { source, .. } if matches!(*source, Error::AmbiguousDerivedAttribute(_)))
    );
}
