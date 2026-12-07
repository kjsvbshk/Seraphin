import { useEffect, useId, useState } from "react";
import { imageThumbnail } from "../../ipc/client";
import { pickFiles } from "../../ipc/native";
import type { DocOperation, PageSize, WatermarkInk, WatermarkLayout } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import { Segmented } from "../../ui/Segmented";
import { fileName, useNav } from "../home/nav";
import { parseRanges } from "../organize/ranges";
import type { PdfItem } from "../organize/store";
import { buildDocSpec } from "./operation";
import { IMAGE_EXTENSIONS, INKS, INK_COLOR, useWatermarkImage, wholeNumber } from "./options";
import { DocActions, DocScreen, Labelled, PagesField, Preview, useDocTask, usePageRanges } from "./parts";

/** Copias que dibuja la vista en mosaico: solo orientan. */
const TILES = Array.from({ length: 12 }, (_, i) => i);

async function chooseImage(): Promise<void> {
  try {
    const [path] = await pickFiles({ title: "Elegir imagen", filterName: "Imagen PNG o JPEG", extensions: IMAGE_EXTENSIONS, multiple: false });
    if (path) useWatermarkImage.getState().setImage(path);
  } catch {
    useNav.getState().setNotice("No se pudo abrir el selector de archivos.");
  }
}

/** Miniatura de la imagen elegida; `null` mientras carga o si no se puede. */
function useImagePreview(path: string | null): string | null {
  const [loaded, setLoaded] = useState<{ path: string; url: string } | null>(null);
  useEffect(() => {
    if (!path) return;
    let current = true;
    imageThumbnail(path, 480)
      .then((url) => {
        if (current) setLoaded({ path, url });
      })
      // Mensaje fijo: el error puede llevar la ruta del archivo.
      .catch(() => console.warn("Sin vista previa de la imagen de la marca de agua"));
    return () => {
      current = false;
    };
  }, [path]);
  return loaded && loaded.path === path ? loaded.url : null;
}

export function Range({ label, value, min, max, onChange }: { label: string; value: number; min: number; max: number; onChange: (v: number) => void }) {
  const id = useId();
  return (
    <Labelled label={label} htmlFor={id}>
      <span className="flex items-center gap-3">
        <input
          id={id}
          type="range"
          min={min}
          max={max}
          value={value}
          aria-valuetext={`${value} %`}
          onChange={(e) => onChange(Number(e.target.value))}
          className="h-1.5 flex-1 accent-brand-wine-hi"
        />
        <span className="w-12 shrink-0 text-right text-xs tabular-nums text-app-muted" aria-hidden="true">
          {value} %
        </span>
      </span>
    </Labelled>
  );
}

function WatermarkForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const { kind, image, setKind } = useWatermarkImage();
  const [text, setText] = useState("");
  const [sizeText, setSizeText] = useState("48");
  const [ink, setInk] = useState<WatermarkInk>("gray");
  const [width, setWidth] = useState(50);
  const [layout, setLayout] = useState<WatermarkLayout>("center");
  const [angle, setAngle] = useState<"45" | "0">("45");
  const [opacity, setOpacity] = useState(30);
  const ranges = usePageRanges(item);
  const thumbnail = useImagePreview(kind === "image" ? image : null);
  const size = wholeNumber(sizeText, 12, 200);

  const op: DocOperation = {
    op: "watermark",
    content: kind === "text" ? { kind, text, size_pt: size ?? 48, ink } : { kind, width_percent: width },
    layout,
    angle: angle === "45" ? 45 : 0,
    opacity,
    ...(ranges.written !== "" && { pages: ranges.written }),
  };
  const task = useDocTask(item, JSON.stringify([op, sizeText, kind === "image" ? image : null]));

  let reason = task.fileReason;
  if (!reason && kind === "text" && text.trim() === "") reason = "Escribe el texto de la marca.";
  else if (!reason && kind === "text" && size === null) reason = "Corrige el tamaño del texto.";
  else if (!reason && kind === "image" && !image) reason = "Elige una imagen.";
  else if (!reason && ranges.error) reason = "Corrige las páginas elegidas.";

  const chosen = ranges.written === "" ? null : parseRanges(ranges.written, ranges.total ?? 0);
  const first = chosen ? Math.min(...chosen) : 1;

  const mark = (scale: number, [pageWidth]: PageSize) => {
    if (kind === "text") {
      return (
        <span className="whitespace-nowrap" style={{ fontSize: (size ?? 48) * scale, color: INK_COLOR[ink] }}>
          {text}
        </span>
      );
    }
    return thumbnail ? <img src={thumbnail} alt="" style={{ width: (pageWidth * scale * width) / 100, maxWidth: "none" }} /> : null;
  };

  return (
    <>
      <Card title="Marca">
        <div className="flex flex-col gap-3">
          <Segmented
            label="Tipo de marca"
            value={kind}
            onChange={setKind}
            options={[
              { value: "text", label: "Texto" },
              { value: "image", label: "Imagen" },
            ]}
          />
          {kind === "text" ? (
            <>
              <Field label="Texto" maxLength={100} autoComplete="off" value={text} onChange={(e) => setText(e.target.value)} />
              <Field
                label="Tamaño en puntos (12 a 200)"
                inputMode="numeric"
                autoComplete="off"
                value={sizeText}
                onChange={(e) => setSizeText(e.target.value)}
                error={size === null ? "Escribe un número entero de 12 a 200." : undefined}
              />
              <Labelled label="Color">
                <Segmented label="Color" value={ink} onChange={setInk} options={INKS} />
              </Labelled>
            </>
          ) : (
            <>
              <div className="flex items-center justify-between gap-3">
                <span className="min-w-0 truncate text-sm" title={image ?? undefined}>
                  {image ? fileName(image) : <span className="text-app-muted">Suelta un PNG o JPEG en la ventana o elígelo.</span>}
                </span>
                <Button className="shrink-0" onClick={() => void chooseImage()}>
                  Elegir imagen
                </Button>
              </div>
              <Range label="Ancho de la imagen" value={width} min={10} max={100} onChange={setWidth} />
            </>
          )}
          <div className="grid grid-cols-2 gap-3">
          <Labelled label="Disposición">
            <Segmented
              label="Disposición"
              value={layout}
              onChange={setLayout}
              options={[
                { value: "center", label: "Centrada" },
                { value: "tile", label: "Mosaico" },
              ]}
            />
          </Labelled>
          <Labelled label="Inclinación">
            <Segmented
              label="Inclinación"
              value={angle}
              onChange={setAngle}
              options={[
                { value: "45", label: "45°" },
                { value: "0", label: "0°" },
              ]}
            />
          </Labelled>
          </div>
          <Range label="Opacidad" value={opacity} min={10} max={100} onChange={setOpacity} />
          <PagesField ranges={ranges} />
        </div>
      </Card>
      <Preview item={item} page={first}>
        {(scale, pageSize) => (
          // Girado en sentido contrario al reloj, como en el PDF.
          <div
            className={`absolute inset-0 ${layout === "tile" ? "flex flex-wrap content-around justify-around gap-6" : "flex items-center justify-center"}`}
            style={{ opacity: opacity / 100, transform: angle === "45" ? "rotate(-45deg)" : undefined }}
          >
            {layout === "tile" ? TILES.map((i) => <span key={i}>{mark(scale, pageSize)}</span>) : mark(scale, pageSize)}
          </div>
        )}
      </Preview>
      <DocActions
        label="Añadir marca de agua"
        verb="Marca de agua"
        reason={reason}
        task={task}
        folder={folder}
        setFolder={setFolder}
        onRun={(titulo) => {
          if (item) {
            const extra = kind === "image" ? (image ?? undefined) : undefined;
            void task.submit(buildDocSpec(op, item, folder, extra), titulo(item.path));
          }
        }}
      />
    </>
  );
}

export function WatermarkScreen() {
  // Al salir de la pantalla, la imagen y el tipo de marca no se arrastran a la siguiente visita.
  useEffect(() => () => useWatermarkImage.getState().reset(), []);
  return (
    <DocScreen list="watermark" title="Marca de" accent="agua" intro="Pon un texto o una imagen sobre las páginas de una copia del PDF. El original no se modifica.">
      {(props) => <WatermarkForm {...props} />}
    </DocScreen>
  );
}
