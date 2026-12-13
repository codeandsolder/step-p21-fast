use step_p21::text::{RealDisplay, StringDisplay, write_real, write_string};

#[test]
fn real_stream_roundtrips_finite_binary64() {
    let mut bits = 0x1234_5678_9abc_def0_u64;
    let boundary = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        1e-2,
        1e-3,
        1e-6,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        f64::MAX,
        f64::MIN,
    ];
    let values = boundary.into_iter().chain((0..10_000).map(|_| {
        bits = bits.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        f64::from_bits(bits)
    }));
    for value in values.filter(|value| value.is_finite()) {
        let text = RealDisplay(value).to_string();
        assert!(text.contains('.') && !text.contains('e'), "{text}");
        assert_eq!(text.parse::<f64>().unwrap().to_bits(), value.to_bits());
        let mut appended = String::from("prefix:");
        write_real(value, &mut appended).unwrap();
        assert_eq!(&appended[7..], text);
    }
    assert!(write_real(f64::NAN, &mut String::new()).is_err());
    assert!(write_real(f64::INFINITY, &mut String::new()).is_err());
}

#[test]
fn string_display_uses_canonical_escaping() {
    let value = "O'Brien \\ X2 \u{4e2d}\u{1f600}";
    let mut text = String::new();
    write_string(value, &mut text).unwrap();
    assert_eq!(StringDisplay(value).to_string(), text);
    assert_eq!(text, r"'O''Brien \\ X2 \X2\4E2D\X0\\X4\0001F600\X0\'");
}
