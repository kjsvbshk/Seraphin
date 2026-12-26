/**
 * Lo colocado sobre el PDF de la pantalla del editor que está a la vista, todavía sin aplicar.
 * Solo vive en memoria (la firma generada se copia a un temporal al aplicar). Los elementos son de
 * un PDF concreto: al cambiarlo o quitarlo, o al salir de la pantalla, desaparecen.
 */

import { create } from "zustand";
import type {
  AnnotationMark,
  CompressLevel,
  EditableBlock,
  NumberFormat,
  NumberMargin,
  NumberPosition,
  PageElement,
  PageSize,
  WatermarkInk,
  WatermarkLayout,
} from "../../ipc/types";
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
export type EditorElement =
  | Exclude<PageElement, ImageElement>
  | (Omit<ImageElement, "source"> & { stamp: Stamp });

export interface PlacedItem {
  id: string;
  /** Página, desde 1. */
  page: number;
  element: EditorElement;
  /** Bloqueado: se puede elegir, pero no mover, cambiar de tamaño ni borrar sobre la página. */
  locked?: boolean;
}

/** Una página de la copia: una del original (`source`, desde 1) o una en blanco de ese tamaño. */
export type PageSlot = { source: number } | { blank: PageSize };

/** Una marca de agua de texto en todas las páginas de la copia. */
export interface WatermarkSettings {
  text: string;
  /** En puntos, de 12 a 200. */
  size: number;
  ink: WatermarkInk;
  layout: WatermarkLayout;
  angle: 0 | 45;
  /** De 10 a 100. */
  opacity: number;
}

/** Números en todas las páginas de la copia. */
export interface NumberSettings {
  position: NumberPosition;
  margin: NumberMargin;
  format: NumberFormat;
  start: number;
}

/** Un marcado de texto (resaltar, subrayar…) todavía sin guardar: será una anotación. */
export interface PlacedMark {
  id: string;
  /** Página, desde 1. */
  page: number;
  mark: AnnotationMark;
}

/** Un párrafo del PDF reescrito, todavía sin guardar: en la copia sustituye al original. */
export interface PlacedTextEdit {
  id: string;
  /** Página, desde 1. */
  page: number;
  /** El párrafo como está en el PDF. */
  block: EditableBlock;
  /** El texto nuevo; vacío, el párrafo se quita. */
  text: string;
}

/** Lo que guarda el historial: todo lo que irá en la copia, como estaba en ese momento. */
interface Snapshot {
  items: PlacedItem[];
  marks: PlacedMark[];
  textEdits: PlacedTextEdit[];
  layout: PageSlot[] | null;
  watermark: WatermarkSettings | null;
  numbers: NumberSettings | null;
  compression: CompressLevel | null;
}

const snapshot = (s: Snapshot): Snapshot => ({
  items: s.items,
  marks: s.marks,
  textEdits: s.textEdits,
  layout: s.layout,
  watermark: s.watermark,
  numbers: s.numbers,
  compression: s.compression,
});

/** Pasos que se pueden deshacer. */
const MAX_HISTORY = 100;
/** Cambios del mismo elemento más seguidos que esto son un solo gesto (un arrastre, teclear). */
const GESTURE_MS = 400;

