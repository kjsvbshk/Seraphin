/** La tarea `docops` que se envía a Rust. Puro, sin interfaz. */

import type { DocOperation, JobSpec } from "../../ipc/types";

/**
 * Arma la tarea: un PDF y, detrás, las imágenes que use (la de una marca de agua, o las de editar
 * y firmar, en el orden de `source`). `password` es la del PDF de entrada y solo viaja si hay una.
 */
export function buildDocSpec(
  op: DocOperation,
  input: { path: string; password?: string },
  folder: string | null,
  images: string | string[] = [],
): JobSpec {
  return {
    tool: "docops",
    inputs: [input.path].concat(images),
    options: { ...op, ...(input.password && { password: input.password }) },
    output: folder ? { folder } : "next_to_input",
  };
}
