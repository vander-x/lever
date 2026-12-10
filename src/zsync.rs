//! Atualização por delta no formato zsync.
//!
//! Lê o arquivo de controle `.zsync`, casa os blocos do AppImage atual com a
//! tabela (checksum fraco rolante + MD4 truncado) e baixa só os blocos que
//! faltam, por HTTP Range. O SHA-1 do controle fecha a conta; qualquer erro
//! deixa o chamador cair no download inteiro.

use anyhow::{bail, Context, Result};
use md4::{Digest, Md4};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;

pub struct Control {
    pub blocksize: usize,
    pub length: u64,
    pub sha1: String,
    pub url: String,
    pub filename: String,
    seq_matches: u8,
    rsum_bytes: u8,
    strong_bytes: u8,
    blocks: Vec<Block>,
}

#[derive(Clone)]
struct Block {
    weak: u32,
    strong: [u8; 20],
}

/// Fontes locais por bloco do arquivo novo (`None` = precisa baixar).
pub struct Matched {
    sources: Vec<Option<u64>>,
}

impl Matched {
    /// Quantos bytes do arquivo novo podem sair do arquivo atual.
    pub fn reused(&self, control: &Control) -> u64 {
        let blocks = self.sources.iter().filter(|s| s.is_some()).count() as u64;
        (blocks * control.blocksize as u64).min(control.length)
    }
}

pub fn parse(bytes: &[u8], base_url: &str) -> Result<Control> {
    let plain;
    let mut data = bytes;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes)
            .read_to_end(&mut out)
            .context("descompactar .zsync")?;
        plain = out;
        data = &plain;
    }

    let split = header_end(data).context("controle .zsync sem cabeçalho")?;
    let (head, table) = data.split_at(split);
    let head = std::str::from_utf8(head).context(".zsync com cabeçalho inválido")?;

    let mut blocksize = 0usize;
    let mut length = 0u64;
    let mut hash_lengths: Option<(u8, u8, u8)> = None;
    let mut url = None;
    let mut sha1 = None;
    let mut filename = String::new();
    for line in head.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key {
            "Blocksize" => blocksize = value.parse().context("Blocksize inválido")?,
            "Length" => length = value.parse().context("Length inválido")?,
            "Hash-Lengths" => {
                let parts: Vec<&str> = value.split(',').collect();
                if parts.len() != 3 {
                    bail!("Hash-Lengths inválido: {value}");
                }
                hash_lengths = Some((
                    parts[0].parse()?,
                    parts[1].parse()?,
                    parts[2].parse()?,
                ));
            }
            "URL" => url = Some(value.to_string()),
            "SHA-1" => sha1 = Some(value.to_ascii_lowercase()),
            "Filename" => filename = value.to_string(),
            _ => {}
        }
    }

    let (seq_matches, rsum_bytes, strong_bytes) = hash_lengths.context(".zsync sem Hash-Lengths")?;
    if blocksize == 0 || length == 0 {
        bail!(".zsync sem Blocksize/Length");
    }
    if !(1..=2).contains(&seq_matches) {
        bail!("seq_matches {seq_matches} não suportado");
    }
    if !(1..=4).contains(&rsum_bytes) || !(1..=20).contains(&strong_bytes) {
        bail!("Hash-Lengths fora da faixa: {rsum_bytes},{strong_bytes}");
    }
    // O cabeçalho vem da rede: sem limites, um Length/Blocksize absurdo
    // reserva gigabytes antes de qualquer verificação.
    const MAX_LENGTH: u64 = 16 << 30;
    const MAX_BLOCKS: u64 = 4_000_000;
    if length > MAX_LENGTH {
        bail!(".zsync com Length absurdo: {length}");
    }
    if !(1..=1 << 20).contains(&blocksize) {
        bail!(".zsync com Blocksize fora da faixa: {blocksize}");
    }
    let sha1 = sha1.context(".zsync sem SHA-1")?;
    if sha1.len() != 40 || !sha1.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("SHA-1 inválido no .zsync");
    }
    let url = resolve_url(base_url, &url.context(".zsync sem URL")?);

    let count = length.div_ceil(blocksize as u64);
    if count > MAX_BLOCKS {
        bail!(".zsync com blocos demais: {count}");
    }
    let count = count as usize;
    let per = (rsum_bytes + strong_bytes) as usize;
    if count.checked_mul(per).is_none_or(|need| table.len() < need) {
        bail!(
            "tabela .zsync curta: {} bytes para {count} blocos",
            table.len()
        );
    }
    let mut blocks = Vec::with_capacity(count);
    for index in 0..count {
        let off = index * per;
        let weak = read_be(&table[off..off + rsum_bytes as usize]);
        let mut strong = [0u8; 20];
        strong[..strong_bytes as usize]
            .copy_from_slice(&table[off + rsum_bytes as usize..off + per]);
        blocks.push(Block { weak, strong });
    }

    Ok(Control {
        blocksize,
        length,
        sha1,
        url,
        filename,
        seq_matches,
        rsum_bytes,
        strong_bytes,
        blocks,
    })
}

