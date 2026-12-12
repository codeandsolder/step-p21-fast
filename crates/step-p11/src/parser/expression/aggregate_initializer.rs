use super::{
    super::combinator::{
        EsprParser, ParseResult, char, comma_separated, opt, tuple,
    },
    expression, simple_expression,
};
use crate::ast::{Element, Expression};

/// 169 `aggregate_initializer` = `[` \[ [element] { `,` [element] } \] `]` .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn aggregate_initializer(input: &str) -> ParseResult<'_, Expression> {
    tuple((
        char('['),
        opt(comma_separated(element)).map(Option::unwrap_or_default),
        char(']'),
    ))
    .map(
        |(_open, elements, _close)| Expression::AggregateInitializer {
            elements,
        },
    )
    .parse(input)
}

/// 203 element = [expression] \[ `:` [repetition] \] .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn element(input: &str) -> ParseResult<'_, Element> {
    tuple((expression, opt(tuple((char(':'), repetition)))))
        .map(|(expr, opt)| Element {
            expr,
            repetition: opt.map(|(_comma, r)| r),
        })
        .parse(input)
}

/// 287 repetition = [`numeric_expression`] .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn repetition(input: &str) -> ParseResult<'_, Expression> {
    numeric_expression(input)
}

/// 262 `numeric_expression` = [`simple_expression`] .
///
/// # Errors
/// Returns a parse error if the input does not satisfy the corresponding
/// EXPRESS grammar production.
pub fn numeric_expression(input: &str) -> ParseResult<'_, Expression> {
    simple_expression(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{BinaryOperator, Literal, UnaryOperator};
    use nom::Finish;

    #[test]
    fn aggregate_initializer_empty() {
        let (res, (_expr, _remarks)) =
            super::expression("[]").finish().unwrap();
        assert_eq!(res, "");
    }

    #[test]
    fn aggregate_initializer() {
        let (res, (expr, _remarks)) =
            super::expression("[1, 3, 6, 9*8, -12]").finish().unwrap();
        assert_eq!(res, "");
        assert_eq!(
            expr,
            Expression::AggregateInitializer {
                elements: vec![
                    Element {
                        expr: Expression::Literal(Literal::Integer(1)),
                        repetition: None,
                    },
                    Element {
                        expr: Expression::Literal(Literal::Integer(3)),
                        repetition: None,
                    },
                    Element {
                        expr: Expression::Literal(Literal::Integer(6)),
                        repetition: None,
                    },
                    Element {
                        expr: Expression::Binary {
                            op: BinaryOperator::Mul,
                            arg1: Box::new(Expression::Literal(
                                Literal::Integer(9)
                            )),
                            arg2: Box::new(Expression::Literal(
                                Literal::Integer(8)
                            ))
                        },
                        repetition: None,
                    },
                    Element {
                        expr: Expression::Unary {
                            op: UnaryOperator::Minus,
                            arg: Box::new(Expression::Literal(
                                Literal::Integer(12)
                            )),
                        },
                        repetition: None,
                    },
                ]
            }
        );
    }
}
