//! Perfil de usuario aislado de LibreOffice, uno por tarea.

use sp_core::SpResult;
use std::path::Path;

/// `registrymodifications.xcu` mínimo: sin comprobación de actualizaciones, sin asistente de
/// primer arranque ni «sugerencia del día», sin recuperación de documentos y con las macros
/// bloqueadas (nivel «muy alto»: solo macros firmadas de ubicaciones de confianza). Sin informes
/// de fallos (`CrashReport`): ni se ofrecen a The Document Foundation ni se escriben volcados
/// `*.dmp` en la carpeta `program` (que acabarían en el instalador).
///
/// Sin red: actualización de vínculos desactivada, `BlockUntrustedRefererLinks` y un proxy
/// inservible (127.0.0.1:9) como cinturón y tirantes. Los valores «nunca» NO son el mismo número
/// en Writer y en Calc: Writer `Update/Link` usa `LinkUpdateModes` (NEVER=0, MANUAL=1, AUTO=2) y
/// Calc `ScLkUpdMode` (ALWAYS=0, NEVER=1, ON_DEMAND=2); de ahí Writer 0 y Calc 1.
/// Comprobado con `tests/no_network.rs` (servidor cebo local): con este perfil, ODT y DOCX con
/// imágenes enlazadas remotas, XLSX con `externalLink`, ODS con `table-source`/`cell-range-source`,
/// `=WEBSERVICE` (XLSX, ODS, CSV), campos `INCLUDEPICTURE`/`INCLUDETEXT` (DOCX, RTF) y rutas
/// WebDAV (`\\host@puerto\…`, `file://host@puerto/…`) no abren conexiones. En `--convert-to`
/// LibreOffice 26.8 tampoco las abre con «actualizar siempre» (comprobado a mano), así que estos
/// valores son defensa en profundidad. El importador HTML de Writer SÍ descarga CSS remoto
/// (`<link rel=stylesheet>`) y ningún ajuste del perfil lo evita (el proxy tampoco se aplica a
/// 127.0.0.1), por eso el motor nunca le entrega HTML (ver `sp_convert::looks_like_html`).
/// Vectores sin cubrir: formatos no probados (p. ej. `.hwp`, `.pages`) y fuentes remotas.
const REGISTRY_MODIFICATIONS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry" xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<item oor:path="/org.openoffice.Office.Jobs/Jobs/org.openoffice.Office.Jobs:Job['UpdateCheck']/Arguments"><prop oor:name="AutoCheckEnabled" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Misc"><prop oor:name="FirstRun" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Misc"><prop oor:name="ShowTipOfTheDay" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Misc"><prop oor:name="CrashReport" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Setup/Office"><prop oor:name="ooSetupInstCompleted" oor:op="fuse"><value>true</value></prop></item>
<item oor:path="/org.openoffice.Office.Recovery/RecoveryInfo"><prop oor:name="Enabled" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="MacroSecurityLevel" oor:op="fuse"><value>3</value></prop></item>
<item oor:path="/org.openoffice.Office.Common/Security/Scripting"><prop oor:name="BlockUntrustedRefererLinks" oor:op="fuse"><value>true</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/Content/Update"><prop oor:name="Link" oor:op="fuse"><value>0</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/Content/Update"><prop oor:name="Field" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Writer/Content/Update"><prop oor:name="Chart" oor:op="fuse"><value>false</value></prop></item>
<item oor:path="/org.openoffice.Office.Calc/Content/Update"><prop oor:name="Link" oor:op="fuse"><value>1</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetProxyType" oor:op="fuse"><value>2</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetHTTPProxyName" oor:op="fuse"><value>127.0.0.1</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetHTTPProxyPort" oor:op="fuse"><value>9</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetHTTPSProxyName" oor:op="fuse"><value>127.0.0.1</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetHTTPSProxyPort" oor:op="fuse"><value>9</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetFTPProxyName" oor:op="fuse"><value>127.0.0.1</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetFTPProxyPort" oor:op="fuse"><value>9</value></prop></item>
<item oor:path="/org.openoffice.Inet/Settings"><prop oor:name="ooInetNoProxy" oor:op="fuse"><value>example.invalid</value></prop></item>
</oor:items>
"#;

/// Crea `<dir>/user/registrymodifications.xcu`. `dir` es la raíz del perfil
/// (`-env:UserInstallation=file:///<dir>`).
pub fn write_profile(dir: &Path) -> SpResult<()> {
    let user = dir.join("user");
    std::fs::create_dir_all(&user)?;
    std::fs::write(
        user.join("registrymodifications.xcu"),
        REGISTRY_MODIFICATIONS,
    )?;
    Ok(())
}