fn header_end(data: &[u8]) -> Option<usize> {
    if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
        return Some(i + 4);
    }
    data.windows(2).position(|w| w == b"\n\n").map(|i| i + 2)
}

fn read_be(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0u32, |acc, byte| (acc << 8) | *byte as u32)
}

fn resolve_url(base: &str, relative: &str) -> String {
    if relative.starts_with("http://") || relative.starts_with("https://") {
        return relative.to_string();
    }
    let dir = base.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    if relative.starts_with('/') {
        if let Some((scheme, rest)) = base.split_once("://") {
            let host = rest.split('/').next().unwrap_or("");
            return format!("{scheme}://{host}{relative}");
        }
    }
    format!("{dir}/{relative}")
}

fn pack(a: u16, b: u16, bytes: u8) -> u32 {
    match bytes {
        1 => (b & 0xff) as u32,
        2 => b as u32,
        3 => (((a & 0xff) as u32) << 16) | b as u32,
        _ => ((a as u32) << 16) | b as u32,
    }
}

fn rsum(block: &[u8]) -> (u16, u16) {
    let mut a = 0u32;
    let mut b = 0u32;
    let len = block.len() as u32;
    for (i, byte) in block.iter().enumerate() {
        let x = *byte as u32;
        a = (a + x) & 0xffff;
        b = (b + (len - i as u32) * x) & 0xffff;
    }
    (a as u16, b as u16)
}

fn strong(block: &[u8], bytes: u8) -> [u8; 20] {
    let digest = Md4::digest(block);
    let mut out = [0u8; 20];
    out[..bytes as usize].copy_from_slice(&digest[..bytes as usize]);
    out
}

fn strong_eq(block: &[u8], expected: &Block, bytes: u8) -> bool {
    let got = strong(block, bytes);
    got[..bytes as usize] == expected.strong[..bytes as usize]
}

