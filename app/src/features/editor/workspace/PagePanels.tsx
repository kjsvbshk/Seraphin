/**
 * Lo que se aplica a todas las páginas desde el editor (marca de agua y números): su panel de
 * opciones y cómo se ve sobre la página antes de guardar. Orientativo: quien lo pinta es Rust.
 */

import { useId } from "react";
import type { PageSize } from "../../../ipc/types";
import { Button } from "../../../ui/Button";
import { Field, inputCls } from "../../../ui/Field";
import { Segmented } from "../../../ui/Segmented";
import { placement } from "../../docops/NumbersScreen";
import { INK_COLOR, INKS, MARGINS, POSITIONS } from "../../docops/options";
import { Labelled } from "../../docops/parts";
import { Range } from "../../docops/WatermarkScreen";
import { NumberField } from "../parts";
import type { NumberSettings, PlacedMark, PlacedTextEdit, WatermarkSettings } from "../store";
import { TextEditVisual } from "./TextBlocks";

export const DEFAULT_WATERMARK: WatermarkSettings = { text: "", size: 48, ink: "gray", layout: "center", angle: 45, opacity: 30 };
export const DEFAULT_NUMBERS: NumberSettings = { position: "bottom_center", margin: "medium", format: "number", start: 1 };
const MAX_START = 999_999_999;
const TILES = Array.from({ length: 12 }, (_, i) => i);

export function WatermarkPanel({
  value,
  onChange,
  onRemove,
}: {
  value: WatermarkSettings;
  /** `typing`: es parte de lo que se está escribiendo (un solo paso de deshacer). */
  onChange: (next: WatermarkSettings, typing?: boolean) => void;
  onRemove: () => void;
}) {
  const set = (patch: Partial<WatermarkSettings>) => onChange({ ...value, ...patch });
  return (
    <div className="flex flex-col gap-3">
      <Field
        label="Texto de la marca"
        maxLength={100}
        autoComplete="off"
        value={value.text}
        onChange={(e) => onChange({ ...value, text: e.target.value }, true)}
      />
      <NumberField label="Tamaño de la marca (12 a 200)" value={value.size} min={12} max={200} onChange={(size) => set({ size: Math.round(size) })} />
      <Labelled label="Color de la marca">
        <Segmented label="Color de la marca" value={value.ink} onChange={(ink) => set({ ink })} options={INKS} />
      </Labelled>
      <Labelled label="Disposición">
        <Segmented
          label="Disposición"
          value={value.layout}
          onChange={(layout) => set({ layout })}
          options={[
            { value: "center", label: "Centrada" },
            { value: "tile", label: "Mosaico" },
          ]}
        />
      </Labelled>
      <Labelled label="Inclinación">
        <Segmented
          label="Inclinación"
          value={value.angle === 45 ? "45" : "0"}
          onChange={(angle) => set({ angle: angle === "45" ? 45 : 0 })}
          options={[
            { value: "45", label: "45°" },
            { value: "0", label: "0°" },
          ]}
        />
      </Labelled>
      <Range label="Opacidad" value={value.opacity} min={10} max={100} onChange={(opacity) => set({ opacity })} />
      <p className="text-xs text-app-muted">Va en todas las páginas de la copia, encima de lo demás.</p>
      <div className="flex justify-end">
        <Button onClick={onRemove}>Quitar marca de agua</Button>
      </div>
    </div>
  );
}

export function NumbersPanel({ value, onChange, onRemove }: { value: NumberSettings; onChange: (next: NumberSettings) => void; onRemove: () => void }) {
  const positionId = useId();
  const set = (patch: Partial<NumberSettings>) => onChange({ ...value, ...patch });
  return (
    <div className="flex flex-col gap-3">
      <Labelled label="Posición del número" htmlFor={positionId}>
        <select id={positionId} className={inputCls} value={value.position} onChange={(e) => set({ position: e.target.value as NumberSettings["position"] })}>
          {POSITIONS.map((p) => (
            <option key={p.value} value={p.value}>
              {p.label}
            </option>
          ))}
        </select>
      </Labelled>
      <Labelled label="Margen">
        <Segmented label="Margen" value={value.margin} onChange={(margin) => set({ margin })} options={MARGINS} />
      </Labelled>
      <Labelled label="Formato">
        <Segmented
          label="Formato"
          value={value.format}
          onChange={(format) => set({ format })}
          options={[
            { value: "number", label: "3" },
            { value: "of_total", label: "3 de 12" },
          ]}
        />
      </Labelled>
      <NumberField label="Primer número" value={value.start} min={0} max={MAX_START} onChange={(start) => set({ start: Math.round(start) })} />
      <p className="text-xs text-app-muted">Se numeran todas las páginas de la copia, en su orden nuevo.</p>
      <div className="flex justify-end">
        <Button onClick={onRemove}>Quitar números</Button>
      </div>
    </div>
  );
}

