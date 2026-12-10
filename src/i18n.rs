//! Traduções da interface, seguindo o idioma escolhido no Omarchy.

use std::path::PathBuf;
use std::sync::OnceLock;

fn language_file() -> PathBuf {
    crate::install::home().join(".config/omarchy/language")
}

fn read_language() -> String {
    std::fs::read_to_string(language_file())
        .ok()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "en".into())
}

/// Idioma atual (ex.: "pt-br", "en"), relido quando o arquivo muda.
pub fn lang() -> String {
    static CACHE: OnceLock<std::sync::Mutex<(u128, String)>> = OnceLock::new();
    let stamp = std::fs::metadata(language_file())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let cell = CACHE.get_or_init(|| {
        std::sync::Mutex::new((u128::MAX, read_language()))
    });
    let mut c = cell.lock().unwrap_or_else(|e| e.into_inner());
    if c.0 != stamp {
        c.1 = read_language();
        c.0 = stamp;
    }
    c.1.clone()
}

/// Traduz uma chave em inglês para o idioma atual.
pub fn t(key: &str) -> String {
    if lang().starts_with("pt") {
        pt(key).unwrap_or(key).to_string()
    } else {
        key.to_string()
    }
}

/// Traduz e substitui os `{}` na ordem dos argumentos.
pub fn tf(key: &str, args: &[&str]) -> String {
    let mut out = t(key);
    for arg in args {
        if let Some(pos) = out.find("{}") {
            out.replace_range(pos..pos + 2, arg);
        }
    }
    out
}

