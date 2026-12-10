//! Atualização de AppImages via X-AppImage-UpdateInformation (GitHub releases).

use crate::state::AppRecord;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

mod detect;
mod hash;
mod net;

pub use detect::auto_detect;
use hash::{is_elf, sha1_file, verify_download};
use net::{UA, agent, get_bytes, latest_tag, list_assets};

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

#[cfg(test)]
mod tests {
    use super::hash::{hash_from_sums, sha1_hex, zsync_sha1};
    use super::net::{first_tag, retryable};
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
