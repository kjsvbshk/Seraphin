import { Lock } from "lucide-react";
import { useState, type FormEvent } from "react";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";

export function PasswordPrompt({
  name,
  error,
  onSubmit,
  onCancel,
}: {
  name: string;
  error?: string;
  onSubmit: (password: string) => void | Promise<void>;
  /** Si se pasa, aparece un botón «Cancelar» para salir sin contraseña. */
  onCancel?: () => void;
}) {
  const [pw, setPw] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!pw || busy) return;
    setBusy(true);
    try {
      await onSubmit(pw);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="flex h-full items-center justify-center p-6">
      <form onSubmit={(e) => void submit(e)} className="w-full max-w-sm">
        <Card title="Documento protegido">
          <p className="mb-3 flex items-center gap-2 text-sm text-app-muted">
            <Lock size={14} aria-hidden="true" />
            <span className="truncate">{name}</span>
          </p>
          <Field
            label="Introduce la contraseña"
            type="password"
            autoFocus
            autoComplete="off"
            value={pw}
            onChange={(e) => setPw(e.target.value)}
            error={error}
          />
          <div className="mt-3 flex justify-end gap-2">
            {onCancel && (
              <Button type="button" onClick={onCancel}>
                Cancelar
              </Button>
            )}
            <Button type="submit" variant="primary" disabled={!pw || busy}>
              {busy ? "Abriendo…" : "Abrir"}
            </Button>
          </div>
        </Card>
      </form>
    </div>
  );
}
