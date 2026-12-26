import { type PlacedItem } from "../store";
import { type PageBlocksState } from "../workspace/TextBlocks";

export const UNAVAILABLE = "Esta herramienta no está disponible en este equipo.";
export const WARNING =
  "Lo nuevo queda debajo de las anotaciones y los campos de formulario que ya tenga la página. Tapar no borra lo que hay debajo: sigue en el archivo; para eliminarlo de verdad está Redactar.";


export function elementName({ element }: PlacedItem): string {
  switch (element.type) {
    case "text":
      return `Texto «${element.text.slice(0, 30)}»`;
    case "image":
      return `Imagen ${element.stamp.name}`;
    case "rect":
      return "Rectángulo";
    case "ellipse":
      return "Elipse";
    case "line":
      return element.arrow ? "Flecha" : "Línea";
    case "ink":
      return "Dibujo";
  }
}

/** Qué decir con «Editar texto» cogido, según lo que se sepa de los párrafos de la página. */
export function editTextHelp(state: PageBlocksState | "blank" | undefined, mixed: boolean): string {
  const other = "Para cambiar lo que se ve ahí usa «Tapar y reescribir».";
  if (state === "blank") return "Esta página está en blanco: no tiene texto que editar.";
  if (!state || state.status === "loading") return "Buscando los párrafos de la página…";
  if (state.status === "error") return `No se pudo leer el texto de esta página. ${other}`;
  if (state.found.rotated) return `El texto de esta página va girado y no se puede editar en su sitio. ${other}`;
  if (state.found.blocks.length === 0) return `Esta página no tiene texto que se pueda editar (puede ser un escaneado). ${other}`;
  if (mixed)
    return "Uno de los párrafos editados de esta página mezcla negritas, tamaños o colores: en la copia saldrá entero con una sola letra. El resto de la página no se recoloca.";
  return "Haz clic en un párrafo para reescribirlo. El texto antiguo se elimina de la copia y el nuevo se escribe con una letra estándar parecida; el resto de la página no se recoloca.";
}

export const unsavedText = (count: number, pagesChanged: boolean, marked: boolean, numbered: boolean, rewritten = 0, compression: "normal" | "strong" | null = null) => {
  const parts = [
    rewritten > 0 ? `${rewritten} ${rewritten === 1 ? "párrafo editado" : "párrafos editados"}` : "",
    count > 0 ? `${count} ${count === 1 ? "elemento" : "elementos"}` : "",
    pagesChanged ? "páginas cambiadas" : "",
    marked ? "marca de agua" : "",
    numbered ? "números de página" : "",
    compression ? (compression === "strong" ? "compresión fuerte" : "compresión normal") : "",
  ].filter(Boolean);
  return `${parts.join(", ")} sin guardar`;
};
