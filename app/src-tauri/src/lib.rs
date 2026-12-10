//! Seraphin PDF: adaptadores Tauri sobre los crates `sp-*`.
//!
//! Decisión sobre PDFium: el actor (`pdf_actor`) posee el `PdfService` de la UI (abrir y
//! renderizar). `ImageEngine` y `ReflowEngine` comparten su propio `Arc<PdfService>` y trabajan
//! en los hilos de la cola de tareas: es sólido porque `sp-pdf` compila `pdfium-render` con `thread_safe`, que
//! serializa todas las llamadas a la DLL con un candado global y hace `PdfService` `Send + Sync`
//! (el compilador lo exige para `ConversionEngine`). Los dos servicios comparten el enlace único
//! a la DLL. La validación de salidas (`PdfInspector`) sí pasa por el actor.

pub mod closing;
pub mod commands;
pub mod docops;
pub mod events;
pub mod instance;
pub mod ocr_commands;
pub mod organize;
pub mod pdf_actor;
#[cfg(windows)]
pub mod print_to_pdf;
#[cfg(target_os = "macos")]
pub mod print_to_pdf_mac;
pub mod protocol;
pub mod signature;
pub mod thumbnail;

use commands::{AppState, PathAllowlist};
use docops::DocopsRunner;
use events::{JOB_EVENT, log_job_event, pump};
use organize::{OrganizeRunner, RoutingRunner};
use pdf_actor::PdfHandle;
#[cfg(any(windows, target_os = "macos"))]
use sp_convert::WebViewEngine;
use sp_convert::{ConvertRunner, ImageEngine, OcrEngine, ReflowEngine, Registry};
use sp_core::{JobEvent, JobQueue};
use sp_ocr::Tesseract;
#[cfg(windows)]
use sp_office::MsOfficeEngine;
use sp_office::{LibreOfficeEngine, locate_soffice};
use sp_pdf::PdfService;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// Tareas simultáneas de la cola.
const JOB_WORKERS: usize = 2;

/// Carpeta de un recurso empaquetado: `<recursos>/<bundled>`; en compilaciones de depuración,
/// si no existe, la copia de `vendor/<dev>` del repositorio.
pub fn resolve_vendor_dir(resource_dir: &Path, bundled: &str, dev: &str) -> PathBuf {
    let packaged = resource_dir.join(bundled);
    if cfg!(debug_assertions) && !packaged.is_dir() {
        let vendor = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor")
            .join(dev);
        if vendor.is_dir() {
            return vendor;
        }
    }
    packaged
}

