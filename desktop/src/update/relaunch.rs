// Restarting into the new build once the person says so. A small helper is
// started that waits for this process to end and then opens the new copy, so
// the two never run at once (the second would find the global shortcuts
// already taken). Then the app quits.

use std::path::Path;
use std::process::{Command, Stdio};

/// The helper's command for a platform, as program and arguments, so a test
/// can read it.
pub fn command(os: &str, pid: u32, target: &Path) -> (String, Vec<String>) {
    let target = target.display().to_string();
    match os {
        "windows" => {
            // PowerShell's own quoting: a single quote is doubled.
            let quoted = target.replace('\'', "''");
            let script = format!("Wait-Process -Id {pid} -ErrorAction SilentlyContinue; Start-Process -FilePath '{quoted}'");
            ("powershell.exe".into(), vec!["-NoProfile".into(), "-NonInteractive".into(), "-WindowStyle".into(), "Hidden".into(), "-Command".into(), script])
        }
        _ => {
            let open = if os == "macos" { "exec /usr/bin/open \"$2\"" } else { "exec \"$2\"" };
            let script = format!("while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; {open}");
            ("/bin/sh".into(), vec!["-c".into(), script, "sh".into(), pid.to_string(), target])
        }
    }
}

/// Starts the helper. The caller quits the app straight after.
pub fn spawn(target: &Path) -> std::io::Result<()> {
    let (prog, args) = command(std::env::consts::OS, std::process::id(), target);
    let mut cmd = Command::new(prog);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    super::install::no_window(&mut cmd);
    cmd.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_waits_for_this_process_then_opens_the_new_copy() {
        let (p, a) = command("macos", 42, Path::new("/Applications/kunai.app"));
        assert_eq!(p, "/bin/sh");
        assert!(a[1].contains("kill -0") && a[1].contains("/usr/bin/open"));
        assert_eq!(&a[3..], ["42", "/Applications/kunai.app"]);
        let (_, a) = command("linux", 7, Path::new("/opt/kunai/kunai-desktop"));
        assert!(a[1].ends_with("exec \"$2\""));
        let (p, a) = command("windows", 9, Path::new(r"C:\it's\kunai-desktop.exe"));
        assert_eq!(p, "powershell.exe");
        assert!(a.last().unwrap().contains("Wait-Process -Id 9") && a.last().unwrap().contains(r"'C:\it''s\kunai-desktop.exe'"));
    }
}
