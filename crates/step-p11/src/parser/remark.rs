use super::{basis::simple_id, combinator::RawParseResult};
use crate::ast::Remark;
use itertools::Itertools;
use nom::{
    Parser,
    branch::alt,
    bytes::complete::tag,
    character::complete::{
        char, line_ending, multispace0, none_of, not_line_ending, space0,
    },
    combinator::opt,
    multi::{many0, many1, separated_list1},
    sequence::delimited,
};

fn begin(input: &str) -> RawParseResult<'_, ()> {
    tag("(*").map(|_| ()).parse(input)
}

fn end(input: &str) -> RawParseResult<'_, String> {
    (many1(char('*')), char(')'))
        .map(|(stars, lparen)| {
            format!("{}{lparen}", stars.iter().collect::<String>())
                .trim_end_matches("*)")
                .to_string()
        })
        .parse(input)
}

fn middle_star(input: &str) -> RawParseResult<'_, String> {
    (many1(char('*')), none_of("*)"))
        .map(|(stars, c)| format!("{}{c}", stars.iter().collect::<String>()))
        .parse(input)
}

/// Recognizes backtick-quoted text containing a literal closing comment marker.
fn quoted(input: &str) -> RawParseResult<'_, String> {
    (char('`'), many0(none_of("`")), char('`'))
        .map(|(_quote_start, chars, _quote_end)| {
            format!("`{}`", chars.iter().collect::<String>())
        })
        .parse(input)
}

/// String which does not include `*` and \`
fn non_quoted(input: &str) -> RawParseResult<'_, String> {
    many1(none_of("`*"))
        .map(|chars| chars.iter().collect::<String>())
        .parse(input)
}

/// 999 `embedded_remark`
///
/// Extended the original definition
///
/// ```text
/// 145 embedded_remark = `(*` [ remark_tag ] { ( not_paren_star { not_paren_star } )
///                                           | lparen_then_not_lparen_star
///                                           | ( `*` { `*` } )
///                                           | not_rparen_star_then_rparen
///                                           | embedded_remark
///                                           } `*)` .
/// ```
///
/// because it cannot parse the example in ISO 10303-11 correctly:
///
/// ```text
/// (* The `(*` symbol starts a remark, and the `*)` symbol ends it *)
/// ```
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn embedded_remark(input: &str) -> RawParseResult<'_, Remark> {
    (
        begin,
        multispace0,
        opt(remark_tag),
        multispace0,
        many0(alt((non_quoted, quoted, middle_star))),
        end,
    )
        .map(|(_begin, _sp1, tag, _sp2, chars, end)| Remark {
            tag,
            remark: format!("{}{end}", chars.iter().join(""))
                .trim()
                .to_string(),
        })
        .parse(input)
}

/// 999 `tail_remark`
///
/// Extended the original definition
///
/// ```text
/// 149 tail_remark = `--` [ remark_tag ] { \a | \s | \x9 | \xA | \xD } \n .
/// ```
///
/// to support `\r\n` case and unicode string
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn tail_remark(input: &str) -> RawParseResult<'_, Remark> {
    (
        tag("--"),
        space0,
        opt(remark_tag),
        not_line_ending,
        line_ending,
    )
        .map(
            |(_start, _sp, tag, chars, _newline): (_, _, _, &str, _)| Remark {
                tag,
                remark: chars.trim().to_string(),
            },
        )
        .parse(input)
}

/// 147 `remark_tag` = `"` `remark_ref` { `.` `remark_ref` } `"` .
///
/// `remark_ref` is replaced by `simple_id` because it should be handled by
/// following ir analysis phase.
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn remark_tag(input: &str) -> RawParseResult<'_, Vec<String>> {
    delimited(char('"'), separated_list1(char('.'), simple_id), char('"'))
        .parse(input)
}

