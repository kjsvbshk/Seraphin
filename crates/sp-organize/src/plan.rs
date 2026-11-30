//! Plan de páginas: traduce una operación del usuario a las salidas y las páginas que las forman.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sp_core::{ErrorCode, SpError, SpResult};

use crate::ranges::parse_ranges;

/// Máximo de páginas por salida y de salidas por operación.
pub const MAX_ITEMS: usize = 5000;
const MIN_BLANK_PT: f32 = 3.0;
const MAX_BLANK_PT: f32 = 14400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rotation {
    R0,
    R90,
    R180,
    R270,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PageItem {
    Page {
        source: usize,
        page: u32,
        rotate: Rotation,
    },
    Blank {
        width_pt: f32,
        height_pt: f32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutputPlan {
    pub suffix: String,
    pub items: Vec<PageItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitMode {
    Ranges(Vec<String>),
    Each,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ItemSpec {
    Page {
        source: usize,
        page: u32,
        #[serde(default)]
        rotate: u16,
    },
    Blank {
        blank: [f32; 2],
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Operation {
    Merge,
    Split {
        mode: SplitMode,
    },
    Extract {
        pages: String,
    },
    Delete {
        pages: String,
    },
    Rotate {
        #[serde(deserialize_with = "de_rotations")]
        rotations: BTreeMap<u32, u16>,
    },
    Organize {
        items: Vec<ItemSpec>,
    },
}

/// Las claves JSON son texto; con `tag = "op"` serde las guarda como texto aunque el mapa sea de
/// `u32`, así que se leen como `String` y se convierten aquí.
fn de_rotations<'de, D>(d: D) -> Result<BTreeMap<u32, u16>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let raw = BTreeMap::<String, u16>::deserialize(d)?;
    raw.into_iter()
        .map(|(k, v)| {
            k.parse::<u32>().map(|k| (k, v)).map_err(|_| {
                serde::de::Error::custom(format!("la clave de página {k:?} no es un número"))
            })
        })
        .collect()
}

/// Calcula las salidas de `op` sobre documentos con `page_counts` páginas.
pub fn plan(op: &Operation, page_counts: &[u32]) -> SpResult<Vec<OutputPlan>> {
    match op {
        Operation::Merge => merge(page_counts),
        Operation::Split { mode } => {
            let n = single(page_counts)?;
            match mode {
                SplitMode::Each => split_each(n),
                SplitMode::Ranges(groups) => split_ranges(groups, n),
            }
        }
        Operation::Extract { pages } => {
            let n = single(page_counts)?;
            let items = parse_ranges(pages, n)?
                .into_iter()
                .map(|p| page(0, p))
                .collect();
            Ok(vec![OutputPlan {
                suffix: "-extraido".into(),
                items,
            }])
        }
        Operation::Delete { pages } => delete(pages, single(page_counts)?),
        Operation::Rotate { rotations } => rotate(rotations, single(page_counts)?),
        Operation::Organize { items } => organize(items, page_counts),
    }
}

fn too_large() -> SpError {
    SpError::with_user_detail(
        ErrorCode::TooLarge,
        format!("La operación supera el máximo de {MAX_ITEMS} páginas o archivos de salida."),
    )
}

fn unsupported(msg: impl Into<String>) -> SpError {
    SpError::with_user_detail(ErrorCode::Unsupported, msg)
}

fn page(source: usize, page: u32) -> PageItem {
    PageItem::Page {
        source,
        page,
        rotate: Rotation::R0,
    }
}

/// Número de páginas del único documento de las operaciones de una sola entrada.
fn single(page_counts: &[u32]) -> SpResult<u32> {
    match page_counts {
        [n] if *n == 0 => Err(SpError::new(ErrorCode::NoPages)),
        [n] => Ok(*n),
        _ => Err(unsupported(
            "Esta operación necesita exactamente un documento.",
        )),
    }
}

fn merge(page_counts: &[u32]) -> SpResult<Vec<OutputPlan>> {
    if page_counts.len() < 2 {
        return Err(unsupported("Para unir necesitas al menos dos documentos."));
    }
    if page_counts.contains(&0) {
        return Err(SpError::new(ErrorCode::NoPages));
    }
    let total: u64 = page_counts.iter().map(|&n| u64::from(n)).sum();
    if total > MAX_ITEMS as u64 {
        return Err(too_large());
    }
    let items = page_counts
        .iter()
        .enumerate()
        .flat_map(|(s, &n)| (1..=n).map(move |p| page(s, p)))
        .collect();
    Ok(vec![OutputPlan {
        suffix: "-unido".into(),
        items,
    }])
}

fn part_suffix(i: usize) -> String {
    format!("-parte-{}", i + 1)
}

fn split_each(n: u32) -> SpResult<Vec<OutputPlan>> {
    if n as usize > MAX_ITEMS {
        return Err(too_large());
    }
    Ok((1..=n)
        .enumerate()
        .map(|(i, p)| OutputPlan {
            suffix: part_suffix(i),
            items: vec![page(0, p)],
        })
        .collect())
}

fn split_ranges(groups: &[String], n: u32) -> SpResult<Vec<OutputPlan>> {
    if groups.is_empty() {
        return Err(unsupported("Indica al menos un rango para dividir."));
    }
    if groups.len() > MAX_ITEMS {
        return Err(too_large());
    }
    let mut total = 0usize;
    let mut out = Vec::with_capacity(groups.len());
    for (i, g) in groups.iter().enumerate() {
        let pages = parse_ranges(g, n)?;
        total += pages.len();
        if total > MAX_ITEMS {
            return Err(too_large());
        }
        out.push(OutputPlan {
            suffix: part_suffix(i),
            items: pages.into_iter().map(|p| page(0, p)).collect(),
        });
    }
    Ok(out)
}

fn delete(pages: &str, n: u32) -> SpResult<Vec<OutputPlan>> {
    let removed: BTreeSet<u32> = parse_ranges(pages, n)?.into_iter().collect();
    // `removed` tiene como mucho MAX_ITEMS elementos, todos dentro de 1..=n.
    let keep = u64::from(n) - removed.len() as u64;
    if keep == 0 {
        return Err(SpError::new(ErrorCode::NoPages));
    }
    if keep > MAX_ITEMS as u64 {
        return Err(too_large());
    }
    let items = (1..=n)
        .filter(|p| !removed.contains(p))
        .map(|p| page(0, p))
        .collect();
    Ok(vec![OutputPlan {
        suffix: "-sin-paginas".into(),
        items,
    }])
}

fn rotation(deg: u16) -> Option<Rotation> {
    match deg % 360 {
        0 => Some(Rotation::R0),
        90 => Some(Rotation::R90),
        180 => Some(Rotation::R180),
        270 => Some(Rotation::R270),
        _ => None,
    }
}

fn bad_degrees() -> SpError {
    unsupported("Los giros válidos son múltiplos de 90 grados.")
}

fn rotate(rotations: &BTreeMap<u32, u16>, n: u32) -> SpResult<Vec<OutputPlan>> {
    if rotations.is_empty() {
        return Err(unsupported("Elige al menos una página para girar."));
    }
    if n as usize > MAX_ITEMS {
        return Err(too_large());
    }
    let mut by_page = BTreeMap::new();
    for (&p, &deg) in rotations {
        if p == 0 || p > n {
            return Err(unsupported(format!(
                "La página {p} no existe; el documento tiene {n} páginas."
            )));
        }
        by_page.insert(p, rotation(deg).ok_or_else(bad_degrees)?);
    }
    let items = (1..=n)
        .map(|p| PageItem::Page {
            source: 0,
            page: p,
            rotate: by_page.get(&p).copied().unwrap_or(Rotation::R0),
        })
        .collect();
    Ok(vec![OutputPlan {
        suffix: "-rotado".into(),
        items,
    }])
}

fn organize(specs: &[ItemSpec], page_counts: &[u32]) -> SpResult<Vec<OutputPlan>> {
    if specs.is_empty() {
        return Err(SpError::new(ErrorCode::NoPages));
    }
    if specs.len() > MAX_ITEMS {
        return Err(too_large());
    }
    let mut items = Vec::with_capacity(specs.len());
    for spec in specs {
        items.push(match *spec {
            ItemSpec::Page { source, page: p, rotate } => {
                let Some(&n) = page_counts.get(source) else {
                    return Err(unsupported("Una de las páginas apunta a un documento que no existe."));
                };
                if p == 0 || p > n {
                    return Err(unsupported(format!(
                        "La página {p} no existe; el documento tiene {n} páginas."
                    )));
                }
                PageItem::Page { source, page: p, rotate: rotation(rotate).ok_or_else(bad_degrees)? }
            }
            ItemSpec::Blank { blank: [w, h] } => {
                let ok = |v: f32| v.is_finite() && (MIN_BLANK_PT..=MAX_BLANK_PT).contains(&v);
                if !ok(w) || !ok(h) {
                    return Err(unsupported(format!(
                        "Una página en blanco debe medir entre {MIN_BLANK_PT} y {MAX_BLANK_PT} puntos por lado."
                    )));
                }
                PageItem::Blank { width_pt: w, height_pt: h }
            }
        });
    }
    Ok(vec![OutputPlan {
        suffix: "-organizado".into(),
        items,
    }])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn p(source: usize, page: u32) -> PageItem {
        PageItem::Page {
            source,
            page,
            rotate: Rotation::R0,
        }
    }

    fn bad(op: Operation, counts: &[u32], code: ErrorCode) -> SpError {
        let e = plan(&op, counts).unwrap_err();
        assert_eq!(e.code, code, "{op:?}");
        if code == ErrorCode::Unsupported {
            assert!(e.user_detail, "{op:?}");
        }
        e
    }

    fn json(s: &str) -> Operation {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn merge_two_documents() {
        let out = plan(&Operation::Merge, &[2, 3]).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].suffix, "-unido");
        assert_eq!(
            out[0].items,
            vec![p(0, 1), p(0, 2), p(1, 1), p(1, 2), p(1, 3)]
        );
    }

    #[test]
    fn merge_needs_two_and_bounds() {
        bad(Operation::Merge, &[3], ErrorCode::Unsupported);
        bad(Operation::Merge, &[], ErrorCode::Unsupported);
        bad(Operation::Merge, &[2, 0], ErrorCode::NoPages);
        bad(Operation::Merge, &[3000, 3000], ErrorCode::TooLarge);
        bad(Operation::Merge, &[u32::MAX, u32::MAX], ErrorCode::TooLarge);
    }

    #[test]
    fn split_each() {
        let out = plan(
            &Operation::Split {
                mode: SplitMode::Each,
            },
            &[3],
        )
        .unwrap();
        let suf: Vec<_> = out.iter().map(|o| o.suffix.as_str()).collect();
        assert_eq!(suf, ["-parte-1", "-parte-2", "-parte-3"]);
        assert_eq!(out[2].items, vec![p(0, 3)]);
    }

    #[test]
    fn split_each_too_many_outputs() {
        bad(
            Operation::Split {
                mode: SplitMode::Each,
            },
            &[5001],
            ErrorCode::TooLarge,
        );
        bad(
            Operation::Split {
                mode: SplitMode::Each,
            },
            &[u32::MAX],
            ErrorCode::TooLarge,
        );
    }

    #[test]
    fn split_ranges() {
        let op = Operation::Split {
            mode: SplitMode::Ranges(vec!["1-3".into(), "4-".into()]),
        };
        let out = plan(&op, &[5]).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].suffix, "-parte-2");
        assert_eq!(out[1].items, vec![p(0, 4), p(0, 5)]);
    }

    #[test]
    fn split_ranges_errors() {
        bad(
            Operation::Split {
                mode: SplitMode::Ranges(vec![]),
            },
            &[5],
            ErrorCode::Unsupported,
        );
        bad(
            Operation::Split {
                mode: SplitMode::Ranges(vec!["1".into(), "9".into()]),
            },
            &[5],
            ErrorCode::Unsupported,
        );
        let many = vec!["1".to_string(); 6000];
        bad(
            Operation::Split {
                mode: SplitMode::Ranges(many),
            },
            &[5],
            ErrorCode::TooLarge,
        );
    }

    #[test]
    fn split_ranges_total_pages_bounded() {
        let groups = vec!["1-1000".to_string(); 6];
        bad(
            Operation::Split {
                mode: SplitMode::Ranges(groups),
            },
            &[1000],
            ErrorCode::TooLarge,
        );
    }

    #[test]
    fn single_document_operations_reject_other_counts() {
        let op = Operation::Extract { pages: "1".into() };
        bad(op.clone(), &[2, 2], ErrorCode::Unsupported);
        bad(op, &[], ErrorCode::Unsupported);
    }

    #[test]
    fn extract_keeps_order() {
        let out = plan(
            &Operation::Extract {
                pages: "3,1-2".into(),
            },
            &[4],
        )
        .unwrap();
        assert_eq!(out[0].suffix, "-extraido");
        assert_eq!(out[0].items, vec![p(0, 3), p(0, 1), p(0, 2)]);
    }

    #[test]
    fn delete_dedups_and_keeps_rest() {
        let out = plan(
            &Operation::Delete {
                pages: "2,2,4".into(),
            },
            &[5],
        )
        .unwrap();
        assert_eq!(out[0].suffix, "-sin-paginas");
        assert_eq!(out[0].items, vec![p(0, 1), p(0, 3), p(0, 5)]);
    }

    #[test]
    fn delete_everything_is_no_pages() {
        bad(
            Operation::Delete {
                pages: "1-3,2".into(),
            },
            &[3],
            ErrorCode::NoPages,
        );
    }

    #[test]
    fn delete_huge_document_is_too_large() {
        bad(
            Operation::Delete { pages: "1".into() },
            &[4_000_000_000],
            ErrorCode::TooLarge,
        );
    }

    #[test]
    fn rotate_applies_to_all_pages() {
        let mut r = BTreeMap::new();
        r.insert(2, 90);
        r.insert(3, 450);
        let out = plan(&Operation::Rotate { rotations: r }, &[3]).unwrap();
        assert_eq!(out[0].suffix, "-rotado");
        let rot = |i: usize| match &out[0].items[i] {
            PageItem::Page { rotate, .. } => *rotate,
            PageItem::Blank { .. } => unreachable!(),
        };
        assert_eq!(
            (rot(0), rot(1), rot(2)),
            (Rotation::R0, Rotation::R90, Rotation::R90)
        );
    }

    #[test]
    fn rotate_errors() {
        let one = |page, deg| Operation::Rotate {
            rotations: BTreeMap::from([(page, deg)]),
        };
        bad(one(1, 45), &[3], ErrorCode::Unsupported);
        bad(one(4, 90), &[3], ErrorCode::Unsupported);
        bad(one(0, 90), &[3], ErrorCode::Unsupported);
        bad(
            Operation::Rotate {
                rotations: BTreeMap::new(),
            },
            &[3],
            ErrorCode::Unsupported,
        );
        bad(one(1, 90), &[6000], ErrorCode::TooLarge);
        bad(one(1, u16::MAX), &[3], ErrorCode::Unsupported);
    }

    #[test]
    fn organize_mixes_sources_and_blanks() {
        let op = Operation::Organize {
            items: vec![
                ItemSpec::Page {
                    source: 1,
                    page: 2,
                    rotate: 270,
                },
                ItemSpec::Blank {
                    blank: [595.0, 842.0],
                },
                ItemSpec::Page {
                    source: 0,
                    page: 1,
                    rotate: 0,
                },
            ],
        };
        let out = plan(&op, &[2, 2]).unwrap();
        assert_eq!(out[0].suffix, "-organizado");
        assert_eq!(
            out[0].items,
            vec![
                PageItem::Page {
                    source: 1,
                    page: 2,
                    rotate: Rotation::R270
                },
                PageItem::Blank {
                    width_pt: 595.0,
                    height_pt: 842.0
                },
                p(0, 1),
            ]
        );
    }

    #[test]
    fn organize_errors() {
        let page = |source, page, rotate| Operation::Organize {
            items: vec![ItemSpec::Page {
                source,
                page,
                rotate,
            }],
        };
        let blank = |w, h| Operation::Organize {
            items: vec![ItemSpec::Blank { blank: [w, h] }],
        };
        bad(page(2, 1, 0), &[2, 2], ErrorCode::Unsupported);
        bad(page(0, 3, 0), &[2, 2], ErrorCode::Unsupported);
        bad(page(0, 0, 0), &[2, 2], ErrorCode::Unsupported);
        bad(page(0, 1, 10), &[2, 2], ErrorCode::Unsupported);
        bad(blank(2.0, 100.0), &[1], ErrorCode::Unsupported);
        bad(blank(100.0, 14401.0), &[1], ErrorCode::Unsupported);
        bad(blank(f32::NAN, 100.0), &[1], ErrorCode::Unsupported);
        bad(blank(f32::INFINITY, 100.0), &[1], ErrorCode::Unsupported);
        bad(
            Operation::Organize { items: vec![] },
            &[1],
            ErrorCode::NoPages,
        );
        let many = vec![
            ItemSpec::Page {
                source: 0,
                page: 1,
                rotate: 0
            };
            5001
        ];
        bad(
            Operation::Organize { items: many },
            &[1],
            ErrorCode::TooLarge,
        );
        assert!(plan(&blank(3.0, 14400.0), &[1]).is_ok());
    }

    #[test]
    fn serde_shapes() {
        assert_eq!(json(r#"{"op":"merge"}"#), Operation::Merge);
        assert_eq!(
            json(r#"{"op":"split","mode":"each"}"#),
            Operation::Split {
                mode: SplitMode::Each
            }
        );
        assert_eq!(
            json(r#"{"op":"split","mode":{"ranges":["1-3","4-"]}}"#),
            Operation::Split {
                mode: SplitMode::Ranges(vec!["1-3".into(), "4-".into()])
            }
        );
        assert_eq!(
            json(r#"{"op":"extract","pages":"1-2"}"#),
            Operation::Extract {
                pages: "1-2".into()
            }
        );
        assert_eq!(
            json(r#"{"op":"delete","pages":"3"}"#),
            Operation::Delete { pages: "3".into() }
        );
        assert_eq!(
            json(r#"{"op":"rotate","rotations":{"1":90,"3":270}}"#),
            Operation::Rotate {
                rotations: BTreeMap::from([(1, 90), (3, 270)])
            }
        );
        let organize = r#"{"op":"organize","items":[{"source":0,"page":2,"rotate":90},{"source":1,"page":1},{"blank":[595,842]}]}"#;
        assert_eq!(
            json(organize),
            Operation::Organize {
                items: vec![
                    ItemSpec::Page {
                        source: 0,
                        page: 2,
                        rotate: 90
                    },
                    ItemSpec::Page {
                        source: 1,
                        page: 1,
                        rotate: 0
                    },
                    ItemSpec::Blank {
                        blank: [595.0, 842.0]
                    },
                ]
            }
        );
    }

    #[test]
    fn serde_rejects_garbage() {
        for s in [
            r#"{"op":"explode"}"#,
            r#"{"op":"split","mode":"half"}"#,
            r#"{"op":"rotate","rotations":{"x":90}}"#,
            r#"{"op":"rotate","rotations":{"1":-90}}"#,
            r#"{"op":"organize","items":[{"page":1}]}"#,
            r#"{"op":"organize","items":[{"source":-1,"page":1}]}"#,
            r#"{"op":"extract"}"#,
        ] {
            assert!(serde_json::from_str::<Operation>(s).is_err(), "{s}");
        }
    }

    #[test]
    fn serde_roundtrip() {
        let op = Operation::Organize {
            items: vec![
                ItemSpec::Page {
                    source: 0,
                    page: 1,
                    rotate: 90,
                },
                ItemSpec::Blank {
                    blank: [10.0, 20.0],
                },
            ],
        };
        let back: Operation = serde_json::from_str(&serde_json::to_string(&op).unwrap()).unwrap();
        assert_eq!(back, op);
    }
}
