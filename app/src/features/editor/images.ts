import { imageThumbnail } from "../../ipc/client";

/** Vista previa de una imagen del disco y sus proporciones (las de la miniatura). */
export async function loadImage(path: string): Promise<{ url: string; width: number; height: number }> {
  const url = await imageThumbnail(path, 512);
  const image = new Image();
  image.src = url;
  await image.decode();
  return { url, width: image.naturalWidth, height: image.naturalHeight };
}
