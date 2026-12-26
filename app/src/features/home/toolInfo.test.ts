import { expect, it } from "vitest";
import { matchesTool } from "./toolInfo";
import { TOOLS } from "./tools";

it.each([
  ["  JUNTAR documentos ", ["merge"]],
  ["reducir tamano", ["compress"]],
  ["tapar datos", ["redact"]],
  ["hacer editable", ["pdf-to-word", "pdf-ocr"]],
  ["foto a documento", ["images-to-pdf"]],
  ["poner contrasena", ["protect"]],
] as const)("encuentra la intención %s sin red", (query, ids) => {
  expect(TOOLS.filter((tool) => matchesTool(tool, query)).map((tool) => tool.id)).toEqual(ids);
});
