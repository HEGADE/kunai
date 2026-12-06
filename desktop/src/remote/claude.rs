// Claude Code on the machine being added: installed with Anthropic's own
// native installer, fetched by that machine from Anthropic (nothing of Claude
// Code is carried in this app), and checked by asking it its version.

use super::known_hosts::KnownHosts;
use super::plan;
use super::ssh::{Session, Target};

/// Anthropic's installer, as its setup page gives it for macOS and Linux.
pub const INSTALL_URL: &str = "https://claude.ai/install.sh";

/// Installs Claude Code with Anthropic's official native installer, the
/// command its setup page gives for macOS and Linux
/// (`curl -fsSL https://claude.ai/install.sh | bash`), with wget standing in
/// for a machine that has no curl. It needs no admin rights: it writes under
/// ~/.local. Nothing of Claude Code is carried in this app; the machine
/// fetches it from Anthropic. Refused on any other system, with the reason.
pub fn install_command(os: &str) -> Result<String, String> {
    match os {
        "Darwin" | "Linux" => Ok(format!(
            "{{ if command -v curl >/dev/null 2>&1; then curl -fsSL {u}; else wget -qO- {u}; fi; }} | bash 2>&1",
            u = INSTALL_URL
        )),
        "" => Err("Could not tell what system this machine runs, so Claude Code was not installed.".into()),
        o => Err(format!("Claude Code's installer here is for macOS and Linux, and this machine runs {o}. Install Claude Code there by hand.")),
    }
}

/// Asks the installed Claude Code its version. The native installer puts it
/// in ~/.local/bin, which a non-login shell over SSH often lacks on PATH, so
/// that path is asked first, by name.
pub const VERIFY: &str = "\"$HOME/.local/bin/claude\" --version 2>/dev/null || claude --version 2>/dev/null";

/// The version `claude --version` printed ("2.1.211 (Claude Code)"), or None
/// when what came back is not one.
pub fn parse_version(out: &str) -> Option<String> {
    out.lines().map(str::trim).find(|l| l.chars().next().is_some_and(|c| c.is_ascii_digit()) && l.contains('.')).map(str::to_string)
}

/// Installs Claude Code with Anthropic's installer and asks it its version
/// afterwards. Ok(version), or why not with the installer's last lines.
pub fn install(t: &Target, store: &KnownHosts, os: &str) -> Result<String, (String, Vec<String>)> {
    let cmd = install_command(os).map_err(|e| (e, vec![]))?;
    let s = Session::connect(t, store).map_err(|e| (e.to_string(), vec![]))?;
    let out = s.run(&cmd, None).map_err(|e| (format!("The connection dropped while it ran: {e}"), vec![]))?;
    let check = s.run(VERIFY, None).ok().map(|o| o.text).unwrap_or_default();
    match parse_version(&check) {
        Some(v) => Ok(v),
        None => Err((
            match out.code {
                Some(0) => "Its installer finished, but there is no claude command there afterwards.".to_string(),
                Some(c) => format!("Its installer stopped (exit {c})."),
                None => "Its installer ended without an exit status.".to_string(),
            },
            plan::last_lines(&out.text, 4),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_is_installed_with_anthropics_own_command() {
        let c = install_command("Darwin").unwrap();
        assert!(c.contains("curl -fsSL https://claude.ai/install.sh"), "{c}");
        assert!(c.contains("| bash"), "{c}");
        assert_eq!(install_command("Linux").unwrap(), c);
        let e = install_command("FreeBSD").unwrap_err();
        assert!(e.contains("macOS and Linux") && e.contains("FreeBSD"), "{e}");
        assert!(install_command("").is_err());
        assert!(VERIFY.starts_with("\"$HOME/.local/bin/claude\" --version"));
    }

    #[test]
    fn claude_version_is_read_back() {
        assert_eq!(parse_version("2.1.211 (Claude Code)\n").as_deref(), Some("2.1.211 (Claude Code)"));
        assert_eq!(parse_version("warning: something\n2.1.89 (Claude Code)").as_deref(), Some("2.1.89 (Claude Code)"));
        assert_eq!(parse_version(""), None);
        assert_eq!(parse_version("bash: claude: command not found"), None);
        assert_eq!(super::plan::last_lines("a\n\nb\nc\nd\n", 2), vec!["c".to_string(), "d".to_string()]);
    }
}
