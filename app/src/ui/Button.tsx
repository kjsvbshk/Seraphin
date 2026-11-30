import type { ButtonHTMLAttributes } from "react";
import { FOCUS_RING } from "./focus";

type Variant = "primary" | "secondary";
type Size = "md" | "sm";

const BASE =
  `inline-flex items-center justify-center gap-1.5 border font-semibold disabled:pointer-events-none disabled:opacity-40 focus-visible:border-brand-wine-hi ${FOCUS_RING}`;
const SIZES: Record<Size, string> = {
  // Misma caja para primario y secundario: alinean en una barra de acciones.
  md: "rounded-md px-3 py-1.5 text-xs",
  sm: "rounded px-1.5 py-1 text-[10px]",
};
const VARIANTS: Record<Variant, string> = {
  secondary: "border-app-line bg-app-card text-app-text hover:border-brand-wine-hi",
  primary:
    "border-brand-wine bg-brand-wine text-brand-onwine hover:bg-brand-wine-hi active:bg-brand-wine-lo",
};

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
}

export function Button({ variant = "secondary", size = "md", className = "", type, ...rest }: Props) {
  return (
    <button
      type={type ?? "button"}
      className={`${BASE} ${SIZES[size]} ${VARIANTS[variant]} ${className}`}
      {...rest}
    />
  );
}
