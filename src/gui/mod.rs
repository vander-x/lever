//! Estado e interface da GUI (iced).

use crate::i18n;
use crate::settings::Settings;
use crate::ui;
use iced::widget::{
    Space, button, checkbox, column, container, image, mouse_area, row, rule, scrollable,
    text_input,
};
use iced::{Alignment, Element, Font, Length, Subscription, Task};
use std::path::PathBuf;
use std::time::Duration;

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

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Reload => {
                self.items = load_items();
                self.loaded = true;
                if std::mem::take(&mut self.boot_check) {
                    return self.update(Msg::CheckAll);
                }
                Task::none()
            }
            Msg::Loaded(items) => {
                self.items = items;
                self.loaded = true;
                if std::mem::take(&mut self.boot_check)
                    && last_check_age().is_none_or(|age| age > 600)
                {
                    return self.update(Msg::CheckAll);
                }
                Task::none()
            }
            Msg::Imported(n) => {
                if n > 0 {
                    // Só acontece quando havia integrações antigas para adotar.
                    self.items = load_items();
                    self.loaded = true;
                }
                Task::none()
            }
            Msg::Filter(f) => {
                self.filter = f;
                Task::none()
            }
            Msg::AddFile => Task::perform(
                async {
                    let file = rfd::FileDialog::new()
                        .add_filter("AppImage", &["AppImage", "appimage"])
                        .pick_file();
                    Msg::Picked(file)
                },
                |m| m,
            ),
            Msg::Picked(Some(path)) => self.update(Msg::Dropped(path)),
            Msg::Picked(None) => Task::none(),
            Msg::Dropped(path) => {
                self.toast = Some(i18n::tf("integrating {}…", &[&path.display().to_string()]));
                Task::perform(
                    async move {
                        match crate::integrate(&path) {
                            Ok(rec) => Msg::Toast(i18n::tf("{} integrated", &[&rec.name])),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::Remove(id) => {
                // A confirmação é um diálogo sobre a lista; fechar a linha aqui
                // escondia o Confirmar/Cancelar e exigia clicar em Mais de novo.
                self.confirm_purge = false;
                self.confirm_paths = crate::list()
                    .ok()
                    .and_then(|apps| apps.into_iter().find(|a| a.id == id))
                    .map(|rec| crate::data::preview(&rec))
                    .unwrap_or_default();
                self.confirm = Some(id);
                Task::none()
            }
            Msg::TogglePurge(value) => {
                self.confirm_purge = value;
                Task::none()
            }
            Msg::CancelConfirm => {
                self.confirm = None;
                self.confirm_purge = false;
                self.confirm_paths.clear();
                Task::none()
            }
            Msg::ConfirmRemove(id) => {
                let purge = self.confirm_purge;
                self.confirm = None;
                self.confirm_purge = false;
                self.confirm_paths.clear();
                self.expanded = None;
                Task::perform(
                    async move {
                        match crate::remove(&id, purge) {
                            Ok(()) => Msg::Toast(i18n::tf("{} removed", &[&id])),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::Update(id) => {
                if self.items.iter().any(|i| i.id == id && i.pinned) {
                    return Task::none();
                }
                self.busy = Some(id.clone());
                self.toast = Some(i18n::tf("updating {}…", &[&id]));
                // sem isto, um cancelamento anterior deixa a flag ligada e o
                // próximo update de linha aborta no primeiro bloco.
                crate::update::reset_cancel();
                Task::perform(
                    async move {
                        match crate::update(&id) {
                            Ok(Some(v)) => Msg::Updated {
                                id: id.clone(),
                                version: v,
                            },
                            Ok(None) => Msg::Notice(i18n::tf("{} is already up to date", &[&id])),
                            Err(e) => {
                                let msg = format!("{e:#}");
                                // Cancelar não é falha: Esc/Cancelar no meio do
                                // download não deve pintar a barra de erro.
                                if msg.to_ascii_lowercase().contains("cancel") {
                                    Msg::Notice(i18n::t("cancelled"))
                                } else {
                                    Msg::Fail(format!("{id}: {msg}"))
                                }
                            }
                        }
                    },
                    |m| m,
                )
            }
            Msg::UpdateAll
                if self.busy.is_some() || self.confirm.is_some() || self.pending.is_some() =>
            {
                Task::none()
            }
            Msg::UpdateAll => {
                // "Atualizar tudo (N)" só atualiza os N que a verificação achou.
                // Sem verificação pendente (Ctrl+U), cai no tudo de antes.
                let pending: Vec<String> = self
                    .items
                    .iter()
                    .filter(|i| i.new_version.is_some() && !i.pinned)
                    .map(|i| i.id.clone())
                    .collect();
                let targeted = !pending.is_empty();
                self.busy = Some("*".into());
                self.toast = Some(i18n::t("checking and updating…"));
                crate::update::reset_cancel();
                let (mut tx, rx) = iced::futures::channel::mpsc::channel(64);
                std::thread::spawn(move || {
                    let apps: Vec<_> = crate::list()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|a| a.update_info.is_some())
                        .filter(|a| !targeted || pending.contains(&a.id))
                        .collect();
                    let total = apps.len();
                    let mut updated = Vec::new();
                    let mut errors = Vec::new();
                    let checked = total;
                    for (i, a) in apps.into_iter().enumerate() {
                        if crate::update::cancelled() {
                            break;
                        }
                        let _ = tx.try_send(Msg::UpdateProgress {
                            id: a.id.clone(),
                            done: i,
                            total,
                            name: a.name.clone(),
                        });
                        match crate::update(&a.id) {
                            Ok(Some(v)) => {
                                updated.push((a.id, a.name, a.version, v));
                            }
                            Ok(None) => {}
                            Err(e) => errors.push(format!("{}: {e:#}", a.name)),
                        }
                    }
                    let _ = tx.try_send(Msg::UpdateSummary {
                        updated,
                        checked,
                        errors,
                        cancelled: crate::update::cancelled(),
                    });
                });
                Task::stream(rx)
            }
            Msg::UpdateProgress {
                id,
                done,
                total,
                name,
            } => {
                let label = i18n::tf(
                    "updating {}/{}: {}",
                    &[&(done + 1).to_string(), &total.to_string(), &name],
                );
                self.toast = Some(label.clone());
                self.progress_id = Some(id);
                self.progress_label = Some(label);
                Task::none()
            }
            Msg::UpdateSummary {
                updated,
                checked,
                errors,
                cancelled,
            } => {
                for (id, _, _, _) in &updated {
                    self.updated.insert(id.clone());
                }
                self.busy = None;
                self.loaded = true;
                self.progress_id = None;
                self.progress_label = None;
                let previous: Vec<(String, Option<String>)> = self
                    .items
                    .iter()
                    .map(|i| (i.id.clone(), i.new_version.clone()))
                    .collect();
                self.items = load_items();
                // o reload não pode apagar os updates que ainda estavam pendentes,
                // mas o app que acabou de ser atualizado perde o badge
                let done: Vec<&String> = updated.iter().map(|(id, ..)| id).collect();
                for (id, nv) in previous {
                    if done.contains(&&id) {
                        continue;
                    }
                    if let Some(item) = self.items.iter_mut().find(|i| i.id == id)
                        && item.new_version.is_none()
                        && nv.as_deref() != Some(item.version.as_str())
                    {
                        item.new_version = nv;
                    }
                }
                let summary = update_summary(&updated, checked, &errors, cancelled);
                // o resumo pode ter várias linhas: fica mais tempo que um aviso comum
                self.announce(summary, 7000)
            }
            Msg::CheckAll
                if self.busy.is_some() || self.confirm.is_some() || self.pending.is_some() =>
            {
                Task::none()
            }
            Msg::CheckAll => {
                self.busy = Some("*".into());
                self.toast = Some(i18n::t("querying updates…"));
                crate::update::reset_cancel();
                let (tx, rx) = iced::futures::channel::mpsc::channel(64);
                std::thread::spawn(move || {
                    let tx = std::sync::Mutex::new(tx);
                    let outcome = crate::check_all(6, |a, done, total| {
                        let _ = tx.lock().unwrap().try_send(Msg::CheckProgress {
                            done,
                            total,
                            name: a.name.clone(),
                        });
                    });
                    let list = outcome
                        .results
                        .into_iter()
                        .map(|h| (h.id, h.latest))
                        .collect();
                    let errors = outcome
                        .errors
                        .into_iter()
                        .map(|(name, error)| format!("{name}: {error}"))
                        .collect();
                    let _ =
                        tx.lock()
                            .unwrap()
                            .try_send(Msg::Checked(list, errors, outcome.cancelled));
                });
                Task::stream(rx)
            }
            Msg::CheckProgress { done, total, name } => {
                self.toast = Some(i18n::tf(
                    "checking {}/{}: {}",
                    &[&(done + 1).to_string(), &total.to_string(), &name],
                ));
                Task::none()
            }
            Msg::CancelWork => {
                crate::update::cancel();
                self.toast = Some(i18n::t("cancelling…"));
                Task::none()
            }
            Msg::Resized(size) => {
                if (size.width - self.last_size.0).abs() >= 8.0
                    || (size.height - self.last_size.1).abs() >= 8.0
                {
                    self.last_size = (size.width, size.height);
                    save_window_size(size.width, size.height);
                }
                Task::none()
            }
            Msg::Checked(list, errors, cancelled) => {
                let n = list.iter().filter(|(_, v)| v.is_some()).count();
                for (id, ver) in &list {
                    if let Some(item) = self.items.iter_mut().find(|i| &i.id == id) {
                        item.new_version = ver.clone();
                    }
                }
                // Uma verificação cancelada ou que falhou em tudo não pode
                // segurar a próxima tentativa por 10 minutos.
                if !cancelled && !(list.is_empty() && !errors.is_empty()) {
                    stamp_last_check();
                }
                // não recarrega os itens aqui: isso apagaria os new_version marcados
                self.busy = None;
                self.loaded = true;
                let mut summary = if cancelled {
                    i18n::t("check cancelled")
                } else if list.is_empty() && errors.is_empty() {
                    i18n::t("no app has an update source — use \"Source\"")
                } else if n == 0 {
                    i18n::t("checked: nothing to update")
                } else if n == 1 {
                    i18n::t("checked: 1 update available")
                } else {
                    i18n::tf("checked: {} updates available", &[&n.to_string()])
                };
                if !errors.is_empty() {
                    if list.is_empty() && !cancelled {
                        summary =
                            i18n::tf("check failed for {} app(s)", &[&errors.len().to_string()]);
                    } else {
                        summary.push_str(" · ");
                        summary.push_str(&i18n::tf("{} failed", &[&errors.len().to_string()]));
                    }
                    // o detalhe fica na barra de erro, com Copiar
                    self.error = Some(errors.join("\n"));
                }
                self.announce(summary, 4200)
            }
            Msg::SourceEdit(id) => {
                self.expanded = None;
                let rec = crate::list()
                    .ok()
                    .and_then(|l| l.into_iter().find(|a| a.id == id));
                let current = rec
                    .as_ref()
                    .and_then(|a| a.update_info.clone())
                    .unwrap_or_default();
                self.opt_args = rec.as_ref().map(|a| a.args.join(" ")).unwrap_or_default();
                self.opt_env = rec
                    .as_ref()
                    .map(|a| {
                        a.env
                            .iter()
                            .map(|(k, v)| format!("{k}={v}"))
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                let (repo, pattern) = if let Some(rest) = current.strip_prefix("gh-releases-zsync|")
                {
                    let p: Vec<&str> = rest.split('|').collect();
                    (
                        format!("{}/{}", p.first().unwrap_or(&""), p.get(1).unwrap_or(&"")),
                        p.get(3).unwrap_or(&"").to_string(),
                    )
                } else {
                    (String::new(), String::new())
                };
                self.source_repo = repo;
                self.source_pattern = pattern;
                self.opt_sig = rec.as_ref().and_then(|a| a.signature.clone());
                self.opt_prev = rec.as_ref().and_then(|a| {
                    a.previous_version
                        .clone()
                        .filter(|v| !v.is_empty())
                        .filter(|_| {
                            std::path::Path::new(&format!("{}.old", a.appimage_path)).exists()
                        })
                });
                self.source_edit = Some(id);
                Task::none()
            }
            Msg::SourceRepo(v) => {
                self.source_repo = v;
                Task::none()
            }
            Msg::SourcePattern(v) => {
                self.source_pattern = v;
                Task::none()
            }
            Msg::SourceCancel => {
                self.source_edit = None;
                Task::none()
            }
            Msg::OptArgs(v) => {
                self.opt_args = v;
                Task::none()
            }
            Msg::OptEnv(v) => {
                self.opt_env = v;
                Task::none()
            }
            Msg::SaveOptions => {
                let Some(id) = self.source_edit.clone() else {
                    return Task::none();
                };
                let repo = self.source_repo.trim().to_string();
                let pat = self.source_pattern.trim().to_string();
                if !repo.is_empty() && !repo.contains('/') {
                    return self.say(i18n::t("use the owner/repository format"));
                }
                let args = self
                    .opt_args
                    .split_whitespace()
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                // o campo é separado por espaço, não por linha
                let env = self
                    .opt_env
                    .split_whitespace()
                    .filter_map(|kv| kv.split_once('='))
                    .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                    .filter(|(k, _)| !k.is_empty())
                    .collect::<Vec<_>>();
                if let Err(e) = crate::set_launch(&id, args, env) {
                    return self.say(i18n::tf("error: {}", &[&format!("{e:#}")]));
                }
                if repo.is_empty() {
                    return self.say(i18n::t("options saved"));
                }
                self.busy = Some(id.clone());
                self.toast = Some(i18n::t("querying repository…"));
                Task::perform(
                    async move {
                        let pat = (!pat.is_empty()).then_some(pat.as_str());
                        match crate::set_update(&id, &repo, pat) {
                            Ok(()) => Msg::Toast(i18n::tf("update source set: {}", &[&repo])),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::Revert(id) => match crate::revert(&id) {
                Ok(()) => self.say(i18n::t("reverted to the previous version")),
                Err(e) => self.say(i18n::tf("error: {}", &[&format!("{e:#}")])),
            },
            Msg::PickFolder => Task::perform(
                async {
                    let dir = rfd::FileDialog::new()
                        .set_directory(crate::settings::Settings::load().folder())
                        .pick_folder();
                    Msg::FolderPicked(dir)
                },
                |m| m,
            ),
            Msg::FolderPicked(Some(path)) => {
                if let Err(e) = std::fs::create_dir_all(&path) {
                    return self.say(i18n::tf("error: {}", &[&format!("{e:#}")]));
                }
                let probe = path.join(".lever-probe");
                if let Err(e) = std::fs::write(&probe, b"ok") {
                    return self.say(i18n::tf("error: {}", &[&format!("{e:#}")]));
                }
                let _ = std::fs::remove_file(&probe);
                self.settings.appimages_folder = path.display().to_string();
                let _ = crate::save_settings(self.settings.clone());
                self.say(i18n::tf(
                    "AppImages folder set to {}",
                    &[&path.display().to_string()],
                ))
            }
            Msg::FolderPicked(None) => Task::none(),
            Msg::FolderDefault => {
                self.settings.appimages_folder = "~/AppImages".into();
                let _ = crate::save_settings(self.settings.clone());
                self.say(i18n::t("AppImages folder reset to the default"))
            }
            Msg::ConfirmOpen => {
                let Some(path) = self.pending.take() else {
                    return Task::none();
                };
                self.toast = Some(i18n::tf("integrating {}…", &[&path.display().to_string()]));
                Task::perform(
                    async move {
                        match crate::integrate(&path) {
                            Ok(rec) => Msg::Toast(i18n::tf("{} integrated", &[&rec.name])),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::OldDays(value) => {
                let digits: String = value
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .take(4)
                    .collect();
                self.old_days_input = digits.clone();
                if let Ok(days) = digits.parse::<u64>() {
                    self.settings.keep_old_days = days.min(3650);
                    let _ = crate::save_settings(self.settings.clone());
                }
                Task::none()
            }
            Msg::DeleteBackups => {
                let n = crate::remove_all_old();
                self.announce(i18n::tf("{} backup(s) deleted", &[&n.to_string()]), 4200)
            }
            Msg::TogglePin(id) => {
                let mut st = match crate::state::State::load() {
                    Ok(s) => s,
                    Err(e) => return self.notice(format!("{e:#}")),
                };
                let pinned = st.get(&id).map(|r| r.pinned).unwrap_or(false);
                if let Some(rec) = st.get_mut(&id) {
                    rec.pinned = !pinned;
                }
                if let Err(e) = st.save() {
                    return self.notice(format!("{e:#}"));
                }
                self.items = load_items();
                self.loaded = true;
                let text = i18n::t(if pinned {
                    "Version unpinned"
                } else {
                    "Version pinned"
                });
                self.announce(text, 4200)
            }
            Msg::ToggleRow(id) => {
                self.expanded = if self.expanded.as_deref() == Some(id.as_str()) {
                    None
                } else {
                    Some(id)
                };
                Task::none()
            }
            Msg::DetectSource(id) => {
                self.busy = Some(id.clone());
                self.toast = Some(i18n::t("searching for a source…"));
                Task::perform(
                    async move {
                        match crate::autodetect_one(&id) {
                            Ok(found) => Msg::DetectedSource(id, found),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::DetectedSource(id, Some(repo)) => {
                self.busy = None;
                let task = self.update(Msg::SourceEdit(id));
                let text = i18n::tf("source detected: {}", &[&repo]);
                Task::batch([task, self.announce(text, 4200)])
            }
            Msg::DetectedSource(_, None) => {
                self.busy = None;
                self.notice(i18n::t("no GitHub source found"))
            }
            Msg::RequestOpen(path) => {
                self.pending = Some(path);
                focus_window()
            }
            Msg::FocusWindow => focus_window(),
            Msg::CancelOpen => {
                self.pending = None;
                Task::none()
            }
            Msg::RegisterHandler => {
                let ok = std::process::Command::new("xdg-mime")
                    .args(["default", crate::install::HANDLER])
                    .args(crate::install::APPIMAGE_MIMES)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok {
                    let _ = std::process::Command::new("update-desktop-database")
                        .arg(crate::install::desktop_dir())
                        .status();
                }
                // o botão só vira "Registrado" se o padrão realmente mudou
                self.handler_registered = crate::install::handler_is_default();
                if self.handler_registered {
                    self.notice(i18n::t("Lever is now the handler for .AppImage files"))
                } else {
                    self.notice(i18n::t("could not register the .AppImage handler"))
                }
            }
            Msg::HandlerState(ok) => {
                self.handler_registered = ok;
                Task::none()
            }
            Msg::OpenFolder(dir) => {
                let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
                Task::none()
            }
            Msg::Launch(path) => {
                let _ = std::process::Command::new(&path).spawn();
                Task::none()
            }
            Msg::ShowSettings => {
                self.mode = Mode::Settings;
                // xdg-mime leva ~55 ms; fora da thread da UI para o menu abrir
                // na hora e o botão corrigir o estado quando a resposta chega.
                Task::perform(
                    async { crate::install::handler_is_default() },
                    Msg::HandlerState,
                )
            }
            Msg::ShowList => {
                self.mode = Mode::List;
                Task::none()
            }
            Msg::Toggle(which, value) => {
                match which {
                    Toggle::Move => self.settings.move_on_integrate = value,
                    Toggle::ManageOutside => self.settings.manage_outside_folder = value,
                    Toggle::CheckOnStart => self.settings.check_updates_on_start = value,
                    Toggle::Notify => self.settings.notify_updates = value,
                    Toggle::AutoDetect => self.settings.auto_detect_source = value,
                    Toggle::Prereleases => self.settings.include_prereleases = value,
                }
                let _ = crate::save_settings(self.settings.clone());
                let text = i18n::t("settings saved");
                self.announce(text, 4200)
            }
            Msg::Updated { id, version } => {
                self.updated.insert(id.clone());
                self.busy = None;
                self.items = load_items();
                self.loaded = true;
                let text = i18n::tf("{} updated to {}", &[&id, &version]);
                self.announce(text, 4200)
            }
            Msg::Toast(t) => self.say(t),
            Msg::Notice(t) => self.notice(t),
            Msg::Fail(e) => {
                self.busy = None;
                // o aviso de progresso ("integrando…", "atualizando…") não pode
                // ficar na tela para sempre depois do erro
                self.toast = None;
                self.error = Some(e);
                Task::none()
            }
            Msg::DismissError => {
                self.error = None;
                Task::none()
            }
            Msg::CopyError => {
                if let Some(e) = self.error.clone() {
                    copy_to_clipboard(&e);
                    let text = i18n::t("error copied");
                    return self.announce(text, 4200);
                }
                Task::none()
            }
            Msg::ClearToast(text) => {
                if self.toast.as_deref() == Some(text.as_str()) {
                    self.toast = None;
                }
                Task::none()
            }
            Msg::Tick => {
                if self.busy.as_deref() == Some("*")
                    && let (Some(id), Some(label)) =
                        (self.progress_id.clone(), self.progress_label.clone())
                    && let Some((read, Some(total))) = crate::update::progress(&id)
                    && total > 0
                {
                    let pct = read
                        .checked_mul(100)
                        .and_then(|v| v.checked_div(total))
                        .unwrap_or(0);
                    let text = format!("{label} · {pct}%");
                    if self.toast.as_deref() != Some(&text) {
                        self.toast = Some(text);
                    }
                }
                if let Some(id) = self.busy.as_deref().filter(|b| *b != "*")
                    && let Some((read, total)) = crate::update::progress(id)
                {
                    self.toast = Some(match total {
                        Some(t) if t > 0 => {
                            i18n::tf("updating {}… {}%", &[id, &(read * 100 / t).to_string()])
                        }
                        _ => i18n::tf("updating {}…", &[id]),
                    });
                }
                Task::none()
            }
            Msg::ToggleHelp => {
                self.help = !self.help;
                Task::none()
            }
            Msg::Quit => iced::exit(),
            Msg::MoveSel(delta) => {
                let n = self.visible().len();
                if n > 0 {
                    let cur = self.selected.unwrap_or(0) as i64 + delta as i64;
                    self.selected = Some(cur.clamp(0, n as i64 - 1) as usize);
                }
                Task::none()
            }
            Msg::OpenSelected => match self.visible().get(self.selected.unwrap_or(0)) {
                Some(item) => {
                    let path = format!("{}/{}", item.folder, item.file);
                    self.update(Msg::Launch(path))
                }
                None => Task::none(),
            },
            Msg::Esc => {
                // Fecha o que está por cima, na ordem em que aparece na tela.
                if self.pending.is_some() {
                    self.pending = None;
                } else if self.confirm.is_some() {
                    self.confirm = None;
                    self.confirm_purge = false;
                    self.confirm_paths.clear();
                } else if self.source_edit.is_some() {
                    self.source_edit = None;
                } else if self.help {
                    self.help = false;
                } else if self.mode == Mode::Settings {
                    self.mode = Mode::List;
                }
                Task::none()
            }
        }
    }

    pub fn view(&self) -> Element<'_, Msg> {
        let mut layout = column![self.view_body()];
        if let Some(t) = &self.toast {
            layout = layout.push(self.toast_bar(t));
        }
        if let Some(e) = &self.error {
            layout = layout.push(self.error_bar(e));
        }
        layout.into()
    }

    /// Barra de aviso comum a todas as telas (lista, ajustes, confirmações).
    /// Antes ela só existia no rodapé da lista, então "ajustes salvos" e
    /// "fonte detectada" nunca apareciam.
    fn toast_bar<'a>(&self, text: &'a str) -> Element<'a, Msg> {
        let p = ui::pal();
        container(tx(text).size(ui::px(13.0)).color(p.text))
            .padding([9, 14])
            .width(Length::Fill)
            .style(ui::toast)
            .into()
    }

    fn view_body(&self) -> Element<'_, Msg> {
        if self.pending.is_some() {
            return self.view_pending();
        }
        if self.confirm.is_some() {
            return self.view_confirm_remove();
        }
        if self.help {
            return self.view_help();
        }
        if self.source_edit.is_some() {
            return self.view_source();
        }
        match self.mode {
            Mode::Settings => self.view_settings(),
            Mode::List => self.view_list(),
        }
    }

    fn error_bar<'a>(&self, e: &'a str) -> Element<'a, Msg> {
        let p = ui::pal();
        container(
            row![
                tx(e).size(ui::px(12.0)).color(p.danger).width(Length::Fill),
                button(tx(i18n::t("Copy")).size(ui::px(12.0)))
                    .on_press(Msg::CopyError)
                    .padding([5, 10])
                    .style(ui::ghost),
                button(tx(i18n::t("Close")).size(ui::px(12.0)))
                    .on_press(Msg::DismissError)
                    .padding([4, 10])
                    .style(ui::ghost),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 16])
        .width(Length::Fill)
        .style(ui::toast)
        .into()
    }

    fn view_source(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let id = self.source_edit.clone().unwrap_or_default();
        let name = self
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.name.clone())
            .unwrap_or_else(|| id.clone());
        let version = self
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.version.clone())
            .unwrap_or_default();
        let version_label = if version.is_empty() || version == "0" {
            name.clone()
        } else {
            format!("{name} · {version}")
        };

        let header = row![
            button(tx("←").size(ui::px(16.0)))
                .on_press(Msg::SourceCancel)
                .padding([6, 12])
                .style(ui::ghost),
            column![
                tx(i18n::t("App options"))
                    .size(ui::px(20.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(version_label).size(ui::px(12.0)).color(p.text_dim),
            ]
            .spacing(1),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let repo_hint = i18n::t("e.g. localsend/localsend");
        let pattern_hint = i18n::t("e.g. App-*-x86_64.AppImage");
        let body = container(
            column![
                tx(i18n::t("UPDATE"))
                    .size(ui::px(12.0))
                    .font(SEMIBOLD)
                    .color(p.text_dim),
                tx(i18n::t("GitHub repository (owner/repo)"))
                    .size(ui::px(13.0))
                    .color(p.text_dim),
                text_input(repo_hint.as_str(), &self.source_repo)
                    .font(BODY)
                    .on_input(Msg::SourceRepo)
                    .padding([8, 12])
                    .size(ui::px(13.0))
                    .style(ui::input),
                row![
                    button(tx(i18n::t("Detect source automatically")).size(ui::px(12.0)))
                        .on_press(Msg::DetectSource(id.clone()))
                        .padding([6, 10])
                        .style(ui::ghost),
                ],
                Space::new().height(4),
                tx(i18n::t("File pattern (optional, accepts *)"))
                    .size(ui::px(13.0))
                    .color(p.text_dim),
                text_input(pattern_hint.as_str(), &self.source_pattern)
                    .font(BODY)
                    .on_input(Msg::SourcePattern)
                    .padding([8, 12])
                    .size(ui::px(13.0))
                    .style(ui::input),
            ]
            .spacing(8),
        )
        .padding(16)
        .style(ui::card);

        let args_hint = i18n::t("e.g. --no-sandbox --enable-features=WaylandWindowDecorations");
        let env_hint = i18n::t("e.g. MANGOHUD=1");
        let sig = self.opt_sig.clone();
        let sig_label = match sig.as_deref() {
            Some("sha256-ok") => i18n::t("Hash matches (integrity)"),
            Some("pgp-ok") => i18n::t("PGP signature verified"),
            Some("mismatch") => i18n::t("Hash or signature mismatch"),
            Some("unverified") => i18n::t("Signature present, not verified"),
            _ => i18n::t("No embedded signature"),
        };
        let sig_color = if sig.as_deref() == Some("mismatch") {
            p.danger
        } else {
            p.text_dim
        };
        let prev = self.opt_prev.clone();
        let mut launch_row = row![
            button(tx(i18n::t("Save")).size(ui::px(13.0)))
                .on_press(Msg::SaveOptions)
                .padding([9, 16])
                .style(ui::primary),
            button(tx(i18n::t("Cancel")).size(ui::px(13.0)))
                .on_press(Msg::SourceCancel)
                .padding([9, 14])
                .style(ui::ghost),
        ]
        .spacing(8);
        if prev.is_some() {
            launch_row = launch_row.push(
                button(tx(i18n::t("Revert")).size(ui::px(13.0)))
                    .on_press_maybe(self.busy.is_none().then(|| Msg::Revert(id.clone())))
                    .padding([9, 14])
                    .style(ui::danger),
            );
        }

        let launch = container(
            column![
                tx(i18n::t("EXECUTION"))
                    .size(ui::px(12.0))
                    .font(SEMIBOLD)
                    .color(p.text_dim),
                tx(i18n::tf("Signature: {}", &[&sig_label]))
                    .size(ui::px(12.0))
                    .color(sig_color),
                Space::new().height(4),
                tx(i18n::t("Launch arguments"))
                    .size(ui::px(13.0))
                    .color(p.text_dim),
                text_input(args_hint.as_str(), &self.opt_args)
                    .font(BODY)
                    .on_input(Msg::OptArgs)
                    .padding([8, 12])
                    .size(ui::px(13.0))
                    .style(ui::input),
                Space::new().height(4),
                tx(i18n::t("Environment (KEY=VALUE, space-separated)"))
                    .size(ui::px(13.0))
                    .color(p.text_dim),
                text_input(env_hint.as_str(), &self.opt_env)
                    .font(BODY)
                    .on_input(Msg::OptEnv)
                    .padding([8, 12])
                    .size(ui::px(13.0))
                    .style(ui::input),
                Space::new().height(6),
                launch_row,
            ]
            .spacing(8),
        )
        .padding(16)
        .style(ui::card);

        container(
            column![
                header,
                rule::horizontal(1).style(|t| iced::widget::rule::Style {
                    color: ui::pal().border,
                    ..iced::widget::rule::default(t)
                }),
                scrollable(
                    column![
                        container(body).padding([0, 0]),
                        container(launch).padding([0, 0]),
                    ]
                    .spacing(14)
                    .padding([16, 20])
                )
                .height(Length::Fill)
                .style(ui::scroll),
            ]
            .spacing(14)
            .padding([16, 20])
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ui::root)
        .into()
    }

    fn header(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let n = self.items.len();
        let upd = self
            .items
            .iter()
            .filter(|i| i.new_version.is_some())
            .count();
        let subtitle = match (n, upd) {
            (1, 0) => i18n::t("1 AppImage integrated"),
            (1, 1) => i18n::t("1 AppImage · 1 update available"),
            (1, u) => i18n::tf("1 AppImage · {} updates available", &[&u.to_string()]),
            (c, 0) => i18n::tf("{} AppImages integrated", &[&c.to_string()]),
            (c, 1) => i18n::tf("{} AppImages · 1 update available", &[&c.to_string()]),
            (c, u) => i18n::tf(
                "{} AppImages · {} updates available",
                &[&c.to_string(), &u.to_string()],
            ),
        };

        let subtitle = match last_check_label() {
            Some(ago) => format!("{subtitle} · {ago}"),
            None => subtitle,
        };

        let logo: Element<'_, Msg> = self.logo(30.0);

        let title = column![
            tx("Lever").size(ui::px(20.0)).font(SEMIBOLD).color(p.text),
            tx(subtitle).size(ui::px(12.0)).color(p.text_dim),
        ]
        .spacing(1);

        let search_hint = i18n::t("Search app…");
        let top = row![
            logo,
            title,
            Space::new().width(Length::Fill),
            button(tx(i18n::t("Settings")).size(ui::px(13.0)))
                .on_press(Msg::ShowSettings)
                .padding([8, 12])
                .style(ui::ghost),
        ]
        .spacing(14)
        .align_y(Alignment::Center);

        // segunda linha: a barra de ações não disputa espaço com o título
        // Um botão só: verifica enquanto não se sabe de nada, atualiza quando a
        // verificação achou o que atualizar. Os atalhos Ctrl+R/Ctrl+U seguem.
        let pending = updates_pending(&self.items);
        let mut actions = row![
            text_input(search_hint.as_str(), &self.filter)
                .font(BODY)
                .on_input(Msg::Filter)
                .padding([8, 12])
                .size(ui::px(13.0))
                .width(Length::Fill)
                .style(ui::input),
            button(tx(i18n::t("Add")).size(ui::px(13.0)))
                .on_press(Msg::AddFile)
                .padding([8, 14])
                .style(ui::primary),
        ]
        .spacing(8);
        if self.busy.is_some() {
            actions = actions.push(
                button(tx(i18n::t("Cancel")).size(ui::px(13.0)))
                    .on_press(Msg::CancelWork)
                    .padding([8, 12])
                    .style(ui::danger),
            );
        } else if pending > 0 {
            actions = actions.push(
                button(tx(i18n::tf("Update all ({})", &[&pending.to_string()])).size(ui::px(13.0)))
                    .on_press(Msg::UpdateAll)
                    .padding([8, 12])
                    .style(ui::primary),
            );
        } else {
            actions = actions.push(
                button(tx(i18n::t("Check")).size(ui::px(13.0)))
                    .on_press_maybe((!self.items.is_empty()).then_some(Msg::CheckAll))
                    .padding([8, 12])
                    .style(ui::ghost),
            );
        }
        let actions = actions.spacing(8).align_y(Alignment::Center);

        container(column![top, actions].spacing(10))
            .padding([14, 20])
            .style(ui::header)
            .into()
    }

    fn row_actions(&self, item: &Item, busy: bool) -> Element<'_, Msg> {
        let mut actions = row![].spacing(4).align_y(Alignment::Center);

        if item.new_version.is_some() && !busy {
            actions = actions.push(
                button(tx(i18n::t("Update")).size(ui::px(12.0)))
                    .on_press(Msg::Update(item.id.clone()))
                    .padding([6, 10])
                    .style(ui::primary),
            );
        }

        actions = actions.push(
            button(tx(i18n::t("Open")).size(ui::px(12.0)))
                .on_press(Msg::Launch(format!("{}/{}", item.folder, item.file)))
                .padding([6, 10])
                .style(ui::ghost),
        );

        if self.expanded.as_deref() == Some(item.id.as_str()) {
            actions = actions
                .push(
                    button(tx(i18n::t("Folder")).size(ui::px(12.0)))
                        .on_press(Msg::OpenFolder(item.folder.clone()))
                        .padding([6, 10])
                        .style(ui::ghost),
                )
                .push(
                    button(tx(i18n::t("Options")).size(ui::px(12.0)))
                        .on_press(Msg::SourceEdit(item.id.clone()))
                        .padding([6, 10])
                        .style(ui::ghost),
                )
                .push(
                    button(
                        tx(i18n::t(if item.pinned { "Unpin" } else { "Pin" })).size(ui::px(12.0)),
                    )
                    .on_press_maybe((!busy).then(|| Msg::TogglePin(item.id.clone())))
                    .padding([6, 10])
                    .style(ui::ghost),
                );
            actions = actions.push(
                button(tx(i18n::t("Remove")).size(ui::px(12.0)))
                    .on_press_maybe((!busy).then(|| Msg::Remove(item.id.clone())))
                    .padding([6, 10])
                    .style(ui::danger),
            );
        } else {
            actions = actions.push(
                button(tx(i18n::t("More")).size(ui::px(12.0)))
                    .on_press(Msg::ToggleRow(item.id.clone()))
                    .padding([4, 10])
                    .style(ui::ghost),
            );
        }

        actions.into()
    }

    fn logo(&self, size: f32) -> Element<'_, Msg> {
        // cache do handle para não decodificar o PNG a cada repintura
        static LOGO: std::sync::OnceLock<Option<Icon>> = std::sync::OnceLock::new();
        let icon = LOGO.get_or_init(|| {
            let p =
                crate::install::home().join(".local/share/icons/hicolor/256x256/apps/lever.png");
            load_icon(Some(&p.display().to_string()))
        });
        match icon {
            Some(Icon::Png(h)) => image(h.clone()).width(size).height(size).into(),
            _ => tx("◆").size(size * 0.8).color(ui::pal().accent).into(),
        }
    }

    fn visible(&self) -> Vec<&Item> {
        let filter = self.filter.to_lowercase();
        self.items
            .iter()
            .filter(|i| {
                filter.is_empty()
                    || i.name.to_lowercase().contains(&filter)
                    || i.file.to_lowercase().contains(&filter)
            })
            .collect()
    }

    fn view_pending(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let path = self
            .pending
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let name = std::path::Path::new(&path)
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or(path.clone());
        let card = container(
            column![
                tx(i18n::t("Integrate this AppImage?"))
                    .size(ui::px(18.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(name).size(ui::px(13.0)).color(p.text_dim),
                Space::new().height(6),
                row![
                    button(tx(i18n::t("Integrate")).size(ui::px(13.0)))
                        .on_press(Msg::ConfirmOpen)
                        .padding([9, 16])
                        .style(ui::primary),
                    button(tx(i18n::t("Cancel")).size(ui::px(13.0)))
                        .on_press(Msg::CancelOpen)
                        .padding([9, 14])
                        .style(ui::ghost),
                ]
                .spacing(8),
            ]
            .spacing(6),
        )
        .padding(20)
        .style(ui::card);

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(ui::root)
            .into()
    }

    fn view_confirm_remove(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let id = self.confirm.clone().unwrap_or_default();
        let item = self.items.iter().find(|i| i.id == id);
        let name = item.map(|i| i.name.clone()).unwrap_or_else(|| id.clone());
        let file = item.map(|i| i.file.clone()).unwrap_or_default();

        let mut shown: Vec<String> = self
            .confirm_paths
            .iter()
            .take(4)
            .map(|path| short_path(path))
            .collect();
        if self.confirm_paths.len() > 4 {
            shown.push(format!("+{}", self.confirm_paths.len() - 4));
        }
        let data: Element<'_, Msg> = if self.confirm_paths.is_empty() {
            tx(i18n::t("No app data found."))
                .size(ui::px(11.0))
                .color(p.text_dim)
                .into()
        } else {
            row![
                checkbox(self.confirm_purge)
                    .size(ui::px(20.0))
                    .style(ui::check)
                    .on_toggle(Msg::TogglePurge),
                column![
                    tx(i18n::t("Also delete all app data"))
                        .size(ui::px(12.0))
                        .color(p.text),
                    tx(shown.join(" · ")).size(ui::px(11.0)).color(p.text_dim),
                ]
                .spacing(2),
            ]
            .spacing(8)
            .align_y(Alignment::Start)
            .into()
        };

        let card = container(
            column![
                tx(i18n::tf("Remove {}?", &[&name]))
                    .size(ui::px(18.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(file).size(ui::px(12.0)).color(p.text_dim),
                Space::new().height(6),
                tx(i18n::t(
                    "The launcher entry (.desktop), the icon, Lever's record and the AppImage are removed."
                ))
                .size(ui::px(12.0))
                .color(p.text_dim),
                tx(i18n::t("The .old backup is deleted too."))
                    .size(ui::px(12.0))
                    .color(p.text_dim),
                Space::new().height(8),
                data,
                Space::new().height(8),
                row![
                    button(tx(i18n::t("Remove")).size(ui::px(13.0)))
                        .on_press(Msg::ConfirmRemove(id.clone()))
                        .padding([9, 16])
                        .style(ui::danger),
                    button(tx(i18n::t("Cancel")).size(ui::px(13.0)))
                        .on_press(Msg::CancelConfirm)
                        .padding([9, 14])
                        .style(ui::ghost),
                ]
                .spacing(8),
            ]
            .spacing(6),
        )
        .padding(20)
        .style(ui::card);

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(ui::root)
            .into()
    }

    fn view_help(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let line = |key: &'static str, label: String| {
            row![
                tx(key).size(ui::px(12.0)).width(90).color(p.text_dim),
                tx(label).size(ui::px(13.0)).color(p.text),
            ]
            .spacing(14)
        };
        let card = container(
            column![
                tx(i18n::t("Keyboard shortcuts"))
                    .size(ui::px(18.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                Space::new().height(4),
                line("↑ / ↓", i18n::t("Navigate")),
                line("Enter", i18n::t("Open selected")),
                line("Ctrl+O", i18n::t("Add AppImage")),
                line("Ctrl+R", i18n::t("Check for updates")),
                line("Ctrl+M", i18n::t("Row menu")),
                line("Ctrl+E", i18n::t("Row options")),
                line("Ctrl+U", i18n::t("Update all")),
                line("F1 / Ctrl+?", i18n::t("This help")),
                line("Ctrl+Q", i18n::t("Quit")),
                line("Esc", i18n::t("Close dialog / quit")),
            ]
            .spacing(7),
        )
        .padding(20)
        .style(ui::card);

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(ui::root)
            .into()
    }

    fn view_list(&self) -> Element<'_, Msg> {
        let p = ui::pal();

        let mut list = column![].spacing(6);
        let mut shown = 0usize;
        for item in &self.items {
            if !self.filter.is_empty()
                && !item
                    .name
                    .to_lowercase()
                    .contains(&self.filter.to_lowercase())
            {
                continue;
            }
            let selected = self.selected == Some(shown);
            shown += 1;
            let busy =
                self.busy.as_deref() == Some(item.id.as_str()) || self.busy.as_deref() == Some("*");

            let icon_el: Element<'_, Msg> = match &item.icon {
                Some(Icon::Png(h)) => image(h.clone()).width(30).height(30).into(),
                None => container(Space::new().width(30).height(30))
                    .style(ui::card)
                    .into(),
            };

            let version = clean_version(&item.version, &item.id);

            let version_pill = if let Some(nv) = &item.new_version {
                let target = clean_version(nv, &item.id);
                container(
                    tx(format!("{version} → {target}"))
                        .size(ui::px(11.0))
                        .color(p.accent),
                )
                .padding([2, 7])
                .style(ui::pill_accent)
            } else if self.updated.contains(&item.id) {
                container(
                    tx(format!("{version} ✓"))
                        .size(ui::px(11.0))
                        .color(p.success),
                )
                .padding([2, 7])
                .style(ui::pill_success)
            } else {
                container(tx(version).size(ui::px(11.0)).color(p.text_dim))
                    .padding([2, 7])
                    .style(ui::pill)
            };

            list = list.push(
                container(
                    row![
                        icon_el,
                        tx(&item.name)
                            .size(ui::px(14.0))
                            .font(SEMIBOLD)
                            .color(p.text),
                        version_pill,
                        Space::new().width(Length::Fill),
                        self.row_actions(item, busy),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([7, 10])
                .style(move |t| {
                    if selected {
                        ui::card_selected(t)
                    } else {
                        ui::card(t)
                    }
                }),
            );
        }

        let content: Element<'_, Msg> = if !self.loaded {
            container(
                column![
                    self.logo(48.0),
                    tx(i18n::t("Loading…")).size(ui::px(13.0)).color(p.text_dim),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else if self.items.is_empty() {
            let empty = column![
                self.logo(64.0),
                tx(i18n::t("No AppImage integrated"))
                    .size(ui::px(16.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(i18n::t(
                    "Add an .AppImage file or drag it into this window."
                ))
                .size(ui::px(13.0))
                .color(p.text_dim),
                Space::new().height(6),
                button(tx(i18n::t("Add AppImage")).size(ui::px(13.0)))
                    .on_press(Msg::AddFile)
                    .padding([9, 16])
                    .style(ui::primary),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            container(empty)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else if shown == 0 {
            container(
                column![
                    tx(i18n::t("Nothing found"))
                        .size(ui::px(15.0))
                        .font(SEMIBOLD)
                        .color(p.text),
                    tx(i18n::t("Adjust the search filter."))
                        .size(ui::px(13.0))
                        .color(p.text_dim),
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else {
            scrollable(container(list).padding([10, 20]).width(Length::Fill))
                .height(Length::Fill)
                .style(ui::scroll)
                .into()
        };

        let footer: Element<'_, Msg> = container(
            tx(if self.items.is_empty() {
                i18n::t("Drag an .AppImage here to integrate.")
            } else {
                i18n::t("Esc closes settings · drag an .AppImage to integrate")
            })
            .size(ui::px(12.0))
            .color(p.text_dim),
        )
        .into();

        container(
            column![
                self.header(),
                rule::horizontal(1).style(|t| iced::widget::rule::Style {
                    color: ui::pal().border,
                    ..iced::widget::rule::default(t)
                }),
                content,
                container(footer).padding([10, 20]).width(Length::Fill),
            ]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ui::root)
        .into()
    }

    fn setting_row<'a>(
        label: String,
        desc: String,
        value: bool,
        which: Toggle,
    ) -> Element<'a, Msg> {
        let p = ui::pal();
        row![
            column![
                tx(label).size(ui::px(14.0)).color(p.text),
                tx(desc).size(ui::px(12.0)).color(p.text_dim),
            ]
            .spacing(2)
            .width(Length::Fill),
            checkbox(value)
                .size(ui::px(22.0))
                .style(ui::check)
                .on_toggle(move |v| Msg::Toggle(which, v)),
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
    }

    fn section<'a>(title: String, rows: Vec<Element<'a, Msg>>) -> Element<'a, Msg> {
        let p = ui::pal();
        let mut col = column![
            tx(title)
                .size(ui::px(12.0))
                .font(SEMIBOLD)
                .color(p.text_dim)
        ]
        .spacing(10);
        for r in rows {
            col = col.push(r);
        }
        container(col).padding([14, 16]).style(ui::card).into()
    }

    fn view_settings(&self) -> Element<'_, Msg> {
        let p = ui::pal();

        let header = row![
            button(tx("←").size(ui::px(16.0)))
                .on_press(Msg::ShowList)
                .padding([6, 12])
                .style(ui::ghost),
            column![
                tx(i18n::t("Settings"))
                    .size(ui::px(20.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(i18n::t("Integration behavior and update checks"))
                    .size(ui::px(12.0))
                    .color(p.text_dim),
            ]
            .spacing(1),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let folder = tx(self.settings.appimages_folder.clone())
            .size(ui::px(13.0))
            .color(p.text);

        let integracao = Self::section(
            i18n::t("INTEGRATION"),
            vec![
                row![
                    column![
                        tx(i18n::t("AppImages folder"))
                            .size(ui::px(14.0))
                            .color(p.text),
                        tx(i18n::t("Where files are kept after integrating"))
                            .size(ui::px(12.0))
                            .color(p.text_dim),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    mouse_area(container(folder).padding([3, 9]).style(ui::pill))
                        .on_press(Msg::PickFolder),
                    button(tx(i18n::t("Change folder")).size(ui::px(12.0)))
                        .on_press(Msg::PickFolder)
                        .padding([6, 10])
                        .style(ui::ghost),
                    button(tx(i18n::t("Default")).size(ui::px(12.0)))
                        .on_press(Msg::FolderDefault)
                        .padding([6, 10])
                        .style(ui::ghost),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
                rule::horizontal(1).into(),
                Self::setting_row(
                    i18n::t("Move on integrate"),
                    i18n::t("Moves the file to the default folder"),
                    self.settings.move_on_integrate,
                    Toggle::Move,
                ),
                Self::setting_row(
                    i18n::t("Manage outside the folder"),
                    i18n::t("Allow integrating AppImages from any directory"),
                    self.settings.manage_outside_folder,
                    Toggle::ManageOutside,
                ),
            ],
        );

        let integracao_extra = Self::section(
            i18n::t("APPIMAGE FILES"),
            vec![
                row![
                    column![
                        tx(i18n::t("Open .AppImage with Lever"))
                            .size(ui::px(14.0))
                            .color(p.text),
                        tx(i18n::t(
                            "Double-clicking an AppImage opens Lever to integrate it"
                        ))
                        .size(ui::px(12.0))
                        .color(p.text_dim),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(
                        tx(i18n::t(if self.handler_registered {
                            "Registered"
                        } else {
                            "Register"
                        }))
                        .size(ui::px(12.0))
                    )
                    .on_press_maybe((!self.handler_registered).then_some(Msg::RegisterHandler),)
                    .padding([6, 10])
                    .style(ui::ghost),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            ],
        );

        let backups = Self::section(
            i18n::t("BACKUPS"),
            vec![
                row![
                    column![
                        tx(i18n::t("Keep old versions"))
                            .size(ui::px(14.0))
                            .color(p.text),
                        tx(i18n::t("Days before .old is deleted (0 = never)"))
                            .size(ui::px(12.0))
                            .color(p.text_dim),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    text_input("30", &self.old_days_input)
                        .on_input(Msg::OldDays)
                        .width(Length::Fixed(84.0))
                        .padding([6, 8])
                        .style(ui::input),
                    button(tx(i18n::t("Delete backups now")).size(ui::px(12.0)))
                        .on_press(Msg::DeleteBackups)
                        .padding([6, 10])
                        .style(ui::danger),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            ],
        );

        let atualizacoes = Self::section(
            i18n::t("UPDATES"),
            vec![
                Self::setting_row(
                    i18n::t("Check on start"),
                    i18n::t("Query GitHub when Lever starts"),
                    self.settings.check_updates_on_start,
                    Toggle::CheckOnStart,
                ),
                Self::setting_row(
                    i18n::t("Notify updates"),
                    i18n::t("Daily notice from the system timer"),
                    self.settings.notify_updates,
                    Toggle::Notify,
                ),
                Self::setting_row(
                    i18n::t("Detect source automatically"),
                    i18n::t("Find the GitHub repository when integrating an AppImage"),
                    self.settings.auto_detect_source,
                    Toggle::AutoDetect,
                ),
                Self::setting_row(
                    i18n::t("Include pre-releases"),
                    i18n::t("Also consider beta releases"),
                    self.settings.include_prereleases,
                    Toggle::Prereleases,
                ),
            ],
        );

        container(
            column![
                header,
                rule::horizontal(1),
                scrollable(
                    column![integracao, integracao_extra, backups, atualizacoes]
                        .spacing(14)
                        .padding([6, 0])
                )
                .height(Length::Fill)
                .style(ui::scroll),
            ]
            .spacing(14)
            .padding([16, 20])
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ui::root)
        .into()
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
