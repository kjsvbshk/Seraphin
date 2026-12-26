import { useId } from "react";
import { type PageSize } from "../../../ipc/types";
import { Button } from "../../../ui/Button";
import { inputCls } from "../../../ui/Field";
import { Check, ColorField } from "../fields";
import { withFont } from "../font";
import { LIMITS } from "../operation";
import { GeometryFields, NumberField } from "../parts";
import { useEditor, type EditorElement, type PlacedItem } from "../store";
import { PAPER } from "../signature";
import { INK, STROKE } from "../tools/catalog";
import { retyped } from "../text/InlineText";

export function ElementFields({ item, page, textRef }: { item: PlacedItem; page: PageSize; textRef: React.RefObject<HTMLTextAreaElement | null> }) {
  const textId = useId();
  const { element } = item;
  const set = (next: EditorElement) => useEditor.getState().update(item.id, next);

  return (
    <div className="flex flex-col gap-3">
      {element.type === "text" && (
        <>
          <div className="space-y-1.5">
            <label htmlFor={textId} className="block text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">
              Texto del elemento
            </label>
            <textarea
              id={textId}
              ref={textRef}
              rows={3}
              className={inputCls}
              value={element.text}
              onChange={(e) => set(retyped(element, e.target.value))}
            />
          </div>
          <NumberField
            label="Tamaño en puntos"
            value={element.size}
            min={1}
            max={LIMITS.fontSize}
            onChange={(size) => set(withFont(element, { size }))}
          />
          <ColorField label="Color" value={element.color} onChange={(color) => set({ ...element, color })} />
        </>
      )}
      {(element.type === "rect" || element.type === "ellipse") && (
        <>
          <div className="flex flex-wrap items-center gap-4">
            <Check
              label="Borde"
              checked={Boolean(element.stroke)}
              onChange={(on) => set({ ...element, stroke: on ? INK : null, width: on && !element.width ? STROKE : element.width })}
            />
            {element.stroke && <ColorField label="Color del borde" value={element.stroke} onChange={(stroke) => set({ ...element, stroke })} />}
            <Check label="Relleno" checked={Boolean(element.fill)} onChange={(on) => set({ ...element, fill: on ? PAPER : null })} />
            {element.fill && <ColorField label="Color del relleno" value={element.fill} onChange={(fill) => set({ ...element, fill })} />}
          </div>
          {element.stroke && (
            <NumberField label="Grosor" value={element.width} min={0.5} max={LIMITS.width} onChange={(width) => set({ ...element, width })} />
          )}
        </>
      )}
      {(element.type === "line" || element.type === "ink") && (
        <>
          <ColorField label="Color" value={element.color} onChange={(color) => set({ ...element, color })} />
          <NumberField label="Grosor" value={element.width} min={0.5} max={LIMITS.width} onChange={(width) => set({ ...element, width })} />
        </>
      )}
      {element.type === "line" && <Check label="Punta de flecha" checked={element.arrow} onChange={(arrow) => set({ ...element, arrow })} />}
      <GeometryFields
        columns={2}
        geometry={element}
        page={page}
        resizable={element.type !== "text"}
        anchorOnly={element.type === "text"}
        keepRatio={element.type === "image"}
        onChange={(geometry) => set({ ...element, ...geometry } as EditorElement)}
      />
      <div className="flex justify-end">
        <Button onClick={() => useEditor.getState().remove(item.id)}>Borrar elemento</Button>
      </div>
    </div>
  );
}
