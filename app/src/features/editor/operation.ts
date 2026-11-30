/** De lo colocado en el editor a la operación `edit`/`sign` y sus imágenes. Sin interfaz. */

import type { DocOperation, PageElement, PlacedElement } from "../../ipc/types";
import { pngBase64 } from "./signature";
import type { PlacedItem } from "./store";

/** Los topes de `sp_docops` (Rust vuelve a comprobarlos). */
export const LIMITS = {
  items: 2000,
  points: 200_000,
  textChars: 5000,
  fontSize: 1000,
  width: 1000,
  images: 50,
  /** Medida o coordenada máxima, en puntos. */
  extent: 20_000,
};

/** Por qué no se puede enviar lo colocado, o `null`. */
export function itemsProblem(items: readonly PlacedItem[]): string | null {
  if (items.length > LIMITS.items) return `Hay demasiados elementos: el máximo son ${LIMITS.items}.`;
  let points = 0;
  const images = new Set<string>();
  for (const { element } of items) {
    switch (element.type) {
      case "text":
        if (element.text.trim() === "") return "Escribe algo en cada texto o bórralo.";
        if ([...element.text].length > LIMITS.textChars) return `Cada texto admite hasta ${LIMITS.textChars} caracteres.`;
        break;
      case "rect":
      case "ellipse":
        if (!element.stroke && !element.fill) return "Cada forma necesita borde o relleno.";
        break;
      case "ink":
        points += element.points.length;
        break;
      case "image":
        images.add(element.stamp.key);
        break;
    }
  }
  if (points > LIMITS.points) return `Los trazos tienen demasiados puntos: el máximo son ${LIMITS.points}.`;
  if (images.size > LIMITS.images) return `Hay demasiadas imágenes distintas: el máximo son ${LIMITS.images}.`;
  return null;
}

/**
 * La operación y las rutas de sus imágenes, en el orden de `source`. Cada imagen viaja una vez;
 * las generadas aquí (la firma) se guardan con `save`, que devuelve su ruta temporal.
 */
export async function buildEditorOperation(
  op: "edit" | "sign",
  items: readonly PlacedItem[],
  save: (base64: string) => Promise<string>,
): Promise<{ op: DocOperation; images: string[] }> {
  const sources = new Map<string, number>();
  const images: string[] = [];
  const placed: PlacedElement[] = [];
  for (const { page, element } of items) {
    if (element.type !== "image") {
      placed.push({ page, element: wire(element) });
      continue;
    }
    const { stamp, at } = element;
    let source = sources.get(stamp.key);
    if (source === undefined) {
      const path = stamp.path ?? (await save(pngBase64(stamp.dataUrl ?? "")));
      source = images.push(path) - 1;
      sources.set(stamp.key, source);
    }
    placed.push({ page, element: { type: "image", at, source } });
  }
  return { op: { op, items: placed }, images };
}

/**
 * El texto sin lo que Rust no escribe (retornos y tabuladores) y con su recuadro estimado dentro
 * de los topes (el PDF no lo usa para recortar).
 */
function wire(element: PageElement): PageElement {
  if (element.type !== "text") return element;
  const { at } = element;
  return {
    ...element,
    at: { ...at, w: Math.min(at.w, LIMITS.extent), h: Math.min(at.h, LIMITS.extent) },
    text: element.text.replace(/\r\n?/g, "\n").replace(/\t/g, "    "),
  };
}
