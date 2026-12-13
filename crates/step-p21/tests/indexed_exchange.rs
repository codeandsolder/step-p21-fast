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
    assert!(
        document
            .references(0)
            .ok_or_else(|| anyhow::anyhow!("updated graph"))?
            .refs(1)
            .is_empty()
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
