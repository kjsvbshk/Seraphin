import { useCallback, useEffect, useRef, type RefObject } from "react";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Tabs } from "../../ui/Tabs";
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

export function Viewer() {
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
          onGoto={(i) => {
            setPage(active.id, i);
            listRef.current?.scrollToPage(i);
          }}
        />
      )}
      <div id="viewer-panel" className="min-h-0 flex-1" role="tabpanel" aria-labelledby={active ? `tab-${active.id}` : undefined}>
        {active && <TabBody tab={active} listRef={listRef} />}
      </div>
    </div>
  );
}
