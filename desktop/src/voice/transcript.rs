// What one hold of the mic has typed into the box, and how it changes as
// words are recognised.
//
// The words land at the cursor as they are heard. Settled (final) words stay;
// the still-changing tail (interim) is replaced in place each time the
// recogniser revises it, and becomes settled when it firms up. Escape takes
// back exactly what this hold put there and nothing else.
//
// Pure over a String and byte offsets, so every rule is a unit test.

use std::ops::Range;

/// One hold's text inside the box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dictation {
    /// Where the hold started: the byte offset its text is inserted at.
    anchor: usize,
    /// Settled segments, in the order they were heard.
    finals: Vec<String>,
    /// The tail still being revised.
    interim: String,
    /// What is in the box now, exactly as it was put there, so an edit made
    /// meanwhile (or a send that emptied the box) is noticed rather than
    /// written over.
    shown: String,
    /// Whether the text needs a space before it (the anchor follows a word).
    lead_space: bool,
    /// The person changed the text under us: stop writing into it.
    lost: bool,
}

impl Dictation {
    /// Starts a hold at `cursor` in `content`.
    pub fn new(content: &str, cursor: usize) -> Self {
        let anchor = clamp_to_char(content, cursor);
        let lead_space = content[..anchor].chars().next_back().is_some_and(|c| !c.is_whitespace());
        Dictation { anchor, lead_space, ..Default::default() }
    }

    /// A settled segment: appended, and the interim cleared.
    pub fn push_final(&mut self, content: &mut String, text: &str) -> Option<usize> {
        let t = text.trim();
        if !t.is_empty() {
            self.finals.push(t.to_string());
        }
        self.interim.clear();
        self.apply(content)
    }

    /// The tail as heard so far, replacing the last one.
    pub fn set_interim(&mut self, content: &mut String, text: &str) -> Option<usize> {
        self.interim = text.trim().to_string();
        self.apply(content)
    }

    /// The hold is over and nothing more will come: an interim that never
    /// firmed up is kept as heard (it was on screen; dropping it would lose
    /// words), and a word right after the insertion gets a space.
    pub fn finish(&mut self, content: &mut String) -> Option<usize> {
        if !self.interim.is_empty() {
            let tail = std::mem::take(&mut self.interim);
            self.finals.push(tail);
        }
        let cursor = self.apply(content)?;
        if !self.shown.is_empty() && content[cursor..].chars().next().is_some_and(|c| c.is_alphanumeric()) {
            content.insert(cursor, ' ');
            self.shown.push(' ');
        }
        Some(cursor)
    }

    /// Escape: removes what this hold typed. Returns where the cursor goes.
    pub fn discard(&mut self, content: &mut String) -> Option<usize> {
        self.finals.clear();
        self.interim.clear();
        self.apply(content)
    }

    /// The still-changing words' place in the box, to draw them quieter.
    pub fn interim_range(&self) -> Option<Range<usize>> {
        if self.lost || self.interim.is_empty() {
            return None;
        }
        let end = self.anchor + self.shown.len();
        Some(end - self.interim.len()..end)
    }

    /// Whether anything was heard and kept.
    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// The text this hold should show, from its segments.
    fn render(&self) -> String {
        let mut s = String::new();
        for part in self.finals.iter().chain(std::iter::once(&self.interim)).filter(|p| !p.is_empty()) {
            if !s.is_empty() && !starts_with_closing(part) {
                s.push(' ');
            }
            s.push_str(part);
        }
        if self.lead_space && !s.is_empty() && !starts_with_closing(&s) {
            s.insert(0, ' ');
        }
        s
    }

    /// Writes the current text over what was shown before, and returns the
    /// cursor (the end of the text). None when the box no longer holds what
    /// this hold wrote (edited, or sent), in which case nothing is touched.
    fn apply(&mut self, content: &mut String) -> Option<usize> {
        if self.lost {
            return None;
        }
        if !self.locate(content) {
            self.lost = true;
            return None;
        }
        let next = self.render();
        let range = self.anchor..self.anchor + self.shown.len();
        content.replace_range(range, &next);
        self.shown = next;
        Some(self.anchor + self.shown.len())
    }

    /// Finds the shown text in the box: where it was put, or (after an edit
    /// before it moved it) its last occurrence. False if it is gone.
    fn locate(&mut self, content: &str) -> bool {
        if self.shown.is_empty() {
            self.anchor = clamp_to_char(content, self.anchor);
            return true;
        }
        if content.get(self.anchor..self.anchor + self.shown.len()) == Some(self.shown.as_str()) {
            return true;
        }
        match content.rfind(self.shown.as_str()) {
            Some(at) => {
                self.anchor = at;
                true
            }
            None => false,
        }
    }
}

/// Punctuation that attaches to the word before it, so it takes no space.
fn starts_with_closing(s: &str) -> bool {
    s.chars().next().is_some_and(|c| matches!(c, '.' | ',' | '?' | '!' | ';' | ':' | ')' | '\''))
}

