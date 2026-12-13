//! Graph observations traverse statically resolved entity attributes.
use std::fmt::Write as _;
use step_p21::{
    error::Error,
    tables::{EntityTable, TableInit},
};

step_p11_derive::inline_express!(
    r"
SCHEMA entity_numeric;
    TYPE count_type = INTEGER;
    END_TYPE;
    TYPE samples_type = LIST [0:?] OF INTEGER;
    END_TYPE;
    ENTITY target_base;
        count_hint : NUMBER;
        samples : samples_type;
    DERIVE
        adjusted : NUMBER := count_hint + 1;
    END_ENTITY;
    ENTITY target_child SUBTYPE OF (target_base);
        SELF\target_base.count_hint : INTEGER;
    END_ENTITY;
    ENTITY target_derived SUBTYPE OF (target_base);
        hint : INTEGER;
    DERIVE
        SELF\target_base.count_hint : INTEGER := hint;
        SELF\target_base.adjusted : INTEGER := hint + 2;
    END_ENTITY;
    ENTITY target_other SUBTYPE OF (target_base);
    END_ENTITY;
    ENTITY middle;
        destination : target_base;
    END_ENTITY;
    ENTITY consumer;
        items : LIST [0:destination.adjusted] OF INTEGER;
        text : STRING(SIZEOF(destination.samples)) FIXED;
        destination : target_base;
    END_ENTITY;
    ENTITY consumer_a SUBTYPE OF (consumer);
    END_ENTITY;
    ENTITY consumer_b SUBTYPE OF (consumer);
    END_ENTITY;
    ENTITY chained;
        items : LIST [0:route.destination\target_base.count_hint] OF INTEGER;
        route : middle;
    END_ENTITY;
    ENTITY node;
        n : INTEGER;
        link : OPTIONAL node;
    DERIVE
        total : INTEGER := n + link.total;
    END_ENTITY;
    ENTITY first_link;
        next_link : OPTIONAL second_link;
    END_ENTITY;
    ENTITY second_link;
        next_link : OPTIONAL first_link;
    END_ENTITY;
    ENTITY ancestor;
        child : OPTIONAL leaf;
    END_ENTITY;
    ENTITY leaf SUBTYPE OF (ancestor);
        n : INTEGER;
    END_ENTITY;
    ENTITY finite_path;
        items : LIST [0:target.link.link.n] OF INTEGER;
        target : node;
    END_ENTITY;
    ENTITY chain_node;
        n : INTEGER;
        link : OPTIONAL chain_node;
    DERIVE
        total : INTEGER := n + (link.total + link.total) DIV 2;
    END_ENTITY;
    ENTITY chain_end SUBTYPE OF (chain_node);
    DERIVE
        SELF\chain_node.total : INTEGER := n;
    END_ENTITY;
    ENTITY chain_check;
        text : STRING(target.total) FIXED;
        target : chain_node;
    END_ENTITY;
    ENTITY recursive_check;
        items : LIST [0:target.total] OF INTEGER;
        target : node;
    END_ENTITY;
END_SCHEMA;
"
);
use entity_numeric::*;