fn pt(key: &str) -> Option<&'static str> {
    Some(match key {
        "{} AppImages integrated" => "{} AppImages integrados",
        "1 AppImage integrated" => "1 AppImage integrado",
        "{} AppImages · 1 update available" => "{} AppImages · 1 atualização disponível",
        "1 update available" => "1 atualização disponível",
        "1 AppImage · 1 update available" => "1 AppImage · 1 atualização disponível",
        "1 AppImage · {} updates available" => "1 AppImage · {} atualizações disponíveis",
        "{} updates available" => "{} atualizações disponíveis",
        "Check" => "Verificar",
        "Check for updates" => "Verificar atualizações",
        "More" => "Mais",
        "Close" => "Fechar",
        "Row menu" => "Menu da linha",
        "Row options" => "Opções da linha",
        "checking {}/{}: {}" => "verificando {}/{}: {}",
        "cancelling…" => "cancelando…",
        "cancelled" => "cancelado",
        "cancelled ({} checked)" => "cancelado ({} verificados)",
        "check cancelled" => "verificação cancelada",
        "settings saved" => "ajustes salvos",
        "Copy" => "Copiar",
        "error copied" => "erro copiado",
        "searching for a source…" => "procurando uma fonte…",
        "source detected: {}" => "fonte detectada: {}",
        "no GitHub source found" => "nenhuma fonte no GitHub encontrada",
        "Detect source automatically" => "Detectar fonte automaticamente",
        "Include pre-releases" => "Incluir pré-releases",
        "BACKUPS" => "BACKUPS",
        "Keep old versions" => "Manter versões antigas",
        "Days before .old is deleted (0 = never)" => {
            "Dias antes de apagar o .old (0 = nunca)"
        }
        "Delete backups now" => "Excluir backups agora",
        "{} backup(s) deleted" => "{} backup(s) excluído(s)",
        "Also consider beta releases" => "Considera também versões beta",
        "checked {} ago" => "verificado há {}",
        "just now" => "agora mesmo",

        "APPIMAGE FILES" => "ARQUIVOS .APPIMAGE",
        "options saved" => "opções salvas",
        "UPDATE" => "ATUALIZAÇÃO",
        "EXECUTION" => "EXECUÇÃO",
        "Signature: {}" => "Assinatura: {}",
        "{} AppImages · {} updates available" => "{} AppImages · {} atualizações disponíveis",
        "Search app…" => "Buscar app…",
        "Add" => "Adicionar",
        "Update all" => "Atualizar tudo",
        "Update all ({})" => "Atualizar tudo ({})",
        "Settings" => "Ajustes",
        "Open" => "Abrir",
        "Folder" => "Pasta",
        "Source" => "Fonte",
        "Options" => "Opções",
        "App options" => "Opções do app",
        "Launch arguments" => "Argumentos de execução",
        "Hash matches (integrity)" => "Hash confere (integridade)",
        "PGP signature verified" => "Assinatura PGP verificada",
        "Hash or signature mismatch" => "Hash ou assinatura não confere",
        "Signature present, not verified" => "Assinatura presente, não verificada",
        "No embedded signature" => "Sem assinatura embutida",
        "e.g. --no-sandbox --enable-features=WaylandWindowDecorations" => {
            "ex.: --no-sandbox --enable-features=WaylandWindowDecorations"
        }
        "Environment (KEY=VALUE, space-separated)" => {
            "Ambiente (CHAVE=VALOR, separado por espaço)"
        }
        "e.g. MANGOHUD=1" => "ex.: MANGOHUD=1",
        "Save launch" => "Salvar execução",
        "Revert" => "Reverter",
        "launch options saved" => "opções de execução salvas",
        "reverted to the previous version" => "revertido para a versão anterior",
        "AppImages folder set to {}" => "pasta de AppImages alterada para {}",
        "Integrate this AppImage?" => "Integrar este AppImage?",
        "Integrate" => "Integrar",
        "Lever is now the handler for .AppImage files" => {
            "O Lever agora abre arquivos .AppImage"
        }
        "Register .AppImage handler" => "Abrir .AppImage com o Lever",
        "Register" => "Registrar",
        "Registered" => "Registrado",
        "could not register the .AppImage handler" => {
            "não foi possível registrar o handler de .AppImage"
        }
        "Change folder" => "Trocar pasta",
        "Default" => "Padrão",
        "AppImages folder reset to the default" => {
            "pasta de AppImages restaurada para o padrão"
        }
        "Open .AppImage with Lever" => "Abrir .AppImage com o Lever",
        "Double-clicking an AppImage opens Lever to integrate it" => {
            "Dois cliques em um AppImage abrem o Lever para integrar"
        }
        "Remove" => "Remover",
        "Remove {}?" => "Remover {}?",
        "The launcher entry (.desktop), the icon, Lever's record and the AppImage are removed." => {
            "O atalho (.desktop), o ícone, o registro do Lever e o AppImage são removidos."
        }
        "The .old backup is deleted too." => "O backup .old também é apagado.",
        "Also delete all app data" => "Apagar também todos os dados do app",
        "No app data found." => "Nenhum dado do app encontrado.",
        "Confirm" => "Confirmar",
        "Cancel" => "Cancelar",
        "Update" => "Atualizar",
        "Update to {}" => "Atualizar para {}",
        "updating…" => "atualizando…",
        "Loading…" => "Carregando…",
        "No AppImage integrated" => "Nenhum AppImage integrado",
        "Add an .AppImage file or drag it into this window." => {
            "Adicione um arquivo .AppImage ou arraste-o para esta janela."
        }
        "Add AppImage" => "Adicionar AppImage",
        "Nothing found" => "Nada encontrado",
        "Adjust the search filter." => "Ajuste o filtro de busca.",
        "Esc closes settings · drag an .AppImage to integrate" => {
            "Esc fecha os ajustes · arraste um .AppImage para integrar"
        }
        "Drag an .AppImage here to integrate." => "Arraste um .AppImage aqui para integrar.",
        "Integration behavior and update checks" => {
            "Comportamento da integração e das atualizações"
        }
        "INTEGRATION" => "INTEGRAÇÃO",
        "AppImages folder" => "Pasta dos AppImages",
        "Where files are kept after integrating" => "Onde os arquivos são guardados após integrar",
        "Move on integrate" => "Mover ao integrar",
        "Moves the file to the default folder" => "Move o arquivo para a pasta padrão",
        "Manage outside the folder" => "Gerenciar fora da pasta",
        "Allow integrating AppImages from any directory" => {
            "Permite integrar AppImages de qualquer diretório"
        }
        "UPDATES" => "ATUALIZAÇÕES",
        "Check on start" => "Verificar ao abrir",
        "Query GitHub when Lever starts" => "Consulta o GitHub quando o Lever inicia",
        "Notify updates" => "Notificar atualizações",
        "Daily notice from the system timer" => "Aviso diário pelo timer do sistema",
        "Find the GitHub repository when integrating an AppImage" => {
            "Procura o repositório no GitHub ao integrar um AppImage"
        }
        "Update source" => "Fonte de atualização",
        "GitHub repository (owner/repo)" => "Repositório no GitHub (dono/repo)",
        "e.g. localsend/localsend" => "ex.: localsend/localsend",
        "File pattern (optional, accepts *)" => "Padrão do arquivo (opcional, aceita *)",
        "e.g. App-*-x86_64.AppImage" => "ex.: App-*-x86_64.AppImage",
        "Save" => "Salvar",
        "integrating {}…" => "integrando {}…",
        "{} integrated" => "{} integrado",
        "{} removed" => "{} removido",
        "updating {}…" => "atualizando {}…",
        "updating {}… {}%" => "atualizando {}… {}%",
        "{} updated to {}" => "{} atualizado para {}",
        "{} is already up to date" => "{} já está atualizado",
        "checking and updating…" => "verificando e atualizando…",
        "updating {}/{}: {}" => "atualizando {}/{}: {}",
        "updated: {}" => "atualizado: {}",
        "nothing updated ({} checked)" => "nada foi atualizado ({} verificados)",
        "checked: nothing to update" => "verificado: nada para atualizar",
        "checked: 1 update available" => "verificado: 1 atualização disponível",
        "checked: {} updates available" => "verificado: {} atualizações disponíveis",
        "Lever: {} AppImage(s) with updates" => "Lever: {} AppImage(s) com atualização",
        "check failed for {} app(s)" => "falha ao verificar {} app(s)",
        "{} failed" => "{} falharam",
        "{} updated: {}" => "{} atualizado(s): {}",
        "everything is already up to date" => "tudo já está atualizado",
        "{} app(s) updated" => "{} app(s) atualizado(s)",
        "querying updates…" => "consultando atualizações…",
        "everything is up to date" => "tudo atualizado",
        "no app has an update source — use \"Source\"" => {
            "nenhum app tem fonte de atualização — use \"Fonte\""
        }
        "{} update(s) available" => "{} atualização(ões) disponível(is)",
        "use the owner/repository format" => "use o formato dono/repositório",
        "update source set: {}" => "fonte de update definida: {}",
        "querying repository…" => "consultando repositório…",
        "error: {}" => "erro: {}",
        "Keyboard shortcuts" => "Atalhos de teclado",
        "Navigate" => "Navegar",
        "Open selected" => "Abrir o selecionado",
        "Search" => "Buscar",
        "Quit" => "Sair",
        "Settings and back" => "Ajustes e voltar",
        "Close dialog / quit" => "Fechar diálogo / sair",
        "This help" => "Esta ajuda",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portugues_traduz_chaves_conhecidas() {
        assert_eq!(pt("Add"), Some("Adicionar"));
        assert_eq!(pt("não existe"), None);
    }

}
