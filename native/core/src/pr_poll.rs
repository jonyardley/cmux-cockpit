//! The pane's own PR poll (#212): the core decides when each directory's
//! PR is asked for, the shell runs `git` and `gh` for it as
//! scripts/pr-poll.ts does (gh.rs reads what they say), and the answer
//! comes back as an event.
//!
//! The rules, by directory, since every workspace in one directory is on
//! one branch and so shares one call, as the TypeScript asks each
//! directory and branch once:
//!
//! - Asked at most once every FLOOR_SECS, and never while an ask is out.
//! - Again after FLOOR_SECS when its workspaces stirred (an agent's
//!   status moved, its branch changed, it was selected) or its PR's
//!   checks are running; else after IDLE_SECS.
//! - A failed ask backs off, doubling from FLOOR_SECS to BACKOFF_CAP_SECS.
//!   A failure about the repo itself (no GitHub remote) waits the cap.
//! - At most MAX_IN_FLIGHT asks out at once.
//! - A directory on its repo's default branch has no PR, and gh is not
//!   asked (gh.rs, is_default_branch).
//! - A directory that is not a repo, or whose repo has no GitHub remote,
//!   may hold chats that work in another repo by `cd`. Each of its
//!   workspaces that opened a PR (the state file's `prOrigins`) gets a
//!   target of its own, keyed by workspace id, that asks for its newest
//!   PR by URL under the same rules.
//!
//! The answers are held here and made over the state file's `prs` map on
//! every read (overlay), so a new state file never hides a fresher answer.
//! An answer that differs from what the file holds is also written back
//! to it (writes, #300), so the agents panel, which reads only the file,
//! says what the card says: this poll is the one writer of `prs`. A
//! result redraws only when what a card shows of the PR changed (Shown,
//! the lesson from #198).

mod gh;

use std::collections::BTreeMap;

pub use gh::{Ran, answer, answer_url, default_args, gh_args, git_args, view_args};

use serde::{Deserialize, Serialize};

use crate::data::{Data, PrStatus, PullRequest, Workspace};
use crate::js::non_empty;
use crate::merge_wait::ready_time;
use crate::persist::{SavedCheck, SavedPr, SavedPrOrigin, UNTIMED};
use crate::pr_colors::pr_tone;
use crate::prs::{PrHealth, health_of};

/// The shortest wait between two asks for one directory.
pub const FLOOR_SECS: f64 = 30.0;
/// The wait while nothing in the directory stirs and no check is running.
pub const IDLE_SECS: f64 = 300.0;
/// The longest a failing directory waits.
pub const BACKOFF_CAP_SECS: f64 = 600.0;
/// An ask with no answer this long is taken as lost, and may go again.
pub const ANSWER_SECS: f64 = 60.0;
/// The most asks out at once.
pub const MAX_IN_FLIGHT: usize = 2;

/// Why gh gave no PR list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum GhFailure {
    /// The directory's repo is the trouble (not a repo, no GitHub remote).
    Repo,
    /// No gh binary.
    Missing,
    SignedOut,
    /// A timeout, the network, GitHub itself.
    Unavailable,
    /// gh answered with something that is not a PR list.
    Unreadable,
}

impl GhFailure {
    /// The failure as a log word. Never anything gh printed.
    pub fn as_str(self) -> &'static str {
        match self {
            GhFailure::Repo => "repo",
            GhFailure::Missing => "missing",
            GhFailure::SignedOut => "signed-out",
            GhFailure::Unavailable => "unavailable",
            GhFailure::Unreadable => "unreadable",
        }
    }
}

/// What the shell found for one directory.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub enum PollAnswer {
    /// On no branch (a detached HEAD): it has no PR.
    NoBranch,
    /// Not a repo: it has no PR of its own.
    NotRepo,
    /// On the repo's default branch: it has no PR, and gh is not asked.
    DefaultBranch,
    /// git could not say, so what was known stays.
    GitFailed,
    /// gh answered: the branch's PR, or none.
    Answered { branch: String, pr: Option<SavedPr> },
    /// gh did not answer, so what was known stays.
    Failed { branch: String, why: GhFailure },
}

impl PollAnswer {
    /// The answer as a log line's words: no title, branch or gh output.
    pub fn log_word(&self) -> &'static str {
        match self {
            PollAnswer::NoBranch => "no branch",
            PollAnswer::NotRepo => "not a repo",
            PollAnswer::DefaultBranch => "default branch",
            PollAnswer::GitFailed => "git failed",
            PollAnswer::Answered { pr: Some(_), .. } => "found",
            PollAnswer::Answered { pr: None, .. } => "none",
            PollAnswer::Failed { why, .. } => why.as_str(),
        }
    }
}

/// One answer, for the event that brings it back.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct PrPolled {
    /// The ask's directory, or the workspace id an ask by URL is keyed by.
    pub directory: String,
    /// When the ask it answers was made (`PrAsk::asked`), so a late
    /// answer to an ask already made again is told from the current one.
    pub asked: f64,
    pub answer: PollAnswer,
    /// When the shell had the answer, in epoch seconds.
    pub epoch: f64,
}

/// What a card shows of a saved PR: the one list of fields whose change
/// redraws. It is the cockpit's cut in scripts/bundle.ts (cockpitPr):
/// the number, link, status, branch and title; while open, the draft
/// marker, the diff size and the chip's health; and the failing count
/// only when the health is failing, since the chip counts those. A check
/// renamed, one passing beside one still running, or a merge verdict
/// moving while the chip says running is not here, so it never redraws.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub number: f64,
    pub url: String,
    pub status: PrStatus,
    pub branch: String,
    pub title: Option<String>,
    pub draft: Option<bool>,
    pub additions: Option<f64>,
    pub deletions: Option<f64>,
    pub health: PrHealth,
    pub failing: usize,
}

/// The health of `pr` as the poll saved it.
fn saved_health(pr: &SavedPr) -> PrHealth {
    let as_pr = PullRequest {
        number: Some(pr.number),
        status: Some(pr.status),
        draft: pr.draft,
        mergeable: pr.mergeable,
        conflicts: pr.conflicts,
        ..PullRequest::default()
    };
    health_of(&as_pr, pr.checks.as_deref().unwrap_or(&[]))
}

/// What a card shows of `pr`.
pub fn shown(pr: &SavedPr) -> Shown {
    let open = pr.status == PrStatus::Open;
    let checks = pr.checks.as_deref().unwrap_or(&[]);
    let health = saved_health(pr);
    let failing = match health {
        PrHealth::Failing => checks.iter().filter(|c| c.state == "fail").count(),
        _ => 0,
    };
    Shown {
        number: pr.number,
        url: pr.url.clone(),
        status: pr.status,
        branch: pr.branch.clone(),
        title: pr.title.clone(),
        draft: pr.draft.filter(|_| open),
        additions: pr.additions.filter(|_| open),
        deletions: pr.deletions.filter(|_| open),
        health,
        failing,
    }
}

fn dir_of(w: &Workspace) -> Option<&str> {
    non_empty(w.directory.as_deref())
}

/// One directory's poll, or one workspace's by URL.
#[derive(Debug, Clone, Default)]
struct Target {
    /// The PR URL a workspace's target asks by; None for a directory's.
    origin: Option<String>,
    /// The last definite answer: not a repo, or a repo with no GitHub remote.
    outside: bool,
    /// Its origin changed while an ask was out, so that answer is dropped.
    moved: bool,
    /// When it was last asked for.
    asked: Option<f64>,
    /// An ask is out.
    waiting: bool,
    /// Failed asks in a row.
    failures: u32,
    /// Its repo has no GitHub remote: it waits the cap, stirred or not.
    no_remote: bool,
    /// The wait after the last answer while nothing stirs.
    rest: f64,
    /// Its workspaces as last seen, to tell when they stir.
    stir: String,
    stirred: bool,
    /// The last answer that said something: the PR, or none. None until one does.
    known: Option<Option<SavedPr>>,
    /// The branch gh last failed on, while that failure is the latest
    /// answer: a file entry on another branch is stale (findPrs kept the
    /// previous PR only while on its branch), so it is deleted.
    failed_on: Option<String>,
}

