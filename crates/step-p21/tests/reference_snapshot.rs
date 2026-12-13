use std::collections::{HashMap, HashSet};
use step_p21::{
    ast::{EntityInstance, Name, Parameter, Record},
    graph::ReferenceGraph,
};
fn ref_entity(id: u64, children: &[u64]) -> EntityInstance {
    EntityInstance::Simple {
        id,
        record: Record {
            name: "TEST".to_owned(),
            parameter: Parameter::List(
                children
                    .iter()
                    .map(|&child| Parameter::Ref(Name::Entity(child)))
                    .collect(),
            ),
        },
    }
}

#[test]
fn detached_collection_preserves_shared_nodes_cycles_and_unrelated_roots() {
    let entities = [
        ref_entity(1, &[2, 2, 3]),
        ref_entity(2, &[4]),
        ref_entity(3, &[5]),
        ref_entity(4, &[]),
        ref_entity(5, &[]),
        ref_entity(6, &[3]),
        ref_entity(7, &[8]),
        ref_entity(8, &[7]),
        ref_entity(9, &[]),
    ];
    let graph = ReferenceGraph::new(&entities);
    let candidates = HashSet::from([1, 2, 3, 4, 5, 7, 8]);
    assert_eq!(
        graph.collect_detached_candidates(&candidates, HashSet::from([1])),
        HashSet::from([1, 2, 4]),
    );
    assert_eq!(
        graph.collect_detached_candidates(&candidates, HashSet::new()),
        HashSet::from([1, 2, 4]),
    );
    assert_eq!(
        graph.collect_detached_candidates(
            &candidates,
            HashSet::from([1, 6, 7, 8])
        ),
        HashSet::from([1, 2, 3, 4, 5, 6, 7, 8]),
    );
}

#[test]
fn restricted_root_collection_preserves_unrelated_orphans_and_live_parents() {
    let entities = [
        ref_entity(1, &[2, 2, 3]),
        ref_entity(2, &[4]),
        ref_entity(3, &[]),
        ref_entity(4, &[]),
        ref_entity(5, &[6]),
        ref_entity(6, &[]),
        ref_entity(7, &[3]),
    ];
    let graph = ReferenceGraph::new(&entities);
    let candidates = HashSet::from_iter(1..=6);
    assert_eq!(
        graph.collect_detached_from_roots(&candidates, &HashSet::from([1])),
        HashSet::from([1, 2, 4]),
    );
    assert_eq!(
        graph.collect_detached_from_roots(&candidates, &HashSet::from([1, 5])),
        HashSet::from([1, 2, 4, 5, 6]),
    );
}

#[test]
fn detached_collection_handles_deep_reverse_ordered_chains() {
    let entities = (1..=512)
        .rev()
        .map(|id| {
            if id == 512 {
                ref_entity(id, &[])
            } else {
                ref_entity(id, &[id + 1, id + 1])
            }
        })
        .collect::<Vec<_>>();
    let graph = ReferenceGraph::new(&entities);
    let candidates = HashSet::from_iter(1..=512);
    assert_eq!(
        graph.collect_detached_candidates(&candidates, HashSet::new()),
        candidates
    );
}

#[test]
fn nested_refs_preserve_occurrences_and_reference_kinds() -> anyhow::Result<()>
{
    use step_p21::{
        ast::Name,
        graph::{rewrite_entity_refs, visit_entity_refs, visit_refs},
    };
    let mut entity =
        "#1=(A(#7,(@7,#7),FOO((#8,#CONST)))B(#9,@CONST));".parse()?;
    let mut all = Vec::new();
    visit_refs(&entity, &mut |name| all.push(name.clone()));
    assert_eq!(
        all,
        vec![
            Name::Entity(7),
            Name::Value(7),
            Name::Entity(7),
            Name::Entity(8),
            Name::ConstantEntity("CONST".into()),
            Name::Entity(9),
            Name::ConstantValue("CONST".into())
        ]
    );
    rewrite_entity_refs(&mut entity, &HashMap::from([(7, 8), (8, 10), (9, 7)]));
    let mut local = Vec::new();
    visit_entity_refs(&entity, &mut |id| local.push(id));
    assert_eq!(local, vec![8, 8, 10, 7]);
    let mut rewritten = Vec::new();
    visit_refs(&entity, &mut |name| rewritten.push(name.clone()));
    assert_eq!(rewritten[1], Name::Value(7));
    assert_eq!(rewritten[4], Name::ConstantEntity("CONST".into()));
    assert_eq!(rewritten[6], Name::ConstantValue("CONST".into()));
    Ok(())
}

#[test]
fn graph_preserves_all_duplicate_record_dependencies() -> anyhow::Result<()> {
    let entities: Vec<EntityInstance> =
        ["#1=A(#2,#2);", "#3=A(#2);", "#1=B(#2,#4);", "#4=A();"]
            .into_iter()
            .map(str::parse)
            .collect::<Result<_, _>>()?;
    let graph = ReferenceGraph::new(&entities);
    assert_eq!(graph.refs(1), &[2, 2, 2, 4]);
    assert_eq!(
        graph.inbound().get(&2).map(Vec::as_slice),
        Some(&[1, 3][..])
    );
    assert_eq!(graph.inbound().get(&4).map(Vec::as_slice), Some(&[1][..]));
    Ok(())
}
