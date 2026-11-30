/**
 * Índices de las páginas visibles en el área de scroll, ampliados con `overscan` páginas a cada
 * lado. `gap` es el hueco vertical entre páginas.
 */
export function visiblePages(
  pageHeights: readonly number[],
  scrollTop: number,
  viewportH: number,
  overscan = 2,
  gap = 0,
): number[] {
  const n = pageHeights.length;
  if (n === 0) return [];
  const bottom = scrollTop + viewportH;
  let top = 0;
  let first = -1;
  let last = -1;
  for (let i = 0; i < n; i++) {
    const end = top + pageHeights[i];
    if (end > scrollTop && top < bottom) {
      if (first < 0) first = i;
      last = i;
    } else if (top >= bottom) {
      break;
    }
    top = end + gap;
  }
  if (first < 0) first = last = scrollTop <= 0 ? 0 : n - 1;
  const from = Math.max(0, first - overscan);
  const to = Math.min(n - 1, last + overscan);
  const out: number[] = [];
  for (let i = from; i <= to; i++) out.push(i);
  return out;
}
