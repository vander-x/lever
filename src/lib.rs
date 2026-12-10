//! Núcleo do Lever: leitura de AppImage, integração e atualização, tudo em Rust puro.

pub mod appimage;
pub mod data;
pub mod desktop;
pub mod fonts;
pub mod gui;
pub mod i18n;
pub mod install;
pub mod instance;
pub mod settings;
pub mod signature;
pub mod state;
pub mod ui;
pub mod update;
pub mod zsync;

use anyhow::Result;
use std::path::{Path, PathBuf};

pub use state::AppRecord;

/// Integra um AppImage no sistema (copia, extrai ícone/.desktop e registra).
pub fn integrate(path: &Path) -> Result<AppRecord> {
    let cfg = settings::Settings::load();
    let mut rec = install::integrate(path, &cfg)?;
    let mut st = state::State::load()?;
    // re-integrar não deve perder configuração do app
    let old = st
        .get(&rec.id)
        .or_else(|| {
            st.apps
                .iter()
                .find(|a| a.appimage_path == rec.appimage_path)
        })
        .cloned();
    if let Some(old) = old {
        if rec.update_info.is_none() {
            rec.update_info = old.update_info.clone();
        }
        if rec.version == "0" {
            rec.version = old.version.clone();
        }
        rec.args = old.args.clone();
        rec.env = old.env.clone();
        rec.previous_version = old.previous_version.clone();
        rec.signature = old.signature.clone();
    }
    if !rec.args.is_empty() || !rec.env.is_empty() {
        let exec = crate::desktop::exec_line(&rec.appimage_path, &rec.args, &rec.env);
        let _ = install::rewrite_exec(Path::new(&rec.desktop_path), &exec);
    }
    // detecção automática da fonte (como o Gear Lever faz com o X-AppImage-UpdateInformation,
    // mas inferindo o repositório quando a info não está embutida)
    if rec.update_info.is_none()
        && cfg.auto_detect_source
        && let Ok(Some(src)) = update::auto_detect(&rec.id, &rec.name)
    {
        rec.update_info = Some(format!(
            "gh-releases-zsync|{}|{}|{}|{}",
            src.owner, src.repo, src.tag, src.pattern
        ));
        if let Ok(latest) = update::latest_version(&rec) {
            rec.version = latest;
        }
    }
    // versão conhecida (do estado/update) vai para X-AppImage-Version
    let v = crate::desktop::norm_version(&rec.id, &rec.version);
    if !v.is_empty() && v != "0" {
        let _ = install::set_version_key(std::path::Path::new(&rec.desktop_path), &v);
    }
    st.upsert(rec.clone());
    st.save()?;
    Ok(rec)
}

/// Remove a integração de um app pelo id. `purge` apaga também o AppImage, o
/// `.old` e os dados que o app deixou nas pastas XDG.
pub fn remove(id: &str, purge: bool) -> Result<()> {
    let mut st = state::State::load()?;
    if let Some(rec) = st.get(id).cloned() {
        // Remover a integração apaga o AppImage e o backup .old: era o que o
        // usuário pedia ao clicar em Remover, sem um toggle escondido.
        install::unintegrate(&rec, true)?;
        if purge {
            data::purge(&rec);
        }
    }
    st.remove(id);
    st.save()?;
    Ok(())
}

/// Lista os apps integrados.
pub fn list() -> Result<Vec<AppRecord>> {
    Ok(state::State::load()?.apps)
}

