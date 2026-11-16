fn main() {
    #[cfg(target_os = "windows")]
    {
        use std::path::Path;
        use std::process::Command;

        let ico_path = Path::new("public/icon.ico");
        if ico_path.exists() {
            println!("cargo:rerun-if-changed=public/icon.ico");
            if let Ok(out_dir) = std::env::var("OUT_DIR") {
                let rc_file = Path::new(&out_dir).join("aqro.rc");
                let res_obj = Path::new(&out_dir).join("aqro_icon.o");
                let resolved = ico_path
                    .canonicalize()
                    .unwrap_or_else(|_| ico_path.to_path_buf())
                    .to_string_lossy()
                    .replace('\\', "/");
                let escaped_ico = resolved.trim_start_matches("//?/");
                if !escaped_ico.contains('"') && !escaped_ico.contains('\n') && !escaped_ico.contains('\r') {
                    let rc_content = format!("1 ICON \"{escaped_ico}\"\n");
                    if std::fs::write(&rc_file, rc_content).is_ok() {
                        let status = Command::new("windres")
                            .arg(&rc_file)
                            .arg("-O")
                            .arg("coff")
                            .arg("-o")
                            .arg(&res_obj)
                            .status();
                        if status.map(|s| s.success()).unwrap_or(false) {
                            println!("cargo:rustc-link-arg-bins={}", res_obj.display());
                        }
                    }
                }
            }
        }
    }
}