fn clamp_to_char(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interims_are_replaced_and_finals_appended() {
        let mut box_text = String::new();
        let mut d = Dictation::new(&box_text, 0);
        assert_eq!(d.set_interim(&mut box_text, "Use the"), Some(7));
        assert_eq!(d.set_interim(&mut box_text, "Use the listener"), Some(16));
        assert_eq!(box_text, "Use the listener");
        assert_eq!(d.interim_range(), Some(0..16));
        d.push_final(&mut box_text, "Use the listener before opening the funnel");
        assert_eq!(d.interim_range(), None);
        d.set_interim(&mut box_text, "and add");
        d.set_interim(&mut box_text, "and add a test for");
        assert_eq!(box_text, "Use the listener before opening the funnel and add a test for");
        d.push_final(&mut box_text, "and add a test for");
        let c = d.set_interim(&mut box_text, "the first dial").unwrap();
        assert_eq!(box_text, "Use the listener before opening the funnel and add a test for the first dial");
        assert_eq!(c, box_text.len());
        let r = d.interim_range().unwrap();
        assert_eq!(&box_text[r], "the first dial");
    }

    #[test]
    fn text_goes_in_at_the_cursor_with_a_space_after_a_word() {
        let mut box_text = String::from("Fix this. Then ship");
        // Cursor after "this." (offset 9).
        let mut d = Dictation::new(&box_text, 9);
        d.set_interim(&mut box_text, "please");
        assert_eq!(box_text, "Fix this. please Then ship");
        let c = d.finish(&mut box_text).unwrap();
        // "please" settled; the next word was already spaced.
        assert_eq!(box_text, "Fix this. please Then ship");
        assert_eq!(&box_text[..c], "Fix this. please");
    }

    #[test]
    fn a_word_right_after_the_insertion_is_spaced_on_finish() {
        let mut box_text = String::from("helloworld");
        let mut d = Dictation::new(&box_text, 5);
        d.push_final(&mut box_text, "big");
        assert_eq!(box_text, "hello bigworld");
        d.finish(&mut box_text);
        assert_eq!(box_text, "hello big world");
    }

    #[test]
    fn escape_removes_only_this_holds_text() {
        let mut box_text = String::from("Keep me ");
        let mut d = Dictation::new(&box_text, box_text.len());
        d.push_final(&mut box_text, "one two");
        d.set_interim(&mut box_text, "three");
        assert_eq!(box_text, "Keep me one two three");
        let c = d.discard(&mut box_text).unwrap();
        assert_eq!(box_text, "Keep me ");
        assert_eq!(c, 8);
        assert!(d.is_empty());
    }

    #[test]
    fn an_earlier_holds_text_survives_a_later_escape() {
        let mut box_text = String::new();
        let mut first = Dictation::new(&box_text, 0);
        first.push_final(&mut box_text, "First thought.");
        first.finish(&mut box_text);
        let mut second = Dictation::new(&box_text, box_text.len());
        second.set_interim(&mut box_text, "second");
        assert_eq!(box_text, "First thought. second");
        second.discard(&mut box_text);
        assert_eq!(box_text, "First thought.");
    }

    #[test]
    fn punctuation_attaches_without_a_space() {
        let mut box_text = String::new();
        let mut d = Dictation::new(&box_text, 0);
        d.push_final(&mut box_text, "Hello");
        d.push_final(&mut box_text, ", world");
        d.push_final(&mut box_text, "?");
        assert_eq!(box_text, "Hello, world?");
    }

    #[test]
    fn empty_finals_change_nothing() {
        let mut box_text = String::new();
        let mut d = Dictation::new(&box_text, 0);
        d.push_final(&mut box_text, "");
        d.push_final(&mut box_text, "   ");
        assert_eq!(box_text, "");
        assert!(d.is_empty());
    }

    #[test]
    fn an_edit_before_the_text_moves_it_and_a_send_stops_it() {
        let mut box_text = String::from("ab");
        let mut d = Dictation::new(&box_text, 2);
        d.set_interim(&mut box_text, "words");
        assert_eq!(box_text, "ab words");
        // The person typed at the start meanwhile.
        box_text.insert_str(0, "XY");
        d.push_final(&mut box_text, "words here");
        assert_eq!(box_text, "XYab words here");
        // Sent: the box was emptied. A late final must not reappear.
        box_text.clear();
        assert_eq!(d.push_final(&mut box_text, "late"), None);
        assert_eq!(box_text, "");
    }

    #[test]
    fn a_cursor_inside_a_character_is_moved_to_its_start() {
        let mut box_text = String::from("caf\u{e9}");
        let mut d = Dictation::new(&box_text, 4); // inside the two-byte e-acute
        d.push_final(&mut box_text, "x");
        assert_eq!(box_text, "caf x\u{e9}");
    }
}
