import { PanelRight, Search } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Tabs } from "../../ui/Tabs";
import { Thumbnails } from "../editor/workspace/Thumbnails";
import { ToolCard, openWith, worksOnPdf } from "../home/Home";
import { matchesTool } from "../home/toolInfo";
import { CATEGORIAS, TOOLS } from "../home/tools";
import { usePageText } from "../text/usePageText";
import { PageList, pageNotice, type PageListHandle } from "./PageList";
import { PasswordPrompt } from "./PasswordPrompt";
import { gotoIndex, viewerKeyAction } from "./keys";
import { useViewer, type Tab } from "./store";
import { Toolbar, stepZoom } from "./Toolbar";

function TabBody({ tab, listRef }: { tab: Tab; listRef: RefObject<PageListHandle | null> }) {
  const submitPassword = useViewer((s) => s.submitPassword);
  const close = useViewer((s) => s.close);
  const setPage = useViewer((s) => s.setPage);
  const onPageChange = useCallback((i: number) => setPage(tab.id, i), [setPage, tab.id]);

  if (tab.status === "loading") {
    return (
      <p className="p-6 text-sm text-app-muted" role="status">
        Abriendo {tab.name}…
      </p>
    );
  }
  if (tab.status === "password") {
    return (
      <PasswordPrompt name={tab.name} error={tab.error ? "La contraseña no es correcta." : undefined} onSubmit={(pw) => void submitPassword(tab.id, pw)} />
    );
  }
  if (tab.status === "error") {
    return (
      <div className="flex h-full items-center justify-center p-6">
        <Card title="No se pudo abrir" className="w-full max-w-sm">
          <p role="alert" className="text-sm text-app-danger">
            {tab.error?.message ?? "No se pudo abrir el archivo."}
          </p>
          <p className="mt-1 truncate text-xs text-app-muted">{tab.name}</p>
          <div className="mt-3 flex justify-end">
            <Button onClick={() => close(tab.id)}>Cerrar pestaña</Button>
          </div>
        </Card>
      </div>
    );
  }
  return <PageList key={tab.id} ref={listRef} tab={tab} onPageChange={onPageChange} />;
}

const PDF_TOOLS = TOOLS.filter(worksOnPdf);

/** Lo que se puede hacer con el PDF abierto: elegir una herramienta la abre con él ya cargado. */
function ToolsPanel({ tab }: { tab: Tab }) {
  const [query, setQuery] = useState("");
  const groups = CATEGORIAS.map((cat) => ({ cat, tools: PDF_TOOLS.filter((t) => t.categoria === cat && matchesTool(t, query)) })).filter(
    (g) => g.tools.length > 0,
  );
  return (
    <aside
      aria-label="Qué quieres hacer"
      data-tour="viewer-tools"
      className="scroll-thin relative flex w-80 shrink-0 flex-col gap-3 overflow-y-auto border-l border-app-line bg-app-panel p-3"
    >
      <div>
        <h2 className="text-[11px] font-bold uppercase tracking-[0.14em] text-brand-cream-lo">Qué quieres hacer</h2>
        <p className="mt-1 truncate text-xs text-app-muted" title={tab.path}>
          Con {tab.name}. Se trabaja sobre una copia.
        </p>
      </div>
      <label className="relative block shrink-0">
        <Search size={14} aria-hidden="true" className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-app-muted" />
        <input
          type="search"
          aria-label="Buscar una herramienta"
          placeholder="Buscar una herramienta…"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          className="w-full rounded-md border border-app-line bg-app-card py-1.5 pl-8 pr-2.5 text-sm text-app-text outline-none focus:border-brand-wine-hi"
        />
      </label>
      {groups.length === 0 && (
        <p role="status" className="text-sm text-app-muted">
          Ninguna herramienta coincide con «{query.trim()}».
        </p>
      )}
      {groups.map(({ cat, tools }) => (
        <section key={cat} aria-label={cat}>
          <h3 className="mb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-app-muted">{cat}</h3>
          <div className="grid grid-cols-2 gap-1.5">
            {tools.map((t) => (
              <ToolCard key={t.id} tool={t} compact onLaunch={(tool) => openWith(tool, { path: tab.path, password: tab.password })} />
            ))}
          </div>
        </section>
      ))}
    </aside>
  );
}

