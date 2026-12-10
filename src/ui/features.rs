use super::*;
use crate::{
    applications::{Application, Method, Scope},
    routing::{self, Action, Match, Rule},
};
use uuid::Uuid;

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
            "Правила применяются сверху вниз к HTTP-входам выбранных сайтов и исключений",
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

#[derive(Default)]
pub(super) struct Comparison {
    reference: String,
    result: Option<String>,
    server: Option<Uuid>,
}

impl Comparison {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, state: &State, choice: Option<Uuid>) {
        if self.server != choice {
            self.reference.zeroize();
            self.result = None;
            self.server = choice;
        }
        let Some(server) = state.config.servers.iter().find(|s| Some(s.id) == choice) else {
            return;
        };
        ui.collapsing(tr(ui.ctx(), "Сравнить с рабочим профилем NekoBox"), |ui| {
            muted(ui, "Вставьте VLESS-ссылку или JSON с одним исходящим профилем sing-box. Результат покажет имена полей с различиями.");
            let edit = ui.add(egui::TextEdit::multiline(&mut self.reference).password(true).desired_width(f32::INFINITY).desired_rows(2));
            if ui.button(tr(ui.ctx(), "Сравнить и очистить ввод")).clicked() {
                self.result = Some(match crate::subscription::compare(server, &self.reference) {
                    Ok(fields) if fields.is_empty() => "Параметры профиля совпадают".into(),
                    Ok(fields) => fields.join(" · "),
                    Err(error) => error.to_string(),
                });
                self.reference.zeroize();
                if let Some(mut history) = egui::TextEdit::load_state(ui.ctx(), edit.id) {
                    history.clear_undoer();
                    history.store(ui.ctx(), edit.id);
                }
            }
            if let Some(result) = &self.result { ui.label(result); }
        });
    }
}

pub(super) fn diagnostics(ui: &mut egui::Ui, s: &State, cmds: &mut Vec<Command>) {
    page_title(
        ui,
        "Диагностика",
        "Готовность ядер, локальный прокси и результаты HTTPS-проверок",
    );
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
            if ui.add_enabled(!s.probing, egui::Button::new(tr(ui.ctx(), "Проверить все серверы"))).clicked() { cmds.push(Command::CheckAll); }
            if ui.button(tr(ui.ctx(), "Скопировать безопасный отчёт")).clicked() {
                let checks: Vec<_> = s.config.servers.iter().enumerate().filter_map(|(i, server)| {
                    let quality = s.quality.get(&server.id)?;
                    Some(serde_json::json!({
                        "profile": i + 1,
                        "transport": server.transport,
                        "security": server.security,
                        "https_ms": quality.current_ms,
                        "error_rate": quality.error_rate(),
                        "jitter_ms": quality.jitter(),
                        "diagnostic": quality.last_error.as_deref().map(crate::health::short_reason),
                    }))
                }).collect();
                let report = serde_json::json!({
                    "version": env!("CARGO_PKG_VERSION"), "platform": std::env::consts::OS,
                    "core": s.core.map(|core| core.label()),
                    "sing_box_ready": s.cores[0], "xray_ready": s.cores[1],
                    "ports": s.active_ports, "profiles": checks,
                    "unavailable_profiles": s.config.unavailable_profiles.len(),
                });
                if let Ok(text) = serde_json::to_string_pretty(&report) { ui.ctx().copy_text(text); }
            }
        });
        for (i, server) in s.config.servers.iter().enumerate() {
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