#[test]
fn forward_entity_reads_and_referenced_observations_are_atomic() {
    let mut table: Tables = "DATA; #1=CONSUMER((1,2,3),'ab',#2); ENDSEC;"
        .parse()
        .unwrap();
    table
        .append_data_section(
            &"DATA; #2=TARGET_CHILD(2.0,#3); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    let before = table.clone();
    assert!(matches!(
        table.append_data_section(
            &"DATA; #3=SAMPLES_TYPE((1)); ENDSEC;".parse().unwrap()
        ),
        Err(Error::ReferencedNumericDomain { source_id: 1, .. })
    ));
    assert_eq!(table, before);
    table
        .append_data_section(
            &"DATA; #3=SAMPLES_TYPE((1,2)); ENDSEC;".parse().unwrap(),
        )
        .unwrap();
    table.validate_references().unwrap();
    let reversed: Tables = "DATA; #3=SAMPLES_TYPE((1,2)); #2=TARGET_CHILD(2.0,#3); #1=CONSUMER((1,2,3),'ab',#2); ENDSEC;".parse().unwrap();
    assert_eq!(table, reversed);
}

#[test]
fn effective_target_derivations_include_all_complex_facets() {
    let source = "DATA; #1=(CONSUMER((1,2,3,4),'ab',#2) CONSUMER_A() CONSUMER_B()); #2=(TARGET_OTHER() TARGET_BASE(*,(1,2)) TARGET_DERIVED(2)); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    let holder = EntityTable::<ConsumerAHolder>::get_holder(&table, 1)
        .unwrap()
        .unwrap();
    assert_eq!(holder.consumer.items.len(), 4);
    assert!(matches!(
        source.replace("(1,2,3,4)", "(1,2,3,4,5)").parse::<Tables>(),
        Err(Error::ReferencedNumericDomain { .. })
    ));
}

#[test]
fn multi_hop_paths_and_group_qualification_use_original_slots() {
    let source = "DATA; #1=CHAINED((1,2),#2); #2=MIDDLE(#3); #3=TARGET_CHILD(2.0,()); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    assert!(matches!(
        source
            .replace("CHAINED((1,2)", "CHAINED((1,2,3)")
            .parse::<Tables>(),
        Err(Error::ReferencedNumericDomain { .. })
    ));
}

#[test]
fn finite_paths_can_revisit_entity_ids_but_recursive_derivations_cannot() {
    let source =
        "DATA; #1=FINITE_PATH((1,2),#2); #2=NODE(2,#3); #3=NODE(1,#2); ENDSEC;";
    let table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    let source = "DATA; #1=RECURSIVE_CHECK((1),#2); #2=NODE(2,#3); #3=NODE(1,#2); ENDSEC;";
    assert!(
        matches!(source.parse::<Tables>(), Err(Error::ReferencedNumericDomain { source, .. }) if matches!(*source, Error::CyclicDerivedAttribute(_)))
    );
}

#[test]
fn scalar_reference_layouts_support_mutual_and_inherited_recursion() {
    let table: Tables = "DATA; #1=FIRST_LINK(#2); #2=SECOND_LINK(#1); #3=LEAF(#3,7); #4=FIRST_LINK(#5); #5=SECOND_LINK($); #6=LEAF($,8); ENDSEC;".parse().unwrap();
    table.validate_references().unwrap();
    assert!(matches!(
        EntityTable::<FirstLinkHolder>::get_owned(&table, 1),
        Err(Error::CyclicEntityReference(1))
    ));
    assert!(matches!(
        EntityTable::<LeafHolder>::get_owned(&table, 3),
        Err(Error::CyclicEntityReference(3))
    ));
    let finite = EntityTable::<FirstLinkHolder>::get_owned(&table, 4).unwrap();
    assert!(finite.next_link.as_ref().unwrap().next_link.is_none());
    assert_eq!(
        EntityTable::<LeafHolder>::get_owned(&table, 6).unwrap().n,
        8
    );
}

#[test]
fn deeply_shared_derived_dependencies_are_evaluated_without_recursion() {
    // Each derivation reads the next value twice. Naive recursive evaluation
    // either expands exponentially or runs out of call stack.
    const DEPTH: usize = 16_384;
    let mut source = format!("DATA; #{DEPTH}=CHAIN_END(1,$);");
    for id in (1..DEPTH).rev() {
        write!(source, "#{id}=CHAIN_NODE(1,#{});", id + 1).unwrap();
    }
    source.push_str("ENDSEC;");
    let mut table: Tables = source.parse().unwrap();
    table.validate_references().unwrap();
    let invalid = format!(
        "DATA; #{}=CHAIN_CHECK('{}',#1); ENDSEC;",
        DEPTH + 1,
        "x".repeat(DEPTH - 1)
    );
    assert!(matches!(
        table.append_data_section(&invalid.parse().unwrap()),
        Err(Error::ReferencedNumericDomain { .. })
    ));
    assert!(table.chain_check_holders().is_empty());
    let valid = format!(
        "DATA; #{}=CHAIN_CHECK('{}',#1); ENDSEC;",
        DEPTH + 1,
        "x".repeat(DEPTH)
    );
    table.append_data_section(&valid.parse().unwrap()).unwrap();
    table.validate_references().unwrap();
    assert_eq!(table.chain_check_holders().len(), 1);
}
