import { Bold, Italic, Underline } from "lucide-react";
import { FAMILIES, type Family, type Font } from "../../font";
import { LIMITS } from "../../operation";
import { RibbonButton, RibbonGroup } from "../../workspace/Ribbon";
import { ALIGNS } from "../catalog";

/** Un campo de la cinta, de la altura de sus botones. */
const FONT_FIELD =
  "h-7 rounded border border-app-line bg-app-card px-1.5 text-xs text-app-text outline-none focus:border-brand-wine-hi disabled:pointer-events-none disabled:opacity-40";

interface FontGroupProps {
  font: Font;
  locked?: boolean;
  setFont: (patch: Partial<Font>) => void;
}

export function FontGroup({ font, locked, setFont }: FontGroupProps) {
  return (
    <RibbonGroup label="Fuente">
      <select
        aria-label="Familia de letra"
        title="Familia de letra"
        className={FONT_FIELD + " w-24"}
        disabled={locked}
        value={font.family}
        onChange={(e) => setFont({ family: e.target.value as Family })}
      >
        {FAMILIES.map((f) => (
          <option key={f.value} value={f.value}>
            {f.label}
          </option>
        ))}
      </select>
      <input
        type="number"
        aria-label="Tamaño de letra"
        title="Tamaño de letra, en puntos"
        className={FONT_FIELD + " w-14 tabular-nums"}
        disabled={locked}
        min={1}
        max={LIMITS.fontSize}
        value={font.size}
        onChange={(e) => {
          const size = Number(e.target.value);
          if (Number.isFinite(size) && size >= 1 && size <= LIMITS.fontSize) setFont({ size });
        }}
      />
      <RibbonButton icon={Bold} label="Negrita" pressed={font.bold} disabled={locked} onClick={() => setFont({ bold: !font.bold })} />
      <RibbonButton icon={Italic} label="Cursiva" pressed={font.italic} disabled={locked} onClick={() => setFont({ italic: !font.italic })} />
      <RibbonButton
        icon={Underline}
        label="Subrayado"
        pressed={font.underline}
        disabled={locked}
        onClick={() => setFont({ underline: !font.underline })}
      />
      {ALIGNS.map((a) => (
        <RibbonButton
          key={a.value}
          icon={a.icon}
          label={a.label}
          pressed={font.align === a.value}
          disabled={locked}
          onClick={() => setFont({ align: a.value })}
        />
      ))}
      <input
        type="color"
        aria-label="Color del texto"
        title="Color del texto"
        className="h-7 w-7 cursor-pointer rounded border border-app-line bg-app-card p-0.5 disabled:pointer-events-none disabled:opacity-40"
        disabled={locked}
        value={font.color}
        onChange={(e) => setFont({ color: e.target.value })}
      />
    </RibbonGroup>
  );
}
