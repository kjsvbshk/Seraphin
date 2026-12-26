import { Loader2, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import type { EngineMode, EngineStatus } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import { Segmented } from "../../ui/Segmented";
import { useTheme, type Theme } from "../../ui/theme";
import { useCapabilities } from "../capabilities/store";
import { engineLabel } from "../jobs/store";
import { LanguagesCard } from "../ocr/LanguagesCard";
import { loadLicenses } from "./licenses";
import { TIMEOUT_MAX_SEC, TIMEOUT_MIN_SEC, clampTimeout, useSettings } from "./settings";

const AVAILABILITY: Record<EngineStatus["availability"], string> = {
  disabled: "Desactivado por privacidad",
  ready: "Listo",
  missing: "No instalado",
  unlicensed: "Sin licencia activa",
  failed: "No se pudo comprobar",
};

/** Texto en español del estado de un motor (el `detail` técnico no se muestra). */
export function availabilityText(a: EngineStatus["availability"]): string {
  return AVAILABILITY[a];
}

function Licenses() {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState<string | null>(null);
  const [error, setError] = useState(false);

  useEffect(() => {
    if (!open || text !== null) return;
    let alive = true;
    loadLicenses()
      .then((t) => alive && setText(t))
      .catch(() => alive && setError(true));
    return () => {
      alive = false;
    };
  }, [open, text]);

  return (
    <div>
      <Button aria-expanded={open} aria-controls="licenses-text" onClick={() => setOpen((o) => !o)}>
        Licencias de terceros
      </Button>
      {open && (
        <div id="licenses-text" className="mt-3">
          {error ? (
            <p role="alert" className="text-sm text-app-danger">
              No se pudieron cargar las licencias.
            </p>
          ) : text === null ? (
            <p role="status" className="flex items-center gap-2 text-sm text-app-muted">
              <Loader2 size={14} className="animate-spin" aria-hidden="true" />
              Cargando…
            </p>
          ) : (
            <pre
              tabIndex={0}
              aria-label="Texto de las licencias de terceros"
              className="scroll-thin max-h-80 overflow-auto whitespace-pre-wrap rounded-md border border-app-line bg-app-card p-3 font-mono text-xs text-app-text outline-none focus-visible:border-brand-wine-hi"
            >
              {text}
            </pre>
          )}
        </div>
      )}
    </div>
  );
}

export function SettingsScreen() {
  const engineMode = useSettings((s) => s.engineMode);
  const timeoutSec = useSettings((s) => s.timeoutSec);
  const setEngineMode = useSettings((s) => s.setEngineMode);
  const setTimeoutSec = useSettings((s) => s.setTimeoutSec);
  const caps = useCapabilities((s) => s.caps);
  const refresh = useCapabilities((s) => s.refresh);
  const allowOffice = useCapabilities((s) => s.allowOffice);
  const [accessError, setAccessError] = useState(false);
  const [detecting, setDetecting] = useState(false);
  const [detectError, setDetectError] = useState(false);
  const [draft, setDraft] = useState(String(timeoutSec));

  const engines = caps?.engines ?? [];
  const office = engines.find((e) => e.id === "ms_office");
  const officeBlocked = office?.availability !== "ready";
  const officeHint = officeBlocked ? availabilityText(office?.availability ?? "missing") : undefined;

  const changeAccess = async (enabled: boolean) => {
    setDetecting(true);
    setAccessError(false);
    setDetectError(false);
    try {
      await allowOffice(enabled);
      if (!enabled && useSettings.getState().engineMode === "ms_office") setEngineMode("auto");
    } catch {
      setAccessError(true);
    } finally {
      setDetecting(false);
    }
  };

  const { theme, toggle } = useTheme();

  const redetect = async () => {
    setDetecting(true);
    setDetectError(false);
    try {
      await refresh();
    } catch {
      setDetectError(true);
    } finally {
      setDetecting(false);
    }
  };

  const parsed = Number(draft);
  const invalid =
    draft.trim() === "" || !Number.isFinite(parsed) || parsed < TIMEOUT_MIN_SEC || parsed > TIMEOUT_MAX_SEC;

  const onTimeout = (v: string) => {
    setDraft(v);
    const n = Number(v);
    if (v.trim() !== "" && Number.isFinite(n) && n >= TIMEOUT_MIN_SEC && n <= TIMEOUT_MAX_SEC) setTimeoutSec(n);
  };

  const onTimeoutBlur = () => {
    const n = draft.trim() === "" ? timeoutSec : clampTimeout(Number(draft));
    setTimeoutSec(n);
    setDraft(String(clampTimeout(n)));
  };

  return (
    <div className="scroll-thin h-full overflow-y-auto p-6">
      <div className="mx-auto flex max-w-3xl flex-col gap-4">
        <h1 className="font-display text-2xl font-extrabold tracking-[-0.035em]">
          <span className="font-serif font-medium italic text-brand-cream">Ajustes</span>
        </h1>

        <Card title="Apariencia">
          <Segmented<Theme>
            label="Tema"
            value={theme}
            onChange={(next) => next !== theme && toggle()}
            options={[
              { value: "dark", label: "Oscuro" },
              { value: "light", label: "Claro" },
            ]}
          />
        </Card>

        {office && (
          <Card title="Privacidad de las conversiones">
            <p className="mb-2 text-sm" role="status">
              {office.availability === "disabled"
                ? "Microsoft Office está desactivado. Seraphin usa sus motores locales."
                : "Has permitido Microsoft Office hasta cerrar Seraphin. También puede usarse en modo automático."}
            </p>
            <p className="mb-3 text-sm text-app-muted">
              Microsoft Office puede descargar contenido vinculado de internet al abrir un documento.
              Al permitirlo, Seraphin comprobará la instalación y la licencia.
            </p>
            <Button disabled={detecting} onClick={() => void changeAccess(office.availability === "disabled")}>
              {office.availability === "disabled" ? "Permitir Office durante esta sesión" : "Desactivar Microsoft Office"}
            </Button>
            {accessError && (
              <p role="alert" className="mt-2 text-sm text-app-danger">
                No se pudo cambiar el permiso. Espera a que terminen las tareas o cancélalas e inténtalo de nuevo.
              </p>
            )}
          </Card>
        )}

        <Card title="Motor de conversión">
          <p className="mb-2 text-sm text-app-muted">
            Con «Automático», Seraphin elige el mejor motor disponible para cada archivo.
          </p>
          <Segmented<EngineMode>
            label="Motor de conversión"
            value={engineMode}
            onChange={setEngineMode}
            options={[
              { value: "auto", label: "Automático" },
              { value: "libre_office", label: "LibreOffice" },
              { value: "ms_office", label: "Microsoft Office", disabled: officeBlocked, hint: officeHint },
            ]}
          />
          {engineMode === "ms_office" && officeBlocked && (
            <p role="alert" className="mt-2 text-xs text-app-danger">
              Las conversiones fallarán hasta que Office tenga licencia; elige Automático o LibreOffice.
            </p>
          )}
        </Card>

        <Card title="Estado de los motores">
          {engines.length === 0 ? (
            <p className="text-sm text-app-muted">
              {caps === null ? "Detectando motores…" : "No se ha detectado ningún motor."}
            </p>
          ) : (
            <ul className="flex flex-col gap-1.5" aria-label="Motores">
              {engines.map((e) => (
                <li
                  key={e.id}
                  className="flex items-center justify-between gap-3 rounded-md border border-app-line bg-app-card px-3 py-2 text-sm"
                >
                  <span className="font-semibold">{engineLabel(e.id) ?? e.id}</span>
                  <span className={e.availability === "ready" ? "text-brand-cream" : "text-app-muted"}>
                    {availabilityText(e.availability)}
                  </span>
                </li>
              ))}
            </ul>
          )}
          <div className="mt-3 flex items-center gap-3">
            <Button disabled={detecting} aria-busy={detecting} onClick={() => void redetect()}>
              {detecting ? (
                <Loader2 size={14} className="animate-spin" aria-hidden="true" />
              ) : (
                <RefreshCw size={14} aria-hidden="true" />
              )}
              {detecting ? "Detectando…" : "Volver a detectar"}
            </Button>
            {detectError && (
              <p role="alert" className="text-xs text-app-danger">
                No se pudieron detectar los motores.
              </p>
            )}
          </div>
        </Card>

        <Card title="Tiempo límite">
          <div className="max-w-xs">
            <Field
              label="Tiempo límite por archivo (con OCR, por página)"
              type="number"
              inputMode="numeric"
              min={TIMEOUT_MIN_SEC}
              max={TIMEOUT_MAX_SEC}
              value={draft}
              onChange={(e) => onTimeout(e.target.value)}
              onBlur={onTimeoutBlur}
              error={invalid ? `Escribe un valor entre ${TIMEOUT_MIN_SEC} y ${TIMEOUT_MAX_SEC}.` : undefined}
            />
            <p className="mt-1.5 text-xs text-app-muted">En segundos. Con OCR, el plazo corre para cada página.</p>
          </div>
        </Card>

        <LanguagesCard />

        <Card title="Acerca de">
          <Licenses />
        </Card>
      </div>
    </div>
  );
}
