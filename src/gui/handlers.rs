use super::*;

impl App {
    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Reload => {
                self.items = load_items();
                self.loaded = true;
                if std::mem::take(&mut self.boot_check) {
                    return self.update(Msg::CheckAll);
                }
                Task::none()
            }
            Msg::Loaded(items) => {
                self.items = items;
                self.loaded = true;
                if std::mem::take(&mut self.boot_check)
                    && last_check_age().is_none_or(|age| age > 600)
                {
                    return self.update(Msg::CheckAll);
                }
                Task::none()
            }
            Msg::Imported(n) => {
                if n > 0 {
                    // Só acontece quando havia integrações antigas para adotar.
                    self.items = load_items();
                    self.loaded = true;
                }
                Task::none()
            }
            Msg::Filter(f) => {
                self.filter = f;
                Task::none()
            }
            Msg::AddFile => Task::perform(
                async {
                    let file = rfd::FileDialog::new()
                        .add_filter("AppImage", &["AppImage", "appimage"])
                        .pick_file();
                    Msg::Picked(file)
                },
                |m| m,
            ),
            Msg::Picked(Some(path)) => self.update(Msg::Dropped(path)),
            Msg::Picked(None) => Task::none(),
            Msg::Dropped(path) => {
                self.toast = Some(i18n::tf("integrating {}…", &[&path.display().to_string()]));
                Task::perform(
                    async move {
                        match crate::integrate(&path) {
                            Ok(rec) => Msg::Toast(i18n::tf("{} integrated", &[&rec.name])),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::Remove(id) => {
                // A confirmação é um diálogo sobre a lista; fechar a linha aqui
                // escondia o Confirmar/Cancelar e exigia clicar em Mais de novo.
                self.confirm_purge = false;
                self.confirm_paths = crate::list()
                    .ok()
                    .and_then(|apps| apps.into_iter().find(|a| a.id == id))
                    .map(|rec| crate::data::preview(&rec))
                    .unwrap_or_default();
                self.confirm = Some(id);
                Task::none()
            }
            Msg::TogglePurge(value) => {
                self.confirm_purge = value;
                Task::none()
            }
            Msg::CancelConfirm => {
                self.confirm = None;
                self.confirm_purge = false;
                self.confirm_paths.clear();
                Task::none()
            }
            Msg::ConfirmRemove(id) => {
                let purge = self.confirm_purge;
                self.confirm = None;
                self.confirm_purge = false;
                self.confirm_paths.clear();
                self.expanded = None;
                Task::perform(
                    async move {
                        match crate::remove(&id, purge) {
                            Ok(()) => Msg::Toast(i18n::tf("{} removed", &[&id])),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::Update(id) => {
                if self.items.iter().any(|i| i.id == id && i.pinned) {
                    return Task::none();
                }
                self.busy = Some(id.clone());
                self.toast = Some(i18n::tf("updating {}…", &[&id]));
                // sem isto, um cancelamento anterior deixa a flag ligada e o
                // próximo update de linha aborta no primeiro bloco.
                crate::update::reset_cancel();
                Task::perform(
                    async move {
                        match crate::update(&id) {
                            Ok(Some(v)) => Msg::Updated {
                                id: id.clone(),
                                version: v,
                            },
                            Ok(None) => Msg::Notice(i18n::tf("{} is already up to date", &[&id])),
                            Err(e) => {
                                let msg = format!("{e:#}");
                                // Cancelar não é falha: Esc/Cancelar no meio do
                                // download não deve pintar a barra de erro.
                                if msg.to_ascii_lowercase().contains("cancel") {
                                    Msg::Notice(i18n::t("cancelled"))
                                } else {
                                    Msg::Fail(format!("{id}: {msg}"))
                                }
                            }
                        }
                    },
                    |m| m,
                )
            }
            Msg::UpdateAll
                if self.busy.is_some() || self.confirm.is_some() || self.pending.is_some() =>
            {
                Task::none()
            }
            Msg::UpdateAll => {
                // "Atualizar tudo (N)" só atualiza os N que a verificação achou.
                // Sem verificação pendente (Ctrl+U), cai no tudo de antes.
                let pending: Vec<String> = self
                    .items
                    .iter()
                    .filter(|i| i.new_version.is_some() && !i.pinned)
                    .map(|i| i.id.clone())
                    .collect();
                let targeted = !pending.is_empty();
                self.busy = Some("*".into());
                self.toast = Some(i18n::t("checking and updating…"));
                crate::update::reset_cancel();
                let (mut tx, rx) = iced::futures::channel::mpsc::channel(64);
                std::thread::spawn(move || {
                    let apps: Vec<_> = crate::list()
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|a| a.update_info.is_some())
                        .filter(|a| !targeted || pending.contains(&a.id))
                        .collect();
                    let total = apps.len();
                    let mut updated = Vec::new();
                    let mut errors = Vec::new();
                    let checked = total;
                    for (i, a) in apps.into_iter().enumerate() {
                        if crate::update::cancelled() {
                            break;
                        }
                        let _ = tx.try_send(Msg::UpdateProgress {
                            id: a.id.clone(),
                            done: i,
                            total,
                            name: a.name.clone(),
                        });
                        match crate::update(&a.id) {
                            Ok(Some(v)) => {
                                updated.push((a.id, a.name, a.version, v));
                            }
                            Ok(None) => {}
                            Err(e) => errors.push(format!("{}: {e:#}", a.name)),
                        }
                    }
                    let _ = tx.try_send(Msg::UpdateSummary {
                        updated,
                        checked,
                        errors,
                        cancelled: crate::update::cancelled(),
                    });
                });
                Task::stream(rx)
            }
            Msg::UpdateProgress {
                id,
                done,
                total,
                name,
            } => {
                let label = i18n::tf(
                    "updating {}/{}: {}",
                    &[&(done + 1).to_string(), &total.to_string(), &name],
                );
                self.toast = Some(label.clone());
                self.progress_id = Some(id);
                self.progress_label = Some(label);
                Task::none()
            }
            Msg::UpdateSummary {
                updated,
                checked,
                errors,
                cancelled,
            } => {
                for (id, _, _, _) in &updated {
                    self.updated.insert(id.clone());
                }
                self.busy = None;
                self.loaded = true;
                self.progress_id = None;
                self.progress_label = None;
                let previous: Vec<(String, Option<String>)> = self
                    .items
                    .iter()
                    .map(|i| (i.id.clone(), i.new_version.clone()))
                    .collect();
                self.items = load_items();
                // o reload não pode apagar os updates que ainda estavam pendentes,
                // mas o app que acabou de ser atualizado perde o badge
                let done: Vec<&String> = updated.iter().map(|(id, ..)| id).collect();
                for (id, nv) in previous {
                    if done.contains(&&id) {
                        continue;
                    }
                    if let Some(item) = self.items.iter_mut().find(|i| i.id == id)
                        && item.new_version.is_none()
                        && nv.as_deref() != Some(item.version.as_str())
                    {
                        item.new_version = nv;
                    }
                }
                let summary = update_summary(&updated, checked, &errors, cancelled);
                // o resumo pode ter várias linhas: fica mais tempo que um aviso comum
                self.announce(summary, 7000)
            }
            Msg::CheckAll
                if self.busy.is_some() || self.confirm.is_some() || self.pending.is_some() =>
            {
                Task::none()
            }
            Msg::CheckAll => {
                self.busy = Some("*".into());
                self.toast = Some(i18n::t("querying updates…"));
                crate::update::reset_cancel();
                let (tx, rx) = iced::futures::channel::mpsc::channel(64);
                std::thread::spawn(move || {
                    let tx = std::sync::Mutex::new(tx);
                    let outcome = crate::check_all(6, |a, done, total| {
                        let _ = tx.lock().unwrap().try_send(Msg::CheckProgress {
                            done,
                            total,
                            name: a.name.clone(),
                        });
                    });
                    let list = outcome
                        .results
                        .into_iter()
                        .map(|h| (h.id, h.latest))
                        .collect();
                    let errors = outcome
                        .errors
                        .into_iter()
                        .map(|(name, error)| format!("{name}: {error}"))
                        .collect();
                    let _ =
                        tx.lock()
                            .unwrap()
                            .try_send(Msg::Checked(list, errors, outcome.cancelled));
                });
                Task::stream(rx)
            }
            Msg::CheckProgress { done, total, name } => {
                self.toast = Some(i18n::tf(
                    "checking {}/{}: {}",
                    &[&(done + 1).to_string(), &total.to_string(), &name],
                ));
                Task::none()
            }
            Msg::CancelWork => {
                crate::update::cancel();
                self.toast = Some(i18n::t("cancelling…"));
                Task::none()
            }
            Msg::Resized(size) => {
                if (size.width - self.last_size.0).abs() >= 8.0
                    || (size.height - self.last_size.1).abs() >= 8.0
                {
                    self.last_size = (size.width, size.height);
                    save_window_size(size.width, size.height);
                }
                Task::none()
            }
            Msg::Checked(list, errors, cancelled) => {
                let n = list.iter().filter(|(_, v)| v.is_some()).count();
                for (id, ver) in &list {
                    if let Some(item) = self.items.iter_mut().find(|i| &i.id == id) {
                        item.new_version = ver.clone();
                    }
                }
                // Uma verificação cancelada ou que falhou em tudo não pode
                // segurar a próxima tentativa por 10 minutos.
                if !cancelled && !(list.is_empty() && !errors.is_empty()) {
                    stamp_last_check();
                }
                // não recarrega os itens aqui: isso apagaria os new_version marcados
                self.busy = None;
                self.loaded = true;
                let mut summary = if cancelled {
                    i18n::t("check cancelled")
                } else if list.is_empty() && errors.is_empty() {
                    i18n::t("no app has an update source — use \"Source\"")
                } else if n == 0 {
                    i18n::t("checked: nothing to update")
                } else if n == 1 {
                    i18n::t("checked: 1 update available")
                } else {
                    i18n::tf("checked: {} updates available", &[&n.to_string()])
                };
                if !errors.is_empty() {
                    if list.is_empty() && !cancelled {
                        summary =
                            i18n::tf("check failed for {} app(s)", &[&errors.len().to_string()]);
                    } else {
                        summary.push_str(" · ");
                        summary.push_str(&i18n::tf("{} failed", &[&errors.len().to_string()]));
                    }
                    // o detalhe fica na barra de erro, com Copiar
                    self.error = Some(errors.join("\n"));
                }
                self.announce(summary, 4200)
            }
            Msg::SourceEdit(id) => {
                self.expanded = None;
                let rec = crate::list()
                    .ok()
                    .and_then(|l| l.into_iter().find(|a| a.id == id));
                let current = rec
                    .as_ref()
                    .and_then(|a| a.update_info.clone())
                    .unwrap_or_default();
                self.opt_args = rec.as_ref().map(|a| a.args.join(" ")).unwrap_or_default();
                self.opt_env = rec
                    .as_ref()
                    .map(|a| {
                        a.env
                            .iter()
                            .map(|(k, v)| format!("{k}={v}"))
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                let (repo, pattern) = if let Some(rest) = current.strip_prefix("gh-releases-zsync|")
                {
                    let p: Vec<&str> = rest.split('|').collect();
                    (
                        format!("{}/{}", p.first().unwrap_or(&""), p.get(1).unwrap_or(&"")),
                        p.get(3).unwrap_or(&"").to_string(),
                    )
                } else {
                    (String::new(), String::new())
                };
                self.source_repo = repo;
                self.source_pattern = pattern;
                self.opt_sig = rec.as_ref().and_then(|a| a.signature.clone());
                self.opt_prev = rec.as_ref().and_then(|a| {
                    a.previous_version
                        .clone()
                        .filter(|v| !v.is_empty())
                        .filter(|_| {
                            std::path::Path::new(&format!("{}.old", a.appimage_path)).exists()
                        })
                });
                self.source_edit = Some(id);
                Task::none()
            }
            Msg::SourceRepo(v) => {
                self.source_repo = v;
                Task::none()
            }
            Msg::SourcePattern(v) => {
                self.source_pattern = v;
                Task::none()
            }
            Msg::SourceCancel => {
                self.source_edit = None;
                Task::none()
            }
            Msg::OptArgs(v) => {
                self.opt_args = v;
                Task::none()
            }
            Msg::OptEnv(v) => {
                self.opt_env = v;
                Task::none()
            }
            Msg::SaveOptions => {
                let Some(id) = self.source_edit.clone() else {
                    return Task::none();
                };
                let repo = self.source_repo.trim().to_string();
                let pat = self.source_pattern.trim().to_string();
                if !repo.is_empty() && !repo.contains('/') {
                    return self.say(i18n::t("use the owner/repository format"));
                }
                let args = self
                    .opt_args
                    .split_whitespace()
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                // o campo é separado por espaço, não por linha
                let env = self
                    .opt_env
                    .split_whitespace()
                    .filter_map(|kv| kv.split_once('='))
                    .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                    .filter(|(k, _)| !k.is_empty())
                    .collect::<Vec<_>>();
                if let Err(e) = crate::set_launch(&id, args, env) {
                    return self.say(i18n::tf("error: {}", &[&format!("{e:#}")]));
                }
                if repo.is_empty() {
                    return self.say(i18n::t("options saved"));
                }
                self.busy = Some(id.clone());
                self.toast = Some(i18n::t("querying repository…"));
                Task::perform(
                    async move {
                        let pat = (!pat.is_empty()).then_some(pat.as_str());
                        match crate::set_update(&id, &repo, pat) {
                            Ok(()) => Msg::Toast(i18n::tf("update source set: {}", &[&repo])),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::Revert(id) => match crate::revert(&id) {
                Ok(()) => self.say(i18n::t("reverted to the previous version")),
                Err(e) => self.say(i18n::tf("error: {}", &[&format!("{e:#}")])),
            },
            Msg::PickFolder => Task::perform(
                async {
                    let dir = rfd::FileDialog::new()
                        .set_directory(crate::settings::Settings::load().folder())
                        .pick_folder();
                    Msg::FolderPicked(dir)
                },
                |m| m,
            ),
            Msg::FolderPicked(Some(path)) => {
                if let Err(e) = std::fs::create_dir_all(&path) {
                    return self.say(i18n::tf("error: {}", &[&format!("{e:#}")]));
                }
                let probe = path.join(".lever-probe");
                if let Err(e) = std::fs::write(&probe, b"ok") {
                    return self.say(i18n::tf("error: {}", &[&format!("{e:#}")]));
                }
                let _ = std::fs::remove_file(&probe);
                self.settings.appimages_folder = path.display().to_string();
                let _ = crate::save_settings(self.settings.clone());
                self.say(i18n::tf(
                    "AppImages folder set to {}",
                    &[&path.display().to_string()],
                ))
            }
            Msg::FolderPicked(None) => Task::none(),
            Msg::FolderDefault => {
                self.settings.appimages_folder = "~/AppImages".into();
                let _ = crate::save_settings(self.settings.clone());
                self.say(i18n::t("AppImages folder reset to the default"))
            }
            Msg::ConfirmOpen => {
                let Some(path) = self.pending.take() else {
                    return Task::none();
                };
                self.toast = Some(i18n::tf("integrating {}…", &[&path.display().to_string()]));
                Task::perform(
                    async move {
                        match crate::integrate(&path) {
                            Ok(rec) => Msg::Toast(i18n::tf("{} integrated", &[&rec.name])),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::OldDays(value) => {
                let digits: String = value
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .take(4)
                    .collect();
                self.old_days_input = digits.clone();
                if let Ok(days) = digits.parse::<u64>() {
                    self.settings.keep_old_days = days.min(3650);
                    let _ = crate::save_settings(self.settings.clone());
                }
                Task::none()
            }
            Msg::DeleteBackups => {
                let n = crate::remove_all_old();
                self.announce(i18n::tf("{} backup(s) deleted", &[&n.to_string()]), 4200)
            }
            Msg::TogglePin(id) => {
                let mut st = match crate::state::State::load() {
                    Ok(s) => s,
                    Err(e) => return self.notice(format!("{e:#}")),
                };
                let pinned = st.get(&id).map(|r| r.pinned).unwrap_or(false);
                if let Some(rec) = st.get_mut(&id) {
                    rec.pinned = !pinned;
                }
                if let Err(e) = st.save() {
                    return self.notice(format!("{e:#}"));
                }
                self.items = load_items();
                self.loaded = true;
                let text = i18n::t(if pinned {
                    "Version unpinned"
                } else {
                    "Version pinned"
                });
                self.announce(text, 4200)
            }
            Msg::ToggleRow(id) => {
                self.expanded = if self.expanded.as_deref() == Some(id.as_str()) {
                    None
                } else {
                    Some(id)
                };
                Task::none()
            }
            Msg::DetectSource(id) => {
                self.busy = Some(id.clone());
                self.toast = Some(i18n::t("searching for a source…"));
                Task::perform(
                    async move {
                        match crate::autodetect_one(&id) {
                            Ok(found) => Msg::DetectedSource(id, found),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::DetectedSource(id, Some(repo)) => {
                self.busy = None;
                let task = self.update(Msg::SourceEdit(id));
                let text = i18n::tf("source detected: {}", &[&repo]);
                Task::batch([task, self.announce(text, 4200)])
            }
            Msg::DetectedSource(_, None) => {
                self.busy = None;
                self.notice(i18n::t("no GitHub source found"))
            }
            Msg::RequestOpen(path) => {
                self.pending = Some(path);
                focus_window()
            }
            Msg::FocusWindow => focus_window(),
            Msg::CancelOpen => {
                self.pending = None;
                Task::none()
            }
            Msg::RegisterHandler => {
                let ok = std::process::Command::new("xdg-mime")
                    .args(["default", crate::install::HANDLER])
                    .args(crate::install::APPIMAGE_MIMES)
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok {
                    let _ = std::process::Command::new("update-desktop-database")
                        .arg(crate::install::desktop_dir())
                        .status();
                }
                // o botão só vira "Registrado" se o padrão realmente mudou
                self.handler_registered = crate::install::handler_is_default();
                if self.handler_registered {
                    self.notice(i18n::t("Lever is now the handler for .AppImage files"))
                } else {
                    self.notice(i18n::t("could not register the .AppImage handler"))
                }
            }
            Msg::HandlerState(ok) => {
                self.handler_registered = ok;
                Task::none()
            }
            Msg::OpenFolder(dir) => {
                let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
                Task::none()
            }
            Msg::Launch(path) => {
                let _ = std::process::Command::new(&path).spawn();
                Task::none()
            }
            Msg::ShowSettings => {
                self.mode = Mode::Settings;
                // xdg-mime leva ~55 ms; fora da thread da UI para o menu abrir
                // na hora e o botão corrigir o estado quando a resposta chega.
                Task::perform(
                    async { crate::install::handler_is_default() },
                    Msg::HandlerState,
                )
            }
            Msg::ShowList => {
                self.mode = Mode::List;
                Task::none()
            }
            Msg::Toggle(which, value) => {
                match which {
                    Toggle::Move => self.settings.move_on_integrate = value,
                    Toggle::ManageOutside => self.settings.manage_outside_folder = value,
                    Toggle::CheckOnStart => self.settings.check_updates_on_start = value,
                    Toggle::Notify => self.settings.notify_updates = value,
                    Toggle::AutoDetect => self.settings.auto_detect_source = value,
                    Toggle::Prereleases => self.settings.include_prereleases = value,
                }
                let _ = crate::save_settings(self.settings.clone());
                let text = i18n::t("settings saved");
                self.announce(text, 4200)
            }
            Msg::Updated { id, version } => {
                self.updated.insert(id.clone());
                self.busy = None;
                self.items = load_items();
                self.loaded = true;
                let text = i18n::tf("{} updated to {}", &[&id, &version]);
                self.announce(text, 4200)
            }
            Msg::Toast(t) => self.say(t),
            Msg::Notice(t) => self.notice(t),
            Msg::Fail(e) => {
                self.busy = None;
                // o aviso de progresso ("integrando…", "atualizando…") não pode
                // ficar na tela para sempre depois do erro
                self.toast = None;
                self.error = Some(e);
                Task::none()
            }
            Msg::DismissError => {
                self.error = None;
                Task::none()
            }
            Msg::CopyError => {
                if let Some(e) = self.error.clone() {
                    copy_to_clipboard(&e);
                    let text = i18n::t("error copied");
                    return self.announce(text, 4200);
                }
                Task::none()
            }
            Msg::ClearToast(text) => {
                if self.toast.as_deref() == Some(text.as_str()) {
                    self.toast = None;
                }
                Task::none()
            }
            Msg::Tick => {
                if self.busy.as_deref() == Some("*")
                    && let (Some(id), Some(label)) =
                        (self.progress_id.clone(), self.progress_label.clone())
                    && let Some((read, Some(total))) = crate::update::progress(&id)
                    && total > 0
                {
                    let pct = read
                        .checked_mul(100)
                        .and_then(|v| v.checked_div(total))
                        .unwrap_or(0);
                    let text = format!("{label} · {pct}%");
                    if self.toast.as_deref() != Some(&text) {
                        self.toast = Some(text);
                    }
                }
                if let Some(id) = self.busy.as_deref().filter(|b| *b != "*")
                    && let Some((read, total)) = crate::update::progress(id)
                {
                    self.toast = Some(match total {
                        Some(t) if t > 0 => {
                            i18n::tf("updating {}… {}%", &[id, &(read * 100 / t).to_string()])
                        }
                        _ => i18n::tf("updating {}…", &[id]),
                    });
                }
                Task::none()
            }
            Msg::ToggleHelp => {
                self.help = !self.help;
                Task::none()
            }
            Msg::Quit => iced::exit(),
            Msg::MoveSel(delta) => {
                let n = self.visible().len();
                if n > 0 {
                    let cur = self.selected.unwrap_or(0) as i64 + delta as i64;
                    self.selected = Some(cur.clamp(0, n as i64 - 1) as usize);
                }
                Task::none()
            }
            Msg::OpenSelected => match self.visible().get(self.selected.unwrap_or(0)) {
                Some(item) => {
                    let path = format!("{}/{}", item.folder, item.file);
                    self.update(Msg::Launch(path))
                }
                None => Task::none(),
            },
            Msg::Esc => {
                // Fecha o que está por cima, na ordem em que aparece na tela.
                if self.pending.is_some() {
                    self.pending = None;
                } else if self.confirm.is_some() {
                    self.confirm = None;
                    self.confirm_purge = false;
                    self.confirm_paths.clear();
                } else if self.source_edit.is_some() {
                    self.source_edit = None;
                } else if self.help {
                    self.help = false;
                } else if self.mode == Mode::Settings {
                    self.mode = Mode::List;
                }
                Task::none()
            }
        }
    }
}
