use super::*;
use iced::widget::{
    Space, button, checkbox, column, container, image, mouse_area, row, rule, scrollable,
    text_input,
};

impl App {
    pub fn view(&self) -> Element<'_, Msg> {
        let mut layout = column![self.view_body()];
        if let Some(t) = &self.toast {
            layout = layout.push(self.toast_bar(t));
        }
        if let Some(e) = &self.error {
            layout = layout.push(self.error_bar(e));
        }
        layout.into()
    }

    /// Barra de aviso comum a todas as telas (lista, ajustes, confirmações).
    /// Antes ela só existia no rodapé da lista, então "ajustes salvos" e
    /// "fonte detectada" nunca apareciam.
    fn toast_bar<'a>(&self, text: &'a str) -> Element<'a, Msg> {
        let p = ui::pal();
        container(tx(text).size(ui::px(13.0)).color(p.text))
            .padding([9, 14])
            .width(Length::Fill)
            .style(ui::toast)
            .into()
    }

    fn view_body(&self) -> Element<'_, Msg> {
        if self.pending.is_some() {
            return self.view_pending();
        }
        if self.confirm.is_some() {
            return self.view_confirm_remove();
        }
        if self.help {
            return self.view_help();
        }
        if self.source_edit.is_some() {
            return self.view_source();
        }
        match self.mode {
            Mode::Settings => self.view_settings(),
            Mode::List => self.view_list(),
        }
    }

    fn error_bar<'a>(&self, e: &'a str) -> Element<'a, Msg> {
        let p = ui::pal();
        container(
            row![
                tx(e).size(ui::px(12.0)).color(p.danger).width(Length::Fill),
                button(tx(i18n::t("Copy")).size(ui::px(12.0)))
                    .on_press(Msg::CopyError)
                    .padding([5, 10])
                    .style(ui::ghost),
                button(tx(i18n::t("Close")).size(ui::px(12.0)))
                    .on_press(Msg::DismissError)
                    .padding([4, 10])
                    .style(ui::ghost),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([8, 16])
        .width(Length::Fill)
        .style(ui::toast)
        .into()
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
        let version = self
            .items
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.version.clone())
            .unwrap_or_default();
        let version_label = if version.is_empty() || version == "0" {
            name.clone()
        } else {
            format!("{name} · {version}")
        };

        let header = row![
            button(tx("←").size(ui::px(16.0)))
                .on_press(Msg::SourceCancel)
                .padding([6, 12])
                .style(ui::ghost),
            column![
                tx(i18n::t("App options"))
                    .size(ui::px(20.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(version_label).size(ui::px(12.0)).color(p.text_dim),
            ]
            .spacing(1),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let repo_hint = i18n::t("e.g. localsend/localsend");
        let pattern_hint = i18n::t("e.g. App-*-x86_64.AppImage");
        let body = container(
            column![
                tx(i18n::t("UPDATE"))
                    .size(ui::px(12.0))
                    .font(SEMIBOLD)
                    .color(p.text_dim),
                tx(i18n::t("GitHub repository (owner/repo)"))
                    .size(ui::px(13.0))
                    .color(p.text_dim),
                text_input(repo_hint.as_str(), &self.source_repo)
                    .font(BODY)
                    .on_input(Msg::SourceRepo)
                    .padding([8, 12])
                    .size(ui::px(13.0))
                    .style(ui::input),
                row![
                    button(tx(i18n::t("Detect source automatically")).size(ui::px(12.0)))
                        .on_press(Msg::DetectSource(id.clone()))
                        .padding([6, 10])
                        .style(ui::ghost),
                ],
                Space::new().height(4),
                tx(i18n::t("File pattern (optional, accepts *)"))
                    .size(ui::px(13.0))
                    .color(p.text_dim),
                text_input(pattern_hint.as_str(), &self.source_pattern)
                    .font(BODY)
                    .on_input(Msg::SourcePattern)
                    .padding([8, 12])
                    .size(ui::px(13.0))
                    .style(ui::input),
            ]
            .spacing(8),
        )
        .padding(16)
        .style(ui::card);

        let args_hint = i18n::t("e.g. --no-sandbox --enable-features=WaylandWindowDecorations");
        let env_hint = i18n::t("e.g. MANGOHUD=1");
        let sig = self.opt_sig.clone();
        let sig_label = match sig.as_deref() {
            Some("sha256-ok") => i18n::t("Hash matches (integrity)"),
            Some("pgp-ok") => i18n::t("PGP signature verified"),
            Some("minisign-ok") => i18n::t("Minisign signature verified"),
            Some("mismatch") => i18n::t("Hash or signature mismatch"),
            Some("unverified") => i18n::t("Signature present, not verified"),
            _ => i18n::t("No embedded signature"),
        };
        let sig_color = if sig.as_deref() == Some("mismatch") {
            p.danger
        } else {
            p.text_dim
        };
        let prev = self.opt_prev.clone();
        let mut launch_row = row![
            button(tx(i18n::t("Save")).size(ui::px(13.0)))
                .on_press(Msg::SaveOptions)
                .padding([9, 16])
                .style(ui::primary),
            button(tx(i18n::t("Cancel")).size(ui::px(13.0)))
                .on_press(Msg::SourceCancel)
                .padding([9, 14])
                .style(ui::ghost),
        ]
        .spacing(8);
        if prev.is_some() {
            launch_row = launch_row.push(
                button(tx(i18n::t("Revert")).size(ui::px(13.0)))
                    .on_press_maybe(self.busy.is_none().then(|| Msg::Revert(id.clone())))
                    .padding([9, 14])
                    .style(ui::danger),
            );
        }

        let launch = container(
            column![
                tx(i18n::t("EXECUTION"))
                    .size(ui::px(12.0))
                    .font(SEMIBOLD)
                    .color(p.text_dim),
                tx(i18n::tf("Signature: {}", &[&sig_label]))
                    .size(ui::px(12.0))
                    .color(sig_color),
                Space::new().height(4),
                tx(i18n::t("Launch arguments"))
                    .size(ui::px(13.0))
                    .color(p.text_dim),
                text_input(args_hint.as_str(), &self.opt_args)
                    .font(BODY)
                    .on_input(Msg::OptArgs)
                    .padding([8, 12])
                    .size(ui::px(13.0))
                    .style(ui::input),
                Space::new().height(4),
                tx(i18n::t("Environment (KEY=VALUE, space-separated)"))
                    .size(ui::px(13.0))
                    .color(p.text_dim),
                text_input(env_hint.as_str(), &self.opt_env)
                    .font(BODY)
                    .on_input(Msg::OptEnv)
                    .padding([8, 12])
                    .size(ui::px(13.0))
                    .style(ui::input),
                Space::new().height(6),
                launch_row,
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
                scrollable(
                    column![
                        container(body).padding([0, 0]),
                        container(launch).padding([0, 0]),
                    ]
                    .spacing(14)
                    .padding([16, 20])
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

    fn header(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let n = self.items.len();
        let upd = self
            .items
            .iter()
            .filter(|i| i.new_version.is_some())
            .count();
        let subtitle = match (n, upd) {
            (1, 0) => i18n::t("1 AppImage integrated"),
            (1, 1) => i18n::t("1 AppImage · 1 update available"),
            (1, u) => i18n::tf("1 AppImage · {} updates available", &[&u.to_string()]),
            (c, 0) => i18n::tf("{} AppImages integrated", &[&c.to_string()]),
            (c, 1) => i18n::tf("{} AppImages · 1 update available", &[&c.to_string()]),
            (c, u) => i18n::tf(
                "{} AppImages · {} updates available",
                &[&c.to_string(), &u.to_string()],
            ),
        };

        let subtitle = match last_check_label() {
            Some(ago) => format!("{subtitle} · {ago}"),
            None => subtitle,
        };

        let logo: Element<'_, Msg> = self.logo(30.0);

        let title = column![
            tx("Lever").size(ui::px(20.0)).font(SEMIBOLD).color(p.text),
            tx(subtitle).size(ui::px(12.0)).color(p.text_dim),
        ]
        .spacing(1);

        let search_hint = i18n::t("Search app…");
        let top = row![
            logo,
            title,
            Space::new().width(Length::Fill),
            button(tx(i18n::t("Settings")).size(ui::px(13.0)))
                .on_press(Msg::ShowSettings)
                .padding([8, 12])
                .style(ui::ghost),
        ]
        .spacing(14)
        .align_y(Alignment::Center);

        // segunda linha: a barra de ações não disputa espaço com o título
        // Um botão só: verifica enquanto não se sabe de nada, atualiza quando a
        // verificação achou o que atualizar. Os atalhos Ctrl+R/Ctrl+U seguem.
        let pending = updates_pending(&self.items);
        let mut actions = row![
            text_input(search_hint.as_str(), &self.filter)
                .font(BODY)
                .on_input(Msg::Filter)
                .padding([8, 12])
                .size(ui::px(13.0))
                .width(Length::Fill)
                .style(ui::input),
            button(tx(i18n::t("Add")).size(ui::px(13.0)))
                .on_press(Msg::AddFile)
                .padding([8, 14])
                .style(ui::primary),
        ]
        .spacing(8);
        if self.busy.is_some() {
            actions = actions.push(
                button(tx(i18n::t("Cancel")).size(ui::px(13.0)))
                    .on_press(Msg::CancelWork)
                    .padding([8, 12])
                    .style(ui::danger),
            );
        } else if pending > 0 {
            actions = actions.push(
                button(tx(i18n::tf("Update all ({})", &[&pending.to_string()])).size(ui::px(13.0)))
                    .on_press(Msg::UpdateAll)
                    .padding([8, 12])
                    .style(ui::primary),
            );
        } else {
            actions = actions.push(
                button(tx(i18n::t("Check")).size(ui::px(13.0)))
                    .on_press_maybe((!self.items.is_empty()).then_some(Msg::CheckAll))
                    .padding([8, 12])
                    .style(ui::ghost),
            );
        }
        let actions = actions.spacing(8).align_y(Alignment::Center);

        container(column![top, actions].spacing(10))
            .padding([14, 20])
            .style(ui::header)
            .into()
    }

    fn row_actions(&self, item: &Item, busy: bool) -> Element<'_, Msg> {
        let mut actions = row![].spacing(4).align_y(Alignment::Center);

        if item.new_version.is_some() && !busy {
            actions = actions.push(
                button(tx(i18n::t("Update")).size(ui::px(12.0)))
                    .on_press(Msg::Update(item.id.clone()))
                    .padding([6, 10])
                    .style(ui::primary),
            );
        }

        actions = actions.push(
            button(tx(i18n::t("Open")).size(ui::px(12.0)))
                .on_press(Msg::Launch(format!("{}/{}", item.folder, item.file)))
                .padding([6, 10])
                .style(ui::ghost),
        );

        if self.expanded.as_deref() == Some(item.id.as_str()) {
            actions = actions
                .push(
                    button(tx(i18n::t("Folder")).size(ui::px(12.0)))
                        .on_press(Msg::OpenFolder(item.folder.clone()))
                        .padding([6, 10])
                        .style(ui::ghost),
                )
                .push(
                    button(tx(i18n::t("Options")).size(ui::px(12.0)))
                        .on_press(Msg::SourceEdit(item.id.clone()))
                        .padding([6, 10])
                        .style(ui::ghost),
                )
                .push(
                    button(
                        tx(i18n::t(if item.pinned { "Unpin" } else { "Pin" })).size(ui::px(12.0)),
                    )
                    .on_press_maybe((!busy).then(|| Msg::TogglePin(item.id.clone())))
                    .padding([6, 10])
                    .style(ui::ghost),
                );
            actions = actions.push(
                button(tx(i18n::t("Remove")).size(ui::px(12.0)))
                    .on_press_maybe((!busy).then(|| Msg::Remove(item.id.clone())))
                    .padding([6, 10])
                    .style(ui::danger),
            );
        } else {
            actions = actions.push(
                button(tx(i18n::t("More")).size(ui::px(12.0)))
                    .on_press(Msg::ToggleRow(item.id.clone()))
                    .padding([4, 10])
                    .style(ui::ghost),
            );
        }

        actions.into()
    }

    fn logo(&self, size: f32) -> Element<'_, Msg> {
        // cache do handle para não decodificar o PNG a cada repintura
        static LOGO: std::sync::OnceLock<Option<Icon>> = std::sync::OnceLock::new();
        let icon = LOGO.get_or_init(|| {
            let p =
                crate::install::home().join(".local/share/icons/hicolor/256x256/apps/lever.png");
            load_icon(Some(&p.display().to_string()))
        });
        match icon {
            Some(Icon::Png(h)) => image(h.clone()).width(size).height(size).into(),
            _ => tx("◆").size(size * 0.8).color(ui::pal().accent).into(),
        }
    }

    pub(super) fn visible(&self) -> Vec<&Item> {
        let filter = self.filter.to_lowercase();
        self.items
            .iter()
            .filter(|i| {
                filter.is_empty()
                    || i.name.to_lowercase().contains(&filter)
                    || i.file.to_lowercase().contains(&filter)
            })
            .collect()
    }

    fn view_pending(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let path = self
            .pending
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let name = std::path::Path::new(&path)
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or(path.clone());
        let card = container(
            column![
                tx(i18n::t("Integrate this AppImage?"))
                    .size(ui::px(18.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(name).size(ui::px(13.0)).color(p.text_dim),
                Space::new().height(6),
                row![
                    button(tx(i18n::t("Integrate")).size(ui::px(13.0)))
                        .on_press(Msg::ConfirmOpen)
                        .padding([9, 16])
                        .style(ui::primary),
                    button(tx(i18n::t("Cancel")).size(ui::px(13.0)))
                        .on_press(Msg::CancelOpen)
                        .padding([9, 14])
                        .style(ui::ghost),
                ]
                .spacing(8),
            ]
            .spacing(6),
        )
        .padding(20)
        .style(ui::card);

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(ui::root)
            .into()
    }

    fn view_confirm_remove(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let id = self.confirm.clone().unwrap_or_default();
        let item = self.items.iter().find(|i| i.id == id);
        let name = item.map(|i| i.name.clone()).unwrap_or_else(|| id.clone());
        let file = item.map(|i| i.file.clone()).unwrap_or_default();

        let mut shown: Vec<String> = self
            .confirm_paths
            .iter()
            .take(4)
            .map(|path| short_path(path))
            .collect();
        if self.confirm_paths.len() > 4 {
            shown.push(format!("+{}", self.confirm_paths.len() - 4));
        }
        let data: Element<'_, Msg> = if self.confirm_paths.is_empty() {
            tx(i18n::t("No app data found."))
                .size(ui::px(11.0))
                .color(p.text_dim)
                .into()
        } else {
            row![
                checkbox(self.confirm_purge)
                    .size(ui::px(20.0))
                    .style(ui::check)
                    .on_toggle(Msg::TogglePurge),
                column![
                    tx(i18n::t("Also delete all app data"))
                        .size(ui::px(12.0))
                        .color(p.text),
                    tx(shown.join(" · ")).size(ui::px(11.0)).color(p.text_dim),
                ]
                .spacing(2),
            ]
            .spacing(8)
            .align_y(Alignment::Start)
            .into()
        };

        let card = container(
            column![
                tx(i18n::tf("Remove {}?", &[&name]))
                    .size(ui::px(18.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(file).size(ui::px(12.0)).color(p.text_dim),
                Space::new().height(6),
                tx(i18n::t(
                    "The launcher entry (.desktop), the icon, Lever's record and the AppImage are removed."
                ))
                .size(ui::px(12.0))
                .color(p.text_dim),
                tx(i18n::t("The .old backup is deleted too."))
                    .size(ui::px(12.0))
                    .color(p.text_dim),
                Space::new().height(8),
                data,
                Space::new().height(8),
                row![
                    button(tx(i18n::t("Remove")).size(ui::px(13.0)))
                        .on_press(Msg::ConfirmRemove(id.clone()))
                        .padding([9, 16])
                        .style(ui::danger),
                    button(tx(i18n::t("Cancel")).size(ui::px(13.0)))
                        .on_press(Msg::CancelConfirm)
                        .padding([9, 14])
                        .style(ui::ghost),
                ]
                .spacing(8),
            ]
            .spacing(6),
        )
        .padding(20)
        .style(ui::card);

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(ui::root)
            .into()
    }

    fn view_help(&self) -> Element<'_, Msg> {
        let p = ui::pal();
        let line = |key: &'static str, label: String| {
            row![
                tx(key).size(ui::px(12.0)).width(90).color(p.text_dim),
                tx(label).size(ui::px(13.0)).color(p.text),
            ]
            .spacing(14)
        };
        let card = container(
            column![
                tx(i18n::t("Keyboard shortcuts"))
                    .size(ui::px(18.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                Space::new().height(4),
                line("↑ / ↓", i18n::t("Navigate")),
                line("Enter", i18n::t("Open selected")),
                line("Ctrl+O", i18n::t("Add AppImage")),
                line("Ctrl+R", i18n::t("Check for updates")),
                line("Ctrl+M", i18n::t("Row menu")),
                line("Ctrl+E", i18n::t("Row options")),
                line("Ctrl+U", i18n::t("Update all")),
                line("F1 / Ctrl+?", i18n::t("This help")),
                line("Ctrl+Q", i18n::t("Quit")),
                line("Esc", i18n::t("Close dialog / quit")),
            ]
            .spacing(7),
        )
        .padding(20)
        .style(ui::card);

        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .style(ui::root)
            .into()
    }

    fn view_list(&self) -> Element<'_, Msg> {
        let p = ui::pal();

        let mut list = column![].spacing(6);
        let mut shown = 0usize;
        for item in &self.items {
            if !self.filter.is_empty()
                && !item
                    .name
                    .to_lowercase()
                    .contains(&self.filter.to_lowercase())
            {
                continue;
            }
            let selected = self.selected == Some(shown);
            shown += 1;
            let busy =
                self.busy.as_deref() == Some(item.id.as_str()) || self.busy.as_deref() == Some("*");

            let icon_el: Element<'_, Msg> = match &item.icon {
                Some(Icon::Png(h)) => image(h.clone()).width(30).height(30).into(),
                None => container(Space::new().width(30).height(30))
                    .style(ui::card)
                    .into(),
            };

            let version = clean_version(&item.version, &item.id);

            let version_pill = if let Some(nv) = &item.new_version {
                let target = clean_version(nv, &item.id);
                container(
                    tx(format!("{version} → {target}"))
                        .size(ui::px(11.0))
                        .color(p.accent),
                )
                .padding([2, 7])
                .style(ui::pill_accent)
            } else if self.updated.contains(&item.id) {
                container(
                    tx(format!("{version} ✓"))
                        .size(ui::px(11.0))
                        .color(p.success),
                )
                .padding([2, 7])
                .style(ui::pill_success)
            } else {
                container(tx(version).size(ui::px(11.0)).color(p.text_dim))
                    .padding([2, 7])
                    .style(ui::pill)
            };

            list = list.push(
                container(
                    row![
                        icon_el,
                        tx(&item.name)
                            .size(ui::px(14.0))
                            .font(SEMIBOLD)
                            .color(p.text),
                        version_pill,
                        Space::new().width(Length::Fill),
                        self.row_actions(item, busy),
                    ]
                    .spacing(10)
                    .align_y(Alignment::Center),
                )
                .padding([7, 10])
                .style(move |t| {
                    if selected {
                        ui::card_selected(t)
                    } else {
                        ui::card(t)
                    }
                }),
            );
        }

        let content: Element<'_, Msg> = if !self.loaded {
            container(
                column![
                    self.logo(48.0),
                    tx(i18n::t("Loading…")).size(ui::px(13.0)).color(p.text_dim),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into()
        } else if self.items.is_empty() {
            let empty = column![
                self.logo(64.0),
                tx(i18n::t("No AppImage integrated"))
                    .size(ui::px(16.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(i18n::t(
                    "Add an .AppImage file or drag it into this window."
                ))
                .size(ui::px(13.0))
                .color(p.text_dim),
                Space::new().height(6),
                button(tx(i18n::t("Add AppImage")).size(ui::px(13.0)))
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
                    tx(i18n::t("Nothing found"))
                        .size(ui::px(15.0))
                        .font(SEMIBOLD)
                        .color(p.text),
                    tx(i18n::t("Adjust the search filter."))
                        .size(ui::px(13.0))
                        .color(p.text_dim),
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

        let footer: Element<'_, Msg> = container(
            tx(if self.items.is_empty() {
                i18n::t("Drag an .AppImage here to integrate.")
            } else {
                i18n::t("Esc closes settings · drag an .AppImage to integrate")
            })
            .size(ui::px(12.0))
            .color(p.text_dim),
        )
        .into();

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
        label: String,
        desc: String,
        value: bool,
        which: Toggle,
    ) -> Element<'a, Msg> {
        let p = ui::pal();
        row![
            column![
                tx(label).size(ui::px(14.0)).color(p.text),
                tx(desc).size(ui::px(12.0)).color(p.text_dim),
            ]
            .spacing(2)
            .width(Length::Fill),
            checkbox(value)
                .size(ui::px(22.0))
                .style(ui::check)
                .on_toggle(move |v| Msg::Toggle(which, v)),
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into()
    }

    fn section<'a>(title: String, rows: Vec<Element<'a, Msg>>) -> Element<'a, Msg> {
        let p = ui::pal();
        let mut col = column![
            tx(title)
                .size(ui::px(12.0))
                .font(SEMIBOLD)
                .color(p.text_dim)
        ]
        .spacing(10);
        for r in rows {
            col = col.push(r);
        }
        container(col).padding([14, 16]).style(ui::card).into()
    }

    fn view_settings(&self) -> Element<'_, Msg> {
        let p = ui::pal();

        let header = row![
            button(tx("←").size(ui::px(16.0)))
                .on_press(Msg::ShowList)
                .padding([6, 12])
                .style(ui::ghost),
            column![
                tx(i18n::t("Settings"))
                    .size(ui::px(20.0))
                    .font(SEMIBOLD)
                    .color(p.text),
                tx(i18n::t("Integration behavior and update checks"))
                    .size(ui::px(12.0))
                    .color(p.text_dim),
            ]
            .spacing(1),
        ]
        .spacing(12)
        .align_y(Alignment::Center);

        let folder = tx(self.settings.appimages_folder.clone())
            .size(ui::px(13.0))
            .color(p.text);

        let integracao = Self::section(
            i18n::t("INTEGRATION"),
            vec![
                row![
                    column![
                        tx(i18n::t("AppImages folder"))
                            .size(ui::px(14.0))
                            .color(p.text),
                        tx(i18n::t("Where files are kept after integrating"))
                            .size(ui::px(12.0))
                            .color(p.text_dim),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    mouse_area(container(folder).padding([3, 9]).style(ui::pill))
                        .on_press(Msg::PickFolder),
                    button(tx(i18n::t("Change folder")).size(ui::px(12.0)))
                        .on_press(Msg::PickFolder)
                        .padding([6, 10])
                        .style(ui::ghost),
                    button(tx(i18n::t("Default")).size(ui::px(12.0)))
                        .on_press(Msg::FolderDefault)
                        .padding([6, 10])
                        .style(ui::ghost),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
                rule::horizontal(1).into(),
                Self::setting_row(
                    i18n::t("Move on integrate"),
                    i18n::t("Moves the file to the default folder"),
                    self.settings.move_on_integrate,
                    Toggle::Move,
                ),
                Self::setting_row(
                    i18n::t("Manage outside the folder"),
                    i18n::t("Allow integrating AppImages from any directory"),
                    self.settings.manage_outside_folder,
                    Toggle::ManageOutside,
                ),
            ],
        );

        let integracao_extra = Self::section(
            i18n::t("APPIMAGE FILES"),
            vec![
                row![
                    column![
                        tx(i18n::t("Open .AppImage with Lever"))
                            .size(ui::px(14.0))
                            .color(p.text),
                        tx(i18n::t(
                            "Double-clicking an AppImage opens Lever to integrate it"
                        ))
                        .size(ui::px(12.0))
                        .color(p.text_dim),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    button(
                        tx(i18n::t(if self.handler_registered {
                            "Registered"
                        } else {
                            "Register"
                        }))
                        .size(ui::px(12.0))
                    )
                    .on_press_maybe((!self.handler_registered).then_some(Msg::RegisterHandler),)
                    .padding([6, 10])
                    .style(ui::ghost),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            ],
        );

        let backups = Self::section(
            i18n::t("BACKUPS"),
            vec![
                row![
                    column![
                        tx(i18n::t("Keep old versions"))
                            .size(ui::px(14.0))
                            .color(p.text),
                        tx(i18n::t("Days before .old is deleted (0 = never)"))
                            .size(ui::px(12.0))
                            .color(p.text_dim),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    text_input("30", &self.old_days_input)
                        .on_input(Msg::OldDays)
                        .width(Length::Fixed(84.0))
                        .padding([6, 8])
                        .style(ui::input),
                    button(tx(i18n::t("Delete backups now")).size(ui::px(12.0)))
                        .on_press(Msg::DeleteBackups)
                        .padding([6, 10])
                        .style(ui::danger),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            ],
        );

        let atualizacoes = Self::section(
            i18n::t("UPDATES"),
            vec![
                Self::setting_row(
                    i18n::t("Check on start"),
                    i18n::t("Query GitHub when Lever starts"),
                    self.settings.check_updates_on_start,
                    Toggle::CheckOnStart,
                ),
                Self::setting_row(
                    i18n::t("Notify updates"),
                    i18n::t("Daily notice from the system timer"),
                    self.settings.notify_updates,
                    Toggle::Notify,
                ),
                Self::setting_row(
                    i18n::t("Detect source automatically"),
                    i18n::t("Find the GitHub repository when integrating an AppImage"),
                    self.settings.auto_detect_source,
                    Toggle::AutoDetect,
                ),
                Self::setting_row(
                    i18n::t("Include pre-releases"),
                    i18n::t("Also consider beta releases"),
                    self.settings.include_prereleases,
                    Toggle::Prereleases,
                ),
            ],
        );

        container(
            column![
                header,
                rule::horizontal(1),
                scrollable(
                    column![integracao, integracao_extra, backups, atualizacoes]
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
}
