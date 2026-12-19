//! Party panel on `P` (`UiTeamManage.ini`) with the VLOFFLINE art.

use crate::bitmap_font::BitmapText;
use super::*;

impl TeamState {
    /// `Leave` and `Dismiss` share one place: `Dismiss` for the leader, `Leave` otherwise.
    pub fn panel_btn_visible(&self, my_name: &str, b: PanelBtn) -> bool {
        match b {
            PanelBtn::Leave => !self.is_leader(my_name),
            PanelBtn::Dismiss => self.is_leader(my_name),
            _ => true,
        }
    }

    /// `CloseTeam` has no action in V1 and stays disabled.
    pub fn panel_btn_enabled(&self, my_name: &str, b: PanelBtn) -> bool {
        let me = wire_name(my_name);
        let other_selected = self
            .selected
            .is_some_and(|id| self.members.iter().any(|m| m.id == id && m.name != me));
        match b {
            PanelBtn::Kick | PanelBtn::Appoint => self.is_leader(my_name) && other_selected,
            PanelBtn::Leave => self.id != 0 && !self.is_leader(my_name),
            PanelBtn::Dismiss => self.is_leader(my_name),
            PanelBtn::Cancel | PanelBtn::Refresh => true,
            PanelBtn::Invite => self.can_invite(my_name) && self.near_selected.is_some(),
            PanelBtn::CloseTeam => false,
        }
    }

    /// Sprite frame of a button. `CloseTeam` has no action; it shows the party state:
    /// checked (`Down`) in a party, else the dimmed empty box (`DisableFrame`).
    pub fn panel_btn_frame(&self, my_name: &str, b: PanelBtn, hot: bool, pressed: bool) -> usize {
        let s = b.spec();
        if b == PanelBtn::CloseTeam {
            return if self.id != 0 { s.down } else { s.disable.unwrap_or(s.up) };
        }
        match (self.panel_btn_enabled(my_name, b), s.disable) {
            (false, Some(d)) => d,
            (false, None) => s.up,
            (true, _) if hot && pressed => s.down,
            (true, _) if hot => s.over.unwrap_or(s.up),
            _ => s.up,
        }
    }

    /// Server lines a panel button sends. `Invite` loads the nearby list again after the invite.
    pub fn panel_btn_commands(&self, b: PanelBtn) -> Vec<String> {
        let one = |c: Option<String>| c.into_iter().collect();
        match b {
            PanelBtn::Kick => one(self.selected.map(|id| format!("team_kick {id}"))),
            PanelBtn::Appoint => one(self.selected.map(|id| format!("team_captain {id}"))),
            PanelBtn::Leave => one(Some("team_leave".into())),
            PanelBtn::Dismiss => one(Some("team_dismiss".into())),
            PanelBtn::Refresh => one(Some(NEARBY_CMD.into())),
            PanelBtn::Invite => match self.near_selected {
                Some(id) => vec![format!("team_invite {id}"), NEARBY_CMD.into()],
                None => Vec::new(),
            },
            PanelBtn::CloseTeam | PanelBtn::Cancel => Vec::new(),
        }
    }
}

