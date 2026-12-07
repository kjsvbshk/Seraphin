import { Card } from "../../ui/Card";
import type { PdfItem } from "../organize/store";
import { buildDocSpec } from "./operation";
import { DocActions, DocScreen, useDocTask } from "./parts";
import { PanelNotes } from "../workspace/Workspace";

/** PDF/A no admite cifrado: se dice antes de lanzar nada. */
export const PDFA_ENCRYPTED = "Este PDF está protegido con contraseña y PDF/A no lo admite: quítasela antes con Desbloquear.";

function PdfAForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const task = useDocTask(item, "pdf_a");
  const reason = task.fileReason ?? (item?.password !== undefined ? PDFA_ENCRYPTED : null);
  return (
    <>
      <Card title="Qué hace">
        <div className="flex flex-col gap-2 text-sm text-app-muted">
          <p>
            Guarda una copia en PDF/A-2b, el formato pensado para archivar: lleva dentro sus fuentes y un perfil de color, así
            se verá igual dentro de muchos años y en cualquier equipo. Antes de guardarla se comprueba que cumple la norma.
          </p>
          <p>
            Para cumplirla se quita lo que PDF/A no admite (JavaScript, acciones automáticas, multimedia, adjuntos que no son
            PDF/A) y los metadatos se rehacen desde el título, el autor y las fechas. Al terminar te decimos qué cambió.
            Si después cambias la copia con otra herramienta, deja de ser PDF/A (te lo avisamos).
          </p>
        </div>
      </Card>
      <PanelNotes>
      <Card title="Cuándo no se puede">
        <div className="flex flex-col gap-2 text-sm text-app-muted">
          <p>
            Si el documento no se puede llevar a PDF/A con seguridad, no se guarda nada y te decimos por qué. Pasa, por ejemplo,
            con PDF hechos con LaTeX (sus fuentes Type 1 o CFF no se pueden comprobar aquí), con fuentes que no están en este
            equipo o no permiten incrustarse, con colores CMYK sin perfil de impresión o con imágenes JPEG 2000.
          </p>
          <p>
            Tampoco se convierten PDF protegidos con contraseña ni PDF ya firmados (la firma dejaría de valer). Si quieres
            firmarlo, conviértelo primero y firma después la copia PDF/A.
          </p>
        </div>
      </Card>
      </PanelNotes>
      <DocActions
        label="Convertir a PDF/A"
        verb="PDF/A"
        reason={reason}
        task={task}
        folder={folder}
        setFolder={setFolder}
        onRun={(titulo) => {
          if (item) void task.submit(buildDocSpec({ op: "pdf_a" }, { path: item.path }, folder), titulo(item.path));
        }}
      />
    </>
  );
}

export function PdfAScreen() {
  return (
    <DocScreen list="pdf-to-pdfa" title="PDF a" accent="PDF/A" intro="Guarda una copia para archivar a largo plazo. El original no se modifica.">
      {(props) => <PdfAForm {...props} />}
    </DocScreen>
  );
}
