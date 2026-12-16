use super::*;

pub(super) fn connect_command(settings: &Settings) -> Command {
    if settings.main_chrome {
        Command::Connect
    } else {
        Command::ConnectBrowser
    }
}

fn mode_switch(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>, compact: bool) {
    egui::Frame::new()
        .fill(tone(ui.ctx(), FIELD))
        .inner_margin(3.)
        .corner_radius(10.)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding.x = if compact { 5. } else { 11. };
            for (mode, label) in [
                (Mode::Manual, "Вручную"),
                (Mode::Automatic, "Авто"),
                (Mode::Backup, "Резерв"),
            ] {
                let active = s.config.mode == mode;
                let button = egui::Button::new(
                    RichText::new(tr(ui.ctx(), label))
                        .size(if compact { 13. } else { 14. })
                        .color(tone(ui.ctx(), if active { ACCENT } else { MUTED })),
                )
                .min_size(egui::vec2(if compact { 48. } else { 70. }, 30.))
                .fill(tone(ui.ctx(), if active { ACTIVE_NAV } else { FIELD }))
                .stroke(egui::Stroke::NONE);
                if ui
                    .add(button)
                    .on_hover_text(tr(ui.ctx(), mode.label()))
                    .clicked()
                    && !active
                {
                    s.config.mode = mode;
                    cmds.push(Command::Save);
                }
            }
        });
}

fn summary(
    ui: &mut egui::Ui,
    s: &State,
    selected: Option<&str>,
    latency: Option<f64>,
    connected: bool,
    pending: bool,
) {
    let (status, color) = if pending {
        ("Прокси Chrome не подтверждён", WARN)
    } else if connected {
        ("VPN подключён", GOOD)
    } else if s.desired {
        (s.status.as_str(), WARN)
    } else if s.status.starts_with("Отключено") || s.status == "Ядро выбрано" {
        ("VPN выключен", TEXT)
    } else {
        (s.status.as_str(), ERROR)
    };
    ui.spacing_mut().item_spacing.y = 5.;
    let large = ui.available_width() > 235.;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.;
        let (dot, _) = ui.allocate_exact_size(egui::vec2(9., 10.), egui::Sense::hover());
        let ink = tone(ui.ctx(), if color == TEXT { MUTED } else { color });
        ui.painter().circle_filled(dot.center(), 4., ink);
        ui.add(egui::Label::new(RichText::new(tr(ui.ctx(), status)).size(14.).color(ink)).wrap());
        if connected && large && !pending {
            let elapsed = model::now().saturating_sub(s.last_switch.unwrap_or_else(model::now));
            muted(
                ui,
                format!(
                    " ·  {}   ·   {:02}:{:02}:{:02}",
                    ms(latency),
                    elapsed / 3600,
                    elapsed / 60 % 60,
                    elapsed % 60
                ),
            );
        }
    });
    let name = selected.unwrap_or_else(|| {
        tr(
            ui.ctx(),
            if s.config.mode == Mode::Automatic {
                "Автоматический выбор"
            } else {
                "Выбрать сервер"
            },
        )
    });
    ui.add(
        egui::Label::new(
            RichText::new(name)
                .color(tone(ui.ctx(), TEXT))
                .size(if large { 22. } else { 18. })
                .strong(),
        )
        .truncate(),
    )
    .on_hover_text(name);
    if connected && (!large || pending) {
        let elapsed = model::now().saturating_sub(s.last_switch.unwrap_or_else(model::now));
        muted(
            ui,
            format!(
                "{}   ·   {:02}:{:02}:{:02}",
                ms(latency),
                elapsed / 3600,
                elapsed / 60 % 60,
                elapsed % 60
            ),
        );
    }
}

fn actions(ui: &mut egui::Ui, s: &State, cmds: &mut Vec<Command>, connected: bool) {
    let width = ui.available_width();
    ui.spacing_mut().item_spacing.y = 3.;
    if s.desired {
        let label = if s.current.is_some() {
            "Отключить"
        } else {
            "Отменить"
        };
        if ui.add_sized([width, 40.], action(ui, label)).clicked() {
            cmds.push(Command::Disconnect);
        }
        if connected && !s.config.settings.main_chrome {
            let label = format!(
                "{} {}",
                tr(ui.ctx(), "Открыть"),
                s.config.settings.browser.label()
            );
            if ui.link(RichText::new(label).size(13.)).clicked() {
                cmds.push(Command::Chrome);
            }
        }
    } else {
        if ui
            .add_enabled(
                s.proxy_ready && s.config.can_connect(),
                action(ui, "Подключить").min_size(egui::vec2(width, 40.)),
            )
            .clicked()
        {
            cmds.push(connect_command(&s.config.settings));
        }
        let target = if s.config.settings.main_chrome {
            tr(ui.ctx(), "Основной Chrome").to_owned()
        } else {
            format!(
                "{} · {}",
                s.config.settings.browser.label(),
                tr(ui.ctx(), "отдельно")
            )
        };
        muted(ui, target);
    }
}

fn refresh_button(
    ui: &mut egui::Ui,
    s: &State,
    cmds: &mut Vec<Command>,
    source: Option<uuid::Uuid>,
) {
    if s.config.subscriptions.is_empty() {
        return;
    }
    let label = if source.is_none() && s.config.subscriptions.len() > 1 {
        "Обновить подписки"
    } else {
        "Обновить подписку"
    };
    if s.importing {
        ui.spinner();
    } else if design::secondary(ui, label).clicked() {
        cmds.push(Command::UpdateSubscriptions(source));
    }
}