/// `[Main]` of `UiTeamManage.ini`, copied from the VLOFFLINE client with the original names.
const PANEL_IMG: &str = r"\Spr\Ui3\组队\组队2.spr";
const PANEL_W: f32 = 340.0;
/// The art height. `[Main]` says 257, but the art is 229 and has the buttons drawn in.
const PANEL_H: f32 = 229.0;
/// Asks the server for the `NearbyList` lines.
const NEARBY_CMD: &str = "team_nearby";
/// Original pixels (800x600 UI) scaled like the Esc menu.
const SCALE: f32 = 1.24;
/// Above other windows, below the menu and the invite prompt.
const PANEL_LAYER: i32 = UiLayer::POPUP - 1;
/// `[MemberList]`: 8 lines fit 140 px (leader + 7 members).
const LIST_LEFT: f32 = 5.0;
const LIST_TOP: f32 = 54.0;
const LIST_W: f32 = 125.0;
const LIST_ROWS: usize = 8;
const ROW_H: f32 = 140.0 / LIST_ROWS as f32;
/// `[NearbyList]`: same rows as `MemberList`.
const NEAR_LEFT: f32 = 210.0;
const NEAR_W: f32 = 110.0;
/// `[LeaderAbility]` (left, top, width, height): Left=80 Width=50 Height=13 of the ini. The ini
/// Top=207 is 28 px below the art (as the bottom buttons), so the text sits in the box at 179.
const CAP_RECT: (f32, f32, f32, f32) = (80.0, 179.0, 50.0, 13.0);
const LIST_COLOR: Color = Color::srgb_u8(218, 255, 165);
const LIST_SEL_COLOR: Color = Color::srgb_u8(255, 253, 122);
const LIST_SEL_BG: Color = Color::srgb_u8(150, 142, 105);

/// Buttons of `UiTeamManage.ini`.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum PanelBtn {
    Invite,
    Kick,
    Appoint,
    Refresh,
    Leave,
    Dismiss,
    CloseTeam,
    Cancel,
}

/// One ini button section: place and frames.
struct BtnSpec {
    path: &'static str,
    left: f32,
    top: f32,
    w: f32,
    h: f32,
    up: usize,
    down: usize,
    over: Option<usize>,
    disable: Option<usize>,
}

impl PanelBtn {
    const ALL: [PanelBtn; 8] = [
        PanelBtn::Invite,
        PanelBtn::Kick,
        PanelBtn::Appoint,
        PanelBtn::Refresh,
        PanelBtn::Leave,
        PanelBtn::Dismiss,
        PanelBtn::CloseTeam,
        PanelBtn::Cancel,
    ];

    fn spec(self) -> BtnSpec {
        let b = |path, left, top| BtnSpec {
            path,
            left,
            top,
            w: 60.0,
            h: 16.0,
            up: 0,
            down: 1,
            over: Some(3),
            disable: Some(2),
        };
        match self {
            PanelBtn::Invite => b(r"\Spr\Ui3\组队\邀请加入.spr", 140.0, 58.0),
            PanelBtn::Kick => b(r"\Spr\Ui3\组队\踢出队伍.spr", 140.0, 78.0),
            // The sprite has one frame only: the disabled state is drawn dimmed.
            PanelBtn::Appoint => BtnSpec { up: 0, down: 0, over: None, disable: None, ..b(r"\Spr\Ui3\组队\队长移交.spr", 140.0, 98.0) },
            PanelBtn::Refresh => b(r"\Spr\Ui3\组队\刷新列表.spr", 140.0, 118.0),
            PanelBtn::Leave => b(r"\Spr\Ui3\组队\离开队伍.spr", 140.0, 138.0),
            PanelBtn::Dismiss => b(r"\Spr\Ui3\组队\解散队伍.spr", 140.0, 138.0),
            // Check box: Up=0, Down=2, DisableFrame=1.
            PanelBtn::CloseTeam => BtnSpec {
                path: r"\Spr\Ui3\组队\组队开关.spr",
                left: 4.0,
                top: 207.0,
                w: 173.0,
                h: 18.0,
                up: 0,
                down: 2,
                over: None,
                disable: Some(1),
            },
            PanelBtn::Cancel => BtnSpec {
                path: r"\spr\Ui3\组队\关闭.spr",
                left: 177.0,
                top: 207.0,
                w: 159.0,
                h: 18.0,
                up: 0,
                down: 1,
                over: Some(2),
                disable: None,
            },
        }
    }
}

#[derive(Component)]
pub struct TeamPanelRoot;

/// `MemberList` line `i`.
#[derive(Component, Clone, Copy)]
pub struct TeamPanelRow(usize);

/// `NearbyList` line `i`.
#[derive(Component, Clone, Copy)]
pub struct TeamPanelNearRow(usize);

/// `LeaderAbility` text.
#[derive(Component)]
pub struct TeamPanelCap;

