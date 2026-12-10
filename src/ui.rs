//! Paleta e estilos visuais do Lever, derivados do tema atual do Omarchy.

use iced::widget::{button, checkbox, container, scrollable, text_input};
use iced::{Background, Border, Color, Shadow, Theme};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy)]
pub struct Pal {
    pub window: Color,
    pub surface: Color,
    pub surface_hi: Color,
    pub border: Color,
    pub text: Color,
    pub text_dim: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub danger: Color,
    pub success: Color,
}

fn hex(s: &str, fallback: Color) -> Color {
    let s = s.trim().trim_matches('"');
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 && s.len() != 8 {
        return fallback;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok();
    let g = u8::from_str_radix(&s[2..4], 16).ok();
    let b = u8::from_str_radix(&s[4..6], 16).ok();
    let a = if s.len() == 8 {
        u8::from_str_radix(&s[6..8], 16).ok().unwrap_or(255)
    } else {
        255
    };
    match (r, g, b) {
        (Some(r), Some(g), Some(b)) => Color::from_rgba8(r, g, b, a as f32 / 255.0),
        _ => fallback,
    }
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}

fn luminance(c: Color) -> f32 {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
}

/// Contraste WCAG 2.1 entre duas cores opacas.
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    fn chan(c: f32) -> f32 {
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    let la = 0.2126 * chan(a.r) + 0.7152 * chan(a.g) + 0.0722 * chan(a.b);
    let lb = 0.2126 * chan(b.r) + 0.7152 * chan(b.g) + 0.0722 * chan(b.b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Clareia `fg` em direção a `toward` até atingir `min` de contraste sobre `bg`.
pub fn ensure_contrast(fg: Color, bg: Color, toward: Color, min: f32) -> Color {
    let mut c = fg;
    for step in 1..=10 {
        if contrast_ratio(c, bg) >= min {
            break;
        }
        c = mix(fg, toward, step as f32 / 10.0);
    }
    c
}

pub const MIN_CONTRAST: f32 = 4.5;

/// Maior contraste entre `a` e `b` sobre `bg`, ajustando se necessário.
fn readable_on(bg: Color, a: Color, b: Color, toward: Color, min: f32) -> Color {
    let pick = if contrast_ratio(a, bg) >= contrast_ratio(b, bg) {
        a
    } else {
        b
    };
    ensure_contrast(pick, bg, toward, min)
}

/// Garante contraste sobre as duas superfícies em que o texto aparece.
fn readable_on_both(bg1: Color, bg2: Color, c: Color, toward: Color, min: f32) -> Color {
    let worst = if contrast_ratio(c, bg1) <= contrast_ratio(c, bg2) {
        bg1
    } else {
        bg2
    };
    ensure_contrast(c, worst, toward, min)
}

/// Onde o Omarchy publica o tema atual (symlink trocado a cada theme set).
fn theme_file() -> std::path::PathBuf {
    let current = crate::install::home().join(".local/state/omarchy/current/theme/colors.toml");
    if current.exists() {
        return current;
    }
    // compatibilidade com instalações antigas
    theme_dir()
        .map(|d| d.join("colors.toml"))
        .unwrap_or(current)
}

fn theme_dir() -> Option<std::path::PathBuf> {
    let slug = std::process::Command::new("omarchy-theme-current")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_lowercase())
        .filter(|s| !s.is_empty())?;
    let user = crate::install::home().join(".config/omarchy/themes").join(&slug);
    let sys = std::path::PathBuf::from("/usr/share/omarchy/themes").join(&slug);
    [user, sys].into_iter().find(|p| p.join("colors.toml").exists())
}

/// Marca de mudança: o symlink do tema e o colors.toml que ele aponta.
pub fn theme_stamp() -> Option<(u128, u128)> {
    fn t(p: &std::path::Path, follow: bool) -> u128 {
        let md = if follow { std::fs::metadata(p) } else { std::fs::symlink_metadata(p) };
        md.and_then(|m| m.modified()).ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    }
    let theme = crate::install::home().join(".local/state/omarchy/current/theme");
    let c = theme_file();
    Some((t(&theme, false), t(&c, true)))
}

fn parse_colors(path: &std::path::Path) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    if let Ok(raw) = std::fs::read_to_string(path) {
        for line in raw.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    map
}

fn parse_colors_file(path: &std::path::Path) -> std::collections::HashMap<String, String> {
    parse_colors(path)
}

fn fallback_pal() -> Pal {
    Pal {
        window: hex("#0B0C16", Color::from_rgb8(11, 12, 22)),
        surface: hex("#151828", Color::from_rgb8(21, 24, 40)),
        surface_hi: hex("#1f253a", Color::from_rgb8(31, 37, 58)),
        border: hex("#2d3450", Color::from_rgb8(45, 52, 80)),
        text: hex("#ddf7ff", Color::from_rgb8(221, 247, 255)),
        text_dim: hex("#8a90b0", Color::from_rgb8(138, 144, 176)),
        accent: hex("#82FB9C", Color::from_rgb8(130, 251, 156)),
        on_accent: Color::from_rgb8(8, 12, 10),
        danger: hex("#e06c75", Color::from_rgb8(224, 108, 117)),
        success: hex("#4fe88f", Color::from_rgb8(79, 232, 143)),
    }
}

fn build_pal(path: &std::path::Path) -> Pal {
    let fallback = fallback_pal();
    let c = parse_colors_file(path);
    if c.is_empty() {
        return fallback;
    }
    let get = |k: &str, def: Color| c.get(k).map(|v| hex(v, def)).unwrap_or(def);

    let window = get("background", fallback.window);
    let surface = get("lighter_background", mix(window, fallback.text, 0.06));
    let surface_hi = get("selection", mix(window, fallback.text, 0.12));
    let text = get("foreground", fallback.text);
    let text_dim = get("dark_foreground", mix(text, window, 0.45));
    let accent = get("accent", fallback.accent);

    Pal {
        window,
        surface,
        surface_hi,
        border: mix(window, text, 0.16),
        text,
        text_dim,
        accent,
        on_accent: readable_on(
            accent,
            Color::from_rgb8(8, 10, 12),
            Color::from_rgb8(250, 250, 252),
            if luminance(accent) > 0.5 { Color::BLACK } else { Color::WHITE },
            MIN_CONTRAST,
        ),
        danger: {
            let c = get("red", fallback.danger);
            // alguns temas usam "red" para outra cor (ex.: verde neon)
            let c = if c.g > c.r * 1.1 { hex("#ff5f66", fallback.danger) } else { c };
            readable_on_both(window, surface, c, text, MIN_CONTRAST)
        },
        success: get("green", fallback.success),
    }
}

struct CachedPal {
    stamp: Option<(u128, u128)>,
    initialized: bool,
    pal: Pal,
}

static PAL: OnceLock<std::sync::Mutex<CachedPal>> = OnceLock::new();

/// Paleta do tema atual, recalculada quando o tema muda.
pub fn pal() -> Pal {
    let stamp = theme_stamp();
    let cell = PAL.get_or_init(|| std::sync::Mutex::new(CachedPal {
        stamp: None,
        initialized: false,
        pal: fallback_pal(),
    }));
    let mut c = cell.lock().unwrap_or_else(|e| e.into_inner());
    if !c.initialized || c.stamp != stamp {
        c.pal = build_pal(&theme_file());
        c.stamp = stamp;
        c.initialized = true;
    }
    c.pal
}

/// Métricas do desktop: raio de canto do Hyprland e tamanho base do texto.
#[derive(Clone, Copy)]
pub struct Metrics {
    pub radius: f32,
    pub base: f32,
}

static METRICS: OnceLock<std::sync::Mutex<(Option<(u128, u128)>, bool, Metrics)>> = OnceLock::new();

pub fn metrics() -> Metrics {
    let theme = theme_stamp().unwrap_or_default();
    let shell = crate::install::home().join(".config/omarchy/shell.toml");
    let shell_stamp = std::fs::metadata(&shell)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let stamp = Some((theme.0, theme.1 ^ shell_stamp));
    let cell = METRICS.get_or_init(|| std::sync::Mutex::new((
        None,
        false,
        Metrics { radius: 0.0, base: 12.0 },
    )));
    let mut c = cell.lock().unwrap_or_else(|e| e.into_inner());
    if !c.1 || c.0 != stamp {
        c.2.base = shell_base_size(&shell);
        c.0 = stamp;
        c.1 = true;
    }
    c.2.radius = hyprland_rounding();
    c.2
}

static RADIUS: std::sync::Mutex<Option<f32>> = std::sync::Mutex::new(None);
static RADIUS_REFRESHING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn radius_cache() -> std::path::PathBuf {
    crate::install::home().join(".cache/lever/radius")
}

fn cached_rounding() -> f32 {
    std::fs::read_to_string(radius_cache())
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0.0)
}

/// Raio do Hyprland fora do caminho da primeira pintura: usa o último valor
/// medido e remede em background. `hyprctl` levava de 16 ms a meio segundo e
/// segurava o primeiro frame.
fn hyprland_rounding() -> f32 {
    if let Ok(v) = RADIUS.lock() {
        if let Some(v) = *v {
            return v;
        }
    }
    let cached = cached_rounding();
    if RADIUS_REFRESHING.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return cached;
    }
    std::thread::spawn(|| {
        let v = std::process::Command::new("/usr/bin/hyprctl")
            .args(["getoption", "decoration:rounding"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("int:"))
                    .and_then(|v| v.trim().parse::<f32>().ok())
            })
            .unwrap_or(0.0);
        let path = radius_cache();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, v.to_string());
        if let Ok(mut c) = RADIUS.lock() {
            *c = Some(v);
        }
        RADIUS_REFRESHING.store(false, std::sync::atomic::Ordering::Relaxed);
    });
    cached
}

