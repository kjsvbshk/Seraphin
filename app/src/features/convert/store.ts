import { create } from "zustand";
import type { Format } from "../../ipc/types";
import { docFormatOfPath } from "./formats";

export interface DocItem {
  path: string;
  /** Formato detectado por la extensión (`null` si no es de los que convierte esta pantalla). */
  format: Format | null;
}

interface ToPdfState {
  items: DocItem[];
  add: (paths: string[]) => void;
  remove: (path: string) => void;
  clear: () => void;
}

export const useToPdf = create<ToPdfState>((set) => ({
  items: [],
  add(paths) {
    set((s) => {
      const known = new Set(s.items.map((i) => i.path.toLowerCase()));
      const fresh: DocItem[] = [];
      for (const path of paths) {
        const key = path.toLowerCase();
        if (known.has(key)) continue;
        known.add(key);
        fresh.push({ path, format: docFormatOfPath(path) });
      }
      return fresh.length ? { items: [...s.items, ...fresh] } : s;
    });
  },
  remove: (path) => set((s) => ({ items: s.items.filter((i) => i.path !== path) })),
  clear: () => set({ items: [] }),
}));
