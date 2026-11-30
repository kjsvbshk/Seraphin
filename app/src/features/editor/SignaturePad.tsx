/** Lienzo para dibujar la firma con ratón, lápiz o dedo. Lo dibujado vive solo en memoria. */

import { useEffect, useRef, useState, type PointerEvent } from "react";
import { Button } from "../../ui/Button";
import { screenToPoint, type Point } from "./geometry";
import { drawStrokes, PAPER, renderStrokes, type SignatureImage } from "./signature";

const SIZE: [number, number] = [600, 200];

export function SignaturePad({ color, onUse }: { color: string; onUse: (image: SignatureImage) => void }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const drawing = useRef(false);
  const [strokes, setStrokes] = useState<Point[][]>([]);

  useEffect(() => {
    const context = canvas.current?.getContext("2d");
    if (!context) return;
    context.clearRect(0, 0, ...SIZE);
    drawStrokes(context, strokes, color);
  }, [strokes, color]);

  const pointAt = (e: PointerEvent): Point =>
    screenToPoint({ x: e.clientX, y: e.clientY }, canvas.current!.getBoundingClientRect(), SIZE);

  const start = (e: PointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    canvas.current?.setPointerCapture?.(e.pointerId);
    drawing.current = true;
    const point = pointAt(e);
    setStrokes((all) => [...all, [point]]);
  };

  const move = (e: PointerEvent) => {
    if (!drawing.current) return;
    const point = pointAt(e);
    setStrokes((all) => [...all.slice(0, -1), [...all[all.length - 1], point]]);
  };

  const end = () => {
    drawing.current = false;
  };

  return (
    <div className="flex flex-col gap-2">
      <canvas
        ref={canvas}
        width={SIZE[0]}
        height={SIZE[1]}
        role="img"
        aria-label="Lienzo para dibujar tu firma. Con teclado, usa «Escribir» o «Imagen»."
        onPointerDown={start}
        onPointerMove={move}
        onPointerUp={end}
        onPointerCancel={end}
        className="aspect-[3/1] w-full cursor-crosshair touch-none rounded-md border border-app-line"
        style={{ background: PAPER }}
      />
      <div className="flex justify-end gap-2">
        <Button disabled={!strokes.length} onClick={() => setStrokes([])}>
          Borrar dibujo
        </Button>
        <Button
          disabled={!strokes.length}
          onClick={() => {
            const image = renderStrokes(strokes, color);
            if (image) onUse(image);
          }}
        >
          Usar este dibujo
        </Button>
      </div>
    </div>
  );
}
