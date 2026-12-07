/**
 * «Editar texto»: los párrafos que ya trae la página, para reescribirlos en su sitio. Rust los
 * detecta y dice con qué letra van; aquí solo se enseñan y se recoge el texto nuevo.
 */

import { useEffect, useRef, useState } from "react";
import { pageBlocks } from "../../../ipc/client";
import type { EditableBlock, EditableText, TextEditSpec } from "../../../ipc/types";
import { FOCUS_RING } from "../../../ui/focus";
import { PAPER } from "../signature";
import type { PlacedTextEdit } from "../store";

export type PageBlocksState = { status: "loading" } | { status: "ready"; found: EditableText } | { status: "error" };

/** Los párrafos de una página (desde 0); `undefined` mientras falte `docId` o `enabled` sea falso. */
export function usePageBlocks(docId: string | undefined, page: number, enabled: boolean): PageBlocksState | undefined {
  const key = docId && enabled ? `${docId}:${page}` : null;
  const [state, setState] = useState<{ key: string; value: PageBlocksState } | null>(null);

  useEffect(() => {
    if (!key || !docId) return;
    let stale = false;
    setState({ key, value: { status: "loading" } });
    Promise.resolve()
      .then(() => pageBlocks(docId, page))
      .then((found) => {
        if (stale) return;
        // Lo que llega por IPC se comprueba antes de pintarlo.
        const ok = found && Array.isArray(found.blocks);
        setState({ key, value: ok ? { status: "ready", found } : { status: "error" } });
      })
      .catch(() => {
        if (!stale) setState({ key, value: { status: "error" } });
      });
    return () => {
      stale = true;
    };
  }, [key, docId, page]);

  if (!key) return undefined;
  return state?.key === key ? state.value : { status: "loading" };
}

const FAMILY_CSS: Record<EditableBlock["family"], string> = {
  sans: "Helvetica, Arial, sans-serif",
  serif: '"Times New Roman", Times, serif',
  mono: '"Courier New", Courier, monospace',
};

/** Cómo se ve el texto de un párrafo a `scale` px por punto: como lo escribirá Rust. */
function letter(block: EditableBlock, scale: number): React.CSSProperties {
  return {
    fontFamily: FAMILY_CSS[block.family],
    fontSize: block.size * scale,
    lineHeight: `${block.line_height * scale}px`,
    fontWeight: block.bold ? 700 : 400,
    fontStyle: block.italic ? "italic" : "normal",
    color: block.color,
    textAlign: block.align,
    // La primera línea base, donde estaba.
    paddingTop: Math.max(0, block.baseline - block.size * 0.8 - (block.line_height - block.size) / 2) * scale,
  };
}

const box = (block: EditableBlock, scale: number): React.CSSProperties => ({
  left: block.x * scale,
  top: block.y * scale,
  width: block.w * scale,
  minHeight: block.h * scale,
});

/** Un párrafo reescrito, pintado sobre el original (que en la copia ya no estará). */
export function TextEditVisual({ edit, scale }: { edit: PlacedTextEdit; scale: number }) {
  return (
    <div
      data-text-edit=""
      className="absolute whitespace-pre-wrap break-words"
      style={{ ...box(edit.block, scale), ...letter(edit.block, scale), background: PAPER }}
    >
      {edit.text}
    </div>
  );
}

/** El párrafo como viaja a Rust. */
export function toTextEdit({ page, block, text }: PlacedTextEdit): TextEditSpec {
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

const START = 40;
const nameOf = (text: string) => (text.length > START ? `${text.slice(0, START)}…` : text);

/** Los párrafos de la página, clicables; el elegido se reescribe en su caja. */
export function TextBlocksLayer({
  blocks,
  edits,
  scale,
  onText,
}: {
  blocks: EditableBlock[];
  /** Los ya reescritos de esta página. */
  edits: PlacedTextEdit[];
  scale: number;
  onText: (block: EditableBlock, text: string) => void;
}) {
  const [editing, setEditing] = useState<number | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const editOf = (block: EditableBlock) => edits.find((e) => e.block.x === block.x && e.block.y === block.y);

  // Crece con lo escrito: la caja conserva su ancho.
  const value = editing === null ? "" : (editOf(blocks[editing])?.text ?? blocks[editing]?.text ?? "");
  useEffect(() => {
    const el = field.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  }, [value, editing, scale]);

  return (
    <div
      className="absolute inset-0"
      // Aquí no se dibuja ni se arrastra nada: los gestos son de los párrafos.
      onPointerDown={(e) => e.stopPropagation()}
      onKeyDown={(e) => e.stopPropagation()}
    >
      {blocks.map((block, i) => {
        const current = editOf(block)?.text ?? block.text;
        if (editing === i) {
          return (
            <textarea
              key={i}
              ref={field}
              aria-label="Texto del párrafo"
              autoFocus
              spellCheck={false}
              value={current}
              onChange={(e) => onText(block, e.target.value)}
              onBlur={() => setEditing(null)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  setEditing(null);
                }
              }}
              className="absolute block resize-none overflow-hidden whitespace-pre-wrap break-words border-0 p-0 outline outline-2 outline-brand-wine-hi"
              style={{ ...box(block, scale), ...letter(block, scale), background: PAPER }}
            />
          );
        }
        return (
          <button
            key={i}
            type="button"
            aria-label={`Editar el párrafo: ${nameOf(current)}`}
            onClick={() => setEditing(i)}
            className={`absolute cursor-text rounded-sm border border-dashed border-brand-wine-hi/60 hover:border-solid hover:border-brand-wine-hi hover:bg-brand-wine-hi/10 ${FOCUS_RING}`}
            style={{ left: block.x * scale, top: block.y * scale, width: block.w * scale, height: block.h * scale }}
          />
        );
      })}
    </div>
  );
}
