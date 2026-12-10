//! Integration tests for the CLI, in a throwaway HOME/XDG tree.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lever")
}

struct TempHome {
    dir: std::path::PathBuf,
}

impl TempHome {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "lever-it-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join(".local/share/lever")).unwrap();
        fs::create_dir_all(dir.join(".config")).unwrap();
        fs::create_dir_all(dir.join(".cache")).unwrap();
        fs::create_dir_all(dir.join(".local/state")).unwrap();
        Self { dir }
    }

    fn path(&self, rel: &str) -> std::path::PathBuf {
        self.dir.join(rel)
    }

    fn command(&self) -> Command {
        let mut c = Command::new(bin());
        c.env_clear()
            .env("HOME", &self.dir)
            .env("XDG_CONFIG_HOME", self.path(".config"))
            .env("XDG_DATA_HOME", self.path(".local/share"))
            .env("XDG_CACHE_HOME", self.path(".cache"))
            .env("XDG_STATE_HOME", self.path(".local/state"))
            .env("XDG_RUNTIME_DIR", self.path(".run"))
            .env("LANG", "C")
            .env("PATH", "/usr/bin:/bin");
        c
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn versao_e_lista_vazia() {
    let home = TempHome::new();
    let out = home.command().arg("--version").output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("lever "));

    let out = home.command().args(["list", "--json"]).output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "[]");
}

#[test]
fn prune_respeita_o_prazo_e_limpa_previous_version() {
    let home = TempHome::new();
    let app = home.path("AppImages/X.AppImage");
    fs::create_dir_all(app.parent().unwrap()).unwrap();
    fs::write(&app, b"binario").unwrap();
    let old = home.path("AppImages/X.AppImage.old");
    fs::write(&old, b"anterior").unwrap();

    let old_time = SystemTime::now() - Duration::from_secs(40 * 86_400);
    let file = fs::File::options().write(true).open(&old).unwrap();
    file.set_times(fs::FileTimes::new().set_modified(old_time))
        .unwrap();

    let state = serde_json::json!({
        "apps": [{
            "id": "x",
            "name": "X",
            "version": "2",
            "appimage_path": app.to_string_lossy(),
            "desktop_path": home.path(".local/share/applications/x.desktop").to_string_lossy(),
            "icon_name": "x",
            "icon_path": null,
            "update_info": null,
            "args": [],
            "env": [],
            "signature": null,
            "previous_version": "1",
            "pinned": false
        }]
    });
    fs::write(
        home.path(".local/share/lever/apps.json"),
        serde_json::to_string_pretty(&state).unwrap(),
    )
    .unwrap();

    let out = home.command().args(["prune", "30"]).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("removed 1"));
    assert!(!Path::new(&old).exists(), ".old antigo não foi apagado");

    let state: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(home.path(".local/share/lever/apps.json")).unwrap(),
    )
    .unwrap();
    assert!(state["apps"][0]["previous_version"].is_null());
    assert!(app.exists(), "o AppImage atual não pode ser tocado");
}
