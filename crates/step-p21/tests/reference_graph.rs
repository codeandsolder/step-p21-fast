//! Graph validation checks actual record identities without expanding edges.
use step_p21::{
    error::Error,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA reference_graph;
    ENTITY node;
        links : LIST [0:?] OF node;
    END_ENTITY;
    ENTITY left_branch SUBTYPE OF (node);
    END_ENTITY;
    ENTITY right_branch SUBTYPE OF (node);
    END_ENTITY;
    ENTITY combined SUBTYPE OF (left_branch,right_branch);
    END_ENTITY;
    ENTITY other;
        n : INTEGER;
    END_ENTITY;
    TYPE label = STRING;
    END_TYPE;
    TYPE label_alias = label;
    END_TYPE;
    TYPE choice = SELECT (node,other,label);
    END_TYPE;
    TYPE restricted_choice = SELECT (left_branch,label);
    END_TYPE;
    TYPE links_type = LIST [0:?] OF node;
    END_TYPE;
    ENTITY consumer;
        target : node;
        selected : choice;
        labels : LIST [0:?] OF label;
        nested : LIST [0:?] OF LIST [0:?] OF node;
    END_ENTITY;
    ENTITY narrow_consumer SUBTYPE OF (consumer);
        SELF\consumer.target : left_branch;
        SELF\consumer.selected : restricted_choice;
        SELF\consumer.nested : LIST [0:?] OF LIST [0:?] OF left_branch;
    END_ENTITY;
    ENTITY sibling_consumer SUBTYPE OF (consumer);
        SELF\consumer.target : right_branch;
    END_ENTITY;
    ENTITY wrapper;
        values : links_type;
    END_ENTITY;
END_SCHEMA;
"
);
use reference_graph::*;

#[test]
fn forward_edges_and_cycles_are_valid_without_owned_materialization() {
    let source = "DATA; #1=CONSUMER(#2,#2,(#3),((#2))); #2=LEFT_BRANCH((#2,#4)); #3=LABEL('x'); #4=RIGHT_BRANCH((#2)); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert_eq!(table.reference_index().unwrap().pending_count(), 0);
    assert!(matches!(
        EntityTable::<ConsumerHolder>::get_owned(&table, 1),
        Err(Error::CyclicEntityReference(2))
    ));
    let holder = EntityTable::<ConsumerHolder>::get_holder(&table, 1)
        .unwrap()
        .unwrap();
    assert_eq!(holder.target.resolve_holders(&table).unwrap().len(), 1);
}

#[test]
fn later_sections_resolve_pending_edges_atomically() {
    let mut table: Tables =
        "DATA; #1=NARROW_CONSUMER(#2,#2,(),((#2))); ENDSEC;"
            .parse()
            .unwrap();
    let pending = table.reference_index().unwrap().pending_count();
    assert!(pending > 0);
    assert!(matches!(
        table.validate_references(),
        Err(Error::DanglingReference {
            source_id: 1,
            target: 2,
            ..
        })
    ));
    let invalid = "DATA; #2=RIGHT_BRANCH(()); #3=OTHER(3); ENDSEC;"
        .parse()
        .unwrap();
    assert!(matches!(
        table.append_data_section(&invalid),
        Err(Error::ReferenceTargetMismatch {
            source_id: 1,
            target: 2,
            ..
        })
    ));
    assert!(table.right_branch_holders().is_empty());
    assert!(table.other_holders().is_empty());
    assert_eq!(table.reference_index().unwrap().pending_count(), pending);
    let valid = "DATA; #2=LEFT_BRANCH((#1)); ENDSEC;".parse().unwrap();
    // The target's own edge is invalid as well: #1 is not a node.
    assert!(matches!(
        table.append_data_section(&valid),
        Err(Error::ReferenceTargetMismatch {
            source_id: 2,
            target: 1,
            ..
        })
    ));
    let valid = "DATA; #2=LEFT_BRANCH((#2)); ENDSEC;".parse().unwrap();
    table.append_data_section(&valid).unwrap();
    table.validate_references().unwrap();
}

