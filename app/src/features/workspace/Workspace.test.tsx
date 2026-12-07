import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";

vi.mock("../../ipc/client", () => ({
  pageUrl: (doc: string, page: number) => `page://${doc}/${page}`,
  pageText: vi.fn(async () => ({ lines: [] })),
}));

import { ToolWorkspace, WorkspaceAction, WorkspaceCenter, WorkspaceFile, WorkspaceOutput, WorkspaceRibbon, WorkspaceStatus } from "./Workspace";

afterEach(cleanup);

const DOC = { docId: "d1", pages: [[595, 842], [595, 842], [842, 595]] as [number, number][] };

describe("ToolWorkspace", () => {
  it("cada cosa en su sitio: título, opciones a la derecha, estado abajo", () => {
    render(
      <ToolWorkspace title="Comprimir" accent="PDF" intro="Una copia que pesa menos.">
        <p>Mis opciones</p>
      </ToolWorkspace>,
    );
    expect(screen.getByRole("heading", { level: 1, name: "Comprimir PDF" })).toBeInTheDocument();
    const options = screen.getByRole("complementary", { name: "Opciones" });
    expect(options).toHaveTextContent("Mis opciones");
    expect(options).toHaveTextContent("Una copia que pesa menos.");
    expect(screen.getByRole("contentinfo")).toBeInTheDocument();
    // Sin documento no hay ni miniaturas ni controles de página.
    expect(screen.queryByRole("navigation", { name: "Páginas" })).not.toBeInTheDocument();
    expect(screen.queryByRole("toolbar", { name: "Página y zoom" })).not.toBeInTheDocument();
    expect(screen.getByText(/Aquí verás el documento/)).toBeInTheDocument();
  });

  it("con un documento: miniaturas, la página y sus controles; elegir una miniatura la pone a la vista", () => {
    render(
      <ToolWorkspace title="Comprimir" accent="PDF" doc={DOC}>
        <p>Mis opciones</p>
      </ToolWorkspace>,
    );
    const thumbs = screen.getByRole("navigation", { name: "Páginas" });
    expect(within(thumbs).getAllByRole("button")).toHaveLength(3);
    expect(screen.getByRole("toolbar", { name: "Página y zoom" })).toBeInTheDocument();
    const view = screen.getByRole("img", { name: "Página 1 de 3" });
    expect(view).toHaveAttribute("src", expect.stringContaining("page://d1/0"));
    fireEvent.click(within(thumbs).getByRole("button", { name: "Página 3" }));
    expect(screen.getByRole("img", { name: "Página 3 de 3" })).toHaveAttribute("src", expect.stringContaining("page://d1/2"));
    fireEvent.click(screen.getByRole("button", { name: "Página anterior" }));
    expect(screen.getByRole("img", { name: "Página 2 de 3" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Aumentar zoom" }));
    expect(screen.getByText("125 %")).toBeInTheDocument();
  });

  it("la herramienta pone lo suyo en el centro, en la cinta, en la acción y en el estado", () => {
    render(
      <ToolWorkspace title="Recortar" accent="PDF" doc={DOC}>
        <WorkspaceCenter>
          <p>Mi página</p>
        </WorkspaceCenter>
        <WorkspaceRibbon>
          <button type="button">Dibujar</button>
        </WorkspaceRibbon>
        <WorkspaceAction>
          <button type="button">Recortar PDF</button>
        </WorkspaceAction>
        <WorkspaceStatus>
          <p>Elige una zona.</p>
        </WorkspaceStatus>
        <WorkspaceFile>
          <span>informe.pdf</span>
        </WorkspaceFile>
        <WorkspaceOutput>
          <span>Guardar junto al original</span>
        </WorkspaceOutput>
      </ToolWorkspace>,
    );
    expect(screen.getByRole("main", { name: "Documento" })).toHaveTextContent("Mi página");
    // Lo propio sustituye a la vista de solo lectura.
    expect(screen.queryByRole("img", { name: /Página 1/ })).not.toBeInTheDocument();
    expect(screen.getByRole("banner")).toContainElement(screen.getByRole("button", { name: "Recortar PDF" }));
    // Lo propio de la herramienta, en su fila bajo la barra.
    expect(screen.getByRole("toolbar", { name: "Cinta de herramientas" })).toContainElement(screen.getByRole("button", { name: "Dibujar" }));
    expect(screen.getByRole("contentinfo")).toHaveTextContent("Elige una zona.");
    // El archivo, arriba junto al título; la carpeta de salida, en la barra de estado.
    expect(screen.getByRole("banner")).toHaveTextContent("informe.pdf");
    expect(screen.getByRole("contentinfo")).toHaveTextContent("Guardar junto al original");
    expect(screen.getByRole("complementary", { name: "Opciones" })).not.toHaveTextContent("Mi página");
  });

  it("sin páginas que recorrer (`paged={false}`) no hay miniaturas ni zoom", () => {
    render(
      <ToolWorkspace title="Organizar" accent="páginas" doc={DOC} paged={false}>
        <p>x</p>
      </ToolWorkspace>,
    );
    expect(screen.queryByRole("navigation", { name: "Páginas" })).not.toBeInTheDocument();
    expect(screen.queryByRole("toolbar", { name: "Página y zoom" })).not.toBeInTheDocument();
  });

  it("fuera de un espacio de trabajo, las piezas se quedan donde están", () => {
    render(
      <div data-testid="here">
        <WorkspaceCenter>
          <p>Centro</p>
        </WorkspaceCenter>
        <WorkspaceAction>
          <button type="button">Acción</button>
        </WorkspaceAction>
      </div>,
    );
    expect(screen.getByTestId("here")).toHaveTextContent("Centro");
    expect(screen.getByTestId("here")).toContainElement(screen.getByRole("button", { name: "Acción" }));
  });
});
