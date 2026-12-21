use crate::{
    failover::{Command, Shared},
    model::{self, ImportFeedback, Language, Mode, Quality, Settings, State, Theme},
};
use eframe::egui::{self, Color32, RichText};
use tokio::sync::mpsc;
use zeroize::Zeroize;

mod chrome_setup;
mod design;
mod features;
mod home;
mod labels;
mod world;

const BG: Color32 = Color32::from_rgb(11, 16, 27);
const RAIL: Color32 = Color32::from_rgb(15, 21, 34);
const SURFACE: Color32 = Color32::from_rgb(22, 30, 46);
const HERO: Color32 = Color32::from_rgb(27, 35, 50);
const FIELD: Color32 = Color32::from_rgb(13, 19, 32);
const BORDER: Color32 = Color32::from_rgb(43, 56, 78);
const TEXT: Color32 = Color32::from_rgb(234, 240, 250);
const MUTED: Color32 = Color32::from_rgb(166, 180, 202);
const ACCENT: Color32 = Color32::from_rgb(139, 184, 255);
const ACTIVE_NAV: Color32 = Color32::from_rgb(32, 49, 79);
const GOOD: Color32 = Color32::from_rgb(98, 222, 186);
const WARN: Color32 = Color32::from_rgb(255, 206, 124);
const ERROR: Color32 = Color32::from_rgb(255, 158, 168);

fn tone(ctx: &egui::Context, color: Color32) -> Color32 {
    palette(ctx.theme(), color)
}

fn palette(theme: egui::Theme, color: Color32) -> Color32 {
    if theme == egui::Theme::Dark {
        return color;
    }
    match color {
        BG => Color32::from_rgb(244, 247, 252),
        FIELD => Color32::from_rgb(239, 244, 251),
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
    Applications,
    Sites,
    Subscriptions,
    Settings,
    Journal,
}

impl Page {
    fn label(self, language: Language) -> &'static str {
        match (self, language) {
            (Self::Connection, Language::Russian) => "Главная",
            (Self::Applications, Language::Russian) => "Приложения",
            (Self::Sites, Language::Russian) => "Сайты",
            (Self::Subscriptions, Language::Russian) => "Подписки",
            (Self::Settings, Language::Russian) => "Настройки",
            (Self::Journal, Language::Russian) => "Диагностика",
            (Self::Connection, Language::English) => "Home",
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
    confirming: Option<(uuid::Uuid, usize)>,
    previous_source: Option<uuid::Uuid>,
    sort: Sort,
    search: String,
    details: Option<uuid::Uuid>,
    notice: Option<&'static str>,
    rules: features::Rules,
    chrome_setup: chrome_setup::Setup,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, state: Shared, tx: mpsc::Sender<Command>) -> Self {
        Self::with_context(&cc.egui_ctx, state, tx)
    }

    fn with_context(ctx: &egui::Context, state: Shared, tx: mpsc::Sender<Command>) -> Self {
        design::configure(ctx);
        Self {
            state,
            tx,
            page: Page::Connection,
            input: String::new(),
            reveal: false,
            awaiting_import: false,
            confirming: None,
            previous_source: None,
            sort: Sort::Name,
            search: String::new(),
            details: None,
            notice: None,
            rules: features::Rules::default(),
            chrome_setup: Default::default(),
        }
    }

    fn navigation(&mut self, ctx: &egui::Context, state: &State) {
        let lang = state.config.settings.language;
        let old = self.page;
        design::navigation(ctx, lang, &mut self.page);
        if old != self.page {
            self.confirming = None;
            self.notice = None;
        }
    }

    fn subscriptions(&mut self, ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
        page_title(ui, "Подписки", "");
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
            let edit = ui.add(
                egui::TextEdit::multiline(&mut self.input)
                    .password(!self.reveal)
                    .interactive(!busy)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr(ui.ctx(), "Вставьте ссылку или содержимое подписки")),
            );
            ui.horizontal_wrapped(|ui| {
                if !self.input.trim().is_empty()
                    && self.input.trim().lines().count() == 1
                    && !self.input.trim().starts_with("https://")
                    && ui
                        .add_enabled(
                            !busy && !s.desired && s.proxy_ready,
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
                            self.search.clear();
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
            match &s.import_feedback {
                Some(ImportFeedback::Success { count, unavailable }) => {
                    let total = count + unavailable;
                    let text = format!("Получено профилей: {total}. Можно выбрать: {count}");
                    ui.colored_label(if *unavailable > 0 { WARN } else { GOOD }, text);
                    if ui.button(tr(ui.ctx(), "Открыть серверы")).clicked() {
                        self.search.clear();
                        self.page = Page::Connection;
                    }
                }
                Some(ImportFeedback::Failure(message)) => {
                    ui.colored_label(tone(ui.ctx(), ERROR), message);
                }
                None => {}
            }
        });
        if s.config.subscriptions.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Сохранённые подписки"))
                    .size(18.0)
                    .strong(),
            );
            if s.config.subscriptions.len() > 1
                && ui
                    .add_enabled(!busy, egui::Button::new(tr(ui.ctx(), "Обновить все")))
                    .clicked()
            {
                cmds.push(Command::UpdateSubscriptions(None));
            }
        });
        source_picker(ui, s, cmds);
        if s.desired {
            muted(ui, "Чтобы сменить или удалить подписку, отключите VPN.");
        }
        let mut deleting = None;
        for (index, sub) in s.config.subscriptions.iter_mut().enumerate() {
            let count = s
                .config
                .servers
                .iter()
                .filter(|v| v.source == Some(sub.id))
                .count();
            ui.push_id(sub.id, |ui| {
                card(ui, SURFACE, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        muted(ui, format!("#{}", index + 1));
                        if ui
                            .add(egui::TextEdit::singleline(&mut sub.name).desired_width(170.0))
                            .lost_focus()
                        {
                            cmds.push(Command::Save);
                        }
                        let updated = (sub.last_success > 0).then_some(sub.last_success);
                        muted(
                            ui,
                            format!("{} {count}  ·  {}", tr(ui.ctx(), "Серверов"), age(updated)),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                !busy,
                                egui::Button::new(tr(ui.ctx(), "Обновить подписку")),
                            )
                            .clicked()
                        {
                            cmds.push(Command::UpdateSubscriptions(Some(sub.id)));
                        }
                        if self.confirming == Some((sub.id, count)) {
                            ui.colored_label(
                                tone(ui.ctx(), WARN),
                                format!(
                                    "{} {count}",
                                    tr(ui.ctx(), "Удалить подписку и серверы? Всего")
                                ),
                            );
                            if ui
                                .add_enabled(
                                    !busy && !s.desired,
                                    egui::Button::new(
                                        RichText::new(tr(ui.ctx(), "Да, удалить"))
                                            .color(tone(ui.ctx(), ERROR)),
                                    ),
                                )
                                .clicked()
                            {
                                deleting = Some(sub.id);
                            }
                            if ui.button(tr(ui.ctx(), "Отмена")).clicked() {
                                self.confirming = None;
                            }
                        } else if ui
                            .add_enabled(
                                !busy && !s.desired,
                                egui::Button::new(tr(ui.ctx(), "Удалить")),
                            )
                            .clicked()
                        {
                            self.confirming = Some((sub.id, count));
                        }
                    });
                });
            });
        }
        if let Some(id) = deleting {
            self.confirming = None;
            if s.edit_subscription(Some(id), true).is_ok() {
                cmds.push(Command::Save);
            }
        }
        if !self.awaiting_import {
            refresh_feedback(ui, s);
        }
    }
}

