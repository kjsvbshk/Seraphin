//! Rangos de páginas escritos por el usuario («1-3, 5, 8-»).

use sp_core::{ErrorCode, SpError, SpResult};

use crate::plan::MAX_ITEMS;

pub(crate) fn user_error(code: ErrorCode, msg: impl Into<String>) -> SpError {
    SpError::with_user_detail(code, msg)
}

/// Trozo de texto del usuario acotado, para citarlo en un mensaje.
fn quote(piece: &str) -> String {
    let mut it = piece.chars();
    let head: String = it.by_ref().take(24).collect();
    if it.next().is_some() {
        format!("«{head}…»")
    } else {
        format!("«{head}»")
    }
}

/// Páginas (base 1) en el orden escrito. Admite `N`, `N-M` (también descendente) y `N-` (hasta la
/// última). Entrada no fiable: no entra en pánico y no reserva más de [`MAX_ITEMS`] páginas.
pub fn parse_ranges(text: &str, pages: u32) -> SpResult<Vec<u32>> {
    if pages == 0 {
        return Err(SpError::new(ErrorCode::NoPages));
    }
    if text.trim().is_empty() {
        return Err(user_error(
            ErrorCode::Unsupported,
            "Escribe las páginas que quieres, por ejemplo 1-3, 5, 8-.",
        ));
    }
    let mut out: Vec<u32> = Vec::new();
    for piece in text.split(',') {
        let piece = piece.trim();
        let (a, b) = match piece.split_once('-') {
            None => {
                let n = number(piece, pages)?;
                (n, n)
            }
            Some((a, b)) => {
                let a = number(a.trim(), pages)?;
                let b = b.trim();
                (
                    a,
                    if b.is_empty() {
                        pages
                    } else {
                        number(b, pages)?
                    },
                )
            }
        };
        let count = usize::try_from(a.abs_diff(b))
            .unwrap_or(usize::MAX)
            .saturating_add(1);
        if count > MAX_ITEMS - out.len() {
            return Err(user_error(
                ErrorCode::TooLarge,
                format!("Seleccionaste demasiadas páginas (el máximo es {MAX_ITEMS})."),
            ));
        }
        if a <= b {
            out.extend(a..=b);
        } else {
            out.extend((b..=a).rev());
        }
    }
    Ok(out)
}

/// Número de página dentro de `1..=pages`; el trozo completo aparece en el mensaje de error.
fn number(s: &str, pages: u32) -> SpResult<u32> {
    let invalid = || {
        user_error(
            ErrorCode::Unsupported,
            format!(
                "{} no es una página o rango válido; este documento tiene {pages} páginas.",
                quote(s)
            ),
        )
    };
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    match s.parse::<u32>() {
        Ok(n) if (1..=pages).contains(&n) => Ok(n),
        _ => Err(invalid()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn bad(text: &str, pages: u32) -> SpError {
        let e = parse_ranges(text, pages).unwrap_err();
        assert_eq!(e.code, ErrorCode::Unsupported, "{text}");
        assert!(e.user_detail, "{text}");
        e
    }

    #[test]
    fn mixed_ranges() {
        assert_eq!(
            parse_ranges("1-3, 5, 8-", 10).unwrap(),
            vec![1, 2, 3, 5, 8, 9, 10]
        );
    }

    #[test]
    fn descending_and_repeated() {
        assert_eq!(parse_ranges("5-3", 10).unwrap(), vec![5, 4, 3]);
        assert_eq!(parse_ranges("1,1", 10).unwrap(), vec![1, 1]);
        assert_eq!(parse_ranges(" 2 - 4 ", 10).unwrap(), vec![2, 3, 4]);
    }

    #[test]
    fn invalid_pieces_name_the_piece() {
        for t in [
            "", "  ", "0", "11", "a", "1--2", "1,,2", "-3", "1-0", "3-11", "+1", "1-2-3",
        ] {
            bad(t, 10);
        }
        assert!(bad("2, 99", 10).detail.unwrap().contains("99"));
        assert!(bad("1, xyz", 10).detail.unwrap().contains("xyz"));
    }

    #[test]
    fn huge_numbers_do_not_overflow() {
        bad("99999999999999999999999", 10);
        bad("1-99999999999999999999999", 10);
        bad("4294967296", 10);
    }

    #[test]
    fn huge_ranges_are_too_large_before_allocating() {
        let e = parse_ranges("1-4000000000", 4_000_000_000).unwrap_err();
        assert_eq!(e.code, ErrorCode::TooLarge);
        let e = parse_ranges("1-3000,1-3000", 4000).unwrap_err();
        assert_eq!(e.code, ErrorCode::TooLarge);
        assert_eq!(parse_ranges("1-5000", 5000).unwrap().len(), 5000);
    }

    #[test]
    fn many_pieces_are_bounded() {
        let text = vec!["1"; 6000].join(",");
        assert_eq!(
            parse_ranges(&text, 3).unwrap_err().code,
            ErrorCode::TooLarge
        );
    }

    #[test]
    fn long_pieces_are_truncated_in_message() {
        let long = "x".repeat(10_000);
        assert!(bad(&long, 3).detail.unwrap().len() < 300);
    }

    #[test]
    fn document_without_pages() {
        assert_eq!(parse_ranges("1", 0).unwrap_err().code, ErrorCode::NoPages);
    }
}
