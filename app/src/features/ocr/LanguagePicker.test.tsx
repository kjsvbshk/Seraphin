import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

vi.mock("../../ipc/client", () => ({
  ocrLanguages: vi.fn(),
  importOcrLanguage: vi.fn(),
  removeOcrLanguage: vi.fn(),
}));

import { ocrLanguages, removeOcrLanguage } from "../../ipc/client";
import type { OcrLanguage } from "../../ipc/types";
import { useSettings } from "../convert/settings";
import { LanguagePicker } from "./LanguagePicker";
import { effectiveLangs, useOcrLanguages } from "./store";

const LIST: OcrLanguage[] = [
  { code: "spa", name: "Español", source: "bundled" },
  { code: "eng", name: "Inglés", source: "bundled" },
  { code: "fra", name: "Francés", source: "user" },
  { code: "deu", name: "Alemán", source: "user" },
  { code: "ita", name: "Italiano", source: "missing" },
];

beforeEach(() => {
  vi.mocked(ocrLanguages).mockReset();
  vi.mocked(ocrLanguages).mockResolvedValue(LIST);
  useOcrLanguages.setState({ languages: null, loading: false, failed: false });
});
afterEach(cleanup);

describe("LanguagePicker", () => {
  it("muestra solo los idiomas instalados, con casillas con etiqueta", async () => {
    render(<LanguagePicker value={["spa", "eng"]} onChange={() => undefined} />);
    expect(await screen.findByRole("checkbox", { name: "Español" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Inglés" })).toBeChecked();
    expect(screen.getByRole("checkbox", { name: "Francés" })).not.toBeChecked();
    expect(screen.queryByRole("checkbox", { name: "Italiano" })).toBeNull();
  });

  it("no permite quedarse con 0 idiomas", async () => {
    const onChange = vi.fn();
    render(<LanguagePicker value={["spa"]} onChange={onChange} />);
    const spa = await screen.findByRole("checkbox", { name: "Español" });
    expect(spa).toBeDisabled();
    fireEvent.click(spa);
    expect(onChange).not.toHaveBeenCalled();
  });

  it("no permite elegir 4 idiomas", async () => {
    const onChange = vi.fn();
    render(<LanguagePicker value={["spa", "eng", "fra"]} onChange={onChange} />);
    const deu = await screen.findByRole("checkbox", { name: "Alemán" });
    expect(deu).toBeDisabled();
    fireEvent.click(deu);
    expect(onChange).not.toHaveBeenCalled();
    // Quitar uno sí se puede.
    fireEvent.click(screen.getByRole("checkbox", { name: "Francés" }));
    expect(onChange).toHaveBeenCalledWith(["spa", "eng"]);
  });

  it("añadir un idioma lo agrega a la selección", async () => {
    const onChange = vi.fn();
    render(<LanguagePicker value={["spa"]} onChange={onChange} />);
    fireEvent.click(await screen.findByRole("checkbox", { name: "Inglés" }));
    expect(onChange).toHaveBeenCalledWith(["spa", "eng"]);
  });

  it("un idioma guardado que ya no está instalado se quita de la selección (al cargar la lista)", async () => {
    useSettings.setState({ ocrLangs: ["spa", "ita"] });
    const onChange = vi.fn();
    render(<LanguagePicker value={["spa", "ita"]} onChange={onChange} />);
    await waitFor(() => expect(useSettings.getState().ocrLangs).toEqual(["spa"]));
    // El selector no escribe nada por su cuenta; solo muestra lo instalado.
    expect(onChange).not.toHaveBeenCalled();
    expect(screen.getByRole("checkbox", { name: "Español" })).toBeChecked();
  });

  it("al quitar un idioma desde la lista se quita también de la selección guardada", async () => {
    vi.mocked(removeOcrLanguage).mockResolvedValue(LIST.map((l) => (l.code === "fra" ? { ...l, source: "missing" as const } : l)));
    useSettings.setState({ ocrLangs: ["spa", "fra"] });
    await useOcrLanguages.getState().load();
    expect(useSettings.getState().ocrLangs).toEqual(["spa", "fra"]);
    await useOcrLanguages.getState().remove("fra");
    expect(useSettings.getState().ocrLangs).toEqual(["spa"]);
  });

  it("si la lista no carga, ofrece «Reintentar» y recupera la lista", async () => {
    vi.mocked(ocrLanguages).mockRejectedValueOnce(new Error("x"));
    render(<LanguagePicker value={["spa"]} onChange={() => undefined} />);
    fireEvent.click(await screen.findByRole("button", { name: "Reintentar" }));
    expect(await screen.findByRole("checkbox", { name: "Español" })).toBeInTheDocument();
  });

  it("si no queda ninguno instalado de los guardados, vuelve a los de por defecto instalados", () => {
    expect(effectiveLangs(["ita"], LIST)).toEqual(["spa", "eng"]);
    expect(effectiveLangs(["spa", "ita", "fra"], LIST)).toEqual(["spa", "fra"]);
    // Sin lista cargada no se toca nada.
    expect(effectiveLangs(["ita"], null)).toEqual(["ita"]);
  });

  it("si la lista no carga, avisa y no rompe", async () => {
    vi.mocked(ocrLanguages).mockRejectedValue(new Error("x"));
    render(<LanguagePicker value={["spa"]} onChange={() => undefined} />);
    expect(await screen.findByRole("alert")).toHaveTextContent("No se pudieron cargar los idiomas");
  });
});
