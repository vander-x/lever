//! Integração/desintegração no sistema de arquivos do usuário.

use crate::appimage;
use crate::desktop;
use crate::settings::Settings;
use crate::state::AppRecord;
use anyhow::{Context, Result, bail};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").expect("HOME não definido"))
}

/// Base XDG com fallback para `$HOME`, como manda a spec (valor relativo é
/// ignorado). Centraliza os caminhos que antes eram escritos à mão em oito
/// arquivos e ignoravam `XDG_*_HOME`.
fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

pub fn config_home() -> PathBuf {
    xdg_dir("XDG_CONFIG_HOME", ".config")
}

pub fn data_home() -> PathBuf {
    xdg_dir("XDG_DATA_HOME", ".local/share")
}

pub fn cache_home() -> PathBuf {
    xdg_dir("XDG_CACHE_HOME", ".cache")
}

pub fn state_home() -> PathBuf {
    xdg_dir("XDG_STATE_HOME", ".local/state")
}

/// Escrita atômica: um crash no meio não deixa JSON pela metade. O tmp fica no
/// mesmo diretório para o rename ser atômico.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "lever".into());
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    fs::write(&tmp, bytes)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("gravar {}", path.display()));
    }
    Ok(())
}

pub fn desktop_dir() -> PathBuf {
    data_home().join("applications")
}

pub fn icon_root() -> PathBuf {
    data_home().join("icons/hicolor")
}

fn icon_dir_for(ext: &str) -> PathBuf {
    if ext == "svg" {
        icon_root().join("scalable/apps")
    } else {
        icon_root().join("256x256/apps")
    }
}

/// Move (ou copia) preservando o bit de execução.
fn install_file(from: &Path, to: &Path, move_it: bool) -> Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    if move_it {
        match fs::rename(from, to) {
            Ok(()) => {}
            Err(_) => {
                // sistemas de arquivos diferentes: copia e remove
                fs::copy(from, to)?;
                let _ = fs::remove_file(from);
            }
        }
    } else {
        fs::copy(from, to)?;
    }
    fs::set_permissions(to, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

pub fn integrate(path: &Path, cfg: &Settings) -> Result<AppRecord> {
    if !path.exists() {
        bail!("arquivo não existe: {}", path.display());
    }
    let is_appimage = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase() == "appimage")
        .unwrap_or(false);
    if !is_appimage {
        bail!("não é .AppImage: {}", path.display());
    }

    let folder = cfg.folder();
    let inside_folder = path.starts_with(&folder);
    if !inside_folder && !cfg.manage_outside_folder {
        bail!(
            "arquivo fora de {} e o gerenciamento externo está desativado",
            folder.display()
        );
    }

    let entries = appimage::extract_with(path, |p| {
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        ext == "desktop"
            || ext == "png"
            || ext == "svg"
            || ext == "xpm"
            || p.file_name().is_some_and(|f| f == ".DirIcon")
    })?;
    let preferred = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let de = appimage::pick_desktop(&entries, Some(&preferred))
        .context("AppImage sem arquivo .desktop (não é AppImage tipo 2 válido?)")?;
    let id = de
        .path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .context("nome .desktop inválido")?;
    let raw = String::from_utf8_lossy(&de.data).to_string();
    let entry = desktop::parse(&id, &raw)?;

    fs::create_dir_all(&folder)?;
    fs::create_dir_all(desktop_dir())?;

    // preserva o nome original do arquivo (só muda de pasta)
    let dest = if path.starts_with(&folder) {
        path.to_path_buf()
    } else {
        let fname = path
            .file_name()
            .map(|f| f.to_os_string())
            .unwrap_or_else(|| format!("{id}.AppImage").into());
        folder.join(fname)
    };
    if dest != path {
        install_file(path, &dest, cfg.move_on_integrate)?;
    } else {
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o755))?;
    }

    // ícone (nome saneado: o Icon= vem do AppImage e não pode escapar da pasta)
    let icon_name = safe_icon_name(&entry.icon, &id);
    let mut icon_written = None;
    if let Some(icon) = appimage::pick_icon(&entries, &entry.icon) {
        let ext = icon
            .path
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_else(|| "png".into());
        let dir = icon_dir_for(&ext);
        fs::create_dir_all(&dir)?;
        let dst = dir.join(format!("{icon_name}.{ext}"));
        fs::write(&dst, &icon.data)?;
        icon_written = Some(dst);
    }

    // .desktop
    let desktop_path = desktop_dir().join(format!("{id}.desktop"));
    let rendered = desktop::render(&entry, dest.to_string_lossy().as_ref(), &icon_name);
    fs::write(&desktop_path, rendered)?;

    refresh_caches();

    Ok(AppRecord {
        id,
        name: desktop::clean_name(&entry.name, &entry.version),
        version: entry.version,
        appimage_path: dest.to_string_lossy().to_string(),
        desktop_path: desktop_path.to_string_lossy().to_string(),
        icon_name,
        icon_path: icon_written.map(|p| p.to_string_lossy().to_string()),
        update_info: entry.update_info,
        args: Vec::new(),
        env: Vec::new(),
        signature: crate::signature::inspect(&dest),
        previous_version: None,
        pinned: false,
    })
}