/// Match to spaces or remarks
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn spaces_or_remarks(input: &str) -> RawParseResult<'_, Vec<Remark>> {
    (
        many0((multispace0, alt((embedded_remark, tail_remark)))),
        multispace0,
    )
        .map(|(contains, _endspace)| {
            contains
                .into_iter()
                .map(|(_space, remark)| remark)
                .collect()
        })
        .parse(input)
}

#[cfg(test)]
mod tests {
    use nom::Finish;

    #[test]
    fn begin() {
        let (res, ()) = super::begin("(*").finish().unwrap();
        assert_eq!(res, "");

        let (res, ()) = super::begin("(**").finish().unwrap();
        assert_eq!(res, "*");
    }

    #[test]
    fn end() {
        let (res, stars) = super::end("***)").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(stars, "**");
    }

    #[test]
    fn middle_star() {
        let (res, stars) = super::middle_star("*b").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(stars, "*b");

        let (res, stars) = super::middle_star("* ").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(stars, "* ");

        assert!(super::middle_star("**").finish().is_err());
        assert!(super::middle_star("*)").finish().is_err());
    }

    #[test]
    fn quoted() {
        let (res, quoted) = super::quoted("`*)`").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(quoted, "`*)`");

        let (res, quoted) = super::quoted("` a `").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(quoted, "` a `");
    }

    #[test]
    fn quoted_end() {
        let (res, stars) =
            super::embedded_remark("(* `*)` should be ignored *)")
                .finish()
                .unwrap();
        assert_eq!(res, "");
        assert_eq!(stars.remark, "`*)` should be ignored");
    }

    #[test]
    fn simple() {
        let (res, stars) =
            super::embedded_remark("(* aaa *)").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(stars.remark, "aaa");
    }

    #[test]
    fn stars() {
        let (res, stars) = super::embedded_remark("(*****)").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(stars.remark, "***");

        let (res, stars) =
            super::embedded_remark("(* *** *)").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(stars.remark, "***");

        let (res, stars) = super::embedded_remark("(* ****)").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(stars.remark, "***");
    }

    #[test]
    fn middle_stars() {
        let (res, stars) =
            super::embedded_remark("(* a * b *)").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(stars.remark, "a * b");
    }

    #[test]
    fn tag() {
        let (res, remark) = super::embedded_remark("(* \"some.tag\" a * b *)")
            .finish()
            .unwrap();
        assert_eq!(res, "");
        assert_eq!(
            remark.tag,
            Some(vec!["some".to_string(), "tag".to_string()])
        );
        assert_eq!(remark.remark, "a * b");
    }

    #[test]
    fn tail_remark() {
        let (res, remark) = super::tail_remark("-- aaa\nbbb").finish().unwrap();
        assert_eq!(res, "bbb");
        assert_eq!(remark.tag, None);
        assert_eq!(remark.remark, "aaa");

        let (res, remark) = super::tail_remark("-- \"some.tag\" aaa\nbbb")
            .finish()
            .unwrap();
        assert_eq!(res, "bbb");
        assert_eq!(
            remark.tag,
            Some(vec!["some".to_string(), "tag".to_string()])
        );
        assert_eq!(remark.remark, "aaa");
        let (res, remark) = super::tail_remark("--\nblub").finish().unwrap();
        assert_eq!(res, "blub");
        assert_eq!(remark.remark, "");
    }

    #[test]
    fn remark_tag() {
        let (res, tag) =
            super::remark_tag(r#""some.name.space""#).finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(
            tag,
            vec!["some".to_string(), "name".to_string(), "space".to_string()]
        );
    }

    #[test]
    fn spaces_or_remarks() {
        let (res, remarks) = super::spaces_or_remarks("").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(remarks, [] as [crate::ast::Remark; 0]);

        let (res, remarks) = super::spaces_or_remarks(
            r"
            -- some comment
            (* embedded comment *)
            ",
        )
        .finish()
        .unwrap();
        assert_eq!(res, "");
        assert_eq!(remarks.len(), 2);
    }
}
