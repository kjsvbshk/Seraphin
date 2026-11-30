import { useId, useRef, useState } from "react";
import type { PageSize } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { inputCls } from "../../ui/Field";
import { FOCUS_RING } from "../../ui/focus";
import { useNav } from "../home/nav";
import { DocScreen } from "../docops/parts";
import type { PdfItem } from "../organize/store";
import { Check, ColorField, ImagePicker } from "./fields";
import type { Geometry } from "./geometry";
import { LIMITS } from "./operation";
import type { Creation, DrawTool } from "./PageEditor";
import { EditorActions, EditorCard, EditorGuard, GeometryFields, guardChange, NumberField, Warning } from "./parts";
import { imageBox, newBox, newLine } from "./placing";
import { useEditor, type EditorElement, type PlacedItem } from "./store";
import { PAPER } from "./signature";
import { textBox } from "./visuals";

type Tool = "select" | "text" | "image" | "rect" | "ellipse" | "line" | "arrow" | "ink" | "cover";

const TOOLS: { value: Tool; label: string; draw: DrawTool }[] = [
  { value: "select", label: "Seleccionar", draw: "select" },
  { value: "text", label: "Texto", draw: "box" },
  { value: "image", label: "Imagen", draw: "box" },
  { value: "rect", label: "Rectángulo", draw: "box" },
  { value: "ellipse", label: "Elipse", draw: "box" },
  { value: "line", label: "Línea", draw: "line" },
  { value: "arrow", label: "Flecha", draw: "line" },
  { value: "ink", label: "Dibujo", draw: "ink" },
  { value: "cover", label: "Tapar y reescribir", draw: "box" },
];

const INK = "#000000";
const TEXT_SIZE = 14;
const STROKE = 2;

function elementName({ element }: PlacedItem): string {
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

const text = (x: number, y: number, size: number): EditorElement => ({
  type: "text",
  at: textBox(x, y, "Texto", size),
  text: "Texto",
  size,
  color: INK,
});

/** Añade lo que la herramienta crea con esa geometría; devuelve el id del elemento elegido. */
function addElement(tool: Tool, page: number, size: PageSize, geometry: Geometry, how: Creation): string | undefined {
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
      const box = textBox(at.x, at.y, "Texto", TEXT_SIZE);
      const corner = how.centered ? newBox(at, how, [box.w, box.h], size) : at;
      return add(page, text(corner.x, corner.y, TEXT_SIZE));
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
    case "cover": {
      const box = newBox(at, how, [150, 20], size);
      add(page, { type: "rect", at: box, stroke: null, fill: PAPER, width: 0 });
      return add(page, text(box.x, box.y, Math.min(LIMITS.fontSize, Math.max(1, Math.round(box.h * 0.8)))));
    }
    default:
      return undefined;
  }
}

function ElementFields({ item, page, textRef }: { item: PlacedItem; page: PageSize; textRef: React.RefObject<HTMLTextAreaElement | null> }) {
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
              onChange={(e) =>
                set({ ...element, text: e.target.value, at: textBox(element.at.x, element.at.y, e.target.value, element.size) })
              }
            />
          </div>
          <NumberField
            label="Tamaño en puntos"
            value={element.size}
            min={1}
            max={LIMITS.fontSize}
            onChange={(size) => set({ ...element, size, at: textBox(element.at.x, element.at.y, element.text, size) })}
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

function EditForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [page, setPage] = useState(1);
  const [tool, setTool] = useState<Tool>("select");
  const stamp = useEditor((s) => s.stamp);
  const items = useEditor((s) => s.items);
  const selected = useEditor((s) => s.items.find((i) => i.id === s.selectedId));
  const textRef = useRef<HTMLTextAreaElement>(null);

  // Elegir (o soltar) una imagen deja la herramienta lista para colocarla.
  const [seen, setSeen] = useState(stamp);
  if (seen !== stamp) {
    setSeen(stamp);
    if (stamp) setTool("image");
  }

  const size: PageSize = item?.pages?.[page - 1] ?? [1, 1];

  return (
    <>
      <Card title="Herramientas">
        <div className="flex flex-col gap-3">
          <div role="group" aria-label="Herramientas" className="flex flex-wrap gap-1 rounded-lg border border-app-line bg-app-card p-1">
            {TOOLS.map((t) => (
              <button
                key={t.value}
                type="button"
                aria-pressed={tool === t.value}
                onClick={() => setTool(t.value)}
                className={`rounded-md px-3 py-1.5 text-xs font-medium transition-colors ${FOCUS_RING} ${
                  tool === t.value ? "bg-brand-wine text-brand-onwine" : "text-app-muted hover:text-app-text"
                }`}
              >
                {t.label}
              </button>
            ))}
          </div>
          {tool === "image" && <ImagePicker stamp={stamp} />}
          <Warning>
            Lo nuevo queda debajo de las anotaciones y los campos de formulario que ya tenga la página. Tapar no borra lo que hay
            debajo: sigue en el archivo; para eliminarlo de verdad está Redactar.
          </Warning>
        </div>
      </Card>
      <EditorCard
        item={item}
        name={elementName}
        page={page}
        onPage={setPage}
        tool={TOOLS.find((t) => t.value === tool)?.draw ?? "select"}
        onCreate={(geometry, how) => {
          const id = addElement(tool, page, size, geometry, how);
          // Dibujar a mano alzada suele ser de varios trazos.
          if (id && tool !== "ink") setTool("select");
          return id;
        }}
        onActivate={() => textRef.current?.focus()}
      />
      <Card title="Elemento">
        {selected && item?.pages ? (
          <ElementFields key={selected.id} item={selected} page={item.pages[selected.page - 1]} textRef={textRef} />
        ) : (
          <p className="text-sm text-app-muted">
            {items.length === 0
              ? "Elige una herramienta y haz clic o arrastra sobre la página."
              : `Elementos colocados: ${items.length}. Elige uno sobre la página para cambiarlo.`}
          </p>
        )}
      </Card>
      <EditorActions
        op="edit"
        label="Aplicar cambios"
        verb="Editar"
        nothing="Coloca algún elemento sobre la página."
        item={item}
        folder={folder}
        setFolder={setFolder}
      />
    </>
  );
}

export function EditScreen() {
  return (
    <>
      <EditorGuard />
      <DocScreen
        list="edit"
        title="Editar"
        accent="PDF"
        intro="Añade texto, imágenes, formas y dibujos sobre las páginas de una copia del PDF. El original no se modifica."
        guard={guardChange}
      >
        {(props) => <EditForm {...props} />}
      </DocScreen>
    </>
  );
}
