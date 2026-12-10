//! Localiza o offset do SquashFS dentro de um AppImage e lê suas entradas.

use anyhow::{Context, Result, bail};
use backhand::FilesystemReader;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const WINDOW: u64 = 16 * 1024 * 1024;

/// Compression ids do superblock squashfs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    Gzip,
    Lzma,
    Lzo,
    Xz,
    Lz4,
    Zstd,
    Unknown(u16),
}

impl From<u16> for Compression {
    fn from(v: u16) -> Self {
        match v {
            1 => Self::Gzip,
            2 => Self::Lzma,
            3 => Self::Lzo,
            4 => Self::Xz,
            5 => Self::Lz4,
            6 => Self::Zstd,
            other => Self::Unknown(other),
        }
    }
}

/// Procura o magic `hsqs` com superblock v4 válido dentro da janela inicial do arquivo.
pub fn find_squashfs_offset(path: &Path) -> Result<u64> {
    let mut f = File::open(path).with_context(|| format!("abrir {}", path.display()))?;
    let size = f.metadata()?.len();
    let len = size.min(WINDOW) as usize;
    let mut buf = vec![0u8; len];
    f.read_exact(&mut buf)?;

    let mut found = None;
    let mut i = 0;
    while i + 32 <= buf.len() {
        if &buf[i..i + 4] == b"hsqs" {
            let major = u16::from_le_bytes([buf[i + 28], buf[i + 29]]);
            if major == 4 {
                found = Some(i as u64);
            }
        }
        i += 1;
    }

    match found {
        Some(off) => Ok(off),
        None => bail!(
            "nenhum SquashFS encontrado em {} (não é AppImage tipo 2?)",
            path.display()
        ),
    }
}

/// Lê o id de compressão do superblock no offset dado.
pub fn compression_at(path: &Path, offset: u64) -> Result<Compression> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(offset + 20))?;
    let mut b = [0u8; 2];
    f.read_exact(&mut b)?;
    Ok(Compression::from(u16::from_le_bytes(b)))
}

/// Arquivo extraído em memória.
pub struct Entry {
    pub path: PathBuf,
    pub data: Vec<u8>,
    pub is_symlink: bool,
}

/// Lista e extrai o conteúdo do AppImage (somente arquivos regulares).
pub fn extract_all(path: &Path) -> Result<Vec<Entry>> {
    extract_with(path, |_| true)
}

/// Extrai somente as entradas que passam no filtro (evita ler 200 MB por ícone).
pub fn extract_with(path: &Path, keep: impl Fn(&Path) -> bool) -> Result<Vec<Entry>> {
    let offset = find_squashfs_offset(path)?;
    let file = File::open(path)?;
    let fs = FilesystemReader::from_reader_with_offset(BufReader::new(file), offset)
        .context("ler SquashFS (compressão não suportada?)")?;

    let mut out = Vec::new();
    for node in fs.files() {
        let rel = node
            .fullpath
            .strip_prefix("/")
            .unwrap_or(&node.fullpath)
            .to_path_buf();
        if rel.as_os_str().is_empty() || !keep(&rel) {
            continue;
        }
        match &node.inner {
            backhand::InnerNode::File(f) => {
                let mut data = Vec::new();
                fs.file(f).reader().read_to_end(&mut data)?;
                out.push(Entry {
                    path: rel,
                    data,
                    is_symlink: false,
                });
            }
            backhand::InnerNode::Symlink(_) => {
                out.push(Entry {
                    path: rel,
                    data: Vec::new(),
                    is_symlink: true,
                });
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Escolhe o `.desktop` principal do AppImage de forma determinística.
pub fn pick_desktop<'a>(entries: &'a [Entry], preferred: Option<&str>) -> Option<&'a Entry> {
    let mut candidates: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.path.extension().is_some_and(|x| x == "desktop"))
        .filter(|e| e.path.components().count() <= 4)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect()
    };
    let preferred_norm = preferred.map(norm).unwrap_or_default();

    candidates.sort_by_key(|e| {
        let stem = e
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let in_apps = e
            .path
            .to_string_lossy()
            .starts_with("usr/share/applications/");
        // 0) casa com o nome do arquivo, 1) sem pontos (não é reverse-DNS),
        // 2) resto; desempate por tamanho e ordem alfabética
        let rank = if !preferred_norm.is_empty() && norm(&stem) == preferred_norm {
            0
        } else if !stem.contains('.') {
            1
        } else {
            2
        };
        (rank, if in_apps { 0usize } else { 1 }, stem.len(), stem)
    });
    candidates.into_iter().next()
}

/// Escolhe o ícone principal (nome bate com a chave Icon=).
pub fn pick_icon<'a>(entries: &'a [Entry], icon_name: &str) -> Option<&'a Entry> {
    pick_icon_multi(entries, &[icon_name])
}

/// Escolhe o melhor ícone; aceita vários nomes e o `.DirIcon` do AppImage.
pub fn pick_icon_multi<'a>(entries: &'a [Entry], names: &[&str]) -> Option<&'a Entry> {
    let mut best: Option<&Entry> = None;
    let mut best_score = i32::MIN;
    for e in entries {
        let ext = e
            .path
            .extension()
            .map(|x| x.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let fname = e
            .path
            .file_name()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        if ext != "png" && ext != "svg" && ext != "xpm" {
            continue;
        }
        let stem = e
            .path
            .file_stem()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        let name_match = names.iter().any(|n| !n.is_empty() && *n == stem);
        let dir_icon = fname == ".DirIcon";

        // PNG é preferido: a GUI renderiza sem decodificador SVG
        let mut score = match ext.as_str() {
            "png" => 100,
            "svg" => 50,
            _ => 10,
        };
        if name_match {
            score += 40;
        }
        if dir_icon {
            score += 30;
        }
        if !name_match && !dir_icon {
            score -= 60;
        }
        let s = e.path.to_string_lossy();
        for n in [512, 256, 128, 64, 48, 32] {
            if s.contains(&n.to_string()) {
                score += n / 16;
                break;
            }
        }
        if score > best_score {
            best_score = score;
            best = Some(e);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lixo_squashfs_nao_entra_em_panico() {
        let dir = std::env::temp_dir().join(format!("lever-sqfs-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        for i in 0..20 {
            let p = dir.join(format!("f{i}.bin"));
            let mut bytes = vec![0u8; 4096];
            for b in &mut bytes {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                *b = (state >> 33) as u8;
            }
            if i == 0 {
                bytes[0..4].copy_from_slice(b"hsqs");
                bytes[28] = 4;
            }
            std::fs::write(&p, &bytes).unwrap();
            let _ = find_squashfs_offset(&p);
            let _ = compression_at(&p, 0);
            let _ = extract_all(&p);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
