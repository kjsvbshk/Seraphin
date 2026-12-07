/**
 * Redactar: el usuario marca zonas sobre las páginas y Rust las elimina de verdad. Las zonas son
 * elementos del almacén del editor (rectángulos), así que cambiar de PDF o salir sin aplicarlas
 * pide confirmación.
 */

import { useEffect, useState } from "react";
import type { Box2 } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Segmented } from "../../ui/Segmented";
import { buildDocSpec } from "../docops/operation";
import { DocActions, DocScreen, useDocTask } from "../docops/parts";
import type { PdfItem } from "../organize/store";
import { newBox } from "./placing";
import { type EditorItem } from "./PageEditor";
import { WorkspacePage, WorkspaceRibbon } from "../workspace/Workspace";
import { EditorGuard, GeometryFields, guardChange, Warning } from "./parts";
import { buildRedactOperation, MAX_AREAS, pagesSummary, redactAreas, redactProblem } from "./redact";
import { useEditor } from "./store";

/** Tamaño de la zona que se crea con un clic o con el teclado. */
const DEFAULT_SIZE: [number, number] = [200, 30];

type Mode = "safe" | "keep";

const MODES: { value: Mode; label: string }[] = [
  { value: "safe", label: "Copia segura" },
  { value: "keep", label: "Conservar el texto" },
];

const SIGNATURE = "Una firma digital deja de ser válida.";
const SHORT_WORDS = "Las palabras de menos de 4 letras no se buscan sueltas en otras partes: solo junto con el resto del texto de su zona.";
const QUALITY = "quedan a 200 ppp (menos si son muy grandes) y pueden comprimirse con JPEG: un escaneado nítido pierde algo de calidad.";

/** Lo que cada modo quita, conserva y no puede asegurar. */
const FACTS: Record<Mode, string[]> = {
  safe: [
    "Cada página de la copia es una imagen de lo que se ve, con las zonas en negro: lo que hay bajo ellas no está en la copia.",
    "Pierdes el texto seleccionable en todo el documento; puedes recuperarlo después con «PDF con OCR».",
    `Las páginas, que son imágenes, ${QUALITY}`,
    "Tampoco se conservan enlaces, marcadores, metadatos, adjuntos, capas, comentarios ni formularios.",
    "Lo que se repita en otras partes no se quita si no lo marcas. Te diremos en qué páginas se repite el texto de las zonas, cuando se pueda leer.",
    SHORT_WORDS,
    SIGNATURE,
  ],
  keep: [
    "Las páginas con zonas pasan a ser imagen. En las demás, Seraphin intenta conservar el texto y los enlaces.",
    "Una página sin zonas también pasa a imagen si comparte contenido con una tachada, repite texto tachado, tiene capas o no se puede copiar tal cual.",
    "Lo que se repita en otras partes y quede a la vista no se quita si no lo marcas.",
    SHORT_WORDS,
    `Las páginas que pasan a imagen ${QUALITY}`,
    "No es tan seguro como la copia segura: puede quedar algo de lo tachado que no se haya detectado (las fuentes, por ejemplo, conservan las formas de las letras). Revisa la copia antes de compartirla.",
    "La copia pierde marcadores, metadatos, adjuntos, capas, etiquetado y JavaScript; comentarios y formularios quedan como dibujo. Donde haya imagen puedes recuperar el texto con «PDF con OCR».",
    SIGNATURE,
  ],
};

const zone = (at: Box2) => ({ type: "rect" as const, at, stroke: null, fill: "#000000", width: 0 });

function RedactForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [page, setPage] = useState(1);
  const [drawing, setDrawing] = useState(true);
  // Con cada PDF se vuelve a la copia segura.
  const [mode, setMode] = useState<Mode>("safe");
  const items = useEditor((s) => s.items);
  const selectedId = useEditor((s) => s.selectedId);
  const revision = useEditor((s) => s.revision);
  const task = useDocTask(item, `${revision} ${mode}`);
  const state = task.job?.estado;

  useEffect(() => {
    if (state === "hecho") useEditor.getState().markApplied(useEditor.getState().revision);
  }, [state]);

  let empty: string | null = null;
  if (!item) empty = "Añade un PDF para ver sus páginas.";
  else if (item.status === "loading") empty = "Abriendo el PDF…";
  else if (item.status !== "ready" || !item.pages) empty = "Todavía no se pueden mostrar las páginas.";

  const areas = redactAreas(items);
  const shown: EditorItem[] = items.flatMap((i) =>
    i.element.type === "rect"
      ? [
          {
            id: i.id,
            page: i.page,
            geometry: { at: i.element.at },
            label: "Zona para tachar",
            keepRatio: false,
            // Translúcida para ver qué cubre; en la copia queda negra.
            render: () => <span className="block h-full w-full border-2 border-brand-wine-hi bg-app-bg/70" />,
          },
        ]
      : [],
  );
  const change = (id: string, at: Box2) => useEditor.getState().update(id, zone(at));
  const selected = items.find((i) => i.id === selectedId);
  const selectedSize = selected && item?.pages?.[selected.page - 1];

  return (
    <>
      <Card title="Zonas para tachar">
        {empty ? (
          <p role="status" className="text-sm text-app-muted">
            {empty}
          </p>
        ) : (
          <div className="flex flex-col gap-3">
            <p className="text-sm text-app-muted">
              Arrastra sobre la página para marcar cada zona; puedes marcar varias, en varias páginas. Con el teclado, pulsa Intro
              sobre la página y ajústala con las flechas.
            </p>
            <WorkspaceRibbon>
            <div role="group" aria-label="Qué hace el ratón" className="flex gap-2">
              <Button size="sm" aria-pressed={drawing} onClick={() => setDrawing(true)}>
                Dibujar zonas
              </Button>
              <Button size="sm" aria-pressed={!drawing} onClick={() => setDrawing(false)}>
                Mover zonas
              </Button>
            </div>
            </WorkspaceRibbon>
            <WorkspacePage
              docId={item?.docId}
              pages={item?.pages ?? []}
              page={page}
              onPage={setPage}
              items={shown}
              selectedId={selectedId}
              onSelect={useEditor.getState().select}
              tool={drawing ? "box" : "select"}
              onCreate={(geometry, how) => {
                const size = item?.pages?.[page - 1];
                if (!size || !("at" in geometry) || items.length >= MAX_AREAS) return undefined;
                return useEditor.getState().add(page, zone(newBox(geometry.at, how, DEFAULT_SIZE, size)));
              }}
              onChange={(id, geometry) => {
                if ("at" in geometry) change(id, geometry.at);
              }}
              onDelete={useEditor.getState().remove}
            />
            {selected?.element.type === "rect" && selectedSize && (
              <GeometryFields
                key={selected.id}
                geometry={{ at: selected.element.at }}
                page={selectedSize}
                resizable
                keepRatio={false}
                onChange={(geometry) => {
                  if ("at" in geometry) change(selected.id, geometry.at);
                }}
              />
            )}
            {areas.length > 0 && (
              <>
                <p role="status" className="text-sm">
                  {pagesSummary(areas)}
                </p>
                <ul aria-label="Zonas marcadas" className="flex flex-col gap-1">
                  {items.map((i, index) => (
                    <li key={i.id} className="flex items-center justify-between gap-2 text-sm">
                      <span>
                        Zona {index + 1} · página {i.page}
                      </span>
                      <span className="flex gap-2">
                        <Button
                          size="sm"
                          aria-label={`Ir a la zona ${index + 1} (página ${i.page})`}
                          onClick={() => {
                            setPage(i.page);
                            useEditor.getState().select(i.id);
                          }}
                        >
                          Ir
                        </Button>
                        <Button
                          size="sm"
                          aria-label={`Quitar la zona ${index + 1} (página ${i.page})`}
                          onClick={() => useEditor.getState().remove(i.id)}
                        >
                          Quitar
                        </Button>
                      </span>
                    </li>
                  ))}
                </ul>
              </>
            )}
          </div>
        )}
      </Card>
      <Card title="Qué copia quieres">
        <div className="flex flex-col gap-3">
          <Segmented label="Qué copia quieres" value={mode} onChange={setMode} options={MODES} />
          <ul aria-label="Qué hace este modo" className="list-disc space-y-1 pl-4 text-sm">
            {FACTS[mode].map((fact) => (
              <li key={fact}>{fact}</li>
            ))}
          </ul>
          <Warning>El nombre del archivo sale del original: si dice algo que quieres ocultar, cámbialo antes de compartirlo.</Warning>
        </div>
      </Card>
      <DocActions
        label="Redactar PDF"
        verb="Redactar"
        reason={task.fileReason ?? redactProblem(areas)}
        task={task}
        folder={folder}
        setFolder={setFolder}
        onRun={(titulo) => {
          if (!item) return;
          void task.submit(buildDocSpec(buildRedactOperation(areas, mode === "keep"), item, folder), titulo(item.path));
        }}
      />
    </>
  );
}

export function RedactScreen() {
  return (
    <DocScreen
      list="redact"
      title="Redactar"
      accent="PDF"
      intro="Marca lo que no deba salir y obtén una copia nueva con esas zonas tachadas. El original no se modifica."
      guard={guardChange}
    >
      {(props) => (
        <>
          <EditorGuard />
          <RedactForm {...props} />
        </>
      )}
    </DocScreen>
  );
}
