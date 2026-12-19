//! 嵌入 Windows 图标、PerMonitorV2 HiDPI 清单与 UTF-8 中文 VERSIONINFO 资源。

use std::{env, fs, path::PathBuf, process::Command};

fn resource_script() -> String {
    let base = fs::read_to_string("assets/ecorust.rc").expect("read assets/ecorust.rc");
    let ver = env::var("CARGO_PKG_VERSION").unwrap();
    let mut nums: Vec<u16> = ver
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty())
        .take(4)
        .map(|p| p.parse().unwrap_or(0))
        .collect();
    nums.resize(4, 0);
    let commas = nums
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"#pragma code_page(65001)
{base}
1 VERSIONINFO
FILEVERSION {commas}
PRODUCTVERSION {commas}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "EcoRust"
      VALUE "FileDescription", "EcoRust 极速原生剪贴板"
      VALUE "FileVersion", "{ver}"
      VALUE "InternalName", "ecorust"
      VALUE "OriginalFilename", "ecorust.exe"
      VALUE "ProductName", "EcoRust"
      VALUE "ProductVersion", "{ver}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn find_rc() -> PathBuf {
    let sdk_root = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = fs::read_dir(&sdk_root) {
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("10."))
            })
            .collect();
        versions.sort();
        for dir in versions.into_iter().rev() {
            let candidate = dir.join("x64").join("rc.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from("rc")
}

fn main() {
    println!("cargo:rerun-if-changed=assets/ecorust.rc");
    println!("cargo:rerun-if-changed=assets/ecorust.ico");
    println!("cargo:rerun-if-changed=assets/ecorust.manifest");
    println!("cargo:rerun-if-changed=Cargo.toml");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc = out.join("ecorust.rc");
    fs::write(&rc, resource_script()).expect("write ecorust.rc");

    let res = out.join("ecorust.res");
    let rc_bin = Command::new("rc")
        .arg("/?")
        .output()
        .map(|_| PathBuf::from("rc"))
        .unwrap_or_else(|_| find_rc());

    let status = Command::new(rc_bin)
        .args(["/nologo", "/c65001", "/i", "assets", "/fo"])
        .arg(&res)
        .arg(&rc)
        .status();

    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg-bins={}", res.display()),
        other => panic!("compiling assets/ecorust.rc failed ({other:?})"),
    }
}