/// Verifica e aplica atualização de um app.
pub fn update(id: &str) -> Result<Option<String>> {
    let mut st = state::State::load()?;
    let rec = st
        .get(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("app não encontrado: {id}"))?;
    if rec.pinned {
        anyhow::bail!("{id} está fixado (pin); desafixe para atualizar");
    }
    let old_version = rec.version.clone();
    let new_version = update::check_and_update(&rec)?;
    if let Some(v) = &new_version {
        // atualiza metadados (nome, ícone, .desktop) a partir do AppImage novo
        let cfg = settings::Settings::load();
        if let Ok(fresh) = install::integrate(Path::new(&rec.appimage_path), &cfg) {
            // a integração pode ter movido o arquivo para a pasta configurada;
            // o `.old` da atualização tem que ir junto, senão o revert não acha
            if fresh.appimage_path != rec.appimage_path {
                let from = format!("{}.old", rec.appimage_path);
                if Path::new(&from).exists() {
                    let _ = std::fs::rename(&from, format!("{}.old", fresh.appimage_path));
                }
            }
            if let Some(r) = st.get_mut(id) {
                r.name = fresh.name;
                r.icon_path = fresh.icon_path;
                r.icon_name = fresh.icon_name;
                r.desktop_path = fresh.desktop_path;
                r.appimage_path = fresh.appimage_path;
                // o hash embutido é do binário novo; sem isto a tela de
                // Opções continuaria mostrando o status da versão antiga
                r.signature = fresh.signature;
            }
        }
        if let Some(r) = st.get_mut(id) {
            r.version = v.clone();
            r.previous_version = Some(old_version);
        }
        let nv = crate::desktop::norm_version(id, v);
        if !nv.is_empty() && nv != "0" {
            let _ = install::set_version_key(Path::new(&rec.desktop_path), &nv);
        }
        st.save()?;
    }
    Ok(new_version)
}

/// Define a origem de atualização manualmente (owner/repo do GitHub).
pub fn set_update(id: &str, repo: &str, pattern: Option<&str>) -> Result<()> {
    let mut st = state::State::load()?;
    let rec = st
        .get_mut(id)
        .ok_or_else(|| anyhow::anyhow!("app não encontrado: {id}"))?;
    let (owner, name) = repo
        .split_once('/')
        .ok_or_else(|| anyhow::anyhow!("use owner/repo, ex: localsend/localsend"))?;
    let pat = pattern.unwrap_or("");
    rec.update_info = Some(format!("gh-releases-zsync|{owner}|{name}|latest|{pat}"));
    // sincroniza a versão atual com a última release, para não marcar update falso
    if let Ok(latest) = update::latest_version(rec) {
        rec.version = latest;
    }
    st.save()?;
    Ok(())
}

/// Compara a versão de um registro com a última release, sem carregar estado.
fn check_record(rec: &AppRecord, prereleases: bool) -> Result<(String, String)> {
    let cur = rec.version.clone();
    let latest = update::latest_version_with(rec, prereleases)?;
    if cur.is_empty() || cur == "0" {
        return Ok((latest.clone(), latest));
    }
    if update::versions_equal(&cur, &latest) {
        Ok((cur.clone(), cur))
    } else {
        Ok((cur, latest))
    }
}

/// Consulta a versão mais recente de um app (sem baixar).
pub fn check(id: &str) -> Result<(String, String)> {
    let mut st = state::State::load()?;
    let rec = st
        .get(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("app não encontrado: {id}"))?;
    let prereleases = settings::Settings::load().include_prereleases;
    let (cur, latest) = check_record(&rec, prereleases)?;
    // versão desconhecida ("0"/vazia): adota a atual sem sugerir update falso
    if rec.version.is_empty() || rec.version == "0" {
        if let Some(r) = st.get_mut(id) {
            r.version = latest.clone();
        }
        st.save()?;
    }
    Ok((cur, latest))
}

/// Remove backups `.old` mais antigos que `days` (0 = nunca). Devolve quantos
/// saíram. O revert deixa de funcionar depois do prazo, por desenho.
pub fn prune_old(days: u64) -> usize {
    use std::time::{Duration, SystemTime};
    if days == 0 {
        return 0;
    }
    let Some(cutoff) = SystemTime::now().checked_sub(Duration::from_secs(days * 86_400)) else {
        return 0;
    };
    let mut st = state::State::load().unwrap_or_default();
    let mut removed = 0;
    for rec in &mut st.apps {
        let old = format!("{}.old", rec.appimage_path);
        let stale = std::fs::metadata(&old)
            .and_then(|m| m.modified())
            .map(|m| m < cutoff)
            .unwrap_or(false);
        if stale && std::fs::remove_file(&old).is_ok() {
            rec.previous_version = None;
            removed += 1;
        }
    }
    if removed > 0 {
        let _ = st.save();
    }
    removed
}

/// Apaga todos os `.old` agora, sem esperar o prazo de retenção.
pub fn remove_all_old() -> usize {
    let mut st = state::State::load().unwrap_or_default();
    let mut removed = 0;
    for rec in &mut st.apps {
        let old = format!("{}.old", rec.appimage_path);
        if std::fs::remove_file(&old).is_ok() {
            rec.previous_version = None;
            removed += 1;
        }
    }
    if removed > 0 {
        let _ = st.save();
    }
    removed
}

