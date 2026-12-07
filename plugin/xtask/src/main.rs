//! `cargo xtask bundle [--release] [--universal] [--clap]`: build the plugin and lay out the VST3
//! bundle (and the CLAP one with `--clap`) in `target/bundled/`. (nih-plug's own bundler looks for the *outermost* Cargo.toml, which in
//! this repository is the research workspace, so this small one stays inside `plugin/`.)
//!
//! * Linux:   `Kick Lab.vst3/Contents/x86_64-linux/kick_lab_plugin.so` (+ `Kick Lab.clap` with --clap)
//! * macOS:   `Kick Lab.vst3` / `Kick Lab.clap` bundles with `Contents/MacOS/Kick Lab`, `Info.plist`,
//!            `PkgInfo`; `--universal` builds arm64 + x86_64 and joins them with `lipo`; every bundle is
//!            ad-hoc signed (`codesign -s -`), which Apple silicon requires to load it at all. For
//!            distribution, sign with a Developer ID (`KD_SIGN_ID`) and notarize (docs/plan.md §F.7).
use std::path::{Path, PathBuf};
use std::process::Command;

const PKG: &str = "kick-lab-plugin";
const LIB: &str = "kick_lab_plugin";
const NAME: &str = "Kick Lab";
const ID: &str = "dev.kicklab.kick-lab";
/// Lowest macOS the plugin is built for; newer systems (including macOS 27) run it as is.
const MACOS_MIN: &str = "12.0";

fn run(cmd: &mut Command) {
    let st = cmd.status().unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    assert!(st.success(), "{cmd:?} failed");
}

fn build(release: bool, clap: bool, target: Option<&str>) -> PathBuf {
    let mut c = Command::new("cargo");
    c.args(["build", "-p", PKG]);
    if clap {
        c.args(["--features", "clap"]);
    }
    if release {
        c.arg("--release");
    }
    if let Some(t) = target {
        c.args(["--target", t]);
    }
    c.env("MACOSX_DEPLOYMENT_TARGET", MACOS_MIN);
    run(&mut c);
    let mut p = PathBuf::from("target");
    if let Some(t) = target {
        p.push(t);
    }
    p.push(if release { "release" } else { "debug" });
    p
}

fn plist(exec: &str, pkg_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>{exec}</string>
<key>CFBundleIconFile</key><string></string>
<key>CFBundleIdentifier</key><string>{pkg_id}</string>
<key>CFBundleName</key><string>{exec}</string>
<key>CFBundleDisplayName</key><string>{exec}</string>
<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
<key>CFBundlePackageType</key><string>BNDL</string>
<key>CFBundleSignature</key><string>????</string>
<key>CFBundleVersion</key><string>{v}</string>
<key>CFBundleShortVersionString</key><string>{v}</string>
<key>LSMinimumSystemVersion</key><string>{MACOS_MIN}</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
"#,
        v = env!("CARGO_PKG_VERSION")
    )
}

fn mac_bundle(dir: &Path, binary: &Path, pkg_id: &str) {
    let _ = std::fs::remove_dir_all(dir);
    let macos = dir.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    std::fs::copy(binary, macos.join(NAME)).unwrap();
    std::fs::write(dir.join("Contents/Info.plist"), plist(NAME, pkg_id)).unwrap();
    std::fs::write(dir.join("Contents/PkgInfo"), "BNDL????").unwrap();
    let id = std::env::var("KD_SIGN_ID").unwrap_or_else(|_| "-".into());
    let mut c = Command::new("codesign");
    c.args(["--force", "--deep", "--sign", &id]);
    if id != "-" {
        c.args(["--options", "runtime", "--timestamp"]);
    }
    run(c.arg(dir));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("bundle") {
        eprintln!("usage: cargo xtask bundle [--release] [--universal]");
        std::process::exit(2);
    }
    let release = args.iter().any(|a| a == "--release");
    let universal = args.iter().any(|a| a == "--universal");
    let clap = args.iter().any(|a| a == "--clap");
    std::env::set_current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()).unwrap();
    let out = PathBuf::from("target/bundled");
    std::fs::create_dir_all(&out).unwrap();

    if cfg!(target_os = "macos") {
        let lib = format!("lib{LIB}.dylib");
        let bin = if universal {
            let a = build(release, clap, Some("aarch64-apple-darwin")).join(&lib);
            let x = build(release, clap, Some("x86_64-apple-darwin")).join(&lib);
            let joined = out.join(format!("{LIB}.universal.dylib"));
            run(Command::new("lipo").args(["-create", "-output"]).arg(&joined).arg(a).arg(x));
            joined
        } else {
            build(release, clap, None).join(&lib)
        };
        mac_bundle(&out.join(format!("{NAME}.vst3")), &bin, &format!("{ID}.vst3"));
        if clap {
            mac_bundle(&out.join(format!("{NAME}.clap")), &bin, &format!("{ID}.clap"));
        }
    } else if cfg!(target_os = "windows") {
        let dll = build(release, clap, None).join(format!("{LIB}.dll"));
        let v = out.join(format!("{NAME}.vst3/Contents/x86_64-win"));
        std::fs::create_dir_all(&v).unwrap();
        std::fs::copy(&dll, v.join(format!("{NAME}.vst3"))).unwrap();
        if clap {
            std::fs::copy(&dll, out.join(format!("{NAME}.clap"))).unwrap();
        }
    } else {
        let so = build(release, clap, None).join(format!("lib{LIB}.so"));
        let v = out.join(format!("{NAME}.vst3/Contents/x86_64-linux"));
        std::fs::create_dir_all(&v).unwrap();
        std::fs::copy(&so, v.join(format!("{LIB}.so"))).unwrap();
        if clap {
            std::fs::copy(&so, out.join(format!("{NAME}.clap"))).unwrap();
        }
    }
    println!("bundled in {}", out.display());
}
