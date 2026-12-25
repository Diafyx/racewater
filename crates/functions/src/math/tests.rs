// A failure is a panic in tests.
#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use racewater_sql::ast::Ident;
use racewater_sql::types::SqlType;
use racewater_sql::{ErrorKind, Location, Span};

use super::{
    JAVA_CHECKED, MathFunction, Mode, NAMES, bind, compute, decimal_f64, fdlibm, integer,
    java_double, java_f64, java_signum, result_type, round, round_decimal, round_double,
    round_scaled, scale_up, shift_down, sqrt_as_power,
};
use crate::error::EvalErrorKind;
use crate::expr::{Columns, Value};

/// The fewest lines of `java17.txt` each floating point function must have.
const LINES_PER_FUNCTION: usize = 1500;

fn span() -> Span {
    Span::new(Location::new(1, 1), Location::new(1, 4))
}

fn bits(text: &str) -> f64 {
    f64::from_bits(u64::from_str_radix(text, 16).unwrap())
}

/// The same DOUBLE, or both NaN: NaN prints as `NaN` whatever its bits.
fn same(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

#[test]
fn results_match_java_or_are_not_supported() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compat/math/java17.txt");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "cannot read {}: {e}. java17.txt comes from the `java-math` artifact of \
             the java-math CI job, see compat/math/README.md",
            path.display()
        )
    });
    // For each function: the lines, and the lines whose result differs.
    let mut counts: BTreeMap<&str, (usize, Vec<&str>)> = BTreeMap::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split(' ').collect();
        let (name, inputs, expected) = match parts.as_slice() {
            [name, inputs @ .., expected] if (1..=2).contains(&inputs.len()) => {
                (*name, inputs, bits(expected))
            }
            _ => panic!("java17.txt: not `NAME X [Y] RESULT`: {line}"),
        };
        let function = NAMES
            .iter()
            .find(|(n, _)| *n == name)
            .map_or_else(|| panic!("java17.txt: no function {name}"), |(_, f)| *f);
        let function = if function == MathFunction::Log && inputs.len() == 1 {
            MathFunction::Ln
        } else {
            function
        };
        assert!(function.uses_java_math(), "java17.txt: {name}");
        let x = bits(inputs[0]);
        let y = inputs.get(1).map_or(0.0, |y| bits(y));
        let entry = counts.entry(name).or_default();
        entry.0 += 1;
        if !same(java_double(function, x, y), expected) {
            entry.1.push(line);
        }
    }
    let differing: Vec<String> = JAVA_CHECKED
        .iter()
        .filter_map(|function| {
            let (lines, wrong) = counts
                .get(function.name())
                .map_or((0, &[][..]), |(n, w)| (*n, w.as_slice()));
            assert!(
                lines >= LINES_PER_FUNCTION,
                "java17.txt has {lines} lines of {function}"
            );
            (!wrong.is_empty()).then(|| {
                format!(
                    "{function}: {} of {lines} differ, such as {}",
                    wrong.len(),
                    wrong[0]
                )
            })
        })
        .collect();
    assert!(
        differing.is_empty(),
        "these functions give other results than Java: take them out of \
         JAVA_CHECKED\n{}",
        differing.join("\n")
    );
}

#[test]
fn every_floating_point_function_is_in_java_checked_or_rejected() {
    for (name, function) in NAMES {
        let types = [SqlType::Double, SqlType::Double];
        let error = result_type(function, &types, Some(0), &[], span());
        if function.uses_java_math() {
            let error = error.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::NotSupported, "{name}");
            assert!(
                error.message().contains("differ from Java's Math"),
                "{name}: {}",
                error.message()
            );
        } else {
            assert!(!JAVA_CHECKED.contains(&function), "{name}");
        }
    }
}

#[test]
fn every_function_has_its_name() {
    for (name, function) in NAMES {
        if name != "CEILING" {
            assert_eq!(function.name(), name);
            assert_eq!(function.to_string(), name);
        }
    }
    assert_eq!(MathFunction::Ceil.name(), "CEIL");
}

#[test]
fn sqrt_is_java_power_of_a_half() {
    assert_eq!(sqrt_as_power(-0.0).to_bits(), 0.0_f64.to_bits());
    assert_eq!(sqrt_as_power(0.0).to_bits(), 0.0_f64.to_bits());
    assert_eq!(sqrt_as_power(f64::NEG_INFINITY), f64::INFINITY);
    assert_eq!(sqrt_as_power(f64::INFINITY), f64::INFINITY);
    assert!(sqrt_as_power(-4.0).is_nan());
    assert!(sqrt_as_power(f64::NAN).is_nan());
    assert_eq!(sqrt_as_power(2.25), 1.5);
    assert_eq!(java_double(MathFunction::Sqrt, 16.0, 0.0), 4.0);
}