/// Um app verificado, com a versão nova quando há atualização.
pub struct CheckedApp {
    pub id: String,
    pub name: String,
    pub cur: String,
    pub latest: Option<String>,
}

/// Resultado de uma verificação de todos os apps.
pub struct CheckAllOutcome {
    pub results: Vec<CheckedApp>,
    pub errors: Vec<(String, String)>,
    pub cancelled: bool,
}

/// Verifica todos os apps com fonte de atualização em paralelo.
///
/// `progress` recebe (app, quantos já terminaram, total) de qualquer worker.
/// É o mesmo laço usado pela GUI e pelo `check-all`, para os dois não
/// divergirem em concorrência, cancelamento ou coleta de erro.
pub fn check_all<F>(concurrency: usize, progress: F) -> CheckAllOutcome
where
    F: Fn(&AppRecord, usize, usize) + Sync,
{
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let apps: Vec<_> = list()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.update_info.is_some() && !a.pinned)
        .collect();
    let prereleases = settings::Settings::load().include_prereleases;
    let total = apps.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let results = Mutex::new(Vec::new());
    let errors = Mutex::new(Vec::new());
    let workers = total.min(concurrency.max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(a) = apps.get(i) else { break };
                    if update::cancelled() {
                        break;
                    }
                    progress(a, done.fetch_add(1, Ordering::Relaxed), total);
                    match check_record(a, prereleases) {
                        Ok((cur, latest)) if cur != latest => {
                            results.lock().unwrap().push(CheckedApp {
                                id: a.id.clone(),
                                name: a.name.clone(),
                                cur,
                                latest: Some(latest),
                            })
                        }
                        Ok((cur, _)) => results.lock().unwrap().push(CheckedApp {
                            id: a.id.clone(),
                            name: a.name.clone(),
                            cur,
                            latest: None,
                        }),
                        Err(e) => errors
                            .lock()
                            .unwrap()
                            .push((a.name.clone(), format!("{e:#}"))),
                    }
                }
            });
        }
    });
    CheckAllOutcome {
        results: results.into_inner().unwrap_or_default(),
        errors: errors.into_inner().unwrap_or_default(),
        cancelled: update::cancelled(),
    }
}

/// Configurações atuais.
pub fn settings() -> settings::Settings {
    settings::Settings::load()
}

/// Grava configurações.
pub fn save_settings(s: settings::Settings) -> Result<()> {
    s.save()
}

/// Importa integrações já existentes (ex.: feitas pelo Gear Lever) para o estado do Lever.
/// Importa integrações antigas só quando a pasta de `.desktop` mudou.
///
/// O scan lê todos os `.desktop` atrás de `Exec=` apontando para um AppImage.
/// A impressão digital usa só nomes, tamanhos e mtime (readdir), então um boot
/// sem mudanças não abre arquivo nenhum.
pub fn import_existing_if_changed() -> Result<usize> {
    let dir = install::desktop_dir();
    let stamp = install::cache_home().join("lever/import.stamp");
    let now = dir_fingerprint(&dir);
    if std::fs::read_to_string(&stamp).ok().as_deref() == Some(now.as_str()) {
        return Ok(0);
    }
    let added = import_existing()?;
    if let Some(parent) = stamp.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&stamp, now);
    Ok(added)
}

