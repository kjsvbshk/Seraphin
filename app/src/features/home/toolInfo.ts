/** Cómo se presenta cada herramienta: su icono y una línea que dice qué hace. */

import {
  Archive,
  BadgeCheck,
  ClipboardList,
  Combine,
  Crop,
  Eye,
  EyeOff,
  FileImage,
  FileOutput,
  FilePen,
  FileSpreadsheet,
  FileText,
  FileType,
  FileX,
  Globe,
  Hash,
  Highlighter,
  Image,
  Images,
  Layers,
  LayoutGrid,
  Lock,
  LockOpen,
  Minimize2,
  Presentation,
  RotateCw,
  ScanText,
  Signature,
  Split,
  Stamp,
  Table,
  Wrench,
  type LucideIcon,
} from "lucide-react";

export interface ToolInfo {
  icono: LucideIcon;
  descripcion: string;
}

const INFO: Record<string, ToolInfo> = {
  "images-to-pdf": { icono: Images, descripcion: "Junta fotos e imágenes en un PDF." },
  "doc-to-pdf": { icono: FileText, descripcion: "Word, texto o EPUB, guardados como PDF." },
  "sheet-to-pdf": { icono: FileSpreadsheet, descripcion: "Excel u hojas de cálculo, como PDF." },
  "slides-to-pdf": { icono: Presentation, descripcion: "PowerPoint o diapositivas, como PDF." },
  "web-to-pdf": { icono: Globe, descripcion: "Una página HTML guardada, como PDF." },
  "pdf-to-word": { icono: FileType, descripcion: "Un Word editable a partir del PDF." },
  "pdf-to-excel": { icono: Table, descripcion: "Las tablas del PDF, en una hoja de Excel." },
  "pdf-to-pptx": { icono: Presentation, descripcion: "Cada página, una diapositiva." },
  "pdf-to-jpg": { icono: FileImage, descripcion: "Cada página, una imagen JPG." },
  "pdf-to-png": { icono: Image, descripcion: "Cada página, una imagen PNG." },
  "pdf-to-pdfa": { icono: Archive, descripcion: "Una copia para archivar a largo plazo." },
  "pdf-ocr": { icono: ScanText, descripcion: "Reconoce el texto de un PDF escaneado." },
  merge: { icono: Combine, descripcion: "Une varios PDF en uno, en el orden que elijas." },
  split: { icono: Split, descripcion: "Parte un PDF en varios archivos." },
  "extract-pages": { icono: FileOutput, descripcion: "Saca las páginas que elijas a un PDF nuevo." },
  "delete-pages": { icono: FileX, descripcion: "Quita las páginas que sobran." },
  rotate: { icono: RotateCw, descripcion: "Gira las páginas que estén de lado." },
  organize: { icono: LayoutGrid, descripcion: "Reordena las páginas arrastrándolas." },
  edit: { icono: FilePen, descripcion: "Texto, imágenes, formas, páginas y más, en una copia." },
  annotate: { icono: Highlighter, descripcion: "Resalta, subraya y deja notas." },
  "view-pdf": { icono: Eye, descripcion: "Abre un PDF para leerlo y elegir qué hacer." },
  forms: { icono: ClipboardList, descripcion: "Escribe en los campos de un formulario." },
  crop: { icono: Crop, descripcion: "Recorta los márgenes de las páginas." },
  redact: { icono: EyeOff, descripcion: "Elimina datos de la copia al aplicar la redacción. Una figura solo los tapa." },
  watermark: { icono: Stamp, descripcion: "Un texto o una imagen sobre cada página." },
  "page-numbers": { icono: Hash, descripcion: "Escribe el número en todas las páginas." },
  sign: { icono: Signature, descripcion: "Dibuja, escribe o fotografía tu firma y colócala." },
  "digital-sign": { icono: BadgeCheck, descripcion: "Firma digital con tu certificado." },
  protect: { icono: Lock, descripcion: "Una copia cifrada que pide contraseña." },
  unlock: { icono: LockOpen, descripcion: "Una copia sin contraseña ni restricciones." },
  flatten: { icono: Layers, descripcion: "Fija formularios y anotaciones en la página." },
  compress: { icono: Minimize2, descripcion: "Una copia que pesa menos." },
};

const FALLBACK: ToolInfo = { icono: Wrench, descripcion: "Herramienta de Seraphin PDF." };

export const toolInfo = (id: string): ToolInfo => INFO[id] ?? FALLBACK;

/** Sin acentos ni mayúsculas, para buscar. */
export const plain = (text: string) =>
  text
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase();

/** Expresiones de uso cotidiano. Las coincidencias se buscan también sin acentos. */
const INTENTIONS: Partial<Record<string, string[]>> = {
  merge: ["juntar documentos", "juntar pdf", "combinar archivos"],
  compress: ["reducir peso", "reducir tamaño", "hacer más pequeño", "enviar por correo"],
  "delete-pages": ["quitar hojas", "eliminar páginas"],
  split: ["separar hojas", "separar páginas"],
  "images-to-pdf": ["foto a documento", "fotos a pdf", "convertir foto"],
  "pdf-to-word": ["hacer editable", "pasar a word"],
  "pdf-ocr": ["hacer editable", "escanear texto", "reconocer texto"],
  redact: ["tapar datos", "ocultar información", "borrar datos personales"],
  protect: ["poner contraseña", "poner clave"],
};

/** ¿Coincide la herramienta con lo buscado (en su nombre, su categoría o lo que hace)? */
export function matchesTool(tool: { id: string; nombre: string; categoria: string }, query: string): boolean {
  const q = plain(query.trim());
  if (!q) return true;
  return plain(`${tool.nombre} ${tool.categoria} ${toolInfo(tool.id).descripcion}`).includes(q)
    || (INTENTIONS[tool.id]?.some((phrase) => plain(phrase).includes(q)) ?? false);
}
