// One run of kunai's installer as the sheet reads it: the stages it reports,
// its address, and its last words when it stops. Pure, like model.rs.

use super::model::Mark;
use crate::remote::Event;
use crate::remote::plan::{self, Phase, Said};

/// One run of kunai's installer, as the sheet reads it.
#[derive(Default, Debug)]
pub struct Run {
    pub started: bool,
    pub phases: Vec<(Phase, Mark)>,
    pub fetching: Option<String>,
    pub log: Vec<String>,
    pub sign_in: Option<String>,
    pub signed_in: bool,
    pub certifying: bool,
    pub phone: Option<String>,
    pub no_phone: Option<String>,
    pub local_only: bool,
    pub no_linger: bool,
    pub failed: Option<String>,
    /// The installer's last words before it stopped.
    pub fail_context: Vec<String>,
    pub finished: bool,
}

const LOG_KEEP: usize = 2000;

impl Run {
    pub fn new(tailnet: bool) -> Run {
        Run { phases: Phase::all(tailnet).into_iter().map(|p| (p, Mark::Waiting)).collect(), ..Default::default() }
    }

    pub fn live(&self) -> bool {
        self.phases.iter().any(|(p, m)| *p == Phase::Live && *m == Mark::Done)
    }

    /// How far along, in whole percent, by the stages the installer reported.
    pub fn percent(&self) -> u8 {
        let total = self.phases.len().max(1);
        let done = self.phases.iter().filter(|(_, m)| *m == Mark::Done).count();
        ((done * 100) / total).min(99) as u8
    }

    /// The next stage not yet done is the one under way.
    fn advance(&mut self) {
        if !self.started || self.failed.is_some() {
            return;
        }
        let mut seen_doing = false;
        for (_, m) in self.phases.iter_mut() {
            match *m {
                Mark::Done => {}
                _ if !seen_doing => {
                    *m = Mark::Doing;
                    seen_doing = true;
                }
                _ => *m = Mark::Waiting,
            }
        }
    }

    pub fn apply(&mut self, e: Event) {
        match e {
            Event::KunaiStarted => {
                self.started = true;
                self.advance();
            }
            Event::Line(l) => {
                self.log.push(l);
                if self.log.len() > LOG_KEEP {
                    self.log.drain(..self.log.len() - LOG_KEEP);
                }
            }
            Event::Said(s) => self.said(s),
            Event::Finished(res) => {
                self.finished = true;
                match res {
                    Ok(Some(0)) => {}
                    Ok(code) if self.failed.is_none() && !(self.live() && self.phone.is_some()) => {
                        self.failed = Some(match code {
                            Some(c) => format!("The installer stopped (exit {c}) without saying why."),
                            None => "The connection closed before the installer finished.".into(),
                        });
                        self.fail_context = plan::last_lines(&self.log.join("\n"), 4);
                    }
                    Ok(_) => {}
                    Err(e) => {
                        if self.failed.is_none() {
                            self.failed = Some(e);
                        }
                    }
                }
                if self.failed.is_some() {
                    for x in self.phases.iter_mut().filter(|(_, m)| *m == Mark::Doing) {
                        x.1 = Mark::Failed;
                    }
                }
            }
        }
    }

    fn said(&mut self, s: Said) {
        match s {
            Said::Done(p) => {
                if let Some(x) = self.phases.iter_mut().find(|(q, _)| *q == p) {
                    x.1 = Mark::Done;
                }
                // A certificate that would not mint drops the step.
                if p == Phase::Service {
                    for x in self.phases.iter_mut().filter(|(q, m)| *q == Phase::Certificate && *m != Mark::Done) {
                        x.1 = Mark::Done;
                    }
                }
                self.advance();
            }
            Said::Fetching(f) => self.fetching = Some(f),
            Said::SignIn(u) => self.sign_in = Some(u),
            Said::SignedIn => self.signed_in = true,
            Said::Certifying => {
                self.signed_in = true;
                self.certifying = true;
            }
            Said::Phone(u) => self.phone = Some(u),
            Said::NoPhone(r) => self.no_phone = Some(r),
            Said::NoLinger => self.no_linger = true,
            Said::LocalOnly => {
                self.local_only = true;
                self.phases.retain(|(p, _)| *p != Phase::Certificate);
            }
            Said::Failed(r) => {
                // "see log above" means a terminal nobody here has; the lines
                // it means are the last few before it, shown with it.
                self.failed = Some(r.replace(" (see log above)", "").replace(" (see above)", ""));
                let mut last: Vec<String> = self
                    .log
                    .iter()
                    .rev()
                    .take_while(|l| plan::read_line(l).is_none())
                    .filter(|l| !l.trim().is_empty())
                    .take(4)
                    .map(|l| l.trim().to_string())
                    .collect();
                last.reverse();
                self.fail_context = last;
            }
        }
    }
}
