/**
 * Las páginas tal como las va dejando el usuario en «Rotar» y «Organizar»: sobreviven al cambiar
 * de pantalla, igual que la lista de archivos. Sin contraseñas.
 */

import { useEffect, useMemo } from "react";
import { create } from "zustand";
import { EMPTY, sync, type Arrangement, type Item } from "./pages";
import type { PdfItem } from "./store";

type ArrangementId = "rotate" | "organize";

export const useArrangements = create<Record<ArrangementId, Arrangement> & { reset: () => void }>((set) => ({
  rotate: EMPTY,
  organize: EMPTY,
  reset: () => set({ rotate: EMPTY, organize: EMPTY }),
}));

export function useArrangement(list: ArrangementId, sources: PdfItem[]) {
  const stored = useArrangements((s) => s[list]);
  // Se ajusta a los archivos durante el render: nunca se pinta (ni se envía) una página de un
  // archivo que ya no está.
  const current = useMemo(() => sync(stored, sources), [stored, sources]);
  useEffect(() => {
    if (current !== stored) useArrangements.setState({ [list]: current });
  }, [current, stored, list]);
  return {
    items: current.items,
    setItems: (items: Item[]) => useArrangements.setState({ [list]: { ...current, items } }),
    /** Vuelve a las páginas de los archivos, sin cambios. */
    restore: () => useArrangements.setState({ [list]: EMPTY }),
  };
}
