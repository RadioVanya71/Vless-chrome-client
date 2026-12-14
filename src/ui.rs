use crate::{
    failover::{Command, Shared},
    model::{self, ImportFeedback, Language, Mode, Quality, Settings, State, Theme},
};
use eframe::egui::{self, Color32, RichText};
use tokio::sync::mpsc;
use zeroize::Zeroize;

mod features;
mod labels;

const BG: Color32 = Color32::from_rgb(14, 17, 23);
const RAIL: Color32 = Color32::from_rgb(19, 23, 31);
const SURFACE: Color32 = Color32::from_rgb(24, 30, 40);
const HERO: Color32 = Color32::from_rgb(27, 35, 50);
const FIELD: Color32 = Color32::from_rgb(16, 21, 29);
const BORDER: Color32 = Color32::from_rgb(53, 65, 84);
const TEXT: Color32 = Color32::from_rgb(234, 240, 250);
const MUTED: Color32 = Color32::from_rgb(166, 180, 202);
const ACCENT: Color32 = Color32::from_rgb(148, 177, 255);
const ACTIVE_NAV: Color32 = Color32::from_rgb(42, 56, 85);
const GOOD: Color32 = Color32::from_rgb(111, 220, 175);
const WARN: Color32 = Color32::from_rgb(255, 206, 124);
const ERROR: Color32 = Color32::from_rgb(255, 158, 168);

fn tone(ctx: &egui::Context, color: Color32) -> Color32 {
    if ctx.theme() == egui::Theme::Dark {
        return color;
    }
    match color {
        BG => Color32::from_rgb(244, 247, 252),
        RAIL => Color32::from_rgb(235, 241, 249),
        SURFACE => Color32::WHITE,
        HERO => Color32::from_rgb(225, 236, 251),
        BORDER => Color32::from_rgb(193, 205, 222),
        TEXT => Color32::from_rgb(22, 38, 63),
        MUTED => Color32::from_rgb(74, 92, 118),
        ACCENT => Color32::from_rgb(31, 80, 171),
        ACTIVE_NAV => Color32::from_rgb(204, 223, 250),
        GOOD => Color32::from_rgb(7, 100, 65),
        WARN => Color32::from_rgb(124, 69, 0),
        ERROR => Color32::from_rgb(159, 26, 52),
        color => color,
    }
}

fn tr<'a>(ctx: &egui::Context, text: &'a str) -> &'a str {
    if ctx.data(|data| data.get_temp(egui::Id::new("language"))) == Some(Language::English) {
        labels::english(text)
    } else {
        text
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Connection,
    Servers,
    Applications,
    Sites,
    Subscriptions,
    Settings,
    Journal,
}

impl Page {
    const ALL: [Self; 7] = [
        Self::Connection,
        Self::Servers,
        Self::Applications,
        Self::Sites,
        Self::Subscriptions,
        Self::Settings,
        Self::Journal,
    ];

    fn label(self, language: Language) -> &'static str {
        match (self, language) {
            (Self::Connection, Language::Russian) => "Подключение",
            (Self::Servers, Language::Russian) => "Серверы",
            (Self::Applications, Language::Russian) => "Приложения",
            (Self::Sites, Language::Russian) => "Сайты",
            (Self::Subscriptions, Language::Russian) => "Подписки",
            (Self::Settings, Language::Russian) => "Настройки",
            (Self::Journal, Language::Russian) => "Диагностика",
            (Self::Connection, Language::English) => "Connection",
            (Self::Servers, Language::English) => "Servers",
            (Self::Applications, Language::English) => "Applications",
            (Self::Sites, Language::English) => "Sites",
            (Self::Subscriptions, Language::English) => "Subscriptions",
            (Self::Settings, Language::English) => "Settings",
            (Self::Journal, Language::English) => "Diagnostics",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Latency,
    Stability,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "По названию",
            Self::Latency => "По задержке",
            Self::Stability => "По стабильности",
        }
    }
}