fn dir_fingerprint(dir: &std::path::Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut entries: Vec<(String, u128, u64)> = Vec::new();
    if let Ok(read) = std::fs::read_dir(dir) {
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let meta = entry.metadata().ok();
            let mtime = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let len = meta.map(|m| m.len()).unwrap_or(0);
            entries.push((name, mtime, len));
        }
    }
    entries.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    entries.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub fn import_existing() -> Result<usize> {
    let mut st = state::State::load()?;
    let mut added = 0usize;
    let dir = install::desktop_dir();
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(_) => return Ok(0),
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "desktop") {
            continue;
        }
        let raw = match std::fs::read_to_string(&p) {
            Ok(r) => r,
            Err(_) => continue,
        };
        // Exec pode vir como: env DESKTOPINTEGRATION=1 /caminho/app.AppImage %F
        let exec = raw
            .lines()
            .find_map(|l| l.strip_prefix("Exec="))
            .unwrap_or("")
            .split_whitespace()
            .map(|t| t.trim_matches('"').to_string())
            .find(|t| t.to_lowercase().ends_with(".appimage") && std::path::Path::new(t).exists());
        let Some(exec) = exec else { continue };
        let id = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if id.is_empty() || st.get(&id).is_some() {
            continue;
        }
        // já registrado com outro id: não duplica nem apaga a fonte já detectada
        if st.apps.iter().any(|a| a.appimage_path == exec) {
            continue;
        }
        let Ok(de) = desktop::parse(&id, &raw) else {
            continue;
        };
        let icon_path = std::path::Path::new(&exec)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string());
        let _ = icon_path;
        let mut rec = AppRecord {
            id,
            name: de.name,
            version: de.version,
            appimage_path: exec,
            desktop_path: p.to_string_lossy().to_string(),
            icon_name: de.icon,
            icon_path: None,
            update_info: de.update_info,
            args: Vec::new(),
            env: Vec::new(),
            signature: None,
            previous_version: None,
            pinned: false,
        };
        if rec.icon_name.is_empty() {
            rec.icon_name = rec.id.clone();
        }
        if let Ok(Some(icon)) = install::ensure_icon(&rec) {
            rec.icon_path = Some(icon);
        }
        st.upsert(rec);
        added += 1;
    }
    // sem importação nada mudou: reescrever o estado a cada abertura custava
    // lock + 13 KB de escrita antes da primeira pintura
    if added > 0 {
        st.save()?;
    }
    Ok(added)
}

/// Extrai/instala ícones faltantes para todos os apps registrados.
pub fn fix_icons() -> Result<usize> {
    let mut st = state::State::load()?;
    let mut fixed = 0;
    let mut apps = st.apps.clone();
    for rec in apps.iter_mut() {
        if rec.icon_name.contains('/') {
            let mut src = std::path::PathBuf::from(&rec.icon_name);
            if !src.exists() {
                src = std::path::PathBuf::from(format!("{}.png", rec.icon_name));
            }
            if let Ok(Some(p)) = install::write_icon_from_path(&src, &rec.id) {
                let _ = install::rewrite_icon_key(std::path::Path::new(&rec.desktop_path), &rec.id);
                rec.icon_name = rec.id.clone();
                rec.icon_path = Some(p);
                fixed += 1;
                continue;
            }
            rec.icon_name = rec.id.clone();
        }
        if let Ok(Some(icon)) = install::ensure_icon(rec) {
            rec.icon_path = Some(icon);
            fixed += 1;
        }
    }
    st.apps = apps;
    st.save()?;
    Ok(fixed)
}

/// Detecta fontes de atualização para apps que ainda não têm.
pub fn autodetect(apply: bool) -> Result<Vec<(String, String)>> {
    let mut st = state::State::load()?;
    let mut found = Vec::new();
    let mut apps = st.apps.clone();
    for rec in apps.iter_mut() {
        if rec.update_info.is_some() {
            continue;
        }
        if let Ok(Some(src)) = update::auto_detect(&rec.id, &rec.name) {
            let info = format!(
                "gh-releases-zsync|{}|{}|{}|{}",
                src.owner, src.repo, src.tag, src.pattern
            );
            found.push((rec.id.clone(), format!("{}/{}", src.owner, src.repo)));
            rec.update_info = Some(info);
            if let Ok(latest) = update::latest_version(rec) {
                rec.version = latest;
            }
        }
    }
    if apply {
        st.apps = apps;
        st.save()?;
    }
    Ok(found)
}

/// Detecta a fonte de update de um único app e guarda no estado.
pub fn autodetect_one(id: &str) -> Result<Option<String>> {
    let mut st = state::State::load()?;
    let rec = st
        .get(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("app não encontrado: {id}"))?;
    if rec.update_info.is_some() {
        return Ok(None);
    }
    let Some(src) = update::auto_detect(&rec.id, &rec.name)? else {
        return Ok(None);
    };
    let info = format!(
        "gh-releases-zsync|{}|{}|{}|{}",
        src.owner, src.repo, src.tag, src.pattern
    );
    if let Some(r) = st.get_mut(id) {
        r.update_info = Some(info);
    }
    st.save()?;
    Ok(Some(format!("{}/{}", src.owner, src.repo)))
}

