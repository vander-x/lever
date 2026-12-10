use super::*;

pub(super) const UA: &str = concat!("lever/", env!("CARGO_PKG_VERSION"));

pub(super) fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        // Sem timeout, uma conexão estacionada prendia o update para sempre.
        // 30 s sem tráfego aborta; o download inteiro não tem prazo global.
        let config = ureq::Agent::config_builder()
            .max_idle_connections_per_host(6)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build();
        ureq::Agent::new_with_config(config)
    })
}

fn agent_no_redirect() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build();
        ureq::Agent::new_with_config(config)
    })
}

pub(super) fn retryable(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::StatusCode(code) => *code == 429 || *code >= 500,
        _ => true,
    }
}

/// GET de texto com 3 tentativas e backoff curto (metadados só).
pub(super) fn get_text(url: &str) -> Result<String> {
    let mut last: Option<anyhow::Error> = None;
    for attempt in 0..3 {
        match agent().get(url).header("User-Agent", UA).call() {
            Ok(mut res) => return Ok(res.body_mut().read_to_string()?),
            Err(e) => {
                let retry = retryable(&e);
                last = Some(e.into());
                if !retry || attempt == 2 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(300 * (attempt + 1) as u64));
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("falha ao baixar {url}")))
}

pub(super) fn get_bytes(url: &str) -> Result<Vec<u8>> {
    let mut last: Option<anyhow::Error> = None;
    for attempt in 0..3 {
        match agent().get(url).header("User-Agent", UA).call() {
            Ok(mut res) => return Ok(res.body_mut().read_to_vec()?),
            Err(e) => {
                let retry = retryable(&e);
                last = Some(e.into());
                if !retry || attempt == 2 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(300 * (attempt + 1) as u64));
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("falha ao baixar {url}")))
}

/// Última tag de release, lida do HTML (não consome cota da API).
pub(super) fn latest_tag(owner: &str, repo: &str, prereleases: bool) -> Result<String> {
    if !prereleases {
        // /releases/latest responde 302 com a tag no Location; não seguir o
        // redirect evita baixar ~344 KB de HTML por app a cada verificação.
        if let Some(tag) = tag_from_redirect(owner, repo) {
            return Ok(tag);
        }
    }
    let url = if prereleases {
        format!("https://github.com/{owner}/{repo}/releases")
    } else {
        format!("https://github.com/{owner}/{repo}/releases/latest")
    };
    let page = get_text(&url).with_context(|| format!("consultar {url}"))?;
    first_tag(&page).context("tag não encontrada na página de releases")
}

fn tag_from_redirect(owner: &str, repo: &str) -> Option<String> {
    let url = format!("https://github.com/{owner}/{repo}/releases/latest");
    let res = agent_no_redirect()
        .get(&url)
        .header("User-Agent", UA)
        .call()
        .ok()?;
    let location = res.headers().get("location")?.to_str().ok()?;
    let rest = location.split("/releases/tag/").nth(1)?;
    let tag = rest.split(['?', '#', '/']).next()?;
    (!tag.is_empty() && !tag.contains('*') && tag.len() < 64).then(|| tag.to_string())
}

/// Primeira tag de release na página (a mais recente, com ou sem pré-release).
pub(super) fn first_tag(page: &str) -> Option<String> {
    page.split("/releases/tag/")
        .skip(1)
        .filter_map(|rest| rest.split(['"', '\'', '<', ' ']).next())
        .find(|t| !t.is_empty() && !t.contains('*') && t.len() < 64)
        .map(|t| t.to_string())
}

/// Nomes dos assets de uma release (HTML de expanded_assets).
pub(super) fn list_assets(owner: &str, repo: &str, tag: &str) -> Result<Vec<String>> {
    let url = format!("https://github.com/{owner}/{repo}/releases/expanded_assets/{tag}");
    let html = get_text(&url).with_context(|| format!("listar assets: {url}"))?;
    Ok(html
        .split("/releases/download/")
        .skip(1)
        .filter_map(|chunk| {
            let path = chunk.split('"').next()?;
            path.rsplit('/').next().map(|s| s.to_string())
        })
        .collect())
}
