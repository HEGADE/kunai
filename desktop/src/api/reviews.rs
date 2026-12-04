// The Reviews screen's server calls: the GitHub App's state, the open pull
// requests on a repository this machine has checked out, starting a review,
// and everything done to one afterwards (read, post, apply, stop, resume,
// reopen). Shapes mirror web/src/lib/api.ts and internal/server/prreview*.go.
//
// Request bodies are built by small pure functions so a test can pin exactly
// what is sent: posting lands publicly on somebody's pull request under a
// shared bot identity, so its body is not a thing to check by clicking.

use super::rest::Client;
use super::usage::encode;
use super::wire::Meta;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// GET /api/github/app.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct GitHubAppState {
    pub configured: bool,
    pub app_id: String,
    /// Credentials that were fine when saved and are not any more.
    pub error: String,
}

/// One open pull request (prSummary in prreviewapi.go).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PullRequest {
    pub number: i64,
    pub title: String,
    pub author: String,
    pub base_ref: String,
    pub head_sha: String,
    pub draft: bool,
    pub from_fork: bool,
    pub additions: i64,
    pub deletions: i64,
    /// When kunai last reviewed THIS commit, possibly on a colleague's machine.
    pub reviewed_at: Option<String>,
    /// The review THIS machine holds, if any, as the server sees it.
    pub review: Option<PullRequestReview>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PullRequestReview {
    pub session_id: String,
    pub phase: String,
    pub running: bool,
    pub stopped: bool,
    pub findings: i64,
    pub posted: bool,
    pub failed: bool,
    pub stale: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Ground {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Impact {
    pub who: String,
    pub radius: String,
    pub size: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PatchLine {
    pub sign: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Patch {
    pub title: String,
    pub lines: Vec<PatchLine>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct HunkLine {
    /// " ", "+" or "-".
    pub kind: String,
    pub old: i64,
    pub new: i64,
    pub text: String,
    pub focus: bool,
}

/// One finding of the draft, in the server's placement order (`index`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ReviewFinding {
    pub index: usize,
    pub short: String,
    pub patch: Option<Patch>,
    pub grounds: Vec<Ground>,
    pub impact: Option<Impact>,
    pub hunk: Vec<HunkLine>,
    pub file: String,
    pub line: i64,
    pub end_line: i64,
    pub side: String,
    pub title: String,
    pub body: String,
    pub severity: String,
    pub confidence: String,
    pub evidence: String,
    pub verified: bool,
    pub suggestion: String,
    pub inline: bool,
    pub why: String,
}

/// A candidate the verification pass refuted, kept with its reason.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct DroppedFinding {
    pub file: String,
    pub line: i64,
    pub title: String,
    pub severity: String,
    pub why: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SurveyArea {
    pub what: String,
    pub files: Vec<String>,
    pub why: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ReviewSurvey {
    pub intent: String,
    pub areas: Vec<SurveyArea>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ReviewFile {
    pub path: String,
    pub status: String,
    pub additions: i64,
    pub deletions: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PhaseMark {
    pub phase: String,
    pub at: String,
    pub spent_usd: f64,
}

/// GET /api/sessions/{id}/review. `running` and `stopped` are the SERVER's
/// answer and must never be inferred from the session: the verification phase
/// runs in a session of its own, so the review's own session sits idle while
/// the review is still very much working.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ReviewDraft {
    pub owner: String,
    pub repo: String,
    pub number: i64,
    pub title: String,
    pub head_sha: String,
    pub base_ref: String,
    pub from_fork: bool,
    pub posted_url: String,
    pub parse_error: String,
    pub phase: String,
    pub surveyed: bool,
    pub running: Option<bool>,
    pub stopped: bool,
    pub resumable: bool,
    pub candidates_kept: i64,
    pub blocked_session: String,
    pub survey: Option<ReviewSurvey>,
    #[serde(deserialize_with = "null_as_default")]
    pub files: Vec<ReviewFile>,
    #[serde(deserialize_with = "null_as_default")]
    pub timeline: Vec<PhaseMark>,
    #[serde(deserialize_with = "null_as_default")]
    pub clean: Vec<String>,
    pub summary: String,
    #[serde(deserialize_with = "null_as_default")]
    pub findings: Vec<ReviewFinding>,
    #[serde(deserialize_with = "null_as_default")]
    pub dropped: Vec<DroppedFinding>,
}

/// The server writes `null` for an empty list in a few places (a Go nil
/// slice); that is the same as an empty one here.
fn null_as_default<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// One finding as the reader rewrote it. Only the words and the severity: the
/// file and line decide where a comment lands, and the server keeps those.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct ReviewEdit {
    pub index: usize,
    pub title: String,
    pub body: String,
    pub severity: String,
}

/// What applying a suggested change did.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AppliedFix {
    pub file: String,
    pub path: String,
    pub line: i64,
    pub removed: i64,
    pub added: i64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Resumed {
    pub id: String,
    pub phase: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Posted {
    pub url: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Reopened {
    id: String,
}

/// POST /api/github/review.
pub fn start_body(repo: &str, number: i64, requester: &str) -> Value {
    json!({ "repo": repo, "number": number, "requester": requester })
}

/// POST /api/sessions/{id}/review/post. `keep` is every finding NOT
/// dismissed, undecided ones included, and it is always a list: an empty one
/// means "I read everything and dismissed it all", which the server tells
/// apart from a missing one ("send everything").
pub fn post_body(keep: &[usize], edits: &[ReviewEdit], summary: &str) -> Value {
    json!({ "keep": keep, "edits": edits, "summary": summary })
}

/// POST /api/sessions/{id}/review/apply. The file is echoed back as a check
/// on the index, which is a fragile way to name a finding.
pub fn apply_body(index: usize, file: &str) -> Value {
    json!({ "index": index, "file": file })
}

impl Client {
    pub fn github_app(&self) -> Result<GitHubAppState> {
        self.get_json("/api/github/app")
    }

    pub fn pull_requests(&self, repo: &str) -> Result<Vec<PullRequest>> {
        self.get_json(&format!("/api/github/pulls?repo={}", encode(repo)))
    }

    /// Creates the review session; from then on it is an ordinary session.
    pub fn start_review(&self, repo: &str, number: i64, requester: &str) -> Result<Meta> {
        self.post_json("/api/github/review", Some(&start_body(repo, number, requester)))
    }

    pub fn review_draft(&self, id: &str) -> Result<ReviewDraft> {
        self.get_json(&format!("/api/sessions/{id}/review"))
    }

    pub fn post_review(&self, id: &str, keep: &[usize], edits: &[ReviewEdit]) -> Result<Posted> {
        self.post_json(&format!("/api/sessions/{id}/review/post"), Some(&post_body(keep, edits, "")))
    }

    pub fn apply_review_fix(&self, id: &str, index: usize, file: &str) -> Result<AppliedFix> {
        self.post_json(&format!("/api/sessions/{id}/review/apply"), Some(&apply_body(index, file)))
    }

    /// Cancels the RUN, which interrupting a turn does not: the engine feeds
    /// the next phase in at the end of every turn.
    pub fn stop_review(&self, id: &str) -> Result<()> {
        self.post_json::<Value>(&format!("/api/sessions/{id}/review/stop"), None).map(|_| ())
    }

    /// Picks a stopped review up at the phase that did not finish.
    pub fn resume_review(&self, id: &str) -> Result<Resumed> {
        self.post_json(&format!("/api/sessions/{id}/review/resume"), None)
    }

    /// Brings a finished review's session back so it can be asked something.
    /// Idempotent: a live review answers with its own id.
    pub fn reopen_review(&self, id: &str) -> Result<String> {
        self.post_json::<Reopened>(&format!("/api/sessions/{id}/review/reopen"), None).map(|r| r.id)
    }

    /// Ends the review's session (the draft stays on disk).
    pub fn close_session(&self, id: &str) -> Result<()> {
        self.delete(&format!("/api/sessions/{id}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_sends_undecided_findings_and_an_explicit_empty_list() {
        let edits = vec![ReviewEdit { index: 2, title: "T".into(), body: "B".into(), severity: "minor".into() }];
        let want: Value = serde_json::from_str(
            r#"{"edits":[{"body":"B","index":2,"severity":"minor","title":"T"}],"keep":[0,2],"summary":""}"#,
        )
        .unwrap();
        assert_eq!(post_body(&[0, 2], &edits, ""), want);
        // Everything dismissed is an empty list, never a missing one.
        let want: Value = serde_json::from_str(r#"{"edits":[],"keep":[],"summary":""}"#).unwrap();
        assert_eq!(post_body(&[], &[], ""), want);
    }

    #[test]
    fn start_and_apply_bodies() {
        let want: Value = serde_json::from_str(r#"{"number":7,"repo":"/home/me/kunai","requester":""}"#).unwrap();
        assert_eq!(start_body("/home/me/kunai", 7, ""), want);
        let want: Value = serde_json::from_str(r#"{"file":"a/b.go","index":3}"#).unwrap();
        assert_eq!(apply_body(3, "a/b.go"), want);
    }

    #[test]
    fn parses_a_draft_with_nulls() {
        let d: ReviewDraft = serde_json::from_str(
            r#"{"owner":"o","repo":"r","number":6,"clean":null,"dropped":[],"files":null,"timeline":null,
               "running":false,"stopped":true,"resumable":true,"candidates_kept":4,"phase":"verify",
               "findings":[{"index":0,"file":"a.go","line":3,"end_line":0,"title":"t","severity":"major",
               "patch":null,"impact":null,"hunk":[{"kind":"+","new":3,"text":"x","focus":true}]}]}"#,
        )
        .unwrap();
        assert_eq!(d.running, Some(false));
        assert!(d.stopped && d.resumable);
        assert_eq!(d.findings[0].hunk[0].new, 3);
        assert!(d.clean.is_empty());
    }
}
