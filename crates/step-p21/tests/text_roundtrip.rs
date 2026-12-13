use step_p21::{
    ast::{Parameter, Record},
    parser::parse,
    text::{TextError, write_exchange, write_parameter, write_record},
};

#[test]
fn decoded_strings_and_binary_round_trip() -> anyhow::Result<()> {
    let values = [
        Parameter::string("O'Brien\\X2\\not a directive😀é\0\n"),
        r#""30F""#.parse()?,
        "!EXTENSION((#18446744073709551615,@42,#CONST,@CONST,$,*,(),.T.))"
            .parse()?,
    ];
    for value in values {
        let mut output = String::new();
        write_parameter(&value, &mut output)?;
        assert_eq!(output.parse::<Parameter>()?, value, "{output}");
    }
    Ok(())
}

#[test]
fn real_round_trip_preserves_bits_and_kind() -> anyhow::Result<()> {
    for number in [
        0.0,
        -0.0,
        1.0,
        -5.0,
        0.1,
        1e-6,
        1e-7,
        1e16,
        f64::MAX,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        1.000_000_000_000_000_2,
        -1.234_567_890_123_456_7e-200,
    ] {
        let mut output = String::new();
        write_parameter(&Parameter::Real(number), &mut output)?;
        let Parameter::Real(reparsed) = output.parse::<Parameter>()? else {
            anyhow::bail!("not a REAL: {output}");
        };
        assert_eq!(reparsed.to_bits(), number.to_bits(), "{output}");
    }
    Ok(())
}

#[test]
fn unsigned_exchange_round_trip_includes_all_sections() -> anyhow::Result<()> {
    let input = r#"ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('example'),'4;1');
FILE_NAME('x','',(),(),'','','');
FILE_SCHEMA(('X'));
ENDSEC;
ANCHOR;
<a>=(1,-0.0,"30F",<x#y>,(#5,@3,$,'\X2\00E9\X0\')){label:<other#part>};
ENDSEC;
REFERENCE;
#5=<other#entity>;
@3=<other#value>;
ENDSEC;
DATA('first',('X'));
#1=(A('O''Brien')B(!TYPED((1.0,#5))));
ENDSEC;
DATA('second',('X'));
#1=UNKNOWN("00F",'\X4\0001F600\X0\', '\\', *);
ENDSEC;
END-ISO-10303-21;"#;
    let exchange = parse(input)?;
    let encoded = write_exchange(&exchange)?;
    assert!(encoded.is_ascii());
    assert_eq!(parse(&encoded)?, exchange);
    assert_eq!(write_exchange(&parse(&encoded)?)?, encoded);
    Ok(())
}

#[test]
fn invalid_ast_and_signatures_are_rejected() -> anyhow::Result<()> {
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            write_parameter(&Parameter::Real(number), &mut String::new()),
            Err(TextError::NonFiniteReal)
        ));
    }
    for record in [
        Record {
            name: "A;B".into(),
            parameter: Parameter::List(vec![]),
        },
        Record {
            name: "A".into(),
            parameter: Parameter::Integer(3),
        },
    ] {
        assert!(write_record(&record, &mut String::new()).is_err());
    }
    let mut exchange = parse(
        "ISO-10303-21;HEADER;FILE_SCHEMA(('X'));ENDSEC;END-ISO-10303-21;",
    )?;
    exchange.signature.push("YWJj".into());
    assert!(matches!(
        write_exchange(&exchange),
        Err(TextError::SignedExchange)
    ));
    Ok(())
}
