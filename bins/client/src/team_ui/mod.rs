//! Party ("Tổ đội") on the client: the `team_*` / `lead` server lines, the
//! Ctrl+right-click player menu (original `PopUpContextPeopleMenu`) and the invite prompt.
//!
//! Protocol: `docs/spec/to-doi-party-spec.md` and `bins/gameserver/src/team.rs`.
//! Names on the wire have spaces replaced by `_`.
//!
//! `panel`: the party panel on `P`. `hp`: member HP rows at the left.

use std::collections::HashMap;

use bevy::prelude::*;

use crate::bitmap_font::BitmapText;
use crate::audio::{Audio, UiSound};
use crate::ui_manager::{UiLayer, UiPointerState, UiSurface, UiSurfaceKind};
use crate::{Form, Net, RemotePlayers};

const TEXT_MAIN: Color = Color::srgb_u8(244, 235, 218);
const BORDER_GOLD: Color = Color::srgba(0.86, 0.70, 0.36, 0.85);
const PANEL_BG: Color = Color::srgba(0.08, 0.07, 0.05, 0.96);
const HOVER_BG: Color = Color::srgba(0.70, 0.56, 0.28, 0.35);
const INVITE_W: f32 = 300.0;

/// Writes a component field only when the value differs. Writing through Bevy's `Mut` marks the
/// component changed (and the UI layout dirty) even when the value is the same.
macro_rules! set_if_neq {
    ($place:expr, $value:expr) => {{
        let value = $value;
        if $place != value {
            $place = value;
        }
    }};
}

mod hp;
mod panel;

pub use hp::{spawn_team_hp, sync_team_hp};
pub use panel::{spawn_team_panel, sync_team_panel, update_team_panel};
use panel::PanelBtn;

/// One person of the party snapshot (`team_member`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamMember {
    pub id: u32,
    pub level: i32,
    pub leader: bool,
    pub world: i32,
    /// Wire name (`_` for spaces); see [`TeamMember::display_name`].
    pub name: String,
}

impl TeamMember {
    pub fn display_name(&self) -> String {
        self.name.replace('_', " ")
    }

    /// `MemberList` line: "name (level)".
    pub fn row_label(&self) -> String {
        format!("{} ({})", self.display_name(), self.level)
    }
}

/// Ctrl+right-click menu on another player, at a logical UI position.
#[derive(Clone, Debug, PartialEq)]
pub struct PeopleMenu {
    pub target: u32,
    pub pos: Vec2,
}

#[derive(Resource, Default)]
pub struct TeamState {
    /// Party id, 0 = no party.
    pub id: u32,
    /// Member cap of the leader (leader not counted).
    pub cap: i32,
    /// Leader first.
    pub members: Vec<TeamMember>,
    building: Option<(u32, i32, Vec<TeamMember>)>,
    /// `team_hp`: id -> (hp, hp_max, world).
    pub hp: HashMap<u32, (i32, i32, i32)>,
    pub lead_level: i32,
    pub lead_exp: i64,
    pub lead_next: i64,
    /// Open invite prompt: (leader id, display name).
    pub invite: Option<(u32, String)>,
    pub menu: Option<PeopleMenu>,
    menu_hovered: bool,
    /// Hovered invite button: `true` = "Đồng ý".
    invite_hovered: Option<bool>,
    /// Party panel (`P`).
    pub panel_open: bool,
    /// Selected `MemberList` line (player id).
    pub selected: Option<u32>,
    panel_hovered: Option<PanelBtn>,
    row_hovered: Option<usize>,
    /// `NearbyList` ("Người chơi"): the last `team_nearby` reply, nearest first.
    pub nearby: Vec<TeamMember>,
    near_building: Option<Vec<TeamMember>>,
    /// Selected `NearbyList` line (player id).
    pub near_selected: Option<u32>,
    near_hovered: Option<usize>,
}

fn wire_name(s: &str) -> String {
    s.replace(' ', "_")
}