#[test]
fn signum_keeps_zeros_and_nan() {
    assert_eq!(java_signum(-0.0).to_bits(), (-0.0_f64).to_bits());
    assert_eq!(java_signum(0.0).to_bits(), 0.0_f64.to_bits());
    assert!(java_signum(f64::NAN).is_nan());
    assert_eq!(java_signum(-3.5), -1.0);
    assert_eq!(java_signum(f64::INFINITY), 1.0);
}

#[test]
fn java_double_computes_each_function_as_flinks_code() {
    let f = |function, x, y| java_double(function, x, y);
    assert_eq!(f(MathFunction::Power, 2.0, 10.0), 1024.0);
    // Java's documented cases where C's pow gives 1.
    assert!(f(MathFunction::Power, 1.0, f64::NAN).is_nan());
    assert!(f(MathFunction::Power, -1.0, f64::INFINITY).is_nan());
    assert!(f(MathFunction::Power, 1.0, f64::NEG_INFINITY).is_nan());
    assert_eq!(f(MathFunction::Power, f64::NAN, 0.0), 1.0);
    assert_eq!(f(MathFunction::Power, 1.0, 2.0), 1.0);
    assert_eq!(f(MathFunction::Exp, 0.0, 0.0), 1.0);
    assert_eq!(f(MathFunction::Ln, 1.0, 0.0), 0.0);
    assert_eq!(f(MathFunction::Ln, 0.0, 0.0), f64::NEG_INFINITY);
    assert_eq!(f(MathFunction::Log10, 1.0, 0.0), 0.0);
    assert_eq!(f(MathFunction::Log2, 1.0, 0.0), 0.0);
    // LOG(base, x): the base comes first.
    assert_eq!(f(MathFunction::Log, 10.0, 1.0), 0.0);
    assert_eq!(f(MathFunction::Log, 1.0, 8.0), f64::INFINITY);
    assert_eq!(f(MathFunction::Sin, 0.0, 0.0), 0.0);
    assert_eq!(f(MathFunction::Cos, 0.0, 0.0), 1.0);
    assert_eq!(f(MathFunction::Tan, 0.0, 0.0), 0.0);
    assert_eq!(f(MathFunction::Cot, 0.0, 0.0), f64::INFINITY);
    assert_eq!(f(MathFunction::Cot, -0.0, 0.0), f64::NEG_INFINITY);
    assert_eq!(f(MathFunction::Asin, 1.0, 0.0), std::f64::consts::FRAC_PI_2);
    assert_eq!(f(MathFunction::Acos, 1.0, 0.0), 0.0);
    assert_eq!(f(MathFunction::Atan, 0.0, 0.0), 0.0);
    // ATAN2(y, x): y comes first.
    assert_eq!(
        f(MathFunction::Atan2, 1.0, 0.0),
        std::f64::consts::FRAC_PI_2
    );
    assert_eq!(f(MathFunction::Atan2, 0.0, -1.0), std::f64::consts::PI);
    assert_eq!(f(MathFunction::Sinh, 0.0, 0.0), 0.0);
    assert_eq!(f(MathFunction::Cosh, 0.0, 0.0), 1.0);
    assert_eq!(f(MathFunction::Tanh, 0.0, 0.0), 0.0);
    assert_eq!(f(MathFunction::Degrees, std::f64::consts::PI, 0.0), 180.0);
    assert_eq!(f(MathFunction::Radians, 180.0, 0.0), std::f64::consts::PI);
    // Not a function of Java's Math.
    assert!(f(MathFunction::Abs, 1.0, 0.0).is_nan());
}

