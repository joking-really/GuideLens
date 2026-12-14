fn main() {
    tauri_build::build();

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    if target_os == "windows" && target_env == "msvc" {
        println!(
            "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    } else if target_os == "windows" && target_env == "gnu" {
        if let Ok(out_dir) = std::env::var("OUT_DIR") {
            let out = std::path::PathBuf::from(out_dir);
            let res = out.join("libresource.a");
            if res.exists() {
                build_gnu_test_manifest_archive(&out, &res);
            }
        }
    }
}

fn build_gnu_test_manifest_archive(out: &std::path::Path, res: &std::path::Path) {
    let gcc_str = std::env::var("CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER")
        .unwrap_or_else(|_| "gcc".to_string());
    let gcc_path = std::path::PathBuf::from(&gcc_str);
    let bin_dir = gcc_path.parent().filter(|p| !p.as_os_str().is_empty());

    let tool_path = |name: &str| -> std::path::PathBuf {
        if let Some(dir) = bin_dir {
            let candidate = dir.join(format!("{name}.exe"));
            if candidate.exists() {
                return candidate;
            }
        }
        std::path::PathBuf::from(name)
    };

    let ld = tool_path("ld");
    let ar = tool_path("ar");

    let mut path_env = std::env::var_os("PATH").unwrap_or_default();
    if let Some(dir) = bin_dir {
        let mut paths = vec![dir.to_path_buf()];
        paths.extend(std::env::split_paths(&path_env));
        if let Ok(joined) = std::env::join_paths(paths) {
            path_env = joined;
        }
    }

    let anchor_c = out.join("win_test_manifest_anchor.c");
    let anchor_o = out.join("win_test_manifest_anchor.o");
    let combined_o = out.join("win_test_manifest_combined.o");
    let archive_a = out.join("libguidelens_test_manifest.a");

    if std::fs::write(&anchor_c, "void guidelens_win_test_manifest_anchor(void) {}\n").is_err() {
        return;
    }

    let ok_cc = std::process::Command::new(&gcc_path)
        .env("PATH", &path_env)
        .args(["-c"])
        .arg(&anchor_c)
        .arg("-o")
        .arg(&anchor_o)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok_cc {
        return;
    }

    let ok_ld = std::process::Command::new(&ld)
        .env("PATH", &path_env)
        .arg("-r")
        .arg(&anchor_o)
        .arg(res)
        .arg("-o")
        .arg(&combined_o)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok_ld {
        return;
    }

    let _ = std::fs::remove_file(&archive_a);
    let ok_ar = std::process::Command::new(&ar)
        .env("PATH", &path_env)
        .arg("rcs")
        .arg(&archive_a)
        .arg(&combined_o)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok_ar {
        println!("cargo:rustc-link-search=native={}", out.display());
    }
}