/// Mantiene vivo el escritor de logs en segundo plano.
struct LogGuard(#[allow(dead_code)] tracing_appender::non_blocking::WorkerGuard);

fn init_logging(app: &tauri::App) {
    let Ok(dir) = app.path().app_log_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let (writer, guard) =
        tracing_appender::non_blocking(tracing_appender::rolling::daily(dir, "seraphin.log"));
    // Solo se registran eventos del ciclo de vida: nunca contenido de documentos ni contraseñas.
    let ok = tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .try_init()
        .is_ok();
    if ok {
        app.manage(LogGuard(guard));
    }
}

/// Prefijos de las carpetas temporales que pueden contener documentos o partes de ellos:
/// páginas renderizadas y texto reconocido (`sp-ocr`, `sp-ocr-pdf`, `sp-reflow`), copias de la
/// entrada y salidas a medias de Office/LibreOffice (`sp-office`), imágenes (`sp-img`,
/// `sp-heic`), entradas de un ZIP (`sp-zip`), HTML/EPUB (`sp-web`), Pages (`sp-pages`) las partes de documentos de Organizar (`sp-organize`) y las copias de Documento
/// (`sp-docops`, que pueden ser copias descifradas) y las firmas generadas en la interfaz
/// (`sp-docops-sig`).
pub const DOCUMENT_TEMP_PREFIXES: [&str; 12] = [
    "sp-ocr",
    "sp-ocr-pdf",
    "sp-reflow",
    "sp-office",
    "sp-img",
    "sp-heic",
    "sp-zip",
    "sp-web",
    "sp-pages",
    "sp-organize",
    "sp-docops",
    signature::PREFIX,
];

/// Borra lo que dejó una ejecución que se cerró o se cayó a medias: en `temp_root`, los
/// temporales con contenido de documentos de procesos que ya no viven; en la carpeta de modelos
/// del usuario, las importaciones interrumpidas. En macOS, antes, los grupos de procesos de motores
/// que esa ejecución dejó vivos.
pub fn sweep_leftovers(temp_root: &Path, tess: &Tesseract) {
    // Primero los procesos (macOS): un motor huérfano puede seguir escribiendo en su temporal.
    sp_core::sweep_orphan_process_groups(temp_root, &sp_core::process_alive);
    sp_core::sweep_stale_workspaces(temp_root, &DOCUMENT_TEMP_PREFIXES, &sp_core::process_alive);
    tess.sweep_stale_imports(&sp_core::process_alive);
}

/// Título y texto (sin detalles técnicos, que van al log) del aviso cuando PDFium no arranca.
pub const STARTUP_ERROR_TITLE: &str = "Seraphin PDF";
pub const STARTUP_ERROR_MESSAGE: &str = "Seraphin PDF no pudo iniciar su motor de PDF y tiene que cerrarse.\n\nReinstala la aplicación para repararlo. Tus archivos no se han tocado.";

/// Muestra un diálogo nativo de error y espera a que se cierre (si no, la app terminaría sin
/// ventana ni explicación). Si el diálogo no puede mostrarse, no espera.
fn show_startup_error(app: &tauri::AppHandle) {
    let (tx, rx) = std::sync::mpsc::channel();
    app.dialog()
        .message(STARTUP_ERROR_MESSAGE)
        .title(STARTUP_ERROR_TITLE)
        .kind(MessageDialogKind::Error)
        .show(move |_| {
            let _ = tx.send(());
        });
    // `Err` también si el hilo del diálogo terminó sin responder (emisor soltado).
    let _ = rx.recv();
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    init_logging(app);
    start(app).inspect_err(|e| {
        tracing::error!(error = %e, "no se pudo iniciar Seraphin PDF");
        show_startup_error(app.handle());
    })
}

fn start(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let resources = app.path().resource_dir()?;
    let pdfium_dir = resolve_vendor_dir(&resources, "pdfium", "pdfium/bin");
    let heif_dir = resolve_vendor_dir(&resources, "libheif", "libheif/bin");

    let pdf = PdfHandle::spawn(&pdfium_dir).inspect_err(|e| {
        tracing::error!(code = ?e.code, detail = ?e.detail, "no se pudo iniciar PDFium");
    })?;
    let engine_pdf = Arc::new(PdfService::new(&pdfium_dir)?);
    let engine_pdf_docops = Arc::clone(&engine_pdf);

    // Tesseract (proceso aparte, ruta fija dentro del paquete): modelos del paquete en
    // `<recursos>/tesseract/tessdata` y los que importa el usuario en `<datos>/tessdata`.
    let tesseract_dir = resolve_vendor_dir(&resources, "tesseract", "tesseract");
    let user_tessdata = ocr_commands::user_tessdata_dir(&app.path().app_data_dir()?);
    let tess = Arc::new(Tesseract::new(&tesseract_dir, user_tessdata));
    // `probe` solo nombra el archivo que falta (sin rutas): se puede registrar.
    match tess.probe() {
        Ok(()) => tracing::info!("Tesseract disponible"),
        Err(why) => tracing::warn!(%why, "Tesseract no disponible"),
    }

    // Fuera del arranque: borrar restos grandes no debe retrasar la ventana.
    let sweeping = Arc::clone(&tess);
    std::thread::spawn(move || sweep_leftovers(&std::env::temp_dir(), &sweeping));

    let mut registry = Registry::new();
    // Motor propio PDF → Office: comparte el `PdfService` de los motores (se clona el `Arc`
    // antes de moverlo a `ImageEngine`). En Automático va por delante de Word/LibreOffice.
    // Con OCR para las páginas escaneadas (si Tesseract falta, sigue funcionando sin OCR).
    // PDF → Word avisa si escribe una fuente que no está instalada (se lee el registro en cada
    // consulta: pocas familias por documento, y así cuenta una fuente recién instalada).
    registry.register(Arc::new(
        ReflowEngine::new(Arc::clone(&engine_pdf))
            .with_ocr(Arc::clone(&tess) as _)
            .with_font_check(Arc::new(|family: &str| {
                sp_office::installed_fonts().has_family(family)
            })),
    ));
    // PDF escaneado → PDF buscable.
    registry.register(Arc::new(OcrEngine::new(
        Arc::clone(&engine_pdf),
        Arc::clone(&tess) as _,
    )));
    registry.register(Arc::new(ImageEngine::with_libheif_dir(
        engine_pdf, &heif_dir,
    )));
    // LibreOffice: copia empaquetada (`<recursos>/libreoffice`; en depuración, la de
    // `vendor/libreoffice`) o instalación del sistema. Si no está, el motor queda registrado
    // pero «no disponible».
    let libreoffice_root = resolve_vendor_dir(&resources, "libreoffice", "libreoffice");
    let soffice = libreoffice_root
        .parent()
        .and_then(|root| locate_soffice(Some(root)));
    tracing::info!(found = soffice.is_some(), "LibreOffice");
    registry.register(Arc::new(LibreOfficeEngine::new(soffice)));
    // HTML y EPUB → PDF con una ventana oculta y sin red (único motor de HTML): WebView2 en
    // Windows, WKWebView en macOS. En otros sistemas el motor no se registra y la interfaz no
    // ofrece esos pares (las capacidades no los incluyen).
    #[cfg(windows)]
    registry.register(Arc::new(WebViewEngine::new(Arc::new(
        print_to_pdf::WebView2Printer::new(app.handle().clone()),
    ))));
    #[cfg(target_os = "macos")]
    registry.register(Arc::new(WebViewEngine::new(Arc::new(
        print_to_pdf_mac::WkWebViewPrinter::new(app.handle().clone()),
    ))));
    // Microsoft Office (solo Windows): solo si está instalado y con licencia activa (el sondeo,
    // que puede tardar unos segundos la primera vez, se guarda en `<config>/office-probe.json`).
    #[cfg(windows)]
    let ms_office = Arc::new(MsOfficeEngine::detect(app.path().app_config_dir().ok()));
    #[cfg(windows)]
    registry.register(Arc::clone(&ms_office) as Arc<dyn sp_convert::ConversionEngine>);
    let sources = Arc::new(RwLock::new(registry.source_formats()));
    let registry = Arc::new(registry);
    // Primer sondeo de motores fuera del arranque: la interfaz no espera a OSPP/Word.
    // Si Office salió «listo» de la caché de otra sesión, se vuelve a mirar solo la licencia
    // (sin conversión de prueba): si caducó, pasa a «sin licencia» y se refresca el registro.
    let probing = Arc::clone(&registry);
    #[cfg(windows)]
    let rechecking = Arc::clone(&ms_office);
    std::thread::spawn(move || {
        probing.refresh();
        #[cfg(windows)]
        if rechecking.recheck_license() {
            tracing::info!("la licencia de Microsoft Office ya no está activa");
            probing.refresh();
        }
    });

    let convert = ConvertRunner::new(Arc::clone(&registry), Arc::new(pdf.clone()));
    // qpdf (proceso aparte, ruta fija dentro del paquete). Si falta, la app arranca y solo las
    // tareas de organizar fallan (`EngineUnavailable`).
    let qpdf_dir = resolve_vendor_dir(&resources, "qpdf", "qpdf/bin");
    let organize = OrganizeRunner::new(&qpdf_dir);
    // Comparte el `PdfService` de los motores: un solo enlace con PDFium.
    let docops = Arc::new(DocopsRunner::new(&qpdf_dir, Arc::clone(&engine_pdf_docops)));
    // Lo usan también `list_form_fields`, `list_annotations` y `page_text_rects`.
    app.manage(Arc::clone(&docops));
    let qpdf_ready = organize.available();
    tracing::info!(found = qpdf_ready, "qpdf");
    let runner = RoutingRunner::new(Arc::new(convert), Arc::new(organize), docops);
    let queue = Arc::new(JobQueue::new(JOB_WORKERS, Arc::new(runner)));
    let allowed = Arc::new(PathAllowlist::default());

    // Suscripción antes de gestionar el estado: ninguna tarea puede encolarse antes.
    let rx = queue.subscribe();
    let handle = app.handle().clone();
    let outputs = Arc::clone(&allowed);
    tauri::async_runtime::spawn(pump(rx, move |ev: JobEvent| {
        log_job_event(&ev);
        if let JobEvent::Done { outcome, .. } = &ev {
            for path in &outcome.outputs {
                outputs.allow_existing(path);
            }
        }
        // Terminada, sus firmas ya se pueden borrar al pasar del tope.
        if let JobEvent::Done { id, .. } | JobEvent::Failed { id, .. } | JobEvent::Cancelled { id } =
            &ev
            && let Some(store) = handle.try_state::<Arc<signature::SignatureStore>>()
        {
            store.release(&id.to_string());
        }
        if let Err(e) = handle.emit(JOB_EVENT, &ev) {
            tracing::warn!(error = %e, "no se pudo emitir el evento de tarea");
        }
    }));

    app.manage(AppState {
        pdf,
        queue,
        registry,
        #[cfg(windows)]
        ms_office,
        sources,
        allowed,
        tess,
        qpdf_ready,
    });
    // Arranque en frío («Abrir con» / doble clic en un PDF): mismos argumentos que una segunda
    // instancia. Se encolan hasta que el frontend pida `take_pending_files`.
    // Si no se puede leer el directorio actual, cwd vacío: Explorer pasa rutas absolutas y las
    // relativas ya no resolverán a nada (nunca se descartan los argumentos por esto).
    let args: Vec<String> = std::env::args().collect();
    let cwd = std::env::current_dir().unwrap_or_default();
    instance::handle_args(app.handle(), &args, &cwd);
    tracing::info!("Seraphin PDF iniciado");
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Debe ser el primer plugin (requisito del propio plugin). La segunda instancia envía sus
        // argumentos a la primera y termina; la primera abre los PDF y se pone al frente.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            instance::handle_args(app, &args, Path::new(&cwd));
            instance::focus_main(app);
        }))
        .manage(instance::PendingFiles::default())
        // Cerrar con cambios sin aplicar pregunta antes (`closing`).
        .manage(closing::UnsavedChanges::default())
        .on_window_event(closing::on_window_event)
        .manage(Arc::new(signature::SignatureStore::new(
            std::env::temp_dir(),
        )))
        // Solo se usa desde Rust (`open_path`, `reveal_in_folder`); ninguna capability lo expone al frontend.
        .plugin(tauri_plugin_opener::init())
        // Solo el selector de archivos/carpetas (`dialog:allow-open`); las rutas elegidas se validan igual en Rust.
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("spdf", |ctx, request, responder| {
            let pdf = ctx
                .app_handle()
                .try_state::<AppState>()
                .map(|s| s.pdf.clone());
            protocol::handle_spdf(ctx, request, responder, pdf);
        })
        .setup(setup)
        .invoke_handler(tauri::generate_handler![
            commands::open_document,
            commands::close_document,
            commands::page_text,
            commands::page_blocks,
            commands::submit_job,
            commands::cancel_job,
            commands::reveal_in_folder,
            commands::open_path,
            commands::image_thumbnail,
            commands::get_capabilities,
            commands::refresh_engines,
            ocr_commands::text_status,
            ocr_commands::ocr_languages,
            ocr_commands::import_ocr_language,
            ocr_commands::remove_ocr_language,
            instance::take_pending_files,
            signature::save_signature_image,
            signature::clean_signature_photo,
            docops::list_form_fields,
            docops::list_annotations,
            docops::page_text_rects,
            closing::set_unsaved_changes,
            closing::close_discarding_changes,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
            // Al salir no se sueltan los estados: las firmas temporales se borran aquí.
            if let tauri::RunEvent::Exit = event
                && let Some(store) = app.try_state::<Arc<signature::SignatureStore>>()
            {
                store.clear();
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_error_is_spanish_and_has_no_technical_detail() {
        assert!(STARTUP_ERROR_MESSAGE.contains("Reinstala"));
        assert!(!STARTUP_ERROR_MESSAGE.to_lowercase().contains("dll"));
    }
}
