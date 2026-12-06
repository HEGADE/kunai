// Where a release is, and what it holds, read without GitHub's API.
//
// The API allows sixty requests an hour to a network without a login, which
// a laptop checking every fifteen minutes beside a phone and the servers
// would spend. So nothing here calls it. Stable reads its newest tag from the
// redirect `/releases/latest` answers with (never followed); both channels
// then read `kunai-desktop-checksums.txt` from the release's download URL,
// which names, per asset, its sha256 and the build it holds. Download URLs
// and that redirect are not rate limited.
//
// The checksums file is written by CI and by scripts/mac-publish.sh, both
// through scripts/release-upload.sh:
//
//   # build kunai-desktop-linux-x64.tar.gz nightly-0123456789ab
//   <sha256>  kunai-desktop-linux-x64.tar.gz
//
// The build is per asset, not per release, because the platforms are built
// at different times (the Mac on the owner's Mac, the others in CI): one id
// for the whole release would tell a Windows app at the same commit that the
// Mac's newer publish was an update for it, and it would download its own
// build again forever.

use anyhow::{Result, anyhow, bail};
use std::collections::HashMap;
use std::time::Duration;

pub const CHECKSUMS: &str = "kunai-desktop-checksums.txt";
const RELEASES: &str = "https://github.com/HEGADE/kunai/releases";

/// The releases page every URL is built from. KUNAI_DESKTOP_RELEASES points
/// it elsewhere (the end-to-end test serves a fake release on loopback).
pub fn base() -> String {
    std::env::var("KUNAI_DESKTOP_RELEASES").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| RELEASES.into()).trim_end_matches('/').to_string()
}

pub fn latest_url(base: &str) -> String {
    format!("{base}/latest")
}

pub fn download_url(base: &str, tag: &str, file: &str) -> String {
    format!("{base}/download/{tag}/{file}")
}

/// The tag out of `/releases/latest`'s redirect: `.../releases/tag/v1.4.0`.
pub fn tag_from_location(loc: &str) -> Option<String> {
    let rest = loc.split("/releases/tag/").nth(1)?;
    let tag = rest.split(['?', '#', '/']).next()?.trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

/// One release's checksums file, read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sums {
    /// Asset name -> lowercase hex sha256.
    pub sha256: HashMap<String, String>,
    /// Asset name -> the build it holds.
    pub build: HashMap<String, String>,
}

/// Reads a checksums file. Lines it does not understand are skipped rather
/// than fatal, so a later format can add to it.
pub fn parse_sums(text: &str) -> Sums {
    let mut s = Sums::default();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix('#') {
            let mut w = rest.split_whitespace();
            if let (Some("build"), Some(asset), Some(id)) = (w.next(), w.next(), w.next()) {
                s.build.insert(asset.to_string(), id.to_string());
            }
            continue;
        }
        let mut w = line.split_whitespace();
        let (Some(hex), Some(name)) = (w.next(), w.next()) else { continue };
        // `sha256sum -b` marks a binary file with a leading '*'.
        let name = name.trim_start_matches('*');
        if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            s.sha256.insert(name.to_string(), hex.to_ascii_lowercase());
        }
    }
    s
}

/// The newest build of this app on a channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Latest {
    /// The release it is on: a version tag, or "nightly".
    pub tag: String,
    /// What it calls itself, compared with this build's VERSION.
    pub build: String,
    pub asset: String,
    pub sha256: String,
}

/// What a release offers this platform: None when it carries no build of it
/// (a stable tag whose Mac build is not published yet, say).
pub fn pick(tag: &str, sums: &Sums, asset: &str) -> Option<Latest> {
    let sha256 = sums.sha256.get(asset)?.clone();
    let build = sums.build.get(asset).cloned().unwrap_or_else(|| tag.to_string());
    Some(Latest { tag: tag.to_string(), build, asset: asset.to_string(), sha256 })
}

fn agent(redirects: u32, timeout: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(timeout)
        .timeout_connect(Some(Duration::from_secs(10)))
        .user_agent(crate::api::rest::USER_AGENT)
        .max_redirects(redirects)
        .http_status_as_error(false)
        .build()
        .into()
}

pub(super) fn download_agent() -> ureq::Agent {
    // No overall limit (a slow line still finishes); the connect limit and
    // the read below are what notice a dead one.
    agent(10, None)
}

const UNREACHABLE: &str = "could not reach GitHub to check for updates";

/// The newest stable tag, from the redirect, never the API.
pub fn latest_tag(base: &str) -> Result<String> {
    let res = agent(0, Some(Duration::from_secs(20))).get(&latest_url(base)).call().map_err(|_| anyhow!(UNREACHABLE))?;
    let status = res.status().as_u16();
    if !(300..400).contains(&status) {
        bail!(UNREACHABLE);
    }
    let loc = res.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or("");
    tag_from_location(loc).ok_or_else(|| anyhow!(UNREACHABLE))
}