/// Casa os blocos do arquivo novo com janelas do arquivo atual.
pub fn match_blocks(old: &[u8], control: &Control) -> Matched {
    let count = control.blocks.len();
    let mut sources = vec![None; count];
    if count == 0 {
        return Matched { sources };
    }

    let mut direct: Vec<Vec<u32>> = Vec::new();
    let mut map: HashMap<u32, Vec<u32>> = HashMap::new();
    if control.rsum_bytes == 2 {
        direct = vec![Vec::new(); 1 << 16];
    }
    for (index, block) in control.blocks.iter().enumerate() {
        if control.rsum_bytes == 2 {
            direct[block.weak as usize].push(index as u32);
        } else {
            map.entry(block.weak).or_default().push(index as u32);
        }
    }
    let lookup = |key: u32| -> &[u32] {
        if control.rsum_bytes == 2 {
            direct.get(key as usize).map(|v| v.as_slice()).unwrap_or(&[])
        } else {
            map.get(&key).map(|v| v.as_slice()).unwrap_or(&[])
        }
    };

    let size = control.blocksize;
    let last = count - 1;
    let partial = control.length % size as u64 != 0;
    // Orçamento de MD4: padding/trechos repetidos fazem a chave fraca casar
    // em quase todo byte e o laço hashearia gigabytes. Ao estourar, paramos de
    // casar; o que sobrou é baixado no update normal.
    const MAX_STRONG_HASHES: usize = 200_000;
    let mut hashes = 0usize;
    if old.len() >= size {
        let (mut a, mut b) = rsum(&old[..size]);
        let mut offset = 0usize;
        'scan: loop {
            // Caminho rápido: o bloco na posição alinhada é o caso comum
            // (o arquivo mudou em poucos lugares) e evita a rolagem por byte.
            if offset % size == 0 && offset + size <= old.len() {
                let index = offset / size;
                if index < count
                    && !(partial && index == last)
                    && sources[index].is_none()
                    && {
                        hashes += 1;
                        hashes <= MAX_STRONG_HASHES
                            && strong_eq(
                                &old[offset..offset + size],
                                &control.blocks[index],
                                control.strong_bytes,
                            )
                    }
                {
                    sources[index] = Some(offset as u64);
                    let paired = control.seq_matches >= 2
                        && index + 1 < count
                        && offset + 2 * size <= old.len()
                        && {
                            hashes += 1;
                            hashes <= MAX_STRONG_HASHES
                                && strong_eq(
                                    &old[offset + size..offset + 2 * size],
                                    &control.blocks[index + 1],
                                    control.strong_bytes,
                                )
                        };
                    if paired {
                        sources[index + 1] = Some((offset + size) as u64);
                    }
                    offset += if paired { 2 * size } else { size };
                    if offset + size > old.len() {
                        break;
                    }
                    let (na, nb) = rsum(&old[offset..offset + size]);
                    a = na;
                    b = nb;
                    continue 'scan;
                }
            }

            let key = pack(a, b, control.rsum_bytes);
            let candidates = lookup(key);
            // Chave fraca comum (padding/trechos repetidos) fazia o laço hashear
            // MD4 de milhares de blocos a cada byte — 190 MB viravam minutos de
            // CPU. Acima deste limite os blocos vão no download normal; o
            // arquivo continua correto, só reaproveita menos.
            if candidates.len() <= 4 {
                for &index in candidates {
                    let index = index as usize;
                    if sources[index].is_some() || (partial && index == last) {
                        continue;
                    }
                    hashes += 1;
                    if hashes > MAX_STRONG_HASHES {
                        break 'scan;
                    }
                    if !strong_eq(
                        &old[offset..offset + size],
                        &control.blocks[index],
                        control.strong_bytes,
                    ) {
                        continue;
                    }
                    if control.seq_matches >= 2 && index + 1 < count {
                        // Dois blocos seguidos: reduz o falso positivo dos poucos
                        // bytes de checksum que o zsync costuma publicar.
                        if offset + 2 * size <= old.len()
                            && {
                                hashes += 1;
                                hashes <= MAX_STRONG_HASHES
                                    && strong_eq(
                                        &old[offset + size..offset + 2 * size],
                                        &control.blocks[index + 1],
                                        control.strong_bytes,
                                    )
                            }
                        {
                            sources[index] = Some(offset as u64);
                            sources[index + 1] = Some((offset + size) as u64);
                            offset += 2 * size;
                            if offset + size > old.len() {
                                break;
                            }
                            let (na, nb) = rsum(&old[offset..offset + size]);
                            a = na;
                            b = nb;
                            continue 'scan;
                        }
                        continue;
                    }
                    sources[index] = Some(offset as u64);
                }
            }

            if offset + size >= old.len() {
                break;
            }
            let out_byte = old[offset] as u32;
            let in_byte = old[offset + size] as u32;
            a = ((a as u32).wrapping_add(in_byte).wrapping_sub(out_byte) & 0xffff) as u16;
            b = ((b as u32)
                .wrapping_add(a as u32)
                .wrapping_sub((size as u32).wrapping_mul(out_byte))
                & 0xffff) as u16;
            offset += 1;
        }
    }

    // Conteúdo repetido pode ter casado com a cópia errada durante a rolagem.
    // Segunda passada: o bloco na posição alinhada, se o forte bater.
    for index in 0..count.saturating_sub(partial as usize) {
        if sources[index].is_some() || hashes > MAX_STRONG_HASHES {
            continue;
        }
        let start = index * size;
        if start + size <= old.len() {
            hashes += 1;
            if strong_eq(&old[start..start + size], &control.blocks[index], control.strong_bytes) {
                sources[index] = Some(start as u64);
            }
        }
    }

    // Último bloco é parcial: o checksum é do bloco preenchido com zeros.
    if partial {
        let tail = (control.length - last as u64 * size as u64) as usize;
        let mut padded = vec![0u8; size];
        let aligned = last * size;
        if aligned + tail <= old.len() {
            padded[..tail].copy_from_slice(&old[aligned..aligned + tail]);
            if strong_eq(&padded, &control.blocks[last], control.strong_bytes) {
                sources[last] = Some(aligned as u64);
            }
        }
        if sources[last].is_none() && old.len() >= tail {
            let start = old.len() - tail;
            let mut padded = vec![0u8; size];
            padded[..tail].copy_from_slice(&old[start..]);
            if strong_eq(&padded, &control.blocks[last], control.strong_bytes) {
                sources[last] = Some(start as u64);
            }
        }
    }

    Matched { sources }
}

