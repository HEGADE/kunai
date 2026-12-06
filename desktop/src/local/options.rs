// ~/.kunai/server.json: the options the app's server starts with. The same
// shape cmd/kunai/options.go reads: args in front of the command line, env
// applied before any flag default, and where the log goes.

use super::{PORT, Paths};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerOptions {
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub log: String,
}

impl ServerOptions {
    pub fn to_json(&self) -> String {
        let mut s = serde_json::to_string_pretty(self).expect("options are plain strings");
        s.push('\n');
        s
    }

    /// A flag's value: `-name v`, `--name v` or `-name=v`; the last one wins,
    /// as it does for the server's own flag parsing.
    pub fn flag(&self, name: &str) -> Option<&str> {
        flag_in(&self.args, name)
    }
}

pub fn flag_in<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            break;
        }
        if a.starts_with('-') {
            let (n, v) = match a.trim_start_matches('-').split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (a.trim_start_matches('-'), None),
            };
            if n == name {
                match v {
                    Some(v) => found = Some(v),
                    None => {
                        found = args.get(i + 1).map(String::as_str);
                        i += 1;
                    }
                }
            }
        }
        i += 1;
    }
    found
}

/// The PATH a server needs to find `claude` and the tools around it, which a
/// background agent does not get from launchd (that PATH is /usr/bin:/bin:
/// /usr/sbin:/sbin). install.sh's own list, with where claude actually is in
/// front when it is somewhere else, and ~/.local/bin (where Claude Code's own
/// installer puts it) always, so installing it later needs nothing redone.
pub fn default_path(home: &Path, claude_dir: Option<&str>) -> String {
    let local = home.join(".local/bin").display().to_string();
    let mut dirs: Vec<String> = Vec::new();
    for d in claude_dir.into_iter().map(str::to_string).chain([local]).chain(
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(String::from),
    ) {
        if !d.is_empty() && !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs.join(":")
}

/// What a first install runs with: what install.sh's local mode writes
/// (loopback, plain HTTP, the stable data dir), the PATH above, and the log
/// where install.sh's service sends it.
pub fn fresh(paths: &Paths, claude: Option<&str>) -> ServerOptions {
    let data = paths.kunai_dir();
    let claude_dir = claude.and_then(|c| Path::new(c).parent()).map(|d| d.display().to_string());
    let mut env = BTreeMap::new();
    env.insert("PATH".to_string(), default_path(&paths.home, claude_dir.as_deref()));
    ServerOptions {
        args: vec![
            "-addr".into(),
            format!("127.0.0.1:{PORT}"),
            "-data".into(),
            data.display().to_string(),
            "-public-url".into(),
            format!("http://localhost:{PORT}"),
        ],
        env,
        log: data.join("kunai.log").display().to_string(),
    }
}

/// The port an `-addr` value binds, or the default.
pub fn port_of(addr: Option<&str>) -> u16 {
    addr.and_then(|a| a.rsplit_once(':')).and_then(|(_, p)| p.parse().ok()).unwrap_or(PORT)
}

// Written in a Mac's paths and shell, which is the only place this runs.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::local::test_paths;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn a_flag_is_read_every_way_the_server_reads_it() {
        let a = s(&["-addr", "1.2.3.4:8443", "--data=/d", "-public-url", "https://x"]);
        assert_eq!(flag_in(&a, "addr"), Some("1.2.3.4:8443"));
        assert_eq!(flag_in(&a, "data"), Some("/d"));
        assert_eq!(flag_in(&a, "public-url"), Some("https://x"));
        assert_eq!(flag_in(&a, "tls-cert"), None);
        // The last one wins, and a value that looks like a flag name is a value.
        assert_eq!(flag_in(&s(&["-addr", "a:1", "-addr", "b:2"]), "addr"), Some("b:2"));
        assert_eq!(flag_in(&s(&["-hub-url", "addr"]), "addr"), None);
    }

    #[test]
    fn a_first_install_is_install_sh_local_mode() {
        let o = fresh(&test_paths(), Some("/Users/me/.npm/bin/claude"));
        assert_eq!(o.flag("addr"), Some("127.0.0.1:8443"));
        assert_eq!(o.flag("data"), Some("/Users/me/.kunai"));
        assert_eq!(o.flag("public-url"), Some("http://localhost:8443"));
        assert_eq!(o.log, "/Users/me/.kunai/kunai.log");
        let path = &o.env["PATH"];
        assert!(path.starts_with("/Users/me/.npm/bin:/Users/me/.local/bin:/opt/homebrew/bin"), "{path}");
        assert!(path.ends_with("/usr/sbin:/sbin"));
    }

    #[test]
    fn the_path_has_no_repeats_and_works_without_claude() {
        let p = default_path(Path::new("/Users/me"), Some("/opt/homebrew/bin"));
        assert_eq!(p, "/opt/homebrew/bin:/Users/me/.local/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin");
        assert!(default_path(Path::new("/Users/me"), None).starts_with("/Users/me/.local/bin:"));
    }

    #[test]
    fn the_file_is_what_the_server_reads() {
        let o = fresh(&test_paths(), None);
        let v: serde_json::Value = serde_json::from_str(&o.to_json()).unwrap();
        assert!(v["args"].is_array());
        assert!(v["env"]["PATH"].is_string());
        assert_eq!(v["log"], "/Users/me/.kunai/kunai.log");
        let back: ServerOptions = serde_json::from_str(&o.to_json()).unwrap();
        assert_eq!(back, o);
    }

    #[test]
    fn port_comes_from_the_address() {
        assert_eq!(port_of(Some("100.64.0.9:9443")), 9443);
        assert_eq!(port_of(Some("[::1]:8443")), 8443);
        assert_eq!(port_of(None), 8443);
        assert_eq!(port_of(Some("nonsense")), 8443);
    }
}
