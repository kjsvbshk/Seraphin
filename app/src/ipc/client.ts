import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  Capabilities,
  DocInfo,
  EditableText,
  ErrorCode,
  ExistingAnnotation,
  FormField,
  JobEvent,
  JobSpec,
  OcrLanguage,
  PendingOpen,
  SelectableText,
  SpErrorPayload,
  TextLines,
  TextStatus,
} from "./types";

/** Error de dominio devuelto por Rust; `message` está en español y es apto para mostrar. */
export class SpError extends Error {
  readonly code: ErrorCode;
  readonly detail: string | null;
  /** `detail` es apto para mostrar (lo marcó Rust con `with_user_detail`). */
  readonly userDetail: boolean;
  readonly engine?: string;

  constructor(payload: SpErrorPayload) {
    super(payload.message);
    this.name = "SpError";
    this.code = payload.code;
    this.detail = payload.detail ?? null;
    this.userDetail = payload.user_detail === true;
    this.engine = payload.engine;
  }
}

function isPayload(e: unknown): e is SpErrorPayload {
  return (
    typeof e === "object" &&
    e !== null &&
    typeof (e as { code?: unknown }).code === "string" &&
    typeof (e as { message?: unknown }).message === "string"
  );
}

function toSpError(e: unknown): SpError {
  if (e instanceof SpError) return e;
  if (isPayload(e)) return new SpError(e);
  return new SpError({
    code: "io",
    message: "No se pudo completar la operación.",
    detail: typeof e === "string" ? e : e instanceof Error ? e.message : null,
  });
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw toSpError(e);
  }
}

export function openDocument(path: string, password?: string): Promise<DocInfo> {
  return call("open_document", { path, password: password ?? null });
}

export function closeDocument(docId: string): Promise<void> {
  return call("close_document", { docId });
}

/** El texto seleccionable de la página `page` (desde 0) de un documento abierto. */
export function pageText(docId: string, page: number): Promise<SelectableText> {
  return call("page_text", { docId, page });
}

/** Los párrafos editables de la página `page` (desde 0) de un documento abierto. */
export function pageBlocks(docId: string, page: number): Promise<EditableText> {
  return call("page_blocks", { docId, page });
}

export interface SessionCursor {
  session: string;
  revision: string;
  handle: string;
  name: string;
  busy: boolean;
  dirty: boolean;
  can_undo: boolean;
  can_redo: boolean;
}

const identity = ({ session, revision }: SessionCursor) => ({ session, revision });

export const sessionOpen = (path: string) => call<SessionCursor>("session_open", { path });
/** La sesión que Rust conserva abierta (p. ej. tras recargar la interfaz); `null` si no hay. */
export const sessionCurrent = () => call<SessionCursor | null>("session_current");
export const sessionStatus = (session: string) => call<SessionCursor>("session_status", { session });
export const sessionUndo = (cursor: SessionCursor) => call<SessionCursor>("session_undo", identity(cursor));
export const sessionRedo = (cursor: SessionCursor) => call<SessionCursor>("session_redo", identity(cursor));
export const sessionApply = (cursor: SessionCursor, spec: JobSpec) =>
  call<string>("session_apply", { ...identity(cursor), spec });
export const sessionFinalize = (cursor: SessionCursor, folder: string) =>
  call<string>("session_finalize", { ...identity(cursor), folder });
export const sessionClose = (cursor: SessionCursor, discard: boolean) =>
  call<void>("session_close", { ...identity(cursor), discard });

export function submitJob(spec: JobSpec): Promise<string> {
  return call("submit_job", { spec });
}

export function cancelJob(id: string): Promise<void> {
  return call("cancel_job", { id });
}

export function revealInFolder(path: string): Promise<void> {
  return call("reveal_in_folder", { path });
}

export function openPath(path: string): Promise<void> {
  return call("open_path", { path });
}

/** Miniatura PNG (`data:` URL) de una imagen; falla con `unsupported` para formatos sin vista previa (HEIC). */
export function imageThumbnail(path: string, maxPx: number): Promise<string> {
  return call("image_thumbnail", { path, maxPx });
}

/**
 * Guarda en un temporal de la app la firma generada aquí (PNG en base64, sin el prefijo `data:`)
 * y devuelve su ruta, para mandarla como imagen de la tarea.
 */
export function saveSignatureImage(pngBase64: string): Promise<string> {
  return call("save_signature_image", { pngBase64 });
}

/** La firma sacada de una foto: un PNG transparente como `data:` URL y sus medidas. */
export interface CleanedPhoto {
  data_url: string;
  width: number;
  height: number;
}