fn empty(ui: &mut egui::Ui, s: &State, cmds: &mut Vec<Command>) -> Option<Page> {
    let hidden = !s.config.servers.is_empty();
    let (message, label, page) = if s.config.selected_subscription.is_some() {
        (
            "В этой подписке нет видимых серверов.",
            "Подписки",
            Page::Subscriptions,
        )
    } else if hidden {
        (
            "Все серверы скрыты фильтром LTE.",
            "Открыть настройки",
            Page::Settings,
        )
    } else {
        (
            "Добавьте подписку или ссылку на сервер, чтобы подключиться.",
            "Добавить подписку",
            Page::Subscriptions,
        )
    };
    let mut next = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.22).min(130.));
        shield(ui, ACCENT, false, true);
        ui.label(RichText::new(tr(ui.ctx(), "VPN выключен")).size(24.));
        muted(ui, message);
        if ui
            .add_sized([ui.available_width().min(300.), 44.], action(ui, label))
            .clicked()
        {
            next = Some(page);
        }
        refresh_button(ui, s, cmds, s.config.selected_subscription);
    });
    next
}

fn extension_notice(ui: &mut egui::Ui, s: &State) -> Option<Page> {
    if s.extension_status().is_none() {
        muted(
            ui,
            "Откройте основной Chrome. Если расширение уже установлено, оно подключится само.",
        );
        if ui.link(tr(ui.ctx(), "Настроить Chrome")).clicked() {
            return Some(Page::Settings);
        }
    } else {
        muted(
            ui,
            "Проверьте режим в расширении Chrome и настройки других прокси.",
        );
    }
    None
}

pub(super) fn show(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) -> Option<Page> {
    if !s.desired && s.config.visible_servers().next().is_none() {
        return empty(ui, s, cmds);
    }
    let mut next = None;
    let compact = ui.available_width() < 550.;
    let id = s.current.or_else(|| {
        (s.config.mode != Mode::Automatic)
            .then_some(s.config.primary)
            .flatten()
    });
    let selected = s.config.visible_servers().find(|v| Some(v.id) == id);
    let source = s
        .config
        .selected_subscription
        .or_else(|| selected.and_then(|v| v.source));
    let latency = s
        .current
        .and_then(|id| s.quality.get(&id))
        .and_then(|q| q.current_ms);
    let connected = s.desired && latency.is_some() && s.status != "Проверка соединения браузера…";
    let pending = connected && s.config.settings.main_chrome && s.extension_status() != Some(true);
    let mut details = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id("connection-details"),
        false,
    );
    let name = selected.map(|v| v.label().to_owned());
    let panel = egui::Frame::new()
        .fill(tone(ui.ctx(), SURFACE))
        .stroke(egui::Stroke::new(1_f32, tone(ui.ctx(), BORDER)))
        .corner_radius(16.)
        .inner_margin(if compact { 10. } else { 14. });
    panel.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().item_spacing = if compact {
            egui::vec2(6., 6.)
        } else {
            egui::vec2(12., 10.)
        };
        ui.horizontal(|ui| {
            let right = if compact { 168. } else { 182. };
            let left = ui.available_width() - right - ui.spacing().item_spacing.x;
            ui.allocate_ui_with_layout(
                egui::vec2(left, 64.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(left);
                    ui.add_space(4.);
                    summary(ui, s, name.as_deref(), latency, connected, pending);
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(right, 64.),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.set_width(right);
                    actions(ui, s, cmds, connected);
                },
            );
        });
        if pending {
            next = extension_notice(ui, s);
        }
        ui.horizontal(|ui| {
            mode_switch(ui, s, cmds, compact);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().button_padding.x = if compact { 3. } else { 6. };
                if design::secondary(
                    ui,
                    if !details.is_open() {
                        "Подробности"
                    } else if compact {
                        "Скрыть"
                    } else {
                        "Скрыть подробности"
                    },
                )
                .clicked()
                {
                    details.toggle(ui);
                }
                refresh_button(ui, s, cmds, source);
            });
        });
    });
    details.show_body_unindented(ui, |ui| {
        if let Some(page) = technical_details(ui, s, cmds, id) {
            next = Some(page);
        }
    });
    if s.config.mode != Mode::Manual {
        let total = s.config.visible_servers().count();
        let count = s.config.visible_servers().filter(|v| v.auto).count();
        ui.horizontal_wrapped(|ui| {
            muted(
                ui,
                format!("{} {count} / {total}", tr(ui.ctx(), "Разрешено серверов")),
            );
            if count < total && ui.button(tr(ui.ctx(), "Разрешить все для авто")).clicked()
            {
                for profile in &mut s.config.servers {
                    if s.config
                        .selected_subscription
                        .is_none_or(|id| profile.source == Some(id))
                        && s.config.settings.shows(profile)
                    {
                        profile.auto = true;
                    }
                }
                cmds.push(Command::Save);
            }
        });
        if count == 0 && s.config.mode == Mode::Automatic {
            muted(
                ui,
                "Нажмите на серверы, которые можно выбирать автоматически.",
            );
        } else if s.config.mode == Mode::Backup && !s.config.can_connect() {
            muted(ui, "Отметьте основной сервер в столбце «Авто».");
        }
    }
    next
}
