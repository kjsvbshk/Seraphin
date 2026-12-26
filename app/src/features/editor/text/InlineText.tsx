import { useEffect, useRef } from "react";
import { type TextElement } from "../font";
import { textBox, textStyle } from "../visuals";

/** El mismo texto con otras letras (y su recuadro, que sale de ellas). */
export const retyped = (element: TextElement, text: string): TextElement => ({
  ...element,
  text,
  at: textBox(element.at.x, element.at.y, text, element.size, element.family),
});

/** El campo que ocupa el sitio de un texto mientras se escribe en él, con su misma letra. */
export function InlineText({
  element,
  scale,
  onText,
  onEnd,
}: {
  element: TextElement;
  scale: number;
  onText: (text: string) => void;
  /** `refocus`: se acabó con el teclado y el foco vuelve al elemento. */
  onEnd: (refocus: boolean) => void;
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  // Al abrirlo queda todo elegido: teclear sustituye, las flechas llevan a un punto.
  useEffect(() => {
    field.current?.focus();
    field.current?.select();
  }, []);
  return (
    <textarea
      ref={field}
      aria-label="Escribir el texto"
      value={element.text}
      wrap="off"
      spellCheck={false}
      onChange={(e) => onText(e.target.value)}
      onBlur={() => onEnd(false)}
      onPointerDown={(e) => e.stopPropagation()}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onEnd(true);
        } else if (!(e.ctrlKey || e.metaKey)) {
          // Las teclas son del texto: ni mueven ni borran el elemento. Ctrl+S sí llega.
          e.stopPropagation();
        }
      }}
      className="block resize-none select-text overflow-hidden whitespace-pre border-0 bg-transparent p-0 outline-dashed outline-1 outline-offset-1 outline-brand-wine-hi"
      style={{
        ...textStyle(element, scale),
        caretColor: element.color,
        // Con sitio para la letra siguiente.
        width: (element.at.w + element.size) * scale,
        height: element.at.h * scale,
      }}
    />
  );
}
