//! Estado e interface da GUI (iced).

use crate::settings::Settings;
use crate::ui;
use iced::widget::{
    button, checkbox, column, container, image, row, rule, scrollable, svg, text, text_input, Space,
};
use iced::{Alignment, Element, Font, Length, Subscription, Task};
use std::path::PathBuf;
use std::time::Duration;

const SEMIBOLD: Font = Font {
    weight: iced::font::Weight::Semibold,
    ..Font::DEFAULT
};

#[derive(Debug, Clone)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub version: String,
    pub has_update: bool,
    pub new_version: Option<String>,
    pub folder: String,
    pub file: String,
    pub icon: Option<Icon>,
}

#[derive(Debug, Clone)]
pub enum Icon {
    Png(image::Handle),
    Svg(svg::Handle),
}

fn load_icon(path: Option<&str>) -> Option<Icon> {
    let p = path?;
    let path = std::path::Path::new(p);
    if !path.exists() {
        return None;
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if ext == "svg" {
        return Some(Icon::Svg(svg::Handle::from_path(path)));
    }

    // PNG: decodifica e reduz uma vez. Reamostrar o ícone original (512px)
    // a cada frame era o que travava a rolagem no renderer de CPU.
    static CACHE: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, image::Handle>>,
    > = std::sync::OnceLock::new();
    let mtime = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key = format!("{}|{mtime}", path.display());
    let cache = CACHE.get_or_init(Default::default);
    if let Some(h) = cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return Some(Icon::Png(h));
    }
    let thumb = ::image::open(path).ok()?.thumbnail(72, 72).to_rgba8();
    let (w, h) = thumb.dimensions();
    let handle = image::Handle::from_rgba(w, h, thumb.into_raw());
    if let Ok(mut c) = cache.lock() {
        c.insert(key, handle.clone());
    }
    Some(Icon::Png(handle))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    List,
    Settings,
}

pub struct App {
    pub items: Vec<Item>,
    filter: String,
    busy: Option<String>,
    toast: Option<String>,
    mode: Mode,
    confirm: Option<String>,
    source_edit: Option<String>,
    source_repo: String,
    source_pattern: String,
    pub settings: Settings,
}

impl Default for App {
    fn default() -> Self {
        Self {
            items: load_items(),
            filter: std::env::var("LEVER_START_FILTER").unwrap_or_default(),
            busy: None,
            toast: None,
            mode: if std::env::var("LEVER_START_SETTINGS").is_ok() {
                Mode::Settings
            } else {
                Mode::List
            },
            confirm: None,
            source_edit: std::env::var("LEVER_START_SOURCE").ok(),
            source_repo: String::new(),
            source_pattern: String::new(),
            settings: Settings::load(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Toggle {
    Move,
    ManageOutside,
    DeleteOnRemove,
    CheckOnStart,
    Notify,
    AutoDetect,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Reload,
    Filter(String),
    Dropped(PathBuf),
    AddFile,
    Picked(Option<PathBuf>),
    Remove(String),
    ConfirmRemove(String),
    CancelConfirm,
    Update(String),
    UpdateAll,
    CheckAll,
    Checked(Vec<(String, Option<String>)>),
    OpenFolder(String),
    Launch(String),
    SourceEdit(String),
    SourceRepo(String),
    SourcePattern(String),
    SourceSave,
    SourceCancel,
    ShowSettings,
    ShowList,
    Toggle(Toggle, bool),
    Toast(String),
    Fail(String),
    ClearToast,
    Esc,
}

/// Limpa a versão para exibição: remove prefixo `v` e `id-`.
fn clean_version(v: &str, id: &str) -> String {
    if v.is_empty() || v == "0" {
        return "—".into();
    }
    let mut s = v.trim().to_string();
    let prefix = format!("{id}-");
    if s.to_lowercase().starts_with(&prefix.to_lowercase()) {
        s = s[prefix.len()..].to_string();
    }
    s = s.trim_start_matches(['v', 'V']).to_string();
    s
}

pub fn load_items() -> Vec<Item> {
    crate::list()
        .unwrap_or_default()
        .into_iter()
        .map(|a| {
            let folder = std::path::Path::new(&a.appimage_path)
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let icon = load_icon(a.icon_path.as_deref());
            let file = std::path::Path::new(&a.appimage_path)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            // evita "Nome (1.2.3)" + versão embaixo: remove o sufixo duplicado
            let mut name = a.name.clone();
            let v = a.version.clone();
            if !v.is_empty() && v != "0" {
                let suffix_paren = format!(" ({v})");
                let suffix_dash = format!(" {v}");
                if name.ends_with(&suffix_paren) {
                    name.truncate(name.len() - suffix_paren.len());
                } else if name.ends_with(&suffix_dash) {
                    name.truncate(name.len() - suffix_dash.len());
                }
            }
            Item {
                id: a.id,
                name,
                version: a.version,
                has_update: a.update_info.is_some(),
                new_version: None,
                folder,
                file,
                icon,
            }
        })
        .collect()
}

fn toast_task() -> Task<Msg> {
    Task::perform(
        async {
            // timer em thread própria: dormir dentro da future ocupava uma
            // thread do pool do iced por 4s a cada aviso
            let (tx, rx) = iced::futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(4200));
                let _ = tx.send(());
            });
            let _ = rx.await;
            Msg::ClearToast
        },
        |m| m,
    )
}

impl App {
    /// Boot: adota integrações existentes e checa updates se configurado.
    pub fn boot() -> (App, Task<Msg>) {
        let app = App::default();
        let check = app.settings.check_updates_on_start;
        // importação e checagem rodam fora da thread da UI (pondo a janela na tela antes)
        let task = Task::perform(
            async move {
                let _ = crate::import_existing();
                if check {
                    Msg::CheckAll
                } else {
                    Msg::Reload
                }
            },
            |m| m,
        );
        (app, task)
    }