fn source_picker(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
    if !s.config.has_source_choice() {
        return;
    }
    let mut choice = s.config.selected_subscription;
    let title = |i: usize, sub: &model::Subscription| format!("{} · {}", i + 1, sub.name.trim());
    let selected = s
        .config
        .subscriptions
        .iter()
        .enumerate()
        .find(|(_, sub)| Some(sub.id) == choice)
        .map(|(i, sub)| title(i, sub));
    ui.horizontal(|ui| {
        muted(ui, "Подписка");
        ui.add_enabled_ui(!s.desired && !s.importing, |ui| {
            egui::ComboBox::from_id_salt("source-picker")
                .width(ui.available_width().min(300.))
                .truncate()
                .selected_text(
                    selected
                        .as_deref()
                        .unwrap_or_else(|| tr(ui.ctx(), "Все серверы")),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut choice, None, tr(ui.ctx(), "Все серверы"));
                    for (i, sub) in s.config.subscriptions.iter().enumerate() {
                        ui.selectable_value(&mut choice, Some(sub.id), title(i, sub));
                    }
                });
        })
        .response
        .on_disabled_hover_text(tr(
            ui.ctx(),
            "Чтобы сменить или удалить подписку, отключите VPN.",
        ));
    });
    if choice != s.config.selected_subscription && s.edit_subscription(choice, false).is_ok() {
        cmds.push(Command::Save);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render(ctx);
    }
}

