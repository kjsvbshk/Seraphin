/**
 * Valores y reglas de las opciones de seguridad y ajustes, como en `sp_docops`. Solo sirven para
 * validar y previsualizar: quien decide es Rust.
 */

import { create } from "zustand";
import { useOrganize } from "../organize/store";
import type { CompressLevel, NumberMargin, NumberPosition, WatermarkInk } from "../../ipc/types";

/** Lo que admite AES-256. */
const MAX_PASSWORD_BYTES = 127;

/** Por qué no vale una contraseña nueva, o `null`. Vacía se trata aparte (todavía no hay error). */
export function passwordError(password: string): string | null {
  if (new TextEncoder().encode(password).length > MAX_PASSWORD_BYTES) {
    return "La contraseña es demasiado larga: admite hasta 127 bytes.";
  }
  if (/[\u0000-\u001f\u007f-\u009f]/.test(password)) {
    return "La contraseña no puede llevar saltos de línea, tabuladores ni otros controles.";
  }
  return null;
}

export const POSITIONS: { value: NumberPosition; label: string }[] = [
  { value: "top_left", label: "Arriba a la izquierda" },
  { value: "top_center", label: "Arriba en el centro" },
  { value: "top_right", label: "Arriba a la derecha" },
  { value: "bottom_left", label: "Abajo a la izquierda" },
  { value: "bottom_center", label: "Abajo en el centro" },
  { value: "bottom_right", label: "Abajo a la derecha" },
];

/** Distancia al borde, en puntos. */
export const MARGIN_PT: Record<NumberMargin, number> = { small: 10, medium: 30, large: 60 };

export const MARGINS: { value: NumberMargin; label: string }[] = [
  { value: "small", label: "Estrecho" },
  { value: "medium", label: "Medio" },
  { value: "large", label: "Amplio" },
];

/** Tamaño del número, en puntos. */
export const NUMBER_SIZE_PT = 12;

/** Color con el que se escribe en el documento (contenido, no interfaz). */
export const INK_COLOR: Record<WatermarkInk, string> = {
  gray: "rgb(128 128 128)",
  black: "rgb(0 0 0)",
  red: "rgb(204 26 26)",
  wine: "#722f38",
};

export const INKS: { value: WatermarkInk; label: string }[] = [
  { value: "gray", label: "Gris" },
  { value: "black", label: "Negro" },
  { value: "red", label: "Rojo" },
  { value: "wine", label: "Vino" },
];

export const LEVELS: { value: CompressLevel; label: string; hint: string }[] = [
  { value: "normal", label: "Normal", hint: "Buena calidad" },
  { value: "strong", label: "Fuerte", hint: "Pesa menos" },
];

/** Número entero de `min` a `max` escrito en una caja, o `null`. */
export function wholeNumber(text: string, min: number, max: number): number | null {
  if (!/^[0-9]{1,9}$/.test(text.trim())) return null;
  const n = Number(text);
  return n >= min && n <= max ? n : null;
}

export const IMAGE_EXTENSIONS = ["png", "jpg", "jpeg"];

export function isWatermarkImage(path: string): boolean {
  const lower = path.toLowerCase();
  return IMAGE_EXTENSIONS.some((ext) => lower.endsWith(`.${ext}`));
}

export type WatermarkKind = "text" | "image";

interface WatermarkImageState {
  kind: WatermarkKind;
  image: string | null;
  setKind: (kind: WatermarkKind) => void;
  /** Elegir (o soltar) una imagen pasa la marca a ser de imagen. */
  setImage: (image: string) => void;
  reset: () => void;
}

/** Fuera de la pantalla para que también se pueda soltar la imagen sobre la ventana. */
export const useWatermarkImage = create<WatermarkImageState>((set) => ({
  kind: "text",
  image: null,
  setKind: (kind) => set({ kind }),
  setImage: (image) => set({ image, kind: "image" }),
  reset: () => set({ kind: "text", image: null }),
}));

// La imagen elegida es la de ese PDF: si se cambia o se quita, se olvida. Va en el almacén y no en
// un efecto de la pantalla para que una imagen soltada junto al PDF nuevo se ponga después.
useOrganize.subscribe((state, previous) => {
  const before = previous.lists.watermark[0]?.id;
  if (before && before !== state.lists.watermark[0]?.id) useWatermarkImage.getState().reset();
});
