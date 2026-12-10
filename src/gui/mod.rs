//! Estado e interface da GUI (iced).

use crate::i18n;
use crate::settings::Settings;
use crate::ui;
use iced::widget::image;
use iced::{Alignment, Element, Font, Length, Subscription, Task};
use std::path::PathBuf;
use std::time::Duration;

mod handlers;
mod views;

const BODY: Font = Font {
    family: iced::font::Family::Name("Fira Sans"),
    ..Font::DEFAULT
};

const SEMIBOLD: Font = Font {
    family: iced::font::Family::Name("Fira Sans"),
    weight: iced::font::Weight::Semibold,
    ..Font::DEFAULT
};

/// Texto com a fonte do Omarchy (Fira Sans), não a serif de fallback.
fn tx<'a>(
    s: impl iced::widget::text::IntoFragment<'a>,
) -> iced::widget::Text<'a, iced::Theme, iced::Renderer> {
    iced::widget::text(s).font(BODY)
}

#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub version: String,
    pub has_update: bool,
    pub new_version: Option<String>,
    pub folder: String,
    pub file: String,
    pub pinned: bool,
    pub icon: Option<Icon>,
}

#[derive(Debug, Clone)]
pub enum Icon {
    Png(image::Handle),
}

fn load_icon(path: Option<&str>) -> Option<Icon> {
    let p = path?;
    let path = std::path::Path::new(p);
    if !path.exists() {
        return None;
    }
    // SVG e PNG caem no mesmo cache RGBA.

    // PNG/SVG: decodifica e reduz uma vez. Reamostrar o ícone original (512px)
    // a cada frame era o que travava a rolagem no renderer de CPU.
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, image::Handle>>,
    > = std::sync::OnceLock::new();
    let mtime = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = format!("{}|{mtime}", path.display());
    let cache = CACHE.get_or_init(Default::default);
    if let Some(h) = cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return Some(Icon::Png(h));
    }
    let handle = thumbnail_handle(path, mtime)?;
    if let Ok(mut c) = cache.lock() {
        c.insert(key, handle.clone());
    }
    Some(Icon::Png(handle))
}

/// Ícone 72px, em RGBA cru no cache (sem decodificar PNG a cada abertura).
fn thumbnail_handle(path: &std::path::Path, mtime: u64) -> Option<image::Handle> {
    use std::hash::{Hash, Hasher};
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let dir = crate::install::cache_home().join("lever/icons");
    migrate_icon_cache(&dir);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    let file = dir.join(format!("{:016x}.rgba", hasher.finish()));
    let cached_mtime = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if cached_mtime >= mtime
        && let Some((w, h, rgba)) = read_thumb(&file)
    {
        return Some(image::Handle::from_rgba(w, h, rgba));
    }
    let (w, h, rgba) = if ext == "svg" {
        decode_svg(path)?
    } else {
        decode_png(path)?
    };
    let (w, h, rgba) = thumb_rgba(w, h, &rgba, 72);
    let _ = std::fs::create_dir_all(&dir);
    let _ = write_thumb(&file, w, h, &rgba);
    Some(image::Handle::from_rgba(w, h, rgba))
}

/// Uma vez: os thumbnails antigos em PNG não são mais lidos; some com eles.
fn migrate_icon_cache(dir: &std::path::Path) {
    static ONCE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| {
        let marker = dir.join(".rgba");
        if marker.exists() {
            return;
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().extension().is_some_and(|ext| ext == "png") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        let _ = std::fs::write(marker, b"");
    });
}

/// Rasteriza um SVG para RGBA8. Ícones de AppImage são frequentemente SVG-only.
fn decode_svg(path: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
    let data = std::fs::read(path).ok()?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let (w0, h0) = (size.width(), size.height());
    if !(w0 > 0.0 && h0 > 0.0) {
        return None;
    }
    // renderiza em 256 px e deixa o thumb reduzir; escala limitada para SVG
    // com viewBox minúsculo não virar bitmap gigante.
    let scale = (256.0 / w0.max(h0)).min(8.0);
    let w = (w0 * scale).ceil().max(1.0) as u32;
    let h = (h0 * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some((w, h, pixmap.take_demultiplied()))
}

/// Decodifica um PNG para RGBA8. Paleta, transparência e 16 bits viram RGBA.
fn decode_png(path: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 0xff])
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 0xff]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some((info.width, info.height, rgba))
}

