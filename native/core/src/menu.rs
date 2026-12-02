//! The card menu and the project menu (src/cockpit/views/parts.ts
//! `cardMenu`, src/cockpit/views/headers.ts `projectMenu`): what each item
//! says and what picking it does. The sidebar builds them as context menus;
//! here one menu is open at a time, held in the session, so a shell draws
//! the open one with its items' words live each frame and sends back the
//! item picked. cmux drops submenus, so every item sits at the top level,
//! grouped by dividers and prefixed by what it moves.

use crate::data::{Data, Workspace};
use crate::edit::edit_label;
use crate::js::non_empty;
use crate::lanes::LaneKey;
use crate::projects::{OTHER_KEY, is_project_key};
use crate::prs::{PrSummary, pr_summary};
use crate::session::{Outbound, Param, Session};
use crate::status::{PrRef, open_pr_label};

/// What a menu is open on.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, facet::Facet)]
#[repr(u8)]
pub enum MenuTarget {
    /// A card's menu, by workspace id.
    Card { id: String },
    /// A project's menu, by project key: on its header, or on its row
    /// among the quiet projects, whose first item words it differently.
    Project { key: String, quiet: bool },
}

/// What picking an item does. Deserialize lets a shell send a pick as a
/// file (the runner's cockpit-publish outbox).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, facet::Facet)]
#[repr(u8)]
pub enum MenuAction {
    /// A new session in the card's project folder.
    NewSession,
    /// Moves the card into the lane.
    Lane(LaneKey),
    /// Moves the card into the project, kept until cleared.
    Project(String),
    ClearProjectOverride,
    /// Makes a project from the card's folder.
    NewProjectFromFolder,
    /// Pin, or Unpin when the card is pinned.
    TogglePin,
    MarkRead,
    /// Opens the card's PR in the browser, when it has a link.
    OpenPr,
    /// Puts the card's PR link on the clipboard; only offered with one.
    CopyPrLink,
    /// Puts the card's branch on the clipboard; only offered with one.
    CopyBranch,
    /// Dismiss needs you, or Restore needs you when dismissed.
    ToggleNeeds,
    /// The project menu's new session in the project's folder.
    OpenProject,
    /// The project menu's Edit project.
    EditProject,
    /// Puts the card's Claude session id on the clipboard; only offered
    /// with one.
    CopySessionId,
}

/// One line of a menu: an item, or a divider between groups.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, facet::Facet)]
#[repr(u8)]
pub enum MenuItem {
    Item { label: String, action: MenuAction },
    Divider,
}

impl MenuItem {
    fn item(label: impl Into<String>, action: MenuAction) -> MenuItem {
        MenuItem::Item {
            label: label.into(),
            action,
        }
    }

    /// The item's words, "" for a divider.
    pub fn label(&self) -> &str {
        match self {
            MenuItem::Item { label, .. } => label,
            MenuItem::Divider => "",
        }
    }
}

/// The open menu: what it is on and its items, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, facet::Facet)]
pub struct MenuView {
    pub target: MenuTarget,
    pub items: Vec<MenuItem>,
}

/// What Jon does with a menu, as the core's events carry it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, facet::Facet)]
#[repr(u8)]
#[serde(deny_unknown_fields)]
pub enum MenuEvent {
    /// Opens the card's menu; nothing for a workspace not in the frame.
    OpenCard { id: String },
    /// Opens the project's menu, on its header or (`quiet`) its quiet row.
    OpenProject { key: String, quiet: bool },
    /// Closes the menu with nothing picked.
    Close,
    /// Picks an item of the open menu, which then closes.
    Pick(MenuAction),
}

/// The card's branch, when cmux knows it.
fn branch_of(w: Option<&Workspace>) -> Option<&str> {
    non_empty(w.and_then(|w| w.branch.as_deref()))
}

/// "✓ " before the current choice.
fn ticked(on: bool, label: String) -> String {
    if on { format!("✓ {label}") } else { label }
}

