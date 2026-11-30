/**
 * Las páginas de «Rotar» y «Organizar», puro y sin interfaz. Lo que hay en la lista de `Item`
 * es lo que se ve y lo que se envía: `toOperation` y `toRotation` no miran nada más. Cada
 * página apunta a su archivo por id, no por posición, así que quitar otro archivo no la cambia.
 */

import type { ItemSpec, OrganizeOperation, PageSize } from "../../ipc/types";

/** Tope del motor (`sp_organize::MAX_ITEMS`) y su mensaje. */
export const MAX_ITEMS = 5000;
export const TOO_MANY = `La operación supera el máximo de ${MAX_ITEMS} páginas o archivos de salida.`;

/** Lados que admite una página en blanco, en puntos. */
const MIN_BLANK = 3;
const MAX_BLANK = 14400;
const A4: PageSize = [595.28, 841.89];

export type Turn = 0 | 90 | 180 | 270;

export type Item =
  /** `size` es el tamaño de la página tal como está en el archivo; `rotate`, lo que se le suma. */
  | { id: string; kind: "page"; source: string; page: number; rotate: Turn; size: PageSize }
  /** `size` es ya el que se ve: girar una página en blanco cambia sus lados. */
  | { id: string; kind: "blank"; size: PageSize };

export interface Source {
  id: string;
  path: string;
  status: "loading" | "ready" | "password" | "error";
  password?: string;
  pages?: PageSize[];
}

export interface Arrangement {
  items: Item[];
  /** Archivos cuyas páginas ya se añadieron, con las medidas que tenían. */
  seeded: Record<string, string>;
}

export const EMPTY: Arrangement = { items: [], seeded: {} };

export function displaySize(item: Item): PageSize {
  const [w, h] = item.size;
  return item.kind === "page" && item.rotate % 180 !== 0 ? [h, w] : [w, h];
}

/** Lleva la página de `from` a `to`. */
export function move(items: Item[], from: number, to: number): Item[] {
  if (from === to || from < 0 || to < 0 || from >= items.length || to >= items.length) return items;
  const out = [...items];
  const [item] = out.splice(from, 1);
  out.splice(to, 0, item);
  return out;
}

/** Desplaza las marcadas `offset` puestos (negativo: hacia el principio) sin cambiar su orden. */
export function moveBy(items: Item[], ids: ReadonlySet<string>, offset: number): Item[] {
  const out = [...items];
  const step = Math.sign(offset);
  let moved = false;
  for (let n = 0; n < Math.abs(offset); n++) {
    let any = false;
    // Se recorre desde el borde hacia el que se mueven.
    for (let k = 1; k < out.length; k++) {
      const i = step < 0 ? k : out.length - 1 - k;
      const j = i + step;
      if (ids.has(out[i].id) && !ids.has(out[j].id)) {
        [out[i], out[j]] = [out[j], out[i]];
        any = true;
      }
    }
    if (!any) break;
    moved = true;
  }
  return moved ? out : items;
}

/** Gira las marcadas `delta` grados (múltiplo de 90; positivo: en el sentido del reloj). */
export function rotate(items: Item[], ids: ReadonlySet<string>, delta: number): Item[] {
  return items.map((item) => {
    if (!ids.has(item.id)) return item;
    if (item.kind === "blank") {
      return delta % 180 === 0 ? item : { ...item, size: [item.size[1], item.size[0]] };
    }
    return { ...item, rotate: ((((item.rotate + delta) % 360) + 360) % 360) as Turn };
  });
}

export function remove(items: Item[], ids: ReadonlySet<string>): Item[] {
  return items.filter((i) => !ids.has(i.id));
}

let blanks = 0;

const side = (v: number) => Math.min(MAX_BLANK, Math.max(MIN_BLANK, v));

/** Inserta en `at` una página en blanco del tamaño de la anterior (o de la siguiente). */
export function insertBlank(items: Item[], at: number): Item[] {
  const neighbour = items[at - 1] ?? items[at];
  const [w, h] = neighbour ? displaySize(neighbour) : A4;
  const size: PageSize = w > 0 && h > 0 ? [side(w), side(h)] : A4;
  const blank: Item = { id: `blank-${++blanks}`, kind: "blank", size };
  return [...items.slice(0, at), blank, ...items.slice(at)];
}

/**
 * Ajusta la lista a los archivos: fuera las páginas de los que ya no están y al final las de los
 * que acaban de abrirse. Devuelve el mismo objeto si no hay nada que cambiar.
 */
export function sync(arrangement: Arrangement, sources: readonly Source[]): Arrangement {
  if (sources.length === 0) {
    return arrangement.items.length || Object.keys(arrangement.seeded).length ? EMPTY : arrangement;
  }
  const present = new Set(sources.map((s) => s.id));
  let { items, seeded } = arrangement;
  const drop = (id: string) => {
    items = items.filter((i) => i.kind !== "page" || i.source !== id);
    seeded = { ...seeded };
    delete seeded[id];
  };
  for (const id of Object.keys(seeded)) if (!present.has(id)) drop(id);
  for (const { id, status, pages } of sources) {
    if (status !== "ready" || !pages) continue;
    const measures = JSON.stringify(pages);
    if (seeded[id] === measures) continue;
    // Si cambió en disco desde la última vez, sus páginas se vuelven a leer.
    if (id in seeded) drop(id);
    items = items.concat(
      pages.map((size, i): Item => ({ id: `${id}:${i + 1}`, kind: "page", source: id, page: i + 1, rotate: 0, size })),
    );
    seeded = { ...seeded, [id]: measures };
  }
  return items === arrangement.items && seeded === arrangement.seeded ? arrangement : { items, seeded };
}

/**
 * La operación `organize` y sus entradas: solo los archivos de los que queda alguna página, en el
 * orden de la lista, numerados según ese orden.
 */
export function toOperation<S extends Source>(
  items: readonly Item[],
  sources: readonly S[],
): { op: Extract<OrganizeOperation, { op: "organize" }>; inputs: S[] } {
  const used = new Set<string>();
  for (const item of items) if (item.kind === "page") used.add(item.source);
  const inputs = sources.filter((s) => used.has(s.id));
  const index = new Map(inputs.map((s, i) => [s.id, i]));
  const specs = items.map((item): ItemSpec => {
    if (item.kind === "blank") return { blank: item.size };
    const source = index.get(item.source);
    if (source === undefined) throw new Error("Hay una página de un archivo que ya no está.");
    return item.rotate ? { source, page: item.page, rotate: item.rotate } : { source, page: item.page };
  });
  return { op: { op: "organize", items: specs }, inputs };
}

/** La operación `rotate`: grados que se suman a cada página girada. */
export function toRotation(items: readonly Item[]): Extract<OrganizeOperation, { op: "rotate" }> {
  const rotations: Record<string, number> = {};
  for (const item of items) if (item.kind === "page" && item.rotate) rotations[item.page] = item.rotate;
  return { op: "rotate", rotations };
}
