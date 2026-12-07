/**
 * El texto de una página, transparente y en su sitio, encima de su imagen: así la selección y la
 * copia son las de la ventana. Solo presenta lo que Rust leyó del documento.
 */

import { memo, useEffect, useRef } from "react";
import type { SelectableText } from "../../ipc/types";

export interface TextLayerProps {
  text: SelectableText;
  /** Píxeles CSS por punto. */
  scale: number;
  /** Si no, se ve pero no responde al ratón (el editor con una herramienta de dibujo). */
  selectable: boolean;
}

/** Con qué letra se mide y se pinta: no se ve, solo fija el ancho de la selección. */
const FAMILY = "Helvetica, Arial, sans-serif";
/** Cuerpo con el que se mide una vez cada palabra. */
const PROBE = 100;

let probe: CanvasRenderingContext2D | null | undefined;
const widths = new Map<string, number>();
/** Palabras medidas que se recuerdan. */
const MAX_MEASURED = 50_000;

/** Ancho natural de `word` por cada punto de cuerpo; 0 si no se puede medir (sin lienzo). */
function naturalWidth(word: string): number {
  const known = widths.get(word);
  if (known !== undefined) return known;
  if (probe === undefined) {
    try {
      probe = document.createElement("canvas").getContext("2d");
      if (probe) probe.font = `${PROBE}px ${FAMILY}`;
    } catch {
      probe = null;
    }
  }
  const measured = probe ? probe.measureText(word).width / PROBE : 0;
  if (widths.size >= MAX_MEASURED) widths.clear();
  widths.set(word, measured);
  return measured;
}

export const TextLayer = memo(function TextLayer({ text, scale, selectable }: TextLayerProps) {
  const root = useRef<HTMLDivElement>(null);

  // Mientras se arrastra, un fondo recoge el ratón en los huecos entre palabras: sin él, el
  // navegador resuelve el hueco contra el principio o el final del texto y la selección salta.
  useEffect(() => {
    const stop = () => root.current?.removeAttribute("data-selecting");
    window.addEventListener("pointerup", stop);
    window.addEventListener("pointercancel", stop);
    return () => {
      window.removeEventListener("pointerup", stop);
      window.removeEventListener("pointercancel", stop);
    };
  }, []);

  return (
    <div
      ref={root}
      data-text-layer=""
      onPointerDown={(e) => e.currentTarget.setAttribute("data-selecting", "")}
      aria-hidden="true"
      className={`text-layer absolute inset-0 isolate overflow-hidden whitespace-pre text-transparent ${
        selectable ? "cursor-text select-text" : "pointer-events-none select-none"
      }`}
      // Los huecos entre palabras no ocupan sitio: solo cuentan al copiar.
      style={{ fontFamily: FAMILY, fontSize: 0, lineHeight: 1 }}
    >
      {text.lines.map((line, n) => (
        <div key={n}>
          {line.map((word, i) => {
            const size = word.h * scale;
            const natural = naturalWidth(word.text) * size;
            return (
              <span key={i}>
                {i > 0 && " "}
                <span
                  // Línea y puesto: para saber qué palabras quedan seleccionadas.
                  data-word={`${n}:${i}`}
                  className="absolute origin-top-left"
                  style={{
                    left: word.x * scale,
                    top: word.y * scale,
                    fontSize: size,
                    transform: natural > 0 ? `scaleX(${(word.w * scale) / natural})` : undefined,
                  }}
                >
                  {word.text}
                </span>
              </span>
            );
          })}
          {"\n"}
        </div>
      ))}
      <div data-end-of-content="" className="end-of-content" />
    </div>
  );
});
