import { type PageSize } from "../../../ipc/types";
import { useNav } from "../../home/nav";
import { textWith, type Font } from "../font";
import { type Geometry } from "../geometry";
import { LIMITS } from "../operation";
import { type Creation } from "../PageEditor";
import { imageBox, newBox, newLine } from "../placing";
import { useEditor } from "../store";
import { PAPER } from "../signature";
import { textBox } from "../visuals";
import { type Tool, INK, STROKE } from "../tools/catalog";

/** Añade lo que la herramienta crea con esa geometría; devuelve el id del elemento elegido. */
export function addElement(tool: Tool, page: number, size: PageSize, geometry: Geometry, how: Creation, font: Font): string | undefined {
  const { add, stamp } = useEditor.getState();
  if ("points" in geometry) {
    return add(page, { type: "ink", points: geometry.points, color: INK, width: STROKE });
  }
  if ("from" in geometry) {
    const line = newLine(geometry, how, size);
    return add(page, { type: "line", ...line, color: INK, width: STROKE, arrow: tool === "arrow" });
  }
  const { at } = geometry;
  switch (tool) {
    case "text": {
      const box = textBox(at.x, at.y, "Texto", font.size, font.family);
      const corner = how.centered ? newBox(at, how, [box.w, box.h], size) : at;
      return add(page, textWith(corner.x, corner.y, "Texto", font));
    }
    case "image":
      if (!stamp) {
        useNav.getState().setNotice("Elige primero una imagen.");
        return undefined;
      }
      return add(page, { type: "image", at: imageBox(at, how, stamp, 200, size), stamp });
    case "rect":
    case "ellipse":
      return add(page, { type: tool, at: newBox(at, how, [150, 60], size), stroke: INK, fill: null, width: STROKE });
    case "blackout":
      return add(page, { type: "rect", at: newBox(at, how, [150, 20], size), stroke: null, fill: INK, width: 0 });
    case "cover": {
      const box = newBox(at, how, [150, 20], size);
      add(page, { type: "rect", at: box, stroke: null, fill: PAPER, width: 0 });
      return add(page, textWith(box.x, box.y, "Texto", { ...font, size: Math.min(LIMITS.fontSize, Math.max(1, Math.round(box.h * 0.8))) }));
    }
    default:
      return undefined;
  }
}
