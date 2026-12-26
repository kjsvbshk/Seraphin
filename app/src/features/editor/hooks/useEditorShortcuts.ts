import { useSession } from "../../session/store";
import { useCallback, useEffect, useRef, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { useEditor, type PlacedItem } from "../store";

/** Controles que no escriben texto: en ellos los atajos siguen siendo del editor. */
const NOT_TEXT = new Set(["checkbox", "radio", "color", "range", "button", "submit", "reset", "file"]);
const inField = (target: EventTarget | null) => {
  if (!(target instanceof HTMLElement)) return false;
  if (target instanceof HTMLInputElement) return !NOT_TEXT.has(target.type);
  return target.isContentEditable || target.tagName === "TEXTAREA" || target.tagName === "SELECT";
};

/** La cinta es una barra de herramientas: las flechas llevan de un control al siguiente. */
export function ribbonKey(e: ReactKeyboardEvent<HTMLDivElement>) {
  if (e.key !== "ArrowRight" && e.key !== "ArrowLeft") return;
  if (inField(e.target)) return;
  const controls = [...e.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled)")];
  const at = controls.indexOf(document.activeElement as HTMLElement);
  if (at < 0) return;
  e.preventDefault();
  controls[(at + (e.key === "ArrowRight" ? 1 : -1) + controls.length) % controls.length]?.focus();
}


interface Shortcuts {
  save: (folder: string | null) => Promise<void>;
  paste: () => void;
  duplicate: () => void;
  cut: () => void;
  selected: PlacedItem | undefined;
  goTo: (page: number) => void;
  confirming: boolean;
}

export function useEditorShortcuts(actions: Shortcuts) {
  const live = useRef(actions);
  live.current = actions;
  // Estable: las miniaturas no se vuelven a pintar con cada cambio de lo colocado.
  const onThumb = useCallback((n: number) => live.current.goTo(n), []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      // Con el diálogo de cambios sin aplicar abierto, el teclado es suyo.
      if (useSession.getState().waiting || useEditor.getState().pending) return;
      const now = live.current;
      // Lo mismo con el de aplicar la redacción: nada cambia ni se guarda por debajo.
      if (now.confirming) return;
      const k = e.key.toLowerCase();
      if (k === "s") {
        e.preventDefault();
        void now.save(null);
        return;
      }
      if (inField(e.target)) return;
      const store = useEditor.getState();
      if (k === "z" && !e.shiftKey) store.undo();
      else if (k === "y" || (k === "z" && e.shiftKey)) store.redo();
      else if (k === "v") now.paste();
      else if (k === "d" && now.selected) now.duplicate();
      else if ((k === "c" || k === "x") && now.selected) {
        // Con texto de la página seleccionado, copiar es copiar ese texto.
        if (window.getSelection()?.toString()) return;
        if (k === "c") store.copy(now.selected.id);
        else now.cut();
      } else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return onThumb;
}
