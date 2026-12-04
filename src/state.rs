//! Estado persistido (JSON, sem banco).

use crate::install;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRecord {
    pub id: String,
    pub name: String,
    pub version: String,
    pub appimage_path: String,
    pub desktop_path: String,
    pub icon_name: String,
    pub icon_path: Option<String>,
    pub update_info: Option<String>,
    /// Argumentos extras passados ao AppImage ao abrir.
    #[serde(default)]
    pub args: Vec<String>,
    /// Variáveis de ambiente extras (K=V) ao abrir.
    #[serde(default)]
    pub env: Vec<(String, String)>,
    /// "sha256-ok", "pgp-ok", "unverified" ou "mismatch".
    #[serde(default)]
    pub signature: Option<String>,
    /// Versão que ficou em <path>.old depois de uma atualização.
    #[serde(default)]
    pub previous_version: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct State {
    pub apps: Vec<AppRecord>,
}

fn state_path() -> PathBuf {
    install::home().join(".local/share/lever/apps.json")
}

impl State {
    pub fn load() -> Result<Self> {
        let p = state_path();
        if !p.exists() {
            return Ok(Self::default());
        }
        let data = std::fs::read_to_string(&p)?;
        Ok(serde_json::from_str(&data).unwrap_or_default())
    }

    pub fn save(&self) -> Result<()> {
        let p = state_path();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        // serializa GUI e timer (o timer diário também grava este arquivo)
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(p.with_extension("lock"))?;
        lock.lock()?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, &p)?;
        let _ = lock.unlock();
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&AppRecord> {
        self.apps.iter().find(|a| a.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut AppRecord> {
        self.apps.iter_mut().find(|a| a.id == id)
    }

    pub fn upsert(&mut self, rec: AppRecord) {
        // um AppImage = um registro (evita ids duplicados vindos de .desktop diferentes)
        self.apps
            .retain(|a| a.id == rec.id || a.appimage_path != rec.appimage_path);
        if let Some(slot) = self.get_mut(&rec.id) {
            *slot = rec;
        } else {
            self.apps.push(rec);
        }
        self.apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    }

    pub fn remove(&mut self, id: &str) {
        self.apps.retain(|a| a.id != id);
    }
}
