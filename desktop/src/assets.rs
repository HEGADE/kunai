// Embedded assets: the Phosphor icons. Use them as
//   svg().path(icon("plus")).size(px(16.)).text_color(t.text2)
// (Phosphor's regular and fill weights; the file names match the web mockups,
// e.g. "caret-down", "shield-warning-fill", "sidebar-simple").

use gpui::{AssetSource, Result, SharedString};
use rust_embed::RustEmbed;
use std::borrow::Cow;

#[derive(RustEmbed)]
#[folder = "assets"]
#[include = "icons/*.svg"]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Self::get(path).map(|f| f.data))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter().filter(|p| p.starts_with(path)).map(|p| p.to_string().into()).collect())
    }
}

/// The asset path of a Phosphor icon by its name.
pub fn icon(name: &str) -> SharedString {
    format!("icons/{name}.svg").into()
}
