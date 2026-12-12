//! A SELECT encodes its concrete alternative, not the path through SELECT
//! declarations.
use serde::Deserialize;
use step_p21::{
    ast::Record,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA selections;
    TYPE whole = SELECT (first_branch, second_branch);
    END_TYPE;
    TYPE first_branch = SELECT (amount, label, base);
    END_TYPE;
    TYPE second_branch = SELECT (label, renamed_branch, child, whole);
    END_TYPE;
    TYPE renamed_branch = first_branch;
    END_TYPE;
    TYPE amount = INTEGER;
    END_TYPE;
    TYPE label = STRING(3);
    END_TYPE;
    ENTITY base;
        n : INTEGER;
    END_ENTITY;
    ENTITY child SUBTYPE OF (base);
        m : INTEGER;
    END_ENTITY;
    ENTITY other_child SUBTYPE OF (base);
        x : INTEGER;
    END_ENTITY;
    ENTITY diamond SUBTYPE OF (child, other_child);
    END_ENTITY;
    ENTITY sample;
        choice : whole;
    END_ENTITY;
END_SCHEMA;
"
);
use selections::*;

#[test]
fn direct_nested_paths_deduplicate_and_aliases_keep_wire_identity() {
    let table: Tables = "DATA; #1=SAMPLE(AMOUNT(7)); #2=SAMPLE(LABEL('abc')); #3=SAMPLE(RENAMED_BRANCH(AMOUNT(8))); #4=SAMPLE(#5); #5=CHILD(1,2); ENDSEC;".parse().unwrap();
    let first = EntityTable::<SampleHolder>::get_owned(&table, 1).unwrap();
    assert_eq!(first.choice, Whole::Amount(Box::new(Amount(7))));
    let second = EntityTable::<SampleHolder>::get_owned(&table, 2).unwrap();
    assert_eq!(
        second.choice,
        Whole::Label(Box::new(Label("abc".to_owned())))
    );
    let third = EntityTable::<SampleHolder>::get_owned(&table, 3).unwrap();
    assert_eq!(
        third.choice,
        Whole::RenamedBranch(Box::new(RenamedBranch(FirstBranch::Amount(
            Box::new(Amount(8))
        ))))
    );
    let matches =
        EntityTable::<WholeHolder>::matching_holders(&table, 5).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].type_name, "CHILD");
    assert_eq!(
        EntityTable::<WholeHolder>::entity_ids(&table).collect::<Vec<_>>(),
        vec![5]
    );
    assert!(matches!(
        EntityTable::<SampleHolder>::get_owned(&table, 4)
            .unwrap()
            .choice,
        Whole::Child(_)
    ));
}

#[test]
fn typed_parameters_and_record_payloads_dispatch_the_same_alternative() {
    let record: Record = "LABEL('abc')".parse().unwrap();
    assert_eq!(
        WholeHolder::deserialize(&record).unwrap(),
        WholeHolder::Label(Box::new(LabelHolder("abc".to_owned())))
    );
    let record: Record = "RENAMED_BRANCH(AMOUNT(8))".parse().unwrap();
    let expected = Whole::RenamedBranch(Box::new(RenamedBranch(
        FirstBranch::Amount(Box::new(Amount(8))),
    )));
    let owned = step_p21::tables::IntoOwned::into_owned(
        WholeHolder::deserialize(&record).unwrap(),
        &Tables::default(),
    )
    .unwrap();
    assert_eq!(owned, expected);
}

#[test]
fn nonterminal_wrappers_and_invalid_leaf_domains_fail_atomically() {
    let mut table: Tables =
        "DATA; #1=SAMPLE(AMOUNT(1)); ENDSEC;".parse().unwrap();
    for invalid in [
        "FIRST_BRANCH(AMOUNT(2))",
        "WHOLE(LABEL('a'))",
        "LABEL('long')",
        "RENAMED_BRANCH(LABEL('long'))",
        "RENAMED_BRANCH(RENAMED_BRANCH(AMOUNT(3)))",
        "MISSING(1)",
        "7",
    ] {
        let section = format!(
            "DATA; #2=SAMPLE(AMOUNT(2)); #3=SAMPLE({invalid}); ENDSEC;"
        )
        .parse()
        .unwrap();
        assert!(table.append_data_section(&section).is_err(), "{invalid}");
        assert_eq!(table.sample_holders().len(), 1);
    }
}

#[test]
fn entity_alternatives_use_concrete_leaf_identity_even_across_inheritance_paths()
 {
    let table: Tables = "DATA; #1=DIAMOND(1,2,3); #2=(BASE(4) CHILD(5) OTHER_CHILD(6)); #3=SAMPLE(#2); ENDSEC;".parse().unwrap();
    let diamond =
        EntityTable::<WholeHolder>::matching_holders(&table, 1).unwrap();
    assert_eq!(diamond.len(), 1);
    assert_eq!(diamond[0].type_name, "DIAMOND");
    assert!(matches!(
        diamond[0].holder.as_ref(),
        WholeHolder::Diamond(_)
    ));
    let facets =
        EntityTable::<WholeHolder>::matching_holders(&table, 2).unwrap();
    assert_eq!(facets.len(), 2);
    assert!(
        facets.iter().any(|facet| matches!(
            facet.holder.as_ref(),
            WholeHolder::Child(_)
        ))
    );
    assert!(facets.iter().any(|facet| matches!(
        facet.holder.as_ref(),
        WholeHolder::OtherChild(_)
    )));
    let consumer = EntityTable::<SampleHolder>::get_holder(&table, 3)
        .unwrap()
        .unwrap();
    assert_eq!(consumer.choice.resolve_holders(&table).unwrap().len(), 2);
    assert!(EntityTable::<SampleHolder>::get_owned(&table, 3).is_err());
}
