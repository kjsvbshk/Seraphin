import { type EditorItem } from "../PageEditor";
import { type PlacedItem } from "../store";
import { ElementVisual } from "../visuals";
import { elementName } from "../tools/labels";
import { InlineText } from "../text/InlineText";

interface Editing {
  id: string;
  onText: (text: string) => void;
  onEnd: (refocus: boolean) => void;
}

export const toEditorItem = (item: PlacedItem, editing?: Editing): EditorItem => {
  const { element } = item;
  return {
    editing:
      editing && element.type === "text"
        ? (scale) => <InlineText element={element} scale={scale} onText={editing.onText} onEnd={editing.onEnd} />
        : undefined,
    id: item.id,
    page: item.page,
    geometry: element,
    label: elementName(item),
    locked: item.locked,
    keepRatio: element.type === "image",
    resizable: element.type !== "text",
    anchorOnly: element.type === "text",
    render: (scale) => <ElementVisual element={element} scale={scale} />,
  };
};
