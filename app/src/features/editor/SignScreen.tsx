import { useState } from "react";
import type { Box2, PageSize } from "../../ipc/types";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { Field } from "../../ui/Field";
import { Segmented } from "../../ui/Segmented";
import { DocScreen, Labelled } from "../docops/parts";
import type { PdfItem } from "../organize/store";
import { ImagePicker } from "./fields";
import { EditorActions, EditorCard, EditorGuard, GeometryFields, guardChange, Warning } from "./parts";
import { PhotoSignature } from "./PhotoSignature";
import { imageBox } from "./placing";
import { PAPER, renderTyped, SIGNATURE_FONT, type SignatureImage } from "./signature";
import { SignaturePad } from "./SignaturePad";
import { useEditor, type PlacedItem } from "./store";

type Source = "draw" | "type" | "image";
/** Tinta de la firma (contenido del documento, no de la interfaz). */
const INKS = { black: "#000000", blue: "#1a3a8a" } as const;
type Ink = keyof typeof INKS;
/** Ancho inicial de una firma, en puntos. */
const WIDTH = 150;

/** La firma generada aquí pasa a ser la que se coloca. Su clave es ella misma: viaja una vez. */
function pickSignature(image: SignatureImage, name: string): void {
  useEditor.getState().setStamp({
    key: image.dataUrl,
    dataUrl: image.dataUrl,
    previewUrl: image.dataUrl,
    name,
    width: image.width,
    height: image.height,
  });
}

/** La misma firma, en el mismo sitio, en las páginas donde no esté. */
function repeat(original: PlacedItem, pages: PageSize[]): void {
  const { element } = original;
  if (element.type !== "image") return;
  const { add, items, select } = useEditor.getState();
  const has = new Set(
    items
      .filter((i) => i.element.type === "image" && i.element.stamp.key === element.stamp.key)
      .map((i) => i.page),
  );
  pages.forEach((size, i) => {
    if (has.has(i + 1)) return;
    const at: Box2 = imageBox(element.at, { click: false, centered: false }, element.stamp, element.at.w, size);
    add(i + 1, { ...element, at });
  });
  select(original.id);
}