export function Viewer() {
  const [tools, setTools] = useState(true);
  const tabs = useViewer((s) => s.tabs);
  const activeId = useViewer((s) => s.activeId);
  const activate = useViewer((s) => s.activate);
  const close = useViewer((s) => s.close);
  const setZoom = useViewer((s) => s.setZoom);
  const setPage = useViewer((s) => s.setPage);
  const listRef = useRef<PageListHandle>(null);
  const active = tabs.find((t) => t.id === activeId);
  const ready = active?.status === "ready" ? active.doc : undefined;
  // La misma lectura que hace la página a la vista: no se pide dos veces.
  const notice = pageNotice(usePageText(ready?.doc_id, active?.page ?? 0));

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target instanceof HTMLElement ? e.target : null;
      const action = viewerKeyAction({
        key: e.key,
        ctrlKey: e.ctrlKey,
        shiftKey: e.shiftKey,
        targetTag: el?.tagName,
        editable: el?.isContentEditable,
      });
      if (!action) return;
      const { tabs: ts, activeId: id } = useViewer.getState();
      const cur = ts.find((t) => t.id === id);
      switch (action.type) {
        case "closeTab":
          if (cur) {
            e.preventDefault();
            close(cur.id);
          }
          break;
        case "cycleTab":
          if (ts.length > 1) {
            e.preventDefault();
            const i = ts.findIndex((t) => t.id === id);
            activate(ts[(i + action.dir + ts.length) % ts.length].id);
          }
          break;
        case "zoom":
          if (cur?.status === "ready") {
            e.preventDefault();
            setZoom(cur.id, stepZoom(cur.zoom, action.dir));
          }
          break;
        case "selectPage":
          if (cur?.status === "ready") {
            e.preventDefault();
            listRef.current?.selectPageText(cur.page);
          }
          break;
        case "goto":
          if (cur?.status === "ready" && cur.doc) {
            e.preventDefault();
            const i = gotoIndex(action.target, cur.page, cur.doc.page_count);
            setPage(cur.id, i);
            listRef.current?.scrollToPage(i);
          }
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [activate, close, setZoom, setPage]);

  const shown = active?.status === "ready" && active.doc ? { tab: active, doc: active.doc } : null;
  const goTo = (i: number) => {
    if (!active) return;
    setPage(active.id, i);
    listRef.current?.scrollToPage(i);
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {tabs.length > 0 && (
        <Tabs
          items={tabs.map((t) => ({ id: t.id, label: t.name }))}
          activeId={activeId}
          onSelect={activate}
          onClose={close}
          panelId="viewer-panel"
        />
      )}
      {active?.status === "ready" && active.doc && (
        <Toolbar
          zoom={active.zoom}
          page={active.page}
          pageCount={active.doc.page_count}
          notice={notice}
          onZoom={(z) => setZoom(active.id, z)}
          onGoto={goTo}
        >
          <Button size="sm" aria-pressed={tools} title="Mostrar u ocultar las herramientas" onClick={() => setTools((v) => !v)}>
            <PanelRight size={14} aria-hidden="true" />
            Herramientas
          </Button>
        </Toolbar>
      )}
      <div className="flex min-h-0 flex-1">
        {shown && (
          <aside data-tour="viewer-pages" className="hidden w-40 shrink-0 flex-col border-r border-app-line bg-app-panel lg:flex">
            <Thumbnails docId={shown.doc.doc_id} pages={shown.doc.pages} page={shown.tab.page + 1} onPage={(n) => goTo(n - 1)} />
          </aside>
        )}
        <div
          id="viewer-panel"
          data-tour="viewer-doc"
          className="min-h-0 min-w-0 flex-1"
          role="tabpanel"
          aria-labelledby={active ? `tab-${active.id}` : undefined}
        >
          {active && <TabBody tab={active} listRef={listRef} />}
        </div>
        {shown && tools && <ToolsPanel key={shown.tab.id} tab={shown.tab} />}
      </div>
    </div>
  );
}
