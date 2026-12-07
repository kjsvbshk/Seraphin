import { useState } from "react";
import type { Box2 } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { buildDocSpec } from "../docops/operation";
import { DocActions, DocScreen, PagesField, useDocTask, usePageRanges } from "../docops/parts";
import type { PdfItem } from "../organize/store";
import { buildCropOperation, cropBox, cropProblem } from "./crop";
import { type EditorItem } from "./PageEditor";
import { WorkspacePage } from "../workspace/Workspace";
import { GeometryFields, Warning } from "./parts";

const AREA_ID = "crop-area";

function CropForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [page, setPage] = useState(1);
  const [area, setArea] = useState<Box2 | null>(null);
  /** La página sobre la que se dibujó la zona. */
  const [reference, setReference] = useState(1);
  const [selected, setSelected] = useState(false);
  const ranges = usePageRanges(item);
  const task = useDocTask(item, JSON.stringify([area, reference, ranges.written]));

  let empty: string | null = null;
  if (!item) empty = "Añade un PDF para ver sus páginas.";
  else if (item.status === "loading") empty = "Abriendo el PDF…";
  else if (item.status !== "ready" || !item.pages) empty = "Todavía no se pueden mostrar las páginas.";

  const items: EditorItem[] =
    area && reference <= (item?.pages?.length ?? 0)
      ? [
          {
            id: AREA_ID,
            page: reference,
            geometry: { at: area },
            label: "Zona que se queda",
            keepRatio: false,
            render: () => (
              // Lo de fuera se oscurece: la sombra se sale del recuadro y la página la recorta.
              <span className="block h-full w-full border-2 border-brand-wine-hi shadow-[0_0_0_9999px] shadow-app-bg/70" />
            ),
          },
        ]
      : [];

  const clear = () => {
    setArea(null);
    setSelected(false);
  };
  const reason = task.fileReason ?? cropProblem(area) ?? ranges.error;
  const pageSize = item?.pages?.[reference - 1];

  return (
    <>
      <Card title="Zona que se queda">
        {empty ? (
          <p role="status" className="text-sm text-app-muted">
            {empty}
          </p>
        ) : (
          <div className="flex flex-col gap-3">
            <p className="text-sm text-app-muted">
              {area
                ? `Zona elegida en la página ${reference}. Muévela con las flechas, cambia su tamaño con Ctrl + flechas o escribe sus medidas.`
                : "Arrastra sobre la página para elegir lo que se queda. Con el teclado, pulsa Intro sobre la página."}
            </p>
            <WorkspacePage
              docId={item?.docId}
              pages={item?.pages ?? []}
              page={page}
              onPage={setPage}
              items={items}
              selectedId={selected ? AREA_ID : null}
              onSelect={(id) => setSelected(id === AREA_ID)}
              tool={area ? "select" : "box"}
              onCreate={(geometry, how) => {
                const size = item?.pages?.[page - 1];
                if (!size || !("at" in geometry)) return undefined;
                setArea(cropBox(geometry.at, how, size));
                setReference(page);
                setSelected(true);
                return AREA_ID;
              }}
              onChange={(_, geometry) => {
                if ("at" in geometry) setArea(geometry.at);
              }}
              onDelete={clear}
            />
            {area && pageSize && (
              <GeometryFields
                key={reference}
                geometry={{ at: area }}
                page={pageSize}
                resizable
                keepRatio={false}
                onChange={(geometry) => {
                  if ("at" in geometry) setArea(geometry.at);
                }}
              />
            )}
            {area && (
              <div className="flex justify-end">
                <Button onClick={clear}>Elegir otra zona</Button>
              </div>
            )}
          </div>
        )}
        <div className="mt-3">
          <Warning>
            Recortar oculta lo que queda fuera de la zona, pero no lo borra: sigue dentro del archivo y otro programa podría
            mostrarlo. Para eliminar contenido de verdad, usa Redactar.
          </Warning>
        </div>
      </Card>
      <Card title="Páginas">
        <div className="flex flex-col gap-2">
          <PagesField ranges={ranges} />
          <p className="text-xs text-app-muted">
            En cada página elegida se conserva la misma parte, en proporción a su tamaño: si las páginas miden distinto, la zona se
            adapta a cada una.
          </p>
        </div>
      </Card>
      <DocActions
        label="Recortar PDF"
        verb="Recortar"
        reason={reason}
        task={task}
        folder={folder}
        setFolder={setFolder}
        onRun={(titulo) => {
          if (!item || !area) return;
          void task.submit(buildDocSpec(buildCropOperation(area, reference, ranges.written), item, folder), titulo(item.path));
        }}
      />
    </>
  );
}

export function CropScreen() {
  return (
    <DocScreen
      list="crop"
      title="Recortar"
      accent="PDF"
      intro="Elige la parte de la página que quieres conservar y obtén una copia con ese tamaño. El original no se modifica."
    >
      {(props) => <CropForm {...props} />}
    </DocScreen>
  );
}
