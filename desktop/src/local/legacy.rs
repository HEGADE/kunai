// The server install.sh set up: its launchd service file read into what the
// app needs to take it over, and the options it ran with carried across.
//
// Everything the old service was told is carried, not only the flags we know
// about today: the program's arguments verbatim (-addr, -public-url, the TLS
// certificate and key, -hub-url, -data, -push-email and anything a person
// added by hand), its environment, and where it logged. The one thing that
// changes is the program, and that is the point.

use super::options::{ServerOptions, default_path, flag_in, port_of};
use super::plist::{self, Value};
use super::{NIGHTLY_LABEL, NIGHTLY_PORT, OLD_LABEL, Paths};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legacy {
    pub label: String,
    /// The program it runs (install.sh's ~/.local/bin/kunai).
    pub program: String,
    /// Everything after the program.
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// StandardErrorPath, else StandardOutPath.
    pub log: String,
}

impl Legacy {
    /// Reads a service file's XML.
    pub fn parse(xml: &str) -> Result<Legacy, String> {
        let v = plist::parse(xml)?;
        let label = v.get("Label").and_then(Value::as_str).unwrap_or_default().to_string();
        let mut argv: Vec<String> = v
            .get("ProgramArguments")
            .and_then(Value::as_array)
            .unwrap_or_default()
            .iter()
            .map(|a| a.as_str().map(str::to_string).ok_or("ProgramArguments holds something that is not text"))
            .collect::<Result<_, _>>()?;
        // launchd runs Program when it is given, with ProgramArguments as argv.
        let program = match v.get("Program").and_then(Value::as_str) {
            Some(p) => p.to_string(),
            None if !argv.is_empty() => argv.remove(0),
            None => return Err("the service names no program".into()),
        };
        if v.get("Program").is_some() && !argv.is_empty() {
            argv.remove(0);
        }
        let env = v
            .get("EnvironmentVariables")
            .and_then(Value::as_dict)
            .unwrap_or_default()
            .iter()
            .filter_map(|(k, x)| x.as_str().map(|s| (k.clone(), s.to_string())))
            .collect();
        let log = ["StandardErrorPath", "StandardOutPath"]
            .iter()
            .find_map(|k| v.get(k).and_then(Value::as_str))
            .unwrap_or_default()
            .to_string();
        Ok(Legacy { label, program, args: argv, env, log })
    }

    pub fn flag(&self, name: &str) -> Option<&str> {
        flag_in(&self.args, name)
    }

    /// Its data dir: -data, else the server's own default.
    pub fn data_dir(&self, paths: &Paths) -> PathBuf {
        self.flag("data").map(PathBuf::from).unwrap_or_else(|| paths.kunai_dir())
    }

    pub fn addr(&self) -> String {
        self.flag("addr").unwrap_or("127.0.0.1:8443").to_string()
    }

    pub fn port(&self) -> u16 {
        port_of(self.flag("addr"))
    }

    fn program_name(&self) -> &str {
        Path::new(&self.program).file_name().and_then(|n| n.to_str()).unwrap_or("")
    }

    /// Why the app must not take this one over, if it must not. Only the
    /// stable install.sh service qualifies: the nightly one is somebody
    /// running new work beside the setup they rely on, and something a person
    /// wrote by hand is theirs.
    pub fn refusal(&self, paths: &Paths) -> Option<String> {
        let nightly_data = self.data_dir(paths).file_name().is_some_and(|n| n == ".kunai-nightly");
        if self.label == NIGHTLY_LABEL || self.program_name() == "kunai-nightly" || nightly_data || self.port() == NIGHTLY_PORT {
            return Some("it is the nightly install".into());
        }
        if self.label != OLD_LABEL {
            return Some(format!("its service is {}, not {OLD_LABEL}", self.label));
        }
        if self.program_name() != "kunai" {
            return Some(format!("it runs {}, not kunai", self.program));
        }
        if super::in_app_bundle(Path::new(&self.program)) {
            return Some("it already runs from an app".into());
        }
        None
    }

    /// The options the app's server starts with in its place.
    pub fn carried(&self, paths: &Paths) -> ServerOptions {
        let mut args = self.args.clone();
        // Said outright, so the file alone says where the data is.
        if self.flag("data").is_none() {
            args.push("-data".into());
            args.push(paths.kunai_dir().display().to_string());
        }
        let mut env = self.env.clone();
        if env.get("PATH").is_none_or(|p| p.is_empty()) {
            env.insert("PATH".into(), default_path(&paths.home, None));
        }
        let log = if self.log.is_empty() { self.data_dir(paths).join("kunai.log").display().to_string() } else { self.log.clone() };
        ServerOptions { args, env, log }
    }
}

