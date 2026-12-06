// Putting a verified build in place of the running one, without ever leaving
// half an app behind. The new copy is first written whole NEXT TO the old one
// (same folder, so same disk, so the last step is a rename and cannot be cut
// in half), and only then swapped in:
//
//   Mac      kunai.app -> .kunai.app.old, .kunai.app.new -> kunai.app, then
//            the old bundle is deleted. A running app's bundle may be renamed;
//            the process keeps the files it has open.
//   Windows  a running .exe cannot be overwritten but can be renamed, so
//            kunai-desktop.exe -> kunai-desktop.exe.old, then the new one in;
//            the .old is deleted at the next start (cleanup()).
//   Linux    the new file is renamed over the old one, which is atomic and
//            allowed while it runs.
//
// If the second rename fails the first is undone, so the app that was there
// is still there. plan() is pure; apply() is the only part that touches disk.

use anyhow::{Context as _, Result, anyhow, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// A Mac app bundle.
    Bundle { app: PathBuf, staged: PathBuf, old: PathBuf },
    /// One program file. `old` is where a running Windows program is moved
    /// aside; None on Linux, where the new file is renamed straight over it.
    Exe { exe: PathBuf, staged: PathBuf, old: Option<PathBuf> },
}

impl Plan {
    /// What a relaunch starts: the bundle on a Mac, the program elsewhere.
    pub fn target(&self) -> &Path {
        match self {
            Plan::Bundle { app, .. } => app,
            Plan::Exe { exe, .. } => exe,
        }
    }
}

fn sibling(p: &Path, name: String) -> Option<PathBuf> {
    Some(p.parent()?.join(name))
}

/// Where each file goes for a program at `exe` on `os`, worked out without
/// looking at the disk.
pub fn plan(exe: &Path, os: &str) -> Option<Plan> {
    let file = exe.file_name()?.to_string_lossy().into_owned();
    match os {
        "macos" => {
            // .../kunai.app/Contents/MacOS/kunai
            let app = exe.parent()?.parent()?.parent()?.to_path_buf();
            let name = app.file_name()?.to_string_lossy().into_owned();
            if !name.ends_with(".app") || exe.parent()?.file_name()? != "MacOS" {
                return None;
            }
            Some(Plan::Bundle { staged: sibling(&app, format!(".{name}.new"))?, old: sibling(&app, format!(".{name}.old"))?, app })
        }
        "windows" => Some(Plan::Exe { staged: sibling(exe, format!("{file}.new"))?, old: Some(sibling(exe, format!("{file}.old"))?), exe: exe.to_path_buf() }),
        _ => Some(Plan::Exe { staged: sibling(exe, format!(".{file}.new"))?, old: None, exe: exe.to_path_buf() }),
    }
}

/// What a previous update left behind: the Windows program moved aside (it
/// can only be deleted once it no longer runs), and any copy staged by an
/// update that was cut short.
pub fn cleanup(plan: &Plan) {
    match plan {
        Plan::Bundle { staged, old, .. } => {
            let _ = std::fs::remove_dir_all(staged);
            let _ = std::fs::remove_dir_all(old);
        }
        Plan::Exe { staged, old, .. } => {
            let _ = std::fs::remove_file(staged);
            if let Some(old) = old {
                let _ = std::fs::remove_file(old);
            }
        }
    }
}

/// The program or bundle inside an unpacked download: the name it must have,
/// at the top or one folder down (the Linux archive holds a folder).
pub fn payload_name(os: &str) -> &'static str {
    match os {
        "macos" => "kunai.app",
        "windows" => "kunai-desktop.exe",
        _ => "kunai-desktop",
    }
}

pub fn find_payload(dir: &Path, name: &str) -> Option<PathBuf> {
    // A bundle is a folder; the program is a file. The Linux archive's folder
    // has the program's own name, so the kind is what tells them apart.
    let fits = |p: &Path| if name.ends_with(".app") { p.is_dir() } else { p.is_file() };
    let top = dir.join(name);
    if fits(&top) {
        return Some(top);
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).map(|d| d.join(name)).find(|p| fits(p))
}