fn shell_base_size(path: &std::path::Path) -> f32 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("base-size"))
                .and_then(|v| v.split('=').nth(1))
                .and_then(|v| v.trim().parse::<f32>().ok())
        })
        .unwrap_or(12.0)
}

/// Escala um tamanho de fonte do app pelo tamanho base do desktop.
pub fn px(size: f32) -> f32 {
    (size * metrics().base / 12.0).max(8.0)
}

/// Raio para painéis e cards.
pub fn radius_panel() -> f32 {
    metrics().radius
}

/// Raio para elementos pequenos (pills, botões, inputs).
pub fn radius_small() -> f32 {
    metrics().radius.min(4.0)
}

/// Paleta calculada a partir de um diretório de tema do Omarchy./// Paleta calculada a partir de um diretório de tema do Omarchy.
pub fn palette_for(dir: &std::path::Path) -> Option<Pal> {
    let c = parse_colors(&dir.join("colors.toml"));
    if c.is_empty() {
        return None;
    }
    let get = |k: &str, def: Color| c.get(k).map(|v| hex(v, def)).unwrap_or(def);
    let window = get("background", Color::from_rgb8(11, 12, 22));
    let surface = get("lighter_background", mix(window, Color::WHITE, 0.06));
    let text = get("foreground", Color::WHITE);
    let accent = get("accent", Color::from_rgb8(130, 251, 156));
    let dark_on = Color::from_rgb8(8, 10, 12);
    let light_on = Color::from_rgb8(250, 250, 252);
    let red = get("red", Color::from_rgb8(255, 95, 102));
    let red = if red.g > red.r * 1.1 {
        Color::from_rgb8(255, 95, 102)
    } else {
        red
    };
    Some(Pal {
        window,
        surface,
        surface_hi: get("selection", mix(window, text, 0.12)),
        border: mix(window, text, 0.16),
        text,
        text_dim: ensure_contrast(
            get("dark_foreground", mix(text, window, 0.45)),
            surface,
            text,
            MIN_CONTRAST,
        ),
        accent,
        on_accent: readable_on(accent, dark_on, light_on, dark_on, MIN_CONTRAST),
        danger: readable_on_both(window, surface, red, text, MIN_CONTRAST),
        success: get("green", Color::from_rgb8(79, 232, 143)),
    })
}

