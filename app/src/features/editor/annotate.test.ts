import { describe, expect, it } from "vitest";
import type { ExistingAnnotation, TextLines } from "../../ipc/types";
import { annotateProblem, buildAnnotateOperation, snap, type Draft } from "./annotate";

const box = (x: number, y: number, w: number, h: number) => ({ x, y, w, h });

/** Dos líneas: «Hola mundo» y «Adiós». */
const LINES: TextLines = [
  [box(50, 64, 40, 20), box(96, 64, 50, 20)],
  [box(50, 124, 45, 20)],
];

const existing: ExistingAnnotation = {
  page: 2,
  index: 3,
  key: "abc",
  kind: "note",
  at: box(1, 2, 20, 20),
  text: "lo que dice el comentario",
  reply: false,
  pages: [2],
};

describe("snap", () => {
  it("toma las palabras cuyo centro cae en la zona y las une por línea", () => {
    expect(snap(box(40, 60, 70, 100), LINES)).toEqual([box(50, 64, 40, 20), box(50, 124, 45, 20)]);
    expect(snap(box(40, 60, 200, 30), LINES)).toEqual([box(50, 64, 96, 20)]);
  });

  it("sin texto en la zona (o sin leerlo) se marca la zona", () => {
    expect(snap(box(300, 300, 50, 10), LINES)).toEqual([box(300, 300, 50, 10)]);
    expect(snap(box(40, 60, 70, 100), undefined)).toEqual([box(40, 60, 70, 100)]);
  });
});

describe("buildAnnotateOperation", () => {
  const drafts: Draft[] = [
    { id: "a", page: 1, type: "highlight", zone: box(40, 60, 200, 30), color: "#ffd400" },
    { id: "b", page: 1, type: "square", at: box(10, 10, 50, 20), color: "#d11a2a", width: 2 },
    { id: "c", page: 2, type: "arrow", from: [1, 2], to: [30, 40], color: "#d11a2a", width: 2 },
    { id: "d", page: 2, type: "ink", points: [[1, 1], [2, 3]], color: "#000000", width: 2 },
    { id: "e", page: 2, type: "note", at: [5, 6], text: "Revisar", color: "#ffd400" },
  ];

  it("payload exacto: lo nuevo, ya ajustado al texto, y solo cómo encontrar lo que se quita", () => {
    expect(buildAnnotateOperation(drafts, [existing], { 1: LINES })).toEqual({
      op: "annotate",
      add: [
        { page: 1, mark: { type: "highlight", rects: [box(50, 64, 96, 20)], color: "#ffd400" } },
        { page: 1, mark: { type: "square", at: box(10, 10, 50, 20), color: "#d11a2a", width: 2 } },
        { page: 2, mark: { type: "arrow", from: [1, 2], to: [30, 40], color: "#d11a2a", width: 2 } },
        { page: 2, mark: { type: "ink", points: [[1, 1], [2, 3]], color: "#000000", width: 2 } },
        { page: 2, mark: { type: "note", at: [5, 6], text: "Revisar", color: "#ffd400" } },
      ],
      // Ni el texto del comentario ni nada más vuelve a Rust.
      remove: [{ page: 2, index: 3, key: "abc" }],
    });
  });

  it("dice por qué no se puede aplicar", () => {
    expect(annotateProblem([], [], {})).toMatch(/Añade una anotación/);
    expect(annotateProblem([], [existing], {})).toBeNull();
    expect(annotateProblem([{ ...drafts[4], text: "  " } as Draft], [], {})).toMatch(/Escribe el texto/);
    expect(annotateProblem([drafts[0]], [], { 1: "loading" })).toMatch(/Espera/);
    expect(annotateProblem([drafts[0]], [], { 1: "error" })).toBeNull();
    expect(annotateProblem(Array.from({ length: 501 }, () => drafts[1]), [], {})).toMatch(/500/);
  });
});
