//! Dados que um AppImage deixa fora da pasta dele: config, cache, estado,
//! autostart e entradas de desktop que apontam para o arquivo.
//!
//! A remoção só toca em filhos diretos das pastas XDG com nome igual a uma das
//! formas do app (id ou nome, sem diferenciar maiúsculas). Tudo que será
//! apagado é mostrado antes, no diálogo de confirmação.

use crate::state::AppRecord;
use std::path::{Path, PathBuf};

fn home() -> PathBuf {
    crate::install::home()
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(fallback))
}

pub fn roots() -> Vec<PathBuf> {
    vec![
        xdg("XDG_CONFIG_HOME", ".config"),
        xdg("XDG_DATA_HOME", ".local/share"),
        xdg("XDG_CACHE_HOME", ".cache"),
        xdg("XDG_STATE_HOME", ".local/state"),
    ]
}

fn autostart_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("autostart")
}

fn applications_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("applications")
}

pub fn variants(rec: &AppRecord) -> Vec<String> {
    let mut out = vec![
        rec.id.clone(),
        rec.name.clone(),
        rec.name.to_lowercase(),
        rec.name.to_lowercase().replace(' ', "-"),
    ];
    out.retain(|s| !s.trim().is_empty());
    out.sort();
    out.dedup();
    out
}

fn matches(name: &str, variants: &[String]) -> bool {
    let name = name.to_lowercase();
    variants.iter().any(|v| v.to_lowercase() == name)
}

/// Pastas de dados do app, filhos diretos das raízes XDG.
pub fn candidates(rec: &AppRecord) -> Vec<PathBuf> {
    let variants = variants(rec);
    let mut out = Vec::new();
    for root in roots() {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if matches(&name.to_string_lossy(), &variants) {
                out.push(entry.path());
            }
        }
    }
    out
}

fn exec_points_to(raw: &str, appimage: &str) -> bool {
    raw.lines()
        .filter_map(|l| l.strip_prefix("Exec="))
        .flat_map(|l| l.split_whitespace())
        .map(|t| t.trim_matches('"'))
        .any(|t| t == appimage)
}

/// Entradas de autostart ou de aplicativos que apontam para o AppImage.
pub fn extra_files(rec: &AppRecord) -> Vec<PathBuf> {
    let own = Path::new(&rec.desktop_path);
    let mut out = Vec::new();
    for dir in [applications_dir(), autostart_dir()] {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path == own || path.extension().is_none_or(|ext| ext != "desktop") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            if exec_points_to(&raw, &rec.appimage_path) {
                out.push(path);
            }
        }
    }
    out
}

/// Tudo que a caixa "apagar todos os dados" vai remover, para mostrar antes.
pub fn preview(rec: &AppRecord) -> Vec<PathBuf> {
    let mut out = candidates(rec);
    out.extend(extra_files(rec));
    out.sort();
    out.dedup();
    out
}

fn reserved(p: &Path) -> bool {
    let home = home();
    [
        home.join(".config/lever"),
        home.join(".local/share/lever"),
        home.join(".cache/lever"),
        home.join(".local/state/lever"),
    ]
    .iter()
    .any(|own| own == p)
}

fn allowed(p: &Path) -> bool {
    let Some(parent) = p.parent() else {
        return false;
    };
    !reserved(p)
        && (roots().iter().any(|root| parent == root)
            || parent == autostart_dir()
            || parent == applications_dir())
}

/// Remove os dados. Devolve o que saiu do disco.
pub fn purge(rec: &AppRecord) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    for path in preview(rec) {
        if !allowed(&path) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let ok = if meta.is_dir() && !meta.file_type().is_symlink() {
            std::fs::remove_dir_all(&path).is_ok()
        } else {
            std::fs::remove_file(&path).is_ok()
        };
        if ok {
            removed.push(path);
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, name: &str, appimage: &str) -> AppRecord {
        AppRecord {
            id: id.into(),
            name: name.into(),
            version: "1".into(),
            appimage_path: appimage.into(),
            desktop_path: "/tmp/x.desktop".into(),
            icon_name: id.into(),
            icon_path: None,
            update_info: None,
            args: vec![],
            env: vec![],
            signature: None,
            previous_version: None,
        }
    }

    #[test]
    fn aceita_id_e_formas_do_nome() {
        let r = rec("ai.storyteller.anicraft", "AniCraft", "/apps/x.AppImage");
        let v = variants(&r);
        assert!(matches("anicraft", &v));
        assert!(matches("AniCraft", &v));
        assert!(matches("ai.storyteller.anicraft", &v));
        assert!(!matches("anicraft-extra", &v));
        assert!(!matches("craft", &v));
    }

    #[test]
    fn nome_com_espaco_vira_hifen() {
        let r = rec("x", "ArtCraft Launcher", "/apps/x.AppImage");
        let v = variants(&r);
        assert!(matches("artcraft-launcher", &v));
    }

    #[test]
    fn nunca_apaga_o_estado_do_lever() {
        let home = home();
        assert!(reserved(&home.join(".local/share/lever")));
        assert!(!reserved(&home.join(".local/share/anicraft")));
    }

    #[test]
    fn exec_tem_que_apontar_para_o_appimage() {
        let path = "/home/u/AppImages/x.AppImage";
        assert!(exec_points_to(
            "Exec=/home/u/AppImages/x.AppImage %U",
            path
        ));
        assert!(exec_points_to("Exec=env A=1 \"/home/u/AppImages/x.AppImage\"", path));
        assert!(!exec_points_to("Exec=/home/u/AppImages/y.AppImage", path));
    }
}
