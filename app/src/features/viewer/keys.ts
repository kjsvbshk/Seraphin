export type ViewerAction =
  | { type: "closeTab" }
  | { type: "cycleTab"; dir: 1 | -1 }
  | { type: "zoom"; dir: 1 | -1 }
  /** Seleccionar todo el texto de la página actual. */
  | { type: "selectPage" }
  | { type: "goto"; target: "first" | "last" | "prev" | "next" };

export interface KeyInfo {
  key: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  /** Etiqueta del elemento con foco (p. ej. "INPUT"). */
  targetTag?: string;
  /** Si el foco está en un campo editable. */
  editable?: boolean;
}

const EDITABLE = new Set(["INPUT", "TEXTAREA", "SELECT"]);

/** Traduce una pulsación a una acción del visor, o `null` si no aplica. */
export function viewerKeyAction(k: KeyInfo): ViewerAction | null {
  const inField = Boolean(k.editable || (k.targetTag && EDITABLE.has(k.targetTag.toUpperCase())));
  if (k.ctrlKey) {
    if (k.key === "w" || k.key === "W") return { type: "closeTab" };
    if (k.key === "Tab") return { type: "cycleTab", dir: k.shiftKey ? -1 : 1 };
    if (k.key === "=" || k.key === "+") return { type: "zoom", dir: 1 };
    if (k.key === "-") return { type: "zoom", dir: -1 };
    // En un campo, Ctrl+A es del campo.
    if ((k.key === "a" || k.key === "A") && !inField) return { type: "selectPage" };
    return null;
  }
  if (inField) return null;
  switch (k.key) {
    case "Home":
      return { type: "goto", target: "first" };
    case "End":
      return { type: "goto", target: "last" };
    case "PageUp":
      return { type: "goto", target: "prev" };
    case "PageDown":
      return { type: "goto", target: "next" };
    default:
      return null;
  }
}

/** Índice de página (0-based) destino de una acción `goto`, acotado al documento. */
export function gotoIndex(target: "first" | "last" | "prev" | "next", page: number, pageCount: number): number {
  const last = Math.max(0, pageCount - 1);
  switch (target) {
    case "first":
      return 0;
    case "last":
      return last;
    case "prev":
      return Math.max(0, page - 1);
    case "next":
      return Math.min(last, page + 1);
  }
}
