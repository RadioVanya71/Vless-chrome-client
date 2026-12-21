fn main() {
    println!("cargo:rerun-if-env-changed=ONYX_RESOURCE_DIR");
    if let Some(dir) = std::env::var_os("ONYX_RESOURCE_DIR") {
        for bin in ["vless-chrome-client", "vless-native-host"] {
            let resource = std::path::Path::new(&dir).join(format!("{bin}.res"));
            println!("cargo:rerun-if-changed={}", resource.display());
            println!("cargo:rustc-link-arg-bin={bin}={}", resource.display());
        }
    }
}
