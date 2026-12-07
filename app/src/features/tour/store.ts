/** La guía en marcha y cuáles se han visto ya (se recuerda en este equipo; nada sale de él). */

import { create } from "zustand";
import type { TourDef, TourStep } from "./tours";

export const SEEN_KEY = "seraphin.tours.seen";

function loadSeen(): string[] {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(SEEN_KEY) ?? "[]");
    return Array.isArray(raw) ? raw.filter((x): x is string => typeof x === "string") : [];
  } catch {
    return [];
  }
}

function saveSeen(seen: string[]): void {
  try {
    localStorage.setItem(SEEN_KEY, JSON.stringify(seen));
  } catch {
    // Sin almacenamiento, la guía se volverá a ofrecer: no es grave.
  }
}

export const selectorOf = (target: string) => `[data-tour="${target}"]`;

/** ¿Está la zona en pantalla ahora mismo? */
function present(step: TourStep): boolean {
  if (!step.target) return true;
  const el = document.querySelector<HTMLElement>(selectorOf(step.target));
  return el !== null && window.getComputedStyle(el).display !== "none";
}

interface TourState {
  /** La guía en marcha, con los pasos cuya zona está a la vista. */
  tour: { id: string; name: string; steps: TourStep[] } | null;
  index: number;
  seen: string[];
  start: (def: TourDef) => void;
  next: () => void;
  prev: () => void;
  /** Cierra la guía (terminada o saltada): no se vuelve a ofrecer sola. */
  stop: () => void;
  dismiss: (id: string) => void;
  /** Para pruebas: como recién instalada. */
  reset: () => void;
}

export const useTour = create<TourState>((set, get) => {
  const markSeen = (id: string) => {
    const seen = get().seen;
    if (seen.includes(id)) return;
    const next = [...seen, id];
    saveSeen(next);
    set({ seen: next });
  };
  return {
    tour: null,
    index: 0,
    seen: loadSeen(),
    start(def) {
      const steps = def.steps.filter(present);
      if (!steps.length) return;
      set({ tour: { id: def.id, name: def.name, steps }, index: 0 });
    },
    next() {
      const { tour, index } = get();
      if (!tour) return;
      if (index >= tour.steps.length - 1) get().stop();
      else set({ index: index + 1 });
    },
    prev() {
      set((s) => ({ index: Math.max(0, s.index - 1) }));
    },
    stop() {
      const { tour } = get();
      if (!tour) return;
      markSeen(tour.id);
      set({ tour: null, index: 0 });
    },
    dismiss: markSeen,
    reset() {
      set({ tour: null, index: 0, seen: loadSeen() });
    },
  };
});
