/** La tarea `organize` que se envía a Rust y cuándo no haría nada. Puro, sin interfaz. */

import type { JobSpec, OrganizeOperation } from "../../ipc/types";
import { parseRanges } from "./ranges";

/** Documento de entrada: su ruta y, si está protegido, la contraseña. */
export interface OrganizeInput {
  path: string;
  password?: string;
  /** Lugar (desde 1) en la lista de la pantalla, si no se envían todos sus archivos. */
  position?: number;
}

/**
 * Arma la tarea. `passwords` (una por entrada) solo viaja si alguna la necesita, y `positions`
 * (para que un error nombre bien el archivo) solo si alguna no está en su lugar de la lista.
 */
export function buildSpec(op: OrganizeOperation, inputs: readonly OrganizeInput[], folder: string | null): JobSpec {
  const passwords = inputs.map((i) => i.password ?? null);
  return {
    tool: "organize",
    inputs: inputs.map((i) => i.path),
    options: {
      ...op,
      ...(passwords.some((p) => p !== null) && { passwords }),
      ...(inputs.some((input, i) => (input.position ?? i + 1) !== i + 1) && {
        positions: inputs.map((input, i) => input.position ?? i + 1),
      }),
    },
    output: folder ? { folder } : "next_to_input",
  };
}

/** `pages` son exactamente todas las del documento, en su orden. */
function isWholeDocument(text: string, total: number): boolean {
  const pages = parseRanges(text, total);
  return pages !== null && pages.length === total && pages.every((p, i) => p === i + 1);
}

/**
 * `true` si la operación no cambiaría nada (o no se puede pedir): la interfaz la deshabilita.
 * `pageCounts` son las páginas de cada entrada.
 */
export function isNoop(op: OrganizeOperation, pageCounts: readonly number[]): boolean {
  const total = pageCounts[0] ?? 0;
  switch (op.op) {
    case "merge":
      return pageCounts.length < 2;
    case "split":
      if (op.mode === "each") return total <= 1;
      return op.mode.ranges.length === 1 && isWholeDocument(op.mode.ranges[0], total);
    case "extract":
      return isWholeDocument(op.pages, total);
    case "delete":
      return false;
    case "rotate":
      return Object.values(op.rotations).every((deg) => deg % 360 === 0);
    case "organize":
      return (
        op.items.length === total &&
        op.items.every((it, i) => "page" in it && it.source === 0 && it.page === i + 1 && (it.rotate ?? 0) % 360 === 0)
      );
  }
}
