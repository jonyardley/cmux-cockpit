//! The Loops section (issue #453), read only: a header like a lane's with
//! the count, then per loop its project and elapsed time, its status, one
//! line per issue, the attempt's time and the day's spend against their
//! caps, and each waiting park's whole question with the line that answers
//! it. Every word comes from the core's loop rows.

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use super::lanes::CARD_LEAD;
use super::parts::{Edge, pill, spans_width, spread};
use crate::model::{DOT, LANE_MARK, LoopIssue, LoopPark, LoopRow};
use crate::text::{fit, width, wrap};
use crate::theme;
use cockpit_core::panel::{Gauge, PillColors, Token};

/// The section's name on its header.
pub(super) const LOOPS_LABEL: &str = "LOOPS";
/// Under a park the loop could not post on its issue.
pub(super) const NOT_TOLD: &str = "owner not told";
/// A park's item and reason, or a loop's project, keep at least this many
/// cells before the time on their right.
const MIN_HEAD: usize = 10;
/// Before each line under a loop's title: the card lead's indent.
const BODY_LEAD: usize = CARD_LEAD;
/// The header's count, as a quiet lane's.
const COUNT: PillColors = PillColors {
    bg: Token::CountBg,
    fg: Token::MetaText,
};

/// The section's lines: a blank line, the header, then each loop; nothing
/// when there are no loops.
pub fn lines(rows: &[LoopRow], inner: usize) -> Vec<Line<'static>> {
    if rows.is_empty() {
        return Vec::new();
    }
    let mut out = vec![Line::default(), header(rows.len(), inner)];
    for row in rows {
        out.extend(one(row, inner));
    }
    out
}

/// The header: no fold mark, the lane mark, the name and the count; a
/// tight pane shortens the name and then drops the count.
fn header(count: usize, inner: usize) -> Line<'static> {
    let lead = 2 + width(LANE_MARK) + 1;
    let left = vec![
        Span::raw("  "),
        Span::styled(LANE_MARK, theme::ink(Token::Faint)),
        Span::raw(" "),
        Span::styled(
            fit(LOOPS_LABEL, inner.saturating_sub(lead)),
            theme::plain(theme::SECONDARY).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
        pill(count, COUNT),
    ];
    let room = inner.min(spans_width(&left));
    spread(clip(left, room), Vec::new(), inner, Edge::Plain)
}

/// One loop: title, status, issues, gauges, then its waiting parks.
fn one(row: &LoopRow, inner: usize) -> Vec<Line<'static>> {
    let room = inner.saturating_sub(BODY_LEAD);
    let mut out = vec![title(row, inner)];
    out.push(body(vec![Span::styled(
        fit(&row.status, room),
        theme::ink(row.status_ink),
    )]));
    for issue in &row.issues {
        out.push(body(issue_spans(issue, room)));
    }
    for gauge in row.time.iter().chain(std::iter::once(&row.spend)) {
        out.push(body(gauge_spans(gauge, room)));
    }
    for park in &row.parks {
        out.extend(park_lines(park, room));
    }
    out
}

/// The loop's dot and project on the left, its elapsed time on the right.
fn title(row: &LoopRow, inner: usize) -> Line<'static> {
    let lead = "  ";
    let fixed = width(lead) + width(DOT) + 1;
    let elapsed = fit(&row.elapsed, inner.saturating_sub(fixed + MIN_HEAD + 1));
    let gap = usize::from(!elapsed.is_empty());
    let name_room = inner.saturating_sub(fixed + width(&elapsed) + gap);
    let left = vec![
        Span::raw(lead),
        Span::styled(DOT, theme::ink(row.status_ink)),
        Span::raw(" "),
        Span::styled(fit(&row.project, name_room), theme::title()),
    ];
    let right = if elapsed.is_empty() {
        Vec::new()
    } else {
        vec![Span::styled(elapsed, theme::ink(Token::MetaText))]
    };
    spread(left, right, inner, Edge::Plain)
}

