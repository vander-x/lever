//! Leitura e geração de arquivos .desktop.

use anyhow::Result;

#[derive(Debug, Clone, Default)]
pub struct DesktopEntry {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub version: String,
    pub update_info: Option<String>,
    pub raw: String,
}

fn field<'a>(raw: &'a str, key: &str) -> Option<&'a str> {
    raw.lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .map(str::trim)
}

pub fn parse(id: &str, raw: &str) -> Result<DesktopEntry> {
    let raw_name = field(raw, "Name").ok_or_else(|| anyhow::anyhow!("sem Name= em {id}"))?;
    let (name, name_version) = split_version(raw_name);
    let mut version = field(raw, "X-AppImage-Version")
        .or_else(|| field(raw, "Version"))
        .unwrap_or("0")
        .to_string();
    if (version.is_empty() || version == "0")
        && let Some(nv) = name_version
    {
        version = nv;
    }
    Ok(DesktopEntry {
        id: id.to_string(),
        name,
        icon: field(raw, "Icon").unwrap_or("").to_string(),
        version,
        update_info: field(raw, "X-AppImage-UpdateInformation").map(str::to_string),
        raw: raw.to_string(),
    })
}

/// Separa "App (1.2.3)" em ("App", Some("1.2.3")).
pub fn split_version(name: &str) -> (String, Option<String>) {
    let name = name.trim();
    if let Some(end) = name.strip_suffix(')')
        && let Some(start) = end.rfind(" (")
    {
        let inner = &end[start + 2..];
        if !inner.is_empty()
            && inner.chars().next().is_some_and(|c| c.is_ascii_digit())
            && inner
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        {
            let base = name[..start].trim();
            if !base.is_empty() {
                return (base.to_string(), Some(inner.to_string()));
            }
        }
    }
    (name.to_string(), None)
}

/// Normaliza versão para o campo `X-AppImage-Version` ("artcraft-v0.41.1" -> "0.41.1").
pub fn norm_version(id: &str, v: &str) -> String {
    let mut s = v.trim().to_string();
    let prefix = format!("{id}-");
    if !id.is_empty() && s.to_lowercase().starts_with(&prefix.to_lowercase()) {
        s = s[prefix.len()..].to_string();
    }
    s.trim_start_matches(['v', 'V']).to_string()
}

/// Remove um sufixo de versão entre parênteses, ex.: "PdfCraft (0.23.2)".
fn strip_paren_version(name: &str) -> Option<String> {
    let (base, ver) = split_version(name);
    ver.map(|_| base)
}

/// Nome de exibição sem a versão ("PdfCraft (0.23.2)" -> "PdfCraft").
/// A versão vai no campo `X-AppImage-Version`, não no `Name`.
pub fn clean_name(name: &str, version: &str) -> String {
    let name = name.trim();
    let v = version.trim().trim_start_matches(['v', 'V']);
    if !v.is_empty() && v != "0" {
        for suffix in [
            format!(" ({version})"),
            format!(" ({v})"),
            format!(" v{version}"),
            format!(" {version}"),
            format!(" v{v}"),
            format!(" {v}"),
        ] {
            if let Some(base) = name.strip_suffix(&suffix) {
                let base = base.trim();
                if !base.is_empty() {
                    return base.to_string();
                }
            }
        }
    }
    strip_paren_version(name).unwrap_or_else(|| name.to_string())
}