pub struct App {
    state: Shared,
    tx: mpsc::Sender<Command>,
    page: Page,
    input: String,
    reveal: bool,
    awaiting_import: bool,
    sort: Sort,
    details: Option<uuid::Uuid>,
    notice: Option<&'static str>,
    rules: features::Rules,
    comparison: features::Comparison,
    neko_port: u16,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, state: Shared, tx: mpsc::Sender<Command>) -> Self {
        let ctx = &cc.egui_ctx;
        ctx.set_theme(egui::Theme::Dark);
        ctx.style_mut_of(egui::Theme::Dark, |style| {
            style.spacing.item_spacing = egui::vec2(12.0, 10.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            style.spacing.interact_size.y = 28.0;
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
            let v = &mut style.visuals;
            v.panel_fill = BG;
            v.window_fill = SURFACE;
            v.faint_bg_color = RAIL;
            v.extreme_bg_color = FIELD;
            v.override_text_color = Some(TEXT);
            v.selection.bg_fill = ACTIVE_NAV;
            v.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
            v.widgets.noninteractive.fg_stroke.color = MUTED;
            v.widgets.inactive.bg_fill = FIELD;
            v.widgets.inactive.weak_bg_fill = SURFACE;
            v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
            v.widgets.hovered.bg_fill = ACTIVE_NAV;
            v.widgets.hovered.weak_bg_fill = ACTIVE_NAV;
            v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
            for widget in [
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.open,
            ] {
                widget.corner_radius = egui::CornerRadius::same(8);
            }
        });
        ctx.style_mut_of(egui::Theme::Light, |style| {
            style.spacing.item_spacing = egui::vec2(12.0, 10.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            style.spacing.interact_size.y = 28.0;
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        });
        Self {
            state,
            tx,
            page: Page::Connection,
            input: String::new(),
            reveal: false,
            awaiting_import: false,
            sort: Sort::Name,
            details: None,
            notice: None,
            rules: features::Rules::default(),
            comparison: features::Comparison::default(),
            neko_port: 2080,
        }
    }

    fn navigation(&mut self, ctx: &egui::Context, state: &State) {
        if ctx.screen_rect().width() < 820.0 {
            egui::TopBottomPanel::top("compact-navigation").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for page in Page::ALL {
                        if ui
                            .selectable_label(
                                self.page == page,
                                page.label(state.config.settings.language),
                            )
                            .clicked()
                        {
                            self.page = page;
                            self.notice = None;
                        }
                    }
                });
            });
            return;
        }
        egui::SidePanel::left("navigation")
            .exact_width(184.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(tone(ctx, RAIL))
                    .inner_margin(egui::Margin::same(16))
                    .stroke(egui::Stroke::new(1.0_f32, tone(ctx, BORDER))),
            )
            .show(ctx, |ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("VLESS")
                        .size(25.0)
                        .strong()
                        .color(tone(ui.ctx(), ACCENT)),
                );
                ui.label(
                    RichText::new("Chrome Client")
                        .size(15.0)
                        .color(tone(ui.ctx(), MUTED)),
                );
                ui.add_space(22.0);
                for page in Page::ALL {
                    let selected = self.page == page;
                    let item = egui::Button::new(
                        RichText::new(page.label(state.config.settings.language))
                            .color(tone(ctx, if selected { TEXT } else { MUTED })),
                    )
                    .fill(tone(ctx, if selected { ACTIVE_NAV } else { RAIL }))
                    .stroke(egui::Stroke::NONE);
                    if ui.add_sized([ui.available_width(), 39.0], item).clicked() {
                        self.page = page;
                        self.notice = None;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    if let Some(ports) = state.active_ports {
                        ui.label(
                            RichText::new(format!("SOCKS5  {}", ports.socks))
                                .monospace()
                                .color(tone(ui.ctx(), MUTED)),
                        );
                        ui.label(
                            RichText::new(format!("HTTP    {}", ports.http))
                                .monospace()
                                .color(tone(ui.ctx(), MUTED)),
                        );
                    }
                    let (color, label) = if state.proxy_ready {
                        (GOOD, "Прокси готов")
                    } else {
                        (MUTED, "Локальный прокси")
                    };
                    ui.horizontal(|ui| {
                        status_dot(ui, color);
                        ui.label(
                            RichText::new(tr(ui.ctx(), label))
                                .size(12.0)
                                .color(tone(ui.ctx(), MUTED)),
                        );
                    });
                });
            });
    }

    fn subscriptions(&mut self, ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
        page_title(ui, "Подписки", "Импортируйте ключ или список серверов");
        let busy = s.importing || self.awaiting_import;
        card(ui, SURFACE, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(tr(ui.ctx(), "Ключ подписки"))
                        .size(18.0)
                        .strong(),
                );
                ui.checkbox(&mut self.reveal, tr(ui.ctx(), "Показать ключ"));
            });
            muted(
                ui,
                "Поддерживаются HTTPS, vless:// и списки VLESS в Base64 или JSON.",
            );
            let edit = ui.add(
                egui::TextEdit::multiline(&mut self.input)
                    .password(!self.reveal)
                    .interactive(!busy)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr(ui.ctx(), "Вставьте ссылку или содержимое подписки")),
            );
            muted(ui, "Для подключения к одному серверу вставьте ссылку VLESS или профиль sing-box. Подписки обновляются отдельно.");
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !busy
                            && !s.desired
                            && s.proxy_ready
                            && !self.input.trim().is_empty()
                            && !self.input.trim().starts_with("https://"),
                        egui::Button::new(tr(ui.ctx(), "Импортировать и подключить")),
                    )
                    .clicked()
                {
                    match crate::subscription::one_profile(&self.input) {
                        Ok(profile) => {
                            crate::subscription::select_local_profile(&mut s.config, profile);
                            s.import_feedback = None;
                            self.input.zeroize();
                            self.reveal = false;
                            if let Some(mut history) = egui::TextEdit::load_state(ui.ctx(), edit.id)
                            {
                                history.clear_undoer();
                                history.store(ui.ctx(), edit.id);
                            }
                            self.page = Page::Connection;
                            cmds.extend([Command::Save, Command::Connect]);
                        }
                        Err(error) => {
                            s.import_feedback = Some(ImportFeedback::Failure(error.to_string()))
                        }
                    }
                }
                if ui
                    .add_enabled(
                        !busy && !self.input.trim().is_empty(),
                        action(ui, "Импортировать"),
                    )
                    .clicked()
                {
                    s.import_feedback = None;
                    self.awaiting_import = true;
                    if let Some(mut history) = egui::TextEdit::load_state(ui.ctx(), edit.id) {
                        history.clear_undoer();
                        history.store(ui.ctx(), edit.id);
                    }
                    cmds.push(Command::Import(self.input.clone()));
                }
                if busy || self.awaiting_import {
                    ui.spinner();
                    muted(ui, "Загрузка и проверка…");
                }
            });
            let input = self.input.trim();
            if (input.starts_with("vless://") || input.starts_with("nekoray://"))
                && input.lines().count() == 1
            {
                ui.collapsing(
                    "Сравнить с основным сервером",
                    |ui| {
                        let Some(primary) = s
                            .config
                            .servers
                            .iter()
                            .find(|s1| Some(s1.id) == s.config.primary)
                        else {
                            muted(ui, "Выберите основной сервер в разделе «Серверы».");
                            return;
                        };
                        ui.label(format!("Основной: {}", primary.label()));
                        match crate::subscription::parse_link(input) {
                            Ok(other) => {
                                let fields = primary.connection_differences(&other);
                                if fields.is_empty() {
                                    ui.colored_label(
                                        tone(ui.ctx(), GOOD),
                                        "Параметры подключения совпадают",
                                    );
                                } else {
                                    ui.colored_label(
                                        WARN,
                                        format!("Отличаются: {}", fields.join(", ")),
                                    );
                                }
                            }
                            Err(err) => {
                                ui.colored_label(tone(ui.ctx(), WARN), err.to_string());
                            }
                        }
                    },
                );
            }
            match &s.import_feedback {
                Some(ImportFeedback::Success { count, unavailable }) => {
                    let total = count + unavailable;
                    let text = format!("Получено профилей: {total}. Можно выбрать: {count}");
                    ui.colored_label(if *unavailable > 0 { WARN } else { GOOD }, text);
                    if ui.button(tr(ui.ctx(), "Открыть серверы")).clicked() {
                        self.page = Page::Servers;
                    }
                }
                Some(ImportFeedback::Failure(message)) => {
                    ui.colored_label(tone(ui.ctx(), ERROR), message);
                }
                None => {}
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Сохранённые подписки"))
                    .size(18.0)
                    .strong(),
            );
            if ui
                .add_enabled(
                    !busy && !s.config.subscriptions.is_empty(),
                    egui::Button::new(tr(ui.ctx(), "Обновить все")),
                )
                .clicked()
            {
                cmds.push(Command::UpdateSubscriptions(None));
            }
        });
        if s.config.subscriptions.is_empty() {
            muted(
                ui,
                "Здесь появятся подписки после успешного импорта по HTTPS.",
            );
        }
        for sub in &mut s.config.subscriptions {
            ui.push_id(sub.id, |ui| {
                card(ui, SURFACE, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(egui::TextEdit::singleline(&mut sub.name).desired_width(220.0))
                            .lost_focus()
                        {
                            cmds.push(Command::Save);
                        }
                        let updated = (sub.last_success > 0).then_some(sub.last_success);
                        muted(ui, format!("Обновлено {}", age(updated)));
                        if ui
                            .add_enabled(
                                !busy,
                                egui::Button::new(tr(ui.ctx(), "Обновить подписку")),
                            )
                            .clicked()
                        {
                            cmds.push(Command::UpdateSubscriptions(Some(sub.id)));
                        }
                    });
                });
            });
        }
        if !self.awaiting_import {
            refresh_feedback(ui, s);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let shared = self.state.clone();
        let mut s = shared.lock().unwrap();
        let repaint = if s.desired || s.importing || s.probing || s.comparing {
            300
        } else {
            1000
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(repaint));
        ctx.set_theme(match s.config.settings.theme {
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::System => egui::ThemePreference::System,
        });
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::new("language"), s.config.settings.language)
        });
        if self.awaiting_import {
            match &s.import_feedback {
                Some(ImportFeedback::Success { .. }) => {
                    self.input.zeroize();
                    self.reveal = false;
                    self.awaiting_import = false;
                    if self.page == Page::Subscriptions {
                        self.page = Page::Servers;
                    }
                }
                Some(ImportFeedback::Failure(_)) => self.awaiting_import = false,
                None => {}
            }
        }

        let mut cmds = vec![];
        self.navigation(ctx, &s);
        traffic_bar(ctx, &s.traffic, s.config.settings.language);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(tone(ctx, BG))
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                if let Some(notice) = self.notice {
                    ui.colored_label(tone(ui.ctx(), WARN), notice);
                }
                egui::ScrollArea::vertical()
                    .id_salt(self.page.label(s.config.settings.language))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Connection => {
                            if let Some(page) = connection(ui, &mut s, &mut cmds) {
                                self.page = page;
                            }
                        }
                        Page::Servers => {
                            if servers(
                                ui,
                                &mut s,
                                &mut cmds,
                                &mut self.sort,
                                &mut self.details,
                                &mut self.comparison,
                            ) {
                                self.page = Page::Subscriptions;
                            }
                            self.comparison.select(self.details);
                        }
                        Page::Applications => features::applications(ui, &mut s, &mut cmds),
                        Page::Sites => self.rules.show(ui, &mut s, &mut cmds),
                        Page::Subscriptions => self.subscriptions(ui, &mut s, &mut cmds),
                        Page::Settings => settings(ui, &mut s.config.settings, &mut cmds),
                        Page::Journal => {
                            features::diagnostics(ui, &s, &mut cmds, &mut self.neko_port);
                            journal(ui, &s);
                        }
                    });
            });
        drop(s);

        for cmd in cmds {
            let is_import = matches!(&cmd, Command::Import(_));
            if self.tx.try_send(cmd).is_err() {
                self.notice = Some("Команда не принята. Попробуйте ещё раз.");
                if is_import {
                    self.awaiting_import = false;
                }
            } else {
                self.notice = None;
            }
        }
    }
}

