//! The small Swift programs in `tools/`: built when first needed or changed.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Returns the built program for `tools/<name>.swift`.
pub fn build(name: &str) -> io::Result<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = root.join(format!("tools/{name}.swift"));
    let program = root.join(format!("target/muman-{name}"));
    let changed = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    if changed(&program) < changed(&source) {
        eprintln!("preparing {name} (first time only)");
        let built = Command::new("swiftc").arg("-O").arg(&source).arg("-o").arg(&program).status()?;
        if !built.success() {
            return Err(io::Error::other(format!("could not build {}", source.display())));
        }
    }
    Ok(program)
}

/// muman's window as a small macOS app (`target/muman.app`), so the Dock shows
/// its name and icon. Returns the program inside it.
pub fn window() -> io::Result<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let app = root.join("target/muman.app/Contents");
    let program = app.join("MacOS/muman");
    let source = root.join("tools/window.swift");
    let icon = root.join("assets/muman.icns");
    let changed = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    if changed(&program) < changed(&source).max(changed(&icon)) {
        eprintln!("preparing the window (first time only)");
        std::fs::create_dir_all(app.join("MacOS"))?;
        std::fs::create_dir_all(app.join("Resources"))?;
        std::fs::copy(&icon, app.join("Resources/muman.icns"))?;
        std::fs::write(app.join("Info.plist"), INFO)?;
        let built = Command::new("swiftc").arg("-O").arg(&source).arg("-o").arg(&program).status()?;
        if !built.success() {
            return Err(io::Error::other("could not build tools/window.swift"));
        }
    }
    Ok(program)
}

const INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>muman</string>
  <key>CFBundleDisplayName</key><string>muman</string>
  <key>CFBundleIdentifier</key><string>local.muman.window</string>
  <key>CFBundleExecutable</key><string>muman</string>
  <key>CFBundleIconFile</key><string>muman</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
"#;