impl Session {
    /// The card's menu, as the sidebar's context menu on a card lists it.
    pub fn card_menu(&mut self, data: &Data, w: Option<&Workspace>) -> Vec<MenuItem> {
        let mut items = vec![
            MenuItem::item(self.new_session_label(w), MenuAction::NewSession),
            MenuItem::Divider,
        ];
        let lane = w.map(|w| self.lane_of(data, w));
        items.extend(self.lanes.iter().map(|l| {
            let label = ticked(lane.as_ref() == Some(&l.key), format!("Lane: {}", l.name));
            MenuItem::item(label, MenuAction::Lane(l.key.clone()))
        }));
        items.push(MenuItem::Divider);
        // The project items left the card, so this is the only way back
        // from a Move to project saved before they did.
        if self.has_project_override(w) {
            items.push(MenuItem::item(
                "Clear project override",
                MenuAction::ClearProjectOverride,
            ));
            items.push(MenuItem::Divider);
        }
        let pinned = w.is_some_and(Workspace::is_pinned);
        items.push(MenuItem::item(
            if pinned { "Unpin" } else { "Pin" },
            MenuAction::TogglePin,
        ));
        items.push(MenuItem::item("Mark read", MenuAction::MarkRead));
        // Only its tag and link, which no clock moves.
        let pr = pr_summary(&self.saved, w, 0.0);
        let link = pr.as_ref().and_then(PrSummary::web_link);
        // Worded from the link the click opens, so a PR whose link is no
        // web link says it has none rather than offering a dead Open PR.
        let pr_ref = pr.as_ref().map(|p| PrRef {
            tag: &p.tag,
            url: link.as_deref(),
        });
        items.push(MenuItem::item(open_pr_label(pr_ref), MenuAction::OpenPr));
        if link.is_some() {
            items.push(MenuItem::item("Copy PR link", MenuAction::CopyPrLink));
        }
        if branch_of(w).is_some() {
            items.push(MenuItem::item("Copy branch", MenuAction::CopyBranch));
        }
        if self.session_id_of(w).is_some() {
            items.push(MenuItem::item("Copy session ID", MenuAction::CopySessionId));
        }
        let needs = if self.is_needs_dismissed(w) {
            "Restore needs you"
        } else {
            "Dismiss needs you"
        };
        items.push(MenuItem::item(needs, MenuAction::ToggleNeeds));
        items
    }

    /// A project's menu: open a session in it, or edit it. Other has no edit.
    pub fn project_menu(&self, k: &str) -> Vec<MenuItem> {
        let mut items = vec![MenuItem::item(
            self.project_new_label(k),
            MenuAction::OpenProject,
        )];
        if is_project_key(&self.projects, k) {
            items.push(MenuItem::Divider);
            items.push(MenuItem::item(edit_label(k), MenuAction::EditProject));
        }
        items
    }

    /// A quiet project's menu: open a session in it (or say why not), or
    /// edit it. A quiet row is always a project's, so Edit is always there.
    pub fn quiet_menu(&self, k: &str) -> Vec<MenuItem> {
        vec![
            MenuItem::item(self.quiet_label(k), MenuAction::OpenProject),
            MenuItem::Divider,
            MenuItem::item(edit_label(k), MenuAction::EditProject),
        ]
    }

    /// What the open menu is on, if one is open.
    pub fn menu_target(&self) -> Option<&MenuTarget> {
        self.menu.as_ref()
    }

    /// Whether a menu can stay open on `target` in this frame: a card's
    /// while its workspace is in the frame, a project's while the project
    /// is in the table, or it is Other.
    fn menu_holds(&self, data: &Data, target: &MenuTarget) -> bool {
        match target {
            MenuTarget::Card { id } => data.ws_by_id(id).is_some(),
            MenuTarget::Project { key, .. } => {
                key == OTHER_KEY || is_project_key(&self.projects, key)
            }
        }
    }

