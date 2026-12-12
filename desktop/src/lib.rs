// kunai desktop: a native client for a kunai server, built on GPUI.
//
// The server stays the single source of truth; this window is one more client
// beside the phone and the browser, speaking the same REST and WebSocket API.
//
// Who owns what (so parallel work never collides):
//   api/, app.rs, ui/shell/          the data side: server client, state, sidebar, window
//   ui/conversation/, ui/composer/   the conversation side: rendering the model, the message box
//   model.rs, theme.rs, assets.rs    shared contract: change only with both sides in mind

pub mod api;
pub mod app;
pub mod assets;
pub mod config;
pub mod drive;
pub mod hotkey;
pub mod local;
pub mod menus;
pub mod model;
pub mod perf;
pub mod privacy;
pub mod remote;
pub mod sound;
pub mod telemetry;
pub mod theme;
pub mod ui;
pub mod update;
pub mod userdirs;
pub mod voice;