#[derive(Component)]
pub struct TeamBtnFrames(Vec<Handle<Image>>);

fn px(v: f32) -> Val {
    Val::Px(v * SCALE)
}

/// Party panel (`UiTeamManage.ini`), centered like `[Main]` (Left=230, Top=170 of 800x600).
pub fn spawn_team_panel(
    commands: &mut Commands,
    files: &crate::files::Files,
    images: &mut Assets<Image>,
) {
    let bg = crate::ui::load_spr_frames(files, images, PANEL_IMG).into_iter().next();
    let buttons: Vec<(PanelBtn, Vec<Handle<Image>>)> = PanelBtn::ALL
        .into_iter()
        .map(|b| (b, crate::ui::load_spr_frames(files, images, b.spec().path)))
        .collect();

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(50.0),
                top: Val::Percent(50.0),
                margin: UiRect { left: px(-PANEL_W / 2.0), top: px(-PANEL_H / 2.0), ..default() },
                width: px(PANEL_W),
                height: px(PANEL_H),
                display: Display::None,
                ..default()
            },
            GlobalZIndex(PANEL_LAYER),
            UiSurface::new(UiSurfaceKind::TeamPanel, PANEL_LAYER),
            TeamPanelRoot,
        ))
        .with_children(|panel| {
            if let Some(bg) = bg {
                panel.spawn((
                    Node { position_type: PositionType::Absolute, width: px(PANEL_W), height: px(PANEL_H), ..default() },
                    ImageNode::new(bg),
                ));
            }
            panel
                .spawn(Node {
                    position_type: PositionType::Absolute,
                    left: px(LIST_LEFT),
                    top: px(LIST_TOP),
                    width: px(LIST_W),
                    flex_direction: FlexDirection::Column,
                    ..default()
                })
                .with_children(|list| {
                    for i in 0..LIST_ROWS {
                        list.spawn((
                            Node { width: px(LIST_W), height: px(ROW_H), padding: UiRect::left(px(2.0)), ..default() },
                            BitmapText::label("", 13.0 * SCALE, LIST_COLOR),
                            BackgroundColor(Color::NONE),
                            TeamPanelRow(i),
                        ));
                    }
                });
            panel
                .spawn(Node {
                    position_type: PositionType::Absolute,
                    left: px(NEAR_LEFT),
                    top: px(LIST_TOP),
                    width: px(NEAR_W),
                    flex_direction: FlexDirection::Column,
                    ..default()
                })
                .with_children(|list| {
                    for i in 0..LIST_ROWS {
                        list.spawn((
                            Node { width: px(NEAR_W), height: px(ROW_H), padding: UiRect::left(px(2.0)), ..default() },
                            BitmapText::label("", 13.0 * SCALE, LIST_COLOR),
                            BackgroundColor(Color::NONE),
                            TeamPanelNearRow(i),
                        ));
                    }
                });
            // `[LeaderAbility]`, centered in its box.
            let (cap_l, cap_t, cap_w, cap_h) = CAP_RECT;
            panel.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: px(cap_l),
                    top: px(cap_t),
                    width: px(cap_w),
                    height: px(cap_h),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BitmapText::label("", 14.0 * SCALE, LIST_COLOR),
                TeamPanelCap,
            ));
            for (btn, frames) in buttons {
                let s = btn.spec();
                let Some(up) = frames.get(s.up).cloned() else { continue };
                panel.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(s.left),
                        top: px(s.top),
                        width: px(s.w),
                        height: px(s.h),
                        ..default()
                    },
                    ImageNode::new(up),
                    TeamBtnFrames(frames),
                    btn,
                ));
            }
        });
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct PanelKeys<'w> {
    keys: Res<'w, ButtonInput<KeyCode>>,
    chat: Res<'w, crate::chat_ui::ChatState>,
    minimap: Res<'w, crate::minimap::MinimapState>,
    p0: Res<'w, crate::p0_ui::P0State>,
    dialog: Res<'w, crate::dialog_ui::DialogState>,
}