fn card<T>(ui: &mut egui::Ui, fill: Color32, render: impl FnOnce(&mut egui::Ui) -> T) -> T {
    egui::Frame::new()
        .fill(tone(ui.ctx(), fill))
        .inner_margin(egui::Margin::same(16))
        .corner_radius(egui::CornerRadius::same(14))
        .stroke(egui::Stroke::new(1.0_f32, tone(ui.ctx(), BORDER)))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            render(ui)
        })
        .inner
}

fn action<'a>(ui: &egui::Ui, label: &'a str) -> egui::Button<'a> {
    egui::Button::new(
        RichText::new(tr(ui.ctx(), label))
            .size(15.0)
            .strong()
            .color(tone(ui.ctx(), BG)),
    )
    .fill(tone(ui.ctx(), ACCENT))
    .min_size(egui::vec2(144.0, 40.0))
}

fn muted(ui: &mut egui::Ui, content: impl Into<String>) {
    let text = content.into();
    ui.label(
        RichText::new(tr(ui.ctx(), &text))
            .color(tone(ui.ctx(), MUTED))
            .size(13.0),
    );
}

fn page_title(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(tr(ui.ctx(), title)).size(28.0).strong());
    muted(ui, subtitle);
    ui.add_space(10.0);
}

fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), 4.0_f32, tone(ui.ctx(), color));
}

fn metric(ui: &mut egui::Ui, label: &str, value: impl Into<String>) {
    muted(ui, label);
    ui.label(RichText::new(value).size(20.0).strong());
}

fn ms(value: Option<f64>) -> String {
    value.map_or("—".into(), |v| format!("{v:.0} мс"))
}

fn traffic_bar(ctx: &egui::Context, rates: &crate::traffic::Rates, language: Language) {
    egui::TopBottomPanel::bottom("traffic")
        .frame(
            egui::Frame::new()
                .fill(tone(ctx, SURFACE))
                .inner_margin(egui::Margin::symmetric(12, 6)),
        )
        .show(ctx, |ui| {
            let layout = egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true);
            ui.with_layout(layout, |ui| {
                let down = format_rate(rates.vpn.download, language);
                let up = format_rate(rates.vpn.upload, language);
                ui.label(
                    RichText::new(format!(
                        "{}  {} {down}  {} {up}",
                        tr(ctx, "Через VPN"),
                        tr(ctx, "Приём"),
                        tr(ctx, "Отдача"),
                    ))
                    .size(12.0),
                )
                .on_hover_text(tr(ctx, "Трафик приложений через локальный прокси"));
            });
        });
}

