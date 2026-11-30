#![allow(clippy::unwrap_used)]

use sp_office::{locate_soffice, write_profile};

#[test]
fn locate_prefers_the_bundled_copy_in_the_resource_dir() {
    let res = tempfile::tempdir().unwrap();
    let program = res.path().join("libreoffice").join("program");
    std::fs::create_dir_all(&program).unwrap();
    let fake = program.join("soffice.com");
    std::fs::write(&fake, b"").unwrap();
    assert_eq!(locate_soffice(Some(res.path())), Some(fake));
}

#[test]
fn locate_ignores_a_resource_dir_without_libreoffice() {
    let res = tempfile::tempdir().unwrap();
    // Cae al registro o a «Program Files»: nunca devuelve una ruta dentro de `res`.
    let found = locate_soffice(Some(res.path()));
    assert!(found.is_none_or(|p| !p.starts_with(res.path())));
}

#[test]
fn profile_disables_update_checks_and_first_run() {
    let dir = tempfile::tempdir().unwrap();
    write_profile(dir.path()).unwrap();
    let xcu =
        std::fs::read_to_string(dir.path().join("user").join("registrymodifications.xcu")).unwrap();
    assert!(xcu.contains(
        "Job['UpdateCheck']/Arguments\"><prop oor:name=\"AutoCheckEnabled\" oor:op=\"fuse\"><value>false</value>"
    ));
    assert!(xcu.contains("FirstRun"));
    assert!(xcu.contains("MacroSecurityLevel"));
    assert!(xcu.contains(
        "Common/Misc\"><prop oor:name=\"CrashReport\" oor:op=\"fuse\"><value>false</value>"
    ));
}

#[test]
fn profile_sets_link_updates_to_never_in_each_module() {
    let dir = tempfile::tempdir().unwrap();
    write_profile(dir.path()).unwrap();
    let xcu =
        std::fs::read_to_string(dir.path().join("user").join("registrymodifications.xcu")).unwrap();
    // Writer: LinkUpdateModes NEVER = 0 (2 sería «siempre»).
    assert!(xcu.contains(
        "Office.Writer/Content/Update\"><prop oor:name=\"Link\" oor:op=\"fuse\"><value>0</value>"
    ));
    // Calc: ScLkUpdMode NEVER = 1 (0 sería «siempre» y 2 «a demanda»).
    assert!(xcu.contains(
        "Office.Calc/Content/Update\"><prop oor:name=\"Link\" oor:op=\"fuse\"><value>1</value>"
    ));
}
