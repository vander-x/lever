//! Verificação da assinatura embutida em AppImages tipo 2 (seção `.sha256_sig`).

use std::path::Path;

const SECTION: &str = ".sha256_sig";

/// Resultado: "sha256-ok", "pgp-ok", "unverified" ou "mismatch".
/// `None` quando o AppImage não tem assinatura.
pub fn inspect(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    // mapa em vez de Vec: um AppImage de 1 GB não vira 1 GB de heap
    let data = unsafe { memmap2::Mmap::map(&file).ok()? };
    let data: &[u8] = &data;
    let (start, size) = elf_section(data, SECTION)?;
    if size == 0 || start.checked_add(size)? > data.len() {
        return None;
    }
    let sig = &data[start..start + size];
    if sig.iter().all(|b| *b == 0) {
        return None;
    }
    let text = String::from_utf8_lossy(sig)
        .trim_matches('\0')
        .trim()
        .to_string();
    if text.is_empty() {
        return None;
    }

    // O digest cobre o arquivo inteiro com a seção zerada.
    let mut h = ring::digest::Context::new(&ring::digest::SHA256);
    h.update(&data[..start]);
    // sem `vec![0; size]`: uma seção mentirosa de 1 GB viraria 1 GB de heap
    let zeros = [0u8; 64 * 1024];
    let mut left = size;
    while left > 0 {
        let n = left.min(zeros.len());
        h.update(&zeros[..n]);
        left -= n;
    }
    h.update(&data[start + size..]);

    let digest: String = h
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    if text.len() == 64 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(if text.eq_ignore_ascii_case(&digest) {
            "sha256-ok".into()
        } else {
            "mismatch".into()
        });
    }
    if text.starts_with("-----BEGIN PGP SIGNATURE-----") {
        return Some(verify_pgp(&text, &digest));
    }
    if text.contains("untrusted comment:") {
        return Some(verify_minisign(&text, digest.as_bytes()));
    }
    Some("unverified".into())
}

/// Offset e tamanho de uma seção de um ELF64 little-endian, sem depender de
/// um parser completo: só o cabeçalho, a tabela de seções e a tabela de nomes.
fn elf_section(data: &[u8], name: &str) -> Option<(usize, usize)> {
    if data.len() < 64 || &data[..4] != b"\x7fELF" || data[4] != 2 || data[5] != 1 {
        return None;
    }
    let u16_at = |off: usize| -> Option<u16> {
        Some(u16::from_le_bytes(data.get(off..off + 2)?.try_into().ok()?))
    };
    let u32_at = |off: usize| -> Option<u32> {
        Some(u32::from_le_bytes(data.get(off..off + 4)?.try_into().ok()?))
    };
    let u64_at = |off: usize| -> Option<u64> {
        Some(u64::from_le_bytes(data.get(off..off + 8)?.try_into().ok()?))
    };

    let table = u64_at(0x28)? as usize;
    let entry = u16_at(0x3a)? as usize;
    let count = u16_at(0x3c)? as usize;
    let names = u16_at(0x3e)? as usize;
    if entry < 64 || count == 0 || names >= count {
        return None;
    }

    let header = |index: usize| -> Option<(u32, u64, u64)> {
        let base = table.checked_add(index.checked_mul(entry)?)?;
        Some((u32_at(base)?, u64_at(base + 0x18)?, u64_at(base + 0x20)?))
    };

    let (_, names_off, names_size) = header(names)?;
    let names_off = names_off as usize;
    let names_size = names_size as usize;
    let table_bytes = data.get(names_off..names_off.checked_add(names_size)?)?;

    for index in 0..count {
        let (name_off, offset, size) = header(index)?;
        let name_off = name_off as usize;
        let tail = table_bytes.get(name_off..)?;
        let end = tail.iter().position(|b| *b == 0)?;
        if &tail[..end] == name.as_bytes() {
            return Some((offset as usize, size as usize));
        }
    }
    None
}

/// Chave pública minisign: env `LEVER_MINISIGN_PUBKEY` ou
/// `$XDG_CONFIG_HOME/lever/minisign.pub` (formato do `minisign -G`).
fn minisign_key() -> Option<String> {
    if let Ok(key) = std::env::var("LEVER_MINISIGN_PUBKEY")
        && !key.trim().is_empty()
    {
        return Some(key);
    }
    std::fs::read_to_string(crate::install::config_home().join("lever/minisign.pub")).ok()
}

fn verify_minisign(signature: &str, data: &[u8]) -> String {
    let Some(key_text) = minisign_key() else {
        return "unverified".into();
    };
    verify_minisign_with(signature, data, &key_text)
}

