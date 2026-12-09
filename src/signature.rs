//! Verificação da assinatura embutida em AppImages tipo 2 (seção `.sha256_sig`).

use goblin::elf::Elf;
use std::path::Path;

const SECTION: &str = ".sha256_sig";

/// Resultado: "sha256-ok", "pgp-ok", "unverified" ou "mismatch".
/// `None` quando o AppImage não tem assinatura.
pub fn inspect(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    // mapa em vez de Vec: um AppImage de 1 GB não vira 1 GB de heap
    let data = unsafe { memmap2::Mmap::map(&file).ok()? };
    let data: &[u8] = &data;
    let elf = Elf::parse(data).ok()?;
    let sh = elf
        .section_headers
        .iter()
        .find(|s| elf.shdr_strtab.get_at(s.sh_name) == Some(SECTION))?;
    let start = sh.sh_offset as usize;
    let size = sh.sh_size as usize;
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
    h.update(&vec![0u8; size]);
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
    Some("unverified".into())
}

fn verify_pgp(signature: &str, digest: &str) -> String {
    let dir = std::env::temp_dir();
    let sig_path = dir.join(format!("lever-sig-{}.asc", std::process::id()));
    let dig_path = dir.join(format!("lever-dig-{}.txt", std::process::id()));
    if std::fs::write(&sig_path, signature).is_err() || std::fs::write(&dig_path, digest).is_err() {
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
    let _ = std::fs::remove_file(&sig_path);
    let _ = std::fs::remove_file(&dig_path);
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
    use super::inspect;
    use std::path::Path;

    #[test]
    fn arquivo_qualquer_nao_tem_assinatura() {
        let p = std::env::temp_dir().join("lever-sig-test.bin");
        std::fs::write(&p, b"nao e um elf").unwrap();
        assert_eq!(inspect(&p), None);
        let _ = std::fs::remove_file(Path::new(&p));
    }
}