fn format_rate(rate: f64, language: Language) -> String {
    let units = match language {
        Language::Russian => ["Б/с", "КиБ/с", "МиБ/с", "ГиБ/с"],
        Language::English => ["B/s", "KiB/s", "MiB/s", "GiB/s"],
    };
    let mut value = rate;
    for (index, unit) in units.into_iter().enumerate() {
        if value < 1024.0 || index == units.len() - 1 {
            let precision = usize::from(index > 0);
            return format!("{value:.precision$} {unit}");
        }
        value /= 1024.0;
    }
    unreachable!()
}

fn age(timestamp: Option<u64>) -> String {
    let Some(elapsed) = timestamp.map(|t| model::now().saturating_sub(t)) else {
        return "—".into();
    };
    match elapsed {
        0..=59 => format!("{elapsed} с назад"),
        60..=3599 => format!("{} мин назад", elapsed / 60),
        3600..=86399 => format!("{} ч назад", elapsed / 3600),
        _ => format!("{} дн. назад", elapsed / 86400),
    }
}

fn setup_action(s: &State) -> Option<(Page, &'static str)> {
    if s.config.servers.is_empty() {
        return Some((Page::Subscriptions, "Добавить сервер"));
    }
    let servers = &s.config.servers;
    let primary = servers.iter().find(|v| Some(v.id) == s.config.primary);
    match s.config.mode {
        Mode::Manual if primary.is_none() => Some((Page::Servers, "Выбрать сервер")),
        Mode::Automatic if !servers.iter().any(|v| v.auto) => {
            Some((Page::Servers, "Выбрать серверы для авто"))
        }
        Mode::Backup if primary.is_none_or(|v| !v.auto) => {
            Some((Page::Servers, "Выбрать основной сервер"))
        }
        _ => None,
    }
}

fn connection(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) -> Option<Page> {
    page_title(
        ui,
        "Подключение",
        "VPN откроется в отдельном окне браузера. Системный прокси Windows не изменится.",
    );
    let mut destination = None;
    let automatic = s.config.mode == Mode::Automatic;
    let selected = s
        .current
        .or(if automatic { None } else { s.config.primary })
        .and_then(|id| s.config.servers.iter().find(|server| server.id == id));
    let subscription = selected.and_then(|server| server.source).or_else(|| {
        (automatic && s.current.is_none() && s.config.subscriptions.len() == 1)
            .then(|| s.config.subscriptions[0].id)
    });
    let selected_id = selected.map(|server| server.id);
    let label = selected.map_or(
        if automatic {
            "Автоматический выбор"
        } else {
            "Сервер не выбран"
        },
        |server| server.label(),
    );
    let mut retry_doh = false;
    card(ui, HERO, |ui| {
        let confirmed = s
            .current
            .and_then(|id| s.quality.get(&id))
            .and_then(|q| q.current_ms);
        let color = if s.current.is_some() && confirmed.is_some() {
            GOOD
        } else if s.desired {
            WARN
        } else {
            MUTED
        };
        ui.horizontal_wrapped(|ui| {
            status_dot(ui, color);
            ui.label(
                RichText::new(tr(ui.ctx(), &s.status))
                    .color(tone(ui.ctx(), color))
                    .size(15.0),
            );
        });
        ui.label(RichText::new(tr(ui.ctx(), label)).size(28.0).strong());
        if s.config.servers.is_empty() {
            muted(
                ui,
                "Добавьте подписку или ссылку на сервер, чтобы подключиться.",
            );
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if s.desired {
                if ui.button(tr(ui.ctx(), "Отключить")).clicked() {
                    cmds.push(Command::Disconnect);
                }
            } else if let Some((page, label)) = setup_action(s) {
                if ui.add(action(ui, label)).clicked() {
                    destination = Some(page);
                }
            } else {
                let label = format!(
                    "{} {}",
                    tr(ui.ctx(), "Подключить и открыть"),
                    s.config.settings.browser.label()
                );
                if ui.add_enabled(s.proxy_ready, action(ui, &label)).clicked() {
                    cmds.push(Command::ConnectBrowser);
                }
            }
            if s.desired {
                let browser = egui::Button::new(s.config.settings.browser.label())
                    .min_size(egui::vec2(144.0, 40.0));
                if ui.add_enabled(confirmed.is_some(), browser).clicked() {
                    cmds.push(Command::Chrome);
                }
            }
            if let Some(id) = subscription {
                if ui
                    .add_enabled(
                        !s.importing,
                        egui::Button::new(tr(ui.ctx(), "Обновить подписку")),
                    )
                    .clicked()
                {
                    cmds.push(Command::UpdateSubscriptions(Some(id)));
                }
            }
        });
        ui.add_space(6.0);
        let quality = selected_id.and_then(|id| s.quality.get(&id));
        ui.columns(2, |columns| {
            metric(
                &mut columns[0],
                "Задержка",
                ms(quality.and_then(|q| q.current_ms)),
            );
            metric(
                &mut columns[1],
                "Подключён с",
                age(s.last_switch.filter(|_| confirmed.is_some())),
            );
        });
        if let Some(error) = selected_id
            .and_then(|id| s.quality.get(&id))
            .and_then(|q| q.last_error.as_deref())
            .filter(|_| s.current.is_some() || !s.desired)
        {
            ui.colored_label(tone(ui.ctx(), WARN), crate::health::short_reason(error));
            ui.collapsing(tr(ui.ctx(), "Что произошло"), |ui| {
                ui.label(error);
            });
            if !s.desired
                && s.config.mode == Mode::Manual
                && s.cores[0]
                && s.config.settings.core != crate::protocol::CoreChoice::SingBoxDoh
                && selected.is_some_and(|p| {
                    p.host.parse::<std::net::IpAddr>().is_err()
                        && crate::protocol::CoreKind::SingBox.supports(p).is_ok()
                })
            {
                muted(ui, "Можно сменить DNS в настройках sing-box. Сервис doh.pub будет получать имена VPN-серверов по HTTPS.");
                if ui
                    .button(tr(ui.ctx(), "Выбрать DNS doh.pub и повторить"))
                    .clicked()
                {
                    retry_doh = true;
                }
            }
            if ui
                .link(tr(ui.ctx(), "Настроить адрес HTTPS-проверки"))
                .clicked()
            {
                destination = Some(Page::Settings);
            }
        }
        ui.horizontal_wrapped(|ui| {
            muted(
                ui,
                format!(
                    "Ядро {}",
                    s.core
                        .map_or(s.config.settings.core.label(), |core| core.label())
                ),
            );
            muted(
                ui,
                format!(
                    "Внешний IP {}",
                    s.public_ip.map_or_else(|| "—".into(), |ip| ip.to_string())
                ),
            );
            if ui
                .add_enabled(
                    s.current.is_some() && !s.checking_ip,
                    egui::Button::new(tr(ui.ctx(), "Проверить IP")),
                )
                .clicked()
            {
                cmds.push(Command::CheckIp);
            }
            if s.checking_ip {
                ui.spinner();
            }
        });
    });
    if retry_doh {
        s.config.settings.core = crate::protocol::CoreChoice::SingBoxDoh;
        cmds.extend([Command::Save, Command::ConnectBrowser]);
    }
    if subscription.is_some() {
        refresh_feedback(ui, s);
    }
    card(ui, SURFACE, |ui| {
        ui.label(
            RichText::new(tr(ui.ctx(), "Режим работы"))
                .size(18.0)
                .strong(),
        );
        let old = s.config.mode;
        ui.horizontal_wrapped(|ui| {
            for mode in [Mode::Manual, Mode::Automatic, Mode::Backup] {
                ui.selectable_value(&mut s.config.mode, mode, tr(ui.ctx(), mode.label()));
            }
        });
        if old != s.config.mode {
            cmds.push(Command::Save);
        }
        if s.config.mode == Mode::Automatic && !s.config.servers.is_empty() {
            let count = s.config.servers.iter().filter(|v| v.auto).count();
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{} {count} / {}",
                    tr(ui.ctx(), "Разрешено серверов"),
                    s.config.servers.len()
                ));
                if count < s.config.servers.len()
                    && ui.button(tr(ui.ctx(), "Разрешить все для авто")).clicked()
                {
                    for server in &mut s.config.servers {
                        server.auto = true;
                    }
                    cmds.push(Command::Save);
                }
            });
        }
        muted(
            ui,
            match s.config.mode {
                Mode::Manual => "В ручном режиме клиент подключается только к выбранному серверу.",
                Mode::Automatic => {
                    "Клиент сам проверит серверы с отметкой «Авто» и выберет доступный."
                }
                Mode::Backup => {
                    "Переключение только при отказе. Отметьте основной сервер и резервные."
                }
            },
        );
    });
    if let Some(ports) = s.active_ports {
        ui.collapsing(
            tr(ui.ctx(), "Ручное подключение приложения"),
            |ui| {
                ui.monospace(format!(
                    "SOCKS5  127.0.0.1:{}\nHTTP    127.0.0.1:{}",
                    ports.socks, ports.http
                ));
                if !s.desired
                    && !s.config.settings.launch_chrome
                    && setup_action(s).is_none()
                    && ui
                        .add_enabled(
                            s.proxy_ready,
                            egui::Button::new(tr(ui.ctx(), "Подключить без браузера")),
                        )
                        .clicked()
                {
                    cmds.push(Command::Connect);
                }
            },
        );
    }
    destination
}

