fn main() {
    #[cfg(target_os = "macos")]
    {
        for prefix in ["/opt/homebrew/opt/z3", "/usr/local/opt/z3"] {
            let lib_dir = format!("{prefix}/lib");
            if std::path::Path::new(&lib_dir).exists() {
                println!("cargo:rustc-link-search=native={lib_dir}");
                println!("cargo:rustc-link-arg=-Wl,-rpath,{lib_dir}");
                break;
            }
        }
    }

    tauri_build::build()
}