interface EditorState {
  /** En orden de pintado. */
  items: PlacedItem[];
  selectedId: string | null;
  /** Los marcados de texto, en el orden en que se hicieron. */
  marks: PlacedMark[];
  /** Los párrafos del PDF reescritos. */
  textEdits: PlacedTextEdit[];
  /** Las páginas de la copia, en orden; `null` = las del original, tal cual. */
  layout: PageSlot[] | null;
  /** La marca de agua y los números que llevará la copia, si los lleva. */
  watermark: WatermarkSettings | null;
  numbers: NumberSettings | null;
  compression: CompressLevel | null;
  /** Estados anteriores, del más viejo al más reciente. */
  past: Snapshot[];
  /** Estados deshechos, el siguiente a rehacer al final. */
  future: Snapshot[];
  /** Lo copiado o cortado; vive mientras la pantalla. */
  clipboard: { element: EditorElement } | null;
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
  /**
   * Cambia las páginas de la copia. `from[i]` es la página de antes (desde 1) que pasa a ser la
   * `i + 1`, o 0 si es nueva. Los elementos van con su página: se quitan con ella y, si se
   * duplica, se duplican.
   */
  setLayout: (layout: PageSlot[], from: number[]) => void;
  /** `typing`: es parte de lo que se está escribiendo (se junta con lo anterior en un solo paso). */
  setWatermark: (watermark: WatermarkSettings | null, typing?: boolean) => void;
  setCompression: (level: CompressLevel | null) => void;
  setNumbers: (numbers: NumberSettings | null) => void;
  addMark: (page: number, mark: AnnotationMark) => void;
  /** Reescribe un párrafo del PDF; con su mismo texto, deja de estar editado. */
  setTextEdit: (page: number, block: EditableBlock, text: string) => void;
  /** Quita los marcados de texto de una página; con `redact`, sus marcas de redacción. */
  clearMarks: (page: number, redact?: boolean) => void;
  /** Empieza un gesto continuo (un arrastre) sobre un elemento: sus cambios son un solo paso. */
  beginGesture: (id: string) => void;
  endGesture: () => void;
  undo: () => void;
  redo: () => void;
  copy: (id: string) => void;
  cut: (id: string) => void;
  /** Lo pinta encima de todo lo demás. */
  toFront: (id: string) => void;
  /** Lo pinta debajo de todo lo demás. */
  toBack: (id: string) => void;
  setLocked: (id: string, locked: boolean) => void;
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

export const isDirty = (
  s: Pick<EditorState, "items" | "marks" | "textEdits" | "layout" | "watermark" | "numbers" | "compression" | "revision" | "applied" | "unsaved">,
) => s.unsaved || (hasWork(s) && s.revision !== s.applied);

/** Hay algo que llevar a una copia. */
export const hasWork = (s: Pick<EditorState, "items" | "marks" | "textEdits" | "layout" | "watermark" | "numbers" | "compression">) =>
  s.items.length > 0 || s.marks.length > 0 || s.textEdits.length > 0 || s.layout !== null || s.watermark !== null || s.numbers !== null || s.compression !== null;

const FORM_CHANGES = "escrito en el formulario";

let counter = 0;
/** Sube cada vez que se elige o se olvida una imagen: una carga anterior ya no vale. */
let generation = 0;
const none = {
  items: [],
  marks: [],
  textEdits: [],
  layout: null,
  watermark: null,
  numbers: null,
  compression: null,
  past: [],
  future: [],
  selectedId: null,
  pending: null,
  revision: 0,
  applied: 0,
  unsaved: false,
} satisfies Partial<EditorState>;

/** El último cambio de un elemento, para saber si el siguiente es del mismo gesto. */
let lastEdit: { id: string; at: number } | null = null;
/** El elemento que se está arrastrando: mientras dure, sus cambios no se parten por tiempo. */
let gestureOf: string | null = null;
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

export const useEditor = create<EditorState>((set, get) => {
  /** Pone `items` como estado nuevo y guarda el anterior en el historial. */
  const commit = (
    items: PlacedItem[],
    extra: Partial<EditorState> = {},
    gesture?: string,
  ) => {
    const now = Date.now();
    const same =
      gesture !== undefined &&
      lastEdit?.id === gesture &&
      (gestureOf === gesture || now - lastEdit.at < GESTURE_MS);
    lastEdit = gesture === undefined ? null : { id: gesture, at: now };
    set((s) => ({
      ...extra,
      items,
      past: same ? s.past : [...s.past, snapshot(s)].slice(-MAX_HISTORY),
      future: [],
      revision: s.revision + 1,
    }));
  };
  /** La selección, si sigue existiendo en `items`. */
  const kept = (items: PlacedItem[], id: string | null) =>
    id && items.some((i) => i.id === id) ? id : null;

  return {
    ...none,

    beginGesture(id) {
      gestureOf = id;
      lastEdit = null;
    },

    endGesture() {
      gestureOf = null;
      lastEdit = null;
    },

    stamp: null,
    clipboard: null,
    unsavedWhat: FORM_CHANGES,

    add(page, element) {
      const id = `el-${++counter}`;
      commit([...get().items, { id, page, element }], { selectedId: id });
      return id;
    },

    update(id, element) {
      const current = get().items.find((i) => i.id === id);
      if (!current || same(current.element, element)) return;
      commit(
        get().items.map((i) => (i.id === id ? { ...i, element } : i)),
        {},
        id,
      );
    },

    remove(id) {
      if (!get().items.some((i) => i.id === id)) return;
      const items = get().items.filter((i) => i.id !== id);
      commit(items, { selectedId: kept(items, get().selectedId) });
    },

    setLayout(layout, from) {
      // Lo que va sobre una página va con ella: la primera que la lleva lo conserva; las demás, una copia.
      const moved = <T extends { id: string; page: number }>(list: T[]) =>
        list.flatMap((entry) => {
          const copies: T[] = [];
          from.forEach((old, i) => {
            if (old !== entry.page) return;
            copies.push({ ...entry, id: copies.length === 0 ? entry.id : `el-${++counter}`, page: i + 1 });
          });
          return copies;
        });
      const items = moved(get().items);
      commit(items, { layout, marks: moved(get().marks), textEdits: moved(get().textEdits), selectedId: kept(items, get().selectedId) });
    },

    addMark(page, mark) {
      commit(get().items, { marks: [...get().marks, { id: `el-${++counter}`, page, mark }] });
    },

    setTextEdit(page, block, text) {
      const edits = get().textEdits;
      const found = edits.find((e) => e.page === page && e.block.x === block.x && e.block.y === block.y);
      // Teclear seguido en un párrafo es un solo paso.
      const gesture = `text-${page}-${block.x}-${block.y}`;
      if (text === block.text) {
        if (found) commit(get().items, { textEdits: edits.filter((e) => e !== found) }, gesture);
        return;
      }
      if (found?.text === text) return;
      const textEdits = found
        ? edits.map((e) => (e === found ? { ...e, text } : e))
        : [...edits, { id: `el-${++counter}`, page, block, text }];
      commit(get().items, { textEdits }, gesture);
    },

    clearMarks(page, redact = false) {
      const marks = get().marks.filter((m) => m.page !== page || (m.mark.type === "redact") !== redact);
      if (marks.length !== get().marks.length) commit(get().items, { marks });
    },

    setWatermark(watermark, typing = false) {
      if (same(get().watermark, watermark)) return;
      commit(get().items, { watermark }, typing ? "watermark" : undefined);
    },

    setCompression(compression) {
      if (get().compression !== compression) commit(get().items, { compression });
    },

    setNumbers(numbers) {
      if (same(get().numbers, numbers)) return;
      commit(get().items, { numbers });
    },

    undo() {
      const { past, future, selectedId, revision } = get();
      const before = past[past.length - 1];
      if (!before) return;
      lastEdit = null;
      set({
        ...before,
        past: past.slice(0, -1),
        future: [...future, snapshot(get())],
        selectedId: kept(before.items, selectedId),
        revision: revision + 1,
      });
    },

    redo() {
      const { past, future, selectedId, revision } = get();
      const next = future[future.length - 1];
      if (!next) return;
      lastEdit = null;
      set({
        ...next,
        past: [...past, snapshot(get())],
        future: future.slice(0, -1),
        selectedId: kept(next.items, selectedId),
        revision: revision + 1,
      });
    },

    copy(id) {
      const item = get().items.find((i) => i.id === id);
      if (item) set({ clipboard: { element: item.element } });
    },

    cut(id) {
      get().copy(id);
      get().remove(id);
    },

    toFront(id) {
      const { items } = get();
      const item = items.find((i) => i.id === id);
      if (!item || items[items.length - 1] === item) return;
      commit([...items.filter((i) => i !== item), item]);
    },

    toBack(id) {
      const { items } = get();
      const item = items.find((i) => i.id === id);
      if (!item || items[0] === item) return;
      commit([item, ...items.filter((i) => i !== item)]);
    },

    setLocked(id, locked) {
      const current = get().items.find((i) => i.id === id);
      if (!current || Boolean(current.locked) === locked) return;
      commit(get().items.map((i) => (i.id === id ? { ...i, locked } : i)));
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
      lastEdit = null;
      gestureOf = null;
      set({ ...none, stamp: null, clipboard: null });
    },
  };
});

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
  for (const list of [
    "edit",
    "sign",
    "redact",
    "forms",
    "annotate",
    "digital-sign",
  ] as const) {
    const before = previous.lists[list][0]?.id;
    if (before && before !== state.lists[list][0]?.id)
      useEditor.getState().clearItems();
  }
});
