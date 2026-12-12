//! Test ISO 10303-21 mapping at the schema-generated table boundary.
use step_p21::{
    ast::{DataSection, Record, SubSuperRecord},
    error::Error,
    tables::{EntityHolder, EntityTable, Holder, TableInit},
};

step_p11_derive::inline_express!(
    r"
    SCHEMA mapping;
      ENTITY root;
        tag : INTEGER;
      END_ENTITY;
      ENTITY left SUBTYPE OF (root);
        label : STRING;
      END_ENTITY;
      ENTITY right SUBTYPE OF (root);
        flag : BOOLEAN;
      END_ENTITY;
      ENTITY empty SUBTYPE OF (root);
      END_ENTITY;
      ENTITY leaf SUBTYPE OF (right,left,empty);
        values : LIST [1:?] OF INTEGER;
        maybe : OPTIONAL REAL;
      END_ENTITY;
      ENTITY consumer;
        target : leaf;
      END_ENTITY;
    END_SCHEMA;
    "
);
use mapping::*;

fn expected() -> Leaf {
    Leaf {
        right: Right {
            root: Root { tag: 42 },
            flag: true,
        },
        left: Left {
            root: Root { tag: 42 },
            label: "left".to_owned(),
        },
        empty: Empty {
            root: Root { tag: 42 },
        },
        values: vec![1, 2, 3],
        maybe: None,
    }
}

#[test]
fn diamond_inheritance_consumes_shared_ancestor_once_in_declared_order() {
    let record: Record = "LEAF(42,.T.,'left',(1,2,3),$)".parse().unwrap();
    let holder = LeafHolder::decode_record(&record).unwrap();
    assert_eq!(holder.right.root, RootHolder { tag: 42 });
    assert_eq!(holder.left.root, holder.right.root);
    assert_eq!(holder.empty.root, holder.right.root);
    let table: Tables =
        "DATA; #1=LEAF(42,.T.,'left',(1,2,3),$); #2=CONSUMER(#1); ENDSEC;"
            .parse()
            .unwrap();
    assert_eq!(
        EntityTable::<LeafHolder>::get_owned(&table, 1).unwrap(),
        expected()
    );
    assert_eq!(
        EntityTable::<ConsumerHolder>::get_owned(&table, 2)
            .unwrap()
            .target,
        expected()
    );
    assert!(table.root_holders().is_empty());
}

#[test]
fn external_mapping_is_independent_of_partial_record_order() {
    for components in [
        "(EMPTY() LEAF((1,2,3),$) LEFT('left') RIGHT(.T.) ROOT(42))",
        "(ROOT(42) RIGHT(.T.) LEFT('left') LEAF((1,2,3),$) EMPTY())",
    ] {
        let record: SubSuperRecord = components.parse().unwrap();
        let holder = LeafHolder::decode_external(&record).unwrap();
        assert_eq!(holder.right.root, RootHolder { tag: 42 });
        let source = format!("DATA; #1={components}; #2=CONSUMER(#1); ENDSEC;");
        let table: Tables = source.parse().unwrap();
        assert_eq!(
            EntityTable::<LeafHolder>::get_owned(&table, 1).unwrap(),
            expected()
        );
        assert_eq!(
            EntityTable::<ConsumerHolder>::get_owned(&table, 2)
                .unwrap()
                .target,
            expected()
        );
        assert!(table.root_holders().is_empty());
    }
}

#[test]
fn malformed_records_report_context_and_rollback_the_section() {
    let mut table: Tables = "DATA; #1=ROOT(4); ENDSEC;".parse().unwrap();
    for invalid in [
        "#3=LEAF(42,.T.,'left',(1,2,3));",
        "#3=LEAF(42,.T.,'left',(1,2,3),$,8);",
        "#3=LEAF(42,'not boolean','left',(1,2,3),$);",
        "#3=(EMPTY() LEAF((1,2,3),$) LEFT('left') RIGHT(.T.));",
        "#3=(EMPTY() LEAF((1,2,3),$) LEFT('left') RIGHT(.T.) ROOT(42) ROOT(43));",
        "#3=(EMPTY() LEAF((1,2,3),$) LEFT('left') RIGHT(.T.) ROOT(42) UNKNOWN());",
        "#3=(EMPTY() LEAF((1,2,3),$) LEFT('left') RIGHT(.T.) ROOT(42,43));",
        "#1=(ROOT(7));",
    ] {
        let section: DataSection =
            format!("DATA; #2=ROOT(2); {invalid} ENDSEC;")
                .parse()
                .unwrap();
        assert!(table.append_data_section(&section).is_err(), "{invalid}");
        assert_eq!(table.root_holders().len(), 1);
        assert!(table.leaf_holders().is_empty());
    }
    let record: Record = "LEAF(42,'wrong','left',(1,2,3),$)".parse().unwrap();
    assert!(matches!(
        LeafHolder::decode_record(&record),
        Err(Error::EntityAttribute {
            entity: "RIGHT",
            index: 0,
            ..
        })
    ));
}

