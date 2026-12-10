use anyhow::{Context, Result};
use std::path::PathBuf;

enum Cmd {
    Integrate {
        path: PathBuf,
    },
    Open {
        path: PathBuf,
    },
    Revert {
        id: String,
    },
    List {
        json: bool,
    },
    Remove {
        id: String,
    },
    Pin {
        id: String,
    },
    Unpin {
        id: String,
    },
    Prune {
        days: Option<u64>,
    },
    Update {
        id: String,
    },
    UpdateAll,
    Inspect {
        path: PathBuf,
    },
    Check {
        id: String,
    },
    CheckAll,
    Notify,
    Import,
    FixIcons,
    FixDesktop,
    Contrast,
    Dedupe,
    Autodetect {
        apply: bool,
    },
    SetUpdate {
        id: String,
        repo: String,
        pattern: Option<String>,
    },
}

fn print_help() {
    println!(
        "Integrate and update AppImages (pure Rust)\n\n\
         Usage: lever <COMMAND>\n\n\
         Commands:\n\
         \x20 integrate <PATH>     Integrate an AppImage into the app menu\n\
         \x20 open <PATH>          Open (integrate) the given AppImage\n\
         \x20 revert <ID>          Go back to the previously saved version\n\
         \x20 list [--json]        List integrated AppImages\n\
         \x20 remove <ID>          Remove the app (entry, icon and AppImage)\n\
         \x20 pin <ID>             Stop updating this app\n\
         \x20 unpin <ID>           Allow updates again\n\
         \x20 prune [DAYS]         Delete .old backups older than DAYS (30)\n\
         \x20 update <ID>          Check and apply an update\n\
         \x20 update-all           Update every app that has an update source\n\
         \x20 inspect <PATH>       Show an AppImage's metadata without integrating\n\
         \x20 check <ID>           Check the latest version without downloading\n\
         \x20 check-all            Check every app (no download)\n\
         \x20 notify               Check and show a desktop notification\n\
         \x20 import               Import existing integrations\n\
         \x20 fix-icons            Extract missing icons\n\
         \x20 fix-desktop          Regenerate .desktop/icons for every app\n\
         \x20 contrast             Audit WCAG contrast of every Omarchy theme\n\
         \x20 dedupe               Remove duplicate records for the same AppImage\n\
         \x20 autodetect [--apply] Detect update sources on GitHub\n\
         \x20 set-update <ID> <OWNER/REPO> [PATTERN]\n\n\
         Options:\n\
         \x20 -h, --help           Print help\n\
         \x20 -V, --version        Print version"
    );
}

fn parse_args() -> Result<Cmd> {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        print_help();
        std::process::exit(2);
    };
    if command == "-h" || command == "--help" || command == "help" {
        print_help();
        std::process::exit(0);
    }
    if command == "-V" || command == "--version" {
        println!("lever {}", env!("CARGO_PKG_VERSION"));
        std::process::exit(0);
    }
    let rest: Vec<String> = args.collect();
    let need = |i: usize, what: &str| -> Result<String> {
        rest.get(i)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("faltou {what} (use --help)"))
    };
    let cmd = match command.as_str() {
        "integrate" => Cmd::Integrate {
            path: PathBuf::from(need(0, "o caminho do AppImage")?),
        },
        "open" => Cmd::Open {
            path: PathBuf::from(need(0, "o caminho do AppImage")?),
        },
        "revert" => Cmd::Revert {
            id: need(0, "o id")?,
        },
        "list" => Cmd::List {
            json: rest.iter().any(|a| a == "--json"),
        },
        "remove" => Cmd::Remove {
            id: need(0, "o id")?,
        },
        "pin" => Cmd::Pin {
            id: need(0, "o id")?,
        },
        "unpin" => Cmd::Unpin {
            id: need(0, "o id")?,
        },
        "prune" => Cmd::Prune {
            days: rest
                .first()
                .map(|d| d.parse::<u64>().context("dias inválidos"))
                .transpose()?,
        },
        "update" => Cmd::Update {
            id: need(0, "o id")?,
        },
        "update-all" => Cmd::UpdateAll,
        "inspect" => Cmd::Inspect {
            path: PathBuf::from(need(0, "o caminho do AppImage")?),
        },
        "check" => Cmd::Check {
            id: need(0, "o id")?,
        },
        "check-all" => Cmd::CheckAll,
        "notify" => Cmd::Notify,
        "import" => Cmd::Import,
        "fix-icons" => Cmd::FixIcons,
        "fix-desktop" => Cmd::FixDesktop,
        "contrast" => Cmd::Contrast,
        "dedupe" => Cmd::Dedupe,
        "autodetect" => Cmd::Autodetect {
            apply: rest.iter().any(|a| a == "--apply"),
        },
        "set-update" => Cmd::SetUpdate {
            id: need(0, "o id")?,
            repo: need(1, "o repositório owner/repo")?,
            pattern: rest.get(2).cloned(),
        },
        other => anyhow::bail!("comando desconhecido: {other} (use --help)"),
    };
    match &cmd {
        Cmd::List { .. } => {
            if let Some(extra) = rest.iter().find(|a| *a != "--json") {
                anyhow::bail!("argumento sobrando: {extra}");
            }
        }
        Cmd::Autodetect { .. } => {
            if let Some(extra) = rest.iter().find(|a| *a != "--apply") {
                anyhow::bail!("argumento sobrando: {extra}");
            }
        }
        Cmd::SetUpdate { .. } => {
            if let Some(extra) = rest.get(3) {
                anyhow::bail!("argumento sobrando: {extra}");
            }
        }
        Cmd::Integrate { .. }
        | Cmd::Open { .. }
        | Cmd::Inspect { .. }
        | Cmd::Revert { .. }
        | Cmd::Remove { .. }
        | Cmd::Pin { .. }
        | Cmd::Unpin { .. }
        | Cmd::Prune { .. }
        | Cmd::Update { .. }
        | Cmd::Check { .. } => {
            if let Some(extra) = rest.get(1) {
                anyhow::bail!("argumento sobrando: {extra}");
            }
        }
        _ => {
            if let Some(extra) = rest.first() {
                anyhow::bail!("argumento sobrando: {extra}");
            }
        }
    }
    Ok(cmd)
}