function SignForm({ item, folder, setFolder }: { item: PdfItem | undefined; folder: string | null; setFolder: (f: string | null) => void }) {
  const [page, setPage] = useState(1);
  const [source, setSource] = useState<Source>("draw");
  const [ink, setInk] = useState<Ink>("black");
  const [name, setName] = useState("");
  const stamp = useEditor((s) => s.stamp);
  const items = useEditor((s) => s.items);
  const selected = useEditor((s) => s.items.find((i) => i.id === s.selectedId));
  const [placing, setPlacing] = useState(stamp !== null);

  // Una firma nueva (o soltada en la ventana) queda lista para colocarla.
  const [seen, setSeen] = useState(stamp);
  if (seen !== stamp) {
    setSeen(stamp);
    setPlacing(stamp !== null);
  }

  // La última imagen elegida del disco: a esa se le puede limpiar el fondo.
  const [photo, setPhoto] = useState<string | null>(null);
  if (stamp?.path && stamp.path !== photo) setPhoto(stamp.path);

  const size: PageSize = item?.pages?.[page - 1] ?? [1, 1];

  return (
    <>
      <Card title="Tu firma">
        <div className="flex flex-col gap-3">
          <Segmented
            label="Origen de la firma"
            value={source}
            onChange={setSource}
            options={[
              { value: "draw", label: "Dibujar" },
              { value: "type", label: "Escribir" },
              { value: "image", label: "Imagen" },
            ]}
          />
          {source !== "image" && (
            <Labelled label="Tinta">
              <Segmented
                label="Tinta"
                value={ink}
                onChange={setInk}
                options={[
                  { value: "black", label: "Negra" },
                  { value: "blue", label: "Azul" },
                ]}
              />
            </Labelled>
          )}
          {source === "draw" && <SignaturePad color={INKS[ink]} onUse={(image) => pickSignature(image, "dibujada")} />}
          {source === "type" && (
            <form
              className="flex flex-col gap-2"
              onSubmit={(e) => {
                e.preventDefault();
                const image = renderTyped(name, INKS[ink]);
                if (image) pickSignature(image, "escrita");
              }}
            >
              <Field label="Tu nombre" maxLength={60} autoComplete="off" spellCheck={false} value={name} onChange={(e) => setName(e.target.value)} />
              {name.trim() && (
                <p aria-hidden="true" className="truncate rounded-md px-3 py-2 text-3xl" style={{ background: PAPER, color: INKS[ink], fontFamily: SIGNATURE_FONT }}>
                  {name}
                </p>
              )}
              <div className="flex justify-end">
                <Button type="submit" disabled={!name.trim()}>
                  Usar esta firma
                </Button>
              </div>
            </form>
          )}
          {source === "image" && <ImagePicker stamp={stamp} />}
          {source === "image" && photo && <PhotoSignature key={photo} path={photo} stamp={stamp} onUse={(image) => pickSignature(image, "de foto")} />}
          {stamp && (
            <div className="flex items-center justify-between gap-3 border-t border-app-line pt-3">
              <span className="flex min-w-0 items-center gap-2 text-xs text-app-muted">
                <img src={stamp.previewUrl} alt="" className="h-10 max-w-40 rounded-sm object-contain" style={{ background: PAPER }} />
                <span className="truncate">Firma elegida: {stamp.name}</span>
              </span>
              <Button aria-pressed={placing} onClick={() => setPlacing((on) => !on)}>
                Colocar la firma
              </Button>
            </div>
          )}
          <Warning>
            La firma es una imagen: no es una firma digital con certificado. Queda debajo de las anotaciones y los campos de formulario
            que ya tenga la página; si uno la tapa, aplana antes el PDF. La firma dibujada o escrita no se guarda para otra vez: al
            firmar se copia a un archivo temporal de este equipo que se borra al cerrar Seraphin.
          </Warning>
        </div>
      </Card>
      <EditorCard
        item={item}
        name={(i) => (i.element.type === "image" ? `Firma ${i.element.stamp.name}` : "Firma")}
        page={page}
        onPage={setPage}
        tool={placing && stamp ? "box" : "select"}
        onCreate={(geometry, how) => {
          if (!stamp || !("at" in geometry)) return undefined;
          setPlacing(false);
          return useEditor.getState().add(page, { type: "image", at: imageBox(geometry.at, how, stamp, WIDTH, size), stamp });
        }}
      />
      <Card title="Firmas colocadas">
        {selected && selected.element.type === "image" && item?.pages ? (
          <div className="flex flex-col gap-3">
            <GeometryFields
              key={selected.id}
              geometry={selected.element}
              page={item.pages[selected.page - 1]}
              resizable
              keepRatio
              onChange={(geometry) => {
                if ("at" in geometry && selected.element.type === "image") {
                  useEditor.getState().update(selected.id, { ...selected.element, at: geometry.at });
                }
              }}
            />
            <div className="flex flex-wrap justify-end gap-2">
              {item.pages.length > 1 && <Button onClick={() => repeat(selected, item.pages ?? [])}>Repetir en todas las páginas</Button>}
              <Button onClick={() => useEditor.getState().remove(selected.id)}>Borrar firma</Button>
            </div>
          </div>
        ) : (
          <p className="text-sm text-app-muted">
            {items.length === 0
              ? "Elige tu firma y haz clic o arrastra sobre la página."
              : `Firmas colocadas: ${items.length}. Elige una sobre la página para cambiarla.`}
          </p>
        )}
      </Card>
      <EditorActions
        op="sign"
        label="Firmar PDF"
        verb="Firmar"
        nothing="Coloca tu firma sobre la página."
        item={item}
        folder={folder}
        setFolder={setFolder}
      />
    </>
  );
}

export function SignScreen() {
  return (
    <>
      <EditorGuard />
      <DocScreen
        list="sign"
        title="Firmar"
        accent="PDF"
        intro="Dibuja, escribe o elige tu firma y ponla en las páginas de una copia del PDF. El original no se modifica."
        guard={guardChange}
      >
        {(props) => <SignForm {...props} />}
      </DocScreen>
    </>
  );
}
