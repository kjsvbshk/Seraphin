import { useEffect, useState } from "react";
import { pickCertificate } from "../../ipc/native";
import type { Box2, DocOperation, SignatureBox } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import { Segmented } from "../../ui/Segmented";
import { buildDocSpec } from "../docops/operation";
import { DocActions, DocScreen, useDocTask } from "../docops/parts";
import { fileName, useNav } from "../home/nav";
import type { PdfItem } from "../organize/store";
import { ImagePicker } from "./fields";
import { type EditorItem } from "./PageEditor";
import { PanelNotes, WorkspacePage } from "../workspace/Workspace";
import { EditorGuard, GeometryFields, guardChange, Warning } from "./parts";
import { newBox } from "./placing";
import { useEditor } from "./store";

export type Look = "box" | "image" | "invisible";

/** Los topes de `sp_docops` (Rust vuelve a comprobarlos). */
export const SIGN_LIMITS = { text: 300, minW: 24, minH: 12 };
/** Tamaño de un recuadro nuevo, en puntos. */
const NEW_BOX: [number, number] = [180, 54];
/** Borde del recuadro sin imagen: contenido del documento, no de la interfaz. */
const BORDER = "#722f38";
const BOX_ID = "digital-signature";

export const ENCRYPTED = "Este PDF está protegido con contraseña y no se puede firmar así: quítasela antes con Desbloquear.";
const UNSAVED = "preparado para la firma";

/** La operación `digital_sign`. Puro. `password` es la del certificado: viaja solo aquí. */
export function buildDigitalSign(
  look: Look,
  placed: { page: number; at: Box2 } | null,
  reason: string,
  location: string,
  password: string,
): Extract<DocOperation, { op: "digital_sign" }> {
  let field: { page: number; element: SignatureBox } | null = null;
  if (look !== "invisible" && placed) {
    const element: SignatureBox =
      look === "image"
        ? { type: "image", at: placed.at, source: 0 }
        : { type: "rect", at: placed.at, stroke: BORDER, fill: null, width: 1 };
    field = { page: placed.page, element };
  }
  return {
    op: "digital_sign",
    field,
    reason: reason.trim() || null,
    location: location.trim() || null,
    pfx_password: password,
  };
}

/** Por qué no se puede firmar todavía, o `null`. */
export function signProblem(o: {
  encrypted: boolean;
  certificate: string | null;
  look: Look;
  placed: { at: Box2 } | null;
  image: string | undefined;
}): string | null {
  if (o.encrypted) return ENCRYPTED;
  if (!o.certificate) return "Elige tu certificado (.pfx o .p12).";
  if (o.look === "invisible") return null;
  if (!o.placed) return "Coloca el recuadro de la firma sobre la página, o elige la firma invisible.";
  if (o.placed.at.w < SIGN_LIMITS.minW || o.placed.at.h < SIGN_LIMITS.minH) {
    return `El recuadro tiene que medir al menos ${SIGN_LIMITS.minW} × ${SIGN_LIMITS.minH} puntos.`;
  }
  if (o.look === "image" && !o.image) return "Elige la imagen de la firma (PNG o JPEG).";
  return null;
}

async function chooseCertificate(set: (path: string) => void): Promise<void> {
  try {
    const path = await pickCertificate();
    if (path) set(path);
  } catch {
    useNav.getState().setNotice("No se pudo abrir el selector de archivos.");
  }
}

/** Lo que se ve dentro del recuadro mientras se coloca (el nombre real sale del certificado). */
function BoxPreview({ image, scale }: { image: string | undefined; scale: number }) {
  return (
    <span
      className="flex h-full w-full items-center gap-1 overflow-hidden border border-brand-wine-hi bg-app-card/80 px-1 leading-tight text-app-text"
      style={{ fontSize: Math.max(6, 9 * scale) }}
    >
      {image && <img src={image} alt="" className="h-full max-w-[45%] object-contain" draggable={false} />}
      <span className="min-w-0">
        Firmado digitalmente por
        <br />
        (nombre del certificado)
        <br />
        Fecha y hora
      </span>
    </span>
  );
}

function DigitalSignForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [page, setPage] = useState(1);
  const [look, setLook] = useState<Look>("box");
  const [placed, setPlaced] = useState<{ page: number; at: Box2 } | null>(null);
  const [selected, setSelected] = useState(false);
  const [certificate, setCertificate] = useState<string | null>(null);
  const [password, setPassword] = useState("");
  const [show, setShow] = useState(false);
  const [reason, setReason] = useState("");
  const [location, setLocation] = useState("");
  const stamp = useEditor((s) => s.stamp);
  const image = look === "image" ? stamp?.path : undefined;

  // Sin contraseña: el resultado visible es el de lo que se ve.
  const version = JSON.stringify([look, placed, reason, location, certificate, image]);
  const task = useDocTask(item, version);
  const [applied, setApplied] = useState<string | null>(null);
  const state = task.job?.estado;
  if (state === "hecho" && applied !== version) setApplied(version);

  // Salir, cambiar o quitar el PDF con algo preparado pide confirmación.
  const prepared = placed !== null || reason !== "" || location !== "" || certificate !== null || password !== "";
  const dirty = prepared && applied !== version;
  useEffect(() => {
    useEditor.getState().setUnsaved(dirty, UNSAVED);
  }, [dirty]);

  const encrypted = item?.password !== undefined;
  const reasonText = task.fileReason ?? signProblem({ encrypted, certificate, look, placed, image });

  let empty: string | null = null;
  if (!item) empty = "Añade un PDF para ver sus páginas.";
  else if (item.status === "loading") empty = "Abriendo el PDF…";
  else if (item.status !== "ready" || !item.pages) empty = "Todavía no se pueden mostrar las páginas.";

  const items: EditorItem[] =
    look !== "invisible" && placed && placed.page <= (item?.pages?.length ?? 0)
      ? [
          {
            id: BOX_ID,
            page: placed.page,
            geometry: { at: placed.at },
            label: "Recuadro de la firma",
            keepRatio: false,
            render: (scale) => <BoxPreview image={image ? stamp?.previewUrl : undefined} scale={scale} />,
          },
        ]
      : [];
  const clear = () => {
    setPlaced(null);
    setSelected(false);
  };
  const pageSize = placed ? item?.pages?.[placed.page - 1] : undefined;

  return (
    <>
      <PanelNotes>
      <Card title="Qué es esta firma">
        <div className="flex flex-col gap-2 text-sm text-app-muted">
          <p>
            Una firma digital con tu certificado: quien abra el PDF puede comprobar que lo firmaste tú y que no ha cambiado
            desde entonces. Se añade al final del archivo, así que el contenido y las firmas que ya tuviera no se tocan.
          </p>
          <Warning>
            Sin internet, la firma no lleva sello de tiempo ni se comprueba si el certificado está revocado: la fecha es la de
            este equipo. Si tu certificado no es de una autoridad de confianza (por ejemplo, uno creado por ti), el lector puede
            mostrar la firma como «identidad no verificada»: la firma es correcta, pero el lector no sabe de quién es. No se
            firman PDF protegidos con contraseña ni PDF certificados. Algunos PDF guardados con Word usan un índice que ciertos
            validadores estrictos rechazan; si es el caso, te lo avisamos al terminar. Firma lo último: cualquier cambio
            posterior con otra herramienta invalida la firma.
          </Warning>
        </div>
      </Card>
      </PanelNotes>
      <Card title="Tu certificado">
        <div className="flex flex-col gap-3">
          <div className="flex items-center justify-between gap-3">
            <span className="min-w-0 truncate text-sm" title={certificate ?? undefined}>
              {certificate ? fileName(certificate) : <span className="text-app-muted">Ningún certificado elegido.</span>}
            </span>
            <Button className="shrink-0" onClick={() => void chooseCertificate(setCertificate)}>
              Elegir certificado
            </Button>
          </div>
          <Field
            label="Contraseña del certificado"
            type={show ? "text" : "password"}
            autoComplete="off"
            spellCheck={false}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            error={password === "" ? task.passwordFailure : undefined}
          />
          <label className="flex items-center gap-2 text-xs text-app-muted">
            <input type="checkbox" className="h-3.5 w-3.5 accent-brand-wine-hi" checked={show} onChange={(e) => setShow(e.target.checked)} />
            Mostrar la contraseña
          </label>
          <p className="text-xs text-app-muted">
            El certificado no se instala en el equipo ni se copia. La contraseña solo se usa para esta firma: se borra al enviarla.
            Si tu certificado no tiene contraseña, déjala vacía. El nombre del firmante sale del certificado y lo verás al
            terminar.
          </p>
        </div>
      </Card>
      <Card title="Cómo se ve">
        <div className="flex flex-col gap-3">
          <Segmented
            label="Cómo se ve la firma"
            value={look}
            onChange={setLook}
            options={[
              { value: "box", label: "Recuadro" },
              { value: "image", label: "Recuadro con imagen" },
              { value: "invisible", label: "Invisible" },
            ]}
          />
          {look === "image" && <ImagePicker stamp={stamp} />}
          {look === "invisible" ? (
            <p className="text-sm text-app-muted">
              La firma no se ve en ninguna página: el lector la muestra en su panel de firmas.
            </p>
          ) : empty ? (
            <p role="status" className="text-sm text-app-muted">
              {empty}
            </p>
          ) : (
            <>
              <p className="text-sm text-app-muted">
                {placed
                  ? `Recuadro en la página ${placed.page}. Muévelo con las flechas, cambia su tamaño con Ctrl + flechas o escribe sus medidas. Dentro irán tu nombre y la fecha.`
                  : "Haz clic o arrastra sobre la página para colocar el recuadro. Con el teclado, pulsa Intro sobre la página."}
              </p>
              <WorkspacePage
                docId={item?.docId}
                pages={item?.pages ?? []}
                page={page}
                onPage={setPage}
                items={items}
                selectedId={selected ? BOX_ID : null}
                onSelect={(id) => setSelected(id === BOX_ID)}
                tool={placed ? "select" : "box"}
                onCreate={(geometry, how) => {
                  const size = item?.pages?.[page - 1];
                  if (!size || !("at" in geometry)) return undefined;
                  setPlaced({ page, at: newBox(geometry.at, how, NEW_BOX, size) });
                  setSelected(true);
                  return BOX_ID;
                }}
                onChange={(_, geometry) => {
                  if ("at" in geometry) setPlaced((p) => (p ? { ...p, at: geometry.at } : p));
                }}
                onDelete={clear}
              />
              {placed && pageSize && (
                <GeometryFields
                  key={placed.page}
                  geometry={{ at: placed.at }}
                  page={pageSize}
                  resizable
                  keepRatio={false}
                  onChange={(geometry) => {
                    if ("at" in geometry) setPlaced((p) => (p ? { ...p, at: geometry.at } : p));
                  }}
                />
              )}
              {placed && (
                <div className="flex justify-end">
                  <Button onClick={clear}>Quitar el recuadro</Button>
                </div>
              )}
            </>
          )}
        </div>
      </Card>
      <Card title="Motivo y lugar (opcional)">
        <div className="flex flex-col gap-3">
          <div className="grid grid-cols-2 gap-2">
            <Field label="Motivo" maxLength={SIGN_LIMITS.text} autoComplete="off" value={reason} onChange={(e) => setReason(e.target.value)} />
            <Field label="Lugar" maxLength={SIGN_LIMITS.text} autoComplete="off" value={location} onChange={(e) => setLocation(e.target.value)} />
          </div>
          <p className="text-xs text-app-muted">Se guardan dentro de la firma (los lectores los muestran en sus detalles); no se dibujan en el recuadro.</p>
        </div>
      </Card>
      <DocActions
        label="Firmar con certificado"
        verb="Firma digital"
        reason={reasonText}
        task={task}
        folder={folder}
        setFolder={setFolder}
        passwordInField
        onRun={(titulo) => {
          if (!item || !certificate) return;
          const op = buildDigitalSign(look, placed, reason, location, password);
          const inputs = image ? [certificate, image] : [certificate];
          void task.submit(buildDocSpec(op, { path: item.path }, folder, inputs), titulo(item.path));
          // La contraseña no se conserva una vez enviada.
          setPassword("");
        }}
      />
    </>
  );
}

export function DigitalSignScreen() {
  return (
    <>
      <EditorGuard />
      <DocScreen
        list="digital-sign"
        title="Firmar con"
        accent="certificado"
        intro="Firma una copia del PDF con tu certificado digital (.pfx o .p12). El original no se modifica."
        guard={guardChange}
      >
        {(props) => <DigitalSignForm {...props} />}
      </DocScreen>
    </>
  );
}