fn main() -> Result<()> {
    match parse_args()? {
        Cmd::Integrate { path } => {
            let rec = lever_core::integrate(&path)?;
            println!(
                "integrated: {} ({}) -> {}",
                rec.name, rec.id, rec.desktop_path
            );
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
                    println!(
                        "{:<24} {:<12} {} {}",
                        a.id,
                        a.version,
                        a.name,
                        if a.update_info.is_some() { "[upd]" } else { "" }
                    );
                }
            }
        }
        Cmd::Remove { id } => {
            lever_core::remove(&id, false)?;
            println!("removed: {id}");
        }
        Cmd::Pin { id } => {
            let mut st = lever_core::state::State::load()?;
            let rec = st
                .get_mut(&id)
                .ok_or_else(|| anyhow::anyhow!("app não encontrado: {id}"))?;
            rec.pinned = true;
            st.save()?;
            println!("pinned: {id}");
        }
        Cmd::Unpin { id } => {
            let mut st = lever_core::state::State::load()?;
            let rec = st
                .get_mut(&id)
                .ok_or_else(|| anyhow::anyhow!("app não encontrado: {id}"))?;
            rec.pinned = false;
            st.save()?;
            println!("unpinned: {id}");
        }
        Cmd::Prune { days } => {
            let days = days.unwrap_or_else(|| lever_core::settings::Settings::load().keep_old_days);
            let n = lever_core::prune_old(days);
            println!("removed {n} old backup(s)");
        }
        Cmd::Update { id } => match lever_core::update(&id)? {
            Some(v) => println!("updated {id} -> {v}"),
            None => println!("{id} is already up to date"),
        },
        Cmd::UpdateAll => {
            for a in lever_core::list()? {
                if a.update_info.is_none() || a.pinned {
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
            println!(
                "{} source(s) {}",
                found.len(),
                if apply {
                    "saved"
                } else {
                    "found (use --apply)"
                }
            );
        }
        Cmd::Contrast => {
            use lever_core::ui::{MIN_CONTRAST, contrast_ratio, palette_for};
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
            println!(
                "{:<22} {:>10} {:>10} {:>10} {:>10}  status",
                "theme", "text/bg", "dim/card", "btn/accent", "danger/card"
            );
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
                    a,
                    b,
                    c,
                    e,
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
        Cmd::Notify => {
            let settings = lever_core::settings::Settings::load();
            if !settings.notify_updates {
                return Ok(());
            }
            let outcome = lever_core::check_all(6, |_, _, _| {});
            let mut lines = Vec::new();
            for hit in outcome.results {
                if let Some(latest) = hit.latest {
                    lines.push(format!("{} {} -> {}", hit.name, hit.cur, latest));
                }
            }
            if lines.is_empty() {
                return Ok(());
            }
            let title = lever_core::i18n::tf(
                "Lever: {} AppImage(s) with updates",
                &[&lines.len().to_string()],
            );
            let body = lines.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
            let sent = std::process::Command::new("omarchy-notification-send")
                .args(["--app-name", "Lever", "-g", "󰚰", &title, &body])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !sent {
                for line in &lines {
                    println!("update available: {line}");
                }
            }
        }
        Cmd::Import => {
            let n = lever_core::import_existing()?;
            println!("{n} integration(s) imported");
        }
        Cmd::CheckAll => {
            enum Line {
                Update(String, String, String),
                Current(String),
                Error(String),
            }
            let outcome = lever_core::check_all(6, |_, _, _| {});
            let mut results: Vec<Line> = outcome
                .results
                .into_iter()
                .map(|h| match h.latest {
                    Some(latest) => Line::Update(h.name, h.cur, latest),
                    None => Line::Current(h.name),
                })
                .collect();
            results.extend(
                outcome
                    .errors
                    .into_iter()
                    .map(|(name, error)| Line::Error(format!("{name} ({error})"))),
            );
            results.sort_by(|a, b| match (a, b) {
                (Line::Update(x, ..), Line::Update(y, ..))
                | (Line::Current(x), Line::Current(y))
                | (Line::Error(x), Line::Error(y)) => x.cmp(y),
                _ => std::cmp::Ordering::Equal,
            });
            let mut n = 0;
            for line in results {
                match line {
                    Line::Update(name, cur, latest) => {
                        n += 1;
                        println!("update available: {name} ({cur} -> {latest})");
                    }
                    Line::Current(name) => println!("up to date: {name}"),
                    Line::Error(msg) => println!("error: {msg}"),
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
                println!(
                    "desktop: {} | name: {} | version: {} | icon: {}",
                    de.path.display(),
                    entry.name,
                    entry.version,
                    entry.icon
                );
                println!("update: {:?}", entry.update_info);
            }
            let sig = lever_core::signature::inspect(&path);
            let label = match sig.as_deref() {
                Some("sha256-ok") => "hash matches (integrity)",
                Some("pgp-ok") => "PGP signature verified",
                Some("minisign-ok") => "Minisign signature verified",
                Some("unverified") => "signature present, not verified",
                Some("mismatch") => "hash or signature mismatch",
                _ => "none",
            };
            println!("signature: {label}");
        }
    }
    Ok(())
}