/// A release's checksums file: None when the release has none (it carries
/// no desktop builds).
pub fn sums(base: &str, tag: &str) -> Result<Option<Sums>> {
    let mut res = agent(10, Some(Duration::from_secs(30))).get(&download_url(base, tag, CHECKSUMS)).call().map_err(|_| anyhow!(UNREACHABLE))?;
    match res.status().as_u16() {
        404 => Ok(None),
        200..=299 => {
            let text = res.body_mut().with_config().limit(1 << 20).read_to_string().map_err(|_| anyhow!(UNREACHABLE))?;
            Ok(Some(parse_sums(&text)))
        }
        _ => Err(anyhow!(UNREACHABLE)),
    }
}

/// The newest build of `asset` on a channel, or None when the newest release
/// does not carry one yet.
pub fn latest(base: &str, channel: &str, asset: &str) -> Result<Option<Latest>> {
    let tag = if channel == "nightly" { "nightly".to_string() } else { latest_tag(base)? };
    Ok(sums(base, &tag)?.and_then(|s| pick(&tag, &s, asset)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tag_comes_from_the_redirect() {
        assert_eq!(tag_from_location("https://github.com/HEGADE/kunai/releases/tag/v1.4.0").as_deref(), Some("v1.4.0"));
        assert_eq!(tag_from_location("/HEGADE/kunai/releases/tag/v1.4.0?x=1").as_deref(), Some("v1.4.0"));
        // No release at all redirects to the list, which names no tag.
        assert_eq!(tag_from_location("https://github.com/HEGADE/kunai/releases"), None);
        assert_eq!(tag_from_location(""), None);
    }

    #[test]
    fn urls() {
        let b = "https://github.com/HEGADE/kunai/releases";
        assert_eq!(latest_url(b), "https://github.com/HEGADE/kunai/releases/latest");
        assert_eq!(download_url(b, "nightly", CHECKSUMS), "https://github.com/HEGADE/kunai/releases/download/nightly/kunai-desktop-checksums.txt");
    }

    const FILE: &str = "\
# build kunai-desktop-linux-x64.tar.gz nightly-0123456789ab
# build kunai-desktop-macos-arm64.zip nightly-ba9876543210
0000000000000000000000000000000000000000000000000000000000000001  kunai-desktop-linux-x64.tar.gz
00000000000000000000000000000000000000000000000000000000000000AB *kunai-desktop-macos-arm64.zip
0000000000000000000000000000000000000000000000000000000000000003  kunai-desktop-windows-x64.zip
not a line
";

    #[test]
    fn the_checksums_file_is_read_per_asset() {
        let s = parse_sums(FILE);
        assert_eq!(s.sha256.len(), 3);
        assert_eq!(s.sha256["kunai-desktop-macos-arm64.zip"], "00000000000000000000000000000000000000000000000000000000000000ab");
        assert_eq!(s.build["kunai-desktop-linux-x64.tar.gz"], "nightly-0123456789ab");
        assert!(!s.build.contains_key("kunai-desktop-windows-x64.zip"));
    }

    #[test]
    fn each_platform_reads_its_own_build() {
        let s = parse_sums(FILE);
        let l = pick("nightly", &s, "kunai-desktop-linux-x64.tar.gz").unwrap();
        assert_eq!(l.build, "nightly-0123456789ab");
        let m = pick("nightly", &s, "kunai-desktop-macos-arm64.zip").unwrap();
        assert_eq!(m.build, "nightly-ba9876543210");
        // A line without a build falls back to the release's tag.
        assert_eq!(pick("v1.4.0", &s, "kunai-desktop-windows-x64.zip").unwrap().build, "v1.4.0");
        // Not on the release: nothing to offer, not an error.
        assert_eq!(pick("v1.4.0", &Sums::default(), "kunai-desktop-linux-x64.tar.gz"), None);
    }

    /// The script CI and the Mac publish share writes what this reads, and
    /// publishing one platform keeps every other platform's lines.
    #[cfg(unix)]
    #[test]
    fn publishing_one_platform_keeps_the_others() {
        let d = std::env::temp_dir().join(format!("kunai-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let mac = d.join("kunai-desktop-macos-arm64.zip");
        std::fs::write(&mac, b"abc").unwrap();
        let existing = d.join("old.txt");
        std::fs::write(&existing, FILE).unwrap();
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/checksums-merge.sh");
        let out = std::process::Command::new("bash").arg(&script).arg(&existing).arg("nightly-cafecafecafe").arg(&mac).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let s = parse_sums(&String::from_utf8(out.stdout).unwrap());
        assert_eq!(s.sha256["kunai-desktop-macos-arm64.zip"], "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(s.build["kunai-desktop-macos-arm64.zip"], "nightly-cafecafecafe");
        assert_eq!(s.build["kunai-desktop-linux-x64.tar.gz"], "nightly-0123456789ab", "the Linux line is kept");
        assert_eq!(s.sha256.len(), 3, "Windows kept, the old Mac line replaced");
        // Nothing on the release yet is fine too.
        let out = std::process::Command::new("bash").arg(&script).arg(d.join("missing")).arg("v1.4.0").arg(&mac).output().unwrap();
        let s = parse_sums(&String::from_utf8(out.stdout).unwrap());
        assert_eq!((s.sha256.len(), s.build["kunai-desktop-macos-arm64.zip"].as_str()), (1, "v1.4.0"));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