fn latency(quality: Option<&Quality>) -> f64 {
    quality.and_then(|q| q.ewma_ms).unwrap_or(f64::INFINITY)
}

fn score(quality: Option<&Quality>) -> f64 {
    quality.map_or(f64::INFINITY, Quality::score)
}

struct ServerColumns {
    primary: egui::Rect,
    name: egui::Rect,
    status: egui::Rect,
    auto: egui::Rect,
}

impl ServerColumns {
    fn new(row: egui::Rect) -> Self {
        let cell = |left, right| {
            egui::Rect::from_min_max(egui::pos2(left, row.top()), egui::pos2(right, row.bottom()))
        };
        let end = row.right() - 10.0;
        let status = end - if row.width() < 490.0 { 125.0 } else { 165.0 };
        Self {
            primary: cell(row.left() + 6.0, row.left() + 32.0),
            name: cell(row.left() + 38.0, status - 8.0),
            status: cell(status, end - 38.0),
            auto: cell(end - 29.0, end),
        }
    }
}

fn row_label(ui: &mut egui::Ui, rect: egui::Rect, text: RichText) -> egui::Response {
    let mut cell = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    cell.set_clip_rect(rect.intersect(ui.clip_rect()));
    cell.add(
        egui::Label::new(text)
            .truncate()
            .sense(egui::Sense::click()),
    )
}

fn refresh_feedback(ui: &mut egui::Ui, state: &State) {
    if state.importing {
        ui.horizontal(|ui| {
            ui.spinner();
            muted(ui, "Загружаем серверы из подписки…");
        });
    } else if let Some(result) = &state.refresh_feedback {
        if result.updated > 0 {
            ui.colored_label(
                tone(ui.ctx(), if result.unavailable == 0 { GOOD } else { WARN }),
                format!(
                    "{} {} · {} {} · {} {}",
                    tr(ui.ctx(), "Обновлено подписок"),
                    result.updated,
                    tr(ui.ctx(), "загружено профилей"),
                    result.profiles,
                    tr(ui.ctx(), "несовместимых"),
                    result.unavailable
                ),
            );
        }
        for error in &result.errors {
            ui.colored_label(tone(ui.ctx(), ERROR), error);
        }
    }
}