pub fn unintegrate(rec: &AppRecord, delete_file: bool) -> Result<()> {
    let _ = fs::remove_file(&rec.desktop_path);
    if let Some(icon) = &rec.icon_path {
        let _ = fs::remove_file(icon);
    }
    if delete_file {
        let _ = fs::remove_file(&rec.appimage_path);
        let _ = fs::remove_file(format!("{}.old", rec.appimage_path));
    }
    refresh_caches();
    Ok(())
}

/// Copia um ícone de um caminho absoluto para o tema hicolor como `<name>.<ext>`.
pub fn write_icon_from_path(src: &Path, name: &str) -> Result<Option<String>> {
    if !src.exists() {
        return Ok(None);
    }
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "png".into());
    let ext = match ext.as_str() {
        "png" | "svg" | "xpm" => ext,
        _ => "png".into(),
    };
    let dir = icon_dir_for(&ext);
    fs::create_dir_all(&dir)?;
    let dst = dir.join(format!("{}.{ext}", safe_icon_name(name, "icon")));
    fs::copy(src, &dst)?;
    Ok(Some(dst.to_string_lossy().to_string()))
}

/// Nome de arquivo seguro para ícone (sem diretório, sem caracteres estranhos).
pub fn safe_icon_name(raw: &str, fallback: &str) -> String {
    let base = raw.rsplit('/').next().unwrap_or(raw).trim();
    let base = base
        .trim_end_matches(".png")
        .trim_end_matches(".svg")
        .trim_end_matches(".xpm");
    let mut s: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    while s.starts_with('.') {
        s.remove(0);
    }
    if s.is_empty() {
        fallback.to_string()
    } else {
        s
    }
}

