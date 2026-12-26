import { RemoveFormatting } from "lucide-react";
import { useEditor } from "../../store";
import { RibbonButton, RibbonGroup } from "../../workspace/Ribbon";
import { HIGHLIGHT, MARKS, type TextMark } from "../catalog";

interface MarkProps {
  markText: (kind: TextMark) => void;
  markColor: string | null;
  setMarkColor: (color: string) => void;
  total: number;
  current: number;
}

export function MarkGroup({ markText, markColor, setMarkColor, total, current }: MarkProps) {
  const hasMarks = useEditor((s) => s.marks.some((m) => m.page === current && m.mark.type !== "redact"));
  const clearMarks = useEditor((s) => s.clearMarks);
  return (
    <RibbonGroup label="Marcar texto">
      {MARKS.map((m) => (
        <RibbonButton key={m.value} icon={m.icon} label={m.label} disabled={total === 0} onClick={() => markText(m.value)} />
      ))}
      <input
        type="color"
        aria-label="Color del marcado"
        title="Color del marcado"
        className="h-7 w-7 cursor-pointer rounded border border-app-line bg-app-card p-0.5"
        value={markColor ?? HIGHLIGHT}
        onChange={(e) => setMarkColor(e.target.value)}
      />
      <RibbonButton
        icon={RemoveFormatting}
        label="Quitar marcas de la página"
        disabled={!hasMarks}
        onClick={() => clearMarks(current)}
      />
    </RibbonGroup>
  );
}
