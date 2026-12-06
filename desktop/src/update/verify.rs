// Checking a download before anything is replaced with it: its sha256
// against the release's checksums file everywhere, and on a Mac the app's
// own signature, made by the same team as the app that is running. A file
// that fails either is deleted and the update is refused with the reason.

use anyhow::{Context as _, Result};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// A download that failed a check, as opposed to one that never arrived: the
/// updater says this aloud even when nobody asked.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

fn refused(why: &str) -> anyhow::Error {
    Refused(why.to_string()).into()
}

/// A file's sha256 as lowercase hex.
pub fn sha256_file(p: &Path) -> Result<String> {
    let mut f = std::fs::File::open(p).with_context(|| format!("open {}", p.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Refuses a file whose sha256 is not the one the release names.
pub fn check_sha256(p: &Path, want: &str) -> Result<()> {
    let got = sha256_file(p)?;
    if !got.eq_ignore_ascii_case(want.trim()) {
        return Err(refused("the download does not match the release's checksum, so it was thrown away"));
    }
    Ok(())
}

/// The Team ID out of `codesign -dv --verbose=2`'s report (it writes to
/// stderr), or None for an ad hoc or unsigned program ("not set").
pub fn team_id(report: &str) -> Option<String> {
    report
        .lines()
        .find_map(|l| l.trim().strip_prefix("TeamIdentifier="))
        .map(str::trim)
        .filter(|t| !t.is_empty() && *t != "not set")
        .map(str::to_string)
}

// The two below only mean anything on a Mac, but are compiled everywhere so
// a change to them cannot break the Mac build unseen.

/// The Team ID an app or program is signed by, asked of the system.
pub fn signed_team(p: &Path) -> Option<String> {
    let out = std::process::Command::new("/usr/bin/codesign").args(["-dv", "--verbose=2"]).arg(p).output().ok()?;
    team_id(&String::from_utf8_lossy(&out.stderr))
}

/// A downloaded app may replace the running one only if its signature holds
/// all the way down and was made by the same team. The running app's team is
/// read from the running app, so nothing here names one.
pub fn check_mac_app(new_app: &Path, running_app: &Path) -> Result<()> {
    let Some(ours) = signed_team(running_app) else {
        return Err(refused("this copy of kunai is not signed by a developer, so it cannot check an update; install the next one by hand"));
    };
    let out = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(new_app)
        .output()
        .context("run codesign")?;
    if !out.status.success() {
        return Err(refused("the downloaded app's signature does not hold, so it was thrown away"));
    }
    match signed_team(new_app) {
        Some(t) if t == ours => Ok(()),
        _ => Err(refused("the downloaded app is not signed by the team that signed this one, so it was thrown away")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_a_file() {
        let d = std::env::temp_dir().join(format!("kunai-sha-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("f");
        std::fs::write(&p, b"abc").unwrap();
        let want = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_file(&p).unwrap(), want);
        assert!(check_sha256(&p, &want.to_uppercase()).is_ok());
        let e = check_sha256(&p, &"0".repeat(64)).unwrap_err();
        assert!(e.downcast_ref::<Refused>().is_some(), "a mismatch is a refusal, not a network failure");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_team_is_read_from_codesigns_report() {
        let signed = "Executable=/Applications/kunai.app/Contents/MacOS/kunai\nIdentifier=dev.kunai.desktop\nAuthority=Developer ID Application: Someone (ABCDE12345)\nTeamIdentifier=ABCDE12345\nSealed Resources version=2\n";
        assert_eq!(team_id(signed).as_deref(), Some("ABCDE12345"));
        assert_eq!(team_id("Signature=adhoc\nTeamIdentifier=not set\n"), None);
        assert_eq!(team_id("code object is not signed at all\n"), None);
    }
}
