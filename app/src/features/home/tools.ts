/** Catálogo de herramientas (spec §6). En esta fase solo algunas están disponibles. */

import type { Capabilities, Format } from "../../ipc/types";
import { canConvert, engineReady } from "../capabilities/store";

export type { Format };

export const CATEGORIAS = ["Convertir", "Organizar", "Editar", "Firmar y seguridad", "Comprimir"] as const;
export type Categoria = (typeof CATEGORIAS)[number];

export interface ToolDef {
  id: string;
  nombre: string;
  categoria: Categoria;
  /** Formatos de entrada que la herramienta sabe presentar; los que se aceptan de verdad salen de las capacidades. */
  acepta: Format[];
  /** La pantalla de la herramienta existe en esta versión. */
  disponible: boolean;
  /** Formato de salida, si es una conversión (se comprueba contra las capacidades de Rust). */
  destino?: Format;
  /** Motor que tiene que estar listo (el par de conversión se emite aunque falte). */
  motor?: "tesseract" | "qpdf";
  /** Función del sistema que además tiene que estar lista (la firma con certificado aún no existe en todos los SO). */
  requiere?: "digital_sign";
}

const IMG: Format[] = ["jpg", "png", "gif", "bmp", "tiff", "webp", "heic"];
const PDF: Format[] = ["pdf"];

function t(
  id: string,
  nombre: string,
  categoria: Categoria,
  acepta: Format[],
  disponible = false,
  destino?: Format,
): ToolDef {
  return { id, nombre, categoria, acepta, disponible, destino };
}

/** Herramienta disponible que ejecuta el qpdf incluido. */
function conQpdf(id: string, nombre: string, categoria: Categoria = "Organizar"): ToolDef {
  return { ...t(id, nombre, categoria, PDF, true), motor: "qpdf" };
}

/** Entradas que la herramienta acepta ahora: las suyas que algún motor convierte a su destino. */
export function acceptedFormats(tool: ToolDef, caps: Capabilities | null): Format[] {
  const to = tool.destino;
  return to ? tool.acepta.filter((f) => canConvert(caps, f, to)) : tool.acepta;
}

/** ¿Se puede usar? Existe su pantalla y, si convierte, algún motor soporta alguna de sus entradas. */
export function toolAvailable(tool: ToolDef, caps: Capabilities | null): boolean {
  if (tool.motor && caps && !engineReady(caps.engines, tool.motor)) return false;
  if (tool.requiere && caps && !engineReady(caps.engines, tool.requiere)) return false;
  return tool.disponible && (!tool.destino || acceptedFormats(tool, caps).length > 0);
}

export const TOOLS: ToolDef[] = [
  // Convertir
  t("images-to-pdf", "Imágenes a PDF", "Convertir", IMG, true, "pdf"),
  t("doc-to-pdf", "Documento a PDF", "Convertir", ["doc", "docx", "odt", "rtf", "txt", "hwp", "epub", "pages", "zip"], true, "pdf"),
  t("sheet-to-pdf", "Hoja de cálculo a PDF", "Convertir", ["xls", "xlsx", "ods", "csv", "tsv"], true, "pdf"),
  t("slides-to-pdf", "Presentación a PDF", "Convertir", ["ppt", "pptx", "odp"], true, "pdf"),
  t("web-to-pdf", "Web a PDF", "Convertir", ["html"], true, "pdf"),
  t("pdf-to-word", "PDF a Word", "Convertir", PDF, true, "docx"),
  t("pdf-to-excel", "PDF a Excel", "Convertir", PDF, true, "xlsx"),
  t("pdf-to-pptx", "PDF a PowerPoint", "Convertir", PDF, true, "pptx"),
  t("pdf-to-jpg", "PDF a JPG", "Convertir", PDF, true, "jpg"),
  t("pdf-to-png", "PDF a PNG", "Convertir", PDF, true, "png"),
  conQpdf("pdf-to-pdfa", "PDF a PDF/A", "Convertir"),
  { ...t("pdf-ocr", "PDF con OCR", "Convertir", PDF, true, "pdf"), motor: "tesseract" },
  // Organizar
  conQpdf("merge", "Unir PDF"),
  conQpdf("split", "Dividir PDF"),
  conQpdf("extract-pages", "Extraer páginas"),
  conQpdf("delete-pages", "Borrar páginas"),
  conQpdf("rotate", "Rotar"),
  conQpdf("organize", "Organizar"),
  // Editar
  conQpdf("edit", "Editar PDF", "Editar"),
  conQpdf("annotate", "Anotar", "Editar"),
  t("view-pdf", "Ver PDF", "Editar", PDF, true),
  conQpdf("forms", "Rellenar formularios", "Editar"),
  conQpdf("crop", "Recortar", "Editar"),
  conQpdf("redact", "Redactar", "Editar"),
  conQpdf("watermark", "Marca de agua", "Editar"),
  conQpdf("page-numbers", "Numerar páginas", "Editar"),
  // Firmar y seguridad
  conQpdf("sign", "Firmar", "Firmar y seguridad"),
  { ...conQpdf("digital-sign", "Firmar con certificado", "Firmar y seguridad"), requiere: "digital_sign" },
  conQpdf("protect", "Proteger con contraseña", "Firmar y seguridad"),
  conQpdf("unlock", "Desbloquear", "Firmar y seguridad"),
  conQpdf("flatten", "Aplanar", "Firmar y seguridad"),
  // Comprimir
  conQpdf("compress", "Comprimir PDF", "Comprimir"),
];
