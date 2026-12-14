use step_p21::{
    ast::{Anchor, Parameter, Record, ReferenceEntry},
    parser::parse,
    primitive::Binary,
    text::write_exchange,
};

#[test]
fn controls_between_tokens_and_within_literals_do_not_change_exchange_values() {
    // ISO 10303-21:2016 clauses 5.6 and 13: presentation controls have no
    // semantic effect, including inside STRING and BINARY literals.
    let decorated = r#"ISO-10303-21;\N\HEADER;
        FILE_DESCRIPTION(('a\F\b'),'2;1');
        FILE_NAME('x','',(),(),'','',''); FILE_SCHEMA(('X'));
        ENDSEC;\F\DATA;\N\#1\N\=\F\A(1,\N\'a\N\b',\F\"0A\N\B",\N\(\F\));
        ENDSEC;\N\END-ISO-10303-21;\F\"#;
    let plain = r#"ISO-10303-21; HEADER;
        FILE_DESCRIPTION(('ab'),'2;1');
        FILE_NAME('x','',(),(),'','',''); FILE_SCHEMA(('X'));
        ENDSEC; DATA; #1=A(1,'ab',"0AB",());
        ENDSEC; END-ISO-10303-21;"#;
    let expected = parse(plain).unwrap();
    assert_eq!(parse(decorated).unwrap(), expected);
    assert_eq!(
        parse(&write_exchange(&expected).unwrap()).unwrap(),
        expected
    );
}

#[test]
fn controls_do_not_conflict_with_literal_backslashes_and_unicode_escapes() {
    for (wire, value) in [
        (r"'\\N\\'", r"\N\"),
        (r"'\X2\00\N\41\F\03A9\X0\'", "AΩ"),
        (r"'\X4\0001\N\F600\X0\'", "😀"),
        (r"'\X\4\F\1'", "A"),
        (r"'\N\\F\'", ""),
    ] {
        assert_eq!(
            wire.parse::<Parameter>().unwrap(),
            Parameter::String(value.to_owned()),
            "{wire}"
        );
    }
    for wire in [r"'\n\'", r"'\X2\00\F\4\X0\'", r"'\N'"] {
        assert!(wire.parse::<Parameter>().is_err(), "{wire}");
    }
}

#[test]
fn binary_controls_preserve_bit_length_and_padding_validation() {
    let plain: Binary = r#""301""#.parse().unwrap();
    let decorated = r#""\N\3\F\0\N\1\F\""#;
    assert_eq!(decorated.parse::<Binary>().unwrap(), plain);
    assert_eq!(
        decorated.parse::<Parameter>().unwrap(),
        Parameter::Binary(plain)
    );
    for wire in [r#""3\N\F""#, r#""0A\n\B""#] {
        assert!(wire.parse::<Parameter>().is_err(), "{wire}");
    }
}

#[test]
fn controls_inside_restricted_sections_or_resource_tokens_are_rejected() {
    for anchor in [
        r"<a>\N\=1;",
        r"<a>=('x\F\y');",
        r#"<a>="0A\N\B";"#,
        r"<a>=<a\F\b>;",
        r"<a>=1 {tag:\N\2};",
    ] {
        assert!(anchor.parse::<Anchor>().is_err(), "{anchor}");
    }
    for reference in [r"#1\N\=<a>;", r"#1=<a\F\b>;"] {
        assert!(reference.parse::<ReferenceEntry>().is_err(), "{reference}");
    }
    assert!(r"<a>='\\N\\';".parse::<Anchor>().is_ok());
    assert!(r"A\N\(1,\F\2)".parse::<Record>().is_ok());
    assert!(r"A\n\(1)".parse::<Record>().is_err());
    for section in [r"ANCHOR;\N\<a>=1;ENDSEC;", r"REFERENCE;#1=<a>;\F\ENDSEC;"]
    {
        let source = format!(
            "ISO-10303-21;HEADER;A();ENDSEC;{section}END-ISO-10303-21;"
        );
        assert!(parse(&source).is_err(), "{section}");
    }
}
