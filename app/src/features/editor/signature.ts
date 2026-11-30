/**
 * La firma dibujada o escrita, como PNG transparente hecho con un lienzo en memoria; al aplicar,
 * Rust lo copia a un temporal. Los topes son los que Rust exige al recibirla.
 */

import type { Point } from "./geometry";

const MAX_BASE64 = Math.ceil((4 * 1024 * 1024) / 3) * 4;
const MAX_SIDE = 4000;
/** Píxeles del PNG por píxel del lienzo de pantalla. */
const DENSITY = 3;
const PEN = 2.5;
const FONT_SIZE = 64;
/** Cursivas que trae Windows; nada de fuentes web. */
/** El papel sobre el que se previsualiza una firma: es documento, no interfaz (no hay token). */
export const PAPER = "#ffffff";
export const SIGNATURE_FONT = '"Segoe Script", "Lucida Handwriting", cursive';

export interface SignatureImage {
  dataUrl: string;
  width: number;
  height: number;
}

/** El base64 de una `data:` URL de PNG, si no pasa del tope. */
export function pngBase64(dataUrl: string): string {
  const prefix = "data:image/png;base64,";
  if (!dataUrl.startsWith(prefix)) throw new Error("La firma no es un PNG.");
  const data = dataUrl.slice(prefix.length);
  if (data.length > MAX_BASE64) throw new Error("La firma es demasiado grande. Hazla más corta.");
  return data;
}

/** Un lienzo de `width` × `height` unidades, sin pasar de 4000 píxeles por lado. */
function surface(width: number, height: number) {
  const scale = Math.min(DENSITY, MAX_SIDE / width, MAX_SIDE / height);
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.floor(width * scale));
  canvas.height = Math.max(1, Math.floor(height * scale));
  const context = canvas.getContext("2d");
  context?.scale(scale, scale);
  return { canvas, context };
}

const image = (canvas: HTMLCanvasElement): SignatureImage => ({
  dataUrl: canvas.toDataURL("image/png"),
  width: canvas.width,
  height: canvas.height,
});

export function drawStrokes(context: CanvasRenderingContext2D, strokes: readonly Point[][], color: string): void {
  context.strokeStyle = color;
  context.lineWidth = PEN;
  context.lineCap = "round";
  context.lineJoin = "round";
  for (const stroke of strokes) {
    context.beginPath();
    context.moveTo(stroke[0][0], stroke[0][1]);
    // Un solo punto: un tramo de longitud cero se pinta como un punto con extremos redondos.
    for (const [x, y] of stroke.length > 1 ? stroke.slice(1) : stroke) context.lineTo(x, y);
    context.stroke();
  }
}

/** Lo dibujado, recortado a lo que ocupa. `null` si no hay nada o no hay lienzo. */
export function renderStrokes(strokes: readonly Point[][], color: string): SignatureImage | null {
  const points = strokes.flat();
  if (!points.length) return null;
  const pad = PEN * 2;
  const xs = points.map((p) => p[0]);
  const ys = points.map((p) => p[1]);
  const left = xs.reduce((a, b) => Math.min(a, b)) - pad;
  const top = ys.reduce((a, b) => Math.min(a, b)) - pad;
  const right = xs.reduce((a, b) => Math.max(a, b)) + pad;
  const bottom = ys.reduce((a, b) => Math.max(a, b)) + pad;
  const { canvas, context } = surface(right - left, bottom - top);
  if (!context) return null;
  context.translate(-left, -top);
  drawStrokes(context, strokes, color);
  return image(canvas);
}

/** El nombre escrito en cursiva. `null` si está vacío o no hay lienzo. */
export function renderTyped(text: string, color: string): SignatureImage | null {
  const name = text.trim();
  if (!name) return null;
  const font = `${FONT_SIZE}px ${SIGNATURE_FONT}`;
  const probe = document.createElement("canvas").getContext("2d");
  if (!probe) return null;
  probe.font = font;
  const metrics = probe.measureText(name);
  // Las cursivas se salen de su caja: margen a los lados.
  const pad = FONT_SIZE / 4;
  const ascent = metrics.actualBoundingBoxAscent || FONT_SIZE;
  const descent = metrics.actualBoundingBoxDescent || FONT_SIZE / 2;
  const { canvas, context } = surface(metrics.width + pad * 2, ascent + descent + pad);
  if (!context) return null;
  context.font = font;
  context.fillStyle = color;
  context.fillText(name, pad, ascent + pad / 2);
  return image(canvas);
}