    fn say(&mut self, msg: String) -> Task<Msg> {
        self.toast = Some(msg);
        self.busy = None;
        self.items = load_items();
        self.confirm = None;
        toast_task()
    }

    pub fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Reload => {
                self.items = load_items();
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
                self.toast = Some(format!("integrando {}…", path.display()));
                Task::perform(
                    async move {
                        match crate::integrate(&path) {
                            Ok(rec) => Msg::Toast(format!("{} integrado", rec.name)),
                            Err(e) => Msg::Fail(format!("{e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::Remove(id) => {
                if self.confirm.as_deref() == Some(id.as_str()) {
                    self.update(Msg::ConfirmRemove(id))
                } else {
                    self.confirm = Some(id);
                    Task::none()
                }
            }
            Msg::CancelConfirm => {
                self.confirm = None;
                Task::none()
            }
            Msg::ConfirmRemove(id) => Task::perform(
                async move {
                    match crate::remove(&id) {
                        Ok(()) => Msg::Toast(format!("{id} removido")),
                        Err(e) => Msg::Fail(format!("{e:#}")),
                    }
                },
                |m| m,
            ),
            Msg::Update(id) => {
                self.busy = Some(id.clone());
                self.toast = Some(format!("atualizando {id}…"));
                Task::perform(
                    async move {
                        match crate::update(&id) {
                            Ok(Some(v)) => Msg::Toast(format!("{id} atualizado para {v}")),
                            Ok(None) => Msg::Toast(format!("{id} já está atualizado")),
                            Err(e) => Msg::Fail(format!("{id}: {e:#}")),
                        }
                    },
                    |m| m,
                )
            }
            Msg::UpdateAll => {
                self.busy = Some("*".into());
                self.toast = Some("verificando e atualizando…".into());
                Task::perform(
                    async move {
                        let mut ok = 0;
                        let mut errs = Vec::new();
                        for a in crate::list().unwrap_or_default() {
                            if a.update_info.is_none() {
                                continue;
                            }
                            match crate::update(&a.id) {
                                Ok(Some(_)) => ok += 1,
                                Ok(None) => {}
                                Err(e) => errs.push(format!("{}: {e:#}", a.id)),
                            }
                        }
                        if errs.is_empty() {
                            Msg::Toast(format!("{ok} app(s) atualizado(s)"))
                        } else {
                            Msg::Fail(errs.join(" · "))
                        }
                    },
                    |m| m,
                )
            }
            Msg::CheckAll => {
                self.busy = Some("*".into());
                self.toast = Some("consultando atualizações…".into());
                Task::perform(
                    async move {
                        let mut out = Vec::new();
                        for a in crate::list().unwrap_or_default() {
                            if a.update_info.is_none() {
                                continue;
                            }
                            match crate::check(&a.id) {
                                Ok((cur, latest)) if cur != latest => {
                                    out.push((a.id.clone(), Some(latest)))
                                }
                                Ok(_) => out.push((a.id.clone(), None)),
                                Err(_) => {}
                            }
                        }
                        Msg::Checked(out)
                    },
                    |m| m,
                )
            }
            Msg::Checked(list) => {
                let mut n = 0;
                for (id, ver) in &list {
                    if let Some(item) = self.items.iter_mut().find(|i| &i.id == id) {
                        item.new_version = ver.clone();
                        if ver.is_some() {
                            n += 1;
                        }
                    }
                }
                // não recarrega os itens aqui: isso apagaria os new_version marcados
                self.busy = None;
                self.toast = Some(if list.is_empty() {
                    "nenhum app tem fonte de atualização — use \"Fonte\"".into()
                } else if n == 0 {
                    "tudo atualizado".into()
                } else {
                    format!("{n} atualização(ões) disponível(is)")
                });
                toast_task()
            }
            Msg::SourceEdit(id) => {
                let current = crate::list()
                    .ok()
                    .and_then(|l| l.into_iter().find(|a| a.id == id))
                    .and_then(|a| a.update_info)
                    .unwrap_or_default();
                let (repo, pattern) = if let Some(rest) = current.strip_prefix("gh-releases-zsync|") {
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
            Msg::SourceSave => {
                let Some(id) = self.source_edit.clone() else {
                    return Task::none();
                };
                let repo = self.source_repo.trim().to_string();
                let pat = self.source_pattern.trim().to_string();
                if !repo.contains('/') {
                    return self.say("use o formato dono/repositório".into());
                }
                self.source_edit = None;
                self.busy = Some(id.clone());
                self.toast = Some("consultando repositório…".into());
                let pat = if pat.is_empty() { None } else { Some(pat) };
                Task::perform(
                    async move {
                        match crate::set_update(&id, &repo, pat.as_deref()) {
                            Ok(()) => Msg::Toast(format!("fonte de update definida: {repo}")),
                            Err(e) => Msg::Fail(format!("erro: {e:#}")),
                        }
                    },
                    |m| m,
                )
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
                Task::none()
            }
            Msg::ShowList => {
                self.mode = Mode::List;
                Task::none()
            }
            Msg::Toggle(which, value) => {
                match which {
                    Toggle::Move => self.settings.move_on_integrate = value,
                    Toggle::ManageOutside => self.settings.manage_outside_folder = value,
                    Toggle::DeleteOnRemove => self.settings.delete_file_on_remove = value,
                    Toggle::CheckOnStart => self.settings.check_updates_on_start = value,
                    Toggle::Notify => self.settings.notify_updates = value,
                    Toggle::AutoDetect => self.settings.auto_detect_source = value,
                }
                let _ = crate::save_settings(self.settings.clone());
                Task::none()
            }
            Msg::Toast(t) => self.say(t),
            Msg::Fail(e) => self.say(format!("erro: {e}")),
            Msg::ClearToast => {
                self.toast = None;
                Task::none()
            }
            Msg::Esc => {
                if self.mode == Mode::Settings {
                    self.mode = Mode::List;
                }
                self.confirm = None;
                Task::none()
            }
        }
    }

    pub fn view(&self) -> Element<'_, Msg> {
        if self.source_edit.is_some() {
            return self.view_source();
        }
        match self.mode {
            Mode::Settings => self.view_settings(),
            Mode::List => self.view_list(),
        }
    }

    fn view_source(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let id = self.source_edit.clone().unwrap_or_default();
        let name = self
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.name.clone())
            .unwrap_or_else(|| id.clone());

        let header = row![
            button(text("←").size(16))
                .on_press(Msg::SourceCancel)
                .padding([6, 12])
                .style(ui::ghost),
            column![
                text("Fonte de atualização").size(20).font(SEMIBOLD).color(p.text),
                text(name).size(12).color(p.text_dim),
            ]
            .spacing(1),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let body = container(
            column![
                text("Repositório no GitHub (dono/repo)").size(13).color(p.text_dim),
                text_input("ex.: localsend/localsend", &self.source_repo)
                    .on_input(Msg::SourceRepo)
                    .padding([8, 12])
                    .size(13)
                    .style(ui::input),
                Space::new().height(4),
                text("Padrão do arquivo (opcional, aceita *)").size(13).color(p.text_dim),
                text_input("ex.: App-*-x86_64.AppImage", &self.source_pattern)
                    .on_input(Msg::SourcePattern)
                    .padding([8, 12])
                    .size(13)
                    .style(ui::input),
                Space::new().height(6),
                row![
                    button(text("Salvar").size(13))
                        .on_press(Msg::SourceSave)
                        .padding([9, 16])
                        .style(ui::primary),
                    button(text("Cancelar").size(13))
                        .on_press(Msg::SourceCancel)
                        .padding([9, 14])
                        .style(ui::ghost),
                ]
                .spacing(8),
            ]
            .spacing(8),
        )
        .padding(16)
        .style(ui::card);

        container(
            column![
                header,
                rule::horizontal(1).style(|t| iced::widget::rule::Style {
                    color: ui::pal().border,
                    ..iced::widget::rule::default(t)
                }),
                container(body).padding([16, 20]),
            ]
            .spacing(14)
            .padding([16, 20])
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ui::root)
        .into()
    }

    fn header(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let n = self.items.len();
        let upd = self.items.iter().filter(|i| i.new_version.is_some()).count();
        let subtitle = if upd > 0 {
            format!("{n} AppImages · {upd} atualizações disponíveis")
        } else {
            format!("{n} AppImages integrados")
        };

        let logo: Element<'_, Msg> = self.logo(30.0);

        let title = column![
            text("Lever").size(20).font(SEMIBOLD).color(p.text),
            text(subtitle).size(12).color(p.text_dim),
        ]
        .spacing(1);

        let actions = row![
            text_input("Buscar app…", &self.filter)
                .on_input(Msg::Filter)
                .padding([8, 12])
                .size(13)
                .width(200)
                .style(ui::input),
            button(text("Adicionar").size(13))
                .on_press(Msg::AddFile)
                .padding([8, 14])
                .style(ui::primary),
            button(text("Atualizar tudo").size(13))
                .on_press_maybe((!self.items.is_empty()).then_some(Msg::UpdateAll))
                .padding([8, 12])
                .style(ui::ghost),
            button(text("Ajustes").size(13))
                .on_press(Msg::ShowSettings)
                .padding([8, 12])
                .style(ui::ghost),
        ]
        .spacing(8)
        .align_y(Alignment::Center);

        container(
            row![logo, title, Space::new().width(Length::Fill), actions]
                .spacing(14)
                .align_y(Alignment::Center),
        )
        .padding([14, 20])
        .style(ui::header)
        .into()
    }

    fn row_actions(&self, item: &Item, busy: bool) -> Element<'_, Msg> {
        let mut actions = row![].spacing(4).align_y(Alignment::Center);

        if let Some(nv) = &item.new_version {
            if !busy {
                actions = actions.push(
                    button(text(format!("Atualizar para {nv}")).size(12))
                        .on_press(Msg::Update(item.id.clone()))
                        .padding([6, 10])
                        .style(ui::primary),
                );
            }
        }

        actions = actions
            .push(
                button(text("Abrir").size(12))
                    .on_press(Msg::Launch(format!("{}/{}", item.folder, item.file)))
                    .padding([6, 10])
                    .style(ui::ghost),
            )
            .push(
                button(text("Pasta").size(12))
                    .on_press(Msg::OpenFolder(item.folder.clone()))
                    .padding([6, 10])
                    .style(ui::ghost),
            )
            .push(
                button(text("Fonte").size(12))
                    .on_press(Msg::SourceEdit(item.id.clone()))
                    .padding([6, 10])
                    .style(ui::ghost),
            );

        if self.confirm.as_deref() == Some(item.id.as_str()) {
            actions = actions
                .push(
                    button(text("Confirmar").size(12))
                        .on_press(Msg::ConfirmRemove(item.id.clone()))
                        .padding([6, 10])
                        .style(ui::danger),
                )
                .push(
                    button(text("Cancelar").size(12))
                        .on_press(Msg::CancelConfirm)
                        .padding([6, 10])
                        .style(ui::ghost),
                );
        } else {
            actions = actions.push(
                button(text("Remover").size(12))
                    .on_press_maybe((!busy).then(|| Msg::Remove(item.id.clone())))
                    .padding([6, 10])
                    .style(ui::danger),
            );
        }

        actions.into()
    }

    fn logo(&self, size: f32) -> Element<'_, Msg> {
        // cache do handle: recriar o handle a cada frame obrigava o resvg a
        // reparsear o SVG em toda repintura
        static LOGO: std::sync::OnceLock<Option<Icon>> = std::sync::OnceLock::new();
        let icon = LOGO.get_or_init(|| {
            let p = crate::install::home()
                .join(".local/share/icons/hicolor/scalable/apps/lever.svg");
            load_icon(Some(&p.display().to_string()))
        });
        match icon {
            Some(Icon::Svg(h)) => svg(h.clone()).width(size).height(size).into(),
            _ => text("◆").size(size * 0.8).color(ui::pal().accent).into(),
        }
    }

    fn view_list(&self) -> Element<'_, Msg> {
        let p = ui::pal();

        let mut list = column![].spacing(6);
        let mut shown = 0usize;
        for item in &self.items {
            if !self.filter.is_empty()
                && !item.name.to_lowercase().contains(&self.filter.to_lowercase())
            {
                continue;
            }
            shown += 1;
            let busy = self.busy.as_deref() == Some(item.id.as_str())
                || self.busy.as_deref() == Some("*");

            let icon_el: Element<'_, Msg> = match &item.icon {
                Some(Icon::Png(h)) => image(h.clone()).width(30).height(30).into(),
                Some(Icon::Svg(h)) => svg(h.clone()).width(30).height(30).into(),
                None => container(Space::new().width(30).height(30))
                    .style(ui::card)
                    .into(),
            };

            let version = clean_version(&item.version, &item.id);

            let version_pill = container(text(version).size(11).color(p.text_dim))
                .padding([2, 7])
                .style(ui::pill);

            list = list.push(
                container(
                    row![
                        icon_el,
                        text(&item.name).size(14).font(SEMIBOLD).color(p.text),
                        version_pill,
                        Space::new().width(Length::Fill),
                        self.row_actions(item, busy),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([7, 10])
                .style(ui::card),
            );
        }

        let content: Element<'_, Msg> = if self.items.is_empty() {
            let empty = column![
                self.logo(64.0),
                text("Nenhum AppImage integrado").size(16).font(SEMIBOLD).color(p.text),
                text("Adicione um arquivo .AppImage ou arraste-o para esta janela.")
                    .size(13)
                    .color(p.text_dim),
                Space::new().height(6),
                button(text("Adicionar AppImage").size(13))
                    .on_press(Msg::AddFile)
                    .padding([9, 16])
                    .style(ui::primary),
            ]
            .spacing(8)
            .align_x(Alignment::Center);
            container(empty)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
        } else if shown == 0 {
            container(
                column![
                    text("Nada encontrado").size(15).font(SEMIBOLD).color(p.text),
                    text("Ajuste o filtro de busca.").size(13).color(p.text_dim),
                ]
                .spacing(4)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else {
            scrollable(container(list).padding([10, 20]).width(Length::Fill))
                .height(Length::Fill)
                .style(ui::scroll)
                .into()
        };

        let footer: Element<'_, Msg> = match &self.toast {
            Some(t) => container(text(t).size(13).color(p.text))
                .padding([9, 14])
                .style(ui::toast)
                .into(),
            None => container(
                text(if self.items.is_empty() {
                    "Arraste um .AppImage aqui para integrar."
                } else {
                    "Esc fecha os ajustes · arraste um .AppImage para integrar"
                })
                .size(12)
                .color(p.text_dim),
            )
            .into(),
        };

        container(
            column![
                self.header(),
                rule::horizontal(1).style(|t| iced::widget::rule::Style {
                    color: ui::pal().border,
                    ..iced::widget::rule::default(t)
                }),
                content,
                container(footer).padding([10, 20]).width(Length::Fill),
            ]
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ui::root)
        .into()
    }

    fn setting_row<'a>(
        label: &'a str,
        desc: &'a str,
        value: bool,
        which: Toggle,
    ) -> Element<'a, Msg> {
        let p = ui::pal();
        row![
            column![
                text(label).size(14).color(p.text),
                text(desc).size(12).color(p.text_dim),
            ]
            .spacing(2)
            .width(Length::Fill),
            checkbox(value)
                .size(22)
                .style(ui::check)
                .on_toggle(move |v| Msg::Toggle(which, v)),
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
    }

    fn section<'a>(title: &'a str, rows: Vec<Element<'a, Msg>>) -> Element<'a, Msg> {
        let p = ui::pal();
        let mut col = column![text(title).size(12).font(SEMIBOLD).color(p.text_dim)].spacing(10);
        for r in rows {
            col = col.push(r);
        }
        container(col).padding([14, 16]).style(ui::card).into()
    }

    fn view_settings(&self) -> Element<'_, Msg> {
        let p = ui::pal();

        let header = row![
            button(text("←").size(16))
                .on_press(Msg::ShowList)
                .padding([6, 12])
                .style(ui::ghost),
            column![
                text("Ajustes").size(20).font(SEMIBOLD).color(p.text),
                text("Comportamento da integração e das atualizações")
                    .size(12)
                    .color(p.text_dim),
            ]
            .spacing(1),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let folder = text(self.settings.appimages_folder.clone())
            .size(13)
            .color(p.text);

        let integracao = Self::section(
            "INTEGRAÇÃO",
            vec![
                row![
                    column![
                        text("Pasta dos AppImages").size(14).color(p.text),
                        text("Onde os arquivos são guardados após integrar")
                            .size(12)
                            .color(p.text_dim),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    container(folder).padding([3, 9]).style(ui::pill),
                ]
                .spacing(16)
                .align_y(Alignment::Center)
                .into(),
                rule::horizontal(1).into(),
                Self::setting_row(
                    "Mover ao integrar",
                    "Move o arquivo para a pasta padrão",
                    self.settings.move_on_integrate,
                    Toggle::Move,
                ),
                Self::setting_row(
                    "Gerenciar fora da pasta",
                    "Permite integrar AppImages de qualquer diretório",
                    self.settings.manage_outside_folder,
                    Toggle::ManageOutside,
                ),
                Self::setting_row(
                    "Apagar arquivo ao remover",
                    "Remove também o .AppImage do disco",
                    self.settings.delete_file_on_remove,
                    Toggle::DeleteOnRemove,
                ),
            ],
        );

        let atualizacoes = Self::section(
            "ATUALIZAÇÕES",
            vec![
                Self::setting_row(
                    "Verificar ao abrir",
                    "Consulta o GitHub quando o Lever inicia",
                    self.settings.check_updates_on_start,
                    Toggle::CheckOnStart,
                ),
                Self::setting_row(
                    "Notificar atualizações",
                    "Aviso diário pelo timer do sistema",
                    self.settings.notify_updates,
                    Toggle::Notify,
                ),
                Self::setting_row(
                    "Detectar fonte automaticamente",
                    "Procura o repositório no GitHub ao integrar um AppImage",
                    self.settings.auto_detect_source,
                    Toggle::AutoDetect,
                ),
            ],
        );

        container(
            column![
                header,
                rule::horizontal(1),
                scrollable(
                    column![integracao, atualizacoes]
                        .spacing(14)
                        .padding([6, 0])
                )
                .height(Length::Fill)
                .style(ui::scroll),
            ]
            .spacing(14)
            .padding([16, 20])
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(ui::root)
        .into()
    }

    pub fn subscription(&self) -> Subscription<Msg> {
        Subscription::batch([
            iced::event::listen_with(|event, _status, _window| match event {
                iced::Event::Window(iced::window::Event::FileDropped(path)) => {
                    Some(Msg::Dropped(path))
                }
                _ => None,
            }),
            iced::keyboard::listen().filter_map(|event| match event {
                iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
                    ..
                } => Some(Msg::Esc),
                _ => None,
            }),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_invalido_nao_entra_em_panico() {
        let mut app = App::default();
        let task = app.update(Msg::Dropped(PathBuf::from("/nao/existe.AppImage")));
        drop(task);
        assert!(app.toast.is_some());
    }

    #[test]
    fn settings_view_renderiza() {
        let app = App::default();
        let _ = app.view();
    }

    #[test]
    fn toggle_persiste() {
        let mut app = App::default();
        let before = app.settings.move_on_integrate;
        let _ = app.update(Msg::Toggle(Toggle::Move, !before));
        assert_eq!(app.settings.move_on_integrate, !before);
        let _ = app.update(Msg::Toggle(Toggle::Move, before));
    }

    #[test]
    fn lista_vazia_renderiza() {
        let mut app = App::default();
        app.items.clear();
        let _ = app.view();
    }

    #[test]
    fn fonte_invalida_avisa() {
        let mut app = App::default();
        app.source_edit = Some("x".into());
        app.source_repo = "sem-barra".into();
        let _ = app.update(Msg::SourceSave);
        assert!(app.toast.as_deref().unwrap_or("").contains("dono/"));
        assert!(app.source_edit.is_some());
    }

    #[test]
    fn remover_exige_confirmacao() {
        let mut app = App::default();
        let _ = app.update(Msg::Remove("x".into()));
        assert_eq!(app.confirm.as_deref(), Some("x"));
        let _ = app.update(Msg::CancelConfirm);
        assert!(app.confirm.is_none());
    }
}
