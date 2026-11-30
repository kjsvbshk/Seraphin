#![allow(clippy::unwrap_used)]
//! Tipos de valor de celda: reglas explícitas, sin heurísticas de locale.

use sp_reflow::{CellValue, parse_cell_value};

fn num(value: f64, format: &str) -> CellValue {
    CellValue::Number {
        value,
        format: format.to_string(),
    }
}

fn text(s: &str) -> CellValue {
    CellValue::Text(s.to_string())
}

#[test]
fn integers_and_plain_decimals() {
    assert_eq!(parse_cell_value("163"), num(163.0, "0"));
    assert_eq!(parse_cell_value("1247"), num(1247.0, "0"));
    assert_eq!(parse_cell_value("4.2"), num(4.2, "0.0"));
    assert_eq!(parse_cell_value("0.5"), num(0.5, "0.0"));
    assert_eq!(parse_cell_value("0"), num(0.0, "0"));
}

#[test]
fn percentages() {
    assert_eq!(parse_cell_value("22.2%"), num(0.222, "0.0%"));
    assert_eq!(parse_cell_value("100.0%"), num(1.0, "0.0%"));
    assert_eq!(parse_cell_value("22,2 %"), num(0.222, "0.0%"));
    assert_eq!(parse_cell_value("50%"), num(0.5, "0%"));
    assert_eq!(parse_cell_value("22,2\u{a0}%"), num(0.222, "0.0%"));
}

#[test]
fn negative_percent_and_leading_plus() {
    assert_eq!(parse_cell_value("-5%"), num(-0.05, "0%"));
    assert_eq!(parse_cell_value("-12,5 %"), num(-0.125, "0.0%"));
    assert_eq!(parse_cell_value("+5"), num(5.0, "0"));
    assert_eq!(parse_cell_value("+4.2"), num(4.2, "0.0"));
}

#[test]
fn thousands_and_decimals_in_both_conventions() {
    assert_eq!(parse_cell_value("1.247,5"), num(1247.5, "#,##0.0"));
    assert_eq!(parse_cell_value("1,247.5"), num(1247.5, "#,##0.0"));
    assert_eq!(parse_cell_value("-3,5"), num(-3.5, "0.0"));
    assert_eq!(parse_cell_value("-3.5"), num(-3.5, "0.0"));
}

#[test]
fn repeated_separator_is_thousands_only() {
    assert_eq!(parse_cell_value("1.247.500"), num(1_247_500.0, "#,##0"));
    assert_eq!(parse_cell_value("1,247,500"), num(1_247_500.0, "#,##0"));
}

/// Ruling P9: un único separador seguido de exactamente 3 dígitos es decimal.
#[test]
fn single_separator_with_three_digits_is_decimal() {
    assert_eq!(parse_cell_value("1.247"), num(1.247, "0.000"));
    assert_eq!(parse_cell_value("1,247"), num(1.247, "0.000"));
}

#[test]
fn space_and_nbsp_thousands() {
    assert_eq!(parse_cell_value("1\u{a0}247"), num(1247.0, "#,##0"));
    assert_eq!(parse_cell_value("1\u{a0}247,5"), num(1247.5, "#,##0.0"));
    assert_eq!(
        parse_cell_value("1\u{202f}247\u{202f}500"),
        num(1_247_500.0, "#,##0")
    );
}

#[test]
fn surrounding_whitespace_is_ignored() {
    assert_eq!(parse_cell_value("  163 "), num(163.0, "0"));
    assert_eq!(parse_cell_value("\u{a0}22,2 %\u{a0}"), num(0.222, "0.0%"));
    assert_eq!(parse_cell_value("  CWE-89 "), text("CWE-89"));
}

#[test]
fn currency_keeps_symbol_in_format() {
    assert_eq!(
        parse_cell_value("S/ 1.250,00"),
        num(1250.0, "\"S/\" #,##0.00")
    );
    assert_eq!(parse_cell_value("$1,250.00"), num(1250.0, "\"$\"#,##0.00"));
    assert_eq!(
        parse_cell_value("-$1,250.00"),
        num(-1250.0, "\"$\"#,##0.00")
    );
    assert_eq!(parse_cell_value("$ 99"), num(99.0, "\"$\" #,##0"));
    assert_eq!(parse_cell_value("€1.250,5"), num(1250.5, "\"€\"#,##0.0"));
}

#[test]
fn codes_dates_and_mixed_text_stay_text() {
    for s in [
        "CWE-89",
        "A03:2021",
        "FSB-01",
        "12/05/2026",
        "9.8 alto",
        "0.0.1",
    ] {
        assert_eq!(parse_cell_value(s), text(s), "{s}");
    }
}

#[test]
fn malformed_numbers_stay_text() {
    for s in [
        "(3,5)",
        "1.2.3,4",
        "1,2,3",
        "007",
        "5.",
        ".5",
        "- 3",
        "--3",
        "1 2",
        "12 34",
        "$5%",
        "%",
        "-",
        "$",
        "1.234,56,7",
        "1,5 000",
        "１２",
        "987 654 321",
        "123 456",
        "1 247",
        "1\n247",
        "1\t247",
        "1\u{3000}247",
        "+51 987 654 321",
        "+51\u{a0}987\u{a0}654",
        "1234567890123456789",
        "192.168.100.100",
        "10.100.100.100",
        "inf",
        "NaN",
        "∞",
        "1e5",
        "10-20",
        "10 - 20",
    ] {
        assert_eq!(parse_cell_value(s), text(s), "{s}");
    }
}

#[test]
fn empty_and_blank_are_empty() {
    assert_eq!(parse_cell_value(""), CellValue::Empty);
    assert_eq!(parse_cell_value("  \u{a0} "), CellValue::Empty);
}

#[test]
fn bare_years_are_numbers() {
    assert_eq!(parse_cell_value("2021"), num(2021.0, "0"));
}

#[test]
fn digit_limits_and_ipv4_shape() {
    assert_eq!(
        parse_cell_value("123456789012345"),
        num(123_456_789_012_345.0, "0")
    );
    let long = "9".repeat(400);
    assert_eq!(parse_cell_value(&long), text(&long));
    assert_eq!(parse_cell_value("1.247.500"), num(1_247_500.0, "#,##0"));
}

#[test]
fn ipv4_shape_with_zero_group_is_thousands() {
    assert_eq!(
        parse_cell_value("1.000.000.000"),
        num(1_000_000_000.0, "#,##0")
    );
    assert_eq!(
        parse_cell_value("1.247.500.000"),
        num(1_247_500_000.0, "#,##0")
    );
    assert_eq!(parse_cell_value("192.168.100.100"), text("192.168.100.100"));
    assert_eq!(parse_cell_value("10.100.100.100"), text("10.100.100.100"));
}
