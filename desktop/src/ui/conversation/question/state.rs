// What a question card has been told so far, apart from drawing it: which
// question is showing, what is picked on each, and what that adds up to as an
// answer. Pure, so the rules that decide what is sent are tested here rather
// than through a window.
//
// The rules (the web's QuestionForm, made exact for the single-choice case):
// - A single-choice question has one answer. "Other" is one more choice, so
//   picking an option turns it off and typing into it clears the option; the
//   web joined both, which sent "Centre it, actually neither" for a radio.
// - A multi-choice question sends every option ticked, in the order the
//   question lists them, then the typed answer if "Other" is ticked.
// - A question left unanswered is left out; nothing answered at all declines.

use crate::model::Question;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picks {
    /// Indices into the question's options.
    pub options: Vec<usize>,
    /// What is typed into "Other", kept while it is switched off so turning it
    /// back on does not lose it.
    pub other: String,
    pub other_on: bool,
}

#[derive(Clone, Debug)]
pub struct QuestionState {
    pub step: usize,
    pub picks: Vec<Picks>,
    multi: Vec<bool>,
    labels: Vec<Vec<String>>,
}

impl QuestionState {
    pub fn new(questions: &[Question]) -> Self {
        Self {
            step: 0,
            picks: vec![Picks::default(); questions.len()],
            multi: questions.iter().map(|q| q.multi).collect(),
            labels: questions.iter().map(|q| q.options.iter().map(|o| o.label.clone()).collect()).collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.picks.len()
    }

    pub fn last(&self) -> bool {
        self.step + 1 >= self.len()
    }

    pub fn multi(&self) -> bool {
        self.multi.get(self.step).copied().unwrap_or(false)
    }

    pub fn options(&self) -> usize {
        self.labels.get(self.step).map(Vec::len).unwrap_or(0)
    }

    pub fn current(&self) -> &Picks {
        &self.picks[self.step.min(self.len().saturating_sub(1))]
    }

    fn current_mut(&mut self) -> &mut Picks {
        let s = self.step.min(self.len().saturating_sub(1));
        &mut self.picks[s]
    }

    /// Picks option `i` of the current question: a single choice replaces
    /// whatever was chosen (Other included), a multiple one toggles it.
    pub fn pick(&mut self, i: usize) {
        if i >= self.options() {
            return;
        }
        let multi = self.multi();
        let p = self.current_mut();
        if multi {
            if let Some(at) = p.options.iter().position(|o| *o == i) {
                p.options.remove(at);
            } else {
                p.options.push(i);
                p.options.sort_unstable();
            }
        } else {
            p.options = vec![i];
            p.other_on = false;
        }
    }

    /// Whether a pick of option `i` should move straight on to the next
    /// question: only a single choice, and never from the last question, which
    /// is what Submit sends (an answer cannot be taken back once it is sent).
    pub fn advances_on_pick(&self) -> bool {
        !self.multi() && !self.last()
    }

    /// Switches "Other" on (or, for a multiple choice, toggles it).
    pub fn toggle_other(&mut self) {
        let multi = self.multi();
        let p = self.current_mut();
        if multi {
            p.other_on = !p.other_on;
        } else {
            p.other_on = true;
            p.options.clear();
        }
    }

    /// What is typed into "Other". Typing switches it on: on a single choice
    /// that is the answer now, so the option chosen before is let go.
    pub fn set_other(&mut self, text: &str) {
        let multi = self.multi();
        let p = self.current_mut();
        if p.other == text {
            return;
        }
        p.other = text.to_string();
        if !text.trim().is_empty() && !p.other_on {
            p.other_on = true;
            if !multi {
                p.options.clear();
            }
        }
    }

    pub fn answer(&self, i: usize) -> String {
        let (Some(p), Some(labels)) = (self.picks.get(i), self.labels.get(i)) else { return String::new() };
        let mut parts: Vec<String> = p.options.iter().filter_map(|o| labels.get(*o).cloned()).collect();
        let other = p.other.trim();
        if p.other_on && !other.is_empty() {
            parts.push(other.to_string());
        }
        parts.join(", ")
    }

    pub fn answered(&self) -> bool {
        !self.answer(self.step).is_empty()
    }

    pub fn go(&mut self, step: usize) {
        self.step = step.min(self.len().saturating_sub(1));
    }

    /// Clears the current question, so moving on leaves it out.
    pub fn clear(&mut self) {
        *self.current_mut() = Picks::default();
    }

    /// Question text -> answer, for every question answered.
    pub fn answers(&self, questions: &[Question]) -> BTreeMap<String, String> {
        questions
            .iter()
            .enumerate()
            .map(|(i, q)| (q.question.clone(), self.answer(i)))
            .filter(|(_, a)| !a.is_empty())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::QuestionOption;

    fn q(text: &str, multi: bool, options: &[&str]) -> Question {
        Question {
            question: text.into(),
            header: String::new(),
            options: options.iter().map(|l| QuestionOption { label: (*l).into(), description: String::new() }).collect(),
            multi,
        }
    }

    #[test]
    fn a_single_choice_has_one_answer_and_other_is_one_of_the_choices() {
        let qs = [q("Where?", false, &["Centre", "Right"])];
        let mut s = QuestionState::new(&qs);
        assert!(!s.answered());
        s.pick(0);
        s.pick(1);
        assert_eq!(s.answer(0), "Right", "a radio replaces, it does not add");
        s.set_other("Neither, drop it");
        assert_eq!(s.answer(0), "Neither, drop it", "typing an answer of your own lets the option go");
        s.pick(0);
        assert_eq!(s.answer(0), "Centre", "and picking an option turns Other off");
        assert_eq!(s.current().other, "Neither, drop it", "without losing what was typed");
        s.toggle_other();
        assert_eq!(s.answer(0), "Neither, drop it");
        // Out of range is ignored rather than sending a label that is not there.
        s.pick(7);
        assert_eq!(s.answer(0), "Neither, drop it");
    }

    #[test]
    fn a_multiple_choice_sends_every_tick_in_the_questions_order() {
        let qs = [q("Checks?", true, &["Tests", "Types", "Lint"])];
        let mut s = QuestionState::new(&qs);
        s.pick(2);
        s.pick(0);
        assert_eq!(s.answer(0), "Tests, Lint");
        s.pick(2);
        assert_eq!(s.answer(0), "Tests", "a second pick unticks");
        s.set_other("e2e");
        assert_eq!(s.answer(0), "Tests, e2e", "Other is one more tick");
        s.toggle_other();
        assert_eq!(s.answer(0), "Tests");
        assert!(!s.advances_on_pick(), "ticking several never moves on by itself");
    }

    #[test]
    fn several_questions_step_and_leave_out_what_was_skipped() {
        let qs = [q("One?", false, &["a", "b"]), q("Two?", true, &["x", "y"]), q("Three?", false, &["m"])];
        let mut s = QuestionState::new(&qs);
        assert!(s.advances_on_pick(), "a single choice that is not the last moves on");
        s.pick(1);
        s.go(1);
        s.pick(0);
        s.clear();
        s.go(2);
        assert!(s.last());
        assert!(!s.advances_on_pick(), "the last question waits for Submit");
        s.pick(0);
        let a = s.answers(&qs);
        assert_eq!(a.len(), 2);
        assert_eq!(a["One?"], "b");
        assert_eq!(a["Three?"], "m");
        assert!(!a.contains_key("Two?"), "a cleared question is left out");
        // Going back keeps what was picked.
        s.go(0);
        assert_eq!(s.answer(0), "b");
        s.go(9);
        assert_eq!(s.step, 2, "a step past the end is the last one");
        // Nothing answered at all is an empty map, which declines the ask.
        assert!(QuestionState::new(&qs).answers(&qs).is_empty());
    }
}
