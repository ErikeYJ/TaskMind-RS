use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc(target_arch: &str) -> Option<PathBuf> {
    if let Ok(rc) = env::var("RC_EXE") {
        let path = PathBuf::from(rc);
        if path.is_file() {
            return Some(path);
        }
    }
    let arch = match target_arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => return None,
    };
    let kits_root = env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"));
    let bin_dir = kits_root.join("Windows Kits").join("10").join("bin");
    let mut versions: Vec<PathBuf> = fs::read_dir(&bin_dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        .collect();
    versions.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    for version in versions {
        let candidate = version.join(arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../resources/icon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let icon = fs::canonicalize(manifest_dir.join("../../resources/icon.ico"))
        .unwrap_or_else(|_| manifest_dir.join("../../resources/icon.ico"));
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let numbers: Vec<u32> = version
        .split('.')
        .take(3)
        .map(|part| part.parse::<u32>().unwrap_or(0))
        .collect();
    let file_version_numbers = format!(
        "{},{},{},0",
        numbers.first().copied().unwrap_or(0),
        numbers.get(1).copied().unwrap_or(0),
        numbers.get(2).copied().unwrap_or(0)
    );
    let icon_for_rc = icon.to_string_lossy().replace('\\', "\\\\");
    let rc_path = out_dir.join("taskmind.rc");
    let rc_content = format!(
        "1 ICON \"{icon_for_rc}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION {file_version_numbers}\n\
         PRODUCTVERSION {file_version_numbers}\n\
         FILEFLAGSMASK 0x3fL\n\
         FILEFLAGS 0x0L\n\
         FILEOS 0x40004L\n\
         FILETYPE 0x1L\n\
         FILESUBTYPE 0x0L\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904b0\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"TaskMind\"\n\
               VALUE \"FileDescription\", \"TaskMind\"\n\
               VALUE \"FileVersion\", \"{version}\"\n\
               VALUE \"InternalName\", \"TaskMind\"\n\
               VALUE \"LegalCopyright\", \"Copyright (C) 2026 TaskMind\"\n\
               VALUE \"OriginalFilename\", \"TaskMind.exe\"\n\
               VALUE \"ProductName\", \"TaskMind\"\n\
               VALUE \"ProductVersion\", \"{version}\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x409, 1200\n\
           END\n\
         END\n"
    );
    fs::write(&rc_path, rc_content).expect("write taskmind.rc");

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let rc_exe = find_rc(&target_arch).unwrap_or_else(|| {
        panic!("rc.exe not found for Windows resource embedding (looked in Windows Kits 10)");
    });
    let res_path = out_dir.join("taskmind.res");
    let output = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .output()
        .unwrap_or_else(|error| panic!("failed to run {}: {error}", rc_exe.display()));
    if !output.status.success() {
        panic!(
            "rc.exe failed: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    emit_link_arg(&res_path);
}

fn emit_link_arg(res_path: &Path) {
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