/// Escapa o caminho para o campo `Exec=` (spec Desktop Entry, dentro de aspas).
pub fn quote_exec(path: &str) -> String {
    let mut out = String::from("\"");
    for c in path.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '`' => out.push_str("\\`"),
            '$' => out.push_str("\\$"),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Reescreve o .desktop para apontar para o AppImage integrado.
/// `Name=` fica sem versão e `X-AppImage-Version=` recebe a versão.
pub fn render(entry: &DesktopEntry, exec_path: &str, icon_name: &str) -> String {
    render_with(entry, exec_path, icon_name, &[], &[])
}

/// Monta a linha `Exec=` com env, caminho, argumentos e `%U`.
pub fn exec_line(exec_path: &str, args: &[String], env: &[(String, String)]) -> String {
    let mut exec = String::new();
    if !env.is_empty() {
        exec.push_str("env");
        for (k, v) in env {
            exec.push(' ');
            exec.push_str(&quote_exec(&format!("{k}={v}")));
        }
        exec.push(' ');
    }
    exec.push_str(&quote_exec(exec_path));
    for a in args {
        exec.push(' ');
        exec.push_str(&quote_exec(a));
    }
    exec.push_str(" %U");
    exec
}

/// Como `render`, com argumentos e variáveis de ambiente extras.
pub fn render_with(
    entry: &DesktopEntry,
    exec_path: &str,
    icon_name: &str,
    args: &[String],
    env: &[(String, String)],
) -> String {
    let exec = exec_line(exec_path, args, env);
    let display = clean_name(&entry.name, &entry.version);
    let version = norm_version(&entry.id, entry.version.trim());
    let mut out = String::new();
    let mut group = String::new();
    let mut seen_exec = false;
    let mut seen_icon = false;
    let mut seen_try = false;

    for line in entry.raw.lines() {
        if line.starts_with('[') {
            group = line.trim().to_string();
        }
        if line.starts_with("X-AppImage-Version=") {
            continue; // regravado no fim, sempre com a versão atual
        }
        if group == "[Desktop Entry]" && line.starts_with("Name=") {
            out.push_str(&format!("Name={display}\n"));
        } else if line.starts_with("Exec=") {
            out.push_str(&format!("Exec={exec}\n"));
            seen_exec = true;
        } else if line.starts_with("TryExec=") {
            out.push_str(&format!("TryExec={exec_path}\n"));
            seen_try = true;
        } else if line.starts_with("Icon=") {
            out.push_str(&format!("Icon={icon_name}\n"));
            seen_icon = true;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }

    let mut extra = String::new();
    if !seen_exec {
        extra.push_str(&format!("Exec={exec}\n"));
    }
    if !seen_icon {
        extra.push_str(&format!("Icon={icon_name}\n"));
    }
    if !seen_try {
        extra.push_str(&format!("TryExec={exec_path}\n"));
    }
    if !version.is_empty() && version != "0" {
        extra.push_str(&format!("X-AppImage-Version={version}\n"));
    }
    if !extra.is_empty() {
        // insere após a primeira linha [Desktop Entry]
        let at = out
            .find("[Desktop Entry]\n")
            .map(|pos| pos + "[Desktop Entry]\n".len())
            .unwrap_or(0);
        out.insert_str(at, &extra);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(raw: &str, version: &str) -> DesktopEntry {
        let name = raw
            .lines()
            .find_map(|l| l.strip_prefix("Name="))
            .unwrap_or("App")
            .to_string();
        DesktopEntry {
            id: "x".into(),
            name,
            version: version.into(),
            raw: raw.into(),
            ..Default::default()
        }
    }

    #[test]
    fn nome_sem_versao() {
        assert_eq!(clean_name("PdfCraft (0.23.2)", "0.23.2"), "PdfCraft");
        assert_eq!(clean_name("PdfCraft v0.23.2", "v0.23.2"), "PdfCraft");
        assert_eq!(clean_name("ArtCraft (2432e9)", "0"), "ArtCraft");
        assert_eq!(clean_name("Horizon", "0"), "Horizon");
    }

    #[test]
    fn versao_vem_do_nome_quando_falta_campo() {
        let e = parse(
            "x",
            "[Desktop Entry]\nName=ArtCraft Launcher (0.20.7)\nExec=a\n",
        )
        .unwrap();
        assert_eq!(e.name, "ArtCraft Launcher");
        assert_eq!(e.version, "0.20.7");
    }

    #[test]
    fn normaliza_versao() {
        assert_eq!(norm_version("ArtCraft", "artcraft-v0.41.1"), "0.41.1");
        assert_eq!(norm_version("x", "v1.2.3"), "1.2.3");
    }

    #[test]
    fn exec_escapado() {
        assert_eq!(
            quote_exec("/home/u/a b.AppImage"),
            "\"/home/u/a b.AppImage\""
        );
        assert_eq!(quote_exec("/tmp/x\"y"), "\"/tmp/x\\\"y\"");
        assert_eq!(quote_exec("/tmp/50%"), "\"/tmp/50%%\"");
    }

    #[test]
    fn render_poe_versao_no_campo_certo() {
        let raw = "[Desktop Entry]\nName=AniCraft (0.3.0)\nExec=anicraft %U\nIcon=anicraft\nType=Application\n";
        let e = entry(raw, "0.3.0");
        let out = render(&e, "/home/u/AppImages/anicraft.appimage", "anicraft");
        assert!(out.contains("Name=AniCraft\n"), "{out}");
        assert!(!out.contains("Name=AniCraft (0.3.0)"), "{out}");
        assert!(out.contains("X-AppImage-Version=0.3.0\n"), "{out}");
        assert!(
            out.contains("Exec=\"/home/u/AppImages/anicraft.appimage\" %U"),
            "{out}"
        );
    }

    #[test]
    fn action_name_intacto() {
        let raw = "[Desktop Entry]\nName=App (1.0)\nIcon=x\nType=Application\n\n[Desktop Action new]\nName=New Window\nExec=app --new\n";
        let out = render(&entry(raw, "1.0"), "/a", "x");
        assert!(
            out.contains("[Desktop Action new]\nName=New Window"),
            "{out}"
        );
    }
}
