import { Button } from "../../../ui/Button";
import { useEditor } from "../store";
import { RibbonGroup } from "../workspace/Ribbon";

interface FinishProps {
  disabled: boolean;
  canSave: boolean;
  session?: boolean;
  saveIn: () => Promise<void>;
}

export function FinishGroup({ disabled, canSave, session, saveIn }: FinishProps) {
  const compression = useEditor((s) => s.compression);
  const setCompression = useEditor((s) => s.setCompression);
  return (
    <RibbonGroup label={session ? "Aplicar a la sesión" : "Copia final"}>
      <label className="flex items-center gap-2 text-sm">
        Compresión
        <select
          className="h-8 rounded border border-app-line bg-app-card px-2 text-app-text focus-visible:outline-brand-cream"
          value={compression ?? "none"}
          disabled={disabled}
          onChange={(event) => {
            const level = event.target.value;
            setCompression(level === "normal" || level === "strong" ? level : null);
          }}
        >
          <option value="none">Sin comprimir</option>
          <option value="normal">Normal</option>
          <option value="strong">Fuerte</option>
        </select>
      </label>
      {!session && <Button size="sm" disabled={!canSave} onClick={() => void saveIn()}>
        Guardar en otra carpeta…
      </Button>}
    </RibbonGroup>
  );
}