/**
 * Deja solo el trazo de la foto de una firma (PNG o JPEG del disco). `sensitivity`, de 0 a 100:
 * cuanto más, más trazos tenues se conservan. La foto no se modifica.
 */
export function cleanSignaturePhoto(path: string, sensitivity: number, ink: "original" | "black" | "blue"): Promise<CleanedPhoto> {
  return call("clean_signature_photo", { path, sensitivity, ink });
}

/** Los campos del formulario de un PDF, con lo que tienen. Falla con `password` si está protegido. */
export function listFormFields(path: string, password: string | null = null): Promise<FormField[]> {
  return call("list_form_fields", { path, password });
}

/** Las anotaciones de un PDF que se pueden quitar. Falla con `password` si está protegido. */
export function listAnnotations(path: string, password: string | null = null): Promise<ExistingAnnotation[]> {
  return call("list_annotations", { path, password });
}

/** Dónde está el texto de la página `page` (desde 1): líneas de palabras, sin el texto. */
export function pageTextRects(path: string, page: number, password: string | null = null): Promise<TextLines> {
  return call("page_text_rects", { path, password, page });
}

/** Formatos de origen/destino y disponibilidad de cada par de conversión. */
export function getCapabilities(): Promise<Capabilities> {
  return call("get_capabilities");
}

/** Autoriza o revoca Microsoft Office hasta que termine el proceso. */
export function setOfficeAccess(enabled: boolean): Promise<Capabilities> {
  return call("set_office_access", { enabled });
}

/** Vuelve a detectar los motores habilitados y devuelve las capacidades nuevas. */
export function refreshEngines(): Promise<Capabilities> {
  return call("refresh_engines");
}

/** Qué páginas de un PDF no tienen texto útil (candidatas a OCR). Falla con `password` si está protegido. */
export function textStatus(path: string, password: string | null = null): Promise<TextStatus> {
  return call("text_status", { path, password });
}

/** Los 17 idiomas de OCR y de dónde sale el modelo de cada uno. */
export function ocrLanguages(): Promise<OcrLanguage[]> {
  return call("ocr_languages");
}

/** Importa el modelo de un idioma desde un `.traineddata`; devuelve los idiomas actualizados. */
export function importOcrLanguage(path: string): Promise<OcrLanguage[]> {
  return call("import_ocr_language", { path });
}

/** Quita un idioma importado (los incluidos no se pueden quitar); devuelve los idiomas actualizados. */
export function removeOcrLanguage(code: string): Promise<OcrLanguage[]> {
  return call("remove_ocr_language", { code });
}

/** Suscribe a los eventos de tareas; devuelve la función para cancelar la suscripción. */
export function onJobEvent(handler: (e: JobEvent) => void): Promise<UnlistenFn> {
  return listen<JobEvent>("job://event", (event) => handler(event.payload));
}

/**
 * URL de una página renderizada (PNG) por el protocolo `spdf`. En Windows, WebView2 sirve los
 * esquemas propios como `http://<esquema>.localhost` (la CSP lo permite en `img-src`).
 */
export function pageUrl(docId: string, index: number, widthPx: number): string {
  return `http://spdf.localhost/page/${docId}/${index}?w=${Math.round(widthPx)}`;
}

/**
 * Archivos y avisos con los que se lanzó la app (arranque en frío); llamar cuando ya se escuchan
 * `app://open-files` y `app://open-notice`.
 */
export function takePendingFiles(): Promise<PendingOpen> {
  return call("take_pending_files");
}

/** Avisos para el usuario al abrir archivos desde fuera (p. ej. «No se pueden abrir archivos de red.»). */
export function onOpenNotice(handler: (notice: string) => void): Promise<UnlistenFn> {
  return listen<string>("app://open-notice", (event) => handler(event.payload));
}

/** PDF pedidos desde fuera (doble clic, «Abrir con», segunda instancia); rutas ya validadas por Rust. */
export function onOpenFiles(handler: (paths: string[]) => void): Promise<UnlistenFn> {
  return listen<string[]>("app://open-files", (event) => handler(event.payload));
}

/** Si la pantalla a la vista tiene cambios sin aplicar: con ellos, cerrar la ventana pregunta antes. */
export function setUnsavedChanges(unsaved: boolean): Promise<void> {
  return call("set_unsaved_changes", { unsaved });
}

/** Cierra la ventana sin conservar los cambios (el usuario ya lo confirmó). */
export function closeDiscardingChanges(): Promise<void> {
  return call("close_discarding_changes");
}

/** Se pidió cerrar la ventana con cambios sin aplicar: Rust la ha dejado abierta. */
export function onCloseRequested(handler: () => void): Promise<UnlistenFn> {
  return listen<null>("app://close-requested", () => handler());
}