    /// Closes the open menu once what it is open on has gone: a card's
    /// workspace left the frame, or a project left the table. The core
    /// runs this after every event, before any shell reads the menu.
    pub(crate) fn close_stale_menu(&mut self, data: &Data) {
        if self
            .menu
            .as_ref()
            .is_some_and(|t| !self.menu_holds(data, t))
        {
            self.menu = None;
        }
    }

    /// The open menu with its items for this frame; none while what it is
    /// open on has gone.
    pub fn menu_view(&mut self, data: &Data) -> Option<MenuView> {
        let target = self.menu.clone()?;
        if !self.menu_holds(data, &target) {
            return None;
        }
        let items = match &target {
            MenuTarget::Card { id } => self.card_menu(data, data.ws_by_id(id)),
            MenuTarget::Project { key, quiet: false } => self.project_menu(key),
            MenuTarget::Project { key, quiet: true } => self.quiet_menu(key),
        };
        Some(MenuView { target, items })
    }

    /// Takes a menu event against the frame.
    pub fn menu(&mut self, data: &Data, e: MenuEvent) {
        match e {
            MenuEvent::OpenCard { id } => {
                if data.ws_by_id(&id).is_some() {
                    self.menu = Some(MenuTarget::Card { id });
                }
            }
            MenuEvent::OpenProject { key, quiet } => {
                let target = MenuTarget::Project { key, quiet };
                if self.menu_holds(data, &target) {
                    self.menu = Some(target);
                }
            }
            MenuEvent::Close => self.menu = None,
            MenuEvent::Pick(action) => {
                if let Some(target) = self.menu.take() {
                    self.pick(data, &target, action);
                }
            }
        }
    }

    /// Carries out an item picked on `target`. An item of the other kind
    /// of menu does nothing.
    fn pick(&mut self, data: &Data, target: &MenuTarget, action: MenuAction) {
        match target {
            MenuTarget::Card { id } => self.pick_card(data, data.ws_by_id(id), action),
            MenuTarget::Project { key, .. } => match action {
                MenuAction::OpenProject => self.open_project_workspace(data, key, None),
                MenuAction::EditProject => self.open_editor(key),
                _ => {}
            },
        }
    }

    fn pick_card(&mut self, data: &Data, w: Option<&Workspace>, action: MenuAction) {
        match action {
            MenuAction::NewSession => self.new_session_for(data, w),
            MenuAction::Lane(lane) => self.move_to_lane(data, w, lane),
            MenuAction::Project(key) => self.move_to_project(w, &key),
            MenuAction::ClearProjectOverride => self.clear_project_override(w),
            MenuAction::NewProjectFromFolder => self.create_project_from(w),
            MenuAction::TogglePin => {
                let pinned = w.is_some_and(Workspace::is_pinned);
                self.workspace_action(w, if pinned { "unpin" } else { "pin" });
            }
            MenuAction::MarkRead => self.workspace_action(w, "mark_read"),
            MenuAction::OpenPr => {
                if let Some(url) = self.pr_link(w) {
                    self.outbox.push(Outbound::OpenUrl { url });
                }
            }
            MenuAction::CopyPrLink => {
                if let Some(text) = self.pr_link(w) {
                    self.outbox.push(Outbound::Copy { text });
                }
            }
            MenuAction::CopyBranch => {
                if let Some(text) = branch_of(w) {
                    self.outbox.push(Outbound::Copy {
                        text: text.to_string(),
                    });
                }
            }
            MenuAction::CopySessionId => {
                if let Some(text) = self.session_id_of(w) {
                    self.outbox.push(Outbound::Copy { text });
                }
            }
            MenuAction::ToggleNeeds => {
                if self.is_needs_dismissed(w) {
                    self.restore_needs(w);
                } else {
                    self.dismiss_needs(w);
                }
            }
            MenuAction::OpenProject | MenuAction::EditProject => {}
        }
    }

