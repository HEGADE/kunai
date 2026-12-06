// One update, start to finish, with no window: ask the channel, download,
// verify, unpack, stage next to the running app, verify again on a Mac, swap.
// The app runs this on a background thread; `kunai-desktop --self-update`
// runs it from a terminal (which is also how the end-to-end test drives it).

use super::install::{self, Plan};
use super::release::{self, Latest};
use super::verify;
use super::version::{self, Facts};
use anyhow::{Context as _, Result, anyhow, bail};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Everything one update needs to know about this copy of the app.
#[derive(Clone, Debug)]
pub struct Target {
    pub os: &'static str,
    pub version: String,
    pub channel: String,
    pub asset: &'static str,
    pub plan: Plan,
    /// The releases page (release::base()).
    pub base: String,
    /// Where downloads are unpacked: a folder in the app's own data folder.
    pub work: PathBuf,
}

impl Target {
    /// This running copy, or why it must not replace itself.
    pub fn current() -> std::result::Result<Target, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        // Not on Windows, where it would turn the path into a \\?\ one that
        // the relaunch cannot start.
        let exe = if cfg!(windows) { exe } else { std::fs::canonicalize(&exe).unwrap_or(exe) };
        let os = std::env::consts::OS;
        let facts = Facts {
            exe: &exe,
            os,
            arch: std::env::consts::ARCH,
            stamped: version::STAMPED,
            env_off: std::env::var_os("KUNAI_NO_SELF_UPDATE").is_some_and(|v| !v.is_empty()),
        };
        if let Some(why) = version::refusal(&facts) {
            return Err(why.to_string());
        }
        let asset = version::asset_for(os, std::env::consts::ARCH).ok_or("no builds are published for this computer")?;
        let plan = install::plan(&exe, os).ok_or("cannot tell where this app is installed")?;
        Ok(Target {
            os,
            version: version::VERSION.to_string(),
            channel: version::CHANNEL.to_string(),
            asset,
            plan,
            base: release::base(),
            work: crate::remote::known_hosts::data_dir().join("updates"),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    UpToDate,
    /// The newest release carries no build for this computer yet.
    NotPublished,
    Newer(Latest),
}

pub fn check(t: &Target) -> Result<Found> {
    Ok(match release::latest(&t.base, &t.channel, t.asset)? {
        None => Found::NotPublished,
        Some(l) if version::newer(&t.version, &l.build, &t.channel) => Found::Newer(l),
        Some(_) => Found::UpToDate,
    })
}

/// The biggest download believed: a build is tens of megabytes, so anything
/// near this is not one.
const MAX_BYTES: u64 = 1 << 30;

/// Downloads a release asset whole into `dir` and checks its sha256. A file
/// that does not match is deleted.
pub fn download(t: &Target, l: &Latest, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let part = dir.join(format!("{}.part", l.asset));
    let done = dir.join(&l.asset);
    let url = release::download_url(&t.base, &l.tag, &l.asset);
    let res = release::download_agent().get(&url).call().map_err(|e| anyhow!("could not download the update: {e}"))?;
    if !res.status().is_success() {
        bail!("could not download the update (GitHub answered {})", res.status().as_u16());
    }
    let mut body = res.into_body().into_with_config().limit(MAX_BYTES).reader();
    let mut f = std::fs::File::create(&part).with_context(|| format!("write {}", part.display()))?;
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = body.read(&mut buf).map_err(|e| anyhow!("the download was cut off: {e}"))?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])?;
    }
    f.sync_all()?;
    drop(f);
    if let Err(e) = verify::check_sha256(&part, &l.sha256) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &done)?;
    Ok(done)
}

/// Downloads, verifies and swaps in `l`. Nothing of the running app changes
/// unless every check passed; the working folder is emptied either way.
pub fn install(t: &Target, l: &Latest) -> Result<()> {
    let dir = t.work.join("download");
    let _ = std::fs::remove_dir_all(&dir);
    let res = install_in(t, l, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    res
}

fn install_in(t: &Target, l: &Latest, dir: &Path) -> Result<()> {
    let archive = download(t, l, dir)?;
    let unpacked = dir.join("unpacked");
    install::unpack(&archive, &unpacked, t.os)?;
    let name = install::payload_name(t.os);
    let payload = install::find_payload(&unpacked, name).ok_or_else(|| anyhow!("the download does not hold {name}"))?;
    install::stage(&payload, &t.plan)?;
    if let Plan::Bundle { app, staged, .. } = &t.plan
        && let Err(e) = verify::check_mac_app(staged, app)
    {
        install::cleanup(&t.plan);
        return Err(e);
    }
    install::apply(&t.plan)?;
    if t.os == "macos" {
        super::macserver::mark_pending(&t.work);
    }
    Ok(())
}
