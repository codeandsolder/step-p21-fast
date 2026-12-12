//! Original explicit slots survive redeclarations, including omitted values.
use step_p21::{
    error::Error,
    primitive::AttributeValue,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA mapping;
    ENTITY leaf SUBTYPE OF (specialized);
    DERIVE
        SELF\specialized.measure : INTEGER := 3;
        SELF\base.target : item := item(7);
    END_ENTITY;
    ENTITY specialized SUBTYPE OF (base);
        SELF\base.amount RENAMED measure : INTEGER;
        extra : STRING;
    END_ENTITY;
    ENTITY item;
        id : INTEGER;
    END_ENTITY;
    ENTITY base;
        amount : NUMBER;
        target : OPTIONAL item;
        label : OPTIONAL STRING;
    END_ENTITY;
    ENTITY sibling SUBTYPE OF (base);
        flag : BOOLEAN;
    END_ENTITY;
    ENTITY descendant SUBTYPE OF (leaf, sibling);
    END_ENTITY;
    ENTITY plain_derived SUBTYPE OF (base);
    DERIVE
        local_value : INTEGER := 7;
    END_ENTITY;
END_SCHEMA;
"
);
use mapping::*;

#[test]
fn original_mapping_types_and_slots_are_preserved() {
    let table: Tables = "DATA; #1=ITEM(7); #2=BASE(1.5,#1,$); #3=SPECIALIZED(3.0,$,'label','extra'); #4=PLAIN_DERIVED(2.0,$,$); ENDSEC;".parse().unwrap();
    let base = EntityTable::<BaseHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(base.amount, AttributeValue::Value(1.5));
    assert_eq!(base.target, AttributeValue::Value(Some(Item { id: 7 })));
    assert_eq!(base.label, None);
    let specialized =
        EntityTable::<SpecializedHolder>::get_owned(&table, 3).unwrap();
    assert_eq!(specialized.base.amount, AttributeValue::Value(3.0));
    assert_eq!(specialized.base.target, AttributeValue::Value(None));
    assert_eq!(specialized.extra, "extra");
    let plain =
        EntityTable::<PlainDerivedHolder>::get_owned(&table, 4).unwrap();
    assert_eq!(plain.base.amount, AttributeValue::Value(2.0));
}

#[test]
fn derived_markers_are_inherited_and_shared_across_leaf_projections() {
    let table: Tables = "DATA; #1=LEAF(*,*,$,'a'); #2=DESCENDANT(*,*,'b','c',.T.); #3=(BASE(*,*,$) LEAF() SPECIALIZED('d') SIBLING(.F.)); ENDSEC;".parse().unwrap();
    let leaf = EntityTable::<LeafHolder>::get_owned(&table, 1).unwrap();
    assert_eq!(leaf.specialized.base.amount, AttributeValue::Derived);
    assert_eq!(leaf.specialized.base.target, AttributeValue::Derived);
    let diamond =
        EntityTable::<DescendantHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(diamond.leaf.specialized.base, diamond.sibling.base);
    let sibling = EntityTable::<SiblingHolder>::get_owned(&table, 3).unwrap();
    assert_eq!(sibling.base.amount, AttributeValue::Derived);
    assert_eq!(sibling.base.target, AttributeValue::Derived);
    assert!(!sibling.flag);
    assert_eq!(
        table
            .complex_instances()
            .unwrap()
            .get(3)
            .unwrap()
            .derived_slots()
            .len(),
        2
    );
}

#[test]
fn stars_and_unset_values_are_not_interchangeable() {
    let mut table: Tables = "DATA; #1=BASE(1.0,$,$); ENDSEC;".parse().unwrap();
    for invalid in [
        "BASE(*,$,$)",
        "BASE(1.0,*,$)",
        "BASE(1.0,$,*)",
        "LEAF(1.0,*,$,'x')",
        "LEAF(*,$,$,'x')",
        "(BASE(*,$,$) LEAF() SPECIALIZED('x') SIBLING(.T.))",
    ] {
        let section = format!("DATA; #2=ITEM(2); #3={invalid}; ENDSEC;")
            .parse()
            .unwrap();
        assert!(
            matches!(
                table.append_data_section(&section),
                Err(Error::DerivedMarkerMismatch { .. })
            ),
            "{invalid}"
        );
        assert!(table.item_holders().is_empty());
        assert_eq!(table.base_holders().len(), 1);
    }
    let duplicate =
        "DATA; #4=SPECIALIZED(1.0,$,$,2,'extra'); ENDSEC;".parse::<Tables>();
    assert!(duplicate.is_err());
}
