//! Instância única: uma janela só, e um pedido de abertura entregue a ela.

use std::fs::File;
use std::path::PathBuf;

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

fn lock_path() -> PathBuf {
    runtime_dir().join("lever-gui.lock")
}

fn open_path() -> PathBuf {
    runtime_dir().join("lever-gui.open")
}

/// Mantém o lock enquanto a instância roda. `None` quando já existe outra.
pub fn claim() -> Option<File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path())
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

/// Pede à instância que já está aberta para mostrar a confirmação de integração.
pub fn request_open(path: &std::path::Path) -> bool {
    let tmp = open_path().with_extension("open.tmp");
    std::fs::write(&tmp, path.as_os_str().as_encoded_bytes()).is_ok()
        && std::fs::rename(&tmp, open_path()).is_ok()
}

/// Consome o pedido pendente, se houver.
pub fn take_request() -> Option<PathBuf> {
    let p = open_path();
    let raw = std::fs::read(&p).ok()?;
    let _ = std::fs::remove_file(&p);
    use std::os::unix::ffi::OsStringExt;
    let mut bytes = raw;
    while matches!(bytes.last(), Some(b'\n' | b'\r')) {
        bytes.pop();
    }
    if bytes.is_empty() {
        return None;
    }
    // caminhos no Linux não precisam ser UTF-8
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}