/// Remove registros duplicados que apontam para o mesmo AppImage.
pub fn dedupe() -> Result<usize> {
    let mut st = state::State::load()?;
    let mut seen: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut drop: Vec<String> = Vec::new();
    for a in &st.apps {
        match seen.get(&a.appimage_path) {
            None => {
                seen.insert(a.appimage_path.clone(), a.id.clone());
            }
            Some(keep) => {
                // mantém o registro com fonte de update; senão, o que casa com o arquivo
                let keep_has = st
                    .get(keep)
                    .map(|k| k.update_info.is_some())
                    .unwrap_or(false);
                let file_stem = std::path::Path::new(&a.appimage_path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                if keep_has && a.update_info.is_none() {
                    drop.push(a.id.clone());
                } else if a.id == file_stem && keep != &file_stem {
                    drop.push(keep.clone());
                } else {
                    drop.push(a.id.clone());
                }
            }
        }
    }
    let mut n = 0;
    for id in drop {
        if let Some(rec) = st.get(&id).cloned() {
            let _ = install::unintegrate(&rec, false);
            st.remove(&id);
            n += 1;
        }
    }
    st.save()?;
    Ok(n)
}

/// Define argumentos e variáveis de ambiente usados ao abrir o app.
pub fn set_launch(id: &str, args: Vec<String>, env: Vec<(String, String)>) -> Result<()> {
    let mut st = state::State::load()?;
    let rec = st
        .get_mut(id)
        .ok_or_else(|| anyhow::anyhow!("app não encontrado: {id}"))?;
    rec.args = args;
    rec.env = env;
    let exec = desktop::exec_line(&rec.appimage_path, &rec.args, &rec.env);
    install::rewrite_exec(Path::new(&rec.desktop_path), &exec)?;
    st.save()?;
    Ok(())
}

/// Volta para o binário guardado em `<app>.old` depois de uma atualização.
pub fn revert(id: &str) -> Result<()> {
    let mut st = state::State::load()?;
    let rec = st
        .get(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("app não encontrado: {id}"))?;
    let current = PathBuf::from(&rec.appimage_path);
    let old = PathBuf::from(format!("{}.old", rec.appimage_path));
    if !old.exists() {
        anyhow::bail!("sem versão anterior guardada");
    }
    let tmp = PathBuf::from(format!("{}.swap", rec.appimage_path));
    std::fs::rename(&current, &tmp)?;
    if let Err(e) = std::fs::rename(&old, &current) {
        // devolve o atual ao lugar em vez de deixar o app sem binário
        let _ = std::fs::rename(&tmp, &current);
        return Err(e).map_err(|e| anyhow::anyhow!("trocar para a versão anterior: {e}"));
    }
    if std::fs::rename(&tmp, &old).is_err() {
        // mantém o binário atual ao lado, com outro nome, em vez de perdê-lo
        let _ = std::fs::rename(&tmp, format!("{}.swap", rec.appimage_path));
    }
    let cfg = settings::Settings::load();
    let fresh = install::integrate(&current, &cfg).ok();
    let version = rec.previous_version.clone().unwrap_or_else(|| "0".into());
    if let Some(r) = st.get_mut(id) {
        if let Some(fresh) = fresh {
            r.name = fresh.name;
            r.icon_path = fresh.icon_path;
            r.icon_name = fresh.icon_name;
            r.desktop_path = fresh.desktop_path;
            r.appimage_path = fresh.appimage_path;
        }
        r.version = version.clone();
        r.previous_version = None;
        let nv = desktop::norm_version(id, &version);
        if !nv.is_empty() && nv != "0" {
            let _ = install::set_version_key(Path::new(&r.desktop_path), &nv);
        }
    }
    st.save()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn impressao_digital_muda_com_a_pasta() {
        let dir = std::env::temp_dir().join(format!("lever-fp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let before = super::dir_fingerprint(&dir);
        std::fs::write(dir.join("x.desktop"), b"[Desktop Entry]").unwrap();
        let after = super::dir_fingerprint(&dir);
        assert_ne!(before, after);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