fn verify_minisign_with(signature: &str, data: &[u8], key_text: &str) -> String {
    // o arquivo .pub tem "untrusted comment: ..." seguido da base64
    let key_b64 = key_text
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty() && !line.starts_with("untrusted comment:"))
        .unwrap_or("");
    let Ok(key) = minisign_verify::PublicKey::from_base64(key_b64) else {
        return "unverified".into();
    };
    let Ok(signature) = minisign_verify::Signature::decode(signature) else {
        return "mismatch".into();
    };
    match key.verify(data, &signature, true) {
        Ok(()) => "minisign-ok".into(),
        Err(_) => "mismatch".into(),
    }
}

fn verify_pgp(signature: &str, digest: &str) -> String {
    use std::os::unix::fs::PermissionsExt;

    // Diretório privado e imprevisível: nomes fixos em /tmp permitiam symlink
    // para sobrescrever um arquivo do usuário antes do gpg ler a assinatura.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("lever-gpg-{}-{stamp}", std::process::id()));
    if std::fs::create_dir(&dir).is_err() {
        return "unverified".into();
    }
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    let sig_path = dir.join("sig.asc");
    let dig_path = dir.join("digest.txt");
    let written =
        std::fs::write(&sig_path, signature).is_ok() && std::fs::write(&dig_path, digest).is_ok();
    if !written {
        let _ = std::fs::remove_dir_all(&dir);
        return "unverified".into();
    }
    let out = std::process::Command::new("gpg")
        .args([
            "--batch",
            "--verify",
            sig_path.to_str().unwrap_or_default(),
            dig_path.to_str().unwrap_or_default(),
        ])
        .output();
    let _ = std::fs::remove_dir_all(&dir);
    match out {
        Ok(o) if o.status.success() => "pgp-ok".into(),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            if err.contains("No public key") || err.contains("public key not found") {
                "unverified".into()
            } else {
                "mismatch".into()
            }
        }
        Err(_) => "unverified".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn synthetic_elf(hex: &[u8; 64]) -> Vec<u8> {
        let names = b"\0.shstrtab\0.sha256_sig\0";
        let shstr_name = 1u32;
        let sig_name = 11u32;
        let shstr_off = 64usize;
        let sig_off = shstr_off + names.len();
        let table_off = sig_off + 64;
        let mut out = vec![0u8; table_off + 3 * 64];
        out[..4].copy_from_slice(b"\x7fELF");
        out[4] = 2;
        out[5] = 1;
        out[6] = 1;
        out[0x28..0x30].copy_from_slice(&(table_off as u64).to_le_bytes());
        out[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
        out[0x3c..0x3e].copy_from_slice(&3u16.to_le_bytes());
        out[0x3e..0x40].copy_from_slice(&1u16.to_le_bytes());
        out[shstr_off..shstr_off + names.len()].copy_from_slice(names);
        out[sig_off..sig_off + 64].copy_from_slice(hex);

        let mut put = |index: usize, name: u32, off: usize, size: usize| {
            let base = table_off + index * 64;
            out[base..base + 4].copy_from_slice(&name.to_le_bytes());
            out[base + 4..base + 8].copy_from_slice(&3u32.to_le_bytes());
            out[base + 0x18..base + 0x20].copy_from_slice(&(off as u64).to_le_bytes());
            out[base + 0x20..base + 0x28].copy_from_slice(&(size as u64).to_le_bytes());
        };
        put(1, shstr_name, shstr_off, names.len());
        put(2, sig_name, sig_off, 64);
        out
    }

    #[test]
    fn assinatura_sha256_valida_e_detectada() {
        let mut elf = synthetic_elf(&[0u8; 64]);
        let digest = ring::digest::digest(&ring::digest::SHA256, &elf);
        let hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        let mut sig = [0u8; 64];
        sig.copy_from_slice(hex.as_bytes());
        elf = synthetic_elf(&sig);
        let p = std::env::temp_dir().join("lever-sig-ok.elf");
        std::fs::write(&p, &elf).unwrap();
        assert_eq!(inspect(&p), Some("sha256-ok".into()));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn assinatura_sha256_errada_e_mismatch() {
        let elf = synthetic_elf(&[b'0'; 64]);
        let p = std::env::temp_dir().join("lever-sig-bad.elf");
        std::fs::write(&p, &elf).unwrap();
        assert_eq!(inspect(&p), Some("mismatch".into()));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn minisign_verifica_e_rejeita() {
        const KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        let sig = "untrusted comment: signature from minisign secret key\n\
RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\n\
trusted comment: timestamp:1633700835\tfile:test\tprehashed\n\
wLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";
        assert_eq!(verify_minisign_with(sig, b"test", KEY), "minisign-ok");
        assert_eq!(verify_minisign_with(sig, b"other", KEY), "mismatch");
    }

    #[test]
    fn arquivo_qualquer_nao_tem_assinatura() {
        let p = std::env::temp_dir().join("lever-sig-test.bin");
        std::fs::write(&p, b"nao e um elf").unwrap();
        assert_eq!(inspect(&p), None);
        let _ = std::fs::remove_file(Path::new(&p));
    }
}