pub fn theme() -> Theme {
    let p = pal();
    Theme::custom(
        "Lever",
        iced::theme::Palette {
            background: p.window,
            text: p.text,
            primary: p.accent,
            success: p.success,
            danger: p.danger,
            warning: p.accent,
        },
    )
}

fn radius(r: f32) -> Border {
    Border {
        radius: r.into(),
        ..Border::default()
    }
}

// ---------- containers ----------

pub fn root(_t: &Theme) -> container::Style {
    let p = pal();
    container::Style {
        background: Some(Background::Color(p.window)),
        text_color: Some(p.text),
        ..container::Style::default()
    }
}

pub fn card(_t: &Theme) -> container::Style {
    let p = pal();
    container::Style {
        background: Some(Background::Color(p.surface)),
        border: Border {
            color: p.border,
            width: 1.0,
            radius: radius_panel().into(),
        },
        snap: false,
        ..container::Style::default()
    }
}

/// Card em foco pelo teclado.
pub fn card_selected(_t: &Theme) -> container::Style {
    let p = pal();
    container::Style {
        background: Some(Background::Color(p.surface_hi)),
        border: Border {
            color: p.accent,
            width: 1.0,
            radius: radius_panel().into(),
        },
        snap: false,
        ..container::Style::default()
    }
}

