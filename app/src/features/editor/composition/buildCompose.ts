import { type ComposeStep, type DocOperation, type ItemSpec, type TextEditSpec } from "../../../ipc/types";
import type { useEditor, PlacedTextEdit } from "../store";

/** El párrafo como viaja a Rust. */
function toTextEdit({ page, block, text }: PlacedTextEdit): TextEditSpec {
  return {
    page,
    at: { x: block.x, y: block.y, w: block.w, h: block.h },
    text,
    glyphs: block.glyphs,
    size: block.size,
    color: block.color,
    family: block.family,
    bold: block.bold,
    italic: block.italic,
    // Justificado: a la izquierda y llenando el ancho.
    align: block.align === "justify" ? "left" : block.align,
    justify: block.align === "justify",
    line_height: block.line_height,
    baseline: block.baseline,
  };
}

/** Todo en una copia: primero las páginas y, sobre ellas, los elementos (con sus imágenes). */
export function buildCompose(
  {
    layout,
    watermark,
    numbers,
    compression,
    marks,
    textEdits,
  }: Pick<ReturnType<typeof useEditor.getState>, "layout" | "watermark" | "numbers" | "compression" | "marks" | "textEdits">,
  built: { op: DocOperation; images: string[] },
  /** Lo que cierra la cadena (aplicar la redacción). */
  closing?: ComposeStep,
): DocOperation {
  const pages: ItemSpec[] | undefined = layout?.map((slot) => ("source" in slot ? { source: 0, page: slot.source } : { blank: slot.blank }));
  const edit = built.op;
  const steps: ComposeStep[] = [];
  // Primero el texto del PDF: lo demás se pinta sobre la página ya reescrita.
  if (textEdits.length > 0) steps.push({ op: "edit_text", edits: textEdits.map(toTextEdit) });
  if (edit.op === "edit" && edit.items.length > 0) steps.push({ op: "edit", items: edit.items, images: built.images.map((_, i) => i) });
  if (watermark) {
    const { text, size, ink, ...rest } = watermark;
    steps.push({ op: "watermark", content: { kind: "text", text, size_pt: size, ink }, ...rest });
  }
  if (numbers) steps.push({ op: "page_numbers", ...numbers });
  // Las anotaciones, al final: van encima de todo lo demás.
  if (marks.length > 0) steps.push({ op: "annotate", add: marks.map(({ page, mark }) => ({ page, mark })), remove: [] });
  if (closing) steps.push(closing);
  else if (compression) steps.push({ op: "compress", level: compression });
  return { op: "compose", ...(pages && { pages }), steps };
}
