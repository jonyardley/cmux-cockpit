//! The Loops section (issue #453): one row per Ostinato loop, across
//! every record the runner hands on, not only those a workspace carries.
//! A loop shows while it runs, while a park of its record still waits on
//! Jon (one not dismissed in Needs you), and for 12 hours after it ends. Asking loops come first, then
//! running, then ended, each by project name. Each row carries the run's
//! card (card.rs) and what the card lacks: a mini row per issue, the
//! attempt's time and the day's spend against their caps, and each
//! waiting park's whole question with the line that answers it.
//! A record that read no line has no run to place and is left out; one
//! that broke after a run began shows, its card naming the line.

use serde::Serialize;

use super::card::{Gauge, RunCard, gauges, reason_words, run_card, stage_word, web_link};
use super::line::Outcome;
use super::run::{Attempt, Park, Phase, RunState};
use super::{Ostinato, Record};
use crate::js::num_text;
use crate::theme::Token;
use crate::time::fmt_elapsed;

/// How long an ended loop with nothing waiting stays in the section.
pub const RECENT_SECS: f64 = 12.0 * 3600.0;

/// Where a loop stands, in the section's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, facet::Facet)]
#[repr(u8)]
pub enum LoopKind {
    /// A park of its record waits on Jon, whether the run ended or not.
    Asking,
    Running,
    Ended,
}

/// An issue the run picked, from its newest attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, facet::Facet)]
pub struct LoopIssue {
    /// Its key, "app-two#39".
    pub item: String,
    /// The number after the key's "#"; None when it has none.
    pub number: Option<u64>,
    /// "Built", "Asking", "Draft", "Stalled", "No end written".
    pub stage: String,
    pub attempt: u32,
    /// Blue while it works, clay while it asks or is parked, green once
    /// drafted, faint with no end written, else meta text.
    pub ink: Token,
    /// Where a tap goes: its issue.
    pub url: Option<String>,
}

/// A park that waits on Jon.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, facet::Facet)]
pub struct LoopPark {
    pub item: String,
    /// Why, in words: "needs a decision".
    pub reason: String,
    /// The whole question, never clipped.
    pub question: String,
    /// What Jon copies to answer: "osti answer --issue 39"; None when
    /// the item has no plain issue number, and no copy line shows.
    pub copy: Option<String>,
    /// How long it has waited: "12m".
    pub waited: String,
    /// The loop could not tell the owner on the issue.
    pub unannounced: bool,
}

/// One loop in the section.
#[derive(Debug, Clone, PartialEq, Serialize, facet::Facet)]
pub struct LoopRow {
    /// Its record's project as the runner keys it, `owner/repo` in lower
    /// case: the row's key.
    pub key: String,
    /// The repo's name, "app-two".
    pub project: String,
    pub kind: LoopKind,
    /// How long the run has gone, from its start to the clock or to its
    /// end: "1h 30m"; "" with no start known.
    pub elapsed: String,
    /// "1 parked, asking, 3 of 5 issues".
    pub status: String,
    pub status_ink: Token,
    /// The run's card, as a workspace's would draw it, less any park
    /// dismissed in Needs you, so its words agree with the row's.
    pub card: RunCard,
    /// One per issue, in the order they were picked.
    pub issues: Vec<LoopIssue>,
    /// The attempt's time against `session_hours`, while one runs.
    pub time: Option<Gauge>,
    /// The day's spend against `spend_24h_usd`: "$14.20 of $40".
    pub spend: Gauge,
    /// Every park of the record still waiting, oldest first.
    pub parks: Vec<LoopPark>,
}

/// The number after an item key's last "#", digits only.
fn number_of(item: &str) -> Option<u64> {
    let (_, n) = item.rsplit_once('#')?;
    let digits = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| n.parse().ok()).flatten()
}

/// The line that answers a park on `item`, for Jon to paste in a
/// terminal: built from the item's number alone, so no text a record
/// holds reaches the shell; None when the item has no plain number.
pub fn answer_line(item: &str) -> Option<String> {
    number_of(item).map(|n| format!("osti answer --issue {n}"))
}

