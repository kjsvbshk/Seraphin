import type { ReactNode } from "react";

export function Card({ title, children, className = "" }: { title?: string; children: ReactNode; className?: string }) {
  return (
    <section className={`rounded-lg border border-app-line bg-app-panel p-3 ${className}`}>
      {title && (
        <h3 className="mb-3 text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">{title}</h3>
      )}
      {children}
    </section>
  );
}
