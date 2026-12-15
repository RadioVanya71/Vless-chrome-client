#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use std::sync::{Arc, Mutex};
use vless_chrome_client::{config, failover, model::State, protocol, ui};
fn start(background: bool) -> anyhow::Result<()> {
    let dir = config::data_dir()?;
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
    if !background && vless_chrome_client::chrome::refresh_main(&dir).is_err() {
        initial.event("Откройте настройки и повторите настройку Chrome");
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
        dir,
        protocol::executable()?,
    ));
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
    let result = if show {
        eframe::run_native(
            concat!("VLESS Chrome Client ", env!("CARGO_PKG_VERSION")),
            eframe::NativeOptions {
                viewport: eframe::egui::ViewportBuilder::default()
                    .with_inner_size([820.0, 628.0])
                    .with_min_inner_size([480.0, 440.0]),
                ..Default::default()
            },
            Box::new(move |cc| Ok(Box::new(ui::App::new(cc, state, app_tx)))),
        )
    } else {
        Ok(())
    };
    rt.block_on(async {
        updater.abort();
        let _ = tx.send(failover::Command::Shutdown).await;
        let _ = tokio::time::timeout(std::time::Duration::from_secs(10), worker).await;
        #[cfg(windows)]
        let _ = tokio::time::timeout(std::time::Duration::from_secs(1), native).await;
    });
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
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
            let title: Vec<u16> = "VLESS Chrome Client"
                .encode_utf16()
                .chain(Some(0))
                .collect();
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
