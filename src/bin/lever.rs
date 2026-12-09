use anyhow::Result;
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "lever", version, about = "Integrate and update AppImages (pure Rust)")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Integrate an AppImage into the app menu
    Integrate { path: PathBuf },
    /// Open (integrate) the given AppImage, like the desktop handler
    Open { path: PathBuf },
    /// Go back to the previously saved version
    Revert { id: String },
    /// List integrated AppImages
    List {
        /// JSON output
        #[arg(long)]
        json: bool,
    },
    /// Remove the integration
    Remove { id: String },
    /// Check and apply an update
    Update { id: String },
    /// Update every app that has an update source
    UpdateAll,
    /// Show an AppImage's metadata without integrating it
    Inspect { path: PathBuf },
    /// Check the latest version without downloading
    Check { id: String },
    /// Check every app (no download)
    CheckAll,
    /// Import existing integrations (Gear Lever and others)
    Import,
    /// Extract missing icons
    FixIcons,
    /// Regenerate .desktop/icons for every app (name without version, X-AppImage-Version)
    FixDesktop,
    /// Audit WCAG contrast of every Omarchy theme
    Contrast,
    /// Remove duplicate records for the same AppImage
    Dedupe,
    /// Detect update sources on GitHub
    Autodetect {
        /// Save the sources found
        #[arg(long)]
        apply: bool,
    },
    /// Set the update source manually (GitHub owner/repo)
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
            println!("integrated: {} ({}) -> {}", rec.name, rec.id, rec.desktop_path);
        }
        Cmd::Open { path } => {
            let rec = lever_core::integrate(&path)?;
            println!("integrated: {} ({})", rec.name, rec.id);
        }
        Cmd::Revert { id } => {
            lever_core::revert(&id)?;
            println!("reverted: {id}");
        }
        Cmd::List { json } => {
            let apps = lever_core::list()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&apps)?);
            } else {
                if apps.is_empty() {
                    println!("no AppImage integrated");
                }
                for a in apps {
                    println!("{:<24} {:<12} {} {}", a.id, a.version, a.name, a.update_info.is_some().then_some("[upd]").unwrap_or(""));
                }
            }
        }
        Cmd::Remove { id } => {
            lever_core::remove(&id, false)?;
            println!("removed: {id}");
        }
        Cmd::Update { id } => match lever_core::update(&id)? {
            Some(v) => println!("updated {id} -> {v}"),
            None => println!("{id} is already up to date"),
        },
        Cmd::UpdateAll => {
            for a in lever_core::list()? {
                if a.update_info.is_none() {
                    continue;
                }
                match lever_core::update(&a.id) {
                    Ok(Some(v)) => println!("{} -> {v}", a.id),
                    Ok(None) => println!("{} already up to date", a.id),
                    Err(e) => eprintln!("{}: error: {e:#}", a.id),
                }
            }
        }
        Cmd::Check { id } => {
            let (cur, latest) = lever_core::check(&id)?;
            if cur == latest {
                println!("{id}: up to date ({cur})");
            } else {
                println!("{id}: {cur} -> {latest} (update available)");
            }
        }
        Cmd::Dedupe => {
            let n = lever_core::dedupe()?;
            println!("{n} duplicate record(s) removed");
        }
        Cmd::Autodetect { apply } => {
            let found = lever_core::autodetect(apply)?;
            for (id, repo) in &found {
                println!("{id} -> {repo}");
            }
            println!("{} source(s) {}", found.len(), if apply { "saved" } else { "found (use --apply)" });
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
            println!("{:<22} {:>10} {:>10} {:>10} {:>10}  status", "theme", "text/bg", "dim/card", "btn/accent", "danger/card");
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
                    if ok { "ok" } else { "FAIL" }
                );
            }
            println!("\n{fails} theme(s) below {MIN_CONTRAST}:1");
        }
        Cmd::FixIcons => {
            let n = lever_core::fix_icons()?;
            println!("{n} icon(s) installed");
        }
        Cmd::FixDesktop => {
            let mut n = 0;
            for a in lever_core::list()? {
                match lever_core::integrate(std::path::Path::new(&a.appimage_path)) {
                    Ok(r) => {
                        println!("regenerated: {} ({})", r.name, r.id);
                        n += 1;
                    }
                    Err(e) => eprintln!("error: {}: {e:#}", a.id),
                }
            }
            println!("{n} .desktop(s) regenerated");
        }
        Cmd::Import => {
            let n = lever_core::import_existing()?;
            println!("{n} integration(s) imported");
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
                        println!("update available: {} ({} -> {})", a.name, cur, latest);
                    }
                    Ok(_) => println!("up to date: {}", a.name),
                    Err(e) => println!("error: {} ({e:#})", a.name),
                }
            }
            println!("total with updates: {n}");
        }
        Cmd::SetUpdate { id, repo, pattern } => {
            lever_core::set_update(&id, &repo, pattern.as_deref())?;
            println!("{id}: update source set to {repo}");
        }
        Cmd::Inspect { path } => {
            let off = lever_core::appimage::find_squashfs_offset(&path)?;
            let comp = lever_core::appimage::compression_at(&path, off)?;
            println!("offset: {off}  compression: {comp:?}");
            let entries = lever_core::appimage::extract_all(&path)?;
            println!("{} entries", entries.len());
            if let Some(de) = lever_core::appimage::pick_desktop(&entries, None) {
                let raw = String::from_utf8_lossy(&de.data);
                let entry = lever_core::desktop::parse("inspect", &raw)?;
                println!("desktop: {} | name: {} | version: {} | icon: {}", de.path.display(), entry.name, entry.version, entry.icon);
                println!("update: {:?}", entry.update_info);
            }
            println!(
                "signature: {}",
                lever_core::signature::inspect(&path).unwrap_or_else(|| "none".into())
            );
        }
    }
    Ok(())
}
