//! Instância única: uma janela só, e pedidos de abrir/focar entregues a ela.
//!
//! O pedido vai por um socket em `XDG_RUNTIME_DIR`: a segunda instância conecta,
//! escreve uma linha e sai; a primeira aceita e age na hora. Um arquivo de spool
//! exigia que a instância viva acordasse para procurá-lo.

use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::OnceLock;

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

fn lock_path() -> PathBuf {
    runtime_dir().join("lever-gui.lock")
}

fn socket_path() -> PathBuf {
    runtime_dir().join("lever-gui.sock")
}

static LISTENER: OnceLock<UnixListener> = OnceLock::new();

/// Mantém o lock enquanto a instância roda. `None` quando já existe outra.
///
/// Espera um pouco antes de desistir: quem fecha e reabre em seguida, ou um
/// upgrade que reinicia o app, ainda encontra o processo antigo terminando.
pub fn claim() -> Option<File> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path())
        .ok()?;
    for attempt in 0..40 {
        if file.try_lock().is_ok() {
            return Some(file);
        }
        if attempt < 39 {
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
    None
}

/// Cria o socket que recebe os pedidos. Chamar depois de `claim()`.
pub fn listen() -> bool {
    let path = socket_path();
    // Um socket de uma execução anterior que morreu sem limpar.
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(listener) => LISTENER.set(listener).is_ok(),
        Err(_) => false,
    }
}

pub fn listening() -> bool {
    LISTENER.get().is_some()
}

pub enum Request {
    Open(PathBuf),
    Focus,
}

/// Bloqueia até a próxima instância pedir algo.
pub fn next_request() -> Option<Request> {
    let listener = LISTENER.get()?;
    let (mut stream, _) = listener.accept().ok()?;
    // Caminhos no Linux não precisam ser UTF-8, então lê bytes e não linha.
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > 64 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with(b"focus") {
        return Some(Request::Focus);
    }
    let path = raw.strip_prefix(b"open\t")?;
    let path = path.strip_suffix(b"\n").unwrap_or(path);
    Some(Request::Open(PathBuf::from(std::ffi::OsString::from_vec(
        path.to_vec(),
    ))))
}

fn send(msg: &[u8]) -> bool {
    UnixStream::connect(socket_path())
        .map(|mut s| s.write_all(msg).is_ok())
        .unwrap_or(false)
}

/// Pede à instância viva para mostrar a confirmação de integração.
pub fn request_open(path: &std::path::Path) -> bool {
    let mut msg = b"open\t".to_vec();
    msg.extend_from_slice(path.as_os_str().as_bytes());
    msg.push(b'\n');
    // A instância viva pode estar entre o claim e o listen: tenta por um instante.
    for _ in 0..15 {
        if send(&msg) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    false
}

/// Pede à instância viva para trazer a janela para frente.
pub fn request_focus() -> bool {
    send(b"focus\n")
}
