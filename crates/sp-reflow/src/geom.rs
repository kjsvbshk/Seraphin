//! Utilidades geométricas compartidas: unión de cajas, mediana y agrupación en filas por línea base.

use sp_pdf::Rect;

/// Dos líneas base a menos de esta fracción del tamaño de letra son la misma fila.
pub(crate) const SAME_BASELINE: f32 = 0.3;
/// Un tramo más pequeño que esta fracción del tamaño de su fila es superíndice/subíndice…
pub(crate) const SCRIPT_SIZE: f32 = 0.75;
/// …si su línea base está a menos de esta fracción del tamaño de la fila.
pub(crate) const SCRIPT_SHIFT: f32 = 0.6;

/// Solape horizontal (fracción del más estrecho) a partir del cual un superíndice candidato está
/// encima de un elemento de la fila y no a su lado.
pub(crate) const SCRIPT_OVERLAP: f32 = 0.3;

/// Unión de las cajas; `None` si no hay ninguna.
pub(crate) fn union_all(mut rects: impl Iterator<Item = Rect>) -> Option<Rect> {
    let first = rects.next()?;
    Some(rects.fold(first, |acc, r| acc.union(&r)))
}

/// Mediana (la menor de las dos centrales si hay un número par); `None` si está vacío.
pub(crate) fn median(values: &mut [f32]) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f32::total_cmp);
    Some(values[(values.len() - 1) / 2])
}

/// Lo que la agrupación en filas necesita saber de cada elemento (glifo o palabra).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Item {
    pub baseline: f32,
    pub size: f32,
    pub x0: f32,
    pub x1: f32,
}

/// Fila: índices de los elementos de izquierda a derecha, con la línea base y el tamaño del
/// elemento más grande (el que manda frente a superíndices y subíndices).
#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub members: Vec<usize>,
    pub baseline: f32,
    pub size: f32,
}

/// Agrupa elementos en filas por línea base, de arriba abajo.
///
/// Un elemento entra en una fila si su línea base dista ≤ [`SAME_BASELINE`] × tamaño. Después,
/// una fila de letra pequeña (< [`SCRIPT_SIZE`] × tamaño) desplazada ≤ [`SCRIPT_SHIFT`] × tamaño
/// respecto a una fila vecina, horizontalmente junto a alguno de sus elementos y sin quedar encima
/// o debajo de ninguno (solape > [`SCRIPT_OVERLAP`]), se une a ella
/// (superíndices, subíndices y llamadas de nota).
pub(crate) fn group_rows(items: &[Item]) -> Vec<Row> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        items[a]
            .baseline
            .total_cmp(&items[b].baseline)
            .then(items[a].x0.total_cmp(&items[b].x0))
    });

    let mut rows: Vec<Row> = Vec::new();
    for i in order {
        let it = items[i];
        match rows.last_mut() {
            Some(row)
                if (it.baseline - row.baseline).abs() <= SAME_BASELINE * row.size.max(it.size) =>
            {
                row.members.push(i);
                if it.size > row.size {
                    row.size = it.size;
                    row.baseline = it.baseline;
                }
            }
            _ => rows.push(Row {
                members: vec![i],
                baseline: it.baseline,
                size: it.size,
            }),
        }
    }

    merge_scripts(items, &mut rows);
    for row in &mut rows {
        row.members
            .sort_by(|&a, &b| items[a].x0.total_cmp(&items[b].x0));
    }
    rows
}

/// Une cada fila de superíndices/subíndices a la fila vecina (anterior o siguiente) que la acoge.
fn merge_scripts(items: &[Item], rows: &mut Vec<Row>) {
    let mut i = 0;
    while i < rows.len() {
        let host = [i.checked_sub(1), Some(i + 1)]
            .into_iter()
            .flatten()
            .filter(|&j| j < rows.len())
            .find(|&j| is_script_of(items, &rows[i], &rows[j]));
        match host {
            Some(j) => {
                let script = rows.remove(i);
                let j = if j > i { j - 1 } else { j };
                rows[j].members.extend(script.members);
                // Se vuelve a mirar la fila que ahora ocupa la posición `i`.
                i = i.min(j);
            }
            None => i += 1,
        }
    }
}

fn is_script_of(items: &[Item], script: &Row, host: &Row) -> bool {
    if script.size >= SCRIPT_SIZE * host.size
        || (script.baseline - host.baseline).abs() > SCRIPT_SHIFT * host.size
    {
        return false;
    }
    let reach = host.size;
    script.members.iter().all(|&s| {
        let s = items[s];
        let near = host.members.iter().any(|&h| {
            let h = items[h];
            s.x0 <= h.x1 + reach && h.x0 - reach <= s.x1
        });
        // Encima o debajo de un elemento de la fila no es un superíndice, es otra línea.
        let over = host.members.iter().any(|&h| {
            let h = items[h];
            let overlap = s.x1.min(h.x1) - s.x0.max(h.x0);
            overlap > SCRIPT_OVERLAP * (s.x1 - s.x0).min(h.x1 - h.x0)
        });
        near && !over
    })
}
