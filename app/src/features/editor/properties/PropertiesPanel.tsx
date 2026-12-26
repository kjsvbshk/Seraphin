import type { RefObject } from "react";
import type { PageSize } from "../../../ipc/types";
import { Button } from "../../../ui/Button";
import { ImagePicker } from "../fields";
import { Warning } from "../parts";
import { useEditor, type PlacedItem } from "../store";
import { WARNING } from "../tools/labels";
import { NumbersPanel, WatermarkPanel } from "../workspace/PagePanels";
import { ElementFields } from "./ElementFields";

interface PropertiesProps {
  image: boolean;
  panel: "watermark" | "numbers" | "element";
  selected: PlacedItem | undefined;
  pages: PageSize[];
  hasDocument: boolean;
  textRef: RefObject<HTMLTextAreaElement | null>;
}

export function PropertiesPanel({ image, panel, selected, pages, hasDocument, textRef }: PropertiesProps) {
  const stamp = useEditor((s) => s.stamp);
  const watermark = useEditor((s) => s.watermark);
  const numbers = useEditor((s) => s.numbers);
  const count = useEditor((s) => s.items.length);
  const editor = useEditor.getState();
  return (
    <aside aria-label="Propiedades" data-tour="edit-props" className="scroll-thin flex w-72 shrink-0 flex-col gap-4 overflow-y-auto border-l border-app-line bg-app-panel p-3">
      {image && (
        <section>
          <h2 className="mb-3 text-xs font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Imagen</h2>
          <ImagePicker stamp={stamp} />
        </section>
      )}
      {panel === "watermark" && watermark && (
        <section>
          <h2 className="mb-3 text-xs font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Marca de agua</h2>
          <WatermarkPanel value={watermark} onChange={editor.setWatermark} onRemove={() => editor.setWatermark(null)} />
        </section>
      )}
      {panel === "numbers" && numbers && (
        <section>
          <h2 className="mb-3 text-xs font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Números de página</h2>
          <NumbersPanel value={numbers} onChange={editor.setNumbers} onRemove={() => editor.setNumbers(null)} />
        </section>
      )}
      <section className={panel === "element" ? "" : "hidden"}>
        <h2 className="mb-3 text-xs font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Elemento</h2>
        {selected && selected.locked && (
          <div className="flex flex-col items-start gap-3">
            <p className="text-sm text-app-muted">Este elemento está bloqueado: no se mueve ni se borra.</p>
            <Button onClick={() => editor.setLocked(selected.id, false)}>Desbloquear</Button>
          </div>
        )}
        {selected && !selected.locked && pages[selected.page - 1] && (
          <ElementFields key={selected.id} item={selected} page={pages[selected.page - 1]} textRef={textRef} />
        )}
        {!selected && (
          <div className="flex flex-col gap-3">
            <p className="text-sm text-app-muted">
              {count === 0
                ? "Elige una herramienta en Insertar y haz clic o arrastra sobre la página."
                : `Elementos colocados: ${count}. Elige uno sobre la página para cambiarlo.`}
            </p>
            {hasDocument && <Warning>{WARNING}</Warning>}
          </div>
        )}
      </section>
    </aside>
  );
}