/// "● #41 Built", or "● #41 Built, attempt 2" past the first: the dot
/// and stage in the issue's ink, as the sidebar words it.
fn issue_spans(issue: &LoopIssue, room: usize) -> Vec<Span<'static>> {
    let name = issue
        .number
        .map_or_else(|| issue.item.clone(), |n| format!("#{n}"));
    let stage = if issue.attempt > 1 {
        format!("{}, attempt {}", issue.stage, issue.attempt)
    } else {
        issue.stage.clone()
    };
    let words = fit(&format!("{name} {stage}"), room.saturating_sub(2));
    vec![
        Span::styled(DOT, theme::ink(issue.ink)),
        Span::raw(" "),
        Span::styled(words, theme::ink(issue.ink)),
    ]
}

/// "Attempt 1h 12m of 3h": the label quiet, the figure in its ink; a
/// tight pane shortens the label before the figure.
fn gauge_spans(gauge: &Gauge, room: usize) -> Vec<Span<'static>> {
    let text = fit(&gauge.text, room);
    let gap = usize::from(!text.is_empty());
    let label = fit(&gauge.label, room.saturating_sub(width(&text) + gap));
    let mut out = Vec::new();
    if !label.is_empty() {
        out.push(Span::styled(label, theme::ink(Token::MetaText)));
        out.push(Span::raw(" "));
    }
    out.push(Span::styled(text, theme::ink(gauge.ink)));
    out
}

/// A waiting park: its item and reason with its wait on the right, the whole question wrapped,
/// "owner not told" when unannounced, then the answer line when it has one.
fn park_lines(park: &LoopPark, room: usize) -> Vec<Line<'static>> {
    let ask = theme::ink(Token::ClayText);
    let waited = fit(&park.waited, room.saturating_sub(MIN_HEAD + 1));
    let gap = usize::from(!waited.is_empty());
    let head = fit(
        &format!("{} {}", park.item, park.reason),
        room.saturating_sub(width(&waited) + gap),
    );
    let left = vec![Span::raw(" ".repeat(BODY_LEAD)), Span::styled(head, ask)];
    let right = vec![Span::styled(waited, theme::ink(Token::MetaText))];
    let mut out = vec![spread(left, right, BODY_LEAD + room, Edge::Plain)];
    let all = park.question.split_whitespace().count();
    for line in wrap(&park.question, room, all) {
        out.push(body(vec![Span::styled(line, theme::ink(Token::Secondary))]));
    }
    if park.unannounced {
        out.push(body(vec![Span::styled(fit(NOT_TOLD, room), ask)]));
    }
    if let Some(copy) = &park.copy {
        out.push(answer_line(copy, room));
    }
    out
}

/// The answer stays on one row, so a copy from the terminal pastes as one
/// command: it gives up the body's indent before it is cut.
fn answer_line(copy: &str, room: usize) -> Line<'static> {
    let inner = BODY_LEAD + room;
    let lead = if width(copy) <= room {
        BODY_LEAD
    } else {
        inner.saturating_sub(width(copy))
    };
    let text = fit(copy, inner.saturating_sub(lead));
    let left = vec![
        Span::raw(" ".repeat(lead)),
        Span::styled(text, theme::ink(Token::BlueText)),
    ];
    let used = spans_width(&left);
    spread(left, Vec::new(), used, Edge::Plain)
}

/// A line under a loop's title, after the body's indent.
fn body(spans: Vec<Span<'static>>) -> Line<'static> {
    let mut left = vec![Span::raw(" ".repeat(BODY_LEAD))];
    left.extend(spans);
    let inner = spans_width(&left);
    spread(left, Vec::new(), inner, Edge::Plain)
}

/// The spans that fit `room` cells whole; the rest are left off.
fn clip(spans: Vec<Span<'static>>, room: usize) -> Vec<Span<'static>> {
    let mut used = 0;
    spans
        .into_iter()
        .take_while(|s| {
            used += width(&s.content);
            used <= room
        })
        .collect()
}
