/**
 * Los PDF de cada pantalla de Organizar y de seguridad y ajustes. Cada lista sobrevive al cambiar de pantalla; los
 * documentos abiertos para las miniaturas, no. Las contraseñas solo viven aquí, en memoria, y
 * desaparecen al quitar el archivo.
 */

import { forgetPageText } from "../text/usePageText";
import { create } from "zustand";
import { SpError, closeDocument, openDocument } from "../../ipc/client";
import type { PageSize } from "../../ipc/types";
import { errorText } from "../ocr/store";
import { pathKey } from "../viewer/store";

/** Coinciden con los ids de herramienta y de pantalla. */
export type ListId =
  | "merge"
  | "split"
  | "extract-pages"
  | "delete-pages"
  | "rotate"
  | "organize"
  // Seguridad y ajustes (`features/docops`): un solo PDF.
  | "protect"
  | "unlock"
  | "flatten"
  | "compress"
  | "page-numbers"
  | "watermark"
  | "crop"
  | "forms"
  | "pdf-to-pdfa"
  | "digital-sign"
  // Editor de página (`features/editor`): un solo PDF, abierto para verlo.
  | "edit"
  | "sign"
  | "redact"
  | "annotate";

/** Qué listas admiten varios archivos y cuáles necesitan el documento abierto (vista previa y miniaturas). */
const LISTS: Record<ListId, { multiple: boolean; keepOpen: boolean }> = {
  merge: { multiple: true, keepOpen: false },
  split: { multiple: false, keepOpen: true },
  "extract-pages": { multiple: false, keepOpen: true },
  "delete-pages": { multiple: false, keepOpen: true },
  rotate: { multiple: false, keepOpen: true },
  organize: { multiple: true, keepOpen: true },
  protect: { multiple: false, keepOpen: true },
  unlock: { multiple: false, keepOpen: true },
  flatten: { multiple: false, keepOpen: true },
  compress: { multiple: false, keepOpen: true },
  "page-numbers": { multiple: false, keepOpen: true },
  watermark: { multiple: false, keepOpen: true },
  crop: { multiple: false, keepOpen: true },
  forms: { multiple: false, keepOpen: true },
  "pdf-to-pdfa": { multiple: false, keepOpen: true },
  // Coloca el recuadro de la firma sobre la página.
  "digital-sign": { multiple: false, keepOpen: true },
  edit: { multiple: false, keepOpen: true },
  sign: { multiple: false, keepOpen: true },
  redact: { multiple: false, keepOpen: true },
  annotate: { multiple: false, keepOpen: true },
};

export function acceptsMany(list: ListId): boolean {
  return LISTS[list].multiple;
}

export interface PdfItem {
  id: string;
  path: string;
  status: "loading" | "ready" | "password" | "error";
  /** Solo si el archivo la necesitó y era correcta. */
  password?: string;
  pageCount?: number;
  /** Tamaño de cada página en puntos. */
  pages?: PageSize[];
  /** Documento abierto en Rust (para las miniaturas); solo mientras la pantalla está a la vista. */
  docId?: string;
  error?: string;
}

type Lists = Record<ListId, PdfItem[]>;

interface OrganizeState {
  lists: Lists;
  /**
   * Añade PDF; en las listas de un solo archivo, el primero sustituye al que hubiera. Devuelve
   * cuántos no se añadieron por estar ya en la lista.
   */
  add: (list: ListId, paths: string[]) => number;
  remove: (list: ListId, id: string) => void;
  /** Lleva el archivo a la posición `to`. */
  move: (list: ListId, id: string, to: number) => void;
  clear: (list: ListId) => void;
  submitPassword: (list: ListId, id: string, password: string) => Promise<void>;
  /** La pantalla de la lista está a la vista: reabre lo que necesite. */
  activate: (list: ListId) => void;
  /** La pantalla se fue: cierra los documentos abiertos. */
  release: (list: ListId) => void;
  reset: () => void;
}

const empty = (): Lists => ({
  merge: [],
  split: [],
  "extract-pages": [],
  "delete-pages": [],
  rotate: [],
  organize: [],
  protect: [],
  unlock: [],
  flatten: [],
  compress: [],
  "page-numbers": [],
  watermark: [],
  crop: [],
  forms: [],
  "pdf-to-pdfa": [],
  "digital-sign": [],
  edit: [],
  sign: [],
  redact: [],
  annotate: [],
});

function close(docId: string): void {
  forgetPageText(docId);
  void closeDocument(docId).catch((e: unknown) => console.warn("No se pudo cerrar el documento en el backend", e));
}

let counter = 0;
/** Contraseñas ya escritas en otra parte de la app (el visor), por archivo. Solo en memoria y de un solo uso. */
const remembered = new Map<string, string>();

