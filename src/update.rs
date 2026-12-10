//! Atualização de AppImages via X-AppImage-UpdateInformation (GitHub releases).

use crate::state::AppRecord;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Remove o download em andamento em qualquer saída. Depois de `install_new`
/// o arquivo já foi movido, então o Drop vira no-op.
struct Cleanup(String);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[derive(Debug, Clone)]
pub struct GhSource {
    pub owner: String,
    pub repo: String,
    pub tag: String,
    pub pattern: String,
}

pub fn parse_update_info(info: &str) -> Option<GhSource> {
    let parts: Vec<&str> = info.split('|').collect();
    if parts.len() < 4 || parts[0] != "gh-releases-zsync" {
        return None;
    }
    Some(GhSource {
        owner: parts[1].to_string(),
        repo: parts[2].to_string(),
        tag: parts[3].to_string(),
        pattern: parts
            .get(4)
            .map(|p| p.trim_end_matches(".zsync").to_string())
            .unwrap_or_default(),
    })
}

fn wildcard_match(pattern: &str, name: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut star_match = 0usize;

    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            star_match = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            star_match += 1;
            ni = star_match;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Compara versões ignorando prefixo `v` e caixa.
pub fn versions_equal(a: &str, b: &str) -> bool {
    fn norm(v: &str) -> String {
        v.trim()
            .trim_start_matches(['v', 'V'])
            .trim()
            .to_lowercase()
    }
    norm(a) == norm(b)
}

/// Um agente só para todas as chamadas: reusa conexão e TLS entre os apps.
const UA: &str = concat!("lever/", env!("CARGO_PKG_VERSION"));

fn agent() -> &'static ureq::Agent {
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

fn retryable(e: &ureq::Error) -> bool {
    match e {
        ureq::Error::StatusCode(code) => *code == 429 || *code >= 500,
        _ => true,
    }
}

/// GET de texto com 3 tentativas e backoff curto (metadados só).
fn get_text(url: &str) -> Result<String> {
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

fn get_bytes(url: &str) -> Result<Vec<u8>> {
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
fn latest_tag(owner: &str, repo: &str, prereleases: bool) -> Result<String> {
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
fn first_tag(page: &str) -> Option<String> {
    page.split("/releases/tag/")
        .skip(1)
        .filter_map(|rest| rest.split(['"', '\'', '<', ' ']).next())
        .find(|t| !t.is_empty() && !t.contains('*') && t.len() < 64)
        .map(|t| t.to_string())
}

/// Nomes dos assets de uma release (HTML de expanded_assets).
fn list_assets(owner: &str, repo: &str, tag: &str) -> Result<Vec<String>> {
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

/// Consulta a última versão disponível sem baixar.
pub fn latest_version(rec: &AppRecord) -> Result<String> {
    latest_version_with(rec, crate::settings::Settings::load().include_prereleases)
}

/// Idem, com o modo pré-release já resolvido pelo chamador (check-all carrega
/// as settings uma vez, não uma por app).
pub fn latest_version_with(rec: &AppRecord, prereleases: bool) -> Result<String> {
    let info = rec
        .update_info
        .as_deref()
        .context("app sem informação de atualização")?;
    match parse_source(info).context("formato de update não suportado")? {
        UpdateSource::Gh(src) => latest_tag(&src.owner, &src.repo, prereleases),
        UpdateSource::Zsync(url) => {
            let control = fetch_control(&url)?;
            if let Ok(got) = sha1_file(std::path::Path::new(&rec.appimage_path))
                && got.eq_ignore_ascii_case(&control.sha1)
            {
                return Ok(rec.version.clone());
            }
            Ok(control
                .filename
                .trim_end_matches(".AppImage")
                .trim_end_matches(".appimage")
                .to_string())
        }
    }
}

/// Retorna Some(nova versão) se atualizou, None se já está atualizado.
enum UpdateSource {
    Gh(GhSource),
    Zsync(String),
}

fn parse_source(info: &str) -> Option<UpdateSource> {
    if let Some(gh) = parse_update_info(info) {
        return Some(UpdateSource::Gh(gh));
    }
    // Qualquer host (GitLab, Codeberg, servidor próprio) que publique um
    // `.zsync` pode ser usado diretamente, sem um formato por forge. Só HTTPS:
    // um AppImage malicioso não deve induzir requisição em texto claro/local.
    if info.starts_with("https://") {
        return Some(UpdateSource::Zsync(info.trim().to_string()));
    }
    info.strip_prefix("zsync|")
        .map(|url| url.trim().to_string())
        .filter(|url| url.starts_with("https://"))
        .map(UpdateSource::Zsync)
}

fn fetch_control(url: &str) -> Result<crate::zsync::Control> {
    let bytes = get_bytes(url).with_context(|| format!("baixar {url}"))?;
    crate::zsync::parse(&bytes, url)
}

fn delta_enabled() -> bool {
    std::env::var_os("LEVER_NO_DELTA").is_none()
}

fn fetch_range(url: &str, start: u64, end: u64) -> Result<Vec<u8>> {
    let mut res = agent()
        .get(url)
        .header("User-Agent", UA)
        .header("Range", &format!("bytes={start}-{end}"))
        .call()
        .with_context(|| format!("baixar range {start}-{end}"))?;
    let status = res.status().as_u16();
    if status != 206 {
        bail!("servidor ignorou Range (status {status})");
    }
    let body = res.body_mut().read_to_vec()?;
    if body.len() as u64 != end - start + 1 {
        bail!("range {start}-{end} veio com {} bytes", body.len());
    }
    Ok(body)
}

/// Tenta montar o arquivo novo reaproveitando os blocos do atual.
fn try_delta(rec: &AppRecord, control: &crate::zsync::Control, tmp: &str) -> Result<()> {
    let file = fs::File::open(&rec.appimage_path)?;
    let map = unsafe { memmap2::Mmap::map(&file)? };
    let matched = crate::zsync::match_blocks(&map, control);
    let reused = matched.reused(control);
    // Mudança grande: um GET inteiro é mais simples para o servidor e para nós.
    if reused * 4 < control.length {
        bail!("pouco reaproveitamento: {reused} de {}", control.length);
    }
    let id = rec.id.clone();
    crate::zsync::apply(
        control,
        &map,
        &matched,
        std::path::Path::new(tmp),
        |start, end| fetch_range(&control.url, start, end),
        |read, total| set_progress(&id, read, Some(total)),
        cancelled,
    )
}

type ProgressMap = HashMap<String, (u64, Option<u64>)>;

static PROGRESS: OnceLock<Mutex<ProgressMap>> = OnceLock::new();

/// Pedido de cancelamento do update/verificação em andamento.
static CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn reset_cancel() {
    CANCEL.store(false, std::sync::atomic::Ordering::Relaxed);
}

pub fn cancel() {
    CANCEL.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn cancelled() -> bool {
    CANCEL.load(std::sync::atomic::Ordering::Relaxed)
}

fn progress_map() -> &'static Mutex<ProgressMap> {
    PROGRESS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Progresso do download de um app: (bytes lidos, total quando conhecido).
pub fn progress(id: &str) -> Option<(u64, Option<u64>)> {
    progress_map().lock().ok()?.get(id).copied()
}

fn set_progress(id: &str, read: u64, total: Option<u64>) {
    if let Ok(mut m) = progress_map().lock() {
        m.insert(id.to_string(), (read, total));
    }
}

fn clear_progress(id: &str) {
    if let Ok(mut m) = progress_map().lock() {
        m.remove(id);
    }
}

fn download_to(url: &str, id: &str, dest: &std::path::Path) -> Result<u64> {
    use std::io::{Read, Write};

    let res = agent()
        .get(url)
        .header("User-Agent", UA)
        .call()
        .with_context(|| format!("baixar {url}"))?;
    let body = res.into_body();
    let total = body.content_length();
    let mut reader = body.into_reader();
    let mut file = fs::File::create(dest)?;
    let mut buf = [0u8; 64 * 1024];
    let mut read = 0u64;
    loop {
        if cancelled() {
            let _ = fs::remove_file(dest);
            bail!("cancelado");
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        read += n as u64;
        set_progress(id, read, total);
    }
    file.flush()?;
    // Um corpo que termina antes do anunciado passa pelo read() sem erro; sem
    // esta comparação um download truncado só seria pego se houvesse .zsync.
    if let Some(total) = total
        && read != total
    {
        bail!("download incompleto: {read} de {total} bytes");
    }
    Ok(read)
}

fn install_new(rec: &AppRecord, tmp: &str) -> Result<()> {
    let result = install_new_inner(rec, tmp);
    if result.is_err() {
        // um `.new` de uma instalação que falhou não serve para nada
        let _ = fs::remove_file(tmp);
    }
    result
}

fn install_new_inner(rec: &AppRecord, tmp: &str) -> Result<()> {
    let old = format!("{}.old", rec.appimage_path);
    let had = std::path::Path::new(&rec.appimage_path).exists();
    // permissões antes de mover o binário atual: se falhar aqui, o app segue
    // instalado em vez de ficar só como `.old`.
    fs::set_permissions(tmp, fs::Permissions::from_mode(0o755))?;
    if had {
        // se o rename falhar aqui, nada foi tocado ainda
        fs::rename(&rec.appimage_path, &old)
            .with_context(|| format!("guardar versão anterior em {old}"))?;
    }
    if let Err(e) = fs::rename(tmp, &rec.appimage_path) {
        // devolve o binário antigo: nunca deixar o app sem arquivo
        if had {
            let _ = fs::rename(&old, &rec.appimage_path);
        }
        return Err(e).with_context(|| format!("instalar {}", rec.appimage_path));
    }
    Ok(())
}

/// Retorna Some(nova versão) se atualizou, None se já está atualizado.
pub fn check_and_update(rec: &AppRecord) -> Result<Option<String>> {
    let info = rec
        .update_info
        .as_deref()
        .context("app sem X-AppImage-UpdateInformation")?;
    let source = parse_source(info).context("formato de update não suportado")?;

    let result = match source {
        UpdateSource::Gh(src) => update_gh(rec, &src),
        UpdateSource::Zsync(url) => update_zsync(rec, &url),
    };
    clear_progress(&rec.id);
    result
}

fn update_gh(rec: &AppRecord, src: &GhSource) -> Result<Option<String>> {
    let tag = latest_tag(
        &src.owner,
        &src.repo,
        crate::settings::Settings::load().include_prereleases,
    )?;
    if versions_equal(&tag, &rec.version) {
        return Ok(None);
    }

    let pattern = if src.pattern.is_empty() {
        "*.AppImage".to_string()
    } else {
        src.pattern.clone()
    };
    let assets = list_assets(&src.owner, &src.repo, &tag)?;
    let asset = assets
        .iter()
        .find(|a| wildcard_match(&pattern, a))
        .with_context(|| {
            format!(
                "nenhum asset casou com '{pattern}' na release {tag} (assets: {})",
                assets.len()
            )
        })?;

    let url = format!(
        "https://github.com/{}/{}/releases/download/{}/{}",
        src.owner, src.repo, tag, asset
    );
    let tmp = format!("{}.new", rec.appimage_path);
    let _cleanup = Cleanup(tmp.clone());
    let zsync_name = format!("{asset}.zsync");
    let mut control = None;
    if delta_enabled() && assets.iter().any(|a| a == &zsync_name) {
        let zsync_url = format!(
            "https://github.com/{}/{}/releases/download/{}/{}",
            src.owner, src.repo, tag, zsync_name
        );
        if let Ok(fetched) = fetch_control(&zsync_url) {
            if try_delta(rec, &fetched, &tmp).is_ok()
                && is_elf(std::path::Path::new(&tmp))
                && crate::signature::inspect(std::path::Path::new(&tmp)).as_deref()
                    != Some("mismatch")
            {
                install_new(rec, &tmp)?;
                return Ok(Some(tag));
            }
            control = Some(fetched);
        }
    }
    download_to(&url, &rec.id, std::path::Path::new(&tmp))?;
    verify_download(
        std::path::Path::new(&tmp),
        &src.owner,
        &src.repo,
        &tag,
        asset,
        &assets,
        control.as_ref(),
    )?;
    if crate::signature::inspect(std::path::Path::new(&tmp)).as_deref() == Some("mismatch") {
        bail!("assinatura do AppImage não confere");
    }
    install_new(rec, &tmp)?;
    Ok(Some(tag))
}

fn update_zsync(rec: &AppRecord, url: &str) -> Result<Option<String>> {
    let control = fetch_control(url)?;
    if let Ok(got) = sha1_file(std::path::Path::new(&rec.appimage_path))
        && got.eq_ignore_ascii_case(&control.sha1)
    {
        return Ok(None);
    }
    let tmp = format!("{}.new", rec.appimage_path);
    let _cleanup = Cleanup(tmp.clone());
    let mut delta = false;
    if delta_enabled()
        && let Ok(()) = try_delta(rec, &control, &tmp)
    {
        delta = true
    }
    if !delta {
        download_to(&control.url, &rec.id, std::path::Path::new(&tmp))?;
    }
    if !is_elf(std::path::Path::new(&tmp)) {
        bail!("download não é um AppImage (assinatura ELF ausente)");
    }
    if !delta {
        let got = sha1_file(std::path::Path::new(&tmp))?;
        if !got.eq_ignore_ascii_case(&control.sha1) {
            bail!(
                "SHA-1 não confere (esperado {}, obtido {got})",
                control.sha1
            );
        }
    }
    if crate::signature::inspect(std::path::Path::new(&tmp)).as_deref() == Some("mismatch") {
        bail!("assinatura do AppImage não confere");
    }
    install_new(rec, &tmp)?;
    let version = control
        .filename
        .trim_end_matches(".AppImage")
        .trim_end_matches(".appimage")
        .to_string();
    Ok(Some(if version.is_empty() {
        "latest".into()
    } else {
        version
    }))
}

/// Hash em hex, lido em blocos de 64 KB.
fn hash_file(path: &std::path::Path, alg: &'static ring::digest::Algorithm) -> Result<String> {
    use std::io::Read;
    let mut f = fs::File::open(path)?;
    let mut h = ring::digest::Context::new(alg);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn sha256_file(path: &std::path::Path) -> Result<String> {
    hash_file(path, &ring::digest::SHA256)
}

fn sha1_file(path: &std::path::Path) -> Result<String> {
    hash_file(path, &ring::digest::SHA1_FOR_LEGACY_USE_ONLY)
}

/// Procura o hash do asset num `.sha256`/`SHA256SUMS` (com ou sem nome do arquivo).
fn hash_from_sums(text: &str, asset: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let hash = it.next()?;
        let file = it.next().unwrap_or("").trim_start_matches('*');
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && (file.is_empty() || file == asset || file.ends_with(&format!("/{asset}")))
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn is_elf(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 4];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .map(|_| &magic == b"\x7fELF")
        .unwrap_or(false)
}

#[cfg(test)]
fn sha1_hex(bytes: &[u8]) -> String {
    let h = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, bytes);
    h.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Extrai o `SHA-1: <40 hex>` do cabeçalho de um arquivo .zsync.
fn zsync_sha1(z: &[u8]) -> Option<String> {
    let needle = b"SHA-1:";
    let i = z.windows(needle.len()).position(|w| w == needle)?;
    let rest = &z[i + needle.len()..];
    let hex: String = rest
        .iter()
        .skip_while(|b| **b == b' ')
        .take_while(|b| b.is_ascii_hexdigit())
        .map(|b| *b as char)
        .collect();
    (hex.len() == 40).then_some(hex)
}

/// Confere que o download é um AppImage (ELF), não veio truncado e,
/// quando a release publica `.zsync`, que o SHA-1 bate.
fn verify_download(
    path: &std::path::Path,
    owner: &str,
    repo: &str,
    tag: &str,
    asset: &str,
    assets: &[String],
    control: Option<&crate::zsync::Control>,
) -> Result<()> {
    if !is_elf(path) {
        bail!("download não é um AppImage (assinatura ELF ausente)");
    }
    let zsync = format!("{asset}.zsync");
    if assets.iter().any(|a| a == &zsync) {
        // o delta já baixou o controle; não baixa de novo no fallback
        let want = match control {
            Some(c) => c.sha1.clone(),
            None => {
                let url =
                    format!("https://github.com/{owner}/{repo}/releases/download/{tag}/{zsync}");
                let z = get_bytes(&url).with_context(|| format!("baixar {url}"))?;
                zsync_sha1(&z).context(".zsync sem SHA-1 no cabeçalho")?
            }
        };
        let got = sha1_file(path)?;
        if !got.eq_ignore_ascii_case(&want) {
            bail!("SHA-1 do download não confere (esperado {want}, obtido {got})");
        }
        return Ok(());
    }

    // Sem .zsync, usa o hash que o release publicar (quando publicar).
    for name in [
        format!("{asset}.sha256"),
        format!("{asset}.sha256sum"),
        "SHA256SUMS".to_string(),
        "sha256sums.txt".to_string(),
    ] {
        if !assets.iter().any(|a| a == &name) {
            continue;
        }
        let url = format!("https://github.com/{owner}/{repo}/releases/download/{tag}/{name}");
        let text = get_text(&url).with_context(|| format!("baixar {url}"))?;
        let want = hash_from_sums(&text, asset)
            .with_context(|| format!("{name} não tem hash para {asset}"))?;
        let got = sha256_file(path)?;
        if !got.eq_ignore_ascii_case(&want) {
            bail!("SHA-256 do download não confere (esperado {want}, obtido {got})");
        }
        return Ok(());
    }
    Ok(())
}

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
mod tests {
    use super::*;

    #[test]
    fn primeira_tag_da_pagina() {
        assert_eq!(
            first_tag(r#"<a href="/releases/tag/v1.2.3">v1.2.3</a>"#),
            Some("v1.2.3".into())
        );
        assert_eq!(first_tag("<html></html>"), None);
    }

    #[test]
    fn hash_de_release_aceita_com_e_sem_nome() {
        let asset = "foo.AppImage";
        let h = "a".repeat(64);
        assert_eq!(
            hash_from_sums(&format!("{h}  {asset}\n"), asset),
            Some(h.clone())
        );
        assert_eq!(hash_from_sums(&format!("{h}\n"), asset), Some(h.clone()));
        assert_eq!(
            hash_from_sums(&format!("{h}  dir/{asset}\n"), asset),
            Some(h.clone())
        );
        assert_eq!(
            hash_from_sums(&format!("{h}  other.AppImage\n"), asset),
            None
        );
    }

    #[test]
    fn fonte_zsync_aceita_url_direta_e_rejeita_http() {
        match parse_source("https://gitlab.com/x/y/-/releases/v1/app.zsync") {
            Some(UpdateSource::Zsync(url)) => assert!(url.ends_with(".zsync")),
            _ => panic!("URL direta https não foi aceita"),
        }
        assert!(parse_source("http://example.com/app.zsync").is_none());
        assert!(parse_source("zsync|http://example.com/app.zsync").is_none());
    }

    #[test]
    fn retry_so_para_5xx_e_429() {
        assert!(!retryable(&ureq::Error::StatusCode(404)));
        assert!(!retryable(&ureq::Error::StatusCode(403)));
        assert!(retryable(&ureq::Error::StatusCode(429)));
        assert!(retryable(&ureq::Error::StatusCode(503)));
    }

    #[test]
    fn parses_gh_info() {
        let s = parse_update_info(
            "gh-releases-zsync|storytold|anicraft|latest|anicraft-*.AppImage.zsync",
        )
        .unwrap();
        assert_eq!(s.owner, "storytold");
        assert_eq!(s.pattern, "anicraft-*.AppImage");
    }

    #[test]
    fn glob_matches() {
        assert!(wildcard_match(
            "anicraft-*-linux-x86_64.AppImage",
            "anicraft-0.3.0-linux-x86_64.AppImage"
        ));
        assert!(!wildcard_match("anicraft-*", "artcraft-0.4.1.AppImage"));
        assert!(wildcard_match("*.AppImage", "qualquer.AppImage"));
    }

    #[test]
    fn versoes_equivalentes() {
        assert!(versions_equal("v0.23.1", "0.23.1"));
        assert!(versions_equal("0.23.2", "V0.23.2"));
        assert!(!versions_equal("0.23.1", "0.23.2"));
    }

    #[test]
    fn rejects_other_schemes() {
        assert!(parse_update_info("zsync|http://x/y.zsync").is_none());
    }

    #[test]
    fn sha1_conhecido() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn le_sha1_do_zsync() {
        let z =
            b"zsync-0.6.2\nFilename: x.AppImage\nSHA-1: 0123456789abcdef0123456789abcdef01234567\n";
        assert_eq!(
            zsync_sha1(z).as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert!(zsync_sha1(b"sem hash").is_none());
    }

    #[test]
    fn rejeita_download_que_nao_e_elf() {
        let f = std::env::temp_dir().join("lever-verify-test.bin");
        std::fs::write(&f, b"<html>erro</html>").unwrap();
        let err = verify_download(&f, "o", "r", "v1", "a", &[], None).unwrap_err();
        let _ = std::fs::remove_file(&f);
        assert!(err.to_string().contains("ELF"), "{err}");
    }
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
