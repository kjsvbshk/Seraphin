import { Loader2, Plus } from "lucide-react";
import { useEffect, useState } from "react";
import { pickTraineddata } from "../../ipc/native";
import type { OcrLanguage } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { ensureOcrLanguages, errorText, useOcrLanguages } from "./store";

const STATE: Record<OcrLanguage["source"], string> = {
  bundled: "Incluido",
  user: "Instalado",
  missing: "No instalado",
};

/** Idiomas de OCR: cuáles hay, importar un `.traineddata` y quitar los importados. */
export function LanguagesCard() {
  const languages = useOcrLanguages((s) => s.languages);
  const failed = useOcrLanguages((s) => s.failed);
  const load = useOcrLanguages((s) => s.load);
  const importFile = useOcrLanguages((s) => s.importFile);
  const remove = useOcrLanguages((s) => s.remove);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(ensureOcrLanguages, []);

  const add = async () => {
    setError(null);
    setBusy(true);
    try {
      const path = await pickTraineddata();
      if (path) await importFile(path);
    } catch (e) {
      setError(errorText(e, "No se pudo importar el idioma."));
    } finally {
      setBusy(false);
    }
  };

  const removeLang = async (l: OcrLanguage) => {
    setError(null);
    setBusy(true);
    try {
      await remove(l.code);
    } catch (e) {
      setError(errorText(e, "No se pudo quitar el idioma."));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Card title="Idiomas de OCR">
      <p className="mb-3 text-sm text-app-muted">
        Descarga el archivo &lt;código&gt;.traineddata (tessdata_fast) en otro momento y elígelo aquí. Seraphin no se conecta a internet.
      </p>
      {failed ? (
        <div className="flex items-center gap-3">
          <p role="alert" className="text-sm text-app-danger">
            No se pudieron cargar los idiomas de OCR.
          </p>
          <Button size="sm" onClick={() => void load()}>
            Reintentar
          </Button>
        </div>
      ) : languages === null ? (
        <p role="status" className="flex items-center gap-2 text-sm text-app-muted">
          <Loader2 size={14} className="animate-spin" aria-hidden="true" />
          Cargando…
        </p>
      ) : (
        <ul className="flex flex-col gap-1.5" aria-label="Idiomas de OCR">
          {languages.map((l) => (
            <li
              key={l.code}
              className="flex items-center justify-between gap-3 rounded-md border border-app-line bg-app-card px-3 py-2 text-sm"
            >
              <span className="font-semibold">{l.name}</span>
              <span className="flex items-center gap-3">
                <span className={l.source === "missing" ? "text-app-muted" : "text-brand-cream"}>{STATE[l.source]}</span>
                {l.source === "user" && (
                  <Button size="sm" disabled={busy} aria-label={`Quitar ${l.name}`} onClick={() => void removeLang(l)}>
                    Quitar
                  </Button>
                )}
              </span>
            </li>
          ))}
        </ul>
      )}
      <div className="mt-3 flex items-center gap-3">
        <Button disabled={busy} aria-busy={busy} onClick={() => void add()}>
          <Plus size={14} aria-hidden="true" />
          Añadir idioma…
        </Button>
        {error && (
          <p role="alert" className="text-xs text-app-danger">
            {error}
          </p>
        )}
      </div>
    </Card>
  );
}
