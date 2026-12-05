// The host keys this app has agreed to trust, kept under the app's own data
// directory rather than in ~/.ssh: a key accepted in this sheet should not
// quietly change what the system's own ssh trusts, and the reverse.
//
// One line per host, in the OpenSSH shape ("[host]:port algo base64"), so a
// person who has to fix it by hand can read it.

use russh::keys::{HashAlg, PublicKey};
use std::path::{Path, PathBuf};

/// What we know about a host's key.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The key is the one we trusted before.
    Known,
    /// Nothing is on file for this host: the first connection.
    Unknown,
    /// A different key is on file. Either the machine was reinstalled or
    /// something is in the way; either way it is not ours to decide.
    Changed,
}

#[derive(Clone, Debug)]
pub struct KnownHosts {
    path: PathBuf,
}

/// Where the app keeps its own files: KUNAI_DESKTOP_DATA when set (tests, and
/// anyone who wants it elsewhere), else the platform's per-user data folder.
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("KUNAI_DESKTOP_DATA") {
        return PathBuf::from(d);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") {
        return home.join("Library/Application Support/kunai-desktop");
    }
    match std::env::var_os("XDG_DATA_HOME") {
        Some(x) if !x.is_empty() => PathBuf::from(x).join("kunai-desktop"),
        _ => home.join(".local/share/kunai-desktop"),
    }
}

/// How a host is named in the file: a bare name on 22, `[name]:port` otherwise.
pub fn host_id(host: &str, port: u16) -> String {
    if port == 22 { host.to_string() } else { format!("[{host}]:{port}") }
}

/// The fingerprint people compare: "SHA256:..." as `ssh-keygen -lf` prints it.
pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

impl KnownHosts {
    pub fn new(path: PathBuf) -> Self {
        KnownHosts { path }
    }

    pub fn default_store() -> Self {
        KnownHosts::new(data_dir().join("known_hosts"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.path).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default()
    }

    pub fn check(&self, id: &str, key: &PublicKey) -> Verdict {
        let mut seen = false;
        for line in self.lines() {
            let Some((name, rest)) = line.split_once(' ') else { continue };
            if name != id {
                continue;
            }
            seen = true;
            if let Ok(k) = PublicKey::from_openssh(rest.trim())
                && k.key_data() == key.key_data()
            {
                return Verdict::Known;
            }
        }
        if seen { Verdict::Changed } else { Verdict::Unknown }
    }

    /// Trusts `key` for `id`, replacing anything on file for that host. Only
    /// called after a person has looked at the fingerprint and said yes.
    pub fn trust(&self, id: &str, key: &PublicKey) -> std::io::Result<()> {
        let mut key = key.clone();
        key.set_comment("");
        let text = key.to_openssh().map_err(std::io::Error::other)?;
        let mut lines: Vec<String> = self.lines().into_iter().filter(|l| l.split(' ').next() != Some(id)).collect();
        lines.push(format!("{id} {}", text.trim()));
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.path, lines.join("\n") + "\n")
    }

    /// Drops what is on file for a host, so the next connection asks again.
    pub fn forget(&self, id: &str) -> std::io::Result<()> {
        let lines: Vec<String> = self.lines().into_iter().filter(|l| l.split(' ').next() != Some(id)).collect();
        if lines.is_empty() {
            return match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        std::fs::write(&self.path, lines.join("\n") + "\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED_A: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIN+Wjn4+4Fcvl2JlKpggT+wCRxpSvtqqpVrQrKN1/A22 a@b";
    const ED_B: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGsjHnJsDtyHkDjUuBmyaVnQaZM/gfbgOWJMsTGwM2bx";

    fn store(name: &str) -> KnownHosts {
        let dir = std::env::temp_dir().join(format!("kunai-kh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        KnownHosts::new(dir.join("known_hosts"))
    }

    #[test]
    fn first_use_then_known_then_changed() {
        let s = store("tofu");
        let a = PublicKey::from_openssh(ED_A).unwrap();
        let b = PublicKey::from_openssh(ED_B).unwrap();
        assert_eq!(s.check("box", &a), Verdict::Unknown);
        s.trust("box", &a).unwrap();
        assert_eq!(s.check("box", &a), Verdict::Known);
        assert_eq!(s.check("box", &b), Verdict::Changed);
        // Another host is unaffected.
        assert_eq!(s.check("[box]:2222", &a), Verdict::Unknown);
        // Trusting again replaces rather than appends.
        s.trust("box", &b).unwrap();
        assert_eq!(s.check("box", &b), Verdict::Known);
        assert_eq!(std::fs::read_to_string(s.path()).unwrap().lines().count(), 1);
        s.forget("box").unwrap();
        assert_eq!(s.check("box", &b), Verdict::Unknown);
    }

    #[test]
    fn host_ids_follow_openssh() {
        assert_eq!(host_id("box.local", 22), "box.local");
        assert_eq!(host_id("10.0.0.5", 2222), "[10.0.0.5]:2222");
    }

    #[test]
    fn fingerprint_is_sha256() {
        let a = PublicKey::from_openssh(ED_A).unwrap();
        assert!(fingerprint(&a).starts_with("SHA256:"));
    }
}