impl TeamState {
    /// Applies one server line. Returns `true` when the line belongs to the party feature.
    pub fn handle_line(&mut self, line: &str) -> bool {
        let parts: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| parts.get(i).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        match parts.first().copied() {
            Some("team_invited") => {
                let name = parts.get(2..).map(|p| p.join(" ")).unwrap_or_default();
                self.invite = Some((num(1) as u32, name.replace('_', " ")));
            }
            Some("team_begin") => self.building = Some((num(1) as u32, num(2) as i32, Vec::new())),
            Some("team_member") => {
                if let Some((_, _, list)) = self.building.as_mut() {
                    list.push(TeamMember {
                        id: num(1) as u32,
                        level: num(2) as i32,
                        leader: num(3) == 1,
                        world: num(4) as i32,
                        name: parts.get(5..).map(|p| p.join("_")).unwrap_or_default(),
                    });
                }
            }
            Some("team_end") => {
                if let Some((id, cap, list)) = self.building.take() {
                    self.hp.retain(|k, _| list.iter().any(|m| m.id == *k));
                    self.id = id;
                    self.cap = cap;
                    self.members = list;
                    if self.selected.is_some_and(|id| !self.members.iter().any(|m| m.id == id)) {
                        self.selected = None;
                    }
                }
            }
            Some("team_none") => {
                self.id = 0;
                self.cap = 0;
                self.members.clear();
                self.hp.clear();
                self.building = None;
                self.selected = None;
            }
            Some("team_near_begin") => self.near_building = Some(Vec::new()),
            Some("team_near") => {
                if let Some(list) = self.near_building.as_mut() {
                    list.push(TeamMember {
                        id: num(1) as u32,
                        level: num(2) as i32,
                        leader: false,
                        world: 0,
                        name: parts.get(3..).map(|p| p.join("_")).unwrap_or_default(),
                    });
                }
            }
            Some("team_near_end") => {
                if let Some(list) = self.near_building.take() {
                    if self.near_selected.is_some_and(|id| !list.iter().any(|m| m.id == id)) {
                        self.near_selected = None;
                    }
                    self.nearby = list;
                }
            }
            Some("team_hp") => {
                self.hp.insert(num(1) as u32, (num(2) as i32, num(3) as i32, num(4) as i32));
            }
            Some("lead") => {
                self.lead_level = num(1) as i32;
                self.lead_exp = num(2);
                self.lead_next = num(3);
            }
            // Feedback comes in the `msg` line after it.
            Some("ok" | "fail") if parts.get(1).is_some_and(|v| v.starts_with("team_")) => {}
            _ => return false,
        }
        true
    }

    pub fn is_leader(&self, my_name: &str) -> bool {
        self.id != 0 && self.members.first().is_some_and(|m| m.leader && m.name == wire_name(my_name))
    }

    /// The "Mời vào nhóm" item shows with no party, or for the leader of a party that is not full.
    pub fn can_invite(&self, my_name: &str) -> bool {
        self.id == 0 || (self.is_leader(my_name) && (self.members.len() as i32 - 1) < self.cap)
    }
}

#[derive(Component)]
pub struct TeamMenuRoot;

#[derive(Component)]
pub struct TeamMenuItem;

#[derive(Component)]
pub struct TeamInviteRoot;

#[derive(Component)]
pub struct TeamInviteText;

/// `true` = "Đồng ý", `false` = "Từ chối".
#[derive(Component, Clone, Copy)]
pub struct TeamInviteBtn(bool);

pub fn spawn_team_ui(commands: &mut Commands) {

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                padding: UiRect::all(Val::Px(3.0)),
                border: UiRect::all(Val::Px(1.0)),
                display: Display::None,
                ..default()
            },
            BackgroundColor(PANEL_BG),
            BorderColor::all(BORDER_GOLD),
            GlobalZIndex(UiLayer::POPUP),
            UiSurface::new(UiSurfaceKind::TeamMenu, UiLayer::POPUP),
            TeamMenuRoot,
        ))
        .with_children(|menu| {
            menu.spawn((
                Node { padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)), ..default() },
                BackgroundColor(Color::NONE),
                TeamMenuItem,
            ))
            .with_children(|item| {
                item.spawn(BitmapText::label("Mời vào nhóm", 15.0, TEXT_MAIN));
            });
        });

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(50.0),
                top: Val::Percent(20.0),
                margin: UiRect::left(Val::Px(-INVITE_W / 2.0)),
                width: Val::Px(INVITE_W),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(10.0),
                padding: UiRect::all(Val::Px(12.0)),
                border: UiRect::all(Val::Px(1.5)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                display: Display::None,
                ..default()
            },
            BackgroundColor(PANEL_BG),
            BorderColor::all(BORDER_GOLD),
            GlobalZIndex(UiLayer::POPUP),
            UiSurface::new(UiSurfaceKind::TeamInvite, UiLayer::POPUP),
            TeamInviteRoot,
        ))
        .with_children(|root| {
            root.spawn((BitmapText::label("", 16.0, TEXT_MAIN), TeamInviteText));
            root.spawn(Node { column_gap: Val::Px(16.0), ..default() }).with_children(|row| {
                for (accept, label) in [(true, "Đồng ý"), (false, "Từ chối")] {
                    row.spawn((
                        Node {
                            width: Val::Px(96.0),
                            height: Val::Px(28.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(Color::NONE),
                        BorderColor::all(BORDER_GOLD),
                        TeamInviteBtn(accept),
                    ))
                    .with_children(|b| {
                        b.spawn(BitmapText::label(label, 15.0, TEXT_MAIN));
                    });
                }
            });
        });
}

fn under_cursor(pointer: &UiPointerState, cn: &ComputedNode, tf: &UiGlobalTransform) -> bool {
    pointer.cursor_phys.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt))
}

