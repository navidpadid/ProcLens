use std::env;

pub fn normalize_version(version: &str) -> String {
    version.strip_prefix('v').unwrap_or(version).to_string()
}

fn main() {
    println!("cargo:rerun-if-env-changed=PROCLENS_VERSION");
    let version = env::var("PROCLENS_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .map(|v| normalize_version(&v))
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "dev".to_string()));
    println!("cargo:rustc-env=PROCLENS_VERSION={version}");
}
