fn main() {
    #[cfg(windows)]
    if vless_chrome_client::native::windows::host().is_ok() {
        return;
    }
    std::process::exit(1);
}