/// Clicks on the player menu and the invite prompt. Runs before `walk`, which opens the menu.
pub fn update_team_ui(
    f: Res<Form>,
    mouse: Res<ButtonInput<MouseButton>>,
    net: Res<Net>,
    audio: Res<Audio>,
    remote: Res<RemotePlayers>,
    mut team: ResMut<TeamState>,
    mut pointer: ResMut<UiPointerState>,
    item_q: Query<(&ComputedNode, &UiGlobalTransform), With<TeamMenuItem>>,
    btn_q: Query<(&TeamInviteBtn, &ComputedNode, &UiGlobalTransform)>,
) {
    if !f.in_game {
        team.menu = None;
        return;
    }

    if let Some(menu) = team.menu.clone() {
        let over_menu = pointer.allows(UiSurfaceKind::TeamMenu);
        team.menu_hovered = over_menu && item_q.iter().any(|(cn, tf)| under_cursor(&pointer, cn, tf));
        if !remote.positions.contains_key(&menu.target) {
            team.menu = None;
        } else if mouse.just_released(MouseButton::Left) {
            if team.menu_hovered && pointer.allows_left(UiSurfaceKind::TeamMenu) {
                pointer.consume_left();
                let _ = net.tx.send(format!("team_invite {}", menu.target));
                audio.play_ui(UiSound::WndOpenClose);
            }
            team.menu = None;
        } else if mouse.just_pressed(MouseButton::Right) && !over_menu {
            // A new Ctrl+right-click in `walk` opens it again at the new place.
            team.menu = None;
        }
    }
    if team.menu.is_none() {
        team.menu_hovered = false;
    }

    let Some((leader, _)) = team.invite.clone() else {
        team.invite_hovered = None;
        return;
    };
    let hovered = if pointer.allows(UiSurfaceKind::TeamInvite) {
        btn_q.iter().find_map(|(b, cn, tf)| under_cursor(&pointer, cn, tf).then_some(b.0))
    } else {
        None
    };
    if hovered.is_some() && hovered != team.invite_hovered {
        audio.play_ui(UiSound::OverOutgameBtn);
    }
    team.invite_hovered = hovered;
    if let Some(accept) = hovered {
        if mouse.just_released(MouseButton::Left) && pointer.allows_left(UiSurfaceKind::TeamInvite) {
            pointer.consume_left();
            let _ = net.tx.send(format!("team_reply {leader} {}", u8::from(accept)));
            audio.play_ui(UiSound::WndOpenClose);
            team.invite = None;
            team.invite_hovered = None;
        }
    }
}