impl PanelKeys<'_> {
    /// `P` toggles the panel when no text input or modal takes the keyboard.
    fn toggle_pressed(&self) -> bool {
        !self.chat.typing
            && !self.minimap.blocks_keyboard()
            && !self.p0.blocks_keyboard()
            && !self.dialog.open
            && !self.dialog.dead
            && self.keys.just_pressed(KeyCode::KeyP)
    }
}

/// `P` key, the tool bar button and clicks on the party panel.
pub fn update_team_panel(
    f: Res<Form>,
    keys: PanelKeys,
    mouse: Res<ButtonInput<MouseButton>>,
    net: Res<Net>,
    audio: Res<Audio>,
    mut team: ResMut<TeamState>,
    mut pointer: ResMut<UiPointerState>,
    mut actions: ResMut<crate::hud_ui::HudActions>,
    btn_q: Query<(&PanelBtn, &ComputedNode, &UiGlobalTransform)>,
    row_q: Query<(&TeamPanelRow, &ComputedNode, &UiGlobalTransform)>,
    near_q: Query<(&TeamPanelNearRow, &ComputedNode, &UiGlobalTransform)>,
) {
    if !f.in_game {
        team.panel_open = false;
        return;
    }
    if std::mem::take(&mut actions.toggle_team) || keys.toggle_pressed() {
        team.panel_open = !team.panel_open;
        audio.play_ui(UiSound::WndOpenClose);
        if team.panel_open {
            let _ = net.tx.send(NEARBY_CMD.into());
        }
    }
    if !team.panel_open || !pointer.allows(UiSurfaceKind::TeamPanel) {
        team.panel_hovered = None;
        team.row_hovered = None;
        team.near_hovered = None;
        return;
    }

    let me = f.role.clone();
    let hovered = btn_q.iter().find_map(|(b, cn, tf)| {
        (team.panel_btn_visible(&me, *b) && under_cursor(&pointer, cn, tf)).then_some(*b)
    });
    if hovered.is_some_and(|b| team.panel_btn_enabled(&me, b)) && hovered != team.panel_hovered {
        audio.play_ui(UiSound::OverOutgameBtn);
    }
    team.panel_hovered = hovered;
    team.row_hovered = row_q
        .iter()
        .find_map(|(r, cn, tf)| (r.0 < team.members.len() && under_cursor(&pointer, cn, tf)).then_some(r.0));
    team.near_hovered = near_q
        .iter()
        .find_map(|(r, cn, tf)| (r.0 < team.nearby.len() && under_cursor(&pointer, cn, tf)).then_some(r.0));

    if !(mouse.just_released(MouseButton::Left) && pointer.allows_left(UiSurfaceKind::TeamPanel)) {
        return;
    }
    pointer.consume_left();
    if let Some(row) = team.row_hovered {
        team.selected = team.members.get(row).map(|m| m.id);
        return;
    }
    if let Some(row) = team.near_hovered {
        team.near_selected = team.nearby.get(row).map(|m| m.id);
        return;
    }
    let Some(btn) = hovered.filter(|b| team.panel_btn_enabled(&me, *b)) else { return };
    audio.play_ui(UiSound::WndOpenClose);
    if btn == PanelBtn::Cancel {
        team.panel_open = false;
    } else {
        for cmd in team.panel_btn_commands(btn) {
            let _ = net.tx.send(cmd);
        }
    }
}