#[test]
fn multi_leaf_complex_instances_have_one_identity_and_all_leaf_projections() {
    let source = "DATA; #1=(LEFT('left') RIGHT(.T.) ROOT(42)); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    let complex = table.complex_instances().unwrap();
    assert_eq!(complex.ids().collect::<Vec<_>>(), vec![1]);
    let instance = complex.get(1).unwrap();
    assert_eq!(instance.leaves(), &["LEFT", "RIGHT"]);
    assert_eq!(instance.record().0.len(), 3);
    assert!(table.root_holders().is_empty());
    assert!(table.left_holders().is_empty());
    assert!(table.right_holders().is_empty());
    assert_eq!(
        EntityTable::<LeftHolder>::get_holder(&table, 1)
            .unwrap()
            .unwrap()
            .label,
        "left"
    );
    assert!(
        EntityTable::<RightHolder>::get_holder(&table, 1)
            .unwrap()
            .unwrap()
            .flag
    );
    assert_eq!(
        EntityTable::<RootAnyHolder>::entity_ids(&table).collect::<Vec<_>>(),
        vec![1]
    );
    let matches =
        EntityTable::<RootAnyHolder>::matching_holders(&table, 1).unwrap();
    assert_eq!(
        matches
            .iter()
            .map(|matched| matched.type_name)
            .collect::<Vec<_>>(),
        vec!["LEFT", "RIGHT"]
    );
    assert!(matches!(
        EntityTable::<RootAnyHolder>::get_owned(&table, 1),
        Err(Error::AmbiguousEntityProjection { id: 1, .. })
    ));
    assert_eq!(
        EntityTable::<LeftHolder>::get_owned(&table, 1)
            .unwrap()
            .root,
        Root { tag: 42 }
    );
}

#[test]
fn complex_identity_is_unique_across_sections_and_rolls_back() {
    let mut table: Tables =
        "DATA; #1=(LEFT('left') RIGHT(.T.) ROOT(42)); ENDSEC;"
            .parse()
            .unwrap();
    for invalid in [
        "#2=ROOT(4); #1=ROOT(5);",
        "#2=ROOT(4); #1=(LEFT('other') RIGHT(.T.) ROOT(7));",
        "#2=ROOT(4); #3=(LEFT(12) RIGHT(.T.) ROOT(7));",
        "#2=ROOT(4); #3=(LEFT('other') RIGHT(.T.));",
        "#2=ROOT(4); #3=(ROOT(7) CONSUMER(#1));",
    ] {
        let section = format!("DATA; {invalid} ENDSEC;").parse().unwrap();
        assert!(table.append_data_section(&section).is_err(), "{invalid}");
        assert!(table.root_holders().is_empty());
        assert_eq!(
            table.complex_instances().unwrap().ids().collect::<Vec<_>>(),
            vec![1]
        );
    }
    let valid =
        "DATA; #2=ROOT(4); #3=(LEFT('other') RIGHT(.F.) ROOT(7)); ENDSEC;"
            .parse()
            .unwrap();
    table.append_data_section(&valid).unwrap();
    assert_eq!(table.root_holders().len(), 1);
    let mut ids: Vec<_> =
        EntityTable::<RootAnyHolder>::entity_ids(&table).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![1, 2, 3]);
}

#[test]
fn polymorphic_iteration_deduplicates_diamond_paths_and_matches_lookup() {
    let table: Tables =
        "DATA; #1=LEAF(42,.T.,'left',(1,2,3),$); #2=ROOT(7); ENDSEC;"
            .parse()
            .unwrap();
    let mut ids: Vec<_> =
        EntityTable::<RootAnyHolder>::entity_ids(&table).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![1, 2]);
    let values: Vec<_> = EntityTable::<RootAnyHolder>::owned_iter(&table)
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(values.len(), 2);
    for id in ids {
        let expected =
            EntityTable::<RootAnyHolder>::get_owned(&table, id).unwrap();
        assert_eq!(
            values.iter().filter(|value| **value == expected).count(),
            1
        );
    }
}
