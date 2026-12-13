use step_p21::{
    graph::build_index,
    source::{
        IndexedExchange, SourceEntity, StepRecord, StepSection, StepValue,
    },
};

#[test]
fn hides_parser_ast_behind_source_stable_views() -> anyhow::Result<()> {
    let exchange = step_p21::parser::parse(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION(('x'),'1');\nFILE_NAME('a','b',(''),(''),'x','y','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n#10=(NAMED_UNIT(#1)LENGTH_UNIT()SI_UNIT(.MILLI.,.METRE.));\nENDSEC;\nEND-ISO-10303-21;\n",
    )?;
    let section = exchange
        .data
        .first()
        .ok_or_else(|| anyhow::anyhow!("missing DATA section"))?;
    let index = build_index(&section.entities);
    let document = StepSection::new(3, &section.entities, &index);
    let entity = document
        .entity(10)
        .ok_or_else(|| anyhow::anyhow!("missing entity #10"))?;

    assert_eq!(
        entity.source(),
        SourceEntity {
            data_section: 3,
            ordinal: 0,
            id: 10,
        }
    );
    let si = entity
        .record_named("SI_UNIT")
        .ok_or_else(|| anyhow::anyhow!("missing SI_UNIT record"))?;
    let params = si
        .value()
        .list()
        .ok_or_else(|| anyhow::anyhow!("SI_UNIT parameters are not a list"))?;
    assert_eq!(params.len(), 2);
    assert_eq!(
        params.get(0).and_then(StepValue::enumeration),
        Some("MILLI")
    );
    assert_eq!(
        params.get(1).and_then(StepValue::enumeration),
        Some("METRE")
    );
    Ok(())
}

#[test]
fn section_namespaces_and_mutation_are_consistent() -> anyhow::Result<()> {
    let source = "ISO-10303-21;HEADER;FILE_SCHEMA(('X'));ENDSEC;DATA;#1=A(#2);#2=B();ENDSEC;DATA;#1=C(#3);#3=D();ENDSEC;END-ISO-10303-21;";
    let mut document = IndexedExchange::new(step_p21::parser::parse(source)?);
    let first = document
        .section(0)
        .ok_or_else(|| anyhow::anyhow!("first section"))?;
    let second = document
        .section(1)
        .ok_or_else(|| anyhow::anyhow!("second section"))?;
    assert_eq!(
        first
            .entity(1)
            .and_then(|entity| entity.record_named("A"))
            .map(StepRecord::name),
        Some("A")
    );
    assert_eq!(
        second
            .entity(1)
            .and_then(|entity| entity.record_named("C"))
            .map(StepRecord::name),
        Some("C")
    );
    assert_eq!(
        first.entity(1).map(|entity| entity.source().data_section),
        Some(0)
    );
    assert_eq!(
        second.entity(1).map(|entity| entity.source().data_section),
        Some(1)
    );
    let graph = document
        .references(0)
        .ok_or_else(|| anyhow::anyhow!("first reference graph"))?;
    assert_eq!(graph.refs(1), &[2]);
    assert!(std::ptr::eq(
        graph,
        document
            .references(0)
            .ok_or_else(|| anyhow::anyhow!("cached graph"))?
    ));
    document.edit(|exchange| {
        exchange.data.swap(0, 1);
        exchange.data[0].entities.remove(0);
    });
    let updated = document
        .section(0)
        .ok_or_else(|| anyhow::anyhow!("updated section"))?;
    assert!(updated.entity(1).is_none());
    assert_eq!(
        updated.entity(3).map(|entity| entity.source().ordinal),
        Some(0)
    );
    assert_eq!(
        document
            .references(0)
            .ok_or_else(|| anyhow::anyhow!("updated graph"))?
            .refs(1),
        &[]
    );
    assert_eq!(
        document
            .references(1)
            .ok_or_else(|| anyhow::anyhow!("moved graph"))?
            .refs(1),
        &[2]
    );
    assert!(document.section(2).is_none());
    assert_eq!(document.indexed_sections().count(), 2);
    Ok(())
}

#[test]
fn integer_projection_is_exact_and_preserves_wire_values() -> anyhow::Result<()>
{
    let source = "ISO-10303-21;HEADER;FILE_SCHEMA(('X'));ENDSEC;DATA;#1=A(9007199254740992,9007199254740993,9007199254740994,-9223372036854775808,9223372036854775807);ENDSEC;END-ISO-10303-21;";
    let document = IndexedExchange::new(step_p21::parser::parse(source)?);
    let list = document
        .section(0)
        .and_then(|section| section.entity(1))
        .and_then(|entity| entity.record_named("A"))
        .and_then(|record| record.value().list())
        .ok_or_else(|| anyhow::anyhow!("numeric list missing"))?;
    assert_eq!(
        list.iter().map(StepValue::number).collect::<Vec<_>>(),
        [
            Some(9_007_199_254_740_992.0),
            None,
            Some(9_007_199_254_740_994.0),
            Some(-9_223_372_036_854_775_808.0),
            None,
        ]
    );
    Ok(())
}

use std::collections::HashMap;
use step_p21::{
    ast::{EntityInstance, Name, Parameter, Record},
    graph::{
        AppendEntityRecords, EntityOverlay, EntityRecords, entity_id,
        indexed_entity, indexed_entity_mut, indexed_entity_ordinal,
        rewrite_entity_refs, set_entity_id, visit_entity_refs,
    },
    source::StepSectionView,
};
#[test]
fn indexed_source_access_rejects_stale_out_of_bounds_and_missing_ids()
-> anyhow::Result<()> {
    let mut entities = [
        "#10=FIRST(#11);".parse::<EntityInstance>()?,
        "#11=SECOND(#10);".parse::<EntityInstance>()?,
    ];
    let index = HashMap::from([(10, 1), (11, 99), (12, 0)]);
    for id in [10, 11, 12, 13] {
        assert!(indexed_entity(id, &entities, &index).is_none());
        assert!(StepSection::new(0, &entities, &index).entity(id).is_none());
        assert!(StepSectionView::new(&entities, &index).entity(id).is_none());
        assert!(indexed_entity_mut(id, &mut entities, &index).is_none());
    }
    let index = build_index(&entities);
    let source = indexed_entity_mut(10, &mut entities, &index)
        .ok_or_else(|| anyhow::anyhow!("valid entity not found"))?;
    set_entity_id(source, 20);
    assert!(indexed_entity(10, &entities, &index).is_none());
    let index = build_index(&entities);
    assert_eq!(indexed_entity_ordinal(20, &entities, &index), Some(0));
    assert_eq!(
        indexed_entity(11, &entities, &index).map(entity_id),
        Some(11)
    );
    Ok(())
}

#[test]
fn reference_rewrite_preserves_order_multiplicity_and_other_parameter_kinds()
-> anyhow::Result<()> {
    let mut entity: EntityInstance =
        "#10=(FIRST(#1,(#2,TYPE_NAME(#1),@1),#3)SECOND((#2),#4));".parse()?;
    let mut before = Vec::new();
    visit_entity_refs(&entity, &mut |id| before.push(id));
    assert_eq!(before, [1, 2, 1, 3, 2, 4]);

    rewrite_entity_refs(&mut entity, &HashMap::from([(1, 2), (2, 5), (4, 6)]));
    set_entity_id(&mut entity, 20);
    let expected: EntityInstance =
        "#20=(FIRST(#2,(#5,TYPE_NAME(#2),@1),#3)SECOND((#5),#6));".parse()?;
    assert_eq!(entity, expected);

    let entities = [entity];
    let index = build_index(&entities);
    let section = StepSection::new(0, &entities, &index);
    let located = section
        .entity(20)
        .ok_or_else(|| anyhow::anyhow!("missing rewritten entity"))?;
    let mut after = Vec::new();
    for record in located.records() {
        record.visit_entity_refs(|id| after.push(id));
    }
    assert_eq!(after, [2, 5, 2, 3, 5, 6]);
    Ok(())
}

#[test]
fn reference_traversal_handles_nested_sibling_lists() {
    let mut value = Parameter::Ref(Name::Entity(1));
    for _ in 0..1024 {
        value = Parameter::List(vec![value, Parameter::Ref(Name::Entity(2))]);
    }
    let mut entity = EntityInstance::Simple {
        id: 8,
        record: Record {
            name: "TEST".to_owned(),
            parameter: value,
        },
    };
    rewrite_entity_refs(&mut entity, &HashMap::from([(1, 7), (2, 9)]));
    let mut visited = Vec::new();
    visit_entity_refs(&entity, &mut |id| visited.push(id));
    assert_eq!(visited.first(), Some(&7));
    assert_eq!(visited.len(), 1025);
    assert!(visited[1..].iter().all(|&id| id == 9));
}

#[test]
fn nested_entity_overlays_preserve_ordinals_and_source_storage() {
    fn point(id: u64, x: f64) -> EntityInstance {
        EntityInstance::Simple {
            id,
            record: Record {
                name: "CARTESIAN_POINT".to_owned(),
                parameter: Parameter::List(vec![
                    Parameter::String(String::new()),
                    Parameter::List(vec![
                        Parameter::Real(x),
                        Parameter::Real(0.0),
                        Parameter::Real(0.0),
                    ]),
                ]),
            },
        }
    }
    let original = [point(9, 1.0), point(3, 2.0), point(15, 3.0)];
    let mut parent = EntityOverlay::new(&original[..]);
    assert!(
        parent
            .iter()
            .zip(&original)
            .all(|(a, b)| std::ptr::eq(a, b))
    );
    parent[1] = point(3, 5.0);
    parent.push(point(20, 6.0));
    let mut child = EntityOverlay::new(&parent);
    assert!(
        child
            .iter()
            .zip(parent.iter())
            .all(|(a, b)| std::ptr::eq(a, b))
    );
    child[3] = point(20, 7.0);
    child[0] = point(9, 8.0);
    child.push(point(21, 9.0));
    assert_eq!(
        child.iter().map(entity_id).collect::<Vec<_>>(),
        [9, 3, 15, 20, 21]
    );
    assert_eq!(build_index(&child)[&20], 3);
    assert_eq!(step_p21::graph::ReferenceGraph::new(&child).refs(20), &[]);
    assert!(std::ptr::eq(&raw const child[1], &raw const parent[1]));
    assert!(std::ptr::eq(&raw const child[2], &raw const original[2]));
    assert_ne!(child[0], parent[0]);
    assert_ne!(child[3], parent[3]);
    assert_eq!(original[0], point(9, 1.0));
    assert_eq!(original[1], point(3, 2.0));
    assert!(child.get(5).is_none());
    let stale = HashMap::from([(9, 1), (20, 99), (21, 0)]);
    for id in [9, 20, 21, 99] {
        assert!(indexed_entity(id, &child, &stale).is_none());
        assert!(indexed_entity_ordinal(id, &child, &stale).is_none());
        assert!(StepSectionView::new(&child, &stale).entity(id).is_none());
        assert!(indexed_entity_mut(id, &mut child, &stale).is_none());
    }
    let index = build_index(&child);
    assert!(std::ptr::eq(
        indexed_entity(3, &child, &index).unwrap(),
        &raw const parent[1],
    ));
    set_entity_id(indexed_entity_mut(3, &mut child, &index).unwrap(), 33);
    assert_eq!(entity_id(&parent[1]), 3);
    assert_eq!(entity_id(&original[1]), 3);
    assert!(indexed_entity(3, &child, &index).is_none());
    let index = build_index(&child);
    assert_eq!(indexed_entity_ordinal(33, &child, &index), Some(1));
}
