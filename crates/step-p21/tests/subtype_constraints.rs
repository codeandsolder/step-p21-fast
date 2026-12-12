//! Resolution distinguishes absent IDs from invalid matching entities.

use std::collections::HashMap;
use step_p21::{error::Error, tables::EntityTable};
use step_p21_derive::{Holder, TableInit};

#[derive(Debug, Clone, PartialEq, Eq, Holder)]
#[holder(table = Graph)]
#[holder(eq)]
#[holder(field = node)]
#[holder(generate_deserialize)]
pub struct Node {
    #[holder(use_place_holder)]
    children: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Holder)]
#[holder(table = Graph)]
#[holder(eq)]
#[holder(field = leaf)]
#[holder(generate_deserialize)]
pub struct Leaf {
    value: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Holder)]
#[holder(table = Graph)]
#[holder(eq)]
#[holder(generate_deserialize)]
pub enum Choice {
    #[holder(use_place_holder)]
    Node(Box<Node>),
    #[holder(use_place_holder)]
    Leaf(Box<Leaf>),
}

#[derive(Default, TableInit)]
pub struct Graph {
    node: HashMap<u64, NodeHolder>,
    leaf: HashMap<u64, LeafHolder>,
}

#[test]
fn shared_references_are_not_cycles() {
    let graph: Graph = "DATA; #1=NODE((#2,#2)); #2=LEAF(7); ENDSEC;"
        .parse()
        .unwrap();
    let expected = Choice::Leaf(Box::new(Leaf { value: 7 }));
    let node = EntityTable::<NodeHolder>::get_owned(&graph, 1).unwrap();
    assert_eq!(node.children, [expected.clone(), expected]);
}

#[test]
fn self_and_indirect_cycles_return_typed_errors() {
    for source in [
        "DATA; #1=NODE((#1)); ENDSEC;",
        "DATA; #1=NODE((#2)); #2=NODE((#1)); ENDSEC;",
    ] {
        let graph: Graph = source.parse().unwrap();
        assert!(matches!(
            EntityTable::<NodeHolder>::get_owned(&graph, 1),
            Err(Error::CyclicEntityReference(1))
        ));
        assert!(matches!(
            EntityTable::<ChoiceHolder>::get_owned(&graph, 1),
            Err(Error::CyclicEntityReference(1))
        ));
        assert!(
            EntityTable::<NodeHolder>::owned_iter(&graph).all(|item| matches!(
                item,
                Err(Error::CyclicEntityReference(_))
            ))
        );
    }
}

#[test]
fn select_preserves_the_error_from_a_matching_entity() {
    let graph: Graph = "DATA; #1=NODE((#99)); ENDSEC;".parse().unwrap();
    assert!(matches!(
        EntityTable::<ChoiceHolder>::get_owned(&graph, 1),
        Err(Error::UnknownEntity(99))
    ));
    assert!(matches!(
        EntityTable::<ChoiceHolder>::get_owned(&graph, 2),
        Err(Error::UnknownEntity(2))
    ));
}

#[test]
fn nonrecursive_holder_access_preserves_shared_edges_and_cycles() {
    use std::borrow::Cow;
    let graph: Graph = "DATA; #1=NODE((#2,#2)); #2=NODE((#1)); ENDSEC;"
        .parse()
        .unwrap();
    let holder = EntityTable::<NodeHolder>::get_holder(&graph, 1)
        .unwrap()
        .unwrap();
    assert!(matches!(holder, Cow::Borrowed(_)));
    let first = &holder.children[0];
    let second = &holder.children[1];
    let projections = first.resolve_holders(&graph).unwrap();
    assert_eq!(projections.len(), 1);
    assert_eq!(projections[0].type_name, "NODE");
    let ChoiceHolder::Node(node) = projections[0].holder.as_ref() else {
        panic!("expected node")
    };
    assert_eq!(node.children, vec![step_p21::ast::Name::Entity(1).into()]);
    assert_eq!(first, second);
    let loop_back = node.children[0].resolve_holders(&graph).unwrap();
    let ChoiceHolder::Node(node) = loop_back[0].holder.as_ref() else {
        panic!("expected node")
    };
    assert_eq!(node.children.len(), 2);
}