impl App {
    fn render(&mut self, ctx: &egui::Context) {
        let shared = self.state.clone();
        let mut s = shared.lock().unwrap();
        if s.updates.restart.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let repaint = if s.desired || s.importing || s.probing || s.updates.busy {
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
                        self.search.clear();
                        self.page = Page::Connection;
                    }
                }
                Some(ImportFeedback::Failure(_)) => self.awaiting_import = false,
                None => {}
            }
        }

        let mut cmds = vec![];
        self.chrome_setup.observe(&mut s, &mut cmds);
        if std::mem::take(&mut s.show_window) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        // A popup can finish connecting while the window is minimized or
        // behind Chrome. Replay the flight once the user sees the map.
        let show_map = s.panel_map && ctx.input(|i| i.focused);
        if show_map {
            s.panel_map = false;
            self.page = Page::Connection;
            self.confirming = None;
            world::reset_camera(ctx);
        }
        self.navigation(ctx, &s);
        traffic_bar(ctx, &mut s);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(tone(ctx, BG)).inner_margin(
                if self.page == Page::Connection {
                    egui::Margin::symmetric(12, 0)
                } else if ctx.screen_rect().width() < 700. || ctx.screen_rect().height() < 540. {
                    egui::Margin::symmetric(12, 10)
                } else {
                    egui::Margin::symmetric(20, 18)
                },
            ))
            .show(ctx, |ui| {
                if let Some(notice) = self.notice {
                    ui.colored_label(tone(ui.ctx(), WARN), notice);
                }
                if s.reload_extension {
                    chrome_setup::reload_notice(ui, &mut s);
                }
                let mut scroll = egui::ScrollArea::vertical();
                if show_map {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                scroll
                    .id_salt(self.page.label(s.config.settings.language))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Connection => {
                            ui.spacing_mut().item_spacing.y = if ui.available_height() < 460. {
                                6.
                            } else {
                                12.
                            };
                            if let Some(page) = home::show(ui, &mut s, &mut cmds) {
                                self.page = page;
                            }
                            source_picker(ui, &mut s, &mut cmds);
                            if self.previous_source != s.config.selected_subscription {
                                self.previous_source = s.config.selected_subscription;
                                self.search.clear();
                                self.details = None;
                            }
                            if s.config.visible_servers().next().is_some() {
                                servers(
                                    ui,
                                    &mut s,
                                    &mut cmds,
                                    &mut self.sort,
                                    &mut self.details,
                                    &mut self.search,
                                );
                            } else {
                                refresh_feedback(ui, &s);
                                unavailable_profiles(ui, &mut s, &mut cmds);
                            }
                        }
                        Page::Applications => features::applications(ui, &mut s, &mut cmds),
                        Page::Sites => self.rules.show(ui, &mut s, &mut cmds),
                        Page::Subscriptions => self.subscriptions(ui, &mut s, &mut cmds),
                        Page::Settings => {
                            if settings(ui, &mut s, &mut cmds, &mut self.chrome_setup) {
                                self.page = Page::Connection;
                            }
                        }
                        Page::Journal => {
                            features::diagnostics(ui, &s, &mut cmds);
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
    .corner_radius(11.)
    .stroke(egui::Stroke::NONE)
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
    ui.label(RichText::new(tr(ui.ctx(), title)).size(25.0).strong());
    if !subtitle.is_empty() {
        muted(ui, subtitle);
    }
    ui.add_space(3.0);
}

fn shield_outline(center: egui::Pos2) -> Vec<egui::Pos2> {
    use egui::{epaint::CubicBezierShape, pos2};

    // Mirror one curved side so both halves share the same vertices at any DPI.
    let top = pos2(0., -21.);
    let side = pos2(18., -11.);
    let base = pos2(18., -2.);
    let bottom = pos2(0., 21.);
    let mut outline = Vec::with_capacity(62);
    for points in [
        [top, pos2(2., -21.), pos2(9., -18.35), pos2(15., -16.)],
        [pos2(15., -16.), pos2(17., -15.2), pos2(18., -14.), side],
        [base, pos2(18., 11.), pos2(4., 21.), bottom],
    ] {
        let curve = CubicBezierShape::from_points_stroke(
            points,
            false,
            Color32::TRANSPARENT,
            egui::Stroke::NONE,
        );
        let start = usize::from(outline.last() == Some(&points[0]));
        outline.extend((start..=10).map(|i| curve.sample(i as f32 / 10.)));
    }
    for i in (1..outline.len() - 1).rev() {
        outline.push(pos2(-outline[i].x, outline[i].y));
    }
    for point in &mut outline {
        *point += center.to_vec2();
    }
    outline
}

fn shield(ui: &mut egui::Ui, color: Color32, confirmed: bool, large: bool) {
    use egui::emath::GuiRounding;
    let (rect, _) = ui.allocate_exact_size(
        egui::Vec2::splat(if large { 82. } else { 64. }),
        egui::Sense::hover(),
    );
    let p = ui.painter();
    let center = rect.center().round_to_pixels(p.pixels_per_point());
    let point = |x, y| center + egui::vec2(x, y);
    let color = tone(ui.ctx(), color);
    let ink = tone(ui.ctx(), BG);
    if large {
        design::backdrop(ui, center, color);
        p.circle_filled(center, 41., color.gamma_multiply(0.055));
    }
    p.circle_filled(
        center,
        if large { 34. } else { 32. },
        color.gamma_multiply(0.10),
    );
    p.add(egui::Shape::convex_polygon(
        shield_outline(center),
        color,
        egui::Stroke::NONE,
    ));
    if confirmed {
        let start = point(-8., -1.);
        let end = point(8., -6.);
        p.add(egui::Shape::line(
            vec![start, point(-2.5, 4.5), end],
            egui::Stroke::new(4_f32, ink),
        ));
        p.circle_filled(start, 2., ink);
        p.circle_filled(end, 2., ink);
    } else {
        p.circle_filled(point(0., -4.), 5., ink);
        p.rect_filled(
            egui::Rect::from_min_max(point(-2., -4.), point(2., 7.)),
            2.,
            ink,
        );
    }
}

fn ms(value: Option<f64>) -> String {
    value.map_or("—".into(), |v| format!("{v:.0} мс"))
}

fn update_slot(ui: &mut egui::Ui, status: &mut crate::updates::Status, importing: bool) {
    let ctx = ui.ctx().clone();
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    ui.label(RichText::new(version).color(tone(&ctx, MUTED)).size(13.))
        .on_hover_text(concat!("Onyx VPN ", env!("CARGO_PKG_VERSION")));
    if status.installing || status.busy || status.request {
        ui.add(egui::Spinner::new().size(14.));
        muted(
            ui,
            if status.installing {
                "Установка…"
            } else {
                "Проверяем…"
            },
        );
        return;
    }
    if let Some(message) = status.notice {
        let ok = message == "Клиент обновлён";
        let label = if ok {
            "Обновлено"
        } else {
            "Ошибка"
        };
        let button = egui::Button::new(
            RichText::new(format!("{} ×", tr(&ctx, label)))
                .size(13.)
                .color(tone(&ctx, if ok { GOOD } else { WARN })),
        )
        .frame(false);
        if ui.add(button).on_hover_text(tr(&ctx, message)).clicked() {
            status.notice = None;
        }
        if status.ready.is_none() {
            return;
        }
    }
    if let Some(package) = &status.ready {
        let hint = if importing {
            "Дождитесь обновления подписок и повторите."
        } else {
            "Клиент перезапустится сам"
        };
        if status.notice.is_none() && package.version.len() <= 12 {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(6., 12.), egui::Sense::hover());
            let center = rect.center();
            ui.painter().add(egui::Shape::line(
                vec![
                    center + egui::vec2(-2., -4.),
                    center + egui::vec2(2., 0.),
                    center + egui::vec2(-2., 4.),
                ],
                egui::Stroke::new(1.4_f32, tone(&ctx, MUTED)),
            ));
            muted(ui, package.version.clone());
        }
        let button = egui::Button::new(
            RichText::new(tr(&ctx, "Обновить"))
                .size(13.)
                .strong()
                .color(tone(&ctx, BG)),
        )
        .fill(tone(&ctx, ACCENT))
        .stroke(egui::Stroke::NONE)
        .corner_radius(8.);
        let tooltip = format!(
            "{} {}\n{}",
            tr(&ctx, "Новая версия"),
            package.version,
            tr(&ctx, hint)
        );
        if ui
            .add_enabled(!importing, button)
            .on_disabled_hover_text(&tooltip)
            .on_hover_text(tooltip)
            .clicked()
        {
            status.begin();
        }
    } else {
        let (label, color) = if status.failed {
            ("Повторить проверку", WARN)
        } else if status.message.is_empty() {
            ("Проверить сейчас", ACCENT)
        } else {
            ("Актуальная версия", GOOD)
        };
        let tooltip = if status.message.is_empty() {
            tr(&ctx, "Проверить обновления").to_owned()
        } else {
            format!(
                "{}\n{}",
                tr(&ctx, status.message),
                tr(&ctx, "Проверить сейчас")
            )
        };
        if ui
            .add(
                egui::Button::new(
                    RichText::new(tr(&ctx, label))
                        .size(13.)
                        .color(tone(&ctx, color)),
                )
                .frame(false),
            )
            .on_hover_text(tooltip)
            .clicked()
        {
            status.request = true;
        }
    }
}

fn traffic_bar(ctx: &egui::Context, state: &mut State) {
    let language = state.config.settings.language;
    egui::TopBottomPanel::bottom("traffic")
        .frame(
            egui::Frame::new()
                .fill(tone(ctx, SURFACE))
                .inner_margin(egui::Margin::symmetric(12, 6)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                ui.spacing_mut().button_padding = egui::vec2(8., 4.);
                update_slot(ui, &mut state.updates, state.importing);
                let rates = [
                    (
                        1.,
                        "Отдача",
                        format_rate(state.traffic.vpn.upload, language),
                        ACCENT,
                    ),
                    (
                        -1.,
                        "Приём",
                        format_rate(state.traffic.vpn.download, language),
                        GOOD,
                    ),
                ];
                let width = |text: &str| {
                    ui.painter()
                        .layout_no_wrap(
                            text.into(),
                            egui::FontId::proportional(13.),
                            Color32::WHITE,
                        )
                        .size()
                        .x
                };
                let need = rates
                    .iter()
                    .map(|(_, label, value, _)| {
                        width(&format!("{}  {value}", tr(ctx, label))) + 24.
                    })
                    .sum::<f32>();
                let full = ui.available_width() >= need;
                let legend = ui.available_width() >= need + width(tr(ctx, "Через VPN")) + 6.;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (dir, label, value, ink) in rates {
                        let description = format!("{}  {value}", tr(ctx, label));
                        let text = if full { description.clone() } else { value };
                        ui.label(RichText::new(text).size(13.))
                            .on_hover_text(format!("{} · {description}", tr(ctx, "Через VPN")));
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(12., 16.), egui::Sense::hover());
                        let pt = |x, y: f32| rect.center() + egui::vec2(x, dir * y);
                        let stroke = egui::Stroke::new(1.7_f32, tone(ctx, ink));
                        ui.painter().line_segment([pt(0., 6.), pt(0., -5.)], stroke);
                        ui.painter().add(egui::Shape::line(
                            vec![pt(-4., -1.), pt(0., -5.), pt(4., -1.)],
                            stroke,
                        ));
                    }
                    if legend {
                        muted(ui, "Через VPN");
                    }
                });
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

fn technical_details(
    ui: &mut egui::Ui,
    s: &mut State,
    cmds: &mut Vec<Command>,
    selected_id: Option<uuid::Uuid>,
) -> Option<Page> {
    let selected = s
        .config
        .visible_servers()
        .find(|v| Some(v.id) == selected_id);
    if let Some(error) = selected_id
        .and_then(|id| s.quality.get(&id))
        .and_then(|q| q.last_error.as_deref())
        .filter(|_| s.current.is_some() || !s.desired)
    {
        ui.colored_label(tone(ui.ctx(), WARN), crate::health::short_reason(error));
        ui.label(error);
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
                s.config.settings.core = crate::protocol::CoreChoice::SingBoxDoh;
                cmds.extend([Command::Save, Command::ConnectBrowser]);
            }
        }
        if ui
            .link(tr(ui.ctx(), "Настроить адрес HTTPS-проверки"))
            .clicked()
        {
            return Some(Page::Settings);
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
    if let Some(ports) = s.active_ports {
        ui.collapsing(
            tr(ui.ctx(), "Ручное подключение приложения"),
            |ui| {
                muted(ui, "Добавьте EXE в «Приложения». Доступ есть только у разрешённых программ при включённом VPN.");
                ui.monospace(format!(
                    "SOCKS5  127.0.0.1:{}\nHTTP    127.0.0.1:{}",
                    ports.socks, ports.http
                ));
                if !s.desired
                    && !s.config.settings.main_chrome
                    && !s.config.settings.launch_chrome
                    && s.config.can_connect()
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

    None
}

fn latency(quality: Option<&Quality>) -> f64 {
    quality.and_then(|q| q.current_ms).unwrap_or(f64::INFINITY)
}

fn score(quality: Option<&Quality>) -> f64 {
    quality.map_or(f64::INFINITY, Quality::score)
}

struct ServerColumns {
    primary: egui::Rect,
    name: egui::Rect,
    status: egui::Rect,
    auto: egui::Rect,
    expand: egui::Rect,
}

impl ServerColumns {
    fn new(row: egui::Rect, backup: bool) -> Self {
        let cell = |left, right| {
            egui::Rect::from_min_max(egui::pos2(left, row.top()), egui::pos2(right, row.bottom()))
        };
        let end = row.right() - 36.0;
        let status =
            end - if backup { 36. } else { 0. } - if row.width() < 490.0 { 86. } else { 112. };
        Self {
            primary: cell(row.left() + 6.0, row.left() + 32.0),
            name: cell(row.left() + 38.0, status - 8.0),
            status: cell(status, end - if backup { 38. } else { 2. }),
            auto: cell(end - 29.0, end),
            expand: cell(end + 2., row.right() - 6.),
        }
    }
}

// egui's multi-click count spans widgets. Only a second click on this
// same server name should start a connection, even if the table reorders.
fn repeated_server_click(hit: &egui::Response, server: uuid::Uuid) -> bool {
    let Some(pos) = hit.interact_pointer_pos() else {
        return false;
    };
    let now = hit.ctx.input(|input| input.time);
    let options = hit.ctx.options(|o| o.input_options.clone());
    let key = egui::Id::new("last-server-name-click");
    hit.ctx.data_mut(|data| {
        let previous = data.remove_temp::<(uuid::Uuid, f64, egui::Pos2)>(key);
        let repeated = previous.is_some_and(|(id, time, point)| {
            id == server
                && now - time <= options.max_double_click_delay
                && pos.distance(point) <= options.max_click_dist
        });
        if !repeated {
            data.insert_temp(key, (server, now, pos));
        }
        repeated
    })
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
            .sense(egui::Sense::hover()),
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

fn search_box(ui: &mut egui::Ui, search: &mut String) {
    if !search.is_empty()
        && ui
            .small_button("×")
            .on_hover_text(tr(ui.ctx(), "Очистить поиск"))
            .clicked()
    {
        search.clear();
    }
    let width = (ui.available_width() - 20.).max(72.);
    ui.add(
        egui::TextEdit::singleline(search)
            .id_salt("server-search")
            .desired_width(width)
            .margin(egui::Margin::symmetric(9, 6))
            .hint_text(tr(ui.ctx(), "Поиск сервера")),
    );
}

fn servers(
    ui: &mut egui::Ui,
    s: &mut State,
    cmds: &mut Vec<Command>,
    sort: &mut Sort,
    details: &mut Option<uuid::Uuid>,
    search: &mut String,
) {
    let mut ids = s
        .config
        .servers
        .iter()
        .enumerate()
        .filter_map(|(i, server)| s.config.shows(server).then_some(i))
        .collect::<Vec<_>>();
    let total = ids.len();
    let compact = ui.available_width() < 550.;
    let source = s.config.selected_subscription.or_else(|| {
        let active = s.current.or_else(|| {
            (s.config.mode != Mode::Automatic)
                .then_some(s.config.primary)
                .flatten()
        });
        s.config
            .visible_servers()
            .find(|p| Some(p.id) == active)
            .and_then(|p| p.source)
    });
    let mut sort_picker = |ui: &mut egui::Ui| {
        ui.spacing_mut().interact_size.y = 30.;
        egui::ComboBox::from_id_salt("server-sort")
            .width(110.)
            .selected_text(tr(ui.ctx(), sort.label()))
            .show_ui(ui, |ui| {
                for item in [Sort::Name, Sort::Latency, Sort::Stability] {
                    ui.selectable_value(sort, item, tr(ui.ctx(), item.label()));
                }
            });
    };
    let wide = ui.available_width() >= 710.;
    let tight = ui.ctx().screen_rect().height() < 500.;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = if compact { 6. } else { 10. };
        if !tight {
            ui.label(
                RichText::new(tr(ui.ctx(), "Серверы"))
                    .size(if compact { 16. } else { 19. })
                    .strong(),
            );
            muted(ui, total.to_string());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().button_padding.x = if compact { 7. } else { 10. };
            if ui
                .add_enabled(
                    !s.probing,
                    egui::Button::new(tr(ui.ctx(), "Проверить все")).min_size(egui::vec2(0., 32.)),
                )
                .clicked()
            {
                cmds.push(Command::CheckAll);
            }
            home::refresh_button(ui, s, cmds, source);
            if wide {
                sort_picker(ui);
            }
            if tight || wide {
                search_box(ui, search);
            }
        });
    });
    if !tight && !wide {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                sort_picker(ui);
                search_box(ui, search);
            });
        });
    }
    if s.probing {
        ui.horizontal(|ui| {
            ui.spinner();
            muted(
                ui,
                format!("{} {}", tr(ui.ctx(), "Осталось"), s.pending_checks.len()),
            );
        });
    }
    refresh_feedback(ui, s);
    let query = search.trim().to_lowercase();
    if !query.is_empty() {
        ids.retain(|i| {
            let profile = &s.config.servers[*i];
            profile.label().to_lowercase().contains(&query)
                || profile.country.to_lowercase().contains(&query)
        });
    }
    if ids.is_empty() {
        muted(ui, "Серверы не найдены");
        return;
    }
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
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width();
    let compact = width < 490.0;
    let auto = s.config.mode == Mode::Automatic;
    let backup = s.config.mode == Mode::Backup;
    if backup || tight {
        let (header, _) = ui.allocate_exact_size(egui::vec2(width, 27.0), egui::Sense::hover());
        let columns = ServerColumns::new(header, backup);
        ui.painter().rect_filled(header, 4.0, tone(ui.ctx(), HERO));
        for (x, label) in [
            (columns.name.left(), "Сервер"),
            (columns.status.left(), "Пинг"),
            (columns.auto.left(), "Авто"),
        ] {
            if label == "Авто" && !backup {
                continue;
            }
            ui.painter().text(
                egui::pos2(x, header.center().y),
                egui::Align2::LEFT_CENTER,
                tr(ui.ctx(), label),
                egui::FontId::proportional(12.0),
                tone(ui.ctx(), MUTED),
            );
        }
        for (rect, order) in [(columns.name, Sort::Name), (columns.status, Sort::Latency)] {
            if ui
                .interact(rect, ui.id().with(order.label()), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(tr(ui.ctx(), order.label()))
                .clicked()
            {
                *sort = order;
            }
        }
    }
    let h = ui.available_height().max(85.);
    egui::ScrollArea::vertical()
        .id_salt(("server-rows", query, s.config.selected_subscription))
        .max_height(h)
        .auto_shrink([false, true])
        .show(ui, |ui| {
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
                        egui::vec2(width, if compact { 33.0 } else { 38.0 }),
                        egui::Sense::hover(),
                    );
                    let cols = ServerColumns::new(row, backup);
                    let primary = !auto && s.config.primary == Some(server.id);
                    let marked = if auto { active } else { primary };
                    let hovered = ui.rect_contains_pointer(row);
                    let fill = if marked || hovered {
                        ACTIVE_NAV
                    } else if position % 2 == 0 {
                        SURFACE
                    } else {
                        RAIL
                    };
                    ui.painter().rect_filled(
                        row,
                        6.0,
                        if active && ui.ctx().theme() == egui::Theme::Dark {
                            Color32::from_rgb(17, 49, 59)
                        } else {
                            tone(ui.ctx(), fill)
                        },
                    );
                    if marked {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(row.min, egui::vec2(3.0, row.height())),
                            0.0,
                            tone(ui.ctx(), ACCENT),
                        );
                    }
                    let center = cols.primary.center();
                    let checked = if auto { server.auto } else { primary };
                    let ink = tone(ui.ctx(), if checked { ACCENT } else { MUTED });
                    if auto {
                        ui.painter().rect_stroke(
                            egui::Rect::from_center_size(center, egui::vec2(15., 15.)),
                            4.,
                            egui::Stroke::new(1.3_f32, ink),
                            egui::StrokeKind::Inside,
                        );
                        if checked {
                            ui.painter().add(egui::Shape::line(
                                vec![
                                    center + egui::vec2(-4., 0.),
                                    center + egui::vec2(-1., 3.),
                                    center + egui::vec2(4., -3.),
                                ],
                                egui::Stroke::new(1.8_f32, ink),
                            ));
                        }
                    } else {
                        ui.painter()
                            .circle_stroke(center, 7., egui::Stroke::new(1.4_f32, ink));
                        if checked {
                            ui.painter().circle_filled(center, 3.8, ink);
                        }
                    }
                    let label = if server.country.is_empty() {
                        server.label().to_owned()
                    } else {
                        format!("{} · {}", server.label(), server.country)
                    };
                    let name = RichText::new(label)
                        .color(tone(ui.ctx(), if active { GOOD } else { TEXT }));
                    row_label(ui, cols.name, name);
                    row_label(
                        ui,
                        cols.status,
                        RichText::new(result)
                            .size(13.5)
                            .color(tone(ui.ctx(), color)),
                    );
                    let mut target = row;
                    target.max.x = if backup {
                        cols.auto.left()
                    } else {
                        cols.expand.left()
                    };
                    let hit = ui
                        .interact(target, ui.id().with("choose"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(if ui.rect_contains_pointer(cols.status) {
                            q.last_error.as_deref().unwrap_or("HTTPS через VLESS")
                        } else if auto {
                            tr(ui.ctx(), "Участвует в автопереключении")
                        } else {
                            server.label()
                        });
                    if hit.clicked() {
                        if auto {
                            server.auto = !server.auto;
                            cmds.push(Command::Save);
                        } else {
                            if !primary {
                                s.config.primary = Some(server.id);
                                cmds.push(Command::Save);
                            }
                            if s.proxy_ready
                                && !s.desired
                                && !backup
                                && repeated_server_click(&hit, server.id)
                            {
                                cmds.push(home::connect_command(&s.config.settings));
                                *details = None;
                            }
                        }
                    }
                    let arrow = ui
                        .interact(cols.expand, ui.id().with("expand"), egui::Sense::click())
                        .on_hover_text(tr(ui.ctx(), "Подробности"))
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if arrow.clicked() {
                        *details = (Some(server.id) != *details).then_some(server.id);
                    }
                    let center = cols.expand.center();
                    let dy = if *details == Some(server.id) { -2. } else { 2. };
                    let stroke = egui::Stroke::new(
                        1.6_f32,
                        tone(ui.ctx(), if arrow.hovered() { ACCENT } else { MUTED }),
                    );
                    ui.painter().add(egui::Shape::line(
                        vec![
                            center + egui::vec2(-4., -dy),
                            center + egui::vec2(0., dy),
                            center + egui::vec2(4., -dy),
                        ],
                        stroke,
                    ));
                    if backup
                        && ui
                            .put(cols.auto, egui::Checkbox::without_text(&mut server.auto))
                            .on_hover_text(tr(ui.ctx(), "Участвует в автопереключении"))
                            .changed()
                    {
                        cmds.push(Command::Save);
                    }
                    if *details == Some(server.id) {
                        card(ui, SURFACE, |ui| {
                            ui.spacing_mut().item_spacing.y = 6.;
                            ui.label(format!(
                                "{}:{}  ·  {} / {} {}",
                                server.host,
                                server.port,
                                server.transport,
                                server.security,
                                server.flow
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
                                        RichText::new(tr(ui.ctx(), "Удалить"))
                                            .color(tone(ui.ctx(), ERROR)),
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
        });
}

fn unavailable_profiles(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
    let count = s.config.visible_unavailable().count();
    if count == 0 {
        return;
    }
    let mut remove = None;
    egui::CollapsingHeader::new(format!("Несовместимые профили ({count})"))
        .id_salt("unavailable-profiles")
        .show(ui, |ui| {
            for profile in s.config.visible_unavailable() {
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

fn update_controls(
    ui: &mut egui::Ui,
    c: &mut Settings,
    status: &mut crate::updates::Status,
    cmds: &mut Vec<Command>,
) {
    card(ui, SURFACE, |ui| {
        ui.label(
            RichText::new(tr(ui.ctx(), "Обновления клиента"))
                .size(18.)
                .strong(),
        );
        if ui
            .checkbox(
                &mut c.auto_updates,
                tr(ui.ctx(), "Скачивать новые релизы с GitHub"),
            )
            .changed()
        {
            if c.auto_updates && !status.busy {
                status.request = true;
            }
            cmds.push(Command::Save);
        }
    });
}

fn auto_preferences(ui: &mut egui::Ui, state: &mut State, cmds: &mut Vec<Command>) {
    use crate::geography::Strategy;
    let prefs = &mut state.config.settings.auto_options;
    let before = *prefs;
    let memory = &mut state.config.auto_memory;
    card(ui, SURFACE, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Автовыбор сервера"))
                    .size(17.)
                    .strong(),
            );
            if let Some(base) = &memory.anchor {
                muted(
                    ui,
                    format!("{} · {}", tr(ui.ctx(), "Исходная страна"), base.country),
                );
            }
        });
        ui.add_enabled_ui(!state.desired,|ui|{
            ui.horizontal_wrapped(|ui|{
                for strategy in [Strategy::Stable,Strategy::Balanced,Strategy::Speed]{
                    ui.selectable_value(&mut prefs.strategy,strategy,tr(ui.ctx(),strategy.label()));
                }
            });
            muted(ui,match prefs.strategy{
                Strategy::Stable=>"Сохраняет рабочий сервер при высоком пинге. При новом запуске пробует его первым.",
                Strategy::Balanced=>"При устойчивом росте задержки ищет более быстрый сервер поблизости.",
                Strategy::Speed=>"Выбирает по задержке. Без фиксации страны возможен переход в любую страну.",
            });
            ui.horizontal_wrapped(|ui|{
                ui.checkbox(&mut prefs.lock_country,tr(ui.ctx(),"Не менять страну подключения"));
                if !prefs.lock_country && prefs.strategy!=Strategy::Speed {
                    ui.checkbox(&mut prefs.allow_distant,tr(ui.ctx(),"Разрешить дальние страны"));
                }
            });
            if (memory.anchor.is_some() || memory.last.is_some()) && ui.small_button(tr(ui.ctx(),"Забыть сервер и страну")).clicked(){
                *memory=Default::default();
                cmds.push(Command::Save);
            }
        });
        if state.desired {
            muted(ui, "Чтобы изменить автовыбор, отключите VPN.");
        }
        if prefs.needs_location() {
            muted(ui,"IP.SB определяет страну по выходному IP через VPN. Провайдер может менять IP даже на одном сервере.");
            if prefs.lock_country && memory.anchor.is_none() {
                muted(
                    ui,
                    "Закрепится первая подтверждённая страна. Без проверки подключения не будет.",
                );
            } else if !prefs.lock_country && !prefs.allow_distant {
                muted(
                    ui,
                    "При сбое доступны исходная страна и страны с общей сухопутной границей.",
                );
            }
        }
    });
    if *prefs != before {
        cmds.push(Command::Save);
    }
}

fn settings(
    ui: &mut egui::Ui,
    state: &mut State,
    cmds: &mut Vec<Command>,
    setup: &mut chrome_setup::Setup,
) -> bool {
    page_title(ui, "Настройки", "");
    let go_home = setup.show(ui, state, cmds);
    for issue in &state.core_issues {
        ui.label(issue.as_str());
    }
    let c = &mut state.config.settings;
    card(ui, SURFACE, |ui| {
        if ui
            .checkbox(&mut c.hide_lte, tr(ui.ctx(), "Скрыть LTE"))
            .changed()
        {
            cmds.push(Command::Save);
        }
        muted(ui, "Убирает LTE из списков, проверок и автовыбора. Текущее подключение через LTE прервётся.");
        ui.horizontal(|ui| {
            ui.label(tr(ui.ctx(), "Интервал проверки пинга, с"));
            let edit = ui.add(egui::DragValue::new(&mut c.interval_secs).range(5..=3600));
            if edit.drag_stopped()
                || edit.lost_focus()
                || (edit.changed() && !edit.dragged() && !edit.has_focus())
            {
                cmds.push(Command::Save);
            }
        });
    });
    if ui.checkbox(&mut c.map_location, tr(ui.ctx(), "Показывать выход VPN на карте"))
        .on_hover_text(tr(ui.ctx(), "Город определяется через IP.SB по VPN. Проверки страны в режиме «Авто» работают отдельно."))
        .changed() {
        cmds.push(Command::Save);
    }
    auto_preferences(ui, state, cmds);
    let c = &mut state.config.settings;
    update_controls(ui, c, &mut state.updates, cmds);
    let appearance = (c.theme, c.language);
    card(ui, SURFACE, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(ui.ctx(), "Тема"));
            for (theme, label) in [
                (Theme::Dark, "Тёмная"),
                (Theme::Light, "Светлая"),
                (Theme::System, "Системная"),
            ] {
                ui.selectable_value(&mut c.theme, theme, tr(ui.ctx(), label));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(ui.ctx(), "Язык интерфейса"));
            ui.selectable_value(&mut c.language, Language::Russian, "Русский");
            ui.selectable_value(&mut c.language, Language::English, "English");
        });
    });
    if appearance != (c.theme, c.language) {
        cmds.push(Command::Save);
    }
    if !c.main_chrome {
        let old = (c.browser, c.launch_chrome);
        card(ui, SURFACE, |ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Отдельный браузер"))
                    .size(18.0)
                    .strong(),
            );
            egui::ComboBox::from_id_salt("browser")
                .selected_text(tr(ui.ctx(), c.browser.label()))
                .show_ui(ui, |ui| {
                    for browser in crate::chrome::Browser::ALL {
                        if ui
                            .selectable_value(
                                &mut c.browser,
                                browser,
                                tr(ui.ctx(), browser.label()),
                            )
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
            if ui
                .add(
                    egui::TextEdit::singleline(&mut c.chrome_path)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr(ui.ctx(), "Путь к EXE браузера")),
                )
                .lost_focus()
            {
                cmds.push(Command::Save);
            }
        });
        if old != (c.browser, c.launch_chrome) {
            cmds.push(Command::Save);
        }
    }
    egui::CollapsingHeader::new(RichText::new(tr(ui.ctx(), "Дополнительные настройки")).size(16.))
        .show(ui, |ui| {
            advanced_settings(ui, c, cmds);
        });
    go_home
}

fn advanced_settings(ui: &mut egui::Ui, c: &mut Settings, cmds: &mut Vec<Command>) {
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
            muted(ui, "sing-box отправляет имена VPN-серверов в doh.pub по HTTPS. Для этих серверов Xray отключён.");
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
    fn shield_is_convex_and_mirrored() {
        let center = egui::pos2(130., 85.);
        let points = shield_outline(center);
        let n = points.len();
        for (i, p) in points.iter().enumerate() {
            let other = points[(n - i) % n];
            assert!((other.x + p.x - 2. * center.x).abs() < 0.001 && p.y == other.y);
            let edge = points[(i + 1) % n] - *p;
            let next = points[(i + 2) % n] - points[(i + 1) % n];
            assert!(
                edge.length() > 0. && edge.x * next.y - edge.y * next.x >= -0.001,
                "corner {i}"
            );
        }
    }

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
                    let cols = ServerColumns::new(row, true);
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
                        &mut String::new(),
                    );
                    height = ui.min_size().y;
                });
            });
        });
        assert!((200.0..560.0).contains(&height), "list height {height}");
    }

    fn home_fixture(
        ctx: &egui::Context,
        mode: Mode,
        connected: bool,
    ) -> (App, mpsc::Receiver<Command>) {
        use std::sync::{Arc, Mutex};
        let mut cfg = Config {
            mode,
            ..Default::default()
        };
        let source = uuid::Uuid::new_v4();
        cfg.subscriptions.push(model::Subscription {
            id: source,
            name: "Test".into(),
            url: "https://example.test/".into(),
            last_attempt: 0,
            last_success: 0,
        });
        for name in ["DE   SMART-Германия", "NL   BRIDGE-Нидерланды"] {
            let mut profile = parse_link(
                "vless://00000000-0000-0000-0000-000000000001@example.com:443?security=tls",
            )
            .unwrap();
            profile.name = name.into();
            profile.source = Some(source);
            cfg.servers.push(profile);
        }
        let id = cfg.servers[0].id;
        cfg.primary = Some(id);
        let mut s = State::new(cfg);
        s.proxy_ready = true;
        if connected {
            s.current = Some(id);
            s.desired = true;
            s.last_switch = Some(model::now() - 66);
            s.quality
                .entry(id)
                .or_default()
                .record(Some(203.), model::now(), &s.config.settings);
        }
        let (tx, rx) = mpsc::channel(10);
        (App::with_context(ctx, Arc::new(Mutex::new(s)), tx), rx)
    }

    fn home_frame(
        app: &mut App,
        ctx: &egui::Context,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| app.render(ctx),
        )
    }

    fn text_rect(output: &egui::FullOutput, needle: &str) -> egui::Rect {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    // Wrapped links include leading blank space in galley.rect.
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {needle}"))
    }

    fn click(
        app: &mut App,
        ctx: &egui::Context,
        size: egui::Vec2,
        rect: egui::Rect,
    ) -> egui::FullOutput {
        let pos = rect.center();
        for pressed in [true, false] {
            let _ = home_frame(
                app,
                ctx,
                size,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        home_frame(app, ctx, size, vec![])
    }

    #[test]
    fn updates_can_be_disabled_and_requested_manually() {
        let size = egui::vec2(820., 840.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Settings;
        let settings = home_frame(&mut app, &ctx, size, vec![]);
        let settings = click(
            &mut app,
            &ctx,
            size,
            text_rect(&settings, "Скачивать новые релизы с GitHub"),
        );
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(!app.state.lock().unwrap().config.settings.auto_updates);
        click(
            &mut app,
            &ctx,
            size,
            text_rect(&settings, "Проверить сейчас"),
        );
        assert!(app.state.lock().unwrap().updates.request);
    }

    #[test]
    fn setup_waits_for_chrome_and_saves_once_without_an_extra_click() {
        let size = egui::vec2(480., 440.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Settings;
        let path = r"C:\Users\Имя пользователя\chrome-extension";
        let initial = ctx.run(Default::default(), |ctx| {
            app.chrome_setup.begin(ctx, Ok(Some(path.into())))
        });
        assert!(initial
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd,egui::OutputCommand::CopyText(text) if text==path)));
        let waiting = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&waiting, "Путь к папке скопирован");
        text_rect(&waiting, "В поле «Папка» нажмите Ctrl+V и «Выбор папки».");
        assert!(text_rect(&waiting, "Отменить").bottom() < size.y);
        assert!(rx.try_recv().is_err());
        {
            let mut s = app.state.lock().unwrap();
            assert!(!s.config.settings.main_chrome);
            crate::native::apply(
                &mut s,
                crate::native::Request::Sync {
                    applied_port: None,
                    extension_version: None,
                    scope: Default::default(),
                },
            );
        }
        let ready = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&ready, "Готово. Расширение на связи.");
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(app.state.lock().unwrap().config.settings.main_chrome);
        click(&mut app, &ctx, size, text_rect(&ready, "К подключению"));
        assert!(app.page == Page::Connection);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn cancelled_or_failed_setup_keeps_the_separate_browser() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Settings;
        app.chrome_setup
            .begin(&ctx, Err(anyhow::anyhow!("Google Chrome не найден")));
        let failed = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&failed, "Google Chrome не найден");
        app.chrome_setup = chrome_setup::Setup::Waiting {
            folder: Some("folder".into()),
            started: std::time::Instant::now() - std::time::Duration::from_secs(20),
        };
        let _ = home_frame(&mut app, &ctx, size, vec![]);
        let delayed = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&delayed, "Открыть страницу ещё раз");
        click(&mut app, &ctx, size, text_rect(&delayed, "Отменить"));
        assert!(matches!(app.chrome_setup, chrome_setup::Setup::Idle));
        app.state.lock().unwrap().extension_seen = Some((std::time::Instant::now(), false));
        let again = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&again, "Использовать основной Chrome");
        assert!(!app.state.lock().unwrap().config.settings.main_chrome);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn small_window_can_navigate_and_type_a_search_across_frames() {
        let ctx = egui::Context::default();
        let size = egui::vec2(480., 440.);
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        let home = home_frame(&mut app, &ctx, size, vec![]);
        let settings = click(&mut app, &ctx, size, text_rect(&home, "Настройки"));
        assert!(app.page == Page::Settings);
        text_rect(&settings, "Интервал проверки пинга, с");
        assert!(!settings.shapes.iter().any(
            |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Сетевое ядро и порты")
        ));
        let list = click(&mut app, &ctx, size, text_rect(&settings, "Главная"));
        click(&mut app, &ctx, size, text_rect(&list, "Поиск сервера"));
        for key in ["s", "m", "a", "r", "t"] {
            home_frame(&mut app, &ctx, size, vec![egui::Event::Text(key.into())]);
        }
        assert_eq!(app.search, "smart");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn search_filters_names_without_changing_server_choices() {
        let ctx = egui::Context::default();
        let size = egui::vec2(480., 440.);
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Connection;
        app.state.lock().unwrap().config.mode = Mode::Automatic;
        let primary = app.state.lock().unwrap().config.primary;
        app.search = "  НИДЕР  ".into();
        let results = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&results, "NL   BRIDGE-Нидерланды");
        assert!(!results
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("SMART"))));
        let all = click(&mut app, &ctx, size, text_rect(&results, "×"));
        text_rect(&all, "DE   SMART-Германия");
        assert_eq!(app.state.lock().unwrap().config.primary, primary);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn navigation_opens_every_page_without_an_overflow_menu() {
        for size in [egui::vec2(480., 440.), egui::vec2(820., 628.)] {
            let ctx = egui::Context::default();
            let (mut app, _rx) = home_fixture(&ctx, Mode::Manual, false);
            let mut frame = home_frame(&mut app, &ctx, size, vec![]);
            for page in [
                Page::Subscriptions,
                Page::Applications,
                Page::Sites,
                Page::Journal,
                Page::Settings,
                Page::Connection,
            ] {
                assert!(!frame
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Ещё")));
                let label = page.label(Language::Russian);
                frame = click(&mut app, &ctx, size, text_rect(&frame, label));
                assert!(app.page == page, "{label} {size:?}");
            }
            text_rect(&frame, "Подключить");
            text_rect(&frame, "Проверить все");
            text_rect(&frame, "NL   BRIDGE-Нидерланды");
        }
    }

    #[test]
    fn scrolling_the_server_list_keeps_connection_controls_visible() {
        for size in [egui::vec2(480., 440.), egui::vec2(820., 628.)] {
            let ctx = egui::Context::default();
            let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
            {
                let mut state = app.state.lock().unwrap();
                for n in 0..40 {
                    let mut row = state.config.servers[0].clone();
                    row.id = uuid::Uuid::new_v4();
                    row.name = format!("US {n:02}");
                    state.config.servers.push(row);
                }
            }
            let frame = home_frame(&mut app, &ctx, size, vec![]);
            let button = text_rect(&frame, "Подключить");
            let second = text_rect(&frame, "NL   BRIDGE-Нидерланды");
            let pointer = second.center();
            assert!(pointer.y < size.y - 35.);
            let mut moved = home_frame(&mut app, &ctx, size, vec![]);
            for _ in 0..5 {
                moved = home_frame(
                    &mut app,
                    &ctx,
                    size,
                    vec![
                        egui::Event::PointerMoved(pointer),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0., -15.),
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            assert_eq!(text_rect(&moved, "Подключить"), button);
            assert!(text_rect(&moved, "US 00").top() < second.top() + 28.);
            click(&mut app, &ctx, size, text_rect(&moved, "Проверить все"));
            assert!(matches!(rx.try_recv(), Ok(Command::CheckAll)));
        }
    }

    #[test]
    fn row_details_leave_selection_unchanged_and_double_click_connects() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        let frame = home_frame(&mut app, &ctx, size, vec![]);
        let row = text_rect(&frame, "NL   BRIDGE-Нидерланды");
        let primary = app.state.lock().unwrap().config.primary;
        let arrow = egui::Rect::from_center_size(
            egui::pos2(size.x - 40., row.center().y),
            egui::vec2(6., 6.),
        );
        let expanded = click(&mut app, &ctx, size, arrow);
        assert!(app.details.is_some());
        assert_eq!(app.state.lock().unwrap().config.primary, primary);
        let selected = click(
            &mut app,
            &ctx,
            size,
            text_rect(&expanded, "NL   BRIDGE-Нидерланды"),
        );
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(rx.try_recv().is_err());
        click(&mut app, &ctx, size, row);
        assert!(matches!(rx.try_recv(), Ok(Command::ConnectBrowser)));
        text_rect(&selected, "Проверить все");
    }

    #[test]
    fn auto_row_toggles_permission_without_changing_primary() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Automatic, false);
        let frame = home_frame(&mut app, &ctx, size, vec![]);
        let row = text_rect(&frame, "NL   BRIDGE-Нидерланды");
        let blank =
            egui::Rect::from_center_size(egui::pos2(560., row.center().y), egui::vec2(4., 4.));
        click(&mut app, &ctx, size, blank);
        let s = app.state.lock().unwrap();
        assert_eq!(s.config.primary, Some(s.config.servers[0].id));
        assert!(s.config.servers[1].auto);
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn main_profile_uses_connect_without_opening_a_window() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Settings;
        let settings = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&settings, "Настроить Chrome");
        app.state.lock().unwrap().extension_seen = Some((std::time::Instant::now(), false));
        let linked = home_frame(&mut app, &ctx, size, vec![]);
        click(
            &mut app,
            &ctx,
            size,
            text_rect(&linked, "Использовать основной Chrome"),
        );
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        app.page = Page::Connection;
        let frame = home_frame(&mut app, &ctx, size, vec![]);
        click(&mut app, &ctx, size, text_rect(&frame, "Подключить"));
        assert!(matches!(rx.try_recv(), Ok(Command::Connect)));
    }

    #[test]
    fn home_can_pick_a_manual_server_without_leaving_the_page() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        let mut frame = home_frame(&mut app, &ctx, size, vec![]);
        for label in ["NL   BRIDGE-Нидерланды", "Подключить"] {
            frame = click(&mut app, &ctx, size, text_rect(&frame, label));
        }
        let s = app.state.lock().unwrap();
        assert_eq!(s.config.primary, Some(s.config.servers[1].id));
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(matches!(rx.try_recv(), Ok(Command::ConnectBrowser)));
    }

    #[test]
    fn version_and_update_stay_at_bottom_left_on_every_page() {
        for size in [egui::vec2(480., 440.), egui::vec2(960., 720.)] {
            let ctx = egui::Context::default();
            let (mut app, _rx) = home_fixture(&ctx, Mode::Manual, false);
            for page in [
                Page::Connection,
                Page::Subscriptions,
                Page::Applications,
                Page::Sites,
                Page::Settings,
                Page::Journal,
            ] {
                app.page = page;
                {
                    let mut s = app.state.lock().unwrap();
                    s.updates.ready = Some(crate::updates::fixture());
                    s.traffic.vpn.download = 1_000_000_000.;
                    s.traffic.vpn.upload = 1_000_000_000.;
                }
                let frame = home_frame(&mut app, &ctx, size, vec![]);
                let version = text_rect(&frame, concat!("v", env!("CARGO_PKG_VERSION")));
                let install = text_rect(&frame, "Обновить");
                assert!(version.left() < 25. && version.top() > size.y - 45.);
                assert!(version.right() < install.left() && install.right() < size.x / 2.);
                let rates: Vec<_> = frame
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text().contains("МиБ/с") => {
                            Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                        }
                        _ => None,
                    })
                    .collect();
                assert_eq!(rates.len(), 2);
                for rate in rates {
                    assert!(
                        rate.left() > install.right()
                            && rate.right() < size.x
                            && rate.top() > size.y - 45.
                    );
                }
            }
        }
    }

    #[test]
    fn update_prompt_and_subscription_actions_are_separate_and_fit() {
        for size in [
            egui::vec2(480., 440.),
            egui::vec2(640., 500.),
            egui::vec2(820., 628.),
        ] {
            let ctx = egui::Context::default();
            let (mut app, mut rx) = home_fixture(&ctx, Mode::Automatic, true);
            app.state.lock().unwrap().updates.ready = Some(crate::updates::fixture());
            let frame = home_frame(&mut app, &ctx, size, vec![]);
            let install = text_rect(&frame, "Обновить");
            let info = text_rect(&frame, "Подробности");
            let refresh = text_rect(&frame, "Обновить подписку");
            let check = text_rect(&frame, "Проверить все");
            assert!(info.bottom() < refresh.top() && refresh.bottom() < install.top());
            assert!(install.right() < size.x / 2. && install.bottom() <= size.y);
            assert!(
                refresh.right() < check.left()
                    && check.right() < size.x
                    && check.bottom() < size.y - 30.
            );
            let _ = click(&mut app, &ctx, size, install);
            let state = app.state.lock().unwrap();
            assert!(state.updates.install && state.updates.busy);
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn connected_home_shows_vpn_speed_and_keeps_technical_details_closed() {
        let size = egui::vec2(480., 440.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Automatic, true);
        let mut frame = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&frame, "VPN подключён");
        for label in ["Через VPN", "Приём  0 Б/с", "Отдача  0 Б/с"] {
            text_rect(&frame, label);
        }
        assert!(!frame.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if ["Напрямую","Проверить IP","SOCKS5"].iter().any(|v|t.galley.text().contains(v)))));
        for label in ["Обновить подписку", "Отключить"] {
            frame = click(&mut app, &ctx, size, text_rect(&frame, label));
        }
        assert!(matches!(
            rx.try_recv(),
            Ok(Command::UpdateSubscriptions(Some(_)))
        ));
        assert!(matches!(rx.try_recv(), Ok(Command::Disconnect)));
    }

    #[test]
    fn home_fits_and_auto_requires_explicit_consent() {
        for size in [egui::vec2(480., 440.), egui::vec2(820., 628.)] {
            let ctx = egui::Context::default();
            let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
            let mut frame = home_frame(&mut app, &ctx, size, vec![]);
            for label in ["Авто", "Разрешить все для авто", "Подключить"]
            {
                let rect = text_rect(&frame, label);
                assert!(
                    rect.right() < size.x && rect.bottom() < size.y - 30.,
                    "{label} {rect:?}"
                );
                frame = click(&mut app, &ctx, size, rect);
                if label == "Авто" {
                    assert!(app
                        .state
                        .lock()
                        .unwrap()
                        .config
                        .servers
                        .iter()
                        .all(|v| !v.auto));
                }
            }
            assert!(app
                .state
                .lock()
                .unwrap()
                .config
                .servers
                .iter()
                .all(|v| v.auto));
            assert!(matches!(rx.try_recv(), Ok(Command::Save)));
            assert!(matches!(rx.try_recv(), Ok(Command::Save)));
            assert!(matches!(rx.try_recv(), Ok(Command::ConnectBrowser)));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn hide_lte_from_settings_filters_lists_and_bulk_opt_in() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Automatic, false);
        app.state.lock().unwrap().config.servers[0].name = "DE #23 LTE".into();
        app.page = Page::Settings;
        let settings = home_frame(&mut app, &ctx, size, vec![]);
        click(&mut app, &ctx, size, text_rect(&settings, "Скрыть LTE"));
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(app.state.lock().unwrap().config.settings.hide_lte);
        app.page = Page::Connection;
        let list = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&list, "NL   BRIDGE-Нидерланды");
        assert!(!list
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("LTE"))));
        app.page = Page::Connection;
        let home = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&home, "Разрешено серверов 0 / 1");
        click(
            &mut app,
            &ctx,
            size,
            text_rect(&home, "Разрешить все для авто"),
        );
        let mut s = app.state.lock().unwrap();
        assert!(!s.config.servers[0].auto && s.config.servers[1].auto);
        s.config.mode = Mode::Manual;
        drop(s);
        let manual = home_frame(&mut app, &ctx, size, vec![]);
        assert!(!manual
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("LTE"))));
        text_rect(&manual, "Выбрать сервер");
    }
    #[test]
    fn map_follows_only_the_confirmed_exit_in_every_mode() {
        for mode in [Mode::Manual, Mode::Automatic, Mode::Backup] {
            let ctx = egui::Context::default();
            let (mut app, _rx) = home_fixture(&ctx, mode, true);
            let render = |app: &mut App, time| {
                ctx.run(
                    egui::RawInput {
                        time: Some(time),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(960., 720.),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.render(ctx),
                )
            };
            let has = |frame: &egui::FullOutput, name: &str| {
                frame
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==name))
            };
            {
                let mut s = app.state.lock().unwrap();
                let id = s.current.unwrap();
                s.quality.get_mut(&id).unwrap().map_exit=crate::geography::parse(br#"{"ip":"203.0.113.1","country_code":"NL","city":"Amsterdam","longitude":4.90,"latitude":52.37}"#);
                s.status = "Проверка соединения браузера…".into();
            }
            render(&mut app, 0.);
            assert!(!has(&render(&mut app, 2.), "Амстердам"));
            app.state.lock().unwrap().status = "Подключено".into();
            render(&mut app, 3.);
            let connected = render(&mut app, 5.);
            assert!(has(&connected, "Амстердам"));
            assert!((text_rect(&connected, "Отключить").center().x - 480.).abs() < 25.);
            {
                let mut s = app.state.lock().unwrap();
                let id = s.config.servers[1].id;
                s.current = Some(id);
                let q = s.quality.entry(id).or_default();
                q.current_ms = Some(102.);
                q.map_exit=crate::geography::parse(br#"{"ip":"203.0.113.2","country_code":"JP","city":"Tokyo","longitude":139.69,"latitude":35.68}"#);
            }
            assert!(!has(&render(&mut app, 6.), "Амстердам"));
            assert!(has(&render(&mut app, 8.), "Токио"));
            // A Chrome connection completed behind another page. On return
            // replay the flight even when the last exit had the same location.
            app.page = Page::Settings;
            {
                let mut s = app.state.lock().unwrap();
                s.desired = false;
                s.config.servers[1].auto = true;
                s.config.primary = s.current;
                let connect = crate::native::Request::Connect {};
                let (_, _, action) = crate::native::dispatch(&mut s, connect, true);
                assert!(matches!(action, Some(Command::Connect)));
                assert!(s.panel_map && !s.show_window);
                s.desired = true;
                s.extension_seen = Some((std::time::Instant::now(), true));
            }
            assert!(!has(&render(&mut app, 8.1), "Токио"));
            assert!(app.page == Page::Connection);
            assert!(has(&render(&mut app, 10.), "Токио"));
            app.state.lock().unwrap().extension_seen = None;
            assert!(!has(&render(&mut app, 11.), "Токио"));
            {
                let mut s = app.state.lock().unwrap();
                s.extension_seen = Some((std::time::Instant::now(), true));
                s.config.settings.map_location = false;
            }
            assert!(!has(&render(&mut app, 12.), "Токио"));
        }
    }
}
