use lever_core::gui::{load_items, App};

fn theme(_state: &App) -> iced::Theme {
    lever_core::ui::theme()
}

fn main() -> iced::Result {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--open" {
            if let Some(path) = args.next() {
                unsafe { std::env::set_var("LEVER_OPEN", path) };
            }
        }
    }

    // No Wayland o wgpu tenta GLES e trava antes de mapear a janela; com Vulkan
    // (RADV/ANV) abre normal. Só força quando existe ICD Vulkan instalado.
    if std::env::var_os("WGPU_BACKEND").is_none()
        && std::path::Path::new("/usr/share/vulkan/icd.d").exists()
    {
        unsafe { std::env::set_var("WGPU_BACKEND", "vulkan") };
    }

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

    iced::application(App::boot, App::update, App::view)
        .title("Lever")
        .subscription(App::subscription)
        .theme(theme)
        .window(iced::window::Settings {
            size: iced::Size::new(880.0, 620.0),
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "lever".into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .run()
}
