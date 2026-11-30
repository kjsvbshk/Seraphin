import { useEffect, useId, useState, type ReactNode } from "react";
import { listFormFields } from "../../ipc/client";
import type { FormField } from "../../ipc/types";
import { Card } from "../../ui/Card";
import { Field, inputCls } from "../../ui/Field";
import { FOCUS_RING } from "../../ui/focus";
import { Switch } from "../../ui/Switch";
import { buildDocSpec } from "../docops/operation";
import { DocActions, DocScreen, useDocTask } from "../docops/parts";
import { errorText } from "../ocr/store";
import type { PdfItem } from "../organize/store";
import { buildFormOperation, byPage, changedValues, fieldProblem, formReason, has, type Edits } from "./forms";
import { EditorGuard, guardChange, Warning } from "./parts";
import { useEditor } from "./store";

type Loaded = { status: "loading" } | { status: "error"; message: string } | { status: "ready"; fields: FormField[] };

/** Los campos del PDF, con lo que tienen. Se vuelven a leer si cambia el archivo. */
function useFields(item: PdfItem | undefined): Loaded {
  const path = item?.status === "ready" ? item.path : undefined;
  const password = item?.password;
  const [loaded, setLoaded] = useState<Loaded>({ status: "loading" });
  useEffect(() => {
    if (!path) return;
    let stale = false;
    listFormFields(path, password).then(
      (fields) => {
        if (!stale) setLoaded({ status: "ready", fields });
      },
      (e: unknown) => {
        if (!stale) setLoaded({ status: "error", message: errorText(e, "No se pudieron leer los campos.") });
      },
    );
    return () => {
      stale = true;
    };
  }, [path, password]);
  return loaded;
}

const LABEL_CLS = "block text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted";
const CHECK_CLS = `h-4 w-4 shrink-0 accent-brand-wine ${FOCUS_RING}`;

function Check({ label, type = "checkbox", ...rest }: { label: string; type?: "checkbox" | "radio"; name?: string; checked: boolean; disabled: boolean; onChange: () => void }) {
  return (
    <label className="flex items-center gap-2 text-sm">
      <input type={type} className={CHECK_CLS} {...rest} />
      <span className="min-w-0 break-words">{label}</span>
    </label>
  );
}

function Group({ legend, note, children }: { legend: string; note?: string; children: ReactNode }) {
  return (
    <fieldset className="space-y-1.5">
      <legend className={`${LABEL_CLS} mb-1.5`}>{legend}</legend>
      {children}
      {note && <p className="text-xs text-app-muted">{note}</p>}
    </fieldset>
  );
}

function Control({ field, value, onChange }: { field: FormField; value: string[]; onChange: (value: string[]) => void }) {
  const id = useId();
  /** Lo tecleado en una lista editable: mientras se escribe no se sustituye por nada. */
  const [draft, setDraft] = useState<string | null>(null);
  const { kind, read_only: off } = field;
  const label = off ? `${field.label} (solo lectura)` : field.label;
  const one = value[0] ?? "";
  const set = (next: string) => onChange(next === "" ? [] : [next]);
  const problem = off ? undefined : fieldProblem(field, value);

  if (kind.type === "checkbox") {
    return <Check label={label} checked={value.length > 0} disabled={off} onChange={() => onChange(value.length ? [] : ["on"])} />;
  }
  if (kind.type === "radio") {
    return (
      <Group legend={label}>
        {["", ...kind.options].map((option, i) => (
          <Check
            key={i}
            type="radio"
            name={id}
            label={i === 0 ? "Sin marcar" : option}
            checked={i === 0 ? value.length === 0 : value.length > 0 && one === option}
            disabled={off}
            onChange={() => onChange(i === 0 ? [] : [option])}
          />
        ))}
      </Group>
    );
  }
  if (kind.type === "text") {
    if (!kind.multiline) {
      return <Field label={label} value={one} readOnly={off} autoComplete="off" error={problem} onChange={(e) => set(e.target.value)} />;
    }
    return (
      <div className="space-y-1.5">
        <label htmlFor={id} className={LABEL_CLS}>
          {label}
        </label>
        <textarea
          id={id}
          rows={4}
          value={one}
          readOnly={off}
          aria-invalid={problem ? true : undefined}
          aria-describedby={problem ? `${id}-err` : undefined}
          className={`${inputCls} ${problem ? "border-app-danger" : ""}`}
          onChange={(e) => set(e.target.value)}
        />
        {problem && (
          <p id={`${id}-err`} role="alert" className="text-xs text-app-danger">
            {problem}
          </p>
        )}
      </div>
    );
  }

  const shown = (option: number) => kind.labels[option] ?? kind.options[option];
  if (kind.multi) {
    return (
      <Group legend={label} note="Puedes marcar varias.">
        <div className="scroll-thin max-h-48 space-y-1.5 overflow-y-auto">
          {kind.options.map((option, i) => (
            <Check
              key={i}
              label={shown(i)}
              checked={value.includes(option)}
              disabled={off}
              onChange={() => onChange(value.includes(option) ? value.filter((v) => v !== option) : [...value, option])}
            />
          ))}
        </div>
      </Group>
    );
  }
  const at = value.length ? kind.options.indexOf(one) : -1;
  if (kind.editable) {
    // Se ve el nombre de la opción; se guarda su valor, o el texto propio.
    const text = draft ?? (at >= 0 ? shown(at) : one);
    // Un texto igual al valor guardado de una opción es, en el PDF, esa opción: se dice.
    const stored = draft !== null && !kind.labels.includes(draft) && draft !== "" ? kind.options.indexOf(draft) : -1;
    return (
      <>
        <Field
          label={label}
          value={text}
          list={id}
          readOnly={off}
          autoComplete="off"
          onChange={(e) => {
            setDraft(e.target.value);
            const match = kind.labels.indexOf(e.target.value);
            set(match >= 0 ? kind.options[match] : e.target.value);
          }}
        />
        <datalist id={id}>
          {kind.options.map((_, i) => (
            <option key={i} value={shown(i)} />
          ))}
        </datalist>
        {stored >= 0 && (
          <p role="status" className="text-xs text-app-muted">
            Se guardará como la opción «{shown(stored)}».
          </p>
        )}
      </>
    );
  }
  return (
    <div className="space-y-1.5">
      <label htmlFor={id} className={LABEL_CLS}>
        {label}
      </label>
      <select
        id={id}
        className={inputCls}
        disabled={off}
        // Por posición: el valor de una opción puede ser vacío o repetirse.
        value={at}
        onChange={(e) => {
          const next = Number(e.target.value);
          onChange(next < 0 ? [] : [kind.options[next]]);
        }}
      >
        <option value={-1}>Sin elegir</option>
        {kind.options.map((_, i) => (
          <option key={i} value={i}>
            {shown(i)}
          </option>
        ))}
      </select>
    </div>
  );
}

function FormsForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const loaded = useFields(item);
  const [edits, setEdits] = useState<Edits>({});
  const [flatten, setFlatten] = useState(false);
  /** Lo enviado y lo que ya está en una copia. */
  const [sent, setSent] = useState("{}");
  const [applied, setApplied] = useState("{}");

  const fields = loaded.status === "ready" ? loaded.fields : [];
  const changed = JSON.stringify(changedValues(fields, edits));
  const task = useDocTask(item, JSON.stringify([changed, flatten]));
  const done = task.job?.estado === "hecho";
  if (done && applied !== sent) setApplied(sent);

  // Cambios sin aplicar: salir, cambiar de PDF o soltar otro los pregunta.
  const dirty = changed !== "{}" && changed !== applied;
  useEffect(() => {
    useEditor.getState().setUnsaved(dirty);
  }, [dirty]);

  let empty: string | null = null;
  if (!item) empty = "Añade un PDF para ver sus campos.";
  else if (item.status === "loading") empty = "Abriendo el PDF…";
  else if (item.status !== "ready") empty = "Todavía no se pueden mostrar los campos.";
  else if (loaded.status === "loading") empty = "Leyendo los campos…";
  else if (loaded.status === "ready" && fields.length === 0) empty = "Este PDF no tiene campos que se puedan rellenar.";

  let reason = task.fileReason;
  if (!reason && loaded.status === "loading") reason = "Espera a que se lean los campos.";
  if (!reason && loaded.status === "error") reason = "No se pueden rellenar los campos de este PDF.";
  if (!reason && fields.length === 0) reason = "No hay campos que rellenar.";
  reason ??= formReason(fields, edits, flatten);

  const failure = item?.status === "ready" && loaded.status === "error" ? loaded.message : null;

  return (
    <>
      {failure ? (
        <Card title="Campos">
          <p role="alert" className="break-words text-sm text-app-danger">
            {failure}
          </p>
        </Card>
      ) : empty ? (
        <Card title="Campos">
          <p role="status" className="text-sm text-app-muted">
            {empty}
          </p>
        </Card>
      ) : (
        byPage(fields).map(([page, group]) => (
          <Card key={page} title={`Campos de la página ${page}`}>
            <div className="flex flex-col gap-3">
              {group.map((field) => (
                <Control
                  key={field.id}
                  field={field}
                  value={has(edits, field.id) ? edits[field.id] : field.value}
                  onChange={(value) => setEdits((all) => ({ ...all, [field.id]: value }))}
                />
              ))}
            </div>
          </Card>
        ))
      )}
      <Card title="Al guardar">
        <div className="flex items-center justify-between gap-3">
          <span className="text-sm">Aplanar: los campos dejan de poder cambiarse</span>
          <Switch label="Aplanar al guardar" checked={flatten} onChange={setFlatten} />
        </div>
        <div className="mt-3">
          <Warning>
            Los botones y las firmas del formulario no aparecen aquí, y los campos calculados no se recalculan. Revisa la copia antes de
            enviarla.
          </Warning>
        </div>
      </Card>
      <DocActions
        label="Rellenar formulario"
        verb="Rellenar"
        reason={reason}
        task={task}
        folder={folder}
        setFolder={setFolder}
        onRun={(titulo) => {
          if (!item) return;
          setSent(changed);
          void task.submit(buildDocSpec(buildFormOperation(fields, edits, flatten), item, folder), titulo(item.path));
        }}
      />
    </>
  );
}

export function FormsScreen() {
  return (
    <DocScreen
      list="forms"
      title="Rellenar"
      accent="formularios"
      intro="Completa los campos del formulario y obtén una copia rellenada. El original no se modifica."
      guard={guardChange}
    >
      {(props) => (
        <>
          <FormsForm {...props} />
          <EditorGuard />
        </>
      )}
    </DocScreen>
  );
}
