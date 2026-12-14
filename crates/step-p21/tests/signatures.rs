use step_p21::{
    parser::{exchange::signature_section, parse},
    text::{TextError, write_exchange},
};

#[test]
fn signed_exchanges_accept_folded_and_adjacent_signature_tokens() {
    let input = "ISO-10303-21;HEADER;FILE_DESCRIPTION((''),'4;1');FILE_NAME('x','',(),(),'','','');FILE_SCHEMA(('X'));ENDSEC;END-ISO-10303-21;\nSIGNATURE;\nYW\r\nJj\tZA==\nENDSEC;\nSIGNATURE YWJjENDSEC;";
    let exchange = parse(input).unwrap();
    assert_eq!(exchange.signature, ["YWJjZA==", "YWJj"]);
    assert!(matches!(
        write_exchange(&exchange),
        Err(TextError::SignedExchange)
    ));
}

#[test]
fn signatures_reject_malformed_payloads_and_preserve_residual() {
    for input in [
        "SIGNATURE ENDSEC;",
        "SIGNATURE; YWJ ENDSEC;",
        "SIGNATURE Y=== ENDSEC;",
        "SIGNATURE YW=J ENDSEC;",
        "SIGNATURE YW_J ENDSEC;",
        "SIGNATURE YWJj",
    ] {
        assert!(signature_section(input).is_err(), "{input}");
    }
    assert_eq!(
        signature_section("SIGNATURE YWJj/*comment*/ENDSEC;next").unwrap(),
        ("next", "YWJj".to_owned())
    );
}