/// Reduz para caber em `max`, preservando a proporção. Média de caixa com alfa
/// pré-multiplicado, para a borda não escurecer.
fn thumb_rgba(w: u32, h: u32, rgba: &[u8], max: u32) -> (u32, u32, Vec<u8>) {
    if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
        return (0, 0, Vec::new());
    }
    let (tw, th) = if w <= max && h <= max {
        (w, h)
    } else if w >= h {
        (max, (h * max / w).max(1))
    } else {
        ((w * max / h).max(1), max)
    };
    if (tw, th) == (w, h) {
        return (w, h, rgba.to_vec());
    }
    let mut out = vec![0u8; (tw * th * 4) as usize];
    for ty in 0..th {
        let y0 = ty * h / th;
        let y1 = ((ty + 1) * h / th).max(y0 + 1);
        for tx in 0..tw {
            let x0 = tx * w / tw;
            let x1 = ((tx + 1) * w / tw).max(x0 + 1);
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * w + x) * 4) as usize;
                    let alpha = rgba[i + 3] as u64;
                    r += rgba[i] as u64 * alpha;
                    g += rgba[i + 1] as u64 * alpha;
                    b += rgba[i + 2] as u64 * alpha;
                    a += alpha;
                    n += 1;
                }
            }
            let o = ((ty * tw + tx) * 4) as usize;
            out[o] = r.checked_div(a).unwrap_or(0) as u8;
            out[o + 1] = g.checked_div(a).unwrap_or(0) as u8;
            out[o + 2] = b.checked_div(a).unwrap_or(0) as u8;
            out[o + 3] = a.checked_div(n).unwrap_or(0) as u8;
        }
    }
    (tw, th, out)
}

const THUMB_MAGIC: &[u8; 4] = b"LVR1";

fn write_thumb(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) -> Option<()> {
    let mut buf = Vec::with_capacity(8 + rgba.len());
    buf.extend_from_slice(THUMB_MAGIC);
    buf.extend_from_slice(&(w as u16).to_le_bytes());
    buf.extend_from_slice(&(h as u16).to_le_bytes());
    buf.extend_from_slice(rgba);
    std::fs::write(path, buf).ok()
}

fn read_thumb(path: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
    let raw = std::fs::read(path).ok()?;
    if raw.len() < 8 || &raw[..4] != THUMB_MAGIC {
        return None;
    }
    let w = u16::from_le_bytes([raw[4], raw[5]]) as u32;
    let h = u16::from_le_bytes([raw[6], raw[7]]) as u32;
    let body = &raw[8..];
    if body.len() != (w * h * 4) as usize {
        return None;
    }
    Some((w, h, body.to_vec()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    List,
    Settings,
}

pub struct App {
    pub items: Vec<Item>,
    loaded: bool,
    boot_check: bool,
    filter: String,
    busy: Option<String>,
    toast: Option<String>,
    mode: Mode,
    confirm: Option<String>,
    confirm_purge: bool,
    confirm_paths: Vec<PathBuf>,
    expanded: Option<String>,
    error: Option<String>,
    opt_sig: Option<String>,
    opt_prev: Option<String>,
    updated: std::collections::HashSet<String>,
    handler_registered: bool,
    last_size: (f32, f32),
    progress_id: Option<String>,
    progress_label: Option<String>,
    source_edit: Option<String>,
    source_repo: String,
    source_pattern: String,
    opt_args: String,
    opt_env: String,
    pending: Option<PathBuf>,
    help: bool,
    selected: Option<usize>,
    old_days_input: String,
    pub settings: Settings,
}

/// Traz a janela para frente. No Wayland o cliente não se foca sozinho: no
/// Omarchy o dispatch do Hyprland resolve, e `gain_focus` é o pedido educado
/// para os outros compositores.
fn focus_window() -> Task<Msg> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        std::thread::spawn(|| {
            let script = r#"hl.dsp.focus({ window = "class:^(lever)$" })"#;
            let ok = std::process::Command::new("hyprctl")
                .args(["dispatch", script])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !ok {
                let _ = std::process::Command::new("hyprctl")
                    .args(["dispatch", "focuswindow", "class:^(lever)$"])
                    .output();
            }
        });
    }
    iced::window::latest().and_then(iced::window::gain_focus)
}