/** La marca y el número de la página `page` (desde 1) de `total`, sobre ella y a escala. */
export function PageOverlay({
  watermark,
  numbers,
  marks,
  textEdits = [],
  page,
  total,
  scale,
  size,
}: {
  /** Los marcados de esta página. */
  marks: PlacedMark[];
  /** Los párrafos reescritos de esta página. */
  textEdits?: PlacedTextEdit[];
  watermark: WatermarkSettings | null;
  numbers: NumberSettings | null;
  page: number;
  total: number;
  scale: number;
  size: PageSize;
}) {
  const n = (numbers?.start ?? 1) + page - 1;
  return (
    <>
      {textEdits.map((edit) => (
        <TextEditVisual key={edit.id} edit={edit} scale={scale} />
      ))}
      {marks.map((placed) => (
        <MarkVisual key={placed.id} placed={placed} scale={scale} />
      ))}
      {watermark && watermark.text.trim() !== "" && (
        // Girado en sentido contrario al reloj, como en el PDF.
        <div
          data-watermark=""
          className={`absolute inset-0 ${watermark.layout === "tile" ? "flex flex-wrap content-around justify-around gap-6" : "flex items-center justify-center"}`}
          style={{ opacity: watermark.opacity / 100, transform: watermark.angle === 45 ? "rotate(-45deg)" : undefined }}
        >
          {(watermark.layout === "tile" ? TILES : [0]).map((i) => (
            <span key={i} className="whitespace-nowrap" style={{ fontSize: watermark.size * scale, color: INK_COLOR[watermark.ink] }}>
              {watermark.text}
            </span>
          ))}
        </div>
      )}
      {numbers && (
        <span data-page-number="" style={placement(numbers.position, numbers.margin, scale, size)}>
          {numbers.format === "of_total" ? `${n} de ${numbers.start + total - 1}` : String(n)}
        </span>
      )}
    </>
  );
}

/** Cómo se verá un marcado de texto, aproximadamente. */
function MarkVisual({ placed, scale }: { placed: PlacedMark; scale: number }) {
  const { mark } = placed;
  if (!("rects" in mark)) return null;
  return (
    <span data-mark={mark.type}>
      {mark.rects.map((r, i) => {
        const thick = Math.max(1, r.h * 0.08 * scale);
        const [left, top, width, height] = [r.x * scale, r.y * scale, r.w * scale, r.h * scale];
        if (mark.type === "redact") {
          // Tapa, y al pasar el cursor deja ver lo que hay debajo: todavía no se ha eliminado.
          return (
            <span
              key={i}
              title="Marca de redacción sin aplicar"
              className="pointer-events-auto absolute block opacity-95 transition-opacity hover:opacity-25"
              style={{ left, top, width, height, background: "#000000" }}
            />
          );
        }
        if (mark.type === "squiggly") {
          const step = Math.max(2, thick * 2);
          const points: string[] = [];
          for (let x = 0, up = true; x <= width; x += step, up = !up) points.push(`${x},${up ? 0 : step}`);
          return (
            <svg key={i} className="absolute overflow-visible" style={{ left, top: top + height - step, width, height: step }}>
              <polyline points={points.join(" ")} fill="none" stroke={mark.color} strokeWidth={thick} />
            </svg>
          );
        }
        const line = mark.type === "underline" ? height - thick : mark.type === "strikeout" ? (height - thick) / 2 : 0;
        return (
          <span
            key={i}
            className="absolute block"
            style={{
              left,
              top: top + line,
              width,
              height: mark.type === "highlight" ? height : thick,
              background: mark.color,
              opacity: mark.type === "highlight" ? 0.45 : 1,
              mixBlendMode: "multiply",
            }}
          />
        );
      })}
    </span>
  );
}
