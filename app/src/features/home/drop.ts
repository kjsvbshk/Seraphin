import { useCapabilities } from "../capabilities/store";
import { useToPdf } from "../convert/store";
import { isWatermarkImage, useWatermarkImage } from "../docops/options";
import { chooseStamp, useEditor } from "../editor/store";
import { useImages } from "../images/store";
import { addPdfs, addToList } from "../organize/parts";
import { acceptsMany, useOrganize } from "../organize/store";
import { pathKey, useViewer } from "../viewer/store";
import { isEditorScreen, isPdfListScreen, useNav } from "./nav";
import { routeDrop } from "./route";

/** Aplica el resultado de soltar archivos sobre la ventana, estés en la pantalla que estés. */
export function handleDrop(paths: string[]): void {
  const nav = useNav.getState();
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
  for (const action of routeDrop(rest, useCapabilities.getState().caps)) {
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
          nav.go("viewer", () => {
            for (const p of action.paths) void useViewer.getState().openPath(p);
          });
        }
        break;
      case "tool":
        if (action.toolId === "to-pdf") {
          useToPdf.getState().add(action.paths);
          nav.go("to-pdf");
        } else {
          useImages.getState().add(action.paths);
          nav.go("images-to-pdf");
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
