/** Los valores de «Rellenar formularios». Puro, sin interfaz. Rust vuelve a validarlo todo. */

import type { DocOperation, FormField } from "../../ipc/types";

/** Lo que el usuario ha tocado, por id de campo, con la forma que tiene `FormField.value`. */
export type Edits = Record<string, string[]>;

/** Propio y no heredado: un campo puede llamarse como algo de `Object`. */
export const has = (edits: Edits, id: string) => Object.prototype.hasOwnProperty.call(edits, id);

const lines = (text: string) => text.replace(/\r\n?/g, "\n");

/** Como lo guardaría Rust: un texto vacío es no tener valor y las opciones no tienen orden. */
function comparable(field: FormField, value: string[]): string {
  const clean = value.map(lines).filter((v) => v !== "" || field.kind.type === "choice" && field.kind.options.includes(v));
  return JSON.stringify(field.kind.type === "choice" && field.kind.multi ? [...clean].sort() : clean);
}

/** Solo los campos que quedan distintos de como estaban. */
export function changedValues(fields: FormField[], edits: Edits): Edits {
  const out: [string, string[]][] = [];
  for (const field of fields) {
    if (field.read_only || !has(edits, field.id)) continue;
    const value = edits[field.id];
    if (comparable(field, value) !== comparable(field, field.value)) out.push([field.id, value]);
  }
  // `fromEntries`: un campo puede llamarse `__proto__`.
  return Object.fromEntries(out);
}

/** Lo que no admitiría Rust en un campo, o `undefined`. */
export function fieldProblem(field: FormField, value: string[]): string | undefined {
  if (field.kind.type !== "text" || field.kind.max_len === null) return undefined;
  const length = [...lines(value[0] ?? "")].length;
  return length > field.kind.max_len ? `Como mucho ${field.kind.max_len} caracteres (llevas ${length}).` : undefined;
}

export function formReason(fields: FormField[], edits: Edits, flatten: boolean): string | null {
  const changed = changedValues(fields, edits);
  const bad = fields.find((f) => has(changed, f.id) && fieldProblem(f, changed[f.id]));
  if (bad) return `Revisa el campo «${bad.label}».`;
  return Object.keys(changed).length === 0 && !flatten ? "Cambia algún campo." : null;
}

export function buildFormOperation(fields: FormField[], edits: Edits, flatten: boolean): DocOperation {
  return { op: "fill_form", values: changedValues(fields, edits), flatten };
}

/** Los campos por página, en el orden recibido. */
export function byPage(fields: FormField[]): [number, FormField[]][] {
  const pages = new Map<number, FormField[]>();
  for (const field of fields) pages.set(field.page, [...(pages.get(field.page) ?? []), field]);
  return [...pages];
}