/// Unpacks a downloaded archive into `into` with the system's own tool: ditto
/// on a Mac (it keeps the signature's extended attributes), tar elsewhere
/// (Windows 10 and later ship one that reads zip).
pub fn unpack(archive: &Path, into: &Path, os: &str) -> Result<()> {
    std::fs::create_dir_all(into)?;
    let mut cmd = match os {
        "macos" => {
            let mut c = Command::new("/usr/bin/ditto");
            c.args(["-x", "-k"]).arg(archive).arg(into);
            c
        }
        "windows" => {
            let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            let mut c = Command::new(root.join("System32").join("tar.exe"));
            c.arg("-xf").arg(archive).arg("-C").arg(into);
            c
        }
        _ => {
            let mut c = Command::new("tar");
            c.arg("-xzf").arg(archive).arg("-C").arg(into);
            c
        }
    };
    no_window(&mut cmd);
    let out = cmd.output().context("unpack the download")?;
    if !out.status.success() {
        bail!("could not unpack the download: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// A console program started from a windowed app would flash a console
/// window on Windows.
pub fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Copies the unpacked payload next to the running app, as the plan's staged
/// copy. On a Mac with ditto, which copies a bundle whole with its signature.
pub fn stage(payload: &Path, plan: &Plan) -> Result<()> {
    cleanup_staged(plan);
    match plan {
        Plan::Bundle { staged, .. } => {
            let out = Command::new("/usr/bin/ditto").arg(payload).arg(staged).output().context("copy the new app")?;
            if !out.status.success() {
                bail!("could not copy the new app next to this one: {}", String::from_utf8_lossy(&out.stderr).trim());
            }
        }
        Plan::Exe { staged, .. } => {
            std::fs::copy(payload, staged).with_context(|| format!("could not write {}", staged.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(staged, std::fs::Permissions::from_mode(0o755))?;
            }
        }
    }
    Ok(())
}

fn cleanup_staged(plan: &Plan) {
    match plan {
        Plan::Bundle { staged, .. } => _ = std::fs::remove_dir_all(staged),
        Plan::Exe { staged, .. } => _ = std::fs::remove_file(staged),
    }
}

/// Swaps the staged copy in. On failure the running app is left where it was.
pub fn apply(plan: &Plan) -> Result<()> {
    match plan {
        Plan::Bundle { app, staged, old } => {
            let _ = std::fs::remove_dir_all(old);
            std::fs::rename(app, old).map_err(|e| anyhow!("could not move the running app aside: {e}"))?;
            if let Err(e) = std::fs::rename(staged, app) {
                let _ = std::fs::rename(old, app);
                bail!("could not put the new app in place: {e}");
            }
            let _ = std::fs::remove_dir_all(old);
        }
        Plan::Exe { exe, staged, old: Some(old) } => {
            let _ = std::fs::remove_file(old);
            std::fs::rename(exe, old).map_err(|e| anyhow!("could not move the running program aside: {e}"))?;
            if let Err(e) = std::fs::rename(staged, exe) {
                let _ = std::fs::rename(old, exe);
                bail!("could not put the new program in place: {e}");
            }
        }
        Plan::Exe { exe, staged, old: None } => {
            std::fs::rename(staged, exe).map_err(|e| anyhow!("could not put the new program in place: {e}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_app_is_swapped_as_a_whole_bundle() {
        let p = plan(Path::new("/Applications/kunai.app/Contents/MacOS/kunai"), "macos").unwrap();
        assert_eq!(
            p,
            Plan::Bundle {
                app: "/Applications/kunai.app".into(),
                staged: "/Applications/.kunai.app.new".into(),
                old: "/Applications/.kunai.app.old".into(),
            }
        );
        assert_eq!(p.target(), Path::new("/Applications/kunai.app"));
        assert_eq!(plan(Path::new("/usr/local/bin/kunai"), "macos"), None, "not a bundle");
    }

    #[test]
    fn windows_moves_the_running_program_aside() {
        let p = plan(Path::new("/c/kunai/kunai-desktop.exe"), "windows").unwrap();
        assert_eq!(
            p,
            Plan::Exe {
                exe: "/c/kunai/kunai-desktop.exe".into(),
                staged: "/c/kunai/kunai-desktop.exe.new".into(),
                old: Some("/c/kunai/kunai-desktop.exe.old".into()),
            }
        );
    }

    #[test]
    fn linux_renames_over_the_running_program() {
        let p = plan(Path::new("/opt/kunai/kunai-desktop"), "linux").unwrap();
        assert_eq!(p, Plan::Exe { exe: "/opt/kunai/kunai-desktop".into(), staged: "/opt/kunai/.kunai-desktop.new".into(), old: None });
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kunai-swap-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_swap_replaces_the_file_and_leaves_nothing_staged() {
        for os in ["linux", "windows"] {
            let d = tmp(os);
            let exe = d.join(if os == "windows" { "kunai-desktop.exe" } else { "kunai-desktop" });
            std::fs::write(&exe, b"old").unwrap();
            let src = d.join("download");
            std::fs::write(&src, b"new").unwrap();
            let p = plan(&exe, os).unwrap();
            stage(&src, &p).unwrap();
            apply(&p).unwrap();
            assert_eq!(std::fs::read(&exe).unwrap(), b"new");
            cleanup(&p);
            let left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(left.len(), 2, "only the program and the download: {left:?}");
            std::fs::remove_dir_all(&d).unwrap();
        }
    }

    #[test]
    fn a_failed_swap_puts_the_old_program_back() {
        let d = tmp("undo");
        let exe = d.join("kunai-desktop.exe");
        std::fs::write(&exe, b"old").unwrap();
        // Nothing staged: the second rename fails.
        let p = plan(&exe, "windows").unwrap();
        assert!(apply(&p).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_payload_is_found_at_the_top_or_one_folder_down() {
        let d = tmp("payload");
        std::fs::create_dir_all(d.join("kunai-desktop")).unwrap();
        std::fs::write(d.join("kunai-desktop/kunai-desktop"), b"x").unwrap();
        assert_eq!(find_payload(&d, "kunai-desktop"), Some(d.join("kunai-desktop/kunai-desktop")));
        assert_eq!(find_payload(&d, "kunai-desktop.exe"), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Run only by a_running_program_is_replaced, as the program that runs.
    #[test]
    #[ignore]
    fn sleeper() {
        std::thread::sleep(std::time::Duration::from_secs(6));
    }

    /// The claim the whole swap rests on, on the real system: a program that
    /// is running can be moved aside (Windows) or renamed over (Linux, Mac).
    #[test]
    fn a_running_program_is_replaced() {
        let d = tmp("running");
        // This test program itself, copied, running nothing but the sleeper
        // below: a real program that is still running, on every system.
        let (os, name) = if cfg!(windows) { ("windows", "kunai-desktop.exe") } else { ("linux", "kunai-desktop") };
        let src = std::env::current_exe().unwrap();
        let args: &[&str] = &["--ignored", "--exact", "update::install::tests::sleeper"];
        let exe = d.join(name);
        std::fs::copy(&src, &exe).unwrap();
        let mut child = Command::new(&exe).args(args).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(child.try_wait().unwrap().is_none(), "the copy is running");
        let new = d.join("download");
        std::fs::write(&new, b"new build").unwrap();
        let p = plan(&exe, os).unwrap();
        stage(&new, &p).unwrap();
        apply(&p).expect("a running program can be replaced");
        assert_eq!(std::fs::read(&exe).unwrap(), b"new build");
        let _ = child.kill();
        let _ = child.wait();
        // Once it has stopped, the next start clears what it left.
        cleanup(&p);
        let left: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(!left.iter().any(|n| n.ends_with(".old") || n.ends_with(".new")), "{left:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// The archive is unpacked with the system's own tool, which on Windows
    /// is the tar.exe that reads zip.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_release_archive_unpacks_to_its_program() {
        let d = tmp("unpack");
        let (os, archive) = if cfg!(windows) { ("windows", "kunai-desktop-windows-x64.zip") } else { ("linux", "kunai-desktop-linux-x64.tar.gz") };
        let name = payload_name(os);
        // Laid out the way CI packs it: Windows at the top, Linux in a folder.
        let pkg = d.join("pkg");
        let inner = if cfg!(windows) { pkg.clone() } else { pkg.join("kunai-desktop") };
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join(name), b"program").unwrap();
        let mut c = if cfg!(windows) {
            let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            let mut c = Command::new(root.join(r"System32\tar.exe"));
            c.arg("-a").arg("-c").arg("-f").arg(d.join(archive)).arg("-C").arg(&pkg).arg(name);
            c
        } else {
            let mut c = Command::new("tar");
            c.arg("-czf").arg(d.join(archive)).arg("-C").arg(&pkg).arg("kunai-desktop");
            c
        };
        assert!(c.status().unwrap().success());
        let out = d.join("out");
        unpack(&d.join(archive), &out, os).unwrap();
        let found = find_payload(&out, name).expect("the program is found");
        assert_eq!(std::fs::read(found).unwrap(), b"program");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

