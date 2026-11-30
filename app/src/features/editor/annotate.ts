/** Las anotaciones de «Anotar» y su operación. Puro, sin interfaz. Rust vuelve a validarlo todo. */

import type { AnnotationMark, AnnotationRef, Box2, DocOperation, TextLines } from "../../ipc/types";
import { round, type Geometry, type Point } from "./geometry";

/** Lado del icono de una nota, en puntos (como en Rust). */
export const NOTE_SIZE = 20;
/** Topes de Rust. */
export const MAX_ADD = 500;
export const MAX_NOTE = 5000;

type Markup = "highlight" | "underline" | "strikeout";

/** Una anotación nueva mientras se coloca. Un marcado de texto guarda la zona dibujada. */
export type Draft =
  | { id: string; page: number; type: Markup; zone: Box2; color: string }
  | { id: string; page: number; type: "square" | "circle"; at: Box2; color: string; width: number }
  | { id: string; page: number; type: "line" | "arrow"; from: Point; to: Point; color: string; width: number }
  | { id: string; page: number; type: "ink"; points: Point[]; color: string; width: number }
  | { id: string; page: number; type: "note"; at: Point; text: string; color: string };

/** Las líneas de cada página (desde 1), o que se están leyendo, o que no se pudieron leer. */
export type LinesByPage = Record<number, TextLines | "loading" | "error">;

export const isMarkup = (type: string): type is Markup => type === "highlight" || type === "underline" || type === "strikeout";

function union(a: Box2, b: Box2): Box2 {
  const x = Math.min(a.x, b.x);
  const y = Math.min(a.y, b.y);
  return { x: round(x), y: round(y), w: round(Math.max(a.x + a.w, b.x + b.w) - x), h: round(Math.max(a.y + a.h, b.y + b.h) - y) };
}

/**
 * Lo que se marca con una zona: en cada línea, de la primera a la última palabra cuyo centro cae
 * dentro. Sin texto ahí (o sin haberlo podido leer), la propia zona.
 */
export function snap(zone: Box2, lines: TextLines | undefined): Box2[] {
  const inside = (b: Box2) => {
    const [cx, cy] = [b.x + b.w / 2, b.y + b.h / 2];
    return cx >= zone.x && cx <= zone.x + zone.w && cy >= zone.y && cy <= zone.y + zone.h;
  };
  const rects: Box2[] = [];
  for (const line of lines ?? []) {
    const words = line.filter(inside);
    if (words.length) rects.push(words.reduce(union));
  }
  return rects.length ? rects : [{ ...zone }];
}

const ready = (lines: LinesByPage, page: number) => {
  const found = lines[page];
  return Array.isArray(found) ? found : undefined;
};

/** Lo que se envía de una anotación nueva. */
export function toMark(draft: Draft, lines: LinesByPage): AnnotationMark {
  switch (draft.type) {
    case "highlight":
    case "underline":
    case "strikeout":
      return { type: draft.type, rects: snap(draft.zone, ready(lines, draft.page)), color: draft.color };
    case "square":
    case "circle":
      return { type: draft.type, at: draft.at, color: draft.color, width: draft.width };
    case "line":
    case "arrow":
      return { type: draft.type, from: draft.from, to: draft.to, color: draft.color, width: draft.width };
    case "ink":
      return { type: "ink", points: draft.points, color: draft.color, width: draft.width };
    case "note":
      return { type: "note", at: draft.at, text: draft.text, color: draft.color };
  }
}

/** Dónde está, para el editor de página. */
export function geometryOf(draft: Draft): Geometry {
  switch (draft.type) {
    case "highlight":
    case "underline":
    case "strikeout":
      return { at: draft.zone };
    case "square":
    case "circle":
      return { at: draft.at };
    case "line":
    case "arrow":
      return { from: draft.from, to: draft.to };
    case "ink":
      return { points: draft.points };
    case "note":
      return { at: { x: draft.at[0], y: draft.at[1], w: NOTE_SIZE, h: NOTE_SIZE } };
  }
}

/** La misma anotación en otro sitio (o con otro tamaño). */
export function withGeometry(draft: Draft, g: Geometry): Draft {
  if (isMarkup(draft.type) && "at" in g) return { ...draft, zone: g.at } as Draft;
  if ((draft.type === "square" || draft.type === "circle") && "at" in g) return { ...draft, at: g.at };
  if ((draft.type === "line" || draft.type === "arrow") && "from" in g) return { ...draft, from: g.from, to: g.to };
  if (draft.type === "ink" && "points" in g) return { ...draft, points: g.points };
  if (draft.type === "note" && "at" in g) return { ...draft, at: [g.at.x, g.at.y] };
  return draft;
}

/** Por qué no se puede aplicar, o `null`. */
export function annotateProblem(drafts: Draft[], removed: AnnotationRef[], lines: LinesByPage): string | null {
  if (drafts.length === 0 && removed.length === 0) return "Añade una anotación o elige alguna para quitar.";
  if (drafts.length > MAX_ADD) return `Como mucho ${MAX_ADD} anotaciones nuevas de una vez.`;
  for (const d of drafts) {
    if (d.type === "note" && !d.text.trim()) return "Escribe el texto de cada nota.";
    if (d.type === "note" && [...d.text].length > MAX_NOTE) return `Cada nota admite como mucho ${MAX_NOTE} caracteres.`;
    if (isMarkup(d.type) && lines[d.page] === "loading") return `Espera a que se lea el texto de la página ${d.page}.`;
  }
  return null;
}

export function buildAnnotateOperation(drafts: Draft[], removed: AnnotationRef[], lines: LinesByPage): DocOperation {
  return {
    op: "annotate",
    add: drafts.map((d) => ({ page: d.page, mark: toMark(d, lines) })),
    // Solo cómo encontrarla: lo que dice no vuelve a Rust.
    remove: removed.map(({ page, index, key }) => ({ page, index, key })),
  };
}
