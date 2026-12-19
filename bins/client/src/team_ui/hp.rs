//! Member HP rows at the left side of the screen.

use crate::bitmap_font::BitmapText;
use super::*;

/// Most rows: 7 members besides the local player.
const HP_ROWS: usize = 7;
const HP_ROW_W: f32 = 150.0;
const HP_BAR_H: f32 = 6.0;
const GREY: Color = Color::srgb(0.55, 0.55, 0.55);

/// One member HP row at the left side.
#[derive(Clone, Debug, PartialEq)]
pub struct HpRow {
    pub label: String,
    pub ratio: f32,
    /// On another map or dead.
    pub grey: bool,
}

impl TeamState {
    /// Rows for the other members, leader first. A member without `team_hp` yet shows full.
    pub fn hp_rows(&self, my_name: &str, my_world: i32) -> Vec<HpRow> {
        let me = wire_name(my_name);
        self.members
            .iter()
            .filter(|m| m.name != me)
            .map(|m| {
                let (ratio, world, dead) = match self.hp.get(&m.id) {
                    Some(&(hp, max, world)) => ((hp as f32 / max.max(1) as f32).clamp(0.0, 1.0), world, hp <= 0),
                    None => (1.0, m.world, false),
                };
                HpRow { label: m.row_label(), ratio, grey: dead || world != my_world }
            })
            .collect()
    }
}

/// Same color steps as the head HP bar (`sync_player_hp_bar`).
pub fn hp_color(ratio: f32) -> Color {
    if ratio > 0.5 {
        Color::srgb(0.22, 0.84, 0.34)
    } else if ratio > 0.25 {
        Color::srgb(0.92, 0.68, 0.18)
    } else {
        Color::srgb(0.90, 0.20, 0.20)
    }
}

#[derive(Component, Clone, Copy)]
pub struct TeamHpRow(usize);

#[derive(Component, Clone, Copy)]
pub struct TeamHpName(usize);

#[derive(Component, Clone, Copy)]
pub struct TeamHpFill(usize);

/// Member HP rows below the top HUD. No pointer surface: clicks go to the world.
pub fn spawn_team_hp(commands: &mut Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(crate::ui_manager::LEFT_DOCK_LEFT),
                top: Val::Px(crate::ui_manager::LEFT_DOCK_TOP),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                ..default()
            },
            GlobalZIndex(UiLayer::HUD_BASE),
        ))
        .with_children(|col| {
            for i in 0..HP_ROWS {
                col.spawn((
                    Node {
                        width: Val::Px(HP_ROW_W),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(1.0),
                        display: Display::None,
                        ..default()
                    },
                    TeamHpRow(i),
                ))
                .with_children(|row| {
                    row.spawn((
                        BitmapText::label("", 13.0, TEXT_MAIN),
                        TeamHpName(i),
                    ));
                    row.spawn((
                        Node { width: Val::Px(HP_ROW_W), height: Val::Px(HP_BAR_H), border: UiRect::all(Val::Px(1.0)), ..default() },
                        BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.6)),
                        BorderColor::all(Color::srgba(0.0, 0.0, 0.0, 0.9)),
                    ))
                    .with_children(|bar| {
                        bar.spawn((
                            Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
                            BackgroundColor(hp_color(1.0)),
                            TeamHpFill(i),
                        ));
                    });
                });
            }
        });
}

pub fn sync_team_hp(
    f: Res<Form>,
    team: Res<TeamState>,
    mut row_q: Query<(&TeamHpRow, &mut Node), Without<TeamHpFill>>,
    mut name_q: Query<(&TeamHpName, &mut BitmapText)>,
    mut fill_q: Query<(&TeamHpFill, &mut Node, &mut BackgroundColor), Without<TeamHpRow>>,
) {
    let my_world = f.spawn.map(|s| s.0).unwrap_or(0);
    let rows = if f.in_game { team.hp_rows(&f.role, my_world) } else { Vec::new() };
    for (r, mut node) in &mut row_q {
        let want = if r.0 < rows.len() { Display::Flex } else { Display::None };
        if node.display != want {
            node.display = want;
        }
    }
    for (n, mut text) in &mut name_q {
        let Some(row) = rows.get(n.0) else { continue };
        if text.text != row.label {
            text.text = row.label.clone();
        }
        set_if_neq!(text.color, if row.grey { GREY } else { TEXT_MAIN });
    }
    for (fl, mut node, mut bg) in &mut fill_q {
        let Some(row) = rows.get(fl.0) else { continue };
        set_if_neq!(node.width, Val::Percent(row.ratio * 100.0));
        set_if_neq!(bg.0, if row.grey { GREY } else { hp_color(row.ratio) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team_ui::tests::feed;

    #[test]
    fn hp_rows_list_other_members_and_grey_out_other_map_or_dead() {
        let mut t = TeamState::default();
        feed(
            &mut t,
            &[
                "team_begin 7 3",
                "team_member 11 20 1 53 A",
                "team_member 22 9 0 53 B",
                "team_member 33 30 0 53 C",
                "team_member 44 12 0 11 D",
                "team_end",
                "team_hp 22 30 100 53",
                "team_hp 33 0 200 53",
            ],
        );
        let rows = t.hp_rows("B", 53);
        let names: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(names, ["A (20)", "C (30)", "D (12)"], "own row left out, leader first");
        assert_eq!((rows[0].ratio, rows[0].grey), (1.0, false), "no team_hp yet: full, not grey");
        assert_eq!((rows[1].ratio, rows[1].grey), (0.0, true), "dead");
        assert!(rows[2].grey, "other map");
        let rows = t.hp_rows("A", 53);
        assert_eq!((rows[0].label.as_str(), rows[0].ratio, rows[0].grey), ("B (9)", 0.3, false));
        assert!(TeamState::default().hp_rows("A", 53).is_empty());
    }

    #[test]
    fn hp_color_steps_match_the_head_bar() {
        assert_eq!(hp_color(0.6), Color::srgb(0.22, 0.84, 0.34));
        assert_eq!(hp_color(0.5), Color::srgb(0.92, 0.68, 0.18));
        assert_eq!(hp_color(0.25), Color::srgb(0.90, 0.20, 0.20));
    }
}
