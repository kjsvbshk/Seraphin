//! Auditoría estática de la superficie de seguridad: tauri.conf.json y capabilities/*.json.
#![allow(clippy::unwrap_used)]

use serde_json::Value;
use std::fs;
use std::path::Path;

const FORBIDDEN_PREFIXES: [&str; 5] = ["fs:", "shell:", "http:", "process:", "opener:"];

/// La lista de referencia es el registro de producción. Duplicarla en esta prueba
/// permitió que comandos nuevos se quedaran sin permiso en la versión instalada.
fn registered_commands() -> Vec<&'static str> {
    let (_, handler) = include_str!("../src/lib.rs")
        .split_once("tauri::generate_handler![")
        .expect("registro de comandos Tauri");
    let (entries, _) = handler.split_once(']').expect("fin del registro");
    entries
        .split(',')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|path| path.rsplit_once("::").expect("módulo y comando").1)
        .collect()
}

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn conf() -> Value {
    serde_json::from_str(&fs::read_to_string(root().join("tauri.conf.json")).unwrap()).unwrap()
}

fn capabilities() -> Vec<(String, Value)> {
    fs::read_dir(root().join("capabilities"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| {
            let v = serde_json::from_str(&fs::read_to_string(&p).unwrap()).unwrap();
            (p.file_name().unwrap().to_string_lossy().into_owned(), v)
        })
        .collect()
}

const DIRECTIVES: [&str; 6] = [
    "default-src",
    "img-src",
    "style-src",
    "font-src",
    "script-src",
    "connect-src",
];
const SCHEME_SOURCES: [&str; 4] = ["spdf:", "data:", "blob:", "ipc:"];

/// Lista positiva: solo el puente IPC y el protocolo de páginas (en Windows WebView2 sirve los
/// esquemas propios como `http://<esquema>.localhost`); en dev, además el servidor de Vite.
fn csp_violations(csp: &str, dev: bool) -> Vec<String> {
    let mut origins = vec!["http://ipc.localhost", "http://spdf.localhost"];
    if dev {
        origins.extend(["ws://localhost:1420", "http://localhost:1420"]);
    }
    let mut bad = Vec::new();
    for directive in csp.split(';').map(str::trim).filter(|d| !d.is_empty()) {
        let mut toks = directive.split_whitespace();
        let name = toks.next().unwrap_or_default();
        if !DIRECTIVES.contains(&name) {
            bad.push(format!("directiva {name}"));
        }
        for tok in toks {
            let ok = (tok.starts_with('\'') && tok.ends_with('\''))
                || SCHEME_SOURCES.contains(&tok)
                || origins.contains(&tok);
            if !ok {
                bad.push(format!("{name}: fuente {tok}"));
            }
        }
    }
    bad
}

#[test]
fn csp_checker_rejects_bare_hosts_and_remote_schemes() {
    for evil in [
        "default-src 'self'; img-src 'self' evil.com",
        "default-src 'self'; connect-src cdn.example.org:443",
        "default-src 'self'; connect-src localhost:8080",
        "default-src 'self'; img-src https:",
        "default-src 'self'; img-src http:",
        "default-src *",
        "default-src 'self'; script-src https://cdn.jsdelivr.net",
        "default-src 'self'; connect-src ws://localhost:1420",
        "default-src 'self'; frame-src 'self'",
    ] {
        assert!(!csp_violations(evil, false).is_empty(), "{evil}");
    }
    assert!(csp_violations("default-src 'self'; connect-src ws://localhost:1420", true).is_empty());
}

fn check_csp(csp: &str, dev: bool) {
    let bad = csp_violations(csp, dev);
    assert!(
        bad.is_empty(),
        "CSP con elementos no permitidos {bad:?}: {csp}"
    );
}

#[test]
fn csp_has_no_remote_origins() {
    let c = conf();
    let sec = &c["app"]["security"];
    let csp = sec["csp"].as_str().unwrap();
    check_csp(csp, false);
    check_csp(sec["devCsp"].as_str().unwrap(), true);
    assert!(csp.contains("default-src 'self'"));
    assert!(csp.contains("img-src 'self' spdf: http://spdf.localhost data: blob:"));
    assert!(csp.contains("style-src 'self' 'unsafe-inline'"));
    assert!(csp.contains("font-src 'self'"));
    assert!(!csp.contains("'unsafe-eval'"));
}

#[test]
fn capabilities_have_no_global_fs_shell_http_process() {
    let caps = capabilities();
    assert!(!caps.is_empty());
    for (name, cap) in caps {
        assert!(
            cap.get("remote").is_none(),
            "{name}: no debe haber acceso remoto"
        );
        for perm in cap["permissions"].as_array().unwrap() {
            let (id, scoped) = match perm {
                Value::String(s) => (s.as_str(), false),
                Value::Object(o) => {
                    let allow = o.get("allow").and_then(Value::as_array);
                    let global = allow.is_none_or(|a| {
                        a.is_empty()
                            || a.iter().any(|e| {
                                let p = e.get("path").and_then(Value::as_str).unwrap_or("**");
                                matches!(p, "*" | "**" | "/**" | "**/*")
                            })
                    });
                    (o["identifier"].as_str().unwrap(), !global)
                }
                _ => panic!("permiso inesperado en {name}"),
            };
            for prefix in FORBIDDEN_PREFIXES {
                assert!(
                    !id.starts_with(prefix) || scoped,
                    "{name}: permiso global {id}"
                );
            }
            assert!(
                !id.ends_with(":default"),
                "{name}: usa permisos explícitos, no el conjunto {id}"
            );
        }
    }
}

#[test]
fn main_capability_grants_exactly_own_commands_plus_events() {
    let caps = capabilities();
    let (_, main) = caps
        .iter()
        .find(|(_, c)| c["identifier"] == "main")
        .expect("capability `main`");
    assert_eq!(main["windows"], serde_json::json!(["main"]));
    let perms: Vec<&str> = main["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    let commands = registered_commands();
    assert!(commands.contains(&"session_open"));
    assert_eq!(perms.len(), commands.len() + 3);
    for cmd in commands {
        let id = format!("allow-{}", cmd.replace('_', "-"));
        assert!(perms.contains(&id.as_str()), "falta {id}");
    }
    assert!(perms.contains(&"core:event:allow-listen"));
    assert!(perms.contains(&"core:event:allow-unlisten"));
    // Del plugin de diálogo solo se admite abrir (elegir archivos/carpetas); nada de guardar, mensajes…
    assert!(perms.contains(&"dialog:allow-open"));
    for p in perms {
        assert!(
            p.starts_with("allow-") || p == "dialog:allow-open" || p.starts_with("core:event:"),
            "permiso inesperado {p}"
        );
    }
}

#[test]
fn compiled_permissions_reach_only_the_local_main_window() {
    use tauri::ipc::Origin;

    let mut context: tauri::Context<tauri::Wry> = tauri::generate_context!();
    let acl = context.runtime_authority_mut();
    let remote = Origin::Remote {
        url: "https://example.invalid/".parse().unwrap(),
    };
    for cmd in registered_commands() {
        assert!(
            acl.resolve_access(cmd, "main", "main", &Origin::Local)
                .is_some(),
            "Tauri bloquea {cmd} en la ventana principal"
        );
        assert!(
            acl.resolve_access(cmd, "print-1", "print-1", &Origin::Local)
                .is_none(),
            "la ventana de impresión tiene acceso a {cmd}"
        );
        assert!(
            acl.resolve_access(cmd, "main", "main", &remote).is_none(),
            "un origen remoto tiene acceso a {cmd}"
        );
    }
}

#[test]
fn bundle_ships_pdfium_and_licenses_as_resources() {
    let c = conf();
    let res = c["bundle"]["resources"]
        .as_object()
        .expect("bundle.resources");
    let dests: Vec<&str> = res.values().map(|v| v.as_str().unwrap()).collect();
    assert!(dests.contains(&"pdfium"));
    assert!(dests.contains(&"libheif"));
    assert!(dests.iter().any(|d| d.starts_with("licenses/pdfium")));
}

#[test]
fn bundle_ships_libreoffice_where_locate_soffice_looks() {
    let c = conf();
    let res = c["bundle"]["resources"]
        .as_object()
        .expect("bundle.resources");
    // `locate_soffice(Some(resource_dir))` busca `libreoffice/program/soffice.com`.
    assert_eq!(
        res.get("../../vendor/libreoffice").and_then(Value::as_str),
        Some("libreoffice")
    );
}

#[test]
fn bundle_ships_tesseract_and_its_licenses() {
    let c = conf();
    let res = c["bundle"]["resources"]
        .as_object()
        .expect("bundle.resources");
    let get = |k: &str| res.get(k).and_then(Value::as_str);
    assert_eq!(get("../../vendor/tesseract/bin"), Some("tesseract"));
    assert_eq!(
        get("../../vendor/tesseract/tessdata"),
        Some("tesseract/tessdata")
    );
    assert_eq!(
        get("../../vendor/tesseract/licenses"),
        Some("licenses/tesseract")
    );
}

#[test]
fn bundle_ships_qpdf_and_its_licenses() {
    let c = conf();
    let res = c["bundle"]["resources"]
        .as_object()
        .expect("bundle.resources");
    let get = |k: &str| res.get(k).and_then(Value::as_str);
    assert_eq!(get("../../vendor/qpdf/bin"), Some("qpdf"));
    assert_eq!(get("../../vendor/qpdf/licenses"), Some("licenses/qpdf"));
}

#[test]
fn installer_is_nsis_per_user_and_registers_pdf() {
    let c = conf();
    assert_eq!(c["bundle"]["targets"], serde_json::json!(["nsis"]));
    let assoc = &c["bundle"]["fileAssociations"][0];
    assert_eq!(assoc["ext"], serde_json::json!(["pdf"]));
    assert_eq!(assoc["name"], "Documento PDF");
    assert_eq!(assoc["role"], "Viewer");
    let nsis = &c["bundle"]["windows"]["nsis"];
    assert_eq!(nsis["installMode"], "currentUser");
    let dests: Vec<&str> = c["bundle"]["resources"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(dests.contains(&"licenses/THIRD_PARTY_LICENSES.md"));
    // Licencia propia (GPL-3.0-or-later): viaja con el programa.
    assert!(dests.contains(&"licenses/LICENSE"));
    assert!(dests.contains(&"licenses/libheif"));
}

/// Funciones de WebView2 apagadas en TODA ventana. Las dos de OneAuth son las que importan para
/// la red: sin ellas el proceso navegador entra en silencio con la cuenta de Windows y conecta con
/// Microsoft por una pila HTTP propia, que el proxy inexistente no alcanza (comprobado midiendo).
const OFF_FEATURES: [&str; 5] = [
    "msWebOOUI",
    "msPdfOOUI",
    "msSmartScreenProtection",
    "msOneAuthWAM",
    "msForceOneAuthWAM",
];

/// Comprueba lo que comparten los argumentos de la ventana principal y los de impresión.
fn check_offline_args(args: &str) {
    let lists: Vec<&str> = args
        .split_whitespace()
        .filter_map(|a| a.strip_prefix("--disable-features="))
        .collect();
    // Chromium se queda con una sola aparición del interruptor: otra anularía la lista.
    assert_eq!(lists.len(), 1, "un único --disable-features: {args}");
    let off: Vec<&str> = lists[0].split(',').collect();
    for feature in OFF_FEATURES {
        assert!(off.contains(&feature), "falta {feature}: {args}");
    }
    assert!(
        args.split_whitespace()
            .any(|a| a == "--proxy-server=http://0.0.0.0:1"),
        "falta el proxy inexistente: {args}"
    );
}

/// Solo mira la configuración: no demuestra que WebView2 no abra conexiones (los nombres de las
/// funciones pueden cambiar con una versión nueva del runtime). Eso se mide sobre la app compilada.
#[test]
fn main_window_browser_args_keep_the_webview_offline() {
    let c = conf();
    let args = c["app"]["windows"][0]["additionalBrowserArgs"]
        .as_str()
        .expect("la ventana principal necesita additionalBrowserArgs");
    check_offline_args(args);
    let switches: Vec<&str> = args.split_whitespace().collect();
    for switch in [
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-domain-reliability",
        "--disable-sync",
        "--disable-quic",
        "--no-pings",
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
    ] {
        assert!(switches.contains(&switch), "falta {switch}");
    }
    assert!(args.contains(
        "--host-resolver-rules=\"MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE *.localhost\""
    ));
    // El bucle local debe seguir saltándose el proxy: `tauri dev` carga http://localhost:1420.
    assert!(!args.contains("<-loopback>"));
}

// La impresora WebView2 (y sus argumentos de navegador) solo existe en Windows.
#[cfg(windows)]
#[test]
fn print_window_browser_args_keep_the_webview_offline() {
    check_offline_args(seraphin_pdf_app_lib::print_to_pdf::BROWSER_ARGS);
}

/// Prefijo de las ventanas ocultas de impresión HTML/EPUB (ver `print_to_pdf.rs`).
const PRINT_WINDOW_PREFIX: &str = "print-";

#[test]
fn print_windows_are_in_no_capability() {
    // Ninguna capability puede cubrir `print-<n>` (ni por nombre ni por comodín): esas ventanas
    // cargan HTML no confiable y no deben tener IPC con Rust.
    for (name, cap) in capabilities() {
        assert!(
            cap.get("webviews").is_none(),
            "{name}: no uses `webviews`; limita por ventana"
        );
        for w in cap["windows"].as_array().unwrap() {
            let w = w.as_str().unwrap();
            assert!(!w.contains('*'), "{name}: la ventana «{w}» es un comodín");
            assert!(
                !w.starts_with(PRINT_WINDOW_PREFIX),
                "{name}: la ventana de impresión «{w}» no puede tener permisos"
            );
        }
    }
    // Y la configuración solo declara la ventana principal.
    let c = conf();
    let windows = c["app"]["windows"].as_array().unwrap();
    assert_eq!(windows.len(), 1);
    assert!(
        windows[0]
            .get("label")
            .is_none_or(|l| l == "main" || !l.as_str().unwrap().starts_with(PRINT_WINDOW_PREFIX))
    );
    #[cfg(windows)]
    assert_eq!(
        seraphin_pdf_app_lib::print_to_pdf::PRINT_WINDOW_PREFIX,
        PRINT_WINDOW_PREFIX
    );
}

/// `tauri.macos.conf.json` se fusiona sobre `tauri.conf.json` en macOS (JSON Merge Patch: las
/// listas se sustituyen enteras). Solo puede tocar el paquete: nada de ventanas, CSP ni recursos.
#[test]
fn macos_config_only_changes_the_bundle() {
    let mac: Value =
        serde_json::from_str(&fs::read_to_string(root().join("tauri.macos.conf.json")).unwrap())
            .unwrap();
    let keys: Vec<&str> = mac
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .filter(|k| *k != "$schema")
        .collect();
    assert_eq!(keys, ["bundle"]);
    let bundle = mac["bundle"].as_object().unwrap();
    assert!(
        bundle.get("resources").is_none(),
        "los recursos son comunes"
    );
    assert_eq!(
        mac["bundle"]["targets"],
        serde_json::json!(["app", "dmg"]),
        "en mac no se empaqueta NSIS"
    );
    assert_eq!(mac["bundle"]["macOS"]["signingIdentity"], "-");
    assert_eq!(mac["bundle"]["macOS"]["minimumSystemVersion"], "13.0");
    // La asociación de PDF sigue siendo la misma que en Windows, con el UTI de macOS.
    let base = &conf()["bundle"]["fileAssociations"][0];
    let assoc = &mac["bundle"]["fileAssociations"][0];
    for key in ["ext", "name", "description", "mimeType", "role"] {
        assert_eq!(assoc[key], base[key], "{key}");
    }
    assert_eq!(assoc["contentTypes"][0], "com.adobe.pdf");
    assert_eq!(assoc["rank"], "Alternate");
}