/// Monta o arquivo novo em `out`, copiando blocos locais e baixando o resto.
///
/// `fetch(start, end)` deve devolver exatamente `end - start + 1` bytes.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    control: &Control,
    old: &[u8],
    matched: &Matched,
    out: &Path,
    mut fetch: impl FnMut(u64, u64) -> Result<Vec<u8>>,
    mut progress: impl FnMut(u64, u64),
    cancelled: impl Fn() -> bool,
) -> Result<()> {
    let size = control.blocksize;
    let count = control.blocks.len();
    let mut file = std::fs::File::create(out).with_context(|| format!("criar {}", out.display()))?;
    let mut hasher = ring::digest::Context::new(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY);
    let mut written = 0u64;
    const RUN: u64 = 8 * 1024 * 1024;

    let mut index = 0usize;
    while index < count {
        if cancelled() {
            bail!("cancelado");
        }
        let start = index as u64 * size as u64;
        if let Some(source) = matched.sources[index] {
            let mut end_index = index;
            while end_index + 1 < count
                && matched.sources[end_index + 1]
                    == Some(source + ((end_index + 1 - index) as u64) * size as u64)
                && (((end_index + 1 - index) as u64) * size as u64) <= RUN
            {
                end_index += 1;
            }
            let end = std::cmp::min((end_index + 1) as u64 * size as u64, control.length);
            let length = (end - start) as usize;
            let from = source as usize;
            let slice = old
                .get(from..from + length)
                .with_context(|| format!("bloco local {index} fora do arquivo"))?;
            file.write_all(slice)?;
            hasher.update(slice);
            written += length as u64;
            progress(written, control.length);
            index = end_index + 1;
        } else {
            let mut end_index = index;
            while end_index + 1 < count
                && matched.sources[end_index + 1].is_none()
                && (((end_index + 1 - index) as u64) * size as u64) < RUN
            {
                end_index += 1;
            }
            let end = std::cmp::min((end_index + 1) as u64 * size as u64, control.length);
            let data = fetch(start, end - 1)?;
            if data.len() as u64 != end - start {
                bail!(
                    "range {start}-{} veio com {} bytes",
                    end - 1,
                    data.len()
                );
            }
            let mut offset = 0usize;
            let mut padded = vec![0u8; size];
            for block in index..=end_index {
                let block_start = block as u64 * size as u64;
                let block_end = std::cmp::min((block + 1) as u64 * size as u64, control.length);
                let length = (block_end - block_start) as usize;
                padded[..length].copy_from_slice(&data[offset..offset + length]);
                if !strong_eq(&padded, &control.blocks[block], control.strong_bytes) {
                    bail!("bloco {block} baixado não confere");
                }
                offset += length;
            }
            file.write_all(&data)?;
            hasher.update(&data);
            written += data.len() as u64;
            progress(written, control.length);
            index = end_index + 1;
        }
    }

    file.flush()?;
    drop(file);
    let got: String = hasher
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if written != control.length {
        bail!("delta tem {written} bytes, esperado {}", control.length);
    }
    if !got.eq_ignore_ascii_case(&control.sha1) {
        bail!("SHA-1 do delta não confere (obtido {got})");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_control(new: &[u8], blocksize: usize, seq: u8) -> Vec<u8> {
        let count = new.len().div_ceil(blocksize);
        let mut head = String::new();
        head.push_str("zsync: 0.6.2\n");
        head.push_str(&format!("Filename: test.AppImage\n"));
        head.push_str(&format!("Blocksize: {blocksize}\n"));
        head.push_str(&format!("Length: {}\n", new.len()));
        head.push_str(&format!("Hash-Lengths: {seq},2,5\n"));
        head.push_str("URL: test.AppImage\n");
        let sha1 = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, new);
        let sha1: String = sha1.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        head.push_str(&format!("SHA-1: {sha1}\n\n"));
        let mut out = head.into_bytes();
        for index in 0..count {
            let start = index * blocksize;
            let end = std::cmp::min(start + blocksize, new.len());
            let mut block = vec![0u8; blocksize];
            block[..end - start].copy_from_slice(&new[start..end]);
            let (a, b) = rsum(&block);
            out.extend_from_slice(&pack(a, b, 2).to_be_bytes()[2..]);
            let md4 = strong(&block, 5);
            out.extend_from_slice(&md4[..5]);
        }
        out
    }

    #[test]
    fn le_controle_sintetico() {
        let new = b"abcdefghijklmnop".to_vec();
        let control = parse(&make_control(&new, 8, 1), "https://x/y.zsync").unwrap();
        assert_eq!(control.blocksize, 8);
        assert_eq!(control.length, 16);
        assert_eq!(control.blocks.len(), 2);
        assert_eq!(control.url, "https://x/test.AppImage");
    }

    #[test]
    fn parser_nao_entra_em_panico_com_lixo() {
        let mut state = 0x1234_5678_9abc_def0u64;
        for _ in 0..300 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let len = (state >> 32) as usize % 512;
            let bytes: Vec<u8> = (0..len)
                .map(|_| {
                    state = state
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    (state >> 33) as u8
                })
                .collect();
            let _ = parse(&bytes, "https://x/y.zsync");
        }
    }

    #[test]
    fn controle_com_tamanho_absurdo_e_recusado_sem_alocar() {
        let head = concat!(
            "zsync: 0.6.2\nBlocksize: 2048\nLength: 999999999999999\n",
            "Hash-Lengths: 2,2,5\nURL: x\n",
            "SHA-1: 0000000000000000000000000000000000000000\n\n"
        );
        let err = match parse(head.as_bytes(), "https://x/y.zsync") {
            Ok(_) => panic!("controle absurdo foi aceito"),
            Err(e) => format!("{e:#}"),
        };
        assert!(err.contains("Length"), "{err}");
    }

    #[test]
    fn delta_reaproveita_blocos_iguais() {
        let new: Vec<u8> = (0..24u8).collect();
        let control_bytes = make_control(&new, 8, 1);
        let control = parse(&control_bytes, "https://x/y.zsync").unwrap();

        // arquivo antigo igual, mas com o bloco 1 alterado
        let mut old = new.clone();
        old[8..16].copy_from_slice(b"XXXXXXXX");

        let matched = match_blocks(&old, &control);
        let reused = matched.sources.iter().filter(|s| s.is_some()).count();
        assert_eq!(reused, 2);

        let mut fetched = Vec::new();
        let applied = |start: u64, end: u64| -> Result<Vec<u8>> {
            Ok(new[start as usize..=end as usize].to_vec())
        };
        // apply usa o arquivo novo como fonte do range; o fechamento acima
        // basta porque a montagem é sequencial.
        let out = std::env::temp_dir().join(format!("lever-zsync-{}", std::process::id()));
        apply(
            &control,
            &old,
            &matched,
            &out,
            |s, e| {
                fetched.push((s, e));
                applied(s, e)
            },
            |_, _| {},
            || false,
        )
        .unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), new);
        assert_eq!(fetched, vec![(8, 15)]);
        let _ = std::fs::remove_file(out);
    }

    #[test]
    #[ignore]
    fn oraculo_anicraft() {
        let app = std::env::var("LEVER_ORACLE_APP").unwrap();
        let zs = std::env::var("LEVER_ORACLE_ZSYNC").unwrap();
        let control = parse(&std::fs::read(zs).unwrap(), "https://example/x.zsync").unwrap();
        let old = std::fs::read(app).unwrap();
        let digest = ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, &old);
        let hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, control.sha1);
        let matched = match_blocks(&old, &control);
        assert_eq!(matched.reused(&control), control.length);
    }

    #[test]
    #[ignore]
    fn delta_contra_github() {
        let app = std::env::var("LEVER_ORACLE_APP").unwrap();
        let zs = std::env::var("LEVER_ORACLE_ZSYNC").unwrap();
        let base = "https://github.com/storytold/anicraft/releases/download/v0.3.0/anicraft-0.3.0-linux-x86_64.AppImage.zsync";
        let control = parse(&std::fs::read(zs).unwrap(), base).unwrap();
        let original = std::fs::read(app).unwrap();
        assert_eq!(original.len() as u64, control.length);

        // estraga um bloco no meio; o resto deve vir do arquivo local
        let mut old = original.clone();
        old[10_000] ^= 0xff;
        let matched = match_blocks(&old, &control);
        let reused = matched.reused(&control);
        assert!(reused + 2 * control.blocksize as u64 >= control.length);

        let out = std::env::temp_dir().join(format!("lever-zsync-net-{}", std::process::id()));
        let mut bytes = 0u64;
        apply(
            &control,
            &old,
            &matched,
            &out,
            |start, end| {
                bytes += end - start + 1;
                let mut res = ureq::Agent::new_with_defaults()
                    .get(&control.url)
                    .header("User-Agent", "lever-test")
                    .header("Range", &format!("bytes={start}-{end}"))
                    .call()
                    .unwrap();
                assert_eq!(res.status().as_u16(), 206);
                Ok(res.body_mut().read_to_vec().unwrap())
            },
            |_, _| {},
            || false,
        )
        .unwrap();
        let got = std::fs::read(&out).unwrap();
        assert_eq!(got, original);
        println!("baixados {bytes} bytes, reaproveitados {reused}");
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn falha_com_hash_final_errado() {
        let new: Vec<u8> = (0..24u8).collect();
        let mut bytes = make_control(&new, 8, 1);
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff; // estraga o último checksum forte
        let control = parse(&bytes, "https://x/y.zsync").unwrap();
        let old = new.clone();
        let matched = match_blocks(&old, &control);
        let out = std::env::temp_dir().join(format!("lever-zsync-bad-{}", std::process::id()));
        let result = apply(
            &control,
            &old,
            &matched,
            &out,
            |s, e| Ok(new[s as usize..=e as usize].to_vec()),
            |_, _| {},
            || false,
        );
        assert!(result.is_err());
        let _ = std::fs::remove_file(out);
    }
}