/// The issue's stage and ink, from its newest attempt.
fn issue_stage(run: &RunState, a: &Attempt) -> (String, Token) {
    if run.waiting.iter().any(|p| p.item == a.item) {
        return ("Asking".to_string(), Token::ClayText);
    }
    let Some(end) = &a.ended else {
        // Parked with no end line yet, the park dismissed: still parked.
        if run
            .parks
            .iter()
            .any(|p| p.item == a.item && p.at >= a.started)
        {
            return ("Parked".to_string(), Token::ClayText);
        }
        if run.phase != Phase::Running {
            return ("No end written".to_string(), Token::Faint);
        }
        let word = a
            .last_stage
            .as_ref()
            .map_or_else(|| "Picked".to_string(), |m| stage_word(&m.stage));
        return (word, Token::BlueText);
    };
    match &end.outcome {
        Outcome::Draft => ("Draft".to_string(), Token::MergeText),
        Outcome::Parked => ("Parked".to_string(), Token::ClayText),
        Outcome::Capped => ("Stopped at its cap".to_string(), Token::MetaText),
        other => (capitalised(&reason_words(other.as_str())), Token::MetaText),
    }
}

/// One mini row per item, in pick order, from its newest attempt.
fn issues(run: &RunState) -> Vec<LoopIssue> {
    let mut out: Vec<LoopIssue> = Vec::new();
    for first in &run.attempts {
        if out.iter().any(|r| r.item == first.item) {
            continue;
        }
        let a = newest(run, &first.item).unwrap_or(first);
        let (stage, ink) = issue_stage(run, a);
        out.push(LoopIssue {
            item: a.item.clone(),
            number: number_of(&a.item),
            stage,
            attempt: a.attempt,
            ink,
            url: a.url.as_deref().or(first.url.as_deref()).and_then(web_link),
        });
    }
    out
}

fn newest<'a>(run: &'a RunState, item: &str) -> Option<&'a Attempt> {
    run.attempts.iter().rev().find(|a| a.item == item)
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().chain(chars).collect::<String>()
    })
}

fn park(p: &Park, now: f64) -> LoopPark {
    LoopPark {
        item: p.item.clone(),
        reason: reason_words(&p.reason),
        question: p.question.clone(),
        copy: answer_line(&p.item),
        waited: fmt_elapsed((now - p.at).max(0.0)),
        unannounced: p.unannounced,
    }
}

/// The row's status line: waiting parks, where it stands, issues picked.
fn status(run: &RunState, kind: LoopKind) -> String {
    let mut parts = Vec::new();
    if !run.waiting.is_empty() {
        parts.push(format!("{} parked", run.waiting.len()));
    }
    parts.push(match (kind, &run.phase) {
        (LoopKind::Asking, _) => "asking".to_string(),
        (_, Phase::Running) => "running".to_string(),
        (_, Phase::Ended { silent: true, .. }) => "no end written".to_string(),
        (_, Phase::Ended { .. }) => "ended".to_string(),
    });
    let noun = |n: f64| if n == 1.0 { "issue" } else { "issues" };
    let picked = run.picked;
    parts.push(match run.caps.issues.filter(|m| *m > 0.0) {
        Some(m) => format!("{picked} of {} {}", num_text(m), noun(m)),
        None => format!("{picked} {}", noun(picked as f64)),
    });
    parts.join(", ")
}

/// The loop's place, or None when the section leaves it out.
fn kind_of(run: &RunState, now: f64) -> Option<LoopKind> {
    if !run.waiting.is_empty() {
        return Some(LoopKind::Asking);
    }
    match run.phase {
        Phase::Running => Some(LoopKind::Running),
        Phase::Ended { at, .. } => (now - at <= RECENT_SECS).then_some(LoopKind::Ended),
    }
}

/// Whether the park at `at` is one a dismissal in `dismissals` covers:
/// a key that names this record's park (wait.rs), at or after it.
fn dismissed(record: &Record, at: f64, dismissals: &[f64]) -> bool {
    dismissals.iter().any(|d| at <= *d && record.parked_at(*d))
}

