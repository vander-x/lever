//! Limita a varredura de fontes que o iced faz ao abrir.
//!
//! O cosmic-text lê o conteúdo de **todas** as fontes do sistema na primeira
//! layoutagem. Numa instalação com Noto CJK isso passa de 400 MB: num HDD
//! ocupado, a janela só aparece dezenas de segundos depois. A interface usa a
//! Fira Sans embutida, então basta deixar o fontconfig listar as pastas
//! pequenas e um punhado de Noto para nomes de apps. Sistemas já enxutos não
//! são tocados: se nenhuma pasta passar do limite, nada muda.

use std::path::{Path, PathBuf};

/// Pastas acima disso ficam de fora da varredura (Noto: 119 MB, Noto CJK: 299 MB).
const LIMIT: u64 = 64 * 1024 * 1024;

pub fn prepare() {
    if std::env::var_os("FONTCONFIG_FILE").is_some() {
        return;
    }

    let home = crate::install::home();
    let cache = home.join(".cache/lever");
    let _ = std::fs::create_dir_all(&cache);
    let conf = cache.join("fonts.conf");
    let stamp_file = cache.join("fonts.stamp");
    let now = fingerprint();
    if std::fs::read_to_string(&stamp_file).ok().as_deref() == Some(now.as_str()) {
        if conf.is_file() {
            unsafe { std::env::set_var("FONTCONFIG_FILE", conf) };
        }
        return;
    }

    let (kept, skipped) = split(system_dirs());
    if skipped.is_empty() {
        let _ = std::fs::write(&stamp_file, &now);
        return;
    }

    let extras = cache.join("fonts");
    let _ = std::fs::create_dir_all(&extras);

    // Fallback para o que ficou de fora: emoji sempre, CJK só se o idioma pede.
    let mut fallbacks = vec!["NotoColorEmoji.ttf", "NotoSans-Regular.ttf", "NotoSansSymbols2-Regular.ttf"];
    if cjk_locale() {
        fallbacks.push("NotoSansCJK-Regular.ttc");
    }
    for name in fallbacks {
        for base in ["/usr/share/fonts/noto", "/usr/share/fonts/noto-cjk"] {
            let src = Path::new(base).join(name);
            if src.is_file() {
                let _ = std::os::unix::fs::symlink(&src, extras.join(name));
            }
        }
    }

    let mut xml = String::from(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n<fontconfig>\n",
    );
    for (dir, _) in &kept {
        xml.push_str(&format!("  <dir>{}</dir>\n", dir.display()));
    }
    xml.push_str(&format!("  <dir>{}</dir>\n", extras.display()));
    xml.push_str(&format!(
        "  <cachedir>{}</cachedir>\n</fontconfig>\n",
        cache.join("fontconfig").display()
    ));

    if std::fs::write(&conf, xml).is_ok() {
        // Seguro: feito antes de qualquer thread do iced.
        unsafe { std::env::set_var("FONTCONFIG_FILE", &conf) };
        let _ = std::fs::write(&stamp_file, now);
    }
}

/// Nomes + mtime das pastas de fontes: muda quando alguém instala/remove fonte.
fn fingerprint() -> String {
    use std::hash::{Hash, Hasher};
    let mut entries: Vec<(String, u128)> = Vec::new();
    let home = crate::install::home();
    for base in [
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
        home.join(".local/share/fonts"),
        home.join(".fonts"),
    ] {
        let Ok(read) = std::fs::read_dir(&base) else {
            continue;
        };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            entries.push((name, mtime));
        }
    }
    entries.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    entries.hash(&mut hasher);
    cjk_locale().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn split(dirs: Vec<(PathBuf, u64)>) -> (Vec<(PathBuf, u64)>, Vec<(PathBuf, u64)>) {
    dirs.into_iter().partition(|(_, size)| *size <= LIMIT)
}

fn system_dirs() -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    for base in ["/usr/share/fonts", "/usr/local/share/fonts"] {
        let Ok(entries) = std::fs::read_dir(base) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let size = dir_size(&path);
                if size > 0 {
                    out.push((path, size));
                }
            }
        }
    }
    let home = crate::install::home();
    for path in [home.join(".local/share/fonts"), home.join(".fonts")] {
        let size = dir_size(&path);
        if size > 0 {
            out.push((path, size));
        }
    }
    out
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.flatten() {
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.is_dir() {
            total += dir_size(&entry.path());
        } else if meta.is_file() {
            total += meta.len();
        }
    }
    total
}

fn cjk_locale() -> bool {
    ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .any(|v| {
            let v = v.to_lowercase();
            v.starts_with("zh") || v.starts_with("ja") || v.starts_with("ko")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pastas_grandes_saem_da_varredura() {
        let dirs = vec![
            (PathBuf::from("/pequena"), 10),
            (PathBuf::from("/grande"), LIMIT + 1),
        ];
        let (kept, skipped) = split(dirs);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].0, PathBuf::from("/pequena"));
        assert_eq!(skipped.len(), 1);
    }

    #[test]
    fn sem_pastas_grandes_nada_muda() {
        let dirs = vec![(PathBuf::from("/a"), 10), (PathBuf::from("/b"), 20)];
        assert!(split(dirs).1.is_empty());
    }
}