// Written in a Mac's paths and shell, which is the only place this runs.
#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;
    use crate::local::test_paths;

    /// The service install.sh wrote on a tailnet Mac, as read on one.
    pub const TAILNET: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>com.kunai.agent</string>
  <key>ProgramArguments</key><array>
    <string>/Users/me/.local/bin/kunai</string>
    <string>-addr</string>
    <string>100.64.0.9:8443</string>
    <string>-data</string>
    <string>/Users/me/.kunai</string>
    <string>-public-url</string>
    <string>https://mac.example.ts.net:8443</string>
    <string>-tls-cert</string>
    <string>/Users/me/.kunai/tls/mac.example.ts.net.crt</string>
    <string>-tls-key</string>
    <string>/Users/me/.kunai/tls/mac.example.ts.net.key</string>
    <string>-hub-url</string>
    <string>https://hub.example.ts.net:8443</string>
  </array>
  <key>EnvironmentVariables</key><dict><key>PATH</key><string>/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin</string></dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>/Users/me/.kunai/kunai.log</string>
  <key>StandardErrorPath</key><string>/Users/me/.kunai/kunai.log</string>
</dict></plist>
"#;

    pub fn tailnet() -> Legacy {
        Legacy::parse(TAILNET).unwrap()
    }

    fn with(label: &str, program: &str, args: &[&str]) -> Legacy {
        Legacy {
            label: label.into(),
            program: program.into(),
            args: args.iter().map(|s| s.to_string()).collect(),
            env: BTreeMap::new(),
            log: String::new(),
        }
    }

    #[test]
    fn reads_a_tailnet_install() {
        let l = tailnet();
        assert_eq!(l.label, "com.kunai.agent");
        assert_eq!(l.program, "/Users/me/.local/bin/kunai");
        assert_eq!(l.addr(), "100.64.0.9:8443");
        assert_eq!(l.port(), 8443);
        assert_eq!(l.log, "/Users/me/.kunai/kunai.log");
        assert_eq!(l.refusal(&test_paths()), None);
    }

    #[test]
    fn carries_every_option_verbatim() {
        let l = tailnet();
        let o = l.carried(&test_paths());
        assert_eq!(o.args, l.args, "nothing added, dropped or reordered");
        for (flag, want) in [
            ("addr", "100.64.0.9:8443"),
            ("public-url", "https://mac.example.ts.net:8443"),
            ("tls-cert", "/Users/me/.kunai/tls/mac.example.ts.net.crt"),
            ("tls-key", "/Users/me/.kunai/tls/mac.example.ts.net.key"),
            ("hub-url", "https://hub.example.ts.net:8443"),
            ("data", "/Users/me/.kunai"),
        ] {
            assert_eq!(o.flag(flag), Some(want), "{flag}");
        }
        assert_eq!(o.env["PATH"], "/Users/me/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin");
        assert_eq!(o.log, "/Users/me/.kunai/kunai.log");
    }

    #[test]
    fn a_bare_install_gets_its_defaults_said_outright() {
        let l = with(OLD_LABEL, "/Users/me/.local/bin/kunai", &["-addr", "127.0.0.1:8443", "-x-unknown", "kept"]);
        let o = l.carried(&test_paths());
        assert_eq!(o.args, ["-addr", "127.0.0.1:8443", "-x-unknown", "kept", "-data", "/Users/me/.kunai"]);
        assert!(o.env["PATH"].contains("/Users/me/.local/bin"));
        assert_eq!(o.log, "/Users/me/.kunai/kunai.log");
    }

    #[test]
    fn never_the_nightly_and_never_something_else() {
        let p = test_paths();
        assert!(with(NIGHTLY_LABEL, "/Users/me/.local/bin/kunai-nightly", &[]).refusal(&p).is_some());
        assert!(with(OLD_LABEL, "/Users/me/.local/bin/kunai-nightly", &[]).refusal(&p).is_some());
        assert!(with(OLD_LABEL, "/Users/me/.local/bin/kunai", &["-data", "/Users/me/.kunai-nightly"]).refusal(&p).is_some());
        assert!(with(OLD_LABEL, "/Users/me/.local/bin/kunai", &["-addr", "127.0.0.1:8444"]).refusal(&p).is_some());
        assert!(with(OLD_LABEL, "/usr/local/bin/something", &[]).refusal(&p).is_some());
        assert!(with(OLD_LABEL, "/Applications/kunai.app/Contents/MacOS/kunai", &[]).refusal(&p).is_some());
        assert!(with(OLD_LABEL, "/opt/kunai/kunai", &[]).refusal(&p).is_none(), "a stable kunai anywhere is still the stable install");
    }

    #[test]
    fn program_key_wins_over_argv0() {
        let xml = r#"<plist><dict><key>Label</key><string>com.kunai.agent</string><key>Program</key><string>/opt/kunai</string><key>ProgramArguments</key><array><string>kunai</string><string>-addr</string><string>127.0.0.1:9</string></array></dict></plist>"#;
        let l = Legacy::parse(xml).unwrap();
        assert_eq!(l.program, "/opt/kunai");
        assert_eq!(l.args, ["-addr", "127.0.0.1:9"]);
        assert!(Legacy::parse("<plist><dict><key>Label</key><string>x</string></dict></plist>").is_err());
    }
}
