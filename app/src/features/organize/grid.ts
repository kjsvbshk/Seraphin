/** Lo común de las cuadrículas de miniaturas: qué celdas se ven y cómo se recorren. */

import { useEffect, useState, type RefObject } from "react";

/** Claves (`data-cell`) de las celdas de `root` a la vista o cerca. `cells` cambia al cambiar cuáles hay. */
export function useVisibleCells(root: RefObject<HTMLElement | null>, cells: unknown): ReadonlySet<string> {
  const [visible, setVisible] = useState<ReadonlySet<string>>(new Set());
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const observer = new IntersectionObserver(
      (entries) =>
        setVisible((before) => {
          const next = new Set(before);
          for (const e of entries) {
            const key = (e.target as HTMLElement).dataset.cell ?? "";
            if (e.isIntersecting) next.add(key);
            else next.delete(key);
          }
          return next;
        }),
      { root: el, rootMargin: "200px" },
    );
    el.querySelectorAll("[data-cell]").forEach((cell) => observer.observe(cell));
    return () => observer.disconnect();
  }, [root, cells]);
  return visible;
}

export function gridCells(root: HTMLElement | null): HTMLButtonElement[] {
  return Array.from(root?.querySelectorAll<HTMLButtonElement>("[data-cell]") ?? []);
}

/** Cuántas celdas avanza cada flecha arriba o abajo. */
export function columnsOf(cells: HTMLElement[]): number {
  // Columnas: cuántas celdas comparten fila con la primera.
  const columns = Math.max(1, cells.filter((c) => c.offsetTop === cells[0]?.offsetTop).length);
  return columns < cells.length ? columns : 1;
}

/** Desplazamiento de una flecha, en celdas; `undefined` si la tecla no es una flecha. */
export function arrowStep(key: string, cells: HTMLElement[]): number | undefined {
  switch (key) {
    case "ArrowLeft":
      return -1;
    case "ArrowRight":
      return 1;
    case "ArrowUp":
      return -columnsOf(cells);
    case "ArrowDown":
      return columnsOf(cells);
    default:
      return undefined;
  }
}
