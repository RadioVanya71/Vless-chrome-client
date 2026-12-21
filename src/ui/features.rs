use super::*;
use crate::{
    applications::{Application, Method, Scope},
    routing::{self, Action, Match, Rule},
};

#[derive(Default)]
pub(super) struct Rules {
    domain: String,
    search: String,
    action: Action,
    matching: Match,
    transfer: String,
    feedback: Option<String>,
}

impl Rules {
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut State,
        commands: &mut Vec<Command>,
    ) {
        page_title(
            ui,
            "Сайты",
            "VPN — выбранные сайты, DIRECT — исключения, BLOCK — оба списка. Порядок сверху вниз.",
        );
        card(ui, SURFACE, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.domain)
                        .hint_text(tr(ui.ctx(), "example.com или *.example.com")),
                );
                egui::ComboBox::from_id_salt("new-match")
                    .selected_text(tr(ui.ctx(), self.matching.label()))
                    .show_ui(ui, |ui| {
                        for kind in Match::ALL {
                            ui.selectable_value(
                                &mut self.matching,
                                kind,
                                tr(ui.ctx(), kind.label()),
                            );
                        }
                    });
                action_menu(ui, "new-action", &mut self.action);
                if ui.button(tr(ui.ctx(), "Добавить")).clicked() {
                    let result = Rule::new(&self.domain, self.matching, self.action);
                    match result {
                        Ok(rule) if state.config.rules.len() < routing::MAX_RULES => {
                            state.config.rules.push(rule);
                            self.domain.clear();
                            self.feedback = None;
                            commands.push(Command::Save);
                        }
                        Ok(_) => self.feedback = Some("Список правил заполнен".into()),
                        Err(error) => self.feedback = Some(error.to_string()),
                    }
                }
            });
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text(tr(ui.ctx(), "Поиск по домену")),
            );
            if let Some(message) = &self.feedback {
                ui.label(message);
            }
        });
        let query = self.search.trim().to_lowercase();
        let mut reorder = None;
        let mut remove = None;
        let total = state.config.rules.len();
        for (index, rule) in state.config.rules.iter_mut().enumerate() {
            if !rule.domain.contains(&query) {
                continue;
            }
            ui.push_id(index, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.checkbox(&mut rule.enabled, &rule.domain).changed() {
                        commands.push(Command::Save);
                    }
                    muted(ui, rule.matching.label());
                    let previous = rule.action;
                    action_menu(ui, "action", &mut rule.action);
                    if rule.action != previous {
                        commands.push(Command::Save);
                    }
                    if ui
                        .add_enabled(index > 0, egui::Button::new("↑"))
                        .on_hover_text(tr(ui.ctx(), "Повысить приоритет"))
                        .clicked()
                    {
                        reorder = Some((index, index - 1));
                    }
                    if ui
                        .add_enabled(index + 1 < total, egui::Button::new("↓"))
                        .on_hover_text(tr(ui.ctx(), "Понизить приоритет"))
                        .clicked()
                    {
                        reorder = Some((index, index + 1));
                    }
                    if ui.button(tr(ui.ctx(), "Удалить")).clicked() {
                        remove = Some(index);
                    }
                });
            });
        }
        if let Some((from, to)) = reorder {
            state.config.rules.swap(from, to);
            commands.push(Command::Save);
        }
        if let Some(index) = remove {
            state.config.rules.remove(index);
            commands.push(Command::Save);
        }
        ui.collapsing(tr(ui.ctx(), "Импорт и экспорт"), |ui| {
            muted(ui, "Вставьте JSON или по одному домену на строку. Текстовый список создаёт правила VPN.");
            ui.add(egui::TextEdit::multiline(&mut self.transfer).desired_rows(5).desired_width(f32::INFINITY));
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr(ui.ctx(), "Заменить правила")).clicked() {
                    match routing::import(&self.transfer) {
                        Ok(rules) => {
                            state.config.rules = rules;
                            commands.push(Command::Save);
                            self.feedback = Some("Правила обновлены".into());
                        }
                        Err(error) => self.feedback = Some(error.to_string()),
                    }
                }
                if ui.button(tr(ui.ctx(), "Скопировать JSON")).clicked() {
                    if let Ok(json) = serde_json::to_string_pretty(&state.config.rules) {
                        ui.ctx().copy_text(json);
                        self.feedback = Some("Список скопирован".into());
                    }
                }
            });
        });
    }
}

fn action_menu(ui: &mut egui::Ui, id: &str, action: &mut Action) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(tr(ui.ctx(), action.label()))
        .show_ui(ui, |ui| {
            for variant in Action::ALL {
                ui.selectable_value(action, variant, tr(ui.ctx(), variant.label()));
            }
        });
}