/// Barra de status/toast flutuante.
pub fn toast(_t: &Theme) -> container::Style {
    let p = pal();
    container::Style {
        background: Some(Background::Color(p.surface_hi)),
        border: Border {
            color: p.accent,
            width: 1.0,
            radius: radius_panel().into(),
        },
        // Sem sombra: o tiny-skia só limpa os retângulos de damage e a sombra
        // desfocada fica pintada fora deles, escurecendo a cada frame.
        shadow: Shadow::default(),
        text_color: Some(p.text),
        snap: false,
    }
}

/// Chip discreto (versão, contadores).
pub fn pill(_t: &Theme) -> container::Style {
    let p = pal();
    container::Style {
        background: Some(Background::Color(p.surface_hi)),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: radius_small().into(),
        },
        text_color: Some(p.text_dim),
        snap: false,
        ..container::Style::default()
    }
}

/// Pill de "tem update": alvo em destaque.
pub fn pill_accent(_t: &Theme) -> container::Style {
    let p = pal();
    container::Style {
        background: Some(Background::Color(mix(p.accent, p.surface, 0.82))),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: radius_small().into(),
        },
        text_color: Some(p.accent),
        snap: false,
        ..container::Style::default()
    }
}

/// Pill de "acabou de atualizar".
pub fn pill_success(_t: &Theme) -> container::Style {
    let p = pal();
    container::Style {
        background: Some(Background::Color(mix(p.success, p.surface, 0.82))),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: radius_small().into(),
        },
        text_color: Some(p.success),
        snap: false,
        ..container::Style::default()
    }
}

// ---------- botões ----------

pub fn primary(_t: &Theme, status: button::Status) -> button::Style {
    let p = pal();
    let bg = match status {
        button::Status::Hovered => mix(p.accent, p.text, 0.18),
        button::Status::Pressed => mix(p.accent, p.window, 0.18),
        button::Status::Disabled => mix(p.accent, p.window, 0.55),
        _ => p.accent,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if matches!(status, button::Status::Disabled) {
            p.text_dim
        } else {
            p.on_accent
        },
        border: radius(radius_small()),
        ..button::Style::default()
    }
}

