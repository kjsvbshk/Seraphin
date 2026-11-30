import { create } from "zustand";
import { imageThumbnail } from "../../ipc/client";
import { pathKey } from "../viewer/store";

export interface ImageItem {
  path: string;
  /** `data:` URL; `"none"` si no hay vista previa (HEIC o error); `undefined` mientras carga. */
  thumb?: string;
}

interface ImagesState {
  items: ImageItem[];
  add: (paths: string[]) => void;
  remove: (path: string) => void;
  move: (path: string, dir: -1 | 1) => void;
  clear: () => void;
}

const THUMB_PX = 128;
const queue: string[] = [];
let running = 0;

/** Quita de la cola de miniaturas pendientes las rutas que cumplan `pred`. */
function dropQueued(pred: (p: string) => boolean) {
  for (let i = queue.length - 1; i >= 0; i--) if (pred(queue[i])) queue.splice(i, 1);
}
const MAX_PARALLEL = 3;

export const useImages = create<ImagesState>((set, get) => {
  const setThumb = (path: string, thumb: string) =>
    set((s) => ({ items: s.items.map((i) => (i.path === path ? { ...i, thumb } : i)) }));

  const pump = () => {
    while (running < MAX_PARALLEL && queue.length) {
      const path = queue.shift() as string;
      running++;
      imageThumbnail(path, THUMB_PX)
        .then((url) => setThumb(path, url))
        .catch(() => setThumb(path, "none"))
        .finally(() => {
          running--;
          pump();
        });
    }
  };

  return {
    items: [],
    add(paths) {
      const known = new Set(get().items.map((i) => pathKey(i.path)));
      const fresh: string[] = [];
      for (const p of paths) {
        const k = pathKey(p);
        if (!known.has(k)) {
          known.add(k);
          fresh.push(p);
        }
      }
      if (!fresh.length) return;
      set((s) => ({ items: [...s.items, ...fresh.map((path) => ({ path }))] }));
      queue.push(...fresh);
      pump();
    },
    remove(path) {
      dropQueued((p) => p === path);
      set((s) => ({ items: s.items.filter((i) => i.path !== path) }));
    },
    move(path, dir) {
      set((s) => {
        const i = s.items.findIndex((x) => x.path === path);
        const j = i + dir;
        if (i < 0 || j < 0 || j >= s.items.length) return s;
        const items = [...s.items];
        [items[i], items[j]] = [items[j], items[i]];
        return { items };
      });
    },
    clear() {
      dropQueued(() => true);
      set({ items: [] });
    },
  };
});