pub fn sync_team_ui(
    team: Res<TeamState>,
    mut menu_q: Query<&mut Node, (With<TeamMenuRoot>, Without<TeamInviteRoot>)>,
    mut item_q: Query<&mut BackgroundColor, (With<TeamMenuItem>, Without<TeamInviteBtn>)>,
    mut invite_q: Query<&mut Node, (With<TeamInviteRoot>, Without<TeamMenuRoot>)>,
    mut text_q: Query<&mut BitmapText, With<TeamInviteText>>,
    mut btn_q: Query<(&TeamInviteBtn, &mut BackgroundColor), Without<TeamMenuItem>>,
) {
    for mut n in &mut menu_q {
        match &team.menu {
            Some(m) => {
                set_if_neq!(n.display, Display::Flex);
                set_if_neq!(n.left, Val::Px(m.pos.x + 2.0));
                set_if_neq!(n.top, Val::Px(m.pos.y + 2.0));
            }
            None => set_if_neq!(n.display, Display::None),
        }
    }
    for mut bg in &mut item_q {
        set_if_neq!(bg.0, if team.menu_hovered { HOVER_BG } else { Color::NONE });
    }
    for mut n in &mut invite_q {
        set_if_neq!(n.display, if team.invite.is_some() { Display::Flex } else { Display::None });
    }
    if let Some((_, name)) = &team.invite {
        let want = format!("[{name}] mời bạn gia nhập đội ngũ.");
        for mut t in &mut text_q {
            if t.text != want {
                t.text = want.clone();
            }
        }
    }
    for (b, mut bg) in &mut btn_q {
        set_if_neq!(bg.0, if team.invite_hovered == Some(b.0) { HOVER_BG } else { Color::NONE });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn feed(t: &mut TeamState, lines: &[&str]) {
        for l in lines {
            assert!(t.handle_line(l), "not a party line: {l}");
        }
    }

    #[test]
    fn snapshot_builds_the_party_leader_first() {
        let mut t = TeamState::default();
        feed(
            &mut t,
            &["team_begin 7 3", "team_member 11 20 1 53 Tieu_Phong", "team_member 22 18 0 11 Nhac", "team_end"],
        );
        assert_eq!((t.id, t.cap, t.members.len()), (7, 3, 2));
        assert_eq!(
            t.members[0],
            TeamMember { id: 11, level: 20, leader: true, world: 53, name: "Tieu_Phong".into() }
        );
        assert_eq!(t.members[0].display_name(), "Tieu Phong");
        assert!(t.is_leader("Tieu Phong"));
        assert!(!t.is_leader("Nhac"));
    }

    #[test]
    fn party_is_unchanged_until_team_end() {
        let mut t = TeamState::default();
        feed(&mut t, &["team_begin 7 3", "team_member 11 20 1 53 A", "team_end"]);
        feed(&mut t, &["team_begin 7 3", "team_member 11 20 1 53 A"]);
        assert_eq!(t.members.len(), 1);
        feed(&mut t, &["team_member 22 9 0 53 B", "team_end"]);
        assert_eq!(t.members.len(), 2);
    }

    #[test]
    fn team_none_clears_party_and_hp() {
        let mut t = TeamState::default();
        feed(&mut t, &["team_begin 7 3", "team_member 11 20 1 53 A", "team_member 22 9 0 53 B", "team_end"]);
        feed(&mut t, &["team_hp 22 50 100 53"]);
        assert_eq!(t.hp.get(&22), Some(&(50, 100, 53)));
        feed(&mut t, &["team_none"]);
        assert_eq!((t.id, t.cap), (0, 0));
        assert!(t.members.is_empty() && t.hp.is_empty());
    }

    #[test]
    fn new_snapshot_drops_hp_of_people_who_left() {
        let mut t = TeamState::default();
        feed(&mut t, &["team_begin 7 3", "team_member 11 20 1 53 A", "team_member 22 9 0 53 B", "team_end"]);
        feed(&mut t, &["team_hp 22 50 100 53"]);
        feed(&mut t, &["team_begin 7 3", "team_member 11 20 1 53 A", "team_end"]);
        assert!(t.hp.is_empty());
    }

    #[test]
    fn invite_lead_and_replies() {
        let mut t = TeamState::default();
        feed(&mut t, &["team_invited 11 Tieu_Phong", "lead 6 1200 3400", "ok team_invite", "fail team_full"]);
        assert_eq!(t.invite, Some((11, "Tieu Phong".to_string())));
        assert_eq!((t.lead_level, t.lead_exp, t.lead_next), (6, 1200, 3400));
        assert!(!t.handle_line("stat 1 2 3"));
        assert!(!t.handle_line("fail blocked 1 2"));
        assert!(!t.handle_line("msg team_x"));
    }

    #[test]
    fn member_row_label() {
        let mut t = TeamState::default();
        feed(&mut t, &["team_begin 7 3", "team_member 11 20 1 53 Tieu_Phong", "team_end"]);
        assert_eq!(t.members[0].row_label(), "Tieu Phong (20)");
    }

    #[test]
    fn can_invite_with_no_party_or_as_leader_below_cap() {
        let mut t = TeamState::default();
        assert!(t.can_invite("A"));
        feed(&mut t, &["team_begin 7 1", "team_member 11 20 1 53 A", "team_end"]);
        assert!(t.can_invite("A"));
        feed(&mut t, &["team_begin 7 1", "team_member 11 20 1 53 A", "team_member 22 9 0 53 B", "team_end"]);
        assert!(!t.can_invite("A"), "full: 1 member for cap 1");
        assert!(!t.can_invite("B"), "a member cannot invite");
    }
}
