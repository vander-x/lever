use lever_core::gui::{load_items, App};

fn theme(_state: &App) -> iced::Theme {
    lever_core::ui::theme()
}

fn main() -> iced::Result {
    let mut open: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--open" => {
                if let Some(path) = args.next() {
                    open = Some(path);
                }
            }
            "--version" | "-V" => {
                println!("lever-gui {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!("lever-gui {}", env!("CARGO_PKG_VERSION"));
                println!();
                println!("Usage: lever-gui [--open <AppImage>]");
                println!();
                println!("  --open <file>  integrate this AppImage (asks first)");
                println!("  --version      print the version");
                println!("  --help         print this help");
                println!();
                println!("No arguments opens the window.");
                println!();
                println!("Keys: F1 help · arrows select · Enter open · Ctrl+O add · Ctrl+Q quit");
                return Ok(());
            }
            _ => {}
        }
    }
    if let Some(path) = open.as_deref() {
        unsafe { std::env::set_var("LEVER_OPEN", path) };
    }

    // No Wayland o wgpu tenta GLES e trava antes de mapear a janela; com Vulkan
    // (RADV/ANV) abre normal. Só força quando existe ICD Vulkan instalado.
    if std::env::var_os("WGPU_BACKEND").is_none()
        && std::path::Path::new("/usr/share/vulkan/icd.d").exists()
    {
        unsafe { std::env::set_var("WGPU_BACKEND", "vulkan") };
    }

    // Antes do iced: o cosmic-text lê todas as fontes do sistema na abertura.
    lever_core::fonts::prepare();

    if std::env::args().any(|a| a == "--dump") {
        for it in load_items() {
            println!(
                "{:<28} {:<10} {} {}",
                it.id,
                it.version,
                it.name,
                if it.has_update { "[sincronizável]" } else { "" }
            );
        }
        return Ok(());
    }

    // Uma janela só. Um segundo pedido de abertura é entregue à instância viva.
    let Some(_instance) = lever_core::instance::claim() else {
        if let Some(path) = open.as_deref() {
            lever_core::instance::request_open(std::path::Path::new(path));
        } else {
            lever_core::instance::request_focus();
        }
        return Ok(());
    };
    lever_core::instance::listen();

    iced::application(App::boot, App::update, App::view)
        .title("Lever")
        .subscription(App::subscription)
        .theme(theme)
        .window(iced::window::Settings {
            size: {
                let (w, h) = lever_core::gui::saved_window_size();
                iced::Size::new(w, h)
            },
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "lever".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .run()
}