// Each branch of fdlibm's `exp` and `expm1`, with fdlibm's bits: SINH, COSH
// and TANH call them only on some finite values.
#[test]
fn fdlibm_exp_and_expm1_take_every_branch() {
    let bits = |x: f64| x.to_bits();
    assert!(fdlibm::exp(f64::NAN).is_nan());
    assert_eq!(fdlibm::exp(f64::INFINITY), f64::INFINITY);
    assert_eq!(bits(fdlibm::exp(f64::NEG_INFINITY)), bits(0.0));
    assert_eq!(fdlibm::exp(710.0), f64::INFINITY);
    assert_eq!(fdlibm::exp(-746.0), 0.0);
    // A subnormal result.
    assert_eq!(bits(fdlibm::exp(-740.0)), 0x55);
    assert_eq!(fdlibm::exp(1e-30), 1.0);
    assert_eq!(bits(fdlibm::exp(0.1)), 0x3ff1_aec7_b35a_00d4);
    assert_eq!(bits(fdlibm::exp(-0.5)), 0x3fe3_68b2_fc6f_960a);
    assert_eq!(bits(fdlibm::exp(0.5)), 0x3ffa_6129_8e1e_069c);
    assert_eq!(bits(fdlibm::exp(2.0)), 0x401d_8e64_b8d4_ddae);
    assert!(fdlibm::expm1(f64::NAN).is_nan());
    assert_eq!(fdlibm::expm1(f64::INFINITY), f64::INFINITY);
    assert_eq!(fdlibm::expm1(f64::NEG_INFINITY), -1.0);
    assert_eq!(fdlibm::expm1(710.0), f64::INFINITY);
    assert_eq!(fdlibm::expm1(-40.0), -1.0);
    assert_eq!(fdlibm::expm1(1e-20), 1e-20);
    for (x, expected) in [
        (0.1, 0x3fba_ec7b_35a0_0d3a),
        (-0.5, 0xbfd9_2e9a_0720_d3ec),
        (0.4, 0x3fdf_7a0e_4bee_ff80),
        (1.0, 0x3ffb_7e15_1628_aed2),
        (-2.0, 0xbfeb_ab55_5710_1f8d),
        (40.0, 0x438a_220d_3979_72ea),
        (5.0, 0x4062_6d38_9970_338f),
        (20.0, 0x41bc_eb08_8a68_e804),
    ] {
        assert_eq!(bits(fdlibm::expm1(x)), expected, "expm1({x})");
    }
}

#[test]
fn fdlibm_atan2_keeps_its_last_bits() {
    // fdlibm's way for a huge y / x, where FreeBSD's gives PI / 2.
    assert_eq!(
        fdlibm::atan2(f64::MAX, -1.0).to_bits(),
        0x3ff9_21fb_5444_2d19
    );
    assert_eq!(fdlibm::atan2(-1.0, -1e300), -std::f64::consts::PI);
}

#[test]
fn decimals_become_doubles_as_flinks_double_value() {
    let decimal = |precision, scale| SqlType::Decimal { precision, scale };
    assert_eq!(decimal_f64(125, decimal(5, 2)), 1.25);
    assert_eq!(decimal_f64(-1, decimal(38, 38)), -1e-38);
    // Up to 18 digits: the `long` becomes a DOUBLE, which is divided: two
    // roundings, which here give another DOUBLE than the nearest one.
    let unscaled = 81_764_416_680_803_268;
    assert_eq!(
        decimal_f64(unscaled, decimal(18, 1)),
        8_176_441_668_080_326.0
    );
    // 19 digits: the nearest DOUBLE of the exact value.
    assert_eq!(
        decimal_f64(unscaled, decimal(19, 1)),
        8_176_441_668_080_327.0
    );
    assert_eq!(java_f64(&Value::Integer(-3), SqlType::Int), -3.0);
    assert_eq!(
        java_f64(&Value::Float(0.1), SqlType::Float),
        f64::from(0.1_f32)
    );
    assert_eq!(java_f64(&Value::Double(2.5), SqlType::Double), 2.5);
    assert_eq!(java_f64(&Value::Decimal(5), decimal(2, 1)), 0.5);
    // Binding never gives these.
    assert!(java_f64(&Value::Boolean(true), SqlType::Boolean).is_nan());
    assert!(java_f64(&Value::String("1".to_owned()), SqlType::Char(1)).is_nan());
}

#[test]
fn digits_drop_half_up_or_down() {
    assert_eq!(shift_down(15, 1, Mode::HalfUp), 2);
    assert_eq!(shift_down(-15, 1, Mode::HalfUp), -2);
    assert_eq!(shift_down(14, 1, Mode::HalfUp), 1);
    assert_eq!(shift_down(19, 1, Mode::Down), 1);
    assert_eq!(shift_down(-19, 1, Mode::Down), -1);
    assert_eq!(shift_down(7, 0, Mode::HalfUp), 7);
    let big = 10_i128.pow(38) - 1;
    assert_eq!(shift_down(big, 38, Mode::HalfUp), 1);
    assert_eq!(shift_down(big, 38, Mode::Down), 0);
    assert_eq!(shift_down(big, 39, Mode::HalfUp), 0);
    assert_eq!(shift_down(big, u64::MAX, Mode::HalfUp), 0);
    assert_eq!(round_scaled(125, 2, 1, Mode::HalfUp), (13, 1));
    assert_eq!(round_scaled(125, 2, 5, Mode::HalfUp), (125, 2));
    assert_eq!(round_scaled(125, 0, -1, Mode::Down), (12, -1));
    assert_eq!(scale_up(0, 1000), Some(0));
    assert_eq!(scale_up(3, 2), Some(300));
    assert_eq!(scale_up(3, -1), None);
    assert_eq!(scale_up(3, 39), None);
    assert_eq!(scale_up(i128::MAX, 1), None);
}