    /// The card's PR link, for Open PR and Copy PR link alike.
    fn pr_link(&self, w: Option<&Workspace>) -> Option<String> {
        pr_summary(&self.saved, w, 0.0)
            .as_ref()
            .and_then(PrSummary::web_link)
    }

    /// The Claude session id of the agent the card speaks for. A stand-in
    /// for a CI wait or a park has a made-up id, and so does an agent the
    /// runner saw before Claude Code named its session ("pid:" and its
    /// pid, runner/src/join.rs), so neither has one. The runner marks
    /// every agent it reports "claude", so no kind means not Claude Code.
    fn session_id_of(&mut self, w: Option<&Workspace>) -> Option<String> {
        self.agent_of(w)
            .filter(|a| !a.stand_in && a.kind.as_deref() == Some("claude"))
            .map(|a| a.id)
            .filter(|id| !id.is_empty() && !id.starts_with("pid:"))
    }

    /// A cmux workspace action (pin, unpin, mark_read) on the card.
    fn workspace_action(&mut self, w: Option<&Workspace>, action: &str) {
        if let Some(w) = w {
            let id = Param::Str(w.id.clone());
            self.cmux(
                "workspace.action",
                vec![
                    ("action", Param::Str(action.to_string())),
                    ("workspace_id", id),
                ],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::SavedState;
    use crate::projects::Project;

    fn table() -> Vec<Project> {
        serde_json::from_str(
            r##"[{"match": "/dev/app", "name": "App", "color": "#000000", "icon": "x", "root": "/r/app"},
                {"match": "applet", "name": "Applet", "color": "#111111", "icon": "x"}]"##,
        )
        .unwrap()
    }

    /// Main activity with its anchor and card `a` (in /x/dev/app on branch
    /// feat, PR #7 with a link, agent sess-1), Parked with its anchor, and a pinned card `p` with no
    /// folder.
    fn data() -> Data {
        serde_json::from_value(serde_json::json!({
            "epoch": 1000.0,
            "groups": [
                { "id": "g-main", "name": "Main activity", "anchorId": "anchor-main" },
                { "id": "g-parked", "name": "Parked", "anchorId": "anchor-parked" },
            ],
            "workspaces": [
                { "id": "anchor-main", "title": "Main activity", "group": "g-main" },
                { "id": "a", "group": "g-main", "directory": "/x/dev/app", "branch": "feat",
                  "pr": { "number": 7, "status": "open", "url": "https://example.com/pr/7" },
                  "agents": [{ "id": "sess-1", "kind": "claude", "status": "thinking" }] },
                { "id": "anchor-parked", "title": "Parked", "group": "g-parked" },
                { "id": "p", "group": "g-parked", "pinned": true },
            ],
        }))
        .unwrap()
    }

    fn session() -> Session {
        Session::new(table(), SavedState::default())
    }

    fn labels(items: &[MenuItem]) -> Vec<&str> {
        items.iter().map(MenuItem::label).collect()
    }

    fn open_card(s: &mut Session, d: &Data, id: &str) {
        s.menu(d, MenuEvent::OpenCard { id: id.into() });
    }

    #[test]
    fn the_card_menu_lists_every_group_in_the_sidebars_order() {
        let (mut s, d) = (session(), data());
        let items = s.card_menu(&d, d.ws_by_id("a"));
        assert_eq!(
            labels(&items),
            [
                "New session in App",
                "",
                "✓ Lane: Main activity",
                "Lane: For review",
                "Lane: Background",
                "Lane: Parked",
                "Lane: Unsorted",
                "",
                "Pin",
                "Mark read",
                "Open PR #7",
                "Copy PR link",
                "Copy branch",
                "Copy session ID",
                "Dismiss needs you",
            ]
        );
    }

    #[test]
    fn offers_to_clear_a_saved_project_override_and_nothing_without_one() {
        let (mut s, d) = (session(), data());
        let words = |s: &mut Session| {
            let items = s.card_menu(&d, d.ws_by_id("p"));
            labels(&items)
                .iter()
                .map(|w| w.to_string())
                .collect::<Vec<_>>()
        };
        assert!(!words(&mut s).iter().any(|w| w.contains("project override")));
        s.move_to_project(d.ws_by_id("p"), "/dev/app");
        let with = words(&mut s);
        assert_eq!(
            &with[6..=10],
            ["Lane: Unsorted", "", "Clear project override", "", "Unpin"]
        );
        open_card(&mut s, &d, "p");
        s.menu(&d, MenuEvent::Pick(MenuAction::ClearProjectOverride));
        assert!(!s.has_project_override(d.ws_by_id("p")));
        assert!(!words(&mut s).iter().any(|w| w.contains("project override")));
    }

    #[test]
    fn offers_copy_session_id_only_for_a_named_claude_code_session() {
        for agent in [
            serde_json::json!({ "id": "sess-2", "kind": "codex", "status": "thinking" }),
            serde_json::json!({ "id": "sess-2", "status": "thinking" }),
            serde_json::json!({ "id": "pid:42", "kind": "claude", "status": "thinking" }),
        ] {
            let d: Data = serde_json::from_value(serde_json::json!({
                "epoch": 1000.0,
                "workspaces": [{ "id": "c", "agents": [agent] }],
            }))
            .unwrap();
            let mut s = session();
            let items = s.card_menu(&d, d.ws_by_id("c"));
            assert!(!labels(&items).contains(&"Copy session ID"), "{agent}");
            open_card(&mut s, &d, "c");
            s.menu(&d, MenuEvent::Pick(MenuAction::CopySessionId));
            assert!(s.outbox().is_empty(), "{agent}");
        }
    }

    #[test]
    fn a_pinned_card_with_no_folder_or_pr_says_so() {
        let (mut s, d) = (session(), data());
        let items = s.card_menu(&d, d.ws_by_id("p"));
        let words = labels(&items);
        assert!(words.contains(&"✓ Lane: Parked"));
        assert!(words.contains(&"Unpin"));
        assert!(words.contains(&"No PR to open"));
        assert!(!words.contains(&"Copy PR link"));
        assert!(!words.contains(&"Copy branch"));
        assert!(!words.contains(&"Copy session ID"));
        assert!(words.contains(&"New session (project has no folder)"));
    }

    #[test]
    fn the_project_menu_offers_edit_only_on_a_known_project() {
        let s = session();
        assert_eq!(
            labels(&s.project_menu("/dev/app")),
            ["New session in App", "", "Edit project"]
        );
        assert_eq!(
            labels(&s.project_menu("applet")),
            [
                "New session (project has no folder)",
                "",
                "Edit project (its first match is too short to save)"
            ]
        );
        assert_eq!(
            labels(&s.project_menu("other")),
            ["New session (project has no folder)"]
        );
    }

    #[test]
    fn a_quiet_rows_menu_words_its_first_item_as_the_row_does() {
        let (mut s, d) = (session(), data());
        assert_eq!(
            labels(&s.quiet_menu("applet")),
            [
                "Applet has no folder to open",
                "",
                "Edit project (its first match is too short to save)"
            ]
        );
        let open = MenuEvent::OpenProject {
            key: "/dev/app".into(),
            quiet: true,
        };
        s.menu(&d, open);
        let view = s.menu_view(&d).unwrap();
        assert_eq!(
            labels(&view.items),
            ["New session in App", "", "Edit project"]
        );
    }

    #[test]
    fn opens_a_card_menu_only_for_a_workspace_in_the_frame() {
        let (mut s, d) = (session(), data());
        open_card(&mut s, &d, "gone");
        assert_eq!(s.menu_target(), None);
        open_card(&mut s, &d, "a");
        let view = s.menu_view(&d).unwrap();
        assert_eq!(view.target, MenuTarget::Card { id: "a".into() });
        assert_eq!(
            view.items.first().map(MenuItem::label),
            Some("New session in App")
        );
    }

    #[test]
    fn closes_a_card_menu_whose_workspace_left_the_frame() {
        let (mut s, d) = (session(), data());
        open_card(&mut s, &d, "p");
        let mut later = data();
        if let Some(list) = later.workspaces.as_mut() {
            list.retain(|w| w.id != "p");
        }
        assert_eq!(s.menu_view(&later), None);
        s.close_stale_menu(&later);
        assert_eq!(s.menu_target(), None);
    }

    #[test]
    fn a_project_menu_opens_only_on_a_project_or_other_and_closes_when_its_project_goes() {
        let (mut s, d) = (session(), data());
        let open = |key: &str| MenuEvent::OpenProject {
            key: key.into(),
            quiet: false,
        };
        s.menu(&d, open("/dev/gone"));
        assert_eq!(s.menu_target(), None);
        s.menu(&d, open(OTHER_KEY));
        assert!(s.menu_view(&d).is_some());
        s.menu(&d, open("applet"));
        assert!(s.menu_view(&d).is_some());
        // The table rebuilt without Applet: its menu shows nothing and closes,
        // so a late Edit project picks nothing.
        let only_app = serde_json::from_str(
            r##"[{"match": "/dev/app", "name": "App", "color": "#000000", "icon": "x", "root": "/r/app"}]"##,
        )
        .unwrap();
        s.set_projects(only_app);
        assert_eq!(s.menu_view(&d), None);
        s.close_stale_menu(&d);
        assert_eq!(s.menu_target(), None);
        s.menu(&d, MenuEvent::Pick(MenuAction::EditProject));
        assert_eq!(s.editing_project(), None);
    }

    #[test]
    fn a_pick_closes_the_menu_and_a_pick_with_none_open_does_nothing() {
        let (mut s, d) = (session(), data());
        s.menu(&d, MenuEvent::Pick(MenuAction::MarkRead));
        assert!(s.outbox().is_empty());
        open_card(&mut s, &d, "a");
        s.menu(&d, MenuEvent::Close);
        assert_eq!(s.menu_target(), None);
        assert!(s.outbox().is_empty());
        open_card(&mut s, &d, "a");
        s.menu(&d, MenuEvent::Pick(MenuAction::MarkRead));
        assert_eq!(s.menu_target(), None);
        let want = [
            ("action".to_string(), Param::Str("mark_read".into())),
            ("workspace_id".to_string(), Param::Str("a".into())),
        ];
        assert!(matches!(
            s.outbox(),
            [Outbound::Cmux { method, params }]
                if method == "workspace.action" && params.as_slice() == want
        ));
    }

    #[test]
    fn pin_unpins_a_pinned_card() {
        let (mut s, d) = (session(), data());
        for (id, want) in [("a", "pin"), ("p", "unpin")] {
            open_card(&mut s, &d, id);
            s.menu(&d, MenuEvent::Pick(MenuAction::TogglePin));
            let sent = s.take_outbox();
            let first = ("action".to_string(), Param::Str(want.into()));
            assert!(
                matches!(sent.as_slice(), [Outbound::Cmux { params, .. }]
                    if params.first() == Some(&first)),
                "{id}: {sent:?}"
            );
        }
    }

    #[test]
    fn open_pr_opens_the_link_and_nothing_without_one() {
        let (mut s, d) = (session(), data());
        open_card(&mut s, &d, "a");
        s.menu(&d, MenuEvent::Pick(MenuAction::OpenPr));
        assert_eq!(
            s.take_outbox(),
            [Outbound::OpenUrl {
                url: "https://example.com/pr/7".into()
            }]
        );
        open_card(&mut s, &d, "p");
        s.menu(&d, MenuEvent::Pick(MenuAction::OpenPr));
        assert!(s.outbox().is_empty());
    }

    #[test]
    fn open_pr_opens_only_a_web_link() {
        for url in ["file:///Applications/Calculator.app", "-a", "u"] {
            let mut s = session();
            let d: Data = serde_json::from_value(serde_json::json!({
                "epoch": 1000.0,
                "workspaces": [
                    { "id": "a", "directory": "/x/dev/app",
                      "pr": { "number": 7, "status": "open", "url": url } },
                ],
            }))
            .unwrap();
            open_card(&mut s, &d, "a");
            s.menu(&d, MenuEvent::Pick(MenuAction::OpenPr));
            assert!(s.outbox().is_empty(), "{url}");
        }
    }

    #[test]
    fn copies_the_pr_link_branch_and_session_id_and_nothing_without_them() {
        let (mut s, d) = (session(), data());
        for (action, text) in [
            (MenuAction::CopyPrLink, "https://example.com/pr/7"),
            (MenuAction::CopyBranch, "feat"),
            (MenuAction::CopySessionId, "sess-1"),
        ] {
            open_card(&mut s, &d, "a");
            s.menu(&d, MenuEvent::Pick(action.clone()));
            assert_eq!(s.take_outbox(), [Outbound::Copy { text: text.into() }]);
            open_card(&mut s, &d, "p");
            s.menu(&d, MenuEvent::Pick(action));
            assert!(s.outbox().is_empty());
        }
    }

    #[test]
    fn offers_copy_pr_link_only_for_a_web_link_and_copy_branch_and_session_id_only_when_set() {
        let mut s = session();
        let d: Data = serde_json::from_value(serde_json::json!({
            "epoch": 1000.0,
            "workspaces": [
                { "id": "a", "branch": "",
                  "pr": { "number": 7, "status": "open", "url": "file:///x" },
                  "agents": [{ "id": "", "kind": "claude", "status": "thinking" }] },
            ],
        }))
        .unwrap();
        let items = s.card_menu(&d, d.ws_by_id("a"));
        let words = labels(&items);
        assert!(words.contains(&"PR #7 has no link"));
        assert!(!words.contains(&"Copy PR link"));
        assert!(!words.contains(&"Copy branch"));
        assert!(!words.contains(&"Copy session ID"));
        for action in [
            MenuAction::CopyPrLink,
            MenuAction::CopyBranch,
            MenuAction::CopySessionId,
        ] {
            open_card(&mut s, &d, "a");
            s.menu(&d, MenuEvent::Pick(action));
            assert!(s.outbox().is_empty());
        }
    }

    #[test]
    fn a_project_menu_opens_a_session_or_the_editor() {
        let (mut s, d) = (session(), data());
        let open = || MenuEvent::OpenProject {
            key: "/dev/app".into(),
            quiet: false,
        };
        s.menu(&d, open());
        s.menu(&d, MenuEvent::Pick(MenuAction::OpenProject));
        assert!(matches!(
            s.take_outbox().as_slice(),
            [Outbound::Cmux { method, .. }] if method == "workspace.create"
        ));
        s.menu(&d, open());
        s.menu(&d, MenuEvent::Pick(MenuAction::EditProject));
        assert_eq!(s.editing_project(), Some("/dev/app"));
    }

    #[test]
    fn an_item_of_the_other_menu_does_nothing() {
        let (mut s, d) = (session(), data());
        let open = MenuEvent::OpenProject {
            key: "/dev/app".into(),
            quiet: false,
        };
        s.menu(&d, open);
        s.menu(&d, MenuEvent::Pick(MenuAction::MarkRead));
        open_card(&mut s, &d, "a");
        s.menu(&d, MenuEvent::Pick(MenuAction::EditProject));
        assert!(s.outbox().is_empty());
        assert_eq!(s.editing_project(), None);
        assert_eq!(s.menu_target(), None);
    }
}
