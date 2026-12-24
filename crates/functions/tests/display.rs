//! The text of typed expressions, and the columns they read.

use racewater_functions::rules::{ArithmeticOp, ComparisonOp};
use racewater_functions::{ExprKind, TypedExpr, Value};
use racewater_sql::types::{MAX_LENGTH, SqlType};

const PRICE: SqlType = SqlType::Decimal {
    precision: 10,
    scale: 2,
};
const DOUBLED: SqlType = SqlType::Decimal {
    precision: 20,
    scale: 2,
};

fn expr(kind: ExprKind, data_type: SqlType) -> TypedExpr {
    TypedExpr { kind, data_type }
}

fn column(index: usize, data_type: SqlType) -> TypedExpr {
    expr(ExprKind::Column(index), data_type)
}

fn int(value: i64) -> TypedExpr {
    expr(ExprKind::Literal(Some(Value::Integer(value))), SqlType::Int)
}

fn boxed(e: TypedExpr) -> Box<TypedExpr> {
    Box::new(e)
}

/// An expression of each kind, over the columns `b BOOLEAN, i INT,
/// m DECIMAL(10, 2)`, with its text.
fn expressions() -> Vec<(TypedExpr, &'static str)> {
    let b = || boxed(column(0, SqlType::Boolean));
    let i = || boxed(column(1, SqlType::Int));
    let literal = |value: Value, ty: SqlType| expr(ExprKind::Literal(Some(value)), ty);
    let decimal = |unscaled: i128, precision: u8, scale: u8| {
        literal(
            Value::Decimal(unscaled),
            SqlType::Decimal { precision, scale },
        )
    };
    vec![
        (
            expr(ExprKind::Literal(None), SqlType::Int),
            "CAST(NULL AS INT)",
        ),
        (literal(Value::Boolean(true), SqlType::Boolean), "TRUE"),
        (literal(Value::Boolean(false), SqlType::Boolean), "FALSE"),
        (literal(Value::Integer(-7), SqlType::BigInt), "-7"),
        (literal(Value::Float(1.5), SqlType::Float), "1.5"),
        (literal(Value::Double(2.0), SqlType::Double), "2.0"),
        (decimal(125, 5, 2), "1.25"),
        (decimal(-5, 5, 2), "-0.05"),
        (decimal(7, 5, 0), "7"),
        // A decimal value of another type, which bind never makes, has no
        // point.
        (literal(Value::Decimal(42), SqlType::Int), "42"),
        (
            literal(Value::String("it's".to_owned()), SqlType::Char(4)),
            "'it''s'",
        ),
        (expr(ExprKind::Negate(i()), SqlType::Int), "(-$1)"),
        (expr(ExprKind::Not(b()), SqlType::Boolean), "(NOT $0)"),
        (
            expr(ExprKind::And(b(), b()), SqlType::Boolean),
            "($0 AND $0)",
        ),
        (expr(ExprKind::Or(b(), b()), SqlType::Boolean), "($0 OR $0)"),
        (
            expr(
                ExprKind::IsNull {
                    expr: i(),
                    negated: false,
                },
                SqlType::Boolean,
            ),
            "($1 IS NULL)",
        ),
        (
            expr(
                ExprKind::IsNull {
                    expr: i(),
                    negated: true,
                },
                SqlType::Boolean,
            ),
            "($1 IS NOT NULL)",
        ),
        (
            expr(ExprKind::Cast(i()), SqlType::Varchar(MAX_LENGTH)),
            "CAST($1 AS STRING)",
        ),
        (
            expr(ExprKind::NullIf(i(), boxed(int(0))), SqlType::Int),
            "NULLIF($1, 0)",
        ),
        (
            expr(
                ExprKind::Arithmetic {
                    op: ArithmeticOp::Plus,
                    left: boxed(column(2, PRICE)),
                    right: i(),
                },
                DOUBLED,
            ),
            "($2 + $1)",
        ),
    ]
}

#[test]
fn every_expression_has_its_text() {
    for (e, text) in expressions() {
        assert_eq!(e.to_string(), text);
    }
    let nested = expr(
        ExprKind::Comparison {
            op: ComparisonOp::Gt,
            left: boxed(expr(
                ExprKind::Arithmetic {
                    op: ArithmeticOp::Plus,
                    left: boxed(column(0, SqlType::Int)),
                    right: boxed(int(1)),
                },
                SqlType::Int,
            )),
            right: boxed(int(10)),
        },
        SqlType::Boolean,
    );
    assert_eq!(nested.to_string(), "(($0 + 1) > 10)");
}

#[test]
fn column_refs_lists_each_column_read_from_left_to_right() {
    let refs: Vec<(usize, SqlType)> = expressions()
        .iter()
        .flat_map(|(e, _)| e.column_refs().collect::<Vec<_>>())
        .collect();
    let boolean = (0, SqlType::Boolean);
    let integer = (1, SqlType::Int);
    assert_eq!(
        refs,
        [
            integer, // -$1
            boolean, // NOT $0
            boolean,
            boolean, // $0 AND $0
            boolean,
            boolean, // $0 OR $0
            integer, // $1 IS NULL
            integer, // $1 IS NOT NULL
            integer, // CAST($1 AS STRING)
            integer, // NULLIF($1, 0)
            (2, PRICE),
            integer, // $2 + $1
        ]
    );
    assert_eq!(int(3).column_refs().count(), 0);
}
