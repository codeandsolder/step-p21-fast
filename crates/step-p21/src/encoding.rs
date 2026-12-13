//! Explicit opt-in recovery of legacy CAD file encodings.
//! The default Part 21 parser does not perform this heuristic.

use std::borrow::Cow;

/// Prefer UTF-8, then try GBK, then preserve individual bytes as Latin-1.
///
/// This is a recovery heuristic, not encoding detection or strict Part 21
/// validation. ASCII geometry is preserved even if an exporter wrote legacy
/// metadata.
#[must_use = "The decoded STEP text and its encoding are returned together for parsing."]
pub fn decode_legacy_cad_input(input: &[u8]) -> (Cow<'_, str>, &'static str) {
    if let Ok(text) = std::str::from_utf8(input) {
        return (Cow::Borrowed(text), "utf-8");
    }
    let (decoded, _, had_errors) = encoding_rs::GBK.decode(input);
    if !had_errors {
        return (decoded, "gbk");
    }
    (
        Cow::Owned(input.iter().map(|&byte| char::from(byte)).collect()),
        "iso-8859-1",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_input_decoding_retains_utf8_and_gbk_labels() {
        let (utf8, label) = decode_legacy_cad_input("STEP ü".as_bytes());
        assert_eq!(label, "utf-8");
        assert_eq!(utf8, "STEP ü");
        let (gbk, label) = decode_legacy_cad_input(&[
            b'S', b'T', b'E', b'P', b' ', 0xD6, 0xD0,
        ]);
        assert_eq!(label, "gbk");
        assert_eq!(gbk, "STEP 中");
    }

    #[test]
    fn invalid_gbk_does_not_refuse_valid_ascii_geometry() {
        let (decoded, label) = decode_legacy_cad_input(&[b'A', b' ', 0x81]);
        assert_eq!(label, "iso-8859-1");
        assert_eq!(decoded, "A \u{0081}");
    }
}