fn servers(
    ui: &mut egui::Ui,
    s: &mut State,
    cmds: &mut Vec<Command>,
    sort: &mut Sort,
    details: &mut Option<uuid::Uuid>,
    comparison: &mut features::Comparison,
) -> bool {
    ui.set_max_width(ui.available_width().min(860.0));
    let total = s.config.servers.len();
    let unavailable = s.config.unavailable_profiles.len();
    let profile_count = total + unavailable;
    let opted_in = s.config.servers.iter().filter(|server| server.auto).count();
    page_title(
        ui,
        "Серверы",
        &format!("Всего: {profile_count}   ·   В автопереключении: {opted_in}"),
    );
    let mut open_subscriptions = false;
    let refresh_label = match s.config.subscriptions.len() {
        0 => "Добавить подписку",
        1 => "Обновить подписку",
        _ => "Обновить подписки",
    };
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!s.importing, egui::Button::new(tr(ui.ctx(), refresh_label)))
            .clicked()
        {
            if s.config.subscriptions.is_empty() {
                open_subscriptions = true;
            } else {
                cmds.push(Command::UpdateSubscriptions(None));
            }
        }
        egui::ComboBox::from_id_salt("server-sort")
            .selected_text(tr(ui.ctx(), sort.label()))
            .show_ui(ui, |ui| {
                for item in [Sort::Name, Sort::Latency, Sort::Stability] {
                    ui.selectable_value(sort, item, tr(ui.ctx(), item.label()));
                }
            });
        if ui
            .add_enabled(
                total > 0 && !s.probing,
                egui::Button::new(tr(ui.ctx(), "Проверить все")),
            )
            .clicked()
        {
            cmds.push(Command::CheckAll);
        }
        if s.probing {
            ui.spinner();
            muted(ui, format!("Осталось: {}", s.pending_checks.len()));
        }
    });
    if total > 0 && s.config.mode == Mode::Manual && !s.desired {
        muted(
            ui,
            "Дважды нажмите на название сервера, чтобы подключиться и открыть браузер.",
        );
    }
    refresh_feedback(ui, s);
    if s.config.subscriptions.is_empty() {
        muted(
            ui,
            "Для обновления списка сохраните HTTPS-ссылку на подписку.",
        );
    }
    if profile_count == 0 {
        return card(ui, SURFACE, |ui| {
            muted(ui, "Список пуст.");
            ui.add(action(ui, "Добавить сервер")).clicked()
        }) || open_subscriptions;
    }
    let mut ids: Vec<usize> = (0..total).collect();
    ids.sort_by(|a, b| {
        let a = &s.config.servers[*a];
        let b = &s.config.servers[*b];
        let qa = s.quality.get(&a.id);
        let qb = s.quality.get(&b.id);
        match *sort {
            Sort::Name => a.label().cmp(b.label()),
            Sort::Latency => latency(qa).total_cmp(&latency(qb)),
            Sort::Stability => score(qa).total_cmp(&score(qb)),
        }
    });
    ui.add_space(5.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width();
    let compact = width < 490.0;
    let (header, _) = ui.allocate_exact_size(egui::vec2(width, 27.0), egui::Sense::hover());
    let columns = ServerColumns::new(header);
    ui.painter().rect_filled(header, 4.0, tone(ui.ctx(), HERO));
    for (x, label) in [
        (columns.name.left(), "Сервер"),
        (columns.status.left(), "Проверка"),
        (columns.auto.left(), "Авто"),
    ] {
        ui.painter().text(
            egui::pos2(x, header.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.0),
            tone(ui.ctx(), MUTED),
        );
    }
    let unchecked = Quality::default();
    let mut remove = None;
    for (position, index) in ids.into_iter().enumerate() {
        let server = &mut s.config.servers[index];
        let q = s.quality.get(&server.id).unwrap_or(&unchecked);
        let active = s.current == Some(server.id);
        let color = match q.current_ms {
            Some(ms) if ms > s.config.settings.max_ping_ms as f64 => WARN,
            Some(_) => GOOD,
            None if q.last_check.is_some() => ERROR,
            None => MUTED,
        };
        let pending = s.pending_checks.contains(&server.id);
        let (result, color) = if pending {
            ("В очереди…".into(), MUTED)
        } else if let Some(value) = q.current_ms {
            (ms(Some(value)), color)
        } else if let Some(reason) = &q.last_error {
            (crate::health::short_reason(reason).into(), color)
        } else {
            ("—".into(), MUTED)
        };
        ui.push_id(server.id, |ui| {
            let (row, _) = ui.allocate_exact_size(
                egui::vec2(width, if compact { 28.0 } else { 30.0 }),
                egui::Sense::hover(),
            );
            let cols = ServerColumns::new(row);
            let primary = s.config.primary == Some(server.id);
            let hovered = ui.rect_contains_pointer(row);
            let fill = if primary || hovered {
                ACTIVE_NAV
            } else if position % 2 == 0 {
                SURFACE
            } else {
                RAIL
            };
            ui.painter().rect_filled(row, 0.0, tone(ui.ctx(), fill));
            if primary {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(row.min, egui::vec2(3.0, row.height())),
                    0.0,
                    tone(ui.ctx(), ACCENT),
                );
            }
            let radio = ui.put(cols.primary, egui::RadioButton::new(primary, ""));
            if radio
                .on_hover_text(tr(ui.ctx(), "Выбрать основным"))
                .clicked()
            {
                s.config.primary = Some(server.id);
                cmds.push(Command::Save);
            }
            let label = if server.country.is_empty() {
                server.label().to_owned()
            } else {
                format!("{} · {}", server.label(), server.country)
            };
            let name = RichText::new(label).color(tone(ui.ctx(), if active { GOOD } else { TEXT }));
            let name_hit = row_label(ui, cols.name, name);
            if name_hit.double_clicked()
                && !s.desired
                && s.proxy_ready
                && s.config.mode == Mode::Manual
            {
                s.config.primary = Some(server.id);
                cmds.extend([Command::Save, Command::ConnectBrowser]);
                *details = None;
            } else if name_hit.on_hover_text(server.label()).clicked() {
                *details = (Some(server.id) != *details).then_some(server.id);
            }
            let hint = q.last_error.as_deref().unwrap_or("HTTPS через VLESS");
            if row_label(
                ui,
                cols.status,
                RichText::new(result)
                    .size(13.0)
                    .color(tone(ui.ctx(), color)),
            )
            .on_hover_text(hint)
            .clicked()
            {
                *details = (Some(server.id) != *details).then_some(server.id);
            }
            if ui
                .put(cols.auto, egui::Checkbox::without_text(&mut server.auto))
                .on_hover_text(tr(ui.ctx(), "Участвует в автопереключении"))
                .changed()
            {
                cmds.push(Command::Save);
            }
            if *details == Some(server.id) {
                card(ui, SURFACE, |ui| {
                    ui.label(format!(
                        "{}:{}  ·  {} / {} {}",
                        server.host, server.port, server.transport, server.security, server.flow
                    ));
                    if let Some(sub) = s
                        .config
                        .subscriptions
                        .iter()
                        .find(|sub| Some(sub.id) == server.source)
                    {
                        muted(ui, format!("{} «{}»", tr(ui.ctx(), "Подписка"), sub.name));
                    } else {
                        muted(ui, "Добавлен вручную");
                    }
                    if active {
                        ui.colored_label(tone(ui.ctx(), GOOD), "Текущий сервер");
                    }
                    if let Some(reason) = &q.last_error {
                        ui.colored_label(tone(ui.ctx(), WARN), reason);
                    }
                    if let Some(route) = s.config.verified.get(&server.id) {
                        if let Some(core) = route.core {
                            muted(
                                ui,
                                format!(
                                    "{} · {}",
                                    tr(ui.ctx(), "Последняя успешная проверка"),
                                    core.label()
                                ),
                            );
                        }
                        if let Some(profile) = &route.profile {
                            muted(
                                ui,
                                format!(
                                    "{} · {}",
                                    tr(ui.ctx(), "Отличия от исходного профиля"),
                                    server.connection_differences(profile).join(", ")
                                ),
                            );
                        }
                    }
                    comparison.show(ui, server);
                    for kind in [
                        crate::protocol::CoreKind::SingBox,
                        crate::protocol::CoreKind::Xray,
                    ] {
                        if let Err(error) = kind.supports(server) {
                            muted(ui, format!("{} · {error}", kind.label()));
                        }
                    }
                    muted(
                        ui,
                        format!(
                            "Средняя: {}   ·   EWMA: {}   ·   Ошибки: {:.0}%",
                            ms(q.mean()),
                            ms(q.ewma_ms),
                            100.0 * q.error_rate()
                        ),
                    );
                    muted(
                        ui,
                        format!("Последняя успешная проверка: {}", age(q.last_success)),
                    );
                    let cooldown = q.cooldown_until.saturating_sub(model::now());
                    if cooldown > 0 {
                        ui.colored_label(
                            tone(ui.ctx(), WARN),
                            format!("Пауза после ошибки: ещё {cooldown} с"),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        let name = server.custom_name.get_or_insert_with(String::new);
                        if ui
                            .add(
                                egui::TextEdit::singleline(name)
                                    .hint_text(tr(ui.ctx(), "Название сервера")),
                            )
                            .lost_focus()
                        {
                            cmds.push(Command::Save);
                        }
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut server.country)
                                    .hint_text(tr(ui.ctx(), "Страна"))
                                    .desired_width(96.0)
                                    .char_limit(30),
                            )
                            .lost_focus()
                        {
                            cmds.push(Command::Save);
                        }
                        if ui
                            .button(
                                RichText::new(tr(ui.ctx(), "Удалить")).color(tone(ui.ctx(), ERROR)),
                            )
                            .clicked()
                        {
                            remove = Some(server.id);
                        }
                    });
                });
            }
        });
    }
    if let Some(id) = remove {
        s.config.servers.retain(|server| server.id != id);
        s.config.verified.remove(&id);
        if s.config.primary == Some(id) {
            s.config.primary = None;
        }
        cmds.push(Command::Save);
    }
    unavailable_profiles(ui, s, cmds);
    open_subscriptions
}