/** El próximo `add` de ese archivo lo abre con esta contraseña, sin volver a pedirla. */
export function rememberPassword(path: string, password: string): void {
  remembered.set(pathKey(path), password);
}

/** Pantallas a la vista. */
const active = new Set<ListId>();
/** Archivos que se están abriendo. */
const opening = new Set<string>();
/** Archivos que esperan turno en la fila. */
const waiting = new Set<string>();
/** Las aperturas al añadir van en fila: soltar cien PDF no abre cien documentos a la vez. */
let queue: Promise<void> = Promise.resolve();

export const useOrganize = create<OrganizeState>((set, get) => {
  const find = (list: ListId, id: string) => get().lists[list].find((i) => i.id === id);
  const update = (list: ListId, change: (items: PdfItem[]) => PdfItem[]) =>
    set((s) => ({ lists: { ...s.lists, [list]: change(s.lists[list]) } }));
  const patch = (list: ListId, id: string, change: Partial<PdfItem>) =>
    update(list, (items) => items.map((i) => (i.id === id ? { ...i, ...change } : i)));

  const load = async (list: ListId, id: string, password?: string) => {
    const item = find(list, id);
    if (!item || opening.has(id)) return;
    opening.add(id);
    const secret = password ?? item.password;
    try {
      const doc = await openDocument(item.path, secret);
      const current = find(list, id);
      const keep = current !== undefined && LISTS[list].keepOpen && active.has(list) && !current.docId;
      if (!keep) close(doc.doc_id);
      if (!current) return;
      patch(list, id, {
        status: "ready",
        password: secret,
        pageCount: doc.page_count,
        pages: doc.pages,
        docId: keep ? doc.doc_id : current.docId,
        error: undefined,
      });
    } catch (e) {
      const message = errorText(e, "No se pudo abrir el archivo.");
      if (e instanceof SpError && e.code === "password") {
        // Sin mensaje la primera vez: todavía no se ha probado ninguna contraseña.
        patch(list, id, { status: "password", password: undefined, error: secret === undefined ? undefined : message });
      } else {
        patch(list, id, { status: "error", error: message });
      }
    } finally {
      opening.delete(id);
    }
  };

  // Una sola apertura pendiente por archivo: salir y volver a la pantalla (o la activación
  // doble de StrictMode) no lo abre dos veces.
  const enqueue = (list: ListId, id: string) => {
    if (waiting.has(id) || opening.has(id)) return;
    waiting.add(id);
    queue = queue.then(() => {
      waiting.delete(id);
      const item = find(list, id);
      // Reabrir solo hace falta si al llegar su turno la pantalla sigue a la vista.
      if (item?.status === "ready" && (item.docId || !active.has(list))) return;
      return load(list, id);
    });
  };

  const drop = (items: PdfItem[]) => {
    for (const i of items) if (i.docId) close(i.docId);
  };

  return {
    lists: empty(),

    add(list, paths) {
      const { multiple } = LISTS[list];
      const current = get().lists[list];
      const known = new Set(current.map((i) => pathKey(i.path)));
      const fresh: PdfItem[] = [];
      let repeated = 0;
      for (const path of multiple ? paths : paths.slice(0, 1)) {
        const key = pathKey(path);
        if (known.has(key)) {
          repeated++;
          continue;
        }
        known.add(key);
        const password = remembered.get(key);
        remembered.delete(key);
        fresh.push({ id: `org-${++counter}`, path, status: "loading", password });
      }
      if (!fresh.length) return repeated;
      if (!multiple) drop(current);
      update(list, (items) => (multiple ? [...items, ...fresh] : fresh));
      for (const item of fresh) enqueue(list, item.id);
      return repeated;
    },

    remove(list, id) {
      drop(get().lists[list].filter((i) => i.id === id));
      update(list, (items) => items.filter((i) => i.id !== id));
    },

    move(list, id, to) {
      const items = [...get().lists[list]];
      const from = items.findIndex((i) => i.id === id);
      if (from < 0 || to < 0 || to >= items.length || from === to) return;
      const [item] = items.splice(from, 1);
      items.splice(to, 0, item);
      update(list, () => items);
    },

    clear(list) {
      drop(get().lists[list]);
      update(list, () => []);
    },

    async submitPassword(list, id, password) {
      await load(list, id, password);
    },

    activate(list) {
      active.add(list);
      if (!LISTS[list].keepOpen) return;
      for (const i of get().lists[list]) if (i.status === "ready" && !i.docId) enqueue(list, i.id);
    },

    release(list) {
      active.delete(list);
      drop(get().lists[list]);
      update(list, (items) => items.map((i) => (i.docId ? { ...i, docId: undefined } : i)));
    },

    reset() {
      active.clear();
      opening.clear();
      waiting.clear();
      queue = Promise.resolve();
      set({ lists: empty() });
    },
  };
});
