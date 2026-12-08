//! A run's steps as they happen: what started when, how far it got, what
//! the tool printed and how each step ended. The window shows them under
//! each run; the command line prints them as they come.

use std::sync::Mutex;
use std::time::Instant;

/// Output lines kept per step; the oldest go first.
const KEEP_LINES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Running,
    Done,
    Warning,
    Failed,
    Skipped,
}

impl From<crate::action::Status> for Outcome {
    fn from(status: crate::action::Status) -> Self {
        use crate::action::Status;
        match status {
            Status::Success => Outcome::Done,
            Status::Warning => Outcome::Warning,
            Status::Failed => Outcome::Failed,
            Status::Skipped => Outcome::Skipped,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Step {
    pub text: String,
    /// Milliseconds from the start of the run.
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    pub outcome: Outcome,
    /// 0 to 1, when the step knows how far along it is.
    pub progress: Option<f32>,
    /// One line on how it is going or how it ended.
    pub detail: String,
    /// What the tool printed, newest last.
    pub lines: Vec<String>,
}

impl Step {
    pub fn duration_ms(&self, now_ms: u64) -> u64 {
        self.ended_ms.unwrap_or(now_ms).saturating_sub(self.started_ms)
    }
}

#[derive(Debug)]
pub struct Steps {
    started: Instant,
    list: Mutex<Vec<Step>>,
    /// Print each step to standard error as well (the command line).
    echo: bool,
}

impl Default for Steps {
    fn default() -> Self {
        Self::new()
    }
}

impl Steps {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            list: Mutex::new(Vec::new()),
            echo: false,
        }
    }

    /// Steps that are also printed, for the command line.
    pub fn echoing() -> Self {
        Self { echo: true, ..Self::new() }
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn with<R>(&self, f: impl FnOnce(&mut Vec<Step>) -> R) -> R {
        let mut list = self.list.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut list)
    }

    /// Starts a step. One still running is finished as done.
    pub fn begin(&self, text: impl Into<String>) {
        let text = text.into();
        if self.echo {
            eprintln!("  {text}");
        }
        let now = self.elapsed_ms();
        self.with(|list| {
            if let Some(last) = list.last_mut().filter(|s| s.outcome == Outcome::Running) {
                last.outcome = Outcome::Done;
                last.ended_ms = Some(now);
                last.progress = None;
            }
            list.push(Step {
                text,
                started_ms: now,
                ended_ms: None,
                outcome: Outcome::Running,
                progress: None,
                detail: String::new(),
                lines: Vec::new(),
            });
        });
    }

    /// How far the running step is, and a line on what it is doing.
    pub fn progress(&self, fraction: Option<f32>, detail: impl Into<String>) {
        let detail = detail.into();
        self.with(|list| {
            if let Some(s) = list.last_mut().filter(|s| s.outcome == Outcome::Running) {
                s.progress = fraction.map(|f| f.clamp(0.0, 1.0));
                if !detail.is_empty() {
                    s.detail = detail;
                }
            }
        });
    }

    /// A line of output from the running step's tool.
    pub fn line(&self, text: &str) {
        let text = text.trim_end();
        if text.trim().is_empty() {
            return;
        }
        if self.echo {
            eprintln!("    {text}");
        }
        self.with(|list| {
            if let Some(s) = list.last_mut() {
                if s.lines.len() == KEEP_LINES {
                    s.lines.remove(0);
                }
                s.lines.push(text.to_string());
            }
        });
    }

    /// Ends the running step.
    pub fn finish(&self, outcome: Outcome, detail: impl Into<String>) {
        let detail = detail.into();
        if self.echo && !detail.is_empty() {
            eprintln!("    {detail}");
        }
        let now = self.elapsed_ms();
        self.with(|list| {
            if let Some(s) = list.last_mut().filter(|s| s.outcome == Outcome::Running) {
                s.outcome = outcome;
                s.ended_ms = Some(now);
                s.progress = None;
                if !detail.is_empty() {
                    s.detail = detail;
                }
            }
        });
    }

    /// A step that is over as soon as it is written: a fact found on the way.
    pub fn note(&self, outcome: Outcome, text: impl Into<String>, detail: impl Into<String>) {
        self.begin(text);
        self.finish(outcome, detail);
    }

    pub fn snapshot(&self) -> Vec<Step> {
        self.with(|list| list.clone())
    }

    /// The running step's text, for a one-line progress label.
    pub fn current(&self) -> Option<String> {
        self.with(|list| list.last().filter(|s| s.outcome == Outcome::Running).map(|s| s.text.clone()))
    }

    pub fn is_empty(&self) -> bool {
        self.with(|list| list.is_empty())
    }

    /// Everything as plain text, for copying into a message or a forum post.
    pub fn as_text(&self) -> String {
        let now = self.elapsed_ms();
        let mut out = String::new();
        for s in self.snapshot() {
            out.push_str(&format!(
                "[{}] {} ({:?}, {})\n",
                clock(s.started_ms),
                s.text,
                s.outcome,
                clock(s.duration_ms(now))
            ));
            if !s.detail.is_empty() {
                out.push_str(&format!("    {}\n", s.detail));
            }
            for line in &s.lines {
                out.push_str(&format!("    | {line}\n"));
            }
        }
        out
    }
}

/// "0:07", "12:30", "1:02:03".
pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_finish_in_order_and_keep_their_output() {
        let s = Steps::new();
        s.begin("Download");
        s.progress(Some(0.5), "1 of 2");
        s.line("  first line  ");
        s.line("   ");
        s.begin("Install");
        s.finish(Outcome::Failed, "0x80070005");
        s.line("after the end, still attached to the last step");
        let list = s.snapshot();
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].outcome, list[0].progress), (Outcome::Done, None));
        assert_eq!(list[0].detail, "1 of 2");
        assert_eq!(list[0].lines, ["  first line"]);
        assert_eq!((list[1].outcome, list[1].detail.as_str()), (Outcome::Failed, "0x80070005"));
        assert_eq!(list[1].lines.len(), 1);
        assert!(s.current().is_none());
        assert!(s.as_text().contains("Install (Failed"));
    }

    #[test]
    fn output_is_capped_and_progress_clamped() {
        let s = Steps::new();
        s.begin("Scan");
        for i in 0..250 {
            s.line(&format!("line {i}"));
        }
        s.progress(Some(3.0), "");
        let step = &s.snapshot()[0];
        assert_eq!(step.lines.len(), KEEP_LINES);
        assert_eq!(step.lines[0], "line 50");
        assert_eq!(step.progress, Some(1.0));
        assert_eq!(s.current().as_deref(), Some("Scan"));
    }

    #[test]
    fn clock_reads_like_a_stopwatch() {
        assert_eq!(clock(7_400), "0:07");
        assert_eq!(clock(750_000), "12:30");
        assert_eq!(clock(3_723_000), "1:02:03");
    }
}
