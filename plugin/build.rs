// The editor embeds the lab's web build (web/dist-plugin). Without it (a plain `cargo build`) a placeholder
// page is generated so the plugin still compiles; CI builds the web UI first.
fn main() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/dist-plugin");
    if !dir.join("index.html").exists() {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("index.html"),
            "<!doctype html><meta charset=utf-8><body style='font:14px sans-serif;background:#222;color:#ddd;padding:2em'>\
             Kick Lab: the web UI was not bundled into this build (run <code>npm run build:plugin</code> in web/, then rebuild the plugin).",
        )
        .unwrap();
    }
    // the build id shown in the editor: CI run number + commit, or the local commit
    let sha = std::env::var("GITHUB_SHA").ok().or_else(|| {
        std::process::Command::new("git").args(["rev-parse", "HEAD"]).output().ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    });
    let short = sha.as_deref().map(|s| &s[..s.len().min(7)]).unwrap_or("unknown");
    let build = match std::env::var("GITHUB_RUN_NUMBER") {
        Ok(n) => format!("build {n} · {short}"),
        Err(_) => format!("local · {short}"),
    };
    println!("cargo:rustc-env=KD_BUILD={build}");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    println!("cargo:rerun-if-env-changed=GITHUB_RUN_NUMBER");
    println!("cargo:rerun-if-changed=../.git/HEAD");
    println!("cargo:rerun-if-changed=../web/dist-plugin");
}