#[test]
fn nested_and_selected_reference_types_are_checked() {
    for record in [
        "CONSUMER(#2,#3,(),())",
        "CONSUMER(#3,#2,(#4),())",
        "CONSUMER(#3,#2,(),((#2)))",
        "NARROW_CONSUMER(#3,#2,(),())",
        "NARROW_CONSUMER(#3,#3,(),((#5)))",
    ] {
        let source = format!(
            "DATA; #1={record}; #2=OTHER(2); #3=LEFT_BRANCH(()); #4=OTHER(4); #5=RIGHT_BRANCH(()); ENDSEC;"
        );
        assert!(
            matches!(
                source.parse::<Tables>(),
                Err(Error::ReferenceTargetMismatch { .. })
            ),
            "{record}"
        );
    }
    let table: Tables =
        "DATA; #1=CONSUMER(#2,#3,(#3),()); #2=NODE(()); #3=LABEL('a'); ENDSEC;"
            .parse()
            .unwrap();
    table.validate_references().unwrap();
}

#[test]
fn multi_leaf_membership_and_all_narrowing_facets_are_enforced() {
    let table: Tables = "DATA; #1=(CONSUMER(#2,#2,(),()) NARROW_CONSUMER() SIBLING_CONSUMER()); #2=(NODE(()) LEFT_BRANCH() RIGHT_BRANCH()); ENDSEC;".parse().unwrap();
    table.validate_references().unwrap();
    assert_eq!(
        EntityTable::<NodeAnyHolder>::matching_holders(&table, 2)
            .unwrap()
            .len(),
        2
    );
    for target in ["LEFT_BRANCH(())", "RIGHT_BRANCH(())"] {
        let source = format!(
            "DATA; #1=(CONSUMER(#2,#2,(),()) NARROW_CONSUMER() SIBLING_CONSUMER()); #2={target}; ENDSEC;"
        );
        assert!(matches!(
            source.parse::<Tables>(),
            Err(Error::ReferenceTargetMismatch { .. })
        ));
    }
}

#[test]
fn defined_record_references_and_complete_section_loading() {
    let first = "DATA; #1=WRAPPER(#2); ENDSEC;".parse().unwrap();
    let second = "DATA; #2=LINKS_TYPE((#3)); #3=NODE(()); ENDSEC;"
        .parse()
        .unwrap();
    let table = Tables::from_data_sections(&[first, second]).unwrap();
    table.validate_references().unwrap();
    let missing = "DATA; #1=WRAPPER(#2); ENDSEC;".parse().unwrap();
    assert!(matches!(
        Tables::from_data_sections(&[missing]),
        Err(Error::DanglingReference { target: 2, .. })
    ));
    let bad = "DATA; #1=LINKS_TYPE((#2)); #2=OTHER(7); ENDSEC;";
    assert!(matches!(
        bad.parse::<Tables>(),
        Err(Error::ReferenceTargetMismatch {
            source_id: 1,
            target: 2,
            ..
        })
    ));
    let bad = "DATA; #1=LABEL_ALIAS(#2); #2=NODE(()); ENDSEC;";
    assert!(matches!(
        bad.parse::<Tables>(),
        Err(Error::ReferenceTargetMismatch {
            source_id: 1,
            target: 2,
            ..
        })
    ));
}

#[test]
fn resolved_edges_do_not_reappear_and_duplicate_ids_cannot_overwrite_targets() {
    let mut table: Tables = "DATA; #1=NODE((#1)); ENDSEC;".parse().unwrap();
    let before = table.clone();
    let duplicate = "DATA; #1=OTHER(2); ENDSEC;".parse().unwrap();
    assert!(matches!(
        table.append_data_section(&duplicate),
        Err(Error::DuplicatedEntity(1))
    ));
    assert_eq!(table, before);
    let next = "DATA; #2=NODE((#1,#2,#3)); ENDSEC;".parse().unwrap();
    table.append_data_section(&next).unwrap();
    assert_eq!(table.reference_index().unwrap().pending_count(), 1);
    let final_section = "DATA; #3=NODE((#2)); ENDSEC;".parse().unwrap();
    table.append_data_section(&final_section).unwrap();
    assert_eq!(table.reference_index().unwrap().pending_count(), 0);
    table.validate_references().unwrap();
}

#[test]
fn external_names_require_explicit_resolution() {
    let table: Tables =
        "DATA; #1=NODE((#EXTERNAL_NODE)); ENDSEC;".parse().unwrap();
    assert!(matches!(
        table.validate_references(),
        Err(Error::UnsupportedReference(_))
    ));
}

#[test]
fn pending_obligations_are_independent_of_record_and_section_order() {
    let first: Tables = "DATA; #1=NODE((#3,#3)); #2=NODE((#3)); ENDSEC;"
        .parse()
        .unwrap();
    let mut second: Tables = "DATA; #2=NODE((#3)); ENDSEC;".parse().unwrap();
    second
        .append_data_section(
            &"DATA; #1=NODE((#3,#3)); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(first.reference_index().unwrap().pending_count(), 2);
}
