import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Undo2 } from "lucide-react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FileMenu, RibbonButton, RibbonGroup, RibbonTabs } from "./Ribbon";

afterEach(cleanup);

const TABS = [
  { id: "home", label: "Inicio" },
  { id: "insert", label: "Insertar" },
  { id: "view", label: "Vista" },
];

describe("RibbonTabs", () => {
  it("es una lista de pestañas: la activa está marcada y controla su panel", () => {
    render(<RibbonTabs tabs={TABS} active="insert" onSelect={() => {}} panelId="cinta" />);
    expect(screen.getByRole("tablist", { name: "Cinta de opciones" })).toBeInTheDocument();
    const tab = screen.getByRole("tab", { name: "Insertar" });
    expect(tab).toHaveAttribute("aria-selected", "true");
    expect(tab).toHaveAttribute("aria-controls", "cinta");
    expect(tab).toHaveAttribute("tabindex", "0");
    expect(screen.getByRole("tab", { name: "Inicio" })).toHaveAttribute("tabindex", "-1");
  });

  it("las flechas cambian de pestaña dando la vuelta; Inicio y Fin van a los extremos", () => {
    const onSelect = vi.fn();
    render(<RibbonTabs tabs={TABS} active="view" onSelect={onSelect} panelId="cinta" />);
    fireEvent.keyDown(screen.getByRole("tab", { name: "Vista" }), { key: "ArrowRight" });
    expect(onSelect).toHaveBeenLastCalledWith("home");
    fireEvent.keyDown(screen.getByRole("tab", { name: "Vista" }), { key: "ArrowLeft" });
    expect(onSelect).toHaveBeenLastCalledWith("insert");
    fireEvent.keyDown(screen.getByRole("tab", { name: "Vista" }), { key: "Home" });
    expect(onSelect).toHaveBeenLastCalledWith("home");
    fireEvent.click(screen.getByRole("tab", { name: "Insertar" }));
    expect(onSelect).toHaveBeenLastCalledWith("insert");
  });
});

describe("RibbonGroup y RibbonButton", () => {
  it("el grupo lleva su rótulo como nombre y los botones el suyo, con atajo en la pista", () => {
    const onClick = vi.fn();
    render(
      <RibbonGroup label="Historial">
        <RibbonButton icon={Undo2} label="Deshacer" shortcut="Ctrl+Z" onClick={onClick} />
        <RibbonButton icon={Undo2} label="Rehacer" disabled onClick={onClick} />
        <RibbonButton icon={Undo2} label="Texto" pressed onClick={onClick} />
      </RibbonGroup>,
    );
    expect(screen.getByRole("group", { name: "Historial" })).toBeInTheDocument();
    const undo = screen.getByRole("button", { name: "Deshacer" });
    expect(undo).toHaveAttribute("title", "Deshacer (Ctrl+Z)");
    expect(undo).not.toHaveAttribute("aria-pressed");
    fireEvent.click(undo);
    expect(onClick).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Rehacer" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Texto" })).toHaveAttribute("aria-pressed", "true");
  });

  it("con `text` enseña el nombre además del icono", () => {
    render(<RibbonButton icon={Undo2} label="Guardar copia" text onClick={() => {}} />);
    expect(screen.getByRole("button", { name: "Guardar copia" })).toHaveTextContent("Guardar copia");
  });
});

describe("FileMenu", () => {
  const items = (run = vi.fn()) => [
    { label: "Abrir otro PDF…", onSelect: () => run("abrir") },
    { label: "Guardar copia", shortcut: "Ctrl+S", disabled: true, onSelect: () => run("guardar") },
    { label: "Cerrar PDF", onSelect: () => run("cerrar") },
  ];
  const trigger = () => screen.getByRole("button", { name: "Archivo" });

  it("se abre y se cierra; al abrir, el foco va a la primera opción", () => {
    render(<FileMenu items={items()} />);
    expect(trigger()).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.click(trigger());
    expect(trigger()).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("menuitem", { name: /Abrir otro PDF/ })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(trigger()).toHaveFocus();
  });

  it("las flechas se saltan lo deshabilitado; elegir ejecuta y cierra", () => {
    const run = vi.fn();
    render(<FileMenu items={items(run)} />);
    fireEvent.click(trigger());
    fireEvent.keyDown(screen.getByRole("menu"), { key: "ArrowDown" });
    expect(screen.getByRole("menuitem", { name: /Cerrar PDF/ })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "ArrowDown" });
    expect(screen.getByRole("menuitem", { name: /Abrir otro PDF/ })).toHaveFocus();
    expect(screen.getByRole("menuitem", { name: /Guardar copia/ })).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(screen.getByRole("menuitem", { name: /Guardar copia/ }));
    expect(run).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("menuitem", { name: /Cerrar PDF/ }));
    expect(run).toHaveBeenCalledWith("cerrar");
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("un clic fuera lo cierra", () => {
    render(<FileMenu items={items()} />);
    fireEvent.click(trigger());
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("menu")).toBeNull();
  });
});
