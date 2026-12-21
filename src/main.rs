#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#[cfg(windows)]
mod tray;
use std::sync::{Arc, Mutex};
use vless_chrome_client::{config, failover, model::State, protocol, ui, updates};
fn start(background: bool) -> anyhow::Result<()> {
    let dir = config::data_dir()?;
    let args: Vec<_> = std::env::args_os().collect();
    let rollback = args.get(1).is_some_and(|s| s == "--rollback");
    let start_id = if rollback || args.get(1).is_some_and(|s| s == "--updated") {
        args.get(2)
            .and_then(|id| id.to_str())
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
    } else {
        None
    };
    if start_id.is_none() && updates::replacing(&dir) {
        return Ok(());
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("instance.lock"))?;
    if fs2::FileExt::try_lock_exclusive(&lock).is_err() {
        #[cfg(windows)]
        if !background && vless_chrome_client::native::windows::open_existing(&dir).is_ok() {
            return Ok(());
        }
        anyhow::bail!("Другой экземпляр клиента уже запущен");
    }
    let mut initial = State::new(config::load(&dir)?);
    initial.background = background;
    if start_id.is_some() {
        updates::restarted(&mut initial, rollback);
    }
    if !background {
        match vless_chrome_client::chrome::refresh_main(&dir) {
            Ok(changed) => initial.reload_extension = changed,
            Err(_) => initial.event("Откройте настройки и повторите настройку Chrome"),
        }
    }
    let state = Arc::new(Mutex::new(initial));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let (tx, rx) = tokio::sync::mpsc::channel(64);
    #[cfg(windows)]
    let native = {
        let state = state.clone();
        let dir = dir.clone();
        let tx = tx.clone();
        rt.spawn(async move {
            if vless_chrome_client::native::windows::serve(dir, tx)
                .await
                .is_err()
            {
                state
                    .lock()
                    .unwrap()
                    .event("Сбой локального канала расширения");
            }
        })
    };
    let updater = rt.spawn(vless_chrome_client::updates::run(
        state.clone(),
        dir.clone(),
    ));
    let worker = rt.spawn(failover::run(
        state.clone(),
        rx,
        dir.clone(),
        protocol::executable()?,
    ));
    if start_id.is_some() && args.get(3).is_some_and(|s| s == "--resume") {
        let _ = tx.try_send(failover::Command::Resume);
    }
    #[cfg(windows)]
    let tray = tray::Tray::start(state.clone());
    let mut show = !background;
    if background {
        let started = std::time::Instant::now();
        while !worker.is_finished() {
            {
                let mut s = state.lock().unwrap();
                if s.show_window {
                    s.background = false;
                    show = true;
                    break;
                }
                if s.background_idle(started) {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    let app_tx = tx.clone();
    let app_state = state.clone();
    let result = if show {
        let png = include_bytes!("../extension/icon128.png");
        let logo = image::load_from_memory(png)?.into_rgba8();
        let icon = eframe::egui::IconData {
            width: logo.width(),
            height: logo.height(),
            rgba: logo.into_raw(),
        };
        eframe::run_native(
            concat!("Onyx VPN ", env!("CARGO_PKG_VERSION")),
            eframe::NativeOptions {
                viewport: eframe::egui::ViewportBuilder::default()
                    .with_icon(icon)
                    .with_inner_size([960.0, 720.0])
                    .with_min_inner_size([480.0, 440.0]),
                ..Default::default()
            },
            Box::new(move |cc| {
                let app = ui::App::new(cc, app_state, app_tx);
                if let Some(id) = start_id.filter(|_| !rollback) {
                    let receipt = dir.join("updates").join(format!("{}.started", id.simple()));
                    let temp = receipt.with_extension("starting");
                    std::fs::write(&temp, env!("CARGO_PKG_VERSION"))?;
                    std::fs::rename(temp, receipt)?;
                }
                Ok(Box::new(app))
            }),
        )
    } else {
        Ok(())
    };
    #[cfg(windows)]
    if let Some(tray) = tray {
        tray.stop();
    }
    let resume = state.lock().unwrap().desired;
    rt.block_on(async {
        updater.abort();
        let _ = tx.send(failover::Command::Shutdown).await;
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), worker).await;
        #[cfg(windows)]
        let _ = tokio::time::timeout(std::time::Duration::from_secs(1), native).await;
    });
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    if result.is_ok() {
        updates::finish(&state, resume)?;
    }
    drop(lock);
    result.map_err(|_| anyhow::anyhow!("Не удалось открыть графическое окно"))
}
fn main() {
    let background = std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--background");
    if let Err(e) = start(background) {
        if background {
            std::process::exit(1);
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
            let text: Vec<u16> = e.to_string().encode_utf16().chain(Some(0)).collect();
            let title: Vec<u16> = "Onyx VPN".encode_utf16().chain(Some(0)).collect();
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    text.as_ptr(),
                    title.as_ptr(),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
        #[cfg(not(windows))]
        eprintln!("{e}");
    }
}
