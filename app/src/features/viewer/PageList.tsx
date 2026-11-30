import { useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type Ref } from "react";
import { pageUrl } from "../../ipc/client";
import type { Tab } from "./store";
import { visiblePages } from "./visible";

/** Puntos PDF (1/72") a píxeles CSS a zoom 100 %. */
const PX_PER_PT = 96 / 72;
const PAD = 16;
const GAP = 12;
const OVERSCAN = 2;

export interface PageListHandle {
  scrollToPage: (index: number) => void;
}

interface Props {
  tab: Tab;
  onPageChange: (index: number) => void;
  ref?: Ref<PageListHandle>;
}

/**
 * Lista virtual: la altura total sale de `DocInfo.pages`; solo las páginas visibles (± overscan)
 * montan un `<img>`, el resto es espacio reservado.
 */
export function PageList({ tab, onPageChange, ref }: Props) {
  const doc = tab.doc;
  const scroller = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [scrollTop, setScrollTop] = useState(0);
  const pageRef = useRef(tab.page);
  pageRef.current = tab.page;
  // scrollTop fijado por un «ir a página» explícito: mientras no cambie por acción del usuario,
  // la sonda de página actual no debe pisar el destino pedido (p. ej. cerca del final).
  const pinnedTop = useRef<number | null>(null);

  // Al activar la pestaña, el foco pasa a la lista (salvo que esté en la barra de pestañas).
  useEffect(() => {
    if (!document.activeElement?.closest('[role="tab"]')) {
      scroller.current?.focus({ preventScroll: true });
    }
  }, []);

  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const measure = () => setSize({ w: el.clientWidth, h: el.clientHeight });
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const layout = useMemo(() => {
    const pages = doc?.pages ?? [];
    const widths = pages.map(([w]) =>
      tab.zoom === "fit" ? Math.max(120, size.w - 2 * PAD) : w * PX_PER_PT * tab.zoom,
    );
    const heights = pages.map(([w, h], i) => widths[i] * (h / w));
    const offsets: number[] = [];
    let y = PAD;
    for (const h of heights) {
      offsets.push(y);
      y += h + GAP;
    }
    const total = Math.max(y - GAP + PAD, 0);
    const innerW = Math.max(size.w, ...widths.map((w) => w + 2 * PAD));
    return { widths, heights, offsets, total, innerW };
  }, [doc, tab.zoom, size.w]);

  useImperativeHandle(ref, () => ({
    scrollToPage(index: number) {
      const el = scroller.current;
      const top = layout.offsets[index];
      if (el && top !== undefined) {
        el.scrollTop = top - PAD;
        pinnedTop.current = el.scrollTop;
      }
    },
  }));

  // Al cambiar el zoom o el ancho, mantener la página actual en pantalla.
  useLayoutEffect(() => {
    if (size.w === 0) return;
    const el = scroller.current;
    const top = layout.offsets[pageRef.current];
    if (el && top !== undefined) {
      el.scrollTop = top - PAD;
      if (pinnedTop.current !== null) pinnedTop.current = el.scrollTop;
      setScrollTop(el.scrollTop);
    }
  }, [tab.zoom, size.w, doc]);

  const visible = visiblePages(layout.heights, scrollTop - PAD, size.h, OVERSCAN, GAP);

  // Página actual: la que cruza el primer tercio del área visible (la última al llegar al final).
  useEffect(() => {
    if (layout.offsets.length === 0 || pinnedTop.current !== null) return;
    const atEnd = scrollTop > 0 && scrollTop + size.h >= layout.total - 1;
    let cur = layout.offsets.length - 1;
    if (!atEnd) {
      const probe = scrollTop + size.h / 3;
      cur = 0;
      for (let i = 0; i < layout.offsets.length; i++) {
        if (layout.offsets[i] <= probe) cur = i;
        else break;
      }
    }
    onPageChange(cur);
  }, [scrollTop, size.h, layout, onPageChange]);

  const dpr = typeof window === "undefined" ? 1 : window.devicePixelRatio || 1;

  return (
    <div
      ref={scroller}
      role="region"
      aria-label={`Páginas de ${tab.name}`}
      tabIndex={0}
      onScroll={(e) => {
        const st = e.currentTarget.scrollTop;
        if (pinnedTop.current !== null && Math.abs(st - pinnedTop.current) > 2) pinnedTop.current = null;
        setScrollTop(st);
      }}
      className="scroll-thin h-full overflow-auto bg-app-bg outline-none focus-visible:shadow-[inset_0_0_0_1px_var(--color-brand-wine-hi)]"
    >
      <div className="relative" style={{ height: layout.total, width: layout.innerW }}>
        {visible.map((i) => (
          <img
            key={i}
            src={pageUrl(doc?.doc_id ?? "", i, layout.widths[i] * dpr)}
            alt={`Página ${i + 1}`}
            decoding="async"
            draggable={false}
            className="absolute rounded-sm border border-app-line bg-app-card"
            style={{
              top: layout.offsets[i],
              left: (layout.innerW - layout.widths[i]) / 2,
              width: layout.widths[i],
              height: layout.heights[i],
            }}
          />
        ))}
      </div>
    </div>
  );
}
