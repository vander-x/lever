use super::net::{agent, latest_tag};
use super::*;

// ---------- detecção automática da fonte ----------

#[derive(Deserialize)]
struct SearchRepo {
    full_name: String,
}

#[derive(Deserialize)]
struct SearchResult {
    items: Vec<SearchRepo>,
}

#[derive(Deserialize, Serialize, Default)]
struct DetectCache {
    /// id do app -> "dono/repo"
    repos: std::collections::BTreeMap<String, String>,
    /// "dono/repo" -> (tag, nome do asset)
    assets: std::collections::BTreeMap<String, (String, String)>,
}

fn cache_path() -> std::path::PathBuf {
    crate::install::cache_home().join("lever/detect.json")
}

impl DetectCache {
    fn load() -> Self {
        std::fs::read_to_string(cache_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = crate::install::write_atomic(&cache_path(), s.as_bytes());
        }
    }
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Nome de asset -> glob, trocando o primeiro bloco numérico por `*`.
fn globify(name: &str) -> String {
    let bytes = name.as_bytes();
    let start = bytes.iter().position(|b| b.is_ascii_digit());
    match start {
        Some(s) => {
            let mut end = s;
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                end += 1;
            }
            format!("{}*{}", &name[..s], &name[end..])
        }
        None => name.to_string(),
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn gh_get(url: &str) -> Result<String> {
    let mut req = agent().get(url).header("User-Agent", UA);
    if let Ok(token) = std::env::var("GITHUB_TOKEN")
        && !token.is_empty()
    {
        req = req.header("Authorization", &format!("Bearer {token}"));
    }
    let mut res = req.call().with_context(|| format!("GET {url}"))?;
    Ok(res.body_mut().read_to_string()?)
}

/// Busca o repositório pelo nome (cacheado; 1 requisição de search por app).
fn find_repo(cache: &mut DetectCache, id: &str, name: &str) -> Option<String> {
    if let Some(r) = cache.repos.get(id) {
        return Some(r.clone());
    }
    let q = name.split(" (").next().unwrap_or(name).trim().to_string();
    if q.is_empty() {
        return None;
    }
    let url = format!(
        "https://api.github.com/search/repositories?q={}+in:name&sort=stars&per_page=5",
        urlencode(&q)
    );
    let body = match gh_get(&url) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("aviso: busca no GitHub falhou ({e:#})");
            return None;
        }
    };
    let found: SearchResult = serde_json::from_str(&body).ok()?;
    let target = normalize(id);
    let qn = normalize(&q);
    for repo in &found.items {
        let Some((_, repo_name)) = repo.full_name.split_once('/') else {
            continue;
        };
        let rn = normalize(repo_name);
        if rn == target || rn == qn {
            cache.repos.insert(id.to_string(), repo.full_name.clone());
            return Some(repo.full_name.clone());
        }
    }
    None
}

/// Lê a última release e o asset AppImage via HTML (não consome cota da API).
fn latest_asset(cache: &mut DetectCache, repo: &str) -> Option<(String, String)> {
    if let Some(a) = cache.assets.get(repo) {
        return Some(a.clone());
    }
    let (owner, name) = repo.split_once('/')?;
    let tag = latest_tag(owner, name, false).ok()?;
    if tag.is_empty() {
        return None;
    }
    let html = agent()
        .get(&format!(
            "https://github.com/{repo}/releases/expanded_assets/{tag}"
        ))
        .header("User-Agent", UA)
        .call()
        .ok()?
        .body_mut()
        .read_to_string()
        .ok()?;
    let mut asset = None;
    for chunk in html.split("/releases/download/").skip(1) {
        let path = chunk.split('"').next().unwrap_or("");
        let name = path.rsplit('/').next().unwrap_or("");
        let n = name.to_lowercase();
        if n.ends_with(".appimage") && !n.contains("aarch64") && !n.contains("arm") {
            asset = Some(name.to_string());
            break;
        }
    }
    let asset = asset?;
    let pair = (tag, asset);
    cache.assets.insert(repo.to_string(), pair.clone());
    Some(pair)
}

/// Descobre dono/repo e pattern a partir do nome do app.
pub fn auto_detect(id: &str, name: &str) -> Result<Option<GhSource>> {
    let mut cache = DetectCache::load();
    let Some(repo) = find_repo(&mut cache, id, name) else {
        cache.save();
        return Ok(None);
    };
    cache.save();
    let Some((_tag, asset)) = latest_asset(&mut cache, &repo) else {
        cache.save();
        return Ok(None);
    };
    cache.save();
    let (owner, repo_name) = repo.split_once('/').unwrap();
    Ok(Some(GhSource {
        owner: owner.to_string(),
        repo: repo_name.to_string(),
        tag: "latest".into(),
        pattern: globify(&asset),
    }))
}

#[cfg(test)]
mod detect_tests {
    use super::*;

    #[test]
    fn globify_substitui_versao() {
        assert_eq!(
            globify("anicraft-0.3.0-linux-x86_64.AppImage"),
            "anicraft-*-linux-x86_64.AppImage"
        );
        assert_eq!(globify("app.AppImage"), "app.AppImage");
    }

    #[test]
    fn normalize_ignora_caixa_e_pontuacao() {
        assert_eq!(normalize("AniCraft"), "anicraft");
        assert_eq!(normalize("cad_craft"), "cadcraft");
    }
}