impl Target {
    fn in_flight(&self, now: f64) -> bool {
        self.waiting && self.asked.is_some_and(|at| now < at + ANSWER_SECS)
    }

    /// When it may be asked for next.
    fn due_at(&self) -> f64 {
        let Some(at) = self.asked else {
            return f64::NEG_INFINITY;
        };
        if self.waiting {
            return at + ANSWER_SECS;
        }
        if self.stirred && self.failures == 0 && !self.no_remote {
            return at + FLOOR_SECS;
        }
        at + self.rest.max(FLOOR_SECS)
    }

    /// Its PR's checks are running, so the chip will move soon.
    fn lively(&self) -> bool {
        matches!(&self.known, Some(Some(pr)) if shown(pr).health == PrHealth::Running)
    }

    /// A directory whose workspaces' own PRs are asked for by URL.
    fn outside_repo(&self) -> bool {
        self.origin.is_none() && self.outside
    }

    fn record(&mut self, answer: PollAnswer) {
        self.waiting = false;
        self.failed_on = None;
        match &answer {
            PollAnswer::NotRepo
            | PollAnswer::Failed {
                why: GhFailure::Repo,
                ..
            } => self.outside = true,
            PollAnswer::NoBranch | PollAnswer::DefaultBranch | PollAnswer::Answered { .. } => {
                self.outside = false;
            }
            PollAnswer::GitFailed | PollAnswer::Failed { .. } => {}
        }
        match answer {
            PollAnswer::NoBranch | PollAnswer::NotRepo | PollAnswer::DefaultBranch => {
                self.settle(Some(None));
            }
            PollAnswer::Answered { pr, .. } => self.settle(Some(pr)),
            PollAnswer::Failed { branch, why } => {
                // As findPrs: what was known stays only while on its branch.
                // A URL names one PR, so what was known of it stays.
                if self.origin.is_none() {
                    if matches!(&self.known, Some(Some(pr)) if pr.branch != branch) {
                        self.known = None;
                    }
                    self.failed_on = Some(branch);
                }
                if why == GhFailure::Repo {
                    self.failures = 0;
                    self.no_remote = true;
                    self.rest = BACKOFF_CAP_SECS;
                } else {
                    self.fail();
                }
            }
            PollAnswer::GitFailed => self.fail(),
        }
    }

    fn fail(&mut self) {
        self.failures = self.failures.saturating_add(1);
        self.no_remote = false;
        self.rest = backoff(self.failures);
    }

    fn settle(&mut self, known: Option<Option<SavedPr>>) {
        self.known = known;
        self.failures = 0;
        self.no_remote = false;
        self.rest = if self.lively() { FLOOR_SECS } else { IDLE_SECS };
    }
}

/// Gives each check of `pr` still waiting for a runner with no queue time
/// from GitHub (`UNTIMED`) the one the poll saw it waiting since: the
/// time `before` (the same PR as last answered, or as the state file holds
/// it after a restart) had for a waiting check of that name, else `now`, when the
/// poll first saw it. So the clock on a check stuck in the queue runs from
/// the first answer that showed it, and holds from answer to answer.
fn stamp_queued(pr: &mut SavedPr, before: Option<&SavedPr>, now: f64) {
    let waiting = |c: &SavedCheck| c.state == "pending" && c.started.is_none();
    let earlier = |name: &str| {
        before?
            .checks
            .as_deref()?
            .iter()
            .find(|c| c.name == name && waiting(c))?
            .queued
    };
    for check in pr.checks.iter_mut().flatten() {
        if waiting(check) && check.queued == Some(UNTIMED) {
            check.queued = Some(earlier(&check.name).unwrap_or(now));
        }
    }
}

/// Whether `pr` reads all but merge-ready for want of GitHub's verdict
/// alone: open, out of draft, clear of conflicts, with checks that all
/// finished and none failed, but no CLEAN merge state. GitHub answers
/// UNKNOWN for a while after main moves, as it recomputes, and BLOCKED or
/// BEHIND for reasons outside the PR's own state.
fn unsure_verdict(pr: &SavedPr) -> bool {
    saved_health(pr) == PrHealth::Quiet
        && pr.status == PrStatus::Open
        && pr.draft != Some(true)
        && pr.checks.as_ref().is_some_and(|c| !c.is_empty())
}

/// The latest start among `pr`'s checks, when any gives one.
fn latest_start(pr: &SavedPr) -> Option<f64> {
    let starts = pr.checks.iter().flatten().filter_map(|c| c.started);
    starts.reduce(f64::max)
}

/// Whether `pr`'s checks have run again since `before`: one started later
/// than any of `before`'s. A new push or a rerun, even one that finished
/// green between two answers, so no answer saw it running.
fn checks_ran_again(pr: &SavedPr, before: &SavedPr) -> bool {
    match (latest_start(pr), latest_start(before)) {
        (Some(now), Some(then)) => now > then,
        _ => false,
    }
}

/// Gives `pr` the time it has read merge-ready since (issue #380). While
/// GitHub would merge it, the time `before` (the same PR as last answered,
/// or as the state file holds it after a restart) carried, else `now`,
/// when the poll first saw it ready. While only GitHub's verdict is unsure
/// (`unsure_verdict`), the time `before` carried, so one UNKNOWN answer
/// after main moves does not restart the four hours. None once an answer
/// shows the PR itself change: merged or closed, red, running, in
/// conflict, back in draft. Checks run again since `before` start afresh
/// too, so a push that went green between answers, or while the Cockpit
/// was not running, never inherits the old time.
fn stamp_ready(pr: &mut SavedPr, before: Option<&SavedPr>, now: f64) {
    let earlier = before
        .filter(|b| !checks_ran_again(pr, b))
        .and_then(|b| ready_time(b.ready_since));
    pr.ready_since = if saved_health(pr) == PrHealth::Ready {
        Some(earlier.unwrap_or(now))
    } else if unsure_verdict(pr) {
        earlier
    } else {
        None
    };
}

/// Gives `pr` its time-free health and the tone its words take, so the
/// agents panel reads them from the state file (#426).
fn stamp_look(pr: &mut SavedPr) {
    let health = saved_health(pr);
    pr.health = Some(health);
    pr.tone = Some(pr_tone(Some(pr.status), pr.draft == Some(true), health));
}

/// The wait after `failures` failed asks in a row: FLOOR_SECS doubled
/// each time, up to BACKOFF_CAP_SECS.
fn backoff(failures: u32) -> f64 {
    let doubled = FLOOR_SECS * 2f64.powi(i32::try_from(failures).unwrap_or(i32::MAX));
    doubled.min(BACKOFF_CAP_SECS)
}

/// What a workspace shows that, when it moves, is a reason to ask again:
/// as the TypeScript poll runs on a turn ending or a workspace selected.
fn stir_of(data: &Data, w: &Workspace) -> String {
    let selected = data.selected_id.as_deref() == Some(w.id.as_str()) || w.selected == Some(true);
    let statuses: Vec<String> = w.agent_list().map(|a| format!("{:?}", a.status)).collect();
    format!(
        "{}\u{1}{}\u{1}{selected}\u{1}{}",
        w.id,
        w.branch.as_deref().unwrap_or(""),
        statuses.join(",")
    )
}

/// The poll's state across frames. Off until the shell says it can run
/// gh, so a shell that cannot (or a test) is never asked.
#[derive(Debug, Clone, Default)]
pub struct PrPoll {
    on: bool,
    targets: BTreeMap<String, Target>,
    /// The state file's `prs` as last read, to tell when the TypeScript
    /// poll wrote something newer than an answer held here.
    file: BTreeMap<String, SavedPr>,
    /// Workspace id to the URL of the newest PR its chat opened.
    origins: BTreeMap<String, String>,
}

impl PrPoll {
    /// The shell can run gh: from now on, ask.
    pub fn turn_on(&mut self) {
        self.on = true;
    }

    /// The state file's `prOrigins`: the newest PR each workspace's chat
    /// opened, by its epoch. Rows that cannot be asked by are skipped.
    pub fn origins_read(&mut self, origins: &BTreeMap<String, SavedPrOrigin>) {
        let mut newest: BTreeMap<&str, &SavedPrOrigin> = BTreeMap::new();
        for o in origins.values().filter(|o| o.fits()) {
            let slot = newest.entry(o.workspace.as_str()).or_insert(o);
            if o.epoch > slot.epoch {
                *slot = o;
            }
        }
        self.origins = newest
            .into_iter()
            .map(|(w, o)| (w.to_string(), o.url.clone()))
            .collect();
    }

