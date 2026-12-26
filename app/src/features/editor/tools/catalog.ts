import {
  AlignCenter,
  AlignLeft,
  AlignRight,
  ArrowRight,
  Circle,
  Eraser,
  Highlighter,
  Image as ImageIcon,
  MousePointer2,
  Pencil,
  Slash,
  Spline,
  Square,
  SquareDashed,
  Strikethrough,
  TextCursorInput,
  Type,
  Underline,
  type LucideIcon,
} from "lucide-react";
import { type Align } from "../font";
import { type DrawTool } from "../PageEditor";

export type Tool = "select" | "text" | "image" | "rect" | "ellipse" | "line" | "arrow" | "ink" | "cover" | "blackout" | "redact_zone" | "edit_text";

export interface ToolDef {
  value: Tool;
  label: string;
  draw: DrawTool;
  icon: LucideIcon;
}

/** Las herramientas de «Insertar», por grupos de la cinta. */
export const TOOL_GROUPS: { label: string; tools: ToolDef[] }[] = [
  { label: "Selección", tools: [{ value: "select", label: "Seleccionar", draw: "select", icon: MousePointer2 }] },
  // El texto que ya trae el PDF: se reescribe en su sitio y el viejo sale de la copia.
  { label: "Texto del PDF", tools: [{ value: "edit_text", label: "Editar texto", draw: "select", icon: TextCursorInput }] },
  {
    label: "Contenido",
    tools: [
      { value: "text", label: "Texto", draw: "box", icon: Type },
      { value: "image", label: "Imagen", draw: "box", icon: ImageIcon },
    ],
  },
  {
    label: "Formas",
    tools: [
      { value: "rect", label: "Rectángulo", draw: "box", icon: Square },
      { value: "ellipse", label: "Elipse", draw: "box", icon: Circle },
      { value: "line", label: "Línea", draw: "line", icon: Slash },
      { value: "arrow", label: "Flecha", draw: "line", icon: ArrowRight },
      { value: "ink", label: "Dibujo", draw: "ink", icon: Pencil },
    ],
  },
  { label: "Corregir", tools: [{ value: "cover", label: "Tapar y reescribir", draw: "box", icon: Eraser }] },
];
/** Las de «Proteger»: tapar con una figura (el texto sigue debajo) y marcar una zona para redactar. */
export const BLACKOUT: ToolDef = { value: "blackout", label: "Tapar con una figura", draw: "box", icon: Square };
export const REDACT_ZONE: ToolDef = { value: "redact_zone", label: "Marcar una zona", draw: "box", icon: SquareDashed };
export const TOOLS = [...TOOL_GROUPS.flatMap((g) => g.tools), BLACKOUT, REDACT_ZONE];

export const TABS = [
  { id: "home", label: "Inicio" },
  { id: "insert", label: "Insertar" },
  { id: "page", label: "Página" },
  { id: "protect", label: "Proteger" },
  { id: "view", label: "Vista" },
  { id: "finish", label: "Finalizar" },
];

export type TextMark = "highlight" | "underline" | "strikeout" | "squiggly";
export const MARKS: { value: TextMark; label: string; icon: LucideIcon }[] = [
  { value: "highlight", label: "Destacar texto", icon: Highlighter },
  { value: "underline", label: "Subrayar texto", icon: Underline },
  { value: "strikeout", label: "Tachar texto", icon: Strikethrough },
  { value: "squiggly", label: "Subrayado ondulado", icon: Spline },
];
export const HIGHLIGHT = "#ffd400";
export const ALIGNS: { value: Align; label: string; icon: LucideIcon }[] = [
  { value: "left", label: "Alinear a la izquierda", icon: AlignLeft },
  { value: "center", label: "Centrar", icon: AlignCenter },
  { value: "right", label: "Alinear a la derecha", icon: AlignRight },
];
export const INK = "#000000";
/** Con qué se subraya y se tacha si no se elige color. */
export const MARK_INK = "#cc1a1a";
export const STROKE = 2;
