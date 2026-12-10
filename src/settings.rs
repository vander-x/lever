//! Configurações persistentes (espelha as opções do Gear Lever).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// Pasta padrão onde os AppImages são guardados (padrão: ~/AppImages).
    pub appimages_folder: String,
    /// Mover o AppImage para a pasta padrão ao integrar.
    pub move_on_integrate: bool,
    /// Gerenciar AppImages que estão fora da pasta padrão.
    pub manage_outside_folder: bool,
    /// Apagar o AppImage ao remover a integração.
    pub delete_file_on_remove: bool,
    /// Verificar atualizações ao abrir a GUI.
    pub check_updates_on_start: bool,
    /// Notificar quando houver atualização (timer diário).
    pub notify_updates: bool,
    /// Tentar descobrir a fonte de atualização automaticamente (GitHub).
    #[serde(default = "default_true")]
    pub auto_detect_source: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appimages_folder: "~/AppImages".into(),
            move_on_integrate: true,
            manage_outside_folder: true,
            delete_file_on_remove: false,
            check_updates_on_start: false,
            notify_updates: true,
            auto_detect_source: true,
        }
    }
}

fn config_path() -> PathBuf {
    crate::install::home().join(".config/lever/settings.json")
}

/// Expande `~` e devolve caminho absoluto.
pub fn expand(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        crate::install::home().join(rest)
    } else if p == "~" {
        crate::install::home()
    } else {
        PathBuf::from(p)
    }
}

impl Settings {
    pub fn load() -> Self {
        let p = config_path();
        std::fs::read_to_string(p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let p = config_path();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // tmp + rename: um crash no meio não deixa settings.json pela metade
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, &p)?;
        Ok(())
    }

    pub fn folder(&self) -> PathBuf {
        expand(&self.appimages_folder)
    }
}

fn default_true() -> bool {
    true
}
