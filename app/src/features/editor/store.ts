/**
 * Lo colocado sobre el PDF de la pantalla del editor que está a la vista, todavía sin aplicar.
 * Solo vive en memoria (la firma generada se copia a un temporal al aplicar). Los elementos son de
 * un PDF concreto: al cambiarlo o quitarlo, o al salir de la pantalla, desaparecen.
 */

import { create } from "zustand";
import type { PageElement } from "../../ipc/types";
import { errorText } from "../ocr/store";
import { useNav, fileName } from "../home/nav";
import { useOrganize } from "../organize/store";
import { loadImage } from "./images";

/** Una imagen que se puede colocar: del disco (`path`) o generada aquí (`dataUrl`, la firma). */
export interface Stamp {
  /** La misma clave es la misma imagen: viaja una sola vez. */
  key: string;
  name: string;
  previewUrl: string;
  /** Proporciones de la imagen. */
  width: number;
  height: number;
  path?: string;
  dataUrl?: string;
}

type ImageElement = Extract<PageElement, { type: "image" }>;
/** Como `PageElement`, pero una imagen lleva la suya en vez del índice que tendrá al enviarse. */
export type EditorElement = Exclude<PageElement, ImageElement> | (Omit<ImageElement, "source"> & { stamp: Stamp });

export interface PlacedItem {
  id: string;
  /** Página, desde 1. */
  page: number;
  element: EditorElement;
}

interface EditorState {
  /** En orden de pintado. */
  items: PlacedItem[];
  selectedId: string | null;
  /** Sube con cada cambio de los elementos. */
  revision: number;
  /** La `revision` que ya está en un PDF. */
  applied: number;
  /** La imagen (o firma) que se está colocando. */
  stamp: Stamp | null;
  /** Cambios sin aplicar que no son elementos (los valores de un formulario, las anotaciones). */
  unsaved: boolean;
  /** Qué se perdería, para el diálogo («escrito en el formulario»). */
  unsavedWhat: string;
  setUnsaved: (unsaved: boolean, what?: string) => void;
  /** Lo que espera a que el usuario confirme que se pierden los cambios. */
  pending: (() => void) | null;
  add: (page: number, element: EditorElement) => string;
  update: (id: string, element: EditorElement) => void;
  remove: (id: string) => void;
  select: (id: string | null) => void;
  markApplied: (revision: number) => void;
  setStamp: (stamp: Stamp | null) => void;
  /** Ejecuta `action`; si se perderían cambios, antes los confirma el usuario. */
  guard: (action: () => void) => void;
  confirmDiscard: () => void;
  cancelDiscard: () => void;
  /** Olvida los elementos (otro PDF); la imagen elegida se conserva. */
  clearItems: () => void;
  reset: () => void;
}

export const isDirty = (s: Pick<EditorState, "items" | "revision" | "applied" | "unsaved">) =>
  s.unsaved || (s.items.length > 0 && s.revision !== s.applied);

const FORM_CHANGES = "escrito en el formulario";

let counter = 0;
/** Sube cada vez que se elige o se olvida una imagen: una carga anterior ya no vale. */
let generation = 0;
const none = { items: [], selectedId: null, pending: null, revision: 0, applied: 0, unsaved: false } satisfies Partial<EditorState>;

export const useEditor = create<EditorState>((set, get) => ({
  ...none,
  stamp: null,
  unsavedWhat: FORM_CHANGES,

  add(page, element) {
    const id = `el-${++counter}`;
    set((s) => ({ items: [...s.items, { id, page, element }], selectedId: id, revision: s.revision + 1 }));
    return id;
  },

  update(id, element) {
    set((s) => ({ items: s.items.map((i) => (i.id === id ? { ...i, element } : i)), revision: s.revision + 1 }));
  },

  remove(id) {
    set((s) => ({
      items: s.items.filter((i) => i.id !== id),
      selectedId: s.selectedId === id ? null : s.selectedId,
      revision: s.revision + 1,
    }));
  },

  select(selectedId) {
    if (get().selectedId !== selectedId) set({ selectedId });
  },

  markApplied(applied) {
    set({ applied });
  },

  setStamp(stamp) {
    generation++;
    set({ stamp });
  },

  setUnsaved(unsaved, what = FORM_CHANGES) {
    set({ unsaved, unsavedWhat: what });
  },

  guard(action) {
    if (!isDirty(get())) {
      action();
      return;
    }
    // Con el diálogo ya abierto, lo nuevo se suma: confirmar hace las dos cosas.
    const before = get().pending;
    set({
      pending: before
        ? () => {
            before();
            action();
          }
        : action,
    });
  },

  confirmDiscard() {
    const action = get().pending;
    set({ ...none });
    action?.();
  },

  cancelDiscard() {
    set({ pending: null });
  },

  clearItems() {
    set({ ...none });
  },

  reset() {
    generation++;
    set({ ...none, stamp: null });
  },
}));

/** Carga una imagen del disco como la que se va a colocar. */
export async function chooseStamp(path: string): Promise<void> {
  const mine = ++generation;
  try {
    const image = await loadImage(path);
    if (mine !== generation) return;
    useEditor.getState().setStamp({
      key: path,
      path,
      name: fileName(path),
      previewUrl: image.url,
      width: image.width,
      height: image.height,
    });
  } catch (e) {
    if (mine !== generation) return;
    useNav.getState().setNotice(errorText(e, "No se pudo leer la imagen."));
  }
}

// Los elementos son de un PDF: en el mismo instante en que cambia o se quita, se olvidan. Va en
// el almacén y no en un efecto: ningún dibujo llega a verlos sobre otro documento.
useOrganize.subscribe((state, previous) => {
  for (const list of ["edit", "sign", "redact", "forms", "annotate", "digital-sign"] as const) {
    const before = previous.lists[list][0]?.id;
    if (before && before !== state.lists[list][0]?.id) useEditor.getState().clearItems();
  }
});
