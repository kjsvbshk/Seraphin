/** Color, casilla y elegir imagen: los controles de Editar y Firmar. */

import { useId } from "react";
import { pickFiles } from "../../ipc/native";
import { Button } from "../../ui/Button";
import { useNav } from "../home/nav";
import { IMAGE_EXTENSIONS } from "../docops/options";
import { chooseStamp, type Stamp } from "./store";

const LABEL = "text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted";

export function ColorField({ label, value, onChange }: { label: string; value: string; onChange: (color: string) => void }) {
  const id = useId();
  return (
    <div className="flex items-center gap-2">
      <label htmlFor={id} className={LABEL}>
        {label}
      </label>
      <input
        id={id}
        type="color"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="h-7 w-10 cursor-pointer rounded-md border border-app-line bg-app-card focus:border-brand-wine-hi"
      />
    </div>
  );
}

export function Check({ label, checked, onChange }: { label: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return (
    <label className="flex items-center gap-2 text-sm">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="h-3.5 w-3.5 accent-brand-wine-hi" />
      {label}
    </label>
  );
}

async function chooseImage(): Promise<void> {
  try {
    const [path] = await pickFiles({ title: "Elegir imagen", filterName: "Imagen PNG o JPEG", extensions: IMAGE_EXTENSIONS, multiple: false });
    if (path) await chooseStamp(path);
  } catch {
    useNav.getState().setNotice("No se pudo abrir el selector de archivos.");
  }
}

export function ImagePicker({ stamp }: { stamp: Stamp | null }) {
  return (
    <div className="flex items-center justify-between gap-3">
      <span className="min-w-0 truncate text-sm" title={stamp?.path}>
        {stamp?.path ? stamp.name : <span className="text-app-muted">Suelta un PNG o JPEG en la ventana o elígelo.</span>}
      </span>
      <Button className="shrink-0" onClick={() => void chooseImage()}>
        Elegir imagen
      </Button>
    </div>
  );
}
