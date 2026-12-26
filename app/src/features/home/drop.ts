import { useSession } from "../session/store";
import { create } from "zustand";
import { useCapabilities } from "../capabilities/store";
import { useToPdf } from "../convert/store";
import { isWatermarkImage, useWatermarkImage } from "../docops/options";
import { chooseStamp, useEditor } from "../editor/store";
import { useImages } from "../images/store";
import { addPdfs, addToList } from "../organize/parts";
import { acceptsMany, useOrganize } from "../organize/store";
import { showInViewer } from "../viewer/openFiles";
import { pathKey, useViewer } from "../viewer/store";
import { isEditorScreen, isPdfListScreen, useNav } from "./nav";
import { routeDrop, type DropAction } from "./route";

type Destination = "viewer" | "images-to-pdf" | "to-pdf";

export function destination(action: DropAction): Destination | null {
  if (action.kind === "unsupported") return null;
  if (action.kind === "open-pdf") return "viewer";
  return action.toolId;
}

/** Solo memoria y solo hasta resolver la elección. Mantiene el orden de entrada. */
export const useMixedDrop = create<{ paths: string[]; actions: DropAction[] }>(() => ({ paths: [], actions: [] }));

export function resolveMixedDrop(first: Destination | null): void {
  const { actions } = useMixedDrop.getState();
  useMixedDrop.setState({ paths: [], actions: [] });
  if (!first || !actions.some((action) => destination(action) === first)) return;
  // Un solo cambio de pantalla. Si el usuario conserva un borrador, no alterar ninguna lista.
  useNav.getState().go(first, () => {
    for (const action of actions) {
      switch (destination(action)) {
        case "viewer":
          for (const path of action.paths) void useViewer.getState().openPath(path);
          break;
        case "images-to-pdf":
          useImages.getState().add(action.paths);
          break;
        case "to-pdf":
          useToPdf.getState().add(action.paths);
          break;
      }
    }
    useNav.getState().setNotice("Cada grupo está en su herramienta. Puedes cambiar de herramienta desde Inicio.");
  });
}

/** Aplica el resultado de soltar archivos sobre la ventana, estés en la pantalla que estés. */
export function handleDrop(paths: string[]): void {
  const nav = useNav.getState();
  const { cursor, waiting } = useSession.getState();
  if (waiting) return;
  const pending = useMixedDrop.getState().paths;
  if (pending.length) {
    const combined = [...pending, ...paths];
    useMixedDrop.setState({ paths: combined, actions: routeDrop(combined, useCapabilities.getState().caps) });
    return;
  }
  // Los avisos se ponen al final: cambiar de pantalla cierra el que hubiera.
  const notices: string[] = [];
  let image: string | undefined;
  let rest = paths;
  // En «Marca de agua», una imagen soltada es la de la marca; en Editar y Firmar (también con
  // certificado), la que se coloca.
  if (nav.screen === "watermark" || nav.screen === "edit" || nav.screen === "sign" || nav.screen === "digital-sign") {
    const images = paths.filter(isWatermarkImage);
    if (images.length) {
      image = images[0];
      if (images.length > 1) notices.push("Solo se usa una imagen; se tomó la primera.");
      rest = paths.filter((p) => !isWatermarkImage(p));
    }
  }
  const actions = routeDrop(rest, useCapabilities.getState().caps);
  if (cursor && rest.length && (!(nav.screen === "merge" || nav.screen === "organize") ||
      actions.some((action) => action.kind !== "open-pdf"))) {
    nav.setNotice("Usa Unir u Organizar para añadir otros PDF a esta sesión.");
    return;
  }
  // En una pantalla que trabaja con PDF, los PDF son para ella: el resto espera en su herramienta.
  const here = isPdfListScreen(nav.screen) || ["pdf-to-images", "ocr-pdf", "from-pdf"].includes(nav.screen);
  const aside = here && actions.some((action) => action.kind === "open-pdf");
  // Una imagen de sello o marca no cuenta como otra herramienta de destino.
  if (!aside && actions.filter((action) => destination(action) !== null).length > 1) {
    useMixedDrop.setState({ paths, actions: routeDrop(paths, useCapabilities.getState().caps) });
    return;
  }
  for (const action of actions) {
    switch (action.kind) {
      case "open-pdf":
        if (isEditorScreen(nav.screen) || nav.screen === "forms" || nav.screen === "digital-sign") {
          // Cambiar de PDF pierde lo colocado o escrito: antes se confirma. El mismo PDF no cambia nada.
          const list = nav.screen;
          const [path] = action.paths;
          const current = useOrganize.getState().lists[list][0];
          if (!current || pathKey(current.path) !== pathKey(path)) {
            useEditor.getState().guard(() => addPdfs(list, [path]));
          }
          if (action.paths.length > 1) notices.push("Solo se trabaja con un PDF a la vez; se usó el primero.");
        } else if (isPdfListScreen(nav.screen)) {
          const repeated = addToList(nav.screen, action.paths);
          if (repeated) notices.push(repeated);
          if (!acceptsMany(nav.screen) && action.paths.length > 1) {
            notices.push("Solo se trabaja con un PDF a la vez; se usó el primero.");
          }
        } else if (nav.screen === "pdf-to-images") {
          nav.setPdfForImages(action.paths[0]);
          if (action.paths.length > 1) notices.push("Solo se convierte un PDF a la vez; se usó el primero.");
        } else if (nav.screen === "ocr-pdf") {
          nav.setPdfForOcr(action.paths[0]);
          if (action.paths.length > 1) notices.push("Solo se convierte un PDF a la vez; se usó el primero.");
        } else if (nav.screen === "from-pdf") {
          nav.setPdfForOffice(action.paths[0]);
          if (action.paths.length > 1) notices.push("Solo se convierte un PDF a la vez; se usó el primero.");
        } else {
          showInViewer(action.paths);
        }
        break;
      case "tool":
        if (aside) {
          if (action.toolId === "to-pdf") {
            useToPdf.getState().add(action.paths);
            notices.push("Los documentos que no son PDF te esperan en «Convertir a PDF».");
          } else {
            useImages.getState().add(action.paths);
            notices.push("Las imágenes te esperan en «Imágenes a PDF».");
          }
        } else if (action.toolId === "to-pdf") {
          nav.go("to-pdf", () => useToPdf.getState().add(action.paths));
        } else {
          nav.go("images-to-pdf", () => useImages.getState().add(action.paths));
        }
        break;
      case "unsupported":
        notices.push(
          action.paths.length === 1
            ? "Ese tipo de archivo todavía no se puede abrir."
            : `${action.paths.length} archivos no se pueden abrir: ese tipo de archivo todavía no está disponible.`,
        );
        break;
    }
  }
  // Después de añadir el PDF: cambiar de PDF olvida la imagen anterior.
  if (image) {
    if (nav.screen === "watermark") useWatermarkImage.getState().setImage(image);
    else void chooseStamp(image);
  }
  if (notices.length) nav.setNotice(notices.join(" "));
}
