import { useId, useState, type CSSProperties } from "react";
import type { DocOperation, NumberFormat, NumberMargin, NumberPosition, PageSize } from "../../ipc/types";
import { Card } from "../../ui/Card";
import { Field, inputCls } from "../../ui/Field";
import { Segmented } from "../../ui/Segmented";
import { parseRanges } from "../organize/ranges";
import type { PdfItem } from "../organize/store";
import { buildDocSpec } from "./operation";
import { INK_COLOR, MARGINS, MARGIN_PT, NUMBER_SIZE_PT, POSITIONS, wholeNumber } from "./options";
import { DocActions, DocScreen, Labelled, PagesField, Preview, useDocTask, usePageRanges } from "./parts";

const MAX_START = 999_999_999;

/** Dónde queda el número sobre la vista, a escala. */
export function placement(position: NumberPosition, margin: NumberMargin, scale: number, [width]: PageSize): CSSProperties {
  const gap = MARGIN_PT[margin] * scale;
  const [vertical, horizontal] = position.split("_");
  return {
    position: "absolute",
    whiteSpace: "nowrap",
    fontSize: NUMBER_SIZE_PT * scale,
    color: INK_COLOR.black,
    [vertical]: gap,
    ...(horizontal === "center"
      ? { left: (width * scale) / 2, transform: "translateX(-50%)" }
      : { [horizontal]: gap }),
  };
}

function NumbersForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [position, setPosition] = useState<NumberPosition>("bottom_center");
  const [margin, setMargin] = useState<NumberMargin>("medium");
  const [format, setFormat] = useState<NumberFormat>("number");
  const [startText, setStartText] = useState("1");
  const ranges = usePageRanges(item);
  const positionId = useId();
  const start = wholeNumber(startText, 0, MAX_START);
  const op: DocOperation = {
    op: "page_numbers",
    position,
    margin,
    format,
    start: start ?? 1,
    ...(ranges.written !== "" && { pages: ranges.written }),
  };
  const task = useDocTask(item, JSON.stringify([op, startText]));

  let reason = task.fileReason;
  if (!reason && start === null) reason = "Escribe el primer número.";
  else if (!reason && ranges.error) reason = "Corrige las páginas elegidas.";

  // Las páginas numeradas, en orden y una sola vez (como en Rust).
  const total = ranges.total ?? 0;
  const chosen = ranges.written === "" ? null : parseRanges(ranges.written, total);
  const pages = chosen ? [...new Set(chosen)].sort((a, b) => a - b) : null;
  const first = pages?.[0] ?? 1;
  const count = pages?.length ?? total;
  const label = format === "of_total" ? `${start ?? 1} de ${(start ?? 1) + count - 1}` : String(start ?? 1);

  return (
    <>
      <Card title="Numeración">
        <div className="flex flex-col gap-3">
          <Labelled label="Posición" htmlFor={positionId}>
            <select id={positionId} className={inputCls} value={position} onChange={(e) => setPosition(e.target.value as NumberPosition)}>
              {POSITIONS.map((p) => (
                <option key={p.value} value={p.value}>
                  {p.label}
                </option>
              ))}
            </select>
          </Labelled>
          <Labelled label="Margen">
            <Segmented label="Margen" value={margin} onChange={setMargin} options={MARGINS} />
          </Labelled>
          <Labelled label="Formato">
            <Segmented
              label="Formato"
              value={format}
              onChange={setFormat}
              options={[
                { value: "number", label: "3" },
                { value: "of_total", label: "3 de 12" },
              ]}
            />
          </Labelled>
          <Field
            label="Primer número"
            inputMode="numeric"
            autoComplete="off"
            value={startText}
            onChange={(e) => setStartText(e.target.value)}
            error={start === null && startText !== "" ? "Escribe un número entero, sin signo." : undefined}
          />
          <PagesField ranges={ranges} />
        </div>
      </Card>
      <Preview item={item} page={first}>
        {(scale, size) => <span style={placement(position, margin, scale, size)}>{label}</span>}
      </Preview>
      <DocActions
        label="Numerar páginas"
        verb="Numerar"
        reason={reason}
        task={task}
        folder={folder}
        setFolder={setFolder}
        onRun={(titulo) => {
          if (item) void task.submit(buildDocSpec(op, item, folder), titulo(item.path));
        }}
      />
    </>
  );
}

export function NumbersScreen() {
  return (
    <DocScreen list="page-numbers" title="Numerar" accent="páginas" intro="Escribe el número en cada página de una copia del PDF. El original no se modifica.">
      {(props) => <NumbersForm {...props} />}
    </DocScreen>
  );
}
