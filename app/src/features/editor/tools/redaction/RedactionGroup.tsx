import { RemoveFormatting, ShieldCheck, TextSelect } from "lucide-react";
import { useEditor } from "../../store";
import { RibbonButton, RibbonGroup } from "../../workspace/Ribbon";
import { BLACKOUT, REDACT_ZONE, type Tool } from "../catalog";

interface RedactionProps {
  tool: Tool;
  setTool: (tool: Tool) => void;
  current: number;
  total: number;
  markText: (kind: "redact") => void;
  canApply: boolean;
  onConfirm: () => void;
}

export function RedactionGroup({ tool, setTool, current, total, markText, canApply, onConfirm }: RedactionProps) {
  const hasMarks = useEditor((s) => s.marks.some((m) => m.page === current && m.mark.type === "redact"));
  const clearMarks = useEditor((s) => s.clearMarks);
  return (
    <RibbonGroup label="Redactar">
      <RibbonButton icon={BLACKOUT.icon} label={BLACKOUT.label} text pressed={tool === "blackout"} onClick={() => setTool("blackout")} />
      <RibbonButton icon={TextSelect} label="Marcar para redactar" text disabled={total === 0} onClick={() => markText("redact")} />
      <RibbonButton icon={REDACT_ZONE.icon} label={REDACT_ZONE.label} text pressed={tool === "redact_zone"} onClick={() => setTool("redact_zone")} />
      <RibbonButton
        icon={RemoveFormatting}
        label="Quitar marcas de redacción de la página"
        disabled={!hasMarks}
        onClick={() => clearMarks(current, true)}
      />
      <RibbonButton
        icon={ShieldCheck}
        label="Aplicar redacción"
        text
        disabled={!canApply}
        onClick={onConfirm}
      />
    </RibbonGroup>
  );
}