#[test]
fn decimals_round_to_the_result_type() {
    let decimal = |precision, scale| SqlType::Decimal { precision, scale };
    // ROUND(1.25 DECIMAL(5, 2), 1) is 1.3 in DECIMAL(5, 1).
    assert_eq!(
        round_decimal(125, 2, 1, Mode::HalfUp, decimal(5, 1)),
        Some(13)
    );
    assert_eq!(
        round_decimal(-125, 2, 1, Mode::Down, decimal(5, 1)),
        Some(-12)
    );
    // Kept when it has no more digits.
    assert_eq!(
        round_decimal(125, 2, 2, Mode::HalfUp, decimal(5, 2)),
        Some(125)
    );
    // 95 rounded to tens is 100, in DECIMAL(3, 0).
    assert_eq!(
        round_decimal(95, 0, -1, Mode::HalfUp, decimal(3, 0)),
        Some(100)
    );
    // Does not fit: NULL.
    let nines = 10_i128.pow(38) - 1;
    assert_eq!(
        round_decimal(nines, 0, -1, Mode::HalfUp, decimal(38, 0)),
        None
    );
    assert_eq!(
        round_decimal(nines, 0, -40, Mode::HalfUp, decimal(38, 0)),
        Some(0)
    );
    // A result type that is not a DECIMAL never comes from binding.
    assert_eq!(round_decimal(125, 2, 1, Mode::HalfUp, SqlType::Int), None);
}

#[test]
fn doubles_round_from_javas_digits() {
    let text = |function, mode, x, digits| round_double(function, mode, x, digits).unwrap();
    let round = MathFunction::Round;
    let truncate = MathFunction::Truncate;
    assert_eq!(text(round, Mode::HalfUp, 2.675, 2), "268e-2");
    assert_eq!(text(round, Mode::HalfUp, -2.5, 0), "-3e0");
    assert_eq!(text(round, Mode::HalfUp, -0.4, 0), "0e0");
    assert_eq!(text(round, Mode::HalfUp, 1_000_000.0, -3), "1000e3");
    assert_eq!(text(round, Mode::HalfUp, 0.125, 5), "125e-3");
    assert_eq!(text(truncate, Mode::Down, -2.675, 2), "-267e-2");
    assert_eq!(text(truncate, Mode::Down, 0.125, 30), "125e-3");
    assert_eq!(text(truncate, Mode::Down, 0.0, 0), "0e0");
    let error = |function, mode, x| round_double(function, mode, x, 0).unwrap_err();
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let e = error(round, Mode::HalfUp, x);
        assert_eq!(e.kind(), EvalErrorKind::JobFails);
        assert!(e.message().contains("NumberFormatException"), "{e}");
    }
    let e = error(truncate, Mode::Down, -1e20);
    assert_eq!(e.kind(), EvalErrorKind::JobFails);
    assert!(e.message().contains("DECIMAL(38, 18)"), "{e}");
    let e = error(truncate, Mode::Down, 1e7);
    assert_eq!(e.kind(), EvalErrorKind::NotSupported);
    let e = error(round, Mode::HalfUp, 1e20);
    assert_eq!(e.kind(), EvalErrorKind::NotSupported);
    let e = error(round, Mode::HalfUp, 1e-4);
    assert_eq!(e.kind(), EvalErrorKind::NotSupported);
}

// Binding never gives these operands; the kernels still answer.
#[test]
fn operands_binding_never_gives() {
    assert_eq!(integer(&Value::Boolean(true)), 0);
    assert_eq!(integer(&Value::Integer(-4)), -4);
    let boolean = Value::Boolean(true);
    assert_eq!(
        round(
            MathFunction::Round,
            Mode::HalfUp,
            (&boolean, SqlType::Boolean),
            0,
            SqlType::Boolean
        ),
        Ok(Some(boolean.clone()))
    );
    assert_eq!(
        compute(
            MathFunction::Abs,
            &[(&boolean, SqlType::Boolean)],
            SqlType::Boolean
        ),
        Ok(Some(boolean))
    );
}

#[test]
fn a_quoted_name_is_no_math_function() {
    let name = Ident {
        value: "ABS".to_owned(),
        quoted: true,
        span: span(),
    };
    assert_eq!(bind(&name, &[], span(), &Columns::default()), Ok(None));
}
