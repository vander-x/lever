use super::net::{get_bytes, get_text};
use super::*;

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

pub(super) fn sha1_file(path: &std::path::Path) -> Result<String> {
    hash_file(path, &ring::digest::SHA1_FOR_LEGACY_USE_ONLY)
}

/// Procura o hash do asset num `.sha256`/`SHA256SUMS` (com ou sem nome do arquivo).
pub(super) fn hash_from_sums(text: &str, asset: &str) -> Option<String> {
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

pub(super) fn is_elf(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 4];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .map(|_| &magic == b"\x7fELF")
        .unwrap_or(false)
}

#[cfg(test)]
pub(super) fn sha1_hex(bytes: &[u8]) -> String {
    let h = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, bytes);
    h.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Extrai o `SHA-1: <40 hex>` do cabeçalho de um arquivo .zsync.
pub(super) fn zsync_sha1(z: &[u8]) -> Option<String> {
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
pub(super) fn verify_download(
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