fn short_path(path: &std::path::Path) -> String {
    let home = crate::install::home();
    match path.strip_prefix(&home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

impl App {
    /// Estado vazio: a janela pode aparecer antes de ler o estado e os ícones.
    fn base() -> Self {
        Self::with_settings(Settings::load())
    }

    fn with_settings(settings: Settings) -> Self {
        Self {
            items: Vec::new(),
            loaded: false,
            boot_check: settings.check_updates_on_start,
            filter: std::env::var("LEVER_START_FILTER").unwrap_or_default(),
            busy: None,
            toast: None,
            mode: if std::env::var("LEVER_START_SETTINGS").is_ok() {
                Mode::Settings
            } else {
                Mode::List
            },
            confirm: None,
            confirm_purge: false,
            confirm_paths: Vec::new(),
            expanded: None,
            error: None,
            opt_sig: None,
            opt_prev: None,
            updated: std::collections::HashSet::new(),
            handler_registered: false,
            last_size: saved_window_size(),
            progress_id: None,
            progress_label: None,
            source_edit: std::env::var("LEVER_START_SOURCE").ok(),
            source_repo: String::new(),
            source_pattern: String::new(),
            opt_args: String::new(),
            opt_env: String::new(),
            pending: std::env::var_os("LEVER_OPEN").map(PathBuf::from),
            help: false,
            selected: None,
            old_days_input: settings.keep_old_days.to_string(),
            settings,
        }
    }
}

impl App {
    /// App vazio e determinístico para testes: não lê estado nem ícones reais.
    #[cfg(test)]
    fn test_app() -> Self {
        let mut app = Self::with_settings(Settings::default());
        app.loaded = true;
        app
    }
}

impl Default for App {
    fn default() -> Self {
        let mut app = Self::base();
        app.items = load_items();
        app
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Toggle {
    Move,
    ManageOutside,
    CheckOnStart,
    Notify,
    AutoDetect,
    Prereleases,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Reload,
    /// Lista pronta, lida fora da thread da UI.
    Loaded(Vec<Item>),
    /// Quantos AppImages o import de integrações existentes adicionou.
    Imported(usize),
    Filter(String),
    Dropped(PathBuf),
    /// Pedido de integração vindo de outra instância (handler do .AppImage).
    RequestOpen(PathBuf),
    /// Outra instância pediu para trazer a janela para frente.
    FocusWindow,
    ToggleRow(String),
    TogglePin(String),
    OldDays(String),
    DeleteBackups,
    DetectSource(String),
    DetectedSource(String, Option<String>),
    CopyError,
    DismissError,
    AddFile,
    Picked(Option<PathBuf>),
    Remove(String),
    ConfirmRemove(String),
    CancelConfirm,
    TogglePurge(bool),
    Update(String),
    UpdateAll,
    UpdateProgress {
        id: String,
        done: usize,
        total: usize,
        name: String,
    },
    UpdateSummary {
        updated: Vec<(String, String, String, String)>,
        checked: usize,
        errors: Vec<String>,
        cancelled: bool,
    },
    Updated {
        id: String,
        version: String,
    },
    CancelWork,
    CheckProgress {
        done: usize,
        total: usize,
        name: String,
    },
    Resized(iced::Size),
    CheckAll,
    Checked(Vec<(String, Option<String>)>, Vec<String>, bool),
    OpenFolder(String),
    Launch(String),
    SourceEdit(String),
    SourceRepo(String),
    SourcePattern(String),
    SaveOptions,
    SourceCancel,
    OptArgs(String),
    OptEnv(String),
    Revert(String),
    PickFolder,
    FolderPicked(Option<PathBuf>),
    FolderDefault,
    ConfirmOpen,
    CancelOpen,
    RegisterHandler,
    /// Resultado da consulta de quem é o app padrão para .AppImage.
    HandlerState(bool),
    ShowSettings,
    ShowList,
    Toggle(Toggle, bool),
    Toast(String),
    /// Aviso que não mexeu na lista: mantém os updates pendentes da verificação.
    Notice(String),
    Fail(String),
    ClearToast(String),
    Tick,
    ToggleHelp,
    MoveSel(i32),
    OpenSelected,
    Quit,
    Esc,
}

/// Limpa a versão para exibição: remove prefixo `v` e `id-`.
fn clean_version(v: &str, id: &str) -> String {
    if v.is_empty() || v == "0" {
        return "—".into();
    }
    let mut s = v.trim().to_string();
    let prefix = format!("{id}-");
    if s.to_lowercase().starts_with(&prefix.to_lowercase()) {
        s = s[prefix.len()..].to_string();
    }
    s = s.trim_start_matches(['v', 'V']).to_string();
    s
}

pub fn load_items() -> Vec<Item> {
    crate::list()
        .unwrap_or_default()
        .into_iter()
        .map(|a| {
            let folder = std::path::Path::new(&a.appimage_path)
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let icon = load_icon(a.icon_path.as_deref());
            let file = std::path::Path::new(&a.appimage_path)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            // evita "Nome (1.2.3)" + versão embaixo: remove o sufixo duplicado
            let mut name = a.name.clone();
            let v = a.version.clone();
            if !v.is_empty() && v != "0" {
                let suffix_paren = format!(" ({v})");
                let suffix_dash = format!(" {v}");
                if name.ends_with(&suffix_paren) {
                    name.truncate(name.len() - suffix_paren.len());
                } else if name.ends_with(&suffix_dash) {
                    name.truncate(name.len() - suffix_dash.len());
                }
            }
            Item {
                id: a.id,
                name,
                version: a.version,
                has_update: a.update_info.is_some(),
                new_version: None,
                folder,
                file,
                pinned: a.pinned,
                icon,
            }
        })
        .collect()
}

fn window_size_path() -> std::path::PathBuf {
    crate::install::cache_home().join("lever/window")
}

/// Tamanho salvo da janela. O Wayland não deixa o app escolher a posição.
pub fn saved_window_size() -> (f32, f32) {
    std::fs::read_to_string(window_size_path())
        .ok()
        .and_then(|s| {
            let (w, h) = s.trim().split_once('x')?;
            Some((w.parse().ok()?, h.parse().ok()?))
        })
        .filter(|(w, h): &(f32, f32)| *w >= 320.0 && *h >= 240.0)
        .unwrap_or((880.0, 620.0))
}

fn save_window_size(w: f32, h: f32) {
    let p = window_size_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, format!("{:.0}x{:.0}", w, h));
}

fn last_check_path() -> std::path::PathBuf {
    crate::install::cache_home().join("lever/last-check")
}

fn stamp_last_check() {
    let p = last_check_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = std::fs::write(p, now.to_string());
}

fn last_check_age() -> Option<u64> {
    let then: u64 = std::fs::read_to_string(last_check_path())
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(now.saturating_sub(then))
}

fn last_check_label() -> Option<String> {
    let then: u64 = std::fs::read_to_string(last_check_path())
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let d = now.saturating_sub(then);
    let human = if d < 60 {
        i18n::t("just now")
    } else if d < 3600 {
        format!("{} min", d / 60)
    } else {
        format!("{} h", d / 3600)
    };
    Some(i18n::tf("checked {} ago", &[&human]))
}

/// Copia o erro para a área de transferência (Wayland primeiro, X11 depois).
fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let candidates: [(&str, &[&str]); 2] =
        [("wl-copy", &[]), ("xclip", &["-selection", "clipboard"])];
    for (cmd, args) in candidates {
        let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
        return;
    }
}

/// Quantos apps a última verificação marcou para atualizar.
fn updates_pending(items: &[Item]) -> usize {
    items.iter().filter(|i| i.new_version.is_some()).count()
}

fn update_summary(
    updated: &[(String, String, String, String)],
    checked: usize,
    errors: &[String],
    cancelled: bool,
) -> String {
    let mut parts = Vec::new();
    if cancelled {
        parts.push(i18n::tf("cancelled ({} checked)", &[&checked.to_string()]));
    }
    // "cancelado" não é erro para mostrar duas vezes
    let errors: Vec<&String> = errors
        .iter()
        .filter(|e| !e.to_ascii_lowercase().contains("cancel"))
        .collect();
    if !errors.is_empty() {
        let list: Vec<&str> = errors.iter().map(|e| e.as_str()).collect();
        parts.push(i18n::tf("error: {}", &[&list.join(" · ")]));
    }
    if updated.is_empty() {
        if !cancelled {
            parts.push(i18n::tf(
                "nothing updated ({} checked)",
                &[&checked.to_string()],
            ));
        }
    } else {
        let list: Vec<String> = updated
            .iter()
            .map(|(_, name, from, to)| format!("{name} {from} → {to}"))
            .collect();
        parts.push(i18n::tf(
            "{} updated: {}",
            &[&updated.len().to_string(), &list.join(" · ")],
        ));
    }
    parts.join(" — ")
}

/// Some notices are long enough to need more than the default four seconds.
///
/// O timer carrega o texto: um aviso antigo que dispara atrasado não pode
/// apagar um aviso novo que tomou o lugar dele.
fn toast_task_after(text: String, ms: u64) -> Task<Msg> {
    Task::perform(
        async move {
            // timer em thread própria: dormir dentro da future ocupava uma
            // thread do pool do iced por 4s a cada aviso
            let (tx, rx) = iced::futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                let _ = tx.send(());
            });
            let _ = rx.await;
            Msg::ClearToast(text)
        },
        |m| m,
    )
}