fn row(key: &str, record: &Record, now: f64, dismissals: &[f64]) -> Option<LoopRow> {
    let mut state = record.state(now);
    if let Some(run) = state.run.as_mut() {
        run.waiting.retain(|p| !dismissed(record, p.at, dismissals));
    }
    let run = state.run.as_ref()?;
    let kind = kind_of(run, now)?;
    let card = run_card(&state, now)?;
    let all = gauges(run, now);
    let find = |label: &str| all.iter().find(|g| g.label == label).cloned();
    let time = find("Attempt").filter(|_| run.phase == Phase::Running);
    let spend = find("Last 24h")?;
    let start = run.started.or(run.attempts.first().map(|a| a.started));
    let end = match run.phase {
        Phase::Running => now,
        Phase::Ended { at, .. } => at,
    };
    let name = run.project.as_deref().unwrap_or(&record.project);
    Some(LoopRow {
        key: key.to_string(),
        project: name.rsplit('/').next().unwrap_or(name).to_string(),
        kind,
        elapsed: start.map_or_else(String::new, |s| fmt_elapsed((end - s).max(0.0))),
        status: status(run, kind),
        status_ink: match kind {
            LoopKind::Asking => Token::ClayText,
            LoopKind::Running => Token::BlueText,
            LoopKind::Ended => Token::MetaText,
        },
        issues: issues(run),
        time,
        spend,
        parks: run.waiting.iter().map(|p| park(p, now)).collect(),
        card,
    })
}

