import { useState } from "react";
import { useOrganizeList } from "../organize/parts";
import { EditorGuard } from "./parts";
import { EditorWorkspace } from "./EditorWorkspace";

/** El guardián y el ciclo de vida del documento se mantienen fuera de las herramientas. */
export function EditScreen() {
  const list = useOrganizeList("edit");
  const item = list[0];
  // De qué PDF es lo que se ve. Ajuste durante el render: solo se remonta al dejar uno.
  const [owner, setOwner] = useState({ id: item?.id, key: 0 });
  if (owner.id !== item?.id) setOwner({ id: item?.id, key: owner.id === undefined ? owner.key : owner.key + 1 });
  return (
    <>
      <EditorGuard />
      <EditorWorkspace key={owner.key} item={item} />
    </>
  );
}
