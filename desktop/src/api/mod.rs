// The kunai server client: REST (/api/...) and the per-session WebSocket
// (/ws/app/{id}?since=<seq>). Wire types mirror internal/session/protocol.go
// and web/src/lib/types.ts; they are mapped into crate::model for the UI.
//
// All network I/O runs on background threads (blocking ureq and tungstenite);
// results reach the UI on async channels the shell awaits from `cx.spawn`.
//
//   wire     the JSON shapes
//   rest     blocking REST client
//   socket   one session's socket thread: reconnect with since, dedupe, send
//   poller   the list poll thread (sessions, history, stats, usage)
//   reach    whether a machine answers: online, offline, or not known yet
//   chat     a session's event reducer and its mapping into model::Conversation
//   sidebar  the lists mapped into sidebar rows
//   usage    the Usage screen: cost report, fleet, quota
//   reviews  the Reviews screen: pull requests and review drafts
//   worktrees  a checkout of its own for a session: make, land, remove
//   xray     the X-ray screen: where an agent's tokens went, one session taken apart
//   battery  the battery as a machine row and the Power page read it

pub mod battery;
pub mod chat;
pub mod poller;
pub mod reach;
pub mod rest;
pub mod reviews;
pub mod settings;
pub mod sidebar;
pub mod sidebartree;
pub mod busyfixture;
pub mod tracefixture;
pub mod tracesum;
pub mod socket;
pub mod usage;
pub mod worktrees;
pub mod wire;
pub mod xray;

pub use rest::Client;
