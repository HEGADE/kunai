// Stamps the build with the version and channel the self-updater compares
// against (src/update/). A release build is given both by CI or by
// scripts/mac-publish.sh through KUNAI_DESKTOP_VERSION and
// KUNAI_DESKTOP_CHANNEL; a build without them is a development build, which
// is told apart by KUNAI_DESKTOP_BUILD_STAMPED and never updates itself.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=KUNAI_DESKTOP_VERSION");
    println!("cargo:rerun-if-env-changed=KUNAI_DESKTOP_CHANNEL");
    let given = std::env::var("KUNAI_DESKTOP_VERSION").ok().filter(|v| !v.trim().is_empty());
    let version = given.clone().unwrap_or_else(|| {
        Command::new("git")
            .args(["describe", "--tags", "--always"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "dev".into())
    });
    let channel = std::env::var("KUNAI_DESKTOP_CHANNEL").ok().filter(|c| !c.trim().is_empty()).unwrap_or_else(|| "nightly".into());
    println!("cargo:rustc-env=KUNAI_DESKTOP_BUILD_VERSION={}", version.trim());
    println!("cargo:rustc-env=KUNAI_DESKTOP_BUILD_CHANNEL={}", channel.trim());
    println!("cargo:rustc-env=KUNAI_DESKTOP_BUILD_STAMPED={}", if given.is_some() { "1" } else { "0" });
}