/// Garante `X-AppImage-Version=<v>` no .desktop, sem duplicar a chave.
pub fn set_version_key(desktop: &Path, version: &str) -> Result<()> {
    let raw = fs::read_to_string(desktop)?;
    let mut out = String::new();
    for line in raw.lines() {
        if line.starts_with("X-AppImage-Version=") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let line = format!("X-AppImage-Version={version}\n");
    let at = out
        .find("[Desktop Entry]\n")
        .map(|p| p + "[Desktop Entry]\n".len())
        .unwrap_or(0);
    out.insert_str(at, &line);
    fs::write(desktop, out)?;
    Ok(())
}

/// Reescreve a linha Exec= de um .desktop existente.
pub fn rewrite_exec(desktop: &Path, exec: &str) -> Result<()> {
    let raw = fs::read_to_string(desktop)?;
    let mut out = String::new();
    for line in raw.lines() {
        if line.starts_with("Exec=") {
            out.push_str(&format!("Exec={exec}\n"));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    fs::write(desktop, out)?;
    Ok(())
}

/// Reescreve a chave Icon= de um .desktop existente.
pub fn rewrite_icon_key(desktop: &Path, name: &str) -> Result<()> {
    let raw = fs::read_to_string(desktop)?;
    let mut out = String::new();
    let mut seen = false;
    for line in raw.lines() {
        if line.starts_with("Icon=") {
            out.push_str(&format!("Icon={name}\n"));
            seen = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !seen {
        out.push_str(&format!("Icon={name}\n"));
    }
    fs::write(desktop, out)?;
    Ok(())
}

/// Garante que o ícone do app exista no tema hicolor (conserta imports antigos).
pub fn ensure_icon(rec: &AppRecord) -> Result<Option<String>> {
    if let Some(p) = &rec.icon_path
        && Path::new(p).exists()
    {
        return Ok(None);
    }
    let appimage = Path::new(&rec.appimage_path);
    if !appimage.exists() {
        return Ok(None);
    }

    // Icon= pode ser caminho absoluto (ex.: ~/AppImages/.icons/app) em entradas antigas
    if rec.icon_name.contains('/') {
        let mut src = PathBuf::from(&rec.icon_name);
        if !src.exists() {
            src = PathBuf::from(format!("{}.png", rec.icon_name));
        }
        if let Some(p) = write_icon_from_path(&src, &rec.id)? {
            let _ = rewrite_icon_key(Path::new(&rec.desktop_path), &rec.id);
            refresh_caches();
            return Ok(Some(p));
        }
    }
    let lookup = [rec.icon_name.as_str(), rec.id.as_str()];
    let entries = appimage::extract_with(appimage, |p| {
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        ext == "png"
            || ext == "svg"
            || ext == "xpm"
            || p.file_name().is_some_and(|f| f == ".DirIcon")
    })?;
    let icon = appimage::pick_icon_multi(&entries, &lookup);
    let Some(icon) = icon else { return Ok(None) };
    let ext = icon
        .path
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_else(|| "png".into());
    let ext = match ext.as_str() {
        "png" | "svg" | "xpm" => ext,
        _ => "png".into(),
    };
    let iname = safe_icon_name(&rec.icon_name, &rec.id);
    let dir = icon_dir_for(&ext);
    fs::create_dir_all(&dir)?;
    let dst = dir.join(format!("{iname}.{ext}"));
    fs::write(&dst, &icon.data)?;
    if iname != rec.icon_name {
        let _ = rewrite_icon_key(Path::new(&rec.desktop_path), &iname);
    }
    refresh_caches();
    Ok(Some(dst.to_string_lossy().to_string()))
}

pub fn refresh_caches() {
    // Testes não devem rodar update-desktop-database/gtk no HOME real.
    #[cfg(not(test))]
    {
        let _ = Command::new("update-desktop-database")
            .arg(desktop_dir())
            .status();
        let _ = Command::new("gtk-update-icon-cache")
            .args(["-f", "-t", "-q"])
            .arg(icon_root())
            .status();
    }
}

pub const HANDLER: &str = "lever-handler.desktop";
pub const APPIMAGE_MIMES: [&str; 2] = ["application/vnd.appimage", "application/x-appimage"];

fn mime_default(mime: &str) -> Option<String> {
    let out = Command::new("xdg-mime")
        .args(["query", "default", mime])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let value = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// O Lever já é o app padrão para abrir .AppImage?
///
/// O tipo novo manda; o antigo só é consultado quando o primeiro está vazio.
pub fn handler_is_default() -> bool {
    match mime_default(APPIMAGE_MIMES[0]) {
        Some(default) => default == HANDLER,
        None => mime_default(APPIMAGE_MIMES[1]).as_deref() == Some(HANDLER),
    }
}

#[cfg(test)]
mod tests {
    use super::safe_icon_name;

    // The double-click path: the desktop entry must claim both AppImage MIME
    // types and hand the file to the GUI, or nothing opens it.
    #[test]
    fn handler_abre_appimage_por_duplo_clique() {
        let handler = include_str!("../assets/lever-handler.desktop");
        assert!(handler.contains("MimeType=application/vnd.appimage;application/x-appimage;"));
        assert!(handler.contains("Exec=lever-gui --open %f"));
    }

    #[test]
    fn remover_apaga_appimage_e_backup_old() {
        let dir = std::env::temp_dir().join(format!("lever-rm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let app = dir.join("x.AppImage");
        std::fs::write(&app, b"binario").unwrap();
        std::fs::write(dir.join("x.AppImage.old"), b"anterior").unwrap();
        std::fs::write(dir.join("x.desktop"), b"[Desktop Entry]").unwrap();
        let rec = crate::state::AppRecord {
            id: "x".into(),
            name: "X".into(),
            version: "1".into(),
            appimage_path: app.to_string_lossy().into(),
            desktop_path: dir.join("x.desktop").to_string_lossy().into(),
            icon_name: "x".into(),
            icon_path: None,
            update_info: None,
            args: Vec::new(),
            env: Vec::new(),
            signature: None,
            previous_version: None,
            pinned: false,
        };
        super::unintegrate(&rec, true).unwrap();
        assert!(!app.exists(), "AppImage continuou no disco");
        assert!(
            !dir.join("x.AppImage.old").exists(),
            ".old continuou no disco"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nome_de_icone_nao_escapa_da_pasta() {
        assert_eq!(safe_icon_name("../../evil", "id"), "evil");
        assert_eq!(safe_icon_name("/tmp/x.png", "id"), "x");
        assert_eq!(safe_icon_name("a b:c", "id"), "a_b_c");
        assert_eq!(safe_icon_name("", "id"), "id");
        assert_eq!(safe_icon_name("...", "id"), "id");
    }
}
