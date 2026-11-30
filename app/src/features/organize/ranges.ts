/**
 * Rangos de páginas («1-3, 5, 8-») con las mismas reglas que `sp_organize::parse_ranges`. Solo
 * sirve para validar y previsualizar: quien decide es Rust, que vuelve a analizar el texto.
 */

/** Máximo de páginas seleccionadas (como `MAX_ITEMS` en Rust). */
export const MAX_ITEMS = 5000;

type Parsed = { pages: number[] } | { error: string };

function quote(piece: string): string {
  const chars = Array.from(piece.slice(0, 50));
  return chars.length > 24 ? `«${chars.slice(0, 24).join("")}…»` : `«${piece}»`;
}

/** Número de página dentro de `1..=total`, o `null`. */
function pageNumber(text: string, total: number): number | null {
  if (!/^[0-9]+$/.test(text)) return null;
  const n = Number(text);
  return n >= 1 && n <= total ? n : null;
}

function parse(text: string, total: number): Parsed {
  if (total <= 0) return { error: "El documento no tiene páginas." };
  if (text.trim() === "") return { error: "Escribe las páginas que quieres, por ejemplo 1-3, 5, 8-." };
  const pages: number[] = [];
  const invalid = (piece: string): Parsed => ({
    error: `${quote(piece)} no es una página o rango válido; este documento tiene ${total} páginas.`,
  });
  for (const raw of text.split(",")) {
    const piece = raw.trim();
    const dash = piece.indexOf("-");
    const first = (dash < 0 ? piece : piece.slice(0, dash)).trim();
    const a = pageNumber(first, total);
    if (a === null) return invalid(first);
    let b = a;
    if (dash >= 0) {
      const last = piece.slice(dash + 1).trim();
      const end = last === "" ? total : pageNumber(last, total);
      if (end === null) return invalid(last);
      b = end;
    }
    const count = Math.abs(b - a) + 1;
    if (count > MAX_ITEMS - pages.length) {
      return { error: `Seleccionaste demasiadas páginas (el máximo es ${MAX_ITEMS}).` };
    }
    const step = a <= b ? 1 : -1;
    for (let i = 0; i < count; i++) pages.push(a + i * step);
  }
  return { pages };
}

/** Páginas (base 1) en el orden escrito, o `null` si el texto no vale. */
export function parseRanges(text: string, pages: number): number[] | null {
  const result = parse(text, pages);
  return "pages" in result ? result.pages : null;
}

/** Por qué no vale el texto (mensaje en español), o `null` si vale. */
export function rangeError(text: string, pages: number): string | null {
  const result = parse(text, pages);
  return "error" in result ? result.error : null;
}

/** Texto que, analizado, da `pages` en ese orden: los tramos consecutivos se escriben «a-b». */
export function formatRanges(pages: readonly number[]): string {
  const parts: string[] = [];
  let i = 0;
  while (i < pages.length) {
    const step = pages[i + 1] - pages[i];
    let j = i;
    if (step === 1 || step === -1) {
      while (pages[j + 1] - pages[j] === step) j++;
    }
    parts.push(j > i ? `${pages[i]}-${pages[j]}` : `${pages[i]}`);
    i = j + 1;
  }
  return parts.join(", ");
}
