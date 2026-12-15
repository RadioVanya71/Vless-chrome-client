//! Windows DPAPI CurrentUser; no plaintext fallback.
use crate::model::Config;
use anyhow::{ensure, Result};
use std::path::{Path, PathBuf};
use zeroize::Zeroize;
pub fn data_dir() -> Result<PathBuf> {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA");
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_STATE_HOME").or_else(|| {
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/state").into_os_string())
    });
    let dir = PathBuf::from(base.ok_or_else(|| anyhow::anyhow!("Нет пользовательского каталога"))?)
        .join("VlessChromeClient");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
pub fn load(dir: &Path) -> Result<Config> {
    let path = dir.join("config.dpapi");
    if !path.exists() {
        return Ok(Config::default());
    }
    ensure!(
        std::fs::metadata(&path)?.len() <= 8 * 1024 * 1024,
        "Конфигурация слишком большая"
    );
    let bytes = std::fs::read(path)?;
    let mut clear = protect(&bytes, false)?;
    let result = serde_json::from_slice::<Config>(&clear);
    clear.zeroize();
    let mut c = result.map_err(|_| anyhow::anyhow!("Повреждена конфигурация"))?;
    ensure!(c.version == 1, "Неизвестная версия настроек");
    c.settings.normalize();
    crate::routing::normalize_rules(&mut c.rules)?;
    crate::subscription::normalize_saved_profiles(&mut c);
    Ok(c)
}
pub fn save(dir: &Path, c: &Config) -> Result<()> {
    let mut clear = serde_json::to_vec(c)?;
    let result = save_protected(&dir.join("config.dpapi"), &clear);
    clear.zeroize();
    result
}

pub(crate) fn save_protected(path: &Path, data: &[u8]) -> Result<()> {
    let encrypted = protect(data, true)?;
    let temp = path.with_extension("dpapi.tmp");
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temp)?;
    f.write_all(&encrypted)?;
    f.sync_all()?;
    drop(f);
    atomic_replace(&temp, path)
}
#[cfg(windows)]
pub(crate) fn atomic_replace(from: &Path, to: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let a: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let b: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    ensure!(
        unsafe {
            MoveFileExW(
                a.as_ptr(),
                b.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } != 0,
        "Не удалось сохранить настройки"
    );
    Ok(())
}
#[cfg(not(windows))]
pub(crate) fn atomic_replace(from: &Path, to: &Path) -> Result<()> {
    std::fs::rename(from, to)?;
    Ok(())
}
#[cfg(not(windows))]
pub(crate) fn protect(_bytes: &[u8], _encrypt: bool) -> Result<Vec<u8>> {
    anyhow::bail!("DPAPI доступен только в Windows; plaintext fallback запрещён")
}
#[cfg(windows)]
pub(crate) fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    ensure!(bytes.len() <= u32::MAX as usize, "Слишком много данных");
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        ensure!(ok != 0, "DPAPI: не удалось обработать настройки");
        let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize).zeroize();
        LocalFree(out.pbData as _);
        Ok(data)
    }
}
#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn dpapi_roundtrip() {
        let bytes = b"test-secret";
        let encrypted = protect(bytes, true).unwrap();
        assert!(!encrypted.windows(bytes.len()).any(|w| w == bytes));
        assert_eq!(protect(&encrypted, false).unwrap(), bytes);
    }
}
