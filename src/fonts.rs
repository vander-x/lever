//! Evita a varredura de todas as fontes que o iced faz ao abrir.
//!
//! O cosmic-text lê o conteúdo de **todas** as fontes do sistema na primeira
//! layoutagem: com Noto CJK isso passa de 400 MB e, num HDD ocupado, a janela
//! só aparece dezenas de segundos depois. A interface usa a Fira Sans embutida
//! (latim, grego e cirílico); o fontconfig aponta só para um diretório com os
//! Noto que ainda importam — emoji, símbolos e, quando o idioma pede, CJK.

use std::path::{Path, PathBuf};

pub fn prepare() {
    if std::env::var_os("FONTCONFIG_FILE").is_some() {
        return;
    }

    let cache = crate::install::cache_home().join("lever");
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

    let extras = cache.join("fonts");
    let _ = std::fs::create_dir_all(&extras);

    let mut fallbacks = vec![
        "NotoColorEmoji.ttf",
        "NotoSans-Regular.ttf",
        "NotoSansSymbols2-Regular.ttf",
    ];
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

    if std::fs::write(&conf, config_xml(&extras, &cache)).is_ok() {
        // Seguro: feito antes de qualquer thread do iced.
        unsafe { std::env::set_var("FONTCONFIG_FILE", &conf) };
        let _ = std::fs::write(&stamp_file, now);
    }
}

fn config_xml(extras: &Path, cache: &Path) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n\
         <!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n\
         <fontconfig>\n\
         \x20 <dir>{}</dir>\n\
         \x20 <cachedir>{}</cachedir>\n\
         </fontconfig>\n",
        extras.display(),
        cache.join("fontconfig").display()
    )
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
    format!("v2-{:016x}", hasher.finish())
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
    fn config_aponta_so_para_os_extras() {
        let xml = config_xml(
            Path::new("/home/u/.cache/lever/fonts"),
            Path::new("/home/u/.cache/lever"),
        );
        assert!(xml.contains("/home/u/.cache/lever/fonts"));
        assert!(!xml.contains("/usr/share/fonts"));
    }
}