/// Observa tema e idioma e repinta quando o Omarchy troca algum dos dois.
/// Tick periódico: o percentual do download não pode depender de mudar o tema.
fn tick_watch() -> Subscription<Msg> {
    Subscription::run_with(1u8, |_| {
        let (mut tx, rx) = iced::futures::channel::mpsc::channel(4);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(250));
                if tx.try_send(Msg::Tick).is_err() && tx.is_closed() {
                    break;
                }
            }
        });
        rx
    })
}

fn env_watch() -> Subscription<Msg> {
    Subscription::run_with(0u8, |_| {
        let (mut tx, rx) = iced::futures::channel::mpsc::channel(4);
        std::thread::spawn(move || {
            let mut last = (ui::theme_stamp(), i18n::lang(), ui::shell_stamp());
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let now = (ui::theme_stamp(), i18n::lang(), ui::shell_stamp());
                if now != last {
                    last = now;
                    ui::refresh_theme();
                    let _ = tx.try_send(Msg::Tick);
                    if tx.is_closed() {
                        break;
                    }
                }
            }
        });
        rx
    })
}

/// Pedidos de outras instâncias: abrir um AppImage ou trazer a janela para frente.
fn socket_watch() -> Subscription<Msg> {
    Subscription::run_with(1u8, |_| {
        let (mut tx, rx) = iced::futures::channel::mpsc::channel(4);
        std::thread::spawn(move || {
            if !crate::instance::listening() {
                return;
            }
            loop {
                let Some(request) = crate::instance::next_request() else {
                    // conexão vazia ou erro passageiro: não deixa o laço quente
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                let msg = match request {
                    crate::instance::Request::Open(path) => Msg::RequestOpen(path),
                    crate::instance::Request::Focus => Msg::FocusWindow,
                };
                if tx.try_send(msg).is_err() {
                    break;
                }
            }
        });
        rx
    })
}

impl App {
    /// Boot: adota integrações existentes e checa updates se configurado.
    pub fn boot() -> (App, Task<Msg>) {
        let mut app = App::base();
        if let Some(id) = app.source_edit.clone() {
            let _ = app.update(Msg::SourceEdit(id));
        }
        // A lista é lida fora da thread da UI, então a janela não congela
        // enquanto os ícones são gerados. O import de integrações antigas roda
        // depois e só força outra leitura se adicionou algo.
        let (mut tx, rx) = iced::futures::channel::mpsc::channel(4);
        let keep_old = app.settings.keep_old_days;
        std::thread::spawn(move || {
            let _ = tx.try_send(Msg::Loaded(load_items()));
            let imported = crate::import_existing_if_changed().unwrap_or(0);
            let _ = tx.try_send(Msg::Imported(imported));
            // backups além do prazo configurado só ocupam disco
            let _ = crate::prune_old(keep_old);
            let _ = tx.try_send(Msg::HandlerState(crate::install::handler_is_default()));
        });
        (app, Task::stream(rx))
    }

    fn say(&mut self, msg: String) -> Task<Msg> {
        self.busy = None;
        self.items = load_items();
        self.loaded = true;
        self.confirm = None;
        self.announce(msg, 4200)
    }

    /// Mostra um aviso e agenda a limpeza dele.
    fn announce(&mut self, text: String, ms: u64) -> Task<Msg> {
        self.toast = Some(text.clone());
        toast_task_after(text, ms)
    }

    /// Aviso que não mexeu na lista: recarregar aqui apagaria os `new_version`
    /// que a verificação marcou, e o botão voltaria a "Verificar" sem motivo.
    fn notice(&mut self, msg: String) -> Task<Msg> {
        self.busy = None;
        self.announce(msg, 4200)
    }

    pub fn subscription(&self) -> Subscription<Msg> {
        // atalhos de linha agem sobre a seleção atual
        let sel = self
            .selected
            .and_then(|i| {
                self.visible()
                    .get(i)
                    .map(|it| (it.id.clone(), it.folder.clone()))
            })
            .unwrap_or_default();

        let mut subs: Vec<Subscription<Msg>> = vec![
            iced::event::listen_with(|event, _status, _window| match event {
                iced::Event::Window(iced::window::Event::FileDropped(path)) => {
                    Some(Msg::Dropped(path))
                }
                _ => None,
            }),
            iced::keyboard::listen()
                .with((sel, self.busy.is_some()))
                .filter_map(|((sel, busy), event)| {
                    let (id, folder) = sel;
                    match event {
                        iced::keyboard::Event::KeyPressed { key, modifiers, .. } => {
                            use iced::keyboard::key::Named;
                            match key {
                                iced::keyboard::Key::Named(Named::Escape) => {
                                    if busy {
                                        Some(Msg::CancelWork)
                                    } else {
                                        Some(Msg::Esc)
                                    }
                                }
                                iced::keyboard::Key::Named(Named::F1) => Some(Msg::ToggleHelp),
                                iced::keyboard::Key::Named(Named::ArrowDown) => {
                                    Some(Msg::MoveSel(1))
                                }
                                iced::keyboard::Key::Named(Named::ArrowUp) => {
                                    Some(Msg::MoveSel(-1))
                                }
                                iced::keyboard::Key::Named(Named::Enter) => Some(Msg::OpenSelected),
                                iced::keyboard::Key::Character(c) if modifiers.control() => {
                                    match c.as_ref() {
                                        "q" | "Q" => Some(Msg::Quit),
                                        "o" | "O" => Some(Msg::AddFile),
                                        "u" | "U" => Some(Msg::UpdateAll),
                                        "r" | "R" => Some(Msg::CheckAll),
                                        "m" | "M" if !id.is_empty() => Some(Msg::ToggleRow(id)),
                                        "e" | "E" if !id.is_empty() => Some(Msg::SourceEdit(id)),
                                        "f" | "F" if !folder.is_empty() => {
                                            Some(Msg::OpenFolder(folder))
                                        }
                                        "?" => Some(Msg::ToggleHelp),
                                        _ => None,
                                    }
                                }
                                _ => None,
                            }
                        }
                        _ => None,
                    }
                }),
            iced::window::resize_events().map(|(_, size)| Msg::Resized(size)),
            env_watch(),
            socket_watch(),
        ];
        if self.busy.is_some() {
            subs.push(tick_watch());
        }
        Subscription::batch(subs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_invalido_nao_entra_em_panico() {
        let mut app = App::test_app();
        let task = app.update(Msg::Dropped(PathBuf::from("/nao/existe.AppImage")));
        drop(task);
        assert!(app.toast.is_some());
    }

    #[test]
    fn resumo_do_atualizar_tudo_mostra_o_que_mudou() {
        let updated = vec![(
            "id".to_string(),
            "WordCraft".to_string(),
            "v0.20.0".to_string(),
            "v0.20.1".to_string(),
        )];
        let s = update_summary(&updated, 3, &[], false);
        assert!(s.contains("WordCraft") && s.contains("v0.20.0") && s.contains("v0.20.1"));
        let none = update_summary(&[], 3, &[], false);
        assert!(none.contains('3'), "{none}");
        assert!(update_summary(&[], 3, &["X: falhou".to_string()], false).contains("X: falhou"));
        assert!(update_summary(&[], 3, &[], true).contains("3"));
    }

    #[test]
    fn svg_vira_thumbnail_rgba() {
        let p = std::env::temp_dir().join(format!("lever-svg-{}.svg", std::process::id()));
        std::fs::write(
            &p,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#ff0000"/></svg>"##,
        )
        .unwrap();
        let (w, h, rgba) = decode_svg(&p).expect("SVG decodificado");
        assert!(w > 0 && h > 0);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn timer_de_aviso_antigo_nao_apaga_o_aviso_novo() {
        let mut app = App::test_app();
        app.toast = Some("novo".into());
        let _ = app.update(Msg::ClearToast("velho".into()));
        assert_eq!(app.toast.as_deref(), Some("novo"));
        let _ = app.update(Msg::ClearToast("novo".into()));
        assert!(app.toast.is_none());
    }

    #[test]
    fn update_de_linha_encerra_o_estado_ocupado_e_erro_limpa_o_aviso() {
        let mut app = App::test_app();
        app.busy = Some("x".into());
        app.toast = Some("atualizando…".into());
        let _ = app.update(Msg::Updated {
            id: "x".into(),
            version: "1".into(),
        });
        assert!(app.busy.is_none(), "Cancelar ficou preso depois do update");

        app.toast = Some("integrando…".into());
        let _ = app.update(Msg::Fail("falhou".into()));
        assert!(app.toast.is_none(), "aviso de progresso sobreviveu ao erro");
        assert!(app.error.is_some());
    }

    #[test]
    fn handler_registrado_renderiza_ajustes_desabilitado() {
        let mut app = App::test_app();
        app.mode = Mode::Settings;
        let _ = app.update(Msg::HandlerState(true));
        assert!(app.handler_registered);
        let _ = app.view();
        let _ = app.update(Msg::HandlerState(false));
        assert!(!app.handler_registered);
    }

    #[test]
    fn menu_de_linha_e_barra_de_erro_renderizam() {
        let mut app = App::test_app();
        app.loaded = true;
        app.expanded = Some("x".into());
        let _ = app.view();
        app.error = Some("falhou".into());
        let _ = app.view();
        app.error = None;
        app.confirm = Some("x".into());
        let _ = app.view();
        app.confirm_purge = true;
        let _ = app.view();
    }

    #[test]
    fn settings_view_renderiza() {
        let app = App::test_app();
        let _ = app.view();
    }

    #[test]
    fn toggle_persiste() {
        let mut app = App::test_app();
        let before = app.settings.move_on_integrate;
        let _ = app.update(Msg::Toggle(Toggle::Move, !before));
        assert_eq!(app.settings.move_on_integrate, !before);
        let _ = app.update(Msg::Toggle(Toggle::Move, before));
    }

    #[test]
    fn lista_vazia_renderiza() {
        let mut app = App::test_app();
        app.items.clear();
        let _ = app.view();
    }

    #[test]
    fn fonte_invalida_avisa() {
        let mut app = App::test_app();
        app.source_edit = Some("x".into());
        app.source_repo = "sem-barra".into();
        let _ = app.update(Msg::SaveOptions);
        let toast = app.toast.as_deref().unwrap_or("");
        assert!(toast.contains('/'), "aviso inesperado: {toast}");
        assert!(app.source_edit.is_some());
    }

    #[test]
    fn remover_exige_confirmacao() {
        let mut app = App::test_app();
        app.expanded = Some("x".into());
        let _ = app.update(Msg::Remove("x".into()));
        assert_eq!(app.confirm.as_deref(), Some("x"));
        // fechar a linha escondia o diálogo e exigia clicar em Mais de novo
        assert_eq!(app.expanded.as_deref(), Some("x"));
        let _ = app.update(Msg::CancelConfirm);
        assert!(app.confirm.is_none());
        let _ = app.update(Msg::Remove("x".into()));
        let _ = app.update(Msg::Esc);
        assert!(app.confirm.is_none());
    }

    #[test]
    fn esc_fecha_o_dialogo_de_integracao() {
        let mut app = App::test_app();
        app.pending = Some(std::path::PathBuf::from("/tmp/x.AppImage"));
        let _ = app.update(Msg::Esc);
        assert!(app.pending.is_none());
    }

    #[test]
    fn so_conta_updates_encontrados() {
        let items = vec![fake_item("a", Some("2.0")), fake_item("b", None)];
        assert_eq!(updates_pending(&items), 1);
        assert_eq!(updates_pending(&[]), 0);
    }

    #[test]
    fn aviso_nao_perde_update_pendente() {
        let mut app = App::test_app();
        app.items = vec![fake_item("a", Some("2.0"))];
        app.busy = Some("a".into());
        let _ = app.update(Msg::Notice("cancelado".into()));
        assert_eq!(app.toast.as_deref(), Some("cancelado"));
        assert!(app.busy.is_none());
        // recarregar a lista aqui apagaria o pendente e o botão voltaria a Verificar
        assert_eq!(updates_pending(&app.items), 1);
    }

    fn fake_item(id: &str, new: Option<&str>) -> Item {
        Item {
            id: id.into(),
            name: id.into(),
            version: "1.0".into(),
            has_update: true,
            new_version: new.map(str::to_string),
            folder: "/tmp".into(),
            file: format!("{id}.AppImage"),
            pinned: false,
            icon: None,
        }
    }

    #[test]
    fn png_vira_rgba() {
        let dir = std::env::temp_dir().join(format!("lever-png-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("x.png");
        {
            let file = std::fs::File::create(&path).unwrap();
            let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&[255, 0, 0, 255, 0, 0, 255, 255])
                .unwrap();
        }
        let (w, h, px) = super::decode_png(&path).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(&px[..8], &[255, 0, 0, 255, 0, 0, 255, 255]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn thumb_reduz_preservando_proporcao_e_cor() {
        let (w, h, px) = super::thumb_rgba(4, 4, &[255u8; 4 * 4 * 4], 2);
        assert_eq!((w, h), (2, 2));
        assert!(px.chunks(4).all(|p| p == [255, 255, 255, 255]));
        let (w, h, _) = super::thumb_rgba(8, 4, &[255u8; 8 * 4 * 4], 4);
        assert_eq!((w, h), (4, 2));
    }

    #[test]
    fn thumb_ida_e_volta_no_cache() {
        let dir = std::env::temp_dir().join(format!("lever-thumb-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("x.rgba");
        let data = vec![10u8, 20, 30, 255, 1, 2, 3, 128];
        super::write_thumb(&path, 2, 1, &data).unwrap();
        let (w, h, back) = super::read_thumb(&path).unwrap();
        assert_eq!((w, h), (2, 1));
        assert_eq!(back, data);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
