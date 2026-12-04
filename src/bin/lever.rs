use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "lever", version, about = "Integra e atualiza AppImages (Rust puro)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Integra um AppImage no menu de aplicativos
    Integrate { path: PathBuf },
    /// Abre (integra) o AppImage indicado, como o handler do desktop
    Open { path: PathBuf },
    /// Volta para a versão anterior guardada
    Revert { id: String },
    /// Lista os AppImages integrados
    List {
        /// Saída em JSON
        #[arg(long)]
        json: bool,
    },
    /// Remove a integração
    Remove { id: String },
    /// Verifica e aplica atualização
    Update { id: String },
    /// Atualiza todos (só os que têm update info)
    UpdateAll,
    /// Mostra metadados de um AppImage sem integrar
    Inspect { path: PathBuf },
    /// Consulta a versão mais recente sem baixar
    Check { id: String },
    /// Consulta todos os apps (sem baixar)
    CheckAll,
    /// Importa integrações existentes (Gear Lever e outras)
    Import,
    /// Extrai ícones faltantes
    FixIcons,
    /// Regenera .desktop/ícones de todos os apps (Nome sem versão, X-AppImage-Version)
    FixDesktop,
    /// Audita contraste WCAG de todos os temas do Omarchy
    Contrast,
    /// Remove registros duplicados do mesmo AppImage
    Dedupe,
    /// Detecta fontes de atualização no GitHub
    Autodetect {
        /// Salva as fontes encontradas
        #[arg(long)]
        apply: bool,
    },
    /// Define a origem de update manualmente (owner/repo do GitHub)
    SetUpdate {
        id: String,
        repo: String,
        pattern: Option<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Integrate { path } => {
            let rec = lever_core::integrate(&path)?;
            println!("integrado: {} ({}) -> {}", rec.name, rec.id, rec.desktop_path);
        }
        Cmd::Open { path } => {
            let rec = lever_core::integrate(&path)?;
            println!("integrado: {} ({})", rec.name, rec.id);
        }
        Cmd::Revert { id } => {
            lever_core::revert(&id)?;
            println!("revertido: {id}");
        }
        Cmd::List { json } => {
            let apps = lever_core::list()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&apps)?);
            } else {
                if apps.is_empty() {
                    println!("nenhum AppImage integrado");
                }
                for a in apps {
                    println!("{:<24} {:<12} {} {}", a.id, a.version, a.name, a.update_info.is_some().then_some("[upd]").unwrap_or(""));
                }
            }
        }
        Cmd::Remove { id } => {
            lever_core::remove(&id)?;
            println!("removido: {id}");
        }
        Cmd::Update { id } => match lever_core::update(&id)? {
            Some(v) => println!("atualizado {id} -> {v}"),
            None => println!("{id} já está atualizado"),
        },
        Cmd::UpdateAll => {
            for a in lever_core::list()? {
                if a.update_info.is_none() {
                    continue;
                }
                match lever_core::update(&a.id) {
                    Ok(Some(v)) => println!("{} -> {v}", a.id),
                    Ok(None) => println!("{} já atualizado", a.id),
                    Err(e) => eprintln!("{}: erro: {e:#}", a.id),
                }
            }
        }
        Cmd::Check { id } => {
            let (cur, latest) = lever_core::check(&id)?;
            if cur == latest {
                println!("{id}: atualizado ({cur})");
            } else {
                println!("{id}: {cur} -> {latest} (update disponível)");
            }
        }
        Cmd::Dedupe => {
            let n = lever_core::dedupe()?;
            println!("{n} registro(s) duplicado(s) removido(s)");
        }
        Cmd::Autodetect { apply } => {
            let found = lever_core::autodetect(apply)?;
            for (id, repo) in &found {
                println!("{id} -> {repo}");
            }
            println!("{} fonte(s) {}", found.len(), if apply { "salva(s)" } else { "encontrada(s) (use --apply)" });
        }
        Cmd::Contrast => {
            use lever_core::ui::{contrast_ratio, palette_for, MIN_CONTRAST};
            let mut dirs = Vec::new();
            for base in [
                std::path::PathBuf::from("/usr/share/omarchy/themes"),
                lever_core::install::home().join(".config/omarchy/themes"),
            ] {
                if let Ok(rd) = std::fs::read_dir(&base) {
                    for e in rd.flatten() {
                        if e.path().join("colors.toml").exists() {
                            dirs.push(e.path());
                        }
                    }
                }
            }
            dirs.sort();
            println!("{:<22} {:>10} {:>10} {:>10} {:>10}  status", "tema", "txt/fundo", "sec/card", "btn/accent", "danger/card");
            let mut fails = 0;
            for d in dirs {
                let Some(p) = palette_for(&d) else { continue };
                let a = contrast_ratio(p.text, p.window);
                let b = contrast_ratio(p.text_dim, p.surface);
                let c = contrast_ratio(p.on_accent, p.accent);
                let e = contrast_ratio(p.danger, p.surface);
                let ok = [a, b, c, e].iter().all(|v| *v >= MIN_CONTRAST);
                if !ok {
                    fails += 1;
                }
                println!(
                    "{:<22} {:>8.2}:1 {:>8.2}:1 {:>8.2}:1 {:>8.2}:1  {}",
                    d.file_name().unwrap().to_string_lossy(),
                    a, b, c, e,
                    if ok { "ok" } else { "FALHA" }
                );
            }
            println!("\n{fails} tema(s) abaixo de {MIN_CONTRAST}:1");
        }
        Cmd::FixIcons => {
            let n = lever_core::fix_icons()?;
            println!("{n} ícone(s) instalado(s)");
        }
        Cmd::FixDesktop => {
            let mut n = 0;
            for a in lever_core::list()? {
                match lever_core::integrate(std::path::Path::new(&a.appimage_path)) {
                    Ok(r) => {
                        println!("regerado: {} ({})", r.name, r.id);
                        n += 1;
                    }
                    Err(e) => eprintln!("erro: {}: {e:#}", a.id),
                }
            }
            println!("{n} .desktop(s) regerado(s)");
        }
        Cmd::Import => {
            let n = lever_core::import_existing()?;
            println!("{n} integração(ões) importada(s)");
        }
        Cmd::CheckAll => {
            let mut n = 0;
            for a in lever_core::list()? {
                if a.update_info.is_none() {
                    continue;
                }
                match lever_core::check(&a.id) {
                    Ok((cur, latest)) if cur != latest => {
                        n += 1;
                        println!("update disponível: {} ({} -> {})", a.name, cur, latest);
                    }
                    Ok(_) => println!("atualizado: {}", a.name),
                    Err(e) => println!("erro: {} ({e:#})", a.name),
                }
            }
            println!("total com update: {n}");
        }
        Cmd::SetUpdate { id, repo, pattern } => {
            lever_core::set_update(&id, &repo, pattern.as_deref())?;
            println!("{id}: update definido para {repo}");
        }
        Cmd::Inspect { path } => {
            let off = lever_core::appimage::find_squashfs_offset(&path)?;
            let comp = lever_core::appimage::compression_at(&path, off)?;
            println!("offset: {off}  compressão: {comp:?}");
            let entries = lever_core::appimage::extract_all(&path)?;
            println!("{} entradas", entries.len());
            if let Some(de) = lever_core::appimage::pick_desktop(&entries, None) {
                let raw = String::from_utf8_lossy(&de.data);
                let entry = lever_core::desktop::parse("inspect", &raw)?;
                println!("desktop: {} | nome: {} | versão: {} | icon: {}", de.path.display(), entry.name, entry.version, entry.icon);
                println!("update: {:?}", entry.update_info);
            }
            println!(
                "assinatura: {}",
                lever_core::signature::inspect(&path).unwrap_or_else(|| "nenhuma".into())
            );
        }
    }
    Ok(())
}