pub(super) fn applications(ui: &mut egui::Ui, state: &mut State, commands: &mut Vec<Command>) {
    page_title(
        ui,
        "Приложения",
        "Запуск EXE с параметрами прокси, которые поддерживает приложение",
    );
    if ui.button(tr(ui.ctx(), "Добавить EXE")).clicked() && state.config.applications.len() < 100
    {
        state.config.applications.push(Application::default());
        commands.push(Command::Save);
    }
    let ports = state.active_ports.unwrap_or(state.config.settings.ports);
    let mut remove = None;
    for application in &mut state.config.applications {
        ui.push_id(application.id, |ui| {
            card(ui, SURFACE, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut application.name)
                        .hint_text(tr(ui.ctx(), "Название")),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut application.executable)
                        .hint_text(tr(ui.ctx(), "Полный путь к EXE"))
                        .desired_width(f32::INFINITY),
                );
                egui::ComboBox::from_id_salt("method")
                    .selected_text(tr(ui.ctx(), application.method.label()))
                    .show_ui(ui, |ui| {
                        for method in Method::ALL {
                            ui.selectable_value(
                                &mut application.method,
                                method,
                                tr(ui.ctx(), method.label()),
                            );
                        }
                    });
                if application.selectable_scope() {
                    egui::ComboBox::from_id_salt("scope")
                        .selected_text(tr(ui.ctx(), application.scope.label()))
                        .show_ui(ui, |ui| {
                            for scope in Scope::ALL {
                                ui.selectable_value(
                                    &mut application.scope,
                                    scope,
                                    tr(ui.ctx(), scope.label()),
                                );
                            }
                        });
                }
                if application.method == Method::Manual {
                    ui.monospace(format!(
                        "SOCKS5  127.0.0.1:{}\nHTTP    127.0.0.1:{}",
                        ports.socks, ports.http
                    ));
                } else {
                    ui.monospace(application.proxy_url(ports));
                }
                if matches!(
                    application.method,
                    Method::ArgumentHttp | Method::ArgumentSocks
                ) {
                    muted(ui, "{proxy} подставляет адрес прокси в аргумент запуска.");
                }
                ui.add(
                    egui::TextEdit::multiline(&mut application.args)
                        .hint_text(tr(ui.ctx(), "По одному аргументу на строку"))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr(ui.ctx(), "Сохранить")).clicked() {
                        commands.push(Command::Save);
                    }
                    if ui
                        .add_enabled(
                            state.proxy_ready && !application.executable.is_empty(),
                            egui::Button::new(tr(ui.ctx(), "Запустить")),
                        )
                        .clicked()
                    {
                        commands.push(Command::LaunchApp(application.id));
                    }
                    if ui.button(tr(ui.ctx(), "Удалить")).clicked() {
                        remove = Some(application.id);
                    }
                });
            });
        });
    }
    if let Some(id) = remove {
        state.config.applications.retain(|app| app.id != id);
        commands.push(Command::Save);
    }
}

fn copy_report(ui: &mut egui::Ui, s: &State, selected_only: bool) {
    let report = crate::diagnostics::report(s, selected_only);
    if let Ok(text) = serde_json::to_string_pretty(&report) {
        ui.ctx().copy_text(text);
    }
}

pub(super) fn diagnostics(ui: &mut egui::Ui, s: &State, cmds: &mut Vec<Command>) {
    page_title(
        ui,
        "Диагностика",
        "Готовность ядер, локальный прокси и результаты HTTPS-проверок",
    );
    let selected = s.current.or(s.config.primary);
    if let Some(server) = s.config.visible_servers().find(|v| Some(v.id) == selected) {
        card(ui, SURFACE, |ui| {
            ui.label(RichText::new(server.label()).strong().size(18.0));
            if ui
                .button(tr(ui.ctx(), "Скопировать отчёт по этому серверу"))
                .clicked()
            {
                copy_report(ui, s, true);
            }
        });
    }
    card(ui, SURFACE, |ui| {
        for (i, label) in [
            ("sing-box", crate::protocol::SING_BOX_VERSION),
            ("Xray", crate::protocol::XRAY_VERSION),
        ]
        .into_iter()
        .enumerate()
        {
            ui.label(format!(
                "{} {} · {}",
                label.0,
                label.1,
                if s.cores[i] {
                    "готов"
                } else {
                    "недоступен"
                }
            ));
        }
        if let Some(ports) = s.active_ports {
            ui.monospace(format!(
                "127.0.0.1  SOCKS5 {}  HTTP {}  •  VPN/DIRECT {}  •  Исключения {}",
                ports.socks, ports.http, ports.selected, ports.except
            ));
        }
        ui.label(&s.status);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !s.probing && s.config.visible_servers().next().is_some(),
                    egui::Button::new(tr(ui.ctx(), "Проверить все серверы")),
                )
                .clicked()
            {
                cmds.push(Command::CheckAll);
            }
            if ui
                .button(tr(ui.ctx(), "Скопировать безопасный отчёт"))
                .clicked()
            {
                copy_report(ui, s, false);
            }
        });
        for (i, server) in s.config.visible_servers().enumerate() {
            if let Some(reason) = s
                .quality
                .get(&server.id)
                .and_then(|q| q.last_error.as_deref())
            {
                muted(ui, format!("#{} · {reason}", i + 1));
            }
        }
    });
}
