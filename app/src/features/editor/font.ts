/** La letra de un texto: lo que elige el grupo «Fuente» y cómo viaja en el elemento. */

import type { EditorElement } from "./store";
import { textBox } from "./visuals";

export type TextElement = Extract<EditorElement, { type: "text" }>;
export type Family = NonNullable<TextElement["family"]>;
export type Align = NonNullable<TextElement["align"]>;

export interface Font {
  family: Family;
  bold: boolean;
  italic: boolean;
  underline: boolean;
  align: Align;
  /** En puntos. */
  size: number;
  /** `#rrggbb`. */
  color: string;
}

export const DEFAULT_FONT: Font = {
  family: "sans",
  bold: false,
  italic: false,
  underline: false,
  align: "left",
  size: 14,
  color: "#000000",
};

/** Las familias que el PDF escribe sin incrustar nada (las de todo visor). */
export const FAMILIES: { value: Family; label: string }[] = [
  { value: "sans", label: "Helvetica" },
  { value: "serif", label: "Times" },
  { value: "mono", label: "Courier" },
];

export const fontOf = (element: TextElement): Font => ({
  family: element.family ?? "sans",
  bold: element.bold ?? false,
  italic: element.italic ?? false,
  underline: element.underline ?? false,
  align: element.align ?? "left",
  size: element.size,
  color: element.color,
});

/** Un texto en `x`, `y` con esa letra. Lo que es lo de siempre no viaja. */
export function textWith(x: number, y: number, text: string, font: Font): TextElement {
  const element: TextElement = { type: "text", at: textBox(x, y, text, font.size, font.family), text, size: font.size, color: font.color };
  if (font.family !== "sans") element.family = font.family;
  if (font.bold) element.bold = true;
  if (font.italic) element.italic = true;
  if (font.underline) element.underline = true;
  if (font.align !== "left") element.align = font.align;
  return element;
}

/** El mismo texto con parte de la letra cambiada (y su recuadro, que sale de ella). */
export const withFont = (element: TextElement, patch: Partial<Font>): TextElement =>
  textWith(element.at.x, element.at.y, element.text, { ...fontOf(element), ...patch });