    /// The PR URL the target at `key` asks by, when it is a workspace's.
    pub fn url_for(&self, key: &str) -> Option<String> {
        self.targets.get(key)?.origin.clone()
    }

    /// Whether `w`'s PR is asked for by URL, read from its directory's answer.
    fn asks_by_url(&self, w: &Workspace) -> bool {
        self.origins.contains_key(&w.id)
            && dir_of(w)
                .and_then(|d| self.targets.get(d))
                .is_some_and(Target::outside_repo)
    }

    /// The key of the target whose answer is `w`'s PR.
    fn key_of<'w>(&self, w: &'w Workspace) -> Option<&'w str> {
        if self.asks_by_url(w) {
            Some(w.id.as_str())
        } else {
            dir_of(w)
        }
    }

    /// The workspaces the target at `key` answers for.
    fn served<'d>(&self, data: &'d Data, key: &str) -> Vec<&'d Workspace> {
        data.workspace_list()
            .iter()
            .filter(|w| self.key_of(w) == Some(key))
            .collect()
    }

    /// What the cards the target at `key` answers for show of their saved PRs, in tab order.
    pub fn shown_in(
        &self,
        prs: &BTreeMap<String, SavedPr>,
        data: &Data,
        key: &str,
    ) -> Vec<Option<Shown>> {
        self.served(data, key)
            .into_iter()
            .map(|w| prs.get(&w.id).map(shown))
            .collect()
    }

    /// Notes what each directory's workspaces show now, dropping the
    /// directories no workspace is in any more once no ask for them is
    /// out, so a frame that briefly lacks one never asks it twice. A
    /// workspace with a PR of its own in a directory outside a repo gets
    /// its own target, asking by URL.
    fn observe(&mut self, data: &Data) {
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        let mut urls: BTreeMap<String, String> = BTreeMap::new();
        for w in data.workspace_list() {
            let Some(dir) = dir_of(w) else {
                continue;
            };
            let stir = stir_of(data, w);
            seen.entry(dir.to_string()).or_default().push_str(&stir);
            let outside = self.targets.get(dir).is_some_and(Target::outside_repo);
            if let Some(url) = self.origins.get(&w.id).filter(|_| outside) {
                seen.insert(w.id.clone(), stir);
                urls.insert(w.id.clone(), url.clone());
            }
        }
        self.targets
            .retain(|key, t| t.waiting || seen.contains_key(key));
        for (key, stir) in seen {
            let url = urls.remove(&key);
            let t = self.targets.entry(key).or_default();
            if url.is_some() && t.origin != url {
                *t = Target {
                    origin: url,
                    asked: t.asked.filter(|_| t.waiting),
                    waiting: t.waiting,
                    moved: t.waiting,
                    ..Target::default()
                };
            }
            if t.stir != stir {
                t.stirred = t.asked.is_some();
                t.stir = stir;
            }
        }
    }

    /// The directories to ask for now, oldest asked first, marked as asked.
    pub fn due(&mut self, data: &Data, now: f64) -> Vec<String> {
        if !self.on {
            return Vec::new();
        }
        self.observe(data);
        let out = self.targets.values().filter(|t| t.in_flight(now)).count();
        let room = MAX_IN_FLIGHT.saturating_sub(out);
        let mut ready: Vec<(&String, f64)> = self
            .targets
            .iter()
            .filter(|(_, t)| !t.in_flight(now) && t.due_at() <= now)
            .map(|(d, t)| (d, t.asked.unwrap_or(f64::NEG_INFINITY)))
            .collect();
        ready.sort_by(|a, b| a.1.total_cmp(&b.1));
        let picked: Vec<String> = ready
            .into_iter()
            .take(room)
            .map(|(d, _)| d.clone())
            .collect();
        for dir in &picked {
            if let Some(t) = self.targets.get_mut(dir) {
                t.asked = Some(now);
                t.waiting = true;
                t.stirred = false;
                t.moved = false;
            }
        }
        picked
    }

    /// The soonest a directory falls due, when there is room to ask, so
    /// the shell can bring a frame then rather than wait for its clock.
    pub fn next_due(&self, now: f64) -> Option<f64> {
        let out = self.targets.values().filter(|t| t.in_flight(now)).count();
        if !self.on || out >= MAX_IN_FLIGHT {
            return None;
        }
        self.targets
            .values()
            .filter(|t| !t.in_flight(now))
            .map(Target::due_at)
            .min_by(f64::total_cmp)
    }

    /// Takes an answer. One for a directory no workspace is in any more,
    /// or a late one to an ask already made again, is dropped.
    pub fn record(&mut self, polled: PrPolled) {
        let Some(t) = self.targets.get_mut(&polled.directory) else {
            return;
        };
        if t.asked != Some(polled.asked) {
            return;
        }
        if t.moved {
            *t = Target {
                origin: t.origin.take(),
                stir: std::mem::take(&mut t.stir),
                ..Target::default()
            };
            return;
        }
        let mut answer = polled.answer;
        if let PollAnswer::Answered { pr: Some(pr), .. } = &mut answer {
            let before = match &t.known {
                Some(Some(known)) if known.url == pr.url => Some(known),
                _ => self.file.values().find(|f| f.url == pr.url),
            };
            stamp_queued(pr, before, polled.epoch);
            stamp_ready(pr, before, polled.epoch);
            stamp_look(pr);
        }
        t.record(answer);
    }

    /// A new state file: where it changed a workspace's PR since it was
    /// last read to something other than the answer held here, another
    /// writer saw it later, so its directory's answer is let go until the
    /// next one. The file catching up with this poll's own write keeps it.
    pub fn file_read(&mut self, file: &BTreeMap<String, SavedPr>, data: Option<&Data>) {
        for w in data.map(Data::workspace_list).unwrap_or_default() {
            let now = file.get(&w.id);
            if now == self.file.get(&w.id) {
                continue;
            }
            let key = self.key_of(w);
            if let Some(t) = key.and_then(|k| self.targets.get_mut(k)) {
                let held = t.known.as_ref().map(Option::as_ref);
                if held != Some(now) {
                    t.known = None;
                }
            }
        }
        self.file = file.clone();
    }

    /// The state file entries the answer held for `directory` changes:
    /// each of its workspaces whose entry in the file as last read is not
    /// that answer, with the PR to set, or None to delete. With no answer
    /// held after gh failed on a branch, the entries left on another
    /// branch are deleted, as findPrs dropped them; else nothing. Once the
    /// file says the same, an answer that changes nothing writes nothing.
    pub fn writes(&self, data: &Data, directory: &str) -> BTreeMap<String, Option<SavedPr>> {
        let Some(t) = self.targets.get(directory) else {
            return BTreeMap::new();
        };
        let here = self.served(data, directory).into_iter();
        match (&t.known, &t.failed_on) {
            (Some(known), _) => here
                .filter(|w| self.file.get(&w.id) != known.as_ref())
                .map(|w| (w.id.clone(), known.clone()))
                .collect(),
            (None, Some(branch)) => here
                .filter(|w| self.file.get(&w.id).is_some_and(|pr| &pr.branch != branch))
                .map(|w| (w.id.clone(), None))
                .collect(),
            (None, None) => BTreeMap::new(),
        }
    }

    /// Makes the answers over the saved `prs` map, for each workspace in
    /// an answered directory: its PR, or none.
    pub fn overlay(&self, prs: &mut BTreeMap<String, SavedPr>, data: &Data) {
        for w in data.workspace_list() {
            let known = self
                .key_of(w)
                .and_then(|k| self.targets.get(k)?.known.as_ref());
            match known {
                Some(Some(pr)) => {
                    prs.insert(w.id.clone(), pr.clone());
                }
                Some(None) => {
                    prs.remove(&w.id);
                }
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::{Agent, AgentStatus};
    use crate::persist::SavedCheck;

    fn ws(id: &str, dir: &str) -> Workspace {
        Workspace {
            id: id.into(),
            directory: Some(dir.into()),
            ..Workspace::default()
        }
    }

    fn data(list: Vec<Workspace>) -> Data {
        Data {
            workspaces: Some(list),
            ..Data::default()
        }
    }

    fn pr(checks: &[&str]) -> SavedPr {
        SavedPr {
            number: 7.0,
            url: "https://github.com/o/r/pull/7".into(),
            status: PrStatus::Open,
            branch: "feat".into(),
            draft: None,
            mergeable: Some(true),
            conflicts: None,
            title: Some("Poll".into()),
            additions: Some(3.0),
            deletions: Some(1.0),
            checks: Some(
                checks
                    .iter()
                    .enumerate()
                    .map(|(i, s)| SavedCheck {
                        name: format!("c{i}"),
                        state: (*s).into(),
                        ..SavedCheck::default()
                    })
                    .collect(),
            ),
            ready_since: None,
            health: None,
            tone: None,
        }
    }

    /// `pr` as the poll saves it, health and tone stamped.
    fn looked(mut pr: SavedPr) -> SavedPr {
        stamp_look(&mut pr);
        pr
    }

    /// The answer to the ask made at `asked`.
    fn answered(dir: &str, pr: Option<SavedPr>, asked: f64) -> PrPolled {
        PrPolled {
            directory: dir.into(),
            asked,
            answer: PollAnswer::Answered {
                branch: "feat".into(),
                pr,
            },
            epoch: asked,
        }
    }

    fn failed(dir: &str, why: GhFailure, asked: f64) -> PrPolled {
        PrPolled {
            directory: dir.into(),
            asked,
            answer: PollAnswer::Failed {
                branch: "feat".into(),
                why,
            },
            epoch: asked,
        }
    }

    fn on() -> PrPoll {
        let mut p = PrPoll::default();
        p.turn_on();
        p
    }

    #[test]
    fn asks_nothing_until_the_shell_turns_it_on() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = PrPoll::default();
        assert!(p.due(&d, 0.0).is_empty());
        p.turn_on();
        assert_eq!(p.due(&d, 0.0), ["/a"]);
    }

    #[test]
    fn asks_once_per_directory_however_many_workspaces_share_it() {
        let d = data(vec![
            ws("a", "/a"),
            ws("b", "/a"),
            ws("c", ""),
            Workspace::default(),
        ]);
        let mut p = on();
        assert_eq!(p.due(&d, 0.0), ["/a"]);
        assert!(p.due(&d, 1.0).is_empty(), "never while an ask is out");
    }

    #[test]
    fn never_asks_one_directory_more_often_than_the_floor() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        assert_eq!(p.due(&d, 0.0), ["/a"]);
        p.record(answered("/a", Some(pr(&["pending"])), 0.0));
        // Checks running and the workspace stirring: still the floor.
        let mut busy = ws("a", "/a");
        busy.branch = Some("feat".into());
        let stirred = data(vec![busy]);
        assert!(p.due(&stirred, 29.9).is_empty());
        assert_eq!(p.due(&stirred, 30.0), ["/a"]);
    }

    #[test]
    fn a_quiet_directory_waits_the_idle_time_and_a_stir_brings_it_forward() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        assert_eq!(p.due(&d, 0.0), ["/a"]);
        p.record(answered("/a", Some(pr(&["pass"])), 0.0));
        assert!(
            p.due(&d, 299.0).is_empty(),
            "nothing moved and nothing runs"
        );
        assert_eq!(p.due(&d, 300.0), ["/a"]);
        p.record(answered("/a", None, 300.0));

        let mut turned = ws("a", "/a");
        turned.agents = Some(vec![Some(Agent {
            status: Some(AgentStatus::Other("idle".into())),
            ..Agent::default()
        })]);
        let stirred = data(vec![turned]);
        assert!(p.due(&stirred, 329.0).is_empty());
        assert_eq!(p.due(&stirred, 330.0), ["/a"], "a turn ended");
    }

    #[test]
    fn running_checks_are_followed_at_the_floor() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let _ = p.due(&d, 0.0);
        p.record(answered("/a", Some(pr(&["pass", "pending"])), 0.0));
        assert_eq!(p.due(&d, 30.0), ["/a"]);
    }

    #[test]
    fn failures_back_off_to_the_cap_and_an_answer_resets_it() {
        assert_eq!(
            [1, 2, 3, 4, 5, 40].map(backoff),
            [60.0, 120.0, 240.0, 480.0, 600.0, 600.0]
        );
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let mut now = 0.0;
        let mut gaps = Vec::new();
        for _ in 0..3 {
            assert_eq!(p.due(&d, now), ["/a"]);
            p.record(failed("/a", GhFailure::Unavailable, now));
            let next = (0..2000)
                .map(|s| now + f64::from(s))
                .find(|t| !p.clone().due(&d, *t).is_empty())
                .unwrap();
            gaps.push(next - now);
            now = next;
        }
        assert_eq!(gaps, [60.0, 120.0, 240.0]);
        let _ = p.due(&d, now);
        p.record(answered("/a", Some(pr(&["pending"])), now));
        assert!(p.clone().due(&d, now + 29.0).is_empty());
        assert_eq!(p.due(&d, now + 30.0), ["/a"], "back to the floor");
    }

    #[test]
    fn a_repo_with_no_github_remote_waits_the_cap_even_when_stirred() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let _ = p.due(&d, 0.0);
        p.record(failed("/a", GhFailure::Repo, 0.0));
        let mut busy = ws("a", "/a");
        busy.branch = Some("feat".into());
        let stirred = data(vec![busy]);
        assert!(p.due(&stirred, 30.0).is_empty());
        assert!(p.due(&stirred, 599.0).is_empty());
        assert_eq!(p.due(&stirred, 600.0), ["/a"]);
    }

    #[test]
    fn a_failure_on_another_branch_lets_the_held_pr_go() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let _ = p.due(&d, 0.0);
        p.record(answered("/a", Some(pr(&[])), 0.0));
        let _ = p.due(&d, 300.0);
        let mut moved = failed("/a", GhFailure::SignedOut, 300.0);
        moved.answer = PollAnswer::Failed {
            branch: "feat2".into(),
            why: GhFailure::SignedOut,
        };
        p.record(moved);
        let mut prs = BTreeMap::new();
        prs.insert("a".to_string(), pr(&["fail"]));
        p.overlay(&mut prs, &d);
        assert_eq!(
            prs.get("a").map(|p| p.checks.as_ref().map(Vec::len)),
            Some(Some(1)),
            "the state file's own entry shows"
        );
    }

    #[test]
    fn a_late_answer_to_an_ask_made_again_is_dropped() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let _ = p.due(&d, 0.0);
        assert_eq!(p.due(&d, 60.0), ["/a"], "the first was lost");
        p.record(answered("/a", Some(pr(&[])), 0.0));
        assert!(p.due(&d, 61.0).is_empty(), "the second is still out");
        let mut prs = BTreeMap::new();
        p.overlay(&mut prs, &d);
        assert!(prs.is_empty());
    }

    #[test]
    fn a_frame_that_briefly_lacks_a_directory_never_asks_it_twice() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let _ = p.due(&d, 0.0);
        assert!(p.due(&data(vec![]), 1.0).is_empty());
        assert!(p.due(&d, 2.0).is_empty(), "the first ask is still out");
        p.record(answered("/a", None, 0.0));
        assert!(p.due(&data(vec![]), 3.0).is_empty());
        assert_eq!(p.due(&d, 4.0), ["/a"], "gone, then new");
    }

    #[test]
    fn says_when_the_next_ask_falls_due_while_there_is_room() {
        let d = data(vec![ws("a", "/a"), ws("b", "/b")]);
        let mut p = on();
        assert_eq!(p.next_due(0.0), None, "nothing seen yet");
        let _ = p.due(&d, 0.0);
        assert_eq!(p.next_due(1.0), None, "no room: two are out");
        p.record(answered("/a", Some(pr(&["pending"])), 0.0));
        assert_eq!(p.next_due(1.0), Some(30.0));
    }

    #[test]
    fn a_lost_ask_goes_again_after_its_time_and_at_most_two_are_out() {
        let d = data(vec![ws("a", "/a"), ws("b", "/b"), ws("c", "/c")]);
        let mut p = on();
        assert_eq!(p.due(&d, 0.0), ["/a", "/b"]);
        assert!(p.due(&d, 10.0).is_empty());
        p.record(answered("/a", None, 0.0));
        assert_eq!(p.due(&d, 11.0), ["/c"], "the one never asked goes first");
        assert_eq!(p.due(&d, 60.0), ["/b"], "its answer never came");
    }

    #[test]
    fn overlays_answers_and_keeps_them_through_a_failure() {
        let d = data(vec![ws("a", "/a"), ws("b", "/a"), ws("c", "/c")]);
        let mut p = on();
        let _ = p.due(&d, 0.0);
        p.record(answered("/a", Some(pr(&[])), 0.0));
        let mut prs = BTreeMap::new();
        prs.insert("c".to_string(), pr(&["fail"]));
        p.overlay(&mut prs, &d);
        assert_eq!(
            prs.keys().collect::<Vec<_>>(),
            ["a", "b", "c"],
            "c is not answered yet"
        );

        let _ = p.due(&d, 400.0);
        p.record(failed("/a", GhFailure::SignedOut, 400.0));
        let mut again = BTreeMap::new();
        p.overlay(&mut again, &d);
        assert_eq!(again.len(), 2, "a failure keeps what was known");

        let _ = p.due(&d, 2000.0);
        p.record(PrPolled {
            directory: "/a".into(),
            asked: 2000.0,
            answer: PollAnswer::NoBranch,
            epoch: 2000.0,
        });
        p.overlay(&mut prs, &d);
        assert_eq!(prs.keys().collect::<Vec<_>>(), ["c"]);
    }

    #[test]
    fn only_what_the_card_shows_counts_as_a_change() {
        let running = pr(&["pending", "pass"]);
        let mut moved = pr(&["pass", "pending", "pending"]);
        if let Some(c) = moved.checks.as_mut().and_then(|c| c.first_mut()) {
            c.name = "renamed".into();
        }
        moved.mergeable = None;
        assert_eq!(shown(&running), shown(&moved), "still running");

        assert_ne!(shown(&running), shown(&pr(&["fail", "pending"])));
        assert_ne!(
            shown(&pr(&["fail"])),
            shown(&pr(&["fail", "fail"])),
            "the chip counts"
        );
        assert_ne!(shown(&pr(&["pass"])), shown(&running), "running to ready");
        let mut retitled = running.clone();
        retitled.title = Some("New".into());
        assert_ne!(shown(&running), shown(&retitled));

        let merged = |additions| SavedPr {
            status: PrStatus::Merged,
            additions,
            ..pr(&["fail"])
        };
        assert_eq!(
            shown(&merged(Some(1.0))),
            shown(&merged(Some(9.0))),
            "no diff once merged"
        );
    }

    #[test]
    fn writes_what_the_file_does_not_hold_yet_and_keeps_the_answer_once_it_does() {
        let d = data(vec![ws("a", "/a"), ws("b", "/a"), ws("c", "/c")]);
        let mut p = on();
        assert!(p.writes(&d, "/a").is_empty(), "nothing answered yet");
        let _ = p.due(&d, 0.0);
        let untimed = queued_at(pr(&["pending"]), &[Some(UNTIMED)]);
        p.record(PrPolled {
            epoch: 5.0,
            ..answered("/a", Some(untimed), 0.0)
        });
        // The waiting check is written with when the poll first saw it.
        let stamped = looked(queued_at(pr(&["pending"]), &[Some(5.0)]));
        let want: BTreeMap<String, Option<SavedPr>> = [
            ("a".to_string(), Some(stamped.clone())),
            ("b".to_string(), Some(stamped.clone())),
        ]
        .into();
        assert_eq!(p.writes(&d, "/a"), want, "c is in another directory");

        // The file catches up with the write, times and all: nothing more
        // to write, and the answer is still held, so a failure next keeps
        // showing it.
        let file: BTreeMap<String, SavedPr> = [
            ("a".to_string(), stamped.clone()),
            ("b".to_string(), stamped),
        ]
        .into();
        p.file_read(&file, Some(&d));
        assert!(p.writes(&d, "/a").is_empty());
        assert!(p.targets.get("/a").is_some_and(|t| t.known.is_some()));

        // The PR is gone: both entries are deleted.
        let _ = p.due(&d, 30.0);
        p.record(answered("/a", None, 30.0));
        let gone: BTreeMap<String, Option<SavedPr>> =
            [("a".to_string(), None), ("b".to_string(), None)].into();
        assert_eq!(p.writes(&d, "/a"), gone);

        // Another writer puts something else in the file: let go until the
        // next answer, and write nothing over it meanwhile.
        let other: BTreeMap<String, SavedPr> = [("a".to_string(), pr(&["fail"]))].into();
        p.file_read(&other, Some(&d));
        assert!(p.targets.get("/a").is_some_and(|t| t.known.is_none()));
        assert!(p.writes(&d, "/a").is_empty());
    }

    /// `pr` with its checks' queue times set, in order.
    fn queued_at(mut pr: SavedPr, times: &[Option<f64>]) -> SavedPr {
        for (check, at) in pr.checks.iter_mut().flatten().zip(times) {
            check.queued = *at;
        }
        pr
    }

    #[test]
    fn times_a_waiting_check_from_when_the_poll_first_saw_it() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        // c0 waits for a runner with no time from GitHub, c1 has one, c2
        // is running, and c3 is held at a gate, waiting for an approval.
        let mut first = queued_at(
            pr(&["pending", "pending", "pending", "pending"]),
            &[Some(UNTIMED), Some(5.0)],
        );
        if let Some(c) = first.checks.as_mut().and_then(|c| c.get_mut(2)) {
            c.started = Some(8.0);
        }
        let _ = p.due(&d, 100.0);
        p.record(answered("/a", Some(first.clone()), 100.0));
        let times = |p: &PrPoll| {
            let held = p.targets.get("/a").and_then(|t| t.known.clone().flatten());
            held.and_then(|pr| pr.checks)
                .unwrap_or_default()
                .iter()
                .map(|c| c.queued)
                .collect::<Vec<_>>()
        };
        assert_eq!(times(&p), [Some(100.0), Some(5.0), None, None]);

        // The next answer, still waiting, keeps the first sighting.
        let _ = p.due(&d, 130.0);
        p.record(answered("/a", Some(first.clone()), 130.0));
        assert_eq!(times(&p), [Some(100.0), Some(5.0), None, None]);

        // After a restart the state file's time carries on.
        let mut fresh = on();
        let file: BTreeMap<String, SavedPr> =
            [("a".to_string(), queued_at(first.clone(), &[Some(100.0)]))].into();
        fresh.file_read(&file, Some(&d));
        let _ = fresh.due(&d, 900.0);
        fresh.record(answered("/a", Some(first.clone()), 900.0));
        assert_eq!(times(&fresh), [Some(100.0), Some(5.0), None, None]);

        // Another PR on the branch is a new wait.
        let _ = p.due(&d, 400.0);
        let mut other = first;
        other.url = "https://github.com/o/r/pull/8".into();
        p.record(answered("/a", Some(other), 400.0));
        assert_eq!(times(&p), [Some(400.0), Some(5.0), None, None]);
    }

    #[test]
    fn times_a_merge_ready_pr_from_the_first_answer_that_showed_it_ready() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let since = |p: &PrPoll| {
            let held = p.targets.get("/a").and_then(|t| t.known.clone().flatten());
            held.and_then(|pr| pr.ready_since)
        };
        let ask = |p: &mut PrPoll, pr: SavedPr, at: f64| {
            let _ = p.due(&d, at);
            p.record(answered("/a", Some(pr), at));
        };
        ask(&mut p, pr(&["pending"]), 100.0);
        assert_eq!(since(&p), None, "running: not ready yet");
        ask(&mut p, pr(&["pass"]), 1000.0);
        assert_eq!(since(&p), Some(1000.0), "first seen ready");
        ask(&mut p, pr(&["pass"]), 2000.0);
        assert_eq!(since(&p), Some(1000.0), "held from answer to answer");
        assert!(
            p.writes(&d, "/a").contains_key("a"),
            "the time is written to the file"
        );

        // After a restart the state file's time carries on, and an answer
        // the same as the file writes nothing.
        let mut fresh = on();
        let stamped = looked(SavedPr {
            ready_since: Some(1000.0),
            ..pr(&["pass"])
        });
        let text = serde_json::to_string(&file_of(&["a"], &stamped)).unwrap_or_default();
        let file: BTreeMap<String, SavedPr> = serde_json::from_str(&text).unwrap();
        fresh.file_read(&file, Some(&d));
        ask(&mut fresh, pr(&["pass"]), 9000.0);
        assert_eq!(since(&fresh), Some(1000.0));
        assert!(fresh.writes(&d, "/a").is_empty(), "nothing new to write");

        // A new red check clears it; green again starts afresh.
        ask(&mut p, pr(&["pass", "fail"]), 3000.0);
        assert_eq!(since(&p), None);
        ask(&mut p, pr(&["pass"]), 4000.0);
        assert_eq!(since(&p), Some(4000.0), "a fresh time");

        // Merged clears it too.
        let merged = SavedPr {
            status: PrStatus::Merged,
            ..pr(&["pass"])
        };
        ask(&mut p, merged, 5000.0);
        assert_eq!(since(&p), None);

        // A gh failure keeps the answer held, time and all.
        ask(&mut p, pr(&["pass"]), 6000.0);
        let _ = p.due(&d, 7000.0);
        p.record(failed("/a", GhFailure::Unavailable, 7000.0));
        assert_eq!(since(&p), Some(6000.0));
    }

    /// `pr(&["pass"])` with its one check started at `started`, GitHub's
    /// merge verdict CLEAN when `clean`, else unsure (UNKNOWN, BLOCKED or
    /// BEHIND all save as no verdict).
    fn green(started: f64, clean: bool) -> SavedPr {
        let mut p = pr(&["pass"]);
        p.mergeable = clean.then_some(true);
        for c in p.checks.iter_mut().flatten() {
            c.started = Some(started);
        }
        p
    }

    #[test]
    fn keeps_the_ready_time_while_only_githubs_verdict_is_unsure() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let since = |p: &PrPoll| {
            let held = p.targets.get("/a").and_then(|t| t.known.clone().flatten());
            held.and_then(|pr| pr.ready_since)
        };
        let ask = |p: &mut PrPoll, pr: SavedPr, at: f64| {
            let _ = p.due(&d, at);
            p.record(answered("/a", Some(pr), at));
        };
        ask(&mut p, green(50.0, true), 1000.0);
        assert_eq!(since(&p), Some(1000.0));
        // Main moved: one UNKNOWN answer keeps the time, and CLEAN again
        // carries it on rather than starting four fresh hours.
        ask(&mut p, green(50.0, false), 2000.0);
        assert_eq!(since(&p), Some(1000.0), "kept through UNKNOWN");
        ask(&mut p, green(50.0, true), 3000.0);
        assert_eq!(since(&p), Some(1000.0), "carried on once CLEAN");
        // Unsure from the first: no time to keep, none started.
        let mut fresh = on();
        ask(&mut fresh, green(50.0, false), 1000.0);
        assert_eq!(since(&fresh), None, "never ready, never timed");

        // A restart while unsure keeps the time from the state file.
        let kept = SavedPr {
            ready_since: Some(1000.0),
            ..green(50.0, false)
        };
        let mut restarted = on();
        restarted.file_read(&file_of(&["a"], &kept), Some(&d));
        ask(&mut restarted, green(50.0, true), 9000.0);
        assert_eq!(since(&restarted), Some(1000.0), "kept across a restart");

        // Unsure, then the PR itself changes: each clears the time.
        let changed = [
            (
                "red",
                SavedPr {
                    mergeable: None,
                    ..pr(&["pass", "fail"])
                },
            ),
            (
                "running",
                SavedPr {
                    mergeable: None,
                    ..pr(&["pending"])
                },
            ),
            (
                "draft",
                SavedPr {
                    draft: Some(true),
                    ..green(50.0, false)
                },
            ),
            (
                "merged",
                SavedPr {
                    status: PrStatus::Merged,
                    ..green(50.0, false)
                },
            ),
            (
                "conflicts",
                SavedPr {
                    conflicts: Some(true),
                    ..green(50.0, false)
                },
            ),
        ];
        for (why, answer) in changed {
            let mut q = on();
            ask(&mut q, green(50.0, true), 1000.0);
            ask(&mut q, green(50.0, false), 2000.0);
            ask(&mut q, answer, 3000.0);
            assert_eq!(since(&q), None, "{why} clears it");
        }
    }

    #[test]
    fn starts_the_ready_time_afresh_when_checks_run_again_unseen() {
        let d = data(vec![ws("a", "/a")]);
        let since = |p: &PrPoll| {
            let held = p.targets.get("/a").and_then(|t| t.known.clone().flatten());
            held.and_then(|pr| pr.ready_since)
        };
        let ask = |p: &mut PrPoll, pr: SavedPr, at: f64| {
            let _ = p.due(&d, at);
            p.record(answered("/a", Some(pr), at));
        };
        // A push that went green between two answers: no answer saw it
        // running, but its checks started later.
        let mut p = on();
        ask(&mut p, green(50.0, true), 1000.0);
        ask(&mut p, green(1500.0, true), 2000.0);
        assert_eq!(since(&p), Some(2000.0), "a fresh time");
        // The same checks, seen again: the time holds.
        ask(&mut p, green(1500.0, true), 3000.0);
        assert_eq!(since(&p), Some(2000.0));
        // Unsure with checks run again: nothing to keep.
        ask(&mut p, green(2500.0, false), 4000.0);
        assert_eq!(since(&p), None);

        // The same while the Cockpit was off: the state file's time is not
        // inherited by a PR whose checks ran again since it was saved.
        let saved = SavedPr {
            ready_since: Some(1000.0),
            ..green(50.0, true)
        };
        let mut restarted = on();
        restarted.file_read(&file_of(&["a"], &saved), Some(&d));
        ask(&mut restarted, green(5000.0, true), 9000.0);
        assert_eq!(since(&restarted), Some(9000.0));
    }

    /// An answer for `/a` to the ask made at `asked`.
    fn polled(answer: PollAnswer, asked: f64) -> PrPolled {
        PrPolled {
            directory: "/a".into(),
            asked,
            answer,
            epoch: asked,
        }
    }

    /// A file holding `held` for each id.
    fn file_of(ids: &[&str], held: &SavedPr) -> BTreeMap<String, SavedPr> {
        ids.iter()
            .map(|id| ((*id).to_string(), held.clone()))
            .collect()
    }

    // The TypeScript findPrs tests retired in #300, each kept here.

    #[test]
    fn a_gh_failure_keeps_the_file_entry_only_while_on_its_branch() {
        // "keeps the previous PR when gh fails, but only for the same branch"
        let d = data(vec![ws("a", "/a"), ws("b", "/a")]);
        let mut p = on();
        let other = SavedPr {
            branch: "old".into(),
            ..pr(&[])
        };
        let mut file = file_of(&["a"], &pr(&[]));
        file.insert("b".into(), other);
        p.file_read(&file, Some(&d));
        let _ = p.due(&d, 0.0);
        p.record(failed("/a", GhFailure::SignedOut, 0.0));
        let gone: BTreeMap<String, Option<SavedPr>> = [("b".to_string(), None)].into();
        assert_eq!(p.writes(&d, "/a"), gone, "a on feat stays, b on old goes");

        // Held on feat, then gh fails on feat2: the held PR is let go and
        // both entries, still on feat, are deleted.
        let _ = p.due(&d, 600.0);
        p.record(answered("/a", Some(pr(&[])), 600.0));
        p.file_read(&file_of(&["a", "b"], &pr(&[])), Some(&d));
        assert!(p.writes(&d, "/a").is_empty());
        let _ = p.due(&d, 900.0);
        p.record(polled(
            PollAnswer::Failed {
                branch: "feat2".into(),
                why: GhFailure::Unavailable,
            },
            900.0,
        ));
        let both: BTreeMap<String, Option<SavedPr>> =
            [("a".to_string(), None), ("b".to_string(), None)].into();
        assert_eq!(p.writes(&d, "/a"), both);
    }

    #[test]
    fn saves_a_long_waiting_check_as_running_never_stuck() {
        use crate::prs::stuck;
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let late = 100_000.0;
        let answer = queued_at(pr(&["pending"]), &[Some(1.0)]);
        assert!(stuck(answer.checks.as_deref().unwrap_or(&[]), late).is_some());
        let _ = p.due(&d, late);
        p.record(answered("/a", Some(answer), late));
        let held = p.targets.get("/a").and_then(|t| t.known.clone().flatten());
        assert_eq!(held.and_then(|pr| pr.health), Some(PrHealth::Running));
    }

    #[test]
    fn saves_each_answer_with_its_health_and_tone_for_the_agents_panel() {
        use crate::pr_colors::PrTone;
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let held = |p: &PrPoll| p.targets.get("/a").and_then(|t| t.known.clone().flatten());
        let look = |p: &PrPoll| held(p).map(|pr| (pr.health, pr.tone));
        let mut at = 0.0;
        let mut ask = |p: &mut PrPoll, pr: SavedPr| {
            let _ = p.due(&d, at);
            p.record(answered("/a", Some(pr), at));
            at += IDLE_SECS;
        };
        let cases = [
            (pr(&["pass", "fail"]), PrHealth::Failing, PrTone::Failing),
            (
                SavedPr {
                    conflicts: Some(true),
                    mergeable: None,
                    ..pr(&["pass"])
                },
                PrHealth::Conflicts,
                PrTone::Conflicts,
            ),
            (pr(&["pending"]), PrHealth::Running, PrTone::Running),
            (pr(&["pass"]), PrHealth::Ready, PrTone::Ready),
            (
                SavedPr {
                    draft: Some(true),
                    ..pr(&["pass"])
                },
                PrHealth::Quiet,
                PrTone::Draft,
            ),
            (
                SavedPr {
                    status: PrStatus::Merged,
                    ..pr(&["fail"])
                },
                PrHealth::Quiet,
                PrTone::Merged,
            ),
            (
                SavedPr {
                    mergeable: None,
                    ..pr(&["pass"])
                },
                PrHealth::Quiet,
                PrTone::Open,
            ),
            (
                SavedPr {
                    status: PrStatus::Closed,
                    ..pr(&["pending"])
                },
                PrHealth::Quiet,
                PrTone::Closed,
            ),
            (pr(&[]), PrHealth::Quiet, PrTone::Open),
        ];
        for (answer, health, tone) in cases {
            ask(&mut p, answer);
            assert_eq!(look(&p), Some((Some(health), Some(tone))));
        }

        // In the file as the TypeScript words, and an answer the file
        // already holds writes nothing.
        let saved = held(&p).unwrap();
        let text = serde_json::to_string(&saved).unwrap();
        assert!(text.contains(r#""health":"quiet""#) && text.contains(r#""tone":"open""#));
        p.file_read(&file_of(&["a"], &saved), Some(&d));
        assert!(p.writes(&d, "/a").is_empty());
        ask(&mut p, pr(&[]));
        assert!(
            p.writes(&d, "/a").is_empty(),
            "unchanged poll sends nothing"
        );
    }

    #[test]
    fn reads_an_entry_saved_before_health_or_with_a_word_it_does_not_know() {
        let old = r#"{"number":1,"url":"u","status":"open","branch":"b"}"#;
        let pr: SavedPr = serde_json::from_str(old).unwrap();
        assert_eq!((pr.health, pr.tone), (None, None));
        let odd =
            r#"{"number":1,"url":"u","status":"open","branch":"b","health":"grand","tone":7}"#;
        let pr: SavedPr = serde_json::from_str(odd).unwrap();
        assert_eq!((pr.health, pr.tone), (None, None), "dropped, not the entry");
    }

    #[test]
    fn a_git_failure_keeps_what_is_known_whatever_its_branch() {
        // "keeps the previous PR as-is when git itself failed, regardless of branch"
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        let other = SavedPr {
            branch: "other".into(),
            ..pr(&[])
        };
        p.file_read(&file_of(&["a"], &other), Some(&d));
        let _ = p.due(&d, 0.0);
        p.record(polled(PollAnswer::GitFailed, 0.0));
        assert!(
            p.writes(&d, "/a").is_empty(),
            "nothing held: the file stands"
        );
        let mut prs = file_of(&["a"], &other);
        p.overlay(&mut prs, &d);
        assert_eq!(prs.get("a"), Some(&other));

        // An answer held, then git fails: it is still held and shown.
        let _ = p.due(&d, 600.0);
        p.record(answered("/a", Some(pr(&[])), 600.0));
        p.file_read(&file_of(&["a"], &looked(pr(&[]))), Some(&d));
        let _ = p.due(&d, 900.0);
        p.record(polled(PollAnswer::GitFailed, 900.0));
        assert!(p.writes(&d, "/a").is_empty());
        let mut shown_now = BTreeMap::new();
        p.overlay(&mut shown_now, &d);
        assert_eq!(shown_now.get("a"), Some(&looked(pr(&[]))));
    }

    #[test]
    fn no_branch_or_not_a_repo_deletes_every_entry_in_the_directory() {
        // "drops the workspace when the directory is not a repo" and
        // "skips a directory with no branch and drops a PR that has gone":
        // git's not-a-repo and a detached HEAD both read as NoBranch (gh.rs).
        let d = data(vec![ws("a", "/a"), ws("b", "/a"), ws("c", "/c")]);
        let mut p = on();
        p.file_read(&file_of(&["a", "b", "c"], &pr(&[])), Some(&d));
        let _ = p.due(&d, 0.0);
        p.record(polled(PollAnswer::NoBranch, 0.0));
        let gone: BTreeMap<String, Option<SavedPr>> =
            [("a".to_string(), None), ("b".to_string(), None)].into();
        assert_eq!(p.writes(&d, "/a"), gone, "c is in another directory");
    }

    #[test]
    fn the_default_branch_deletes_a_pr_saved_for_it_and_overlays_none() {
        // The three workspaces in raymond-james-onboarding on main, each
        // saved with #1291, which was merged from main into a spike.
        let d = data(vec![ws("a", "/a"), ws("b", "/a"), ws("c", "/c")]);
        let mut from_main = pr(&[]);
        from_main.branch = "main".into();
        from_main.status = PrStatus::Merged;
        let file = file_of(&["a", "b", "c"], &from_main);
        let mut p = on();
        p.file_read(&file, Some(&d));
        let _ = p.due(&d, 0.0);
        p.record(polled(PollAnswer::DefaultBranch, 0.0));
        let gone: BTreeMap<String, Option<SavedPr>> =
            [("a".to_string(), None), ("b".to_string(), None)].into();
        assert_eq!(p.writes(&d, "/a"), gone, "c is in another directory");
        let mut shown_now = file.clone();
        p.overlay(&mut shown_now, &d);
        assert_eq!(shown_now.keys().collect::<Vec<_>>(), ["c"]);
        assert_eq!(PollAnswer::DefaultBranch.log_word(), "default branch");
    }

    #[test]
    fn log_words_carry_nothing_gh_printed() {
        assert_eq!(
            failed("/a", GhFailure::SignedOut, 0.0).answer.log_word(),
            "signed-out"
        );
        assert_eq!(answered("/a", None, 0.0).answer.log_word(), "none");
    }

    // A chat that starts outside its repo and works there by `cd`.

    const COSTA: &str = "https://github.com/o/costa/pull/";

    fn origin(ws: &str, number: u32, epoch: f64) -> (String, SavedPrOrigin) {
        let url = format!("{COSTA}{number}");
        let row = SavedPrOrigin {
            url: url.clone(),
            number: f64::from(number),
            workspace: ws.into(),
            epoch,
            session: Some("s".into()),
            surface: None,
        };
        (url, row)
    }

    fn origins(rows: &[(&str, u32, f64)]) -> BTreeMap<String, SavedPrOrigin> {
        rows.iter().map(|(w, n, e)| origin(w, *n, *e)).collect()
    }

    fn costa_pr(number: u32) -> SavedPr {
        let mut p = pr(&[]);
        p.number = f64::from(number);
        p.url = format!("{COSTA}{number}");
        p.branch = "costa-x".into();
        p
    }

    /// A poll whose directory `/a` has answered `first` at time 0.
    fn after(first: PollAnswer, rows: &[(&str, u32, f64)], d: &Data) -> PrPoll {
        let mut p = on();
        p.origins_read(&origins(rows));
        assert_eq!(p.due(d, 0.0), ["/a"]);
        p.record(polled(first, 0.0));
        p
    }

    #[test]
    fn a_chat_outside_a_repo_is_asked_for_by_its_pr_url() {
        let d = data(vec![ws("a", "/a"), ws("b", "/a")]);
        let mut p = after(PollAnswer::NotRepo, &[("a", 12, 5.0)], &d);
        assert_eq!(p.due(&d, 1.0), ["a"], "b opened no PR");
        assert_eq!(
            p.url_for("a").as_deref(),
            Some("https://github.com/o/costa/pull/12")
        );
        assert_eq!(p.url_for("/a"), None);
        p.record(PrPolled {
            directory: "a".into(),
            asked: 1.0,
            answer: PollAnswer::Answered {
                branch: "costa-x".into(),
                pr: Some(costa_pr(12)),
            },
            epoch: 1.0,
        });
        let mut prs = BTreeMap::new();
        p.overlay(&mut prs, &d);
        assert_eq!(prs.get("a").map(|p| p.number), Some(12.0));
        assert!(!prs.contains_key("b"));
        assert_eq!(p.writes(&d, "a").keys().collect::<Vec<_>>(), ["a"]);
        assert!(p.writes(&d, "/a").is_empty(), "the folder leaves a alone");
        let mut shown = BTreeMap::new();
        p.overlay(&mut shown, &d);
        assert_eq!(p.shown_in(&shown, &d, "a").len(), 1);
        assert_eq!(
            p.shown_in(&shown, &d, "/a").len(),
            1,
            "only b is the folder's"
        );
        // A later failure keeps the PR: the URL names it.
        let _ = p.due(&d, 400.0);
        p.record(PrPolled {
            directory: "a".into(),
            asked: 400.0,
            answer: PollAnswer::Failed {
                branch: String::new(),
                why: GhFailure::Unavailable,
            },
            epoch: 400.0,
        });
        let mut kept = BTreeMap::new();
        p.overlay(&mut kept, &d);
        assert_eq!(kept.get("a").map(|p| p.number), Some(12.0));
    }

    #[test]
    fn a_saved_pr_by_url_is_not_cleared_before_its_own_ask() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        p.file_read(&file_of(&["a"], &costa_pr(12)), Some(&d));
        p.origins_read(&origins(&[("a", 12, 5.0)]));
        let _ = p.due(&d, 0.0);
        p.record(polled(PollAnswer::NotRepo, 0.0));
        assert!(p.writes(&d, "/a").is_empty());
        let mut prs = file_of(&["a"], &costa_pr(12));
        p.overlay(&mut prs, &d);
        assert_eq!(prs.get("a").map(|p| p.number), Some(12.0));
    }

    #[test]
    fn a_repo_with_no_github_remote_asks_by_url_too() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = after(
            failed("/a", GhFailure::Repo, 0.0).answer,
            &[("a", 3, 1.0)],
            &d,
        );
        assert_eq!(p.due(&d, 1.0), ["a"]);
    }

    #[test]
    fn with_no_origin_a_folder_outside_a_repo_is_as_before() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = after(PollAnswer::NotRepo, &[("z", 4, 1.0)], &d);
        assert!(p.due(&d, 1.0).is_empty(), "z is not open here");
        let mut prs = file_of(&["a"], &pr(&[]));
        p.overlay(&mut prs, &d);
        assert!(prs.is_empty(), "not a repo still clears a's entry");
        assert_eq!(PollAnswer::NotRepo.log_word(), "not a repo");
    }

    #[test]
    fn a_repo_on_a_branch_keeps_asking_by_branch() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = after(
            answered("/a", Some(pr(&[])), 0.0).answer,
            &[("a", 12, 5.0)],
            &d,
        );
        assert!(p.due(&d, 1.0).is_empty(), "no ask by URL");
        assert_eq!(p.url_for("a"), None);
        let mut prs = BTreeMap::new();
        p.overlay(&mut prs, &d);
        assert_eq!(prs.get("a").map(|p| p.number), Some(7.0));
        // A detached HEAD is in a repo: no ask by URL either.
        let mut p = after(PollAnswer::NoBranch, &[("a", 12, 5.0)], &d);
        assert!(p.due(&d, 1.0).is_empty());
    }

    #[test]
    fn the_newest_origin_is_asked_and_a_newer_one_takes_over() {
        let d = data(vec![ws("a", "/a")]);
        let rows = [("a", 12, 5.0), ("a", 14, 9.0), ("a", 13, 7.0)];
        let mut p = after(PollAnswer::NotRepo, &rows, &d);
        let _ = p.due(&d, 1.0);
        assert_eq!(
            p.url_for("a").as_deref(),
            Some("https://github.com/o/costa/pull/14")
        );
        p.origins_read(&origins(&[("a", 14, 9.0), ("a", 15, 10.0)]));
        assert!(p.due(&d, 2.0).is_empty(), "the ask out still counts");
        assert_eq!(
            p.url_for("a").as_deref(),
            Some("https://github.com/o/costa/pull/15")
        );
        p.record(PrPolled {
            directory: "a".into(),
            asked: 1.0,
            answer: PollAnswer::Answered {
                branch: "costa-x".into(),
                pr: Some(costa_pr(14)),
            },
            epoch: 3.0,
        });
        let mut prs = BTreeMap::new();
        p.overlay(&mut prs, &d);
        assert!(prs.is_empty(), "the old PR's answer is dropped");
        assert_eq!(p.due(&d, 3.0), ["a"], "then the new PR is asked at once");
    }

    #[test]
    fn a_passing_failure_keeps_a_folder_outside_its_repo() {
        let d = data(vec![ws("a", "/a")]);
        let mut p = after(
            failed("/a", GhFailure::Repo, 0.0).answer,
            &[("a", 12, 5.0)],
            &d,
        );
        assert_eq!(p.due(&d, 1.0), ["a"]);
        p.record(PrPolled {
            directory: "a".into(),
            asked: 1.0,
            answer: PollAnswer::Answered {
                branch: "costa-x".into(),
                pr: Some(costa_pr(12)),
            },
            epoch: 1.0,
        });
        p.file_read(&file_of(&["a"], &costa_pr(12)), Some(&d));
        for (answer, at) in [
            (failed("/a", GhFailure::Unavailable, 0.0).answer, 2.0),
            (PollAnswer::GitFailed, 4.0),
        ] {
            let at = BACKOFF_CAP_SECS * at;
            assert!(p.due(&d, at).contains(&"/a".to_string()));
            p.record(polled(answer, at));
            assert!(p.writes(&d, "/a").is_empty(), "a's PR is not the folder's");
            let mut prs = file_of(&["a"], &costa_pr(12));
            p.overlay(&mut prs, &d);
            assert_eq!(prs.get("a").map(|p| p.number), Some(12.0));
        }
    }

    #[test]
    fn a_malformed_origin_row_is_ignored() {
        let state = r#"{"prOrigins": {
            "x": {"url": "https://github.com/o/costa/pull/1", "number": 1, "workspace": "a"},
            "y": {"url": "--repo=evil", "number": 2, "workspace": "a", "epoch": 9},
            "z": "nonsense",
            "https://github.com/o/costa/pull/3": {"url": "https://github.com/o/costa/pull/3", "number": 3, "workspace": "a", "epoch": 2}
        }}"#;
        let saved = crate::persist::SavedState::from_json(state).unwrap();
        assert_eq!(saved.pr_origins.len(), 2, "x has no epoch, z is no row");
        let d = data(vec![ws("a", "/a")]);
        let mut p = on();
        p.origins_read(&saved.pr_origins);
        let _ = p.due(&d, 0.0);
        p.record(polled(PollAnswer::NotRepo, 0.0));
        let _ = p.due(&d, 1.0);
        assert_eq!(
            p.url_for("a").as_deref(),
            Some("https://github.com/o/costa/pull/3"),
            "y is newer but not a PR link"
        );
    }
}
