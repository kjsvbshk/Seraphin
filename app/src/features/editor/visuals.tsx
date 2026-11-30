/** Cómo se ve cada elemento sobre la página. Orientativo: la posición final la calcula Rust. */

import type { CSSProperties } from "react";
import type { Box2 } from "../../ipc/types";
import { bounds, round } from "./geometry";
import type { EditorElement } from "./store";

const LINE_HEIGHT = 1.2;
/** Ancho medio de una letra de Helvetica respecto al tamaño: solo para el recuadro. */
const CHAR_WIDTH = 0.55;

/** El recuadro de un texto con su esquina en `x`, `y` (el PDF no lo recorta). */
export function textBox(x: number, y: number, text: string, size: number): Box2 {
  const lines = text.split("\n");
  const longest = lines.reduce((n, line) => Math.max(n, line.length), 1);
  return { x, y, w: round(longest * size * CHAR_WIDTH), h: round(lines.length * size * LINE_HEIGHT) };
}

const FILL = "block h-full w-full";

export function ElementVisual({ element, scale }: { element: EditorElement; scale: number }) {
  switch (element.type) {
    case "text":
      return (
        <span
          className="block whitespace-pre text-left font-[Helvetica,Arial,sans-serif]"
          style={{ fontSize: element.size * scale, lineHeight: LINE_HEIGHT, color: element.color }}
        >
          {element.text}
        </span>
      );
    case "image":
      return <img src={element.stamp.previewUrl} alt="" draggable={false} className={FILL} />;
    case "rect":
    case "ellipse": {
      // Borde centrado en el contorno, como en el PDF.
      const half = element.stroke ? (element.width * scale) / 2 : 0;
      const style: CSSProperties = {
        position: "absolute",
        inset: -half,
        background: element.fill ?? "transparent",
        border: element.stroke ? `${element.width * scale}px solid ${element.stroke}` : undefined,
        borderRadius: element.type === "ellipse" ? "50%" : 0,
      };
      return <span style={style} />;
    }
    case "line":
    case "ink": {
      const box = bounds(element);
      const points = element.type === "ink" ? element.points : [element.from, element.to];
      return (
        // Sin `viewBox`: una línea recta no tiene alto (o ancho) con el que escalar.
        <svg aria-hidden="true" width={1} height={1} className="block overflow-visible">
          <g
            transform={`scale(${scale}) translate(${-box.x} ${-box.y})`}
            fill="none"
            stroke={element.color}
            strokeWidth={element.width}
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <polyline points={(points.length > 1 ? points : [points[0], points[0]]).map((p) => p.join(",")).join(" ")} />
            {element.type === "line" && element.arrow && <ArrowHead {...element} />}
          </g>
        </svg>
      );
    }
  }
}

/** Como en Rust: triángulo de largo y ancho `max(4·grosor, 8)`, sin pasar de la línea. */
function ArrowHead({ from, to, width, color }: { from: [number, number]; to: [number, number]; width: number; color: string }) {
  const length = Math.hypot(to[0] - from[0], to[1] - from[1]);
  if (!length) return null;
  const size = Math.min(Math.max(4 * width, 8), length);
  const [ux, uy] = [(to[0] - from[0]) / length, (to[1] - from[1]) / length];
  const [bx, by] = [to[0] - ux * size, to[1] - uy * size];
  const [px, py] = [(-uy * size) / 2, (ux * size) / 2];
  return <polygon points={`${to[0]},${to[1]} ${bx + px},${by + py} ${bx - px},${by - py}`} fill={color} stroke="none" />;
}