fn unavailable_profiles(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
    if s.config.unavailable_profiles.is_empty() {
        return;
    }
    let count = s.config.unavailable_profiles.len();
    let mut remove = None;
    egui::CollapsingHeader::new(format!("Несовместимые профили ({count})"))
        .id_salt("unavailable-profiles")
        .show(ui, |ui| {
            for profile in &s.config.unavailable_profiles {
                ui.push_id(profile.id, |ui| {
                    ui.collapsing(&profile.label, |ui| {
                        muted(ui, &profile.address);
                        ui.colored_label(tone(ui.ctx(), WARN), &profile.reason);
                        if ui.button(tr(ui.ctx(), "Убрать из списка")).clicked() {
                            remove = Some(profile.id);
                        }
                    });
                });
            }
        });
    if let Some(id) = remove {
        s.config
            .unavailable_profiles
            .retain(|profile| profile.id != id);
        cmds.push(Command::Save);
    }
}

fn settings(ui: &mut egui::Ui, c: &mut Settings, cmds: &mut Vec<Command>) {
    page_title(
        ui,
        "Настройки",
        "Ядро, локальные порты и проверки соединения",
    );
    macro_rules! number {
        ($ui:expr, $label:expr, $value:expr, $range:expr) => {{
            $ui.label(tr($ui.ctx(), $label));
            $ui.add(egui::DragValue::new($value).range($range));
            $ui.end_row();
        }};
    }
    card(ui, SURFACE, |ui| {
        use crate::protocol::CoreChoice;
        ui.label(
            RichText::new(tr(ui.ctx(), "Сетевое ядро и порты"))
                .size(18.0)
                .strong(),
        );
        egui::ComboBox::from_id_salt("core")
            .selected_text(tr(ui.ctx(), c.core.label()))
            .show_ui(ui, |ui| {
                for kind in [
                    CoreChoice::Auto,
                    CoreChoice::SingBox,
                    CoreChoice::Xray,
                    CoreChoice::SingBoxDoh,
                ] {
                    ui.selectable_value(&mut c.core, kind, tr(ui.ctx(), kind.label()));
                }
            });
        if c.core == CoreChoice::SingBoxDoh {
            muted(ui, "Как в NekoRay 4, sing-box отправляет имена VPN-серверов в doh.pub по HTTPS. Для этих серверов Xray отключён, включая сравнение.");
        }
        egui::Grid::new("ports").num_columns(2).show(ui, |ui| {
            number!(ui, "SOCKS5 · весь трафик", &mut c.ports.socks, 1024..=65535);
            number!(ui, "HTTP · весь трафик", &mut c.ports.http, 1024..=65535);
            number!(
                ui,
                "HTTP · выбранные сайты",
                &mut c.ports.selected,
                1024..=65535
            );
            number!(
                ui,
                "HTTP · все, кроме исключений",
                &mut c.ports.except,
                1024..=65535
            );
        });
        muted(ui, "Новые порты вступят в силу после перезапуска клиента.");
        if let Err(error) = c.ports.validate() {
            ui.colored_label(tone(ui.ctx(), ERROR), error.to_string());
        }
    });
    card(ui, SURFACE, |ui| {
        ui.label(
            RichText::new(tr(ui.ctx(), "Автопереключение"))
                .size(18.0)
                .strong(),
        );
        egui::Grid::new("selection-settings")
            .num_columns(2)
            .spacing([20.0, 10.0])
            .show(ui, |ui| {
                number!(ui, "Порог задержки, мс", &mut c.max_ping_ms, 50..=10000);
                number!(ui, "Интервал проверки, с", &mut c.interval_secs, 5..=3600);
                number!(ui, "Плохих проверок подряд", &mut c.bad_checks, 2..=10);
                number!(
                    ui,
                    "Интервал переключений, с",
                    &mut c.min_switch_secs,
                    10..=3600
                );
                number!(
                    ui,
                    "Минимальное улучшение, %",
                    &mut c.improvement_percent,
                    5..=90
                );
                number!(ui, "Пауза после ошибки, с", &mut c.cooldown_secs, 15..=3600);
            });
        muted(
            ui,
            "При потере всех серверов прокси блокирует соединения и продолжает проверки.",
        );
    });
    card(ui, SURFACE, |ui| {
        ui.label(RichText::new(tr(ui.ctx(), "Браузер")).size(18.0).strong());
        egui::ComboBox::from_id_salt("browser")
            .selected_text(tr(ui.ctx(), c.browser.label()))
            .show_ui(ui, |ui| {
                for browser in crate::chrome::Browser::ALL {
                    if ui
                        .selectable_value(&mut c.browser, browser, tr(ui.ctx(), browser.label()))
                        .changed()
                    {
                        c.chrome_path.clear();
                    }
                }
            });
        ui.checkbox(
            &mut c.launch_chrome,
            tr(ui.ctx(), "Открывать отдельный профиль после подключения"),
        );
        ui.add(
            egui::TextEdit::singleline(&mut c.chrome_path)
                .desired_width(f32::INFINITY)
                .hint_text(tr(ui.ctx(), "Путь к EXE браузера")),
        );
    });
    card(ui, SURFACE, |ui| {
        ui.label(
            RichText::new(tr(ui.ctx(), "Проверки и обновления"))
                .size(18.0)
                .strong(),
        );
        egui::Grid::new("network-settings")
            .num_columns(2)
            .spacing([20.0, 10.0])
            .show(ui, |ui| {
                number!(ui, "Параллельных проверок", &mut c.concurrency, 1..=6);
                number!(ui, "Таймаут HTTPS-пробы, с", &mut c.timeout_secs, 2..=30);
                number!(
                    ui,
                    "Обновление подписок, ч (0 — выкл.)",
                    &mut c.subscription_hours,
                    0..=168
                );
            });
        ui.checkbox(
            &mut c.allow_chrome_tls,
            tr(
                ui.ctx(),
                "При сбое дополнительно проверять отпечаток TLS Chrome",
            ),
        );
        ui.checkbox(
            &mut c.check_page,
            tr(ui.ctx(), "Проверять загрузку своего сайта"),
        );
        if c.check_page {
            muted(ui, "Конечный HTTPS-адрес страницы без перенаправлений.");
        } else {
            muted(
                ui,
                "Стандартная проверка использует Google. Запасные адреса — Cloudflare и Mozilla.",
            );
        }
        ui.add(egui::TextEdit::singleline(&mut c.probe_url).desired_width(f32::INFINITY));
        ui.label(tr(
            ui.ctx(),
            "HTTPS-адрес для проверки внешнего IP по кнопке",
        ));
        ui.add(egui::TextEdit::singleline(&mut c.ip_probe_url).desired_width(f32::INFINITY));
    });
    card(ui, SURFACE, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(ui.ctx(), "Тема"));
            for (theme, label) in [
                (Theme::Dark, "Тёмная"),
                (Theme::Light, "Светлая"),
                (Theme::System, "Системная"),
            ] {
                ui.selectable_value(&mut c.theme, theme, label);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(ui.ctx(), "Язык интерфейса"));
            ui.selectable_value(&mut c.language, Language::Russian, "Русский");
            ui.selectable_value(&mut c.language, Language::English, "English");
        });
    });
    if ui.add(action(ui, "Сохранить настройки")).clicked() {
        cmds.push(Command::Save);
    }
}