impl Ostinato {
    /// Every loop the section shows at epoch `now`, in its order;
    /// `dismissals` are the park dismissal keys saved on any workspace,
    /// and a park one covers no longer asks here either.
    pub fn loops(&self, now: f64, dismissals: &[f64]) -> Vec<LoopRow> {
        let mut out: Vec<LoopRow> = self
            .records
            .iter()
            .filter_map(|(key, r)| row(key, r, now, dismissals))
            .collect();
        out.sort_by_cached_key(|r| (r.kind, r.project.to_lowercase(), r.key.clone()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ostinato::OstinatoFeed;
    use crate::ostinato::line::RecordText;
    use crate::time::iso_epoch;

    fn at(s: &str) -> f64 {
        iso_epoch(s).unwrap()
    }

    fn line(at: &str, run: &str, rest: &str) -> String {
        format!(r#"{{"v":1,"at":"{at}","run":"{run}",{rest}}}"#)
    }

    fn started(when: &str, run: &str, project: &str) -> String {
        line(
            when,
            run,
            &format!(
                r#""event":"run_started","project":"{project}","caps":{{"issues":5,"session_hours":3,"spend_24h_usd":40}}"#
            ),
        )
    }

    /// Runs from 09:00, picks #7 and reaches built; no end.
    fn running(project: &str) -> String {
        [
            started("2026-12-02T09:00:00Z", "r-a", project),
            line(
                "2026-12-02T09:00:10Z",
                "r-a",
                r#""event":"picked","item":"a#7","url":"https://github.com/x/a/issues/7","attempt":1"#,
            ),
            line(
                "2026-12-02T09:20:00Z",
                "r-a",
                r#""event":"stage","item":"a#7","stage":"built","attempt":1"#,
            ),
        ]
        .join("\n")
    }

    /// Drafts #1, parks #2 unannounced, ends at 10:00.
    fn parked(project: &str) -> String {
        [
            started("2026-12-02T08:00:00Z", "r-b", project),
            line(
                "2026-12-02T08:00:10Z",
                "r-b",
                r#""event":"picked","item":"b#1","attempt":1"#,
            ),
            line(
                "2026-12-02T08:30:00Z",
                "r-b",
                r#""event":"attempt_ended","item":"b#1","outcome":"draft","cost_usd":14.2,"attempt":1"#,
            ),
            line(
                "2026-12-02T08:31:00Z",
                "r-b",
                r#""event":"picked","item":"b#2","attempt":2"#,
            ),
            line(
                "2026-12-02T09:00:00Z",
                "r-b",
                r#""event":"parked","item":"b#2","reason":"needs_decision","question":"Keep the old link?","attempt":2,"unannounced":"true""#,
            ),
            line("2026-12-02T10:00:00Z", "r-b", r#""event":"run_ended""#),
        ]
        .join("\n")
    }

    /// Drafts #3 and ends at 10:00 with nothing waiting.
    fn ended(project: &str) -> String {
        [
            started("2026-12-02T08:00:00Z", "r-c", project),
            line(
                "2026-12-02T08:00:10Z",
                "r-c",
                r#""event":"picked","item":"c#3","attempt":1"#,
            ),
            line(
                "2026-12-02T09:00:00Z",
                "r-c",
                r#""event":"attempt_ended","item":"c#3","outcome":"draft","cost_usd":3,"attempt":1"#,
            ),
            line("2026-12-02T10:00:00Z", "r-c", r#""event":"run_ended""#),
        ]
        .join("\n")
    }

    fn loops(records: &[(&str, String)], now: &str) -> Vec<LoopRow> {
        dismissed_loops(records, now, &[])
    }

    fn dismissed_loops(records: &[(&str, String)], now: &str, keys: &[f64]) -> Vec<LoopRow> {
        let mut o = Ostinato::default();
        o.take(OstinatoFeed {
            records: records
                .iter()
                .map(|(k, t)| ((*k).to_string(), RecordText::from_bytes(t.as_bytes())))
                .collect(),
            ..OstinatoFeed::default()
        });
        o.loops(at(now), keys)
    }

    fn keys(rows: &[LoopRow]) -> Vec<(&str, LoopKind)> {
        rows.iter().map(|r| (r.key.as_str(), r.kind)).collect()
    }

    #[test]
    fn a_running_loop_shows_its_issue_time_and_spend() {
        let rows = loops(&[("x/a", running("x/a"))], "2026-12-02T09:30:00Z");
        let [r] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        assert_eq!((r.project.as_str(), r.kind), ("a", LoopKind::Running));
        assert_eq!(r.elapsed, "30m");
        assert_eq!(r.status, "running, 1 of 5 issues");
        assert_eq!(r.status_ink, Token::BlueText);
        assert_eq!(
            r.issues,
            [LoopIssue {
                item: "a#7".into(),
                number: Some(7),
                stage: "Built".into(),
                attempt: 1,
                ink: Token::BlueText,
                url: Some("https://github.com/x/a/issues/7".into()),
            }]
        );
        assert_eq!(r.time.as_ref().map(|g| g.text.as_str()), Some("29m of 3h"));
        assert_eq!(r.spend.text, "$0.00 of $40");
        assert!(r.parks.is_empty());
    }

    #[test]
    fn an_ended_loop_with_a_waiting_park_shows_long_after() {
        let rows = loops(&[("x/b", parked("x/b"))], "2026-12-03T09:00:00Z");
        let [r] = rows.as_slice() else {
            panic!("{rows:?}")
        };
        assert_eq!(r.kind, LoopKind::Asking);
        assert_eq!(r.status, "1 parked, asking, 2 of 5 issues");
        assert_eq!(r.elapsed, "2h 0m");
        assert!(r.time.is_none());
        let stages: Vec<(&str, &str, Token)> = r
            .issues
            .iter()
            .map(|i| (i.item.as_str(), i.stage.as_str(), i.ink))
            .collect();
        assert_eq!(
            stages,
            [
                ("b#1", "Draft", Token::MergeText),
                ("b#2", "Asking", Token::ClayText)
            ]
        );
        assert_eq!(
            r.parks,
            [LoopPark {
                item: "b#2".into(),
                reason: "needs a decision".into(),
                question: "Keep the old link?".into(),
                copy: Some("osti answer --issue 2".into()),
                waited: "1d".into(),
                unannounced: true,
            }]
        );
    }

    #[test]
    fn a_park_without_the_mark_was_announced() {
        let told = parked("x/b").replace(r#","unannounced":"true""#, "");
        let rows = loops(&[("x/b", told)], "2026-12-02T11:00:00Z");
        assert!(!rows[0].parks[0].unannounced);
    }

    #[test]
    fn a_dismissed_park_stops_asking_and_its_loop_ages_out() {
        let rec = [("x/b", parked("x/b"))];
        let key = [at("2026-12-02T09:00:00Z")];
        let rows = dismissed_loops(&rec, "2026-12-02T11:00:00Z", &key);
        assert_eq!(keys(&rows), [("x/b", LoopKind::Ended)]);
        assert!(rows[0].parks.is_empty());
        assert_eq!(rows[0].status, "ended, 2 of 5 issues");
        assert!(dismissed_loops(&rec, "2026-12-03T09:00:00Z", &key).is_empty());
        // A key naming no park of this record dismisses nothing.
        let other = [at("2026-12-02T09:30:00Z")];
        let rows = dismissed_loops(&rec, "2026-12-03T09:00:00Z", &other);
        assert_eq!(keys(&rows), [("x/b", LoopKind::Asking)]);
    }

    #[test]
    fn a_dismissed_park_with_no_end_line_still_reads_parked() {
        let whole = parked("x/b");
        let open: Vec<&str> = whole.lines().take(5).collect();
        let rows = dismissed_loops(
            &[("x/b", open.join("\n"))],
            "2026-12-02T09:10:00Z",
            &[at("2026-12-02T09:00:00Z")],
        );
        assert_eq!(rows[0].kind, LoopKind::Running);
        let last = rows[0].issues.last().map(|i| (i.stage.as_str(), i.ink));
        assert_eq!(last, Some(("Parked", Token::ClayText)));
    }

    #[test]
    fn a_capital_in_a_project_name_does_not_jump_the_order() {
        let rows = loops(
            &[("x/b", running("x/b")), ("x/a", running("X/A"))],
            "2026-12-02T09:30:00Z",
        );
        let names: Vec<&str> = rows.iter().map(|r| r.project.as_str()).collect();
        assert_eq!(names, ["A", "b"]);
        let rows = loops(
            &[("x/z", running("x/Zeta")), ("x/a", running("x/app"))],
            "2026-12-02T09:30:00Z",
        );
        let names: Vec<&str> = rows.iter().map(|r| r.project.as_str()).collect();
        assert_eq!(names, ["app", "Zeta"]);
    }

    #[test]
    fn an_ended_loop_shows_for_twelve_hours_then_goes() {
        let rec = [("x/c", ended("x/c"))];
        let edge = loops(&rec, "2026-12-02T22:00:00Z");
        assert_eq!(keys(&edge), [("x/c", LoopKind::Ended)], "at 12 hours");
        assert_eq!(edge[0].status, "ended, 1 of 5 issues");
        assert!(loops(&rec, "2026-12-02T22:00:01Z").is_empty(), "just past");
        assert!(loops(&rec, "2026-12-02T23:00:00Z").is_empty(), "13 hours");
    }

    #[test]
    fn asking_comes_first_then_running_then_ended_each_by_name() {
        let rows = loops(
            &[
                ("x/c", ended("x/c")),
                ("x/a", running("x/a")),
                ("x/b", parked("x/b")),
                ("x/d", running("x/d")),
                ("x/0", ended("x/0")),
            ],
            "2026-12-02T10:30:00Z",
        );
        assert_eq!(
            keys(&rows),
            [
                ("x/b", LoopKind::Asking),
                ("x/a", LoopKind::Running),
                ("x/d", LoopKind::Running),
                ("x/0", LoopKind::Ended),
                ("x/c", LoopKind::Ended),
            ]
        );
    }

    #[test]
    fn a_record_with_no_line_read_is_left_out_and_a_torn_one_says_where() {
        let torn = format!("{}\nnot a line\n", running("x/a"));
        let rows = loops(
            &[("x/e", "not a line\n".to_string()), ("x/a", torn)],
            "2026-12-02T09:30:00Z",
        );
        assert_eq!(keys(&rows), [("x/a", LoopKind::Running)]);
        assert_eq!(rows[0].card.error, "Ostinato record unreadable at line 4");
    }

    #[test]
    fn the_answer_line_takes_a_plain_number_or_nothing() {
        assert_eq!(
            answer_line("app-two#39").as_deref(),
            Some("osti answer --issue 39")
        );
        for hostile in [
            "LIN-12",
            "x; touch /tmp/p",
            "a#1; touch /tmp/p",
            "a#$(id)",
            "a#1\nrm -rf ~",
            "a#'1'",
            "a#+1",
            "a#",
        ] {
            assert_eq!(answer_line(hostile), None, "{hostile}");
        }
    }
}
