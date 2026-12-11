// The mark of the company whose model a session runs on: Anthropic's asterisk
// for a Claude account, OpenAI's knot for Codex, xAI's mark for Grok, and a Z
// for GLM on z.ai. It is how a session on another provider is told apart at a
// glance, on the model button, in the model menu, on sidebar rows and in the
// account switcher.
//
// This is one of the two places the Calm design spends colour on purpose: a
// mark stands for somebody else's product, so it wears that product's own
// colour. Anthropic's clay is the only real hue among them; OpenAI and xAI are
// black marks, and z.ai's own mark is charcoal.
//
// The Claude, OpenAI and xAI paths are the same single-path drawings the web
// uses (web/src/lib/providerMarks.ts). z.ai publishes its mark, a white Z on a
// charcoal square, with no licence, so the Z here is kunai's own plain glyph
// standing for the provider rather than a copy of it. All four are trademarks
// of their owners, used only to say which provider a session runs on.

use crate::assets::icon;
use gpui::{IntoElement, Rgba, Styled, px, rgb, svg};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Brand {
    #[default]
    Claude,
    OpenAi,
    Xai,
    Zai,
    /// A provider kunai has no mark for (Kimi): a neutral glyph, not a guess.
    Other,
}

impl Brand {
    fn asset(self) -> &'static str {
        match self {
            Brand::Claude => "brand-claude",
            Brand::OpenAi => "brand-openai",
            Brand::Xai => "brand-xai",
            Brand::Zai => "brand-zai",
            Brand::Other => "cpu",
        }
    }

    pub fn color(self) -> Rgba {
        // The black marks turn white on a black page: the mark is the
        // identity, not its ink.
        let dark = crate::theme::is_dark();
        rgb(match self {
            Brand::Claude => 0xd97757,
            Brand::OpenAi | Brand::Xai => if dark { 0xf2f2f2 } else { 0x000000 },
            Brand::Zai => if dark { 0xd9d9d9 } else { 0x2d2d2d },
            Brand::Other => if dark { 0x8c8c8c } else { 0x77736b },
        })
    }

    /// What the provider is called, for a menu heading.
    pub fn label(self) -> &'static str {
        match self {
            Brand::Claude => "Claude",
            Brand::OpenAi => "Codex",
            Brand::Xai => "Grok",
            Brand::Zai => "GLM",
            Brand::Other => "Provider",
        }
    }
}

/// The brand of an account or provider. `kind` is what the server says a
/// provider is (/api/stats provider_kinds), the surest answer; then its model,
/// then the name the owner typed, the same substring rule the web uses so
/// "claude-work" and "Shorya's Codex" land right. A Claude account is what
/// anything unrecognised is, since that is what an unnamed account is.
pub fn brand_of(name: &str, kind: Option<&str>, model: Option<&str>) -> Brand {
    match kind.unwrap_or("") {
        "codex" => return Brand::OpenAi,
        "grok" => return Brand::Xai,
        "glm" => return Brand::Zai,
        "kimi" => return Brand::Other,
        _ => {}
    }
    let m = model.unwrap_or("").to_lowercase();
    if !m.is_empty() {
        if ["gpt", "codex", "o1", "o3", "o4"].iter().any(|p| m.starts_with(p)) {
            return Brand::OpenAi;
        }
        if m.starts_with("grok") {
            return Brand::Xai;
        }
        if m.starts_with("glm") {
            return Brand::Zai;
        }
        if m.starts_with("kimi") || m.starts_with("moonshot") {
            return Brand::Other;
        }
    }
    let n = name.to_lowercase();
    if ["codex", "gpt", "openai", "chatgpt"].iter().any(|p| n.contains(p)) {
        Brand::OpenAi
    } else if n.contains("grok") || n.contains("xai") {
        Brand::Xai
    } else if n.contains("glm") || n.contains("z.ai") || n.contains("zhipu") {
        Brand::Zai
    } else if n.contains("kimi") || n.contains("moonshot") {
        Brand::Other
    } else {
        Brand::Claude
    }
}

/// The mark at a size, in its own colour.
pub fn mark(brand: Brand, size: f32) -> impl IntoElement {
    mark_in(brand, size, brand.color())
}

/// The mark at a size in a colour of the caller's choosing: the black marks
/// take the text colour where they sit on a tint.
pub fn mark_in(brand: Brand, size: f32, color: Rgba) -> impl IntoElement {
    svg().flex_none().path(icon(brand.asset())).size(px(size)).text_color(color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_kind_wins_then_the_model_then_the_name() {
        assert_eq!(brand_of("My plan", Some("glm"), None), Brand::Zai);
        assert_eq!(brand_of("Work", None, Some("glm-5.4[1m]")), Brand::Zai);
        assert_eq!(brand_of("Codex 2", None, None), Brand::OpenAi);
        assert_eq!(brand_of("Anything", None, Some("gpt-5.5")), Brand::OpenAi);
        assert_eq!(brand_of("Grok", None, None), Brand::Xai);
        assert_eq!(brand_of("claude-work", None, None), Brand::Claude);
        assert_eq!(brand_of("", None, None), Brand::Claude);
        assert_eq!(brand_of("Kimi", None, None), Brand::Other);
    }

    // Every mark is a file the asset bundle actually carries, or it would draw
    // nothing and the button would have a hole in it.
    #[test]
    fn every_mark_is_bundled() {
        for b in [Brand::Claude, Brand::OpenAi, Brand::Xai, Brand::Zai, Brand::Other] {
            let path = icon(b.asset());
            assert!(crate::assets::Assets::get(&path).is_some(), "{path} is not bundled");
        }
    }
}