fn journal(ui: &mut egui::Ui, s: &State) {
    page_title(ui, "Журнал", "События текущего сеанса");
    if s.events.is_empty() {
        card(ui, SURFACE, |ui| muted(ui, "Пока нет событий."));
    }
    for line in &s.events {
        let (timestamp, message) = line.split_once(" · ").unwrap_or(("", line.as_str()));
        let color = if message.contains("ошиб") || message.contains("не выполнен") {
            ERROR
        } else {
            TEXT
        };
        card(ui, SURFACE, |ui| {
            ui.horizontal_wrapped(|ui| {
                muted(ui, age(timestamp.parse().ok()));
                ui.colored_label(tone(ui.ctx(), color), message);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Config, subscription::parse_link};

    #[test]
    fn row_cells_shrink_with_the_window_and_keep_names_left_aligned() {
        let ctx = egui::Context::default();
        for width in [1500.0, 440.0, 620.0] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 500.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (row, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width().min(860.0), 30.0),
                        egui::Sense::hover(),
                    );
                    let cols = ServerColumns::new(row);
                    let name =
                        row_label(ui, cols.name, RichText::new(tr(ui.ctx(), "SMART-Канада")));
                    assert!(name.rect.left() - row.left() <= 40.0);
                    assert!(name.rect.right() < cols.status.left());
                    assert!(cols.status.right() < cols.auto.left());
                    assert!(cols.auto.right() <= ui.clip_rect().right());
                });
            });
        }
    }

    #[test]
    fn twelve_servers_fit_without_opening_details() {
        let mut cfg = Config::default();
        for port in 4000..4012 {
            let uri = format!(
                "vless://00000000-0000-0000-0000-000000000001@example.com:{port}?security=tls"
            );
            cfg.servers.push(parse_link(&uri).unwrap());
        }
        let mut state = State::new(cfg);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(550.0, 580.0),
            )),
            ..Default::default()
        };
        let mut height = 0.0;
        let mut sort = Sort::Name;
        let mut details = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.vertical(|ui| {
                    servers(
                        ui,
                        &mut state,
                        &mut Vec::new(),
                        &mut sort,
                        &mut details,
                        &mut features::Comparison::default(),
                    );
                    height = ui.min_size().y;
                });
            });
        });
        assert!((200.0..560.0).contains(&height), "list height {height}");
    }
}
