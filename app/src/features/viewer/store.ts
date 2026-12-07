import { forgetPageText } from "../text/usePageText";
import { create } from "zustand";
import { SpError, closeDocument, openDocument } from "../../ipc/client";
import type { DocInfo } from "../../ipc/types";

export const MIN_ZOOM = 0.5;
export const MAX_ZOOM = 4;

export type Zoom = number | "fit";

export interface Tab {
  id: string;
  path: string;
  name: string;
  status: "loading" | "ready" | "password" | "error";
  doc?: DocInfo;
  error?: SpError;
  zoom: Zoom;
  /** Índice (0-based) de la página actual. */
  page: number;
  /** La contraseña con la que se abrió, si la pidió. Solo en memoria: para no pedirla otra vez al llevarlo a una herramienta. */
  password?: string;
}

interface ViewerState {
  tabs: Tab[];
  activeId: string | null;
  openPath: (path: string) => Promise<void>;
  close: (id: string) => void;
  activate: (id: string) => void;
  setZoom: (id: string, z: Zoom) => void;
  setPage: (id: string, page: number) => void;
  submitPassword: (id: string, password: string) => Promise<void>;
  reset: () => void;
}

/** Clave de comparación de rutas: sin distinguir mayúsculas y con `/` normalizado. */
export function pathKey(path: string): string {
  return path.replace(/\\/g, "/").toLowerCase();
}

function baseName(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

function asSpError(e: unknown): SpError {
  if (e instanceof SpError) return e;
  return new SpError({ code: "io", message: "No se pudo abrir el archivo.", detail: null });
}

function warnClose(e: unknown) {
  console.warn("No se pudo cerrar el documento en el backend", e);
}

let counter = 0;

export const useViewer = create<ViewerState>((set, get) => {
  const patch = (id: string, change: Partial<Tab>) =>
    set((s) => ({ tabs: s.tabs.map((t) => (t.id === id ? { ...t, ...change } : t)) }));

  const load = async (id: string, path: string, password?: string, isRetry = false) => {
    try {
      const doc = await openDocument(path, password);
      if (!get().tabs.some((t) => t.id === id)) {
        // La pestaña se cerró mientras se abría: liberar el documento en el actor.
        void closeDocument(doc.doc_id).catch(warnClose);
        return;
      }
      patch(id, { status: "ready", doc, name: doc.name, error: undefined, password });
    } catch (e) {
      if (!get().tabs.some((t) => t.id === id)) return;
      const err = asSpError(e);
      if (err.code === "password") {
        patch(id, { status: "password", error: isRetry ? err : undefined });
      } else {
        patch(id, { status: "error", error: err });
      }
    }
  };

  return {
    tabs: [],
    activeId: null,

    async openPath(path) {
      const key = pathKey(path);
      const existing = get().tabs.find((t) => pathKey(t.path) === key);
      if (existing) {
        set({ activeId: existing.id });
        if (existing.status === "error") {
          patch(existing.id, { status: "loading", error: undefined });
          await load(existing.id, existing.path);
        }
        return;
      }
      const id = `tab-${++counter}`;
      const tab: Tab = { id, path, name: baseName(path), status: "loading", zoom: "fit", page: 0 };
      set((s) => ({ tabs: [...s.tabs, tab], activeId: id }));
      await load(id, path);
    },

    close(id) {
      const { tabs, activeId } = get();
      const idx = tabs.findIndex((t) => t.id === id);
      if (idx < 0) return;
      const doc = tabs[idx].doc;
      if (doc) {
        forgetPageText(doc.doc_id);
        void closeDocument(doc.doc_id).catch(warnClose);
      }
      const rest = tabs.filter((t) => t.id !== id);
      let next = activeId;
      if (activeId === id) next = (rest[idx] ?? rest[idx - 1])?.id ?? null;
      set({ tabs: rest, activeId: next });
    },

    activate(id) {
      if (get().tabs.some((t) => t.id === id)) set({ activeId: id });
    },

    setZoom(id, z) {
      const zoom = z === "fit" ? z : Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));
      patch(id, { zoom });
    },

    setPage(id, page) {
      const t = get().tabs.find((x) => x.id === id);
      if (!t || t.page === page) return;
      patch(id, { page });
    },

    async submitPassword(id, password) {
      const t = get().tabs.find((x) => x.id === id);
      if (!t) return;
      await load(id, t.path, password, true);
    },

    reset() {
      set({ tabs: [], activeId: null });
    },
  };
});
