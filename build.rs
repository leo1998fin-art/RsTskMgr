use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.rc");

    #[cfg(target_os = "windows")]
    {
        // Always request Administrator (UAC) automatically on startup
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'"
        );

        // Embed app.ico into the executable using Windows SDK rc.exe
        let out_dir = std::env::var("OUT_DIR").unwrap();
        let res_path = format!("{out_dir}\\app.res");
        let status = Command::new("rc.exe")
            .args(["/nologo", "/fo", &res_path, "assets/app.rc"])
            .status();

        let compiled = match status {
            Ok(s) if s.success() => true,
            _ => {
                // Try locating rc.exe inside Windows Kits
                if let Some(rc) = find_rc_exe() {
                    Command::new(rc)
                        .args(["/nologo", "/fo", &res_path, "assets/app.rc"])
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false)
                } else {
                    false
                }
            }
        };
        if compiled {
            println!("cargo:rustc-link-arg-bins={res_path}");
        }
    }
}

#[cfg(target_os = "windows")]
fn find_rc_exe() -> Option<String> {
    let kits = r"C:\Program Files (x86)\Windows Kits\10\bin";
    let rd = std::fs::read_dir(kits).ok()?;
    let mut versions: Vec<std::path::PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();
    for v in versions {
        let p = v.join("x64").join("rc.exe");
        if p.exists() {
            return Some(p.to_string_lossy().to_string());
        }
    }
    None
}
