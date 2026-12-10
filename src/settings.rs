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
    /// Verificar atualizações ao abrir a GUI.
    pub check_updates_on_start: bool,
    /// Notificar quando houver atualização (timer diário).
    pub notify_updates: bool,
    /// Tentar descobrir a fonte de atualização automaticamente (GitHub).
    #[serde(default = "default_true")]
    pub auto_detect_source: bool,
    /// Considerar releases prévias (beta) ao procurar a última versão.
    #[serde(default)]
    pub include_prereleases: bool,
    /// Dias antes de apagar o `.old` (0 = nunca).
    #[serde(default = "default_keep_days")]
    pub keep_old_days: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appimages_folder: "~/AppImages".into(),
            move_on_integrate: true,
            manage_outside_folder: true,
            check_updates_on_start: false,
            notify_updates: true,
            auto_detect_source: true,
            include_prereleases: false,
            keep_old_days: 30,
        }
    }
}

fn default_keep_days() -> u64 {
    30
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_antigas_ganham_30_dias_de_backup() {
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v.as_object_mut().unwrap().remove("keep_old_days");
        let s: Settings = serde_json::from_value(v).unwrap();
        assert_eq!(s.keep_old_days, 30);
    }
}

fn config_path() -> PathBuf {
    crate::install::config_home().join("lever/settings.json")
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
        crate::install::write_atomic(&p, serde_json::to_string_pretty(self)?.as_bytes())
    }

    pub fn folder(&self) -> PathBuf {
        expand(&self.appimages_folder)
    }
}

fn default_true() -> bool {
    true
}
