use super::*;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

pub(super) fn reload_notice(ui: &mut egui::Ui, state: &mut State) {
    let text = if state.desired {
        "После отключения VPN перезагрузите расширение Onyx VPN в Chrome."
    } else {
        "Перезагрузите расширение Onyx VPN в режиме разработчика Chrome."
    };
    ui.horizontal_wrapped(|ui| {
        ui.colored_label(tone(ui.ctx(), WARN), tr(ui.ctx(), text));
        let button = egui::Button::new(tr(ui.ctx(), "Открыть расширения"));
        let open = ui.add_enabled(!state.desired, button).clicked();
        if open && crate::chrome::open_extensions().is_err() {
            ui.ctx().copy_text("chrome://extensions/".into());
            state.event("Откройте chrome://extensions/ в Chrome");
        }
        if ui.link(tr(ui.ctx(), "Скрыть")).clicked() {
            state.reload_extension = false;
        }
    });
}

#[derive(Default)]
pub(super) enum Setup {
    #[default]
    Idle,
    Waiting {
        folder: Option<PathBuf>,
        started: Instant,
    },
    Error(String),
}

impl Setup {
    pub(super) fn begin(&mut self, ctx: &egui::Context, result: anyhow::Result<Option<PathBuf>>) {
        *self = match result {
            Ok(folder) => {
                if let Some(path) = &folder {
                    ctx.copy_text(path.display().to_string());
                }
                Self::Waiting {
                    folder,
                    started: Instant::now(),
                }
            }
            Err(error) => Self::Error(error.to_string()),
        }
    }

    // Only a live native message completes setup, even if the user has
    // navigated away. A working default window remains available until then.
    pub(super) fn observe(&mut self, state: &mut State, cmds: &mut Vec<Command>) {
        if state.extension_status().is_none() {
            return;
        }
        if matches!(self, Self::Waiting { .. }) && !state.config.settings.main_chrome {
            state.config.settings.main_chrome = true;
            cmds.push(Command::Save);
        }
        *self = Self::Idle;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut State,
        cmds: &mut Vec<Command>,
    ) -> bool {
        let linked = state.extension_status().is_some();
        let enabled = &mut state.config.settings.main_chrome;
        let mut go_home = false;
        card(ui, HERO, |ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Основной Chrome"))
                    .strong()
                    .size(18.),
            );
            if linked {
                if *enabled {
                    ui.colored_label(
                        tone(ui.ctx(), GOOD),
                        tr(ui.ctx(), "Готово. Расширение на связи."),
                    );
                    muted(
                        ui,
                        "Откройте расширение Onyx VPN в Chrome. Подключиться можно прямо в браузере.",
                    );
                    ui.horizontal_wrapped(|ui| {
                        go_home = ui.add(action(ui, "К подключению")).clicked();
                        if ui.link(tr(ui.ctx(), "Вернуть отдельное окно")).clicked()
                        {
                            *enabled = false;
                            cmds.push(Command::Save);
                        }
                    });
                } else {
                    muted(
                        ui,
                        "Расширение уже установлено. Сейчас VPN открывается в отдельном окне.",
                    );
                    if ui.add(action(ui, "Использовать основной Chrome")).clicked()
                    {
                        *enabled = true;
                        cmds.push(Command::Save);
                    }
                }
                return;
            }

            if let Self::Waiting { folder, started } = self {
                if let Some(path) = folder {
                    ui.colored_label(
                        tone(ui.ctx(), GOOD),
                        tr(ui.ctx(), "Путь к папке скопирован"),
                    );
                    for (n, label) in [
                        ("1", "В Chrome справа вверху включите «Режим разработчика»."),
                        ("2", "Нажмите «Загрузить распакованное расширение»."),
                        ("3", "В поле «Папка» нажмите Ctrl+V и «Выбор папки»."),
                    ] {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new(n).strong().color(tone(ui.ctx(), ACCENT)));
                            ui.label(tr(ui.ctx(), label));
                        });
                    }
                    if ui.link(tr(ui.ctx(), "Скопировать путь ещё раз")).clicked()
                    {
                        ui.ctx().copy_text(path.display().to_string());
                    }
                } else {
                    muted(ui, "Подтвердите установку в Chrome Web Store. Оставьте основной Chrome открытым.");
                }
                let delayed = started.elapsed() >= Duration::from_secs(15);
                ui.horizontal_wrapped(|ui| {
                    ui.spinner();
                    muted(ui, "Ждём ответа расширения…");
                    if ui.link(tr(ui.ctx(), "Отменить")).clicked() {
                        *self = Self::Idle;
                    }
                });
                if delayed && matches!(self, Self::Waiting { .. }) {
                    muted(ui, "Уже установили? На странице chrome://extensions включите Onyx VPN или нажмите кнопку обновления на его карточке.");
                    if ui
                        .button(tr(ui.ctx(), "Открыть страницу ещё раз"))
                        .clicked()
                    {
                        self.begin(ui.ctx(), crate::chrome::setup_main());
                    }
                }
                return;
            }
            if let Self::Error(error) = self {
                ui.colored_label(tone(ui.ctx(), ERROR), tr(ui.ctx(), error));
            } else if *enabled {
                muted(ui, "Откройте основной Chrome. Если расширение уже установлено, оно подключится само.");
            } else {
                muted(ui, "Используйте обычное окно Chrome со своими аккаунтами.");
            }
            if crate::native::store_id().is_none() {
                muted(ui, "Откроем страницу расширений и скопируем путь к папке.");
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(action(
                        ui,
                        if *enabled {
                            "Настроить заново"
                        } else {
                            "Настроить Chrome"
                        },
                    ))
                    .clicked()
                {
                    self.begin(ui.ctx(), crate::chrome::setup_main());
                }
                if *enabled && ui.link(tr(ui.ctx(), "Вернуть отдельное окно")).clicked()
                {
                    *enabled = false;
                    *self = Self::Idle;
                    cmds.push(Command::Save);
                }
            });
        });
        go_home
    }
}