pub fn ghost(_t: &Theme, status: button::Status) -> button::Style {
    let p = pal();
    let bg = match status {
        button::Status::Hovered => Some(Background::Color(p.surface_hi)),
        button::Status::Pressed => Some(Background::Color(mix(p.surface_hi, p.window, 0.3))),
        _ => Some(Background::Color(mix(p.surface, p.window, 0.35))),
    };
    button::Style {
        background: bg,
        text_color: if matches!(status, button::Status::Disabled) {
            mix(p.text_dim, p.window, 0.4)
        } else {
            p.text
        },
        border: radius(radius_small()),
        ..button::Style::default()
    }
}

pub fn danger(_t: &Theme, status: button::Status) -> button::Style {
    let p = pal();
    let bg = match status {
        button::Status::Hovered => Some(Background::Color(mix(p.danger, p.window, 0.75))),
        button::Status::Pressed => Some(Background::Color(mix(p.danger, p.window, 0.6))),
        _ => None,
    };
    button::Style {
        background: bg,
        text_color: p.danger,
        border: radius(radius_small()),
        ..button::Style::default()
    }
}

// ---------- entradas ----------

pub fn input(_t: &Theme, status: text_input::Status) -> text_input::Style {
    let p = pal();
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(p.surface),
        border: Border {
            color: if focused { p.accent } else { p.border },
            width: 1.0,
            radius: radius_small().into(),
        },
        icon: p.text_dim,
        placeholder: p.text_dim,
        value: p.text,
        selection: mix(p.accent, p.window, 0.6),
    }
}

pub fn check(_t: &Theme, status: checkbox::Status) -> checkbox::Style {
    let p = pal();
    let (checked, hovered) = match status {
        checkbox::Status::Active { is_checked } => (is_checked, false),
        checkbox::Status::Hovered { is_checked } => (is_checked, true),
        checkbox::Status::Disabled { is_checked } => (is_checked, false),
    };
    let bg = if checked {
        p.accent
    } else if hovered {
        p.surface_hi
    } else {
        p.surface
    };
    checkbox::Style {
        background: Background::Color(bg),
        icon_color: p.on_accent,
        border: Border {
            color: if checked { p.accent } else { p.border },
            width: 1.0,
            radius: radius_small().into(),
        },
        text_color: Some(p.text),
    }
}

/// Cabeçalho com superfície própria.
pub fn header(_t: &Theme) -> container::Style {
    let p = pal();
    container::Style {
        background: Some(Background::Color(p.surface)),
        border: Border {
            color: p.border,
            width: 0.0,
            radius: 0.0.into(),
        },
        text_color: Some(p.text),
        snap: false,
        ..container::Style::default()
    }
}

/// Scrollbar discreta no tom do tema.
pub fn scroll(_t: &Theme, _s: scrollable::Status) -> scrollable::Style {
    let p = pal();
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(mix(p.border, p.text, 0.15)),
            border: Border {
                radius: radius_small().into(),
                ..Border::default()
            },
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(p.surface_hi),
            border: Border {
                radius: radius_small().into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            icon: p.text,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contraste_calcula_corretamente() {
        let white = Color::WHITE;
        let black = Color::BLACK;
        assert!((contrast_ratio(white, black) - 21.0).abs() < 0.1);
        assert!((contrast_ratio(white, white) - 1.0).abs() < 0.01);
    }

    #[test]
    fn ajuste_atinge_o_minimo() {
        let bg = Color::from_rgb8(21, 24, 40);
        let dim = Color::from_rgb8(106, 110, 149);
        assert!(contrast_ratio(dim, bg) < MIN_CONTRAST);
        let fixed = ensure_contrast(dim, bg, Color::WHITE, MIN_CONTRAST);
        assert!(contrast_ratio(fixed, bg) >= MIN_CONTRAST);
    }
}
