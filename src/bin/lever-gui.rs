use lever_core::gui::{load_items, App};

fn theme(_state: &App) -> iced::Theme {
    lever_core::ui::theme()
}

fn main() -> iced::Result {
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
        .window_size((880.0, 620.0))
        .run()
}
