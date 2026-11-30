import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { Button } from "./Button";
import { Field } from "./Field";
import { Segmented } from "./Segmented";
import { Switch } from "./Switch";
import { Tabs } from "./Tabs";

afterEach(cleanup);

const ring = "focus-visible:shadow-[inset_0_0_0_1px_var(--color-brand-wine-hi)]";

describe("foco visible", () => {
  it("Segmented y Tabs (pestaña y cierre) tienen anillo de foco", () => {
    render(
      <>
        <Segmented label="Modo" options={[{ value: "a", label: "A" }]} value="a" onChange={() => {}} />
        <Tabs items={[{ id: "1", label: "Doc" }]} activeId="1" onSelect={() => {}} onClose={() => {}} panelId="p" />
      </>,
    );
    expect(screen.getByRole("radio", { name: "A" }).className).toContain(ring);
    expect(screen.getByRole("tab", { name: "Doc" }).className).toContain(ring);
    expect(screen.getByRole("button", { name: /Cerrar pestaña/ }).className).toContain(ring);
    expect(screen.getByRole("tab", { name: "Doc" }).getAttribute("aria-controls")).toBe("p");
  });

  it("Button, Switch y Field tienen foco visible", () => {
    render(
      <>
        <Button>Ok</Button>
        <Switch checked={false} onChange={() => {}} label="Sw" />
        <Field label="Campo" />
      </>,
    );
    expect(screen.getByRole("button", { name: "Ok" }).className).toContain(ring);
    expect(screen.getByRole("switch").className).toContain(ring);
    expect(screen.getByLabelText("Campo").className).toContain("focus:border-brand-wine-hi");
  });
});
