import { create } from "zustand";

export type Screen = "home" | "viewer" | "images-to-pdf" | "pdf-to-images" | "from-pdf" | "ocr-pdf" | "to-pdf" | "settings" | PdfListScreenId;

/** Pantallas de Organizar: coinciden con el id de su herramienta y de su lista de archivos. */
export const ORGANIZE_SCREENS = ["merge", "split", "extract-pages", "delete-pages", "rotate", "organize"] as const;
export type OrganizeScreenId = (typeof ORGANIZE_SCREENS)[number];

/** Pantallas de seguridad y ajustes; también coinciden con su herramienta y su lista. */
export const DOCOPS_SCREENS = [
  "protect",
  "unlock",
  "flatten",
  "compress",
  "page-numbers",
  "watermark",
  "crop",
  "forms",
  "pdf-to-pdfa",
  "digital-sign",
] as const;

/** Pantallas con el editor de página (`features/editor`). */
export const EDITOR_SCREENS = ["edit", "sign", "redact", "annotate"] as const;
export type EditorScreenId = (typeof EDITOR_SCREENS)[number];

export function isEditorScreen(screen: string): screen is EditorScreenId {
  return EDITOR_SCREENS.some((s) => s === screen);
}

/** Pantallas que trabajan con su propia lista de PDF. */
export type PdfListScreenId = OrganizeScreenId | (typeof DOCOPS_SCREENS)[number] | EditorScreenId;

export function isPdfListScreen(screen: string): screen is PdfListScreenId {
  return [...ORGANIZE_SCREENS, ...DOCOPS_SCREENS, ...EDITOR_SCREENS].some((s) => s === screen);
}

/** Formato de Office al que convierte «Desde PDF». */
export type OfficeTarget = "docx" | "xlsx" | "pptx";

interface NavState {
  screen: Screen;
  jobsOpen: boolean;
  /** Formato preseleccionado al entrar en PDF → imagen. */
  imageFormat: "jpg" | "png";
  /** PDF que PDF → imagen debe usar (p. ej. soltado sobre esa pantalla). */
  pdfForImages: string | null;
  /** Formato preseleccionado al entrar en «Desde PDF». */
  officeTarget: OfficeTarget;
  /** PDF que «Desde PDF» debe usar (p. ej. soltado sobre esa pantalla). */
  pdfForOffice: string | null;
  /** PDF que «PDF con OCR» debe usar (p. ej. soltado sobre esa pantalla). */
  pdfForOcr: string | null;
  notice: string | null;
  /** Sube con cada aviso puesto. */
  noticeSeq: number;
  /**
   * La pantalla a la vista puede retener la salida (cambios sin aplicar): recibe cómo salir y
   * lo llama cuando proceda.
   */
  leaveGuard: ((leave: () => void) => void) | null;
  /** Va a `s`; `then` se ejecuta después, solo si se llega a salir (la salida puede esperar a una confirmación). */
  go: (s: Screen, then?: () => void) => void;
  toggleJobs: () => void;
  openJobs: () => void;
  setImageFormat: (f: "jpg" | "png") => void;
  setPdfForImages: (p: string | null) => void;
  setOfficeTarget: (t: OfficeTarget) => void;
  setPdfForOffice: (p: string | null) => void;
  setPdfForOcr: (p: string | null) => void;
  setNotice: (n: string | null) => void;
}

export const useNav = create<NavState>((set, get) => ({
  screen: "home",
  jobsOpen: false,
  imageFormat: "jpg",
  pdfForImages: null,
  officeTarget: "docx",
  pdfForOffice: null,
  pdfForOcr: null,
  notice: null,
  noticeSeq: 0,
  leaveGuard: null,
  // El aviso habla de la pantalla en la que salió: al cambiar, se cierra. Salvo los puestos
  // después de pedir el cambio (si la salida se hace esperar), que hablan de lo que se pidió.
  go: (screen, then) => {
    const { leaveGuard, screen: current, noticeSeq } = get();
    const move = () =>
      set((s) => (s.screen === screen || s.noticeSeq !== noticeSeq ? { screen } : { screen, notice: null }));
    const leave = () => {
      move();
      then?.();
    };
    if (leaveGuard && screen !== current) leaveGuard(leave);
    else leave();
  },
  toggleJobs: () => set((s) => ({ jobsOpen: !s.jobsOpen })),
  openJobs: () => set({ jobsOpen: true }),
  setImageFormat: (imageFormat) => set({ imageFormat }),
  setPdfForImages: (pdfForImages) => set({ pdfForImages }),
  setOfficeTarget: (officeTarget) => set({ officeTarget }),
  setPdfForOffice: (pdfForOffice) => set({ pdfForOffice }),
  setPdfForOcr: (pdfForOcr) => set({ pdfForOcr }),
  setNotice: (notice) => set((s) => ({ notice, noticeSeq: s.noticeSeq + 1 })),
}));

/** Nombre de archivo legible de una ruta. */
export function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}
