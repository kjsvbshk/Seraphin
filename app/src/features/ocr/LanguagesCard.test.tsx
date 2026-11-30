import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";

vi.mock("../../ipc/native", () => ({ pickTraineddata: vi.fn() }));
vi.mock("../../ipc/client", () => ({
  ocrLanguages: vi.fn(),
  importOcrLanguage: vi.fn(),
  removeOcrLanguage: vi.fn(),
}));

import { importOcrLanguage, ocrLanguages, removeOcrLanguage } from "../../ipc/client";
import { pickTraineddata } from "../../ipc/native";
import type { OcrLanguage } from "../../ipc/types";
import { LanguagesCard } from "./LanguagesCard";
import { useOcrLanguages } from "./store";

const CODES = ["dan", "deu", "eng", "spa", "fra", "ita", "jpn", "kor", "nld", "pol", "por", "rus", "swe", "tur", "nor", "chi_sim", "chi_tra"];
function list(over: Record<string, OcrLanguage["source"]> = {}): OcrLanguage[] {
  return CODES.map((code) => ({
    code,
    name: `Idioma ${code}`,
    source: over[code] ?? (code === "eng" || code === "spa" ? "bundled" : "missing"),
  }));
}

beforeEach(() => {
  vi.mocked(ocrLanguages).mockReset().mockResolvedValue(list({ fra: "user" }));
  vi.mocked(importOcrLanguage).mockReset();
  vi.mocked(removeOcrLanguage).mockReset();
  vi.mocked(pickTraineddata).mockReset();
  useOcrLanguages.setState({ languages: null, loading: false, failed: false });
});
afterEach(cleanup);

describe("LanguagesCard", () => {
  it("lista los 17 idiomas con su estado", async () => {
    render(<LanguagesCard />);
    const items = await screen.findAllByRole("listitem");
    expect(items).toHaveLength(17);
    const row = (code: string) => items.find((i) => i.textContent?.includes(`Idioma ${code}`))!;
    expect(within(row("spa")).getByText("Incluido")).toBeInTheDocument();
    expect(within(row("fra")).getByText("Instalado")).toBeInTheDocument();
    expect(within(row("deu")).getByText("No instalado")).toBeInTheDocument();
  });

  it("«Quitar» solo aparece en los instalados por el usuario", async () => {
    render(<LanguagesCard />);
    await screen.findAllByRole("listitem");
    expect(screen.getAllByRole("button", { name: /^Quitar/ })).toHaveLength(1);
    expect(screen.getByRole("button", { name: "Quitar Idioma fra" })).toBeInTheDocument();
  });

  it("explica cómo conseguir un idioma sin conectarse a internet", async () => {
    render(<LanguagesCard />);
    expect(
      await screen.findByText(
        "Descarga el archivo <código>.traineddata (tessdata_fast) en otro momento y elígelo aquí. Seraphin no se conecta a internet.",
      ),
    ).toBeInTheDocument();
  });

  it("«Añadir idioma…» importa el archivo elegido y refresca la lista", async () => {
    vi.mocked(pickTraineddata).mockResolvedValue(String.raw`C:\d\deu.traineddata`);
    vi.mocked(importOcrLanguage).mockResolvedValue(list({ fra: "user", deu: "user" }));
    render(<LanguagesCard />);
    await screen.findAllByRole("listitem");
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Añadir idioma…" }));
    });
    expect(importOcrLanguage).toHaveBeenCalledWith(String.raw`C:\d\deu.traineddata`);
    expect(screen.getAllByRole("button", { name: /^Quitar/ })).toHaveLength(2);
  });

  it("mientras se importa un idioma, «Quitar» y «Añadir idioma…» están deshabilitados", async () => {
    let done: (l: OcrLanguage[]) => void = () => undefined;
    vi.mocked(pickTraineddata).mockResolvedValue("deu.traineddata");
    vi.mocked(importOcrLanguage).mockReturnValue(new Promise((r) => (done = r)));
    render(<LanguagesCard />);
    await screen.findAllByRole("listitem");
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Añadir idioma…" }));
    });
    expect(screen.getByRole("button", { name: "Añadir idioma…" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Quitar Idioma fra" })).toBeDisabled();
    await act(async () => done(list({ fra: "user", deu: "user" })));
    expect(screen.getByRole("button", { name: "Añadir idioma…" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Quitar Idioma fra" })).toBeEnabled();
    expect(document.body.textContent).not.toMatch(/verificad/i);
  });

  it("cancelar el selector no importa nada", async () => {
    vi.mocked(pickTraineddata).mockResolvedValue(null);
    render(<LanguagesCard />);
    await screen.findAllByRole("listitem");
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Añadir idioma…" }));
    });
    expect(importOcrLanguage).not.toHaveBeenCalled();
  });

  it("si la importación falla, muestra el motivo", async () => {
    vi.mocked(pickTraineddata).mockResolvedValue("x.traineddata");
    vi.mocked(importOcrLanguage).mockRejectedValue({ code: "unsupported", message: "Idioma no válido.", detail: null });
    render(<LanguagesCard />);
    await screen.findAllByRole("listitem");
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Añadir idioma…" }));
    });
    expect(screen.getByRole("alert")).toHaveTextContent("Idioma no válido.");
  });

  it("«Quitar» elimina el idioma y refresca", async () => {
    vi.mocked(removeOcrLanguage).mockResolvedValue(list());
    render(<LanguagesCard />);
    await screen.findAllByRole("listitem");
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Quitar Idioma fra" }));
    });
    expect(removeOcrLanguage).toHaveBeenCalledWith("fra");
    expect(screen.queryAllByRole("button", { name: /^Quitar/ })).toHaveLength(0);
  });
});