pub fn sync_team_panel(
    f: Res<Form>,
    team: Res<TeamState>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut root_q: Query<&mut Node, (With<TeamPanelRoot>, Without<PanelBtn>)>,
    mut btn_q: Query<(&PanelBtn, &TeamBtnFrames, &mut ImageNode, &mut Node), Without<TeamPanelRoot>>,
    mut row_q: Query<
        (&TeamPanelRow, &mut BitmapText, &mut BackgroundColor),
        (Without<TeamPanelCap>, Without<TeamPanelNearRow>),
    >,
    mut near_q: Query<
        (&TeamPanelNearRow, &mut BitmapText, &mut BackgroundColor),
        (Without<TeamPanelCap>, Without<TeamPanelRow>),
    >,
    mut cap_q: Query<&mut BitmapText, (With<TeamPanelCap>, Without<TeamPanelRow>, Without<TeamPanelNearRow>)>,
) {
    for mut n in &mut root_q {
        let want = if team.panel_open { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
    if !team.panel_open {
        return;
    }
    let me = f.role.as_str();
    let pressed = mouse.pressed(MouseButton::Left);
    for (btn, frames, mut img, mut node) in &mut btn_q {
        let visible = team.panel_btn_visible(me, *btn);
        set_if_neq!(node.display, if visible { Display::Flex } else { Display::None });
        let s = btn.spec();
        let enabled = team.panel_btn_enabled(me, *btn);
        let idx = team.panel_btn_frame(me, *btn, team.panel_hovered == Some(*btn), pressed);
        if let Some(h) = frames.0.get(idx) {
            if img.image != *h {
                img.image = h.clone();
            }
        }
        // Sprites without a disabled frame are dimmed instead.
        set_if_neq!(img.color, if !enabled && s.disable.is_none() { Color::srgba(1.0, 1.0, 1.0, 0.45) } else { Color::WHITE });
    }
    for (row, mut text, mut bg) in &mut row_q {
        let member = team.members.get(row.0);
        let label = member.map(TeamMember::row_label).unwrap_or_default();
        if text.text != label {
            text.text = label;
        }
        let selected = member.is_some_and(|m| team.selected == Some(m.id));
        set_if_neq!(text.color, if selected { LIST_SEL_COLOR } else { LIST_COLOR });
        set_if_neq!(bg.0, if selected { LIST_SEL_BG } else { Color::NONE });
    }
    for (row, mut text, mut bg) in &mut near_q {
        let person = team.nearby.get(row.0);
        let label = person.map(TeamMember::row_label).unwrap_or_default();
        if text.text != label {
            text.text = label;
        }
        let selected = person.is_some_and(|m| team.near_selected == Some(m.id));
        set_if_neq!(text.color, if selected { LIST_SEL_COLOR } else { LIST_COLOR });
        set_if_neq!(bg.0, if selected { LIST_SEL_BG } else { Color::NONE });
    }
    let cap = if team.id != 0 { team.cap.to_string() } else { String::new() };
    for mut t in &mut cap_q {
        if t.text != cap {
            t.text = cap.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team_ui::tests::feed;

    fn party(t: &mut TeamState) {
        feed(t, &["team_begin 7 3", "team_member 11 20 1 53 A", "team_member 22 9 0 53 B", "team_end"]);
    }

    #[test]
    fn panel_buttons_without_party() {
        let t = TeamState::default();
        for b in PanelBtn::ALL {
            assert_eq!(t.panel_btn_enabled("A", b), matches!(b, PanelBtn::Cancel | PanelBtn::Refresh), "{b:?}");
        }
        assert!(t.panel_btn_visible("A", PanelBtn::Leave));
        assert!(!t.panel_btn_visible("A", PanelBtn::Dismiss));
    }

    #[test]
    fn panel_buttons_for_member_and_leader() {
        let mut t = TeamState::default();
        party(&mut t);
        // Member B: Leave only.
        assert!(t.panel_btn_visible("B", PanelBtn::Leave) && !t.panel_btn_visible("B", PanelBtn::Dismiss));
        assert!(t.panel_btn_enabled("B", PanelBtn::Leave));
        t.selected = Some(11);
        assert!(!t.panel_btn_enabled("B", PanelBtn::Kick) && !t.panel_btn_enabled("B", PanelBtn::Appoint));
        // Leader A: Dismiss in the same place; Kick/Appoint need another selected member.
        assert!(t.panel_btn_visible("A", PanelBtn::Dismiss) && !t.panel_btn_visible("A", PanelBtn::Leave));
        assert!(t.panel_btn_enabled("A", PanelBtn::Dismiss));
        assert!(!t.panel_btn_enabled("A", PanelBtn::Kick), "self selected");
        t.selected = Some(22);
        assert!(t.panel_btn_enabled("A", PanelBtn::Kick) && t.panel_btn_enabled("A", PanelBtn::Appoint));
        assert!(!t.panel_btn_enabled("A", PanelBtn::CloseTeam), "CloseTeam has no action in V1");
    }

    #[test]
    fn panel_commands() {
        let mut t = TeamState::default();
        party(&mut t);
        t.selected = Some(22);
        assert_eq!(t.panel_btn_commands(PanelBtn::Kick), ["team_kick 22"]);
        assert_eq!(t.panel_btn_commands(PanelBtn::Appoint), ["team_captain 22"]);
        assert_eq!(t.panel_btn_commands(PanelBtn::Leave), ["team_leave"]);
        assert_eq!(t.panel_btn_commands(PanelBtn::Dismiss), ["team_dismiss"]);
        assert_eq!(t.panel_btn_commands(PanelBtn::Refresh), ["team_nearby"]);
        assert!(t.panel_btn_commands(PanelBtn::Invite).is_empty(), "no nearby line selected");
        t.near_selected = Some(33);
        assert_eq!(t.panel_btn_commands(PanelBtn::Invite), ["team_invite 33", "team_nearby"]);
        assert!(t.panel_btn_commands(PanelBtn::Cancel).is_empty());
    }

    #[test]
    fn nearby_list_replaces_on_each_reply_and_keeps_a_selection_still_there() {
        let mut t = TeamState::default();
        feed(&mut t, &["team_near_begin", "team_near 33 12 Ho_Bat", "team_near 44 9 Bot_X", "team_near_end"]);
        assert_eq!(t.nearby.iter().map(|m| m.row_label()).collect::<Vec<_>>(), ["Ho Bat (12)", "Bot X (9)"]);
        t.near_selected = Some(44);
        feed(&mut t, &["team_near_begin", "team_near 44 10 Bot_X", "team_near_end"]);
        assert_eq!(t.nearby.len(), 1);
        assert_eq!(t.near_selected, Some(44));
        feed(&mut t, &["team_near_begin", "team_near_end"]);
        assert!(t.nearby.is_empty());
        assert_eq!(t.near_selected, None, "the selected person is gone");
    }

    #[test]
    fn invite_and_refresh_buttons() {
        let mut t = TeamState::default();
        assert!(t.panel_btn_enabled("A", PanelBtn::Refresh));
        assert!(!t.panel_btn_enabled("A", PanelBtn::Invite), "nothing selected");
        t.near_selected = Some(33);
        assert!(t.panel_btn_enabled("A", PanelBtn::Invite), "no party: anyone can invite");
        party(&mut t);
        assert!(t.panel_btn_enabled("A", PanelBtn::Invite), "leader below cap");
        assert!(!t.panel_btn_enabled("B", PanelBtn::Invite), "a member cannot invite");
        assert!(!t.panel_btn_enabled("A", PanelBtn::CloseTeam));
    }

    #[test]
    fn selection_is_dropped_when_the_member_leaves() {
        let mut t = TeamState::default();
        party(&mut t);
        t.selected = Some(22);
        feed(&mut t, &["team_begin 7 3", "team_member 11 20 1 53 A", "team_end"]);
        assert_eq!(t.selected, None);
        t.selected = Some(11);
        feed(&mut t, &["team_none"]);
        assert_eq!(t.selected, None);
    }

    #[test]
    fn party_panel_art_loads_from_data_client() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = crate::files::Files::scan(&root);
        let bg = files.spr(PANEL_IMG).expect("panel image");
        assert_eq!((bg.width, bg.height), (340, 229));
        // Every frame index the panel uses exists in its sprite.
        for b in PanelBtn::ALL {
            let s = b.spec();
            let n = files.spr(s.path).map(|spr| spr.frames.len()).unwrap_or(0);
            let max = [Some(s.up), Some(s.down), s.over, s.disable].into_iter().flatten().max().unwrap_or(0);
            assert!(max < n, "{b:?}: frame {max} of {n}");
        }
    }

    #[test]
    fn close_team_box_is_checked_in_a_party() {
        let mut t = TeamState::default();
        assert_eq!(t.panel_btn_frame("A", PanelBtn::CloseTeam, false, false), 1, "no party: dimmed empty box");
        party(&mut t);
        assert_eq!(t.panel_btn_frame("A", PanelBtn::CloseTeam, false, false), 2, "leader: checked");
        assert_eq!(t.panel_btn_frame("B", PanelBtn::CloseTeam, true, true), 2, "member: checked, no hover change");
        // Other buttons keep the ini frames.
        assert_eq!(t.panel_btn_frame("A", PanelBtn::Dismiss, false, false), 0);
        assert_eq!(t.panel_btn_frame("A", PanelBtn::Dismiss, true, false), 3);
        assert_eq!(t.panel_btn_frame("A", PanelBtn::Dismiss, true, true), 1);
        assert_eq!(t.panel_btn_frame("A", PanelBtn::Kick, true, true), 2, "disabled: DisableFrame");
    }

    /// `LeaderAbility` sits in its box in the art (x 68-129, y 179-191), under no button.
    #[test]
    fn leader_ability_sits_in_its_box() {
        let (l, t, w, h) = CAP_RECT;
        for b in PanelBtn::ALL {
            let s = b.spec();
            let apart = s.left >= l + w || s.left + s.w <= l || s.top >= t + h || s.top + s.h <= t;
            assert!(apart, "{b:?} covers LeaderAbility");
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = crate::files::Files::scan(&root);
        let bg = files.spr(PANEL_IMG).expect("panel image");
        let bg = bg.frame(0).unwrap();
        let px = |x: f32, y: f32| {
            let o = ((y as usize) * bg.width as usize + x as usize) * 4;
            [bg.rgba[o], bg.rgba[o + 1], bg.rgba[o + 2]]
        };
        let inside = px(l + w / 2.0, t + h / 2.0);
        for (x, y) in [(l, t), (l + w - 1.0, t), (l, t + h - 1.0), (l + w - 1.0, t + h - 1.0)] {
            assert_eq!(px(x, y), inside, "({x},{y}) is outside the box");
        }
    }

    /// The background has the buttons drawn in. Each button must cover its drawn copy exactly,
    /// or the panel shows the label twice.
    #[test]
    fn panel_buttons_sit_on_their_place_in_the_art() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = crate::files::Files::scan(&root);
        let bg = files.spr(PANEL_IMG).expect("panel image");
        let bg = bg.frame(0).unwrap();
        for b in PanelBtn::ALL {
            let s = b.spec();
            assert!(s.left + s.w <= bg.width as f32 && s.top + s.h <= bg.height as f32, "{b:?} is outside the panel");
            // `Dismiss` shares the place of `Leave`, and the art shows `Leave`.
            if b == PanelBtn::Dismiss {
                continue;
            }
            let spr = files.spr(s.path).unwrap();
            let f = spr.frame(s.up).unwrap();
            let (mut diff, mut n) = (0u64, 0u64);
            for y in 0..f.height as usize {
                for x in 0..f.width as usize {
                    let o = (y * f.width as usize + x) * 4;
                    if f.rgba[o + 3] == 0 {
                        continue;
                    }
                    let q = ((s.top as usize + y) * bg.width as usize + s.left as usize + x) * 4;
                    diff += (0..3).map(|c| (f.rgba[o + c] as i64 - bg.rgba[q + c] as i64).unsigned_abs()).sum::<u64>();
                    n += 1;
                }
            }
            let mean = diff / n.max(1);
            assert!(mean < 25, "{b:?}: mean colour difference {mean} to the art under it");
        }
    }
}
