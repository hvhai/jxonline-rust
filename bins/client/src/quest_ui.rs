//! Quest Guide & Task Journal window (`F12`), matching JX Online `KUiTaskNote`.

use bevy::prelude::*;

use crate::bitmap_font::BitmapText;
use crate::audio::{Audio, UiSound};
use crate::dialog_ui::DialogState;
use crate::hud_ui::{
    HudActions, UiBlocker, BG_CARD, BG_CLOSE, BG_HEADER, BG_PANEL, BORDER_DIM,
    BORDER_GOLD, BORDER_GOLD_HI, TEXT_GOLD, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui_manager::{UiLayer, UiPointerState, UiSurface, UiSurfaceKind};
use crate::{Form};

const BG_CLOSE_HI: Color = Color::srgb_u8(154, 48, 38);
const TEXT_JADE: Color = Color::srgb_u8(140, 228, 168);
const TEXT_AMBER: Color = Color::srgb_u8(255, 206, 92);
const TEXT_CYAN: Color = Color::srgb_u8(126, 214, 245);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientQuestEntry {
    pub status: String,
    pub title: String,
    pub location: String,
    pub desc: String,
}

#[derive(Resource, Default)]
pub struct QuestJournalState {
    pub open: bool,
    pub entries: Vec<ClientQuestEntry>,
    pub notes: Vec<String>,
    pub incoming_entries: Vec<ClientQuestEntry>,
    pub incoming_notes: Vec<String>,
    pub dirty: bool,
}

impl QuestJournalState {
    pub fn push_incoming_quest(&mut self, rest: &str) {
        let mut parts = rest.splitn(4, '|');
        let status = parts.next().unwrap_or("ready").trim().to_string();
        let title = parts.next().unwrap_or("").trim().to_string();
        let location = parts.next().unwrap_or("").trim().to_string();
        let desc = parts.next().unwrap_or("").trim().to_string();
        if !title.is_empty() {
            self.incoming_entries.push(ClientQuestEntry {
                status,
                title,
                location,
                desc,
            });
        }
    }

    pub fn push_incoming_note(&mut self, rest: &str) {
        let s = rest.trim();
        if !s.is_empty() {
            self.incoming_notes.push(s.to_string());
        }
    }

    pub fn commit_incoming(&mut self) {
        let next_entries = std::mem::take(&mut self.incoming_entries);
        let next_notes = std::mem::take(&mut self.incoming_notes);
        if self.entries != next_entries || self.notes != next_notes {
            self.entries = next_entries;
            self.notes = next_notes;
            self.dirty = true;
        }
    }
}

#[derive(Component)]
pub struct QuestPanel;

#[derive(Component)]
pub struct QuestBody;

#[derive(Component)]
pub struct QuestCloseBtn {
    was_hot: bool,
}

pub fn spawn_quest_panel(commands: &mut Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(24.0),
                top: Val::Px(68.0),
                width: Val::Px(540.0),
                max_height: Val::Px(500.0),
                display: Display::None,
                flex_direction: FlexDirection::Column,
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(BG_PANEL),
            BorderColor::all(BORDER_GOLD),
            GlobalZIndex(UiLayer::DOCK_LEFT),
            UiBlocker,
            UiSurface::new(UiSurfaceKind::QuestPanel, UiLayer::DOCK_LEFT),
            QuestPanel,
        ))
        .with_children(|root| {
            // Header
            root.spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(32.0),
                    padding: UiRect::axes(Val::Px(12.0), Val::Px(4.0)),
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    border: UiRect::bottom(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(BG_HEADER),
                BorderColor::all(BORDER_DIM),
            ))
            .with_children(|hdr| {
                hdr.spawn((
                    BitmapText::label("Nhiệm Vụ & Nhật Ký  [F12]", 14.0, TEXT_GOLD),
                ));
                hdr.spawn((
                    Node {
                        width: Val::Px(24.0),
                        height: Val::Px(22.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(BG_CLOSE),
                    BorderColor::all(BORDER_GOLD),
                    QuestCloseBtn { was_hot: false },
                ))
                .with_children(|b| {
                    b.spawn((
                        BitmapText::label("X", 12.0, TEXT_MAIN),
                    ));
                });
            });

            // Dynamic body rebuilt when quest state or notes change
            root.spawn((
                Node {
                    width: Val::Percent(100.0),
                    padding: UiRect::all(Val::Px(10.0)),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    overflow: Overflow::clip_y(),
                    ..default()
                },
                QuestBody,
            ));
        });
}

pub fn update_quest_input(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    f: Res<Form>,
    dialog: Res<DialogState>,
    minimap: Res<crate::minimap::MinimapState>,
    chat: Res<crate::chat_ui::ChatState>,
    mut actions: ResMut<HudActions>,
    mut state: ResMut<QuestJournalState>,
    mut ui_pointer: ResMut<UiPointerState>,
    audio: Res<Audio>,
    mut close_q: Query<(&mut QuestCloseBtn, &ComputedNode, &UiGlobalTransform, &mut BackgroundColor, &mut BorderColor)>,
) {
    if !f.in_game {
        return;
    }
    if dialog.open || dialog.dead {
        return;
    }

    let allow_keys = !chat.typing && !minimap.blocks_keyboard() && ui_pointer.active_modal.is_none();
    if (allow_keys && keys.just_pressed(KeyCode::F12)) || std::mem::take(&mut actions.toggle_quests) {
        state.open = !state.open;
        if state.open {
            state.dirty = true;
        }
        audio.play_ui(UiSound::WndOpenClose);
    }

    let phys_cursor = if ui_pointer.allows(UiSurfaceKind::QuestPanel) {
        ui_pointer.cursor_phys
    } else {
        None
    };
    let released = mouse.just_released(MouseButton::Left) && ui_pointer.allows_left(UiSurfaceKind::QuestPanel);
    for (mut btn, cn, tf, mut bg, mut border) in &mut close_q {
        let hot = state.open
            && cn.size.x > 0.0
            && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt));
        if hot && !btn.was_hot {
            audio.play_ui(UiSound::OverOutgameBtn);
        }
        btn.was_hot = hot;
        bg.0 = if hot { BG_CLOSE_HI } else { BG_CLOSE };
        *border = BorderColor::all(if hot { BORDER_GOLD_HI } else { BORDER_GOLD });
        if hot && released {
            state.open = false;
            ui_pointer.consume_left();
            audio.play_ui(UiSound::WndOpenClose);
        }
    }
}

fn status_badge(status: &str) -> (&'static str, Color) {
    match status {
        "active" => ("[Đang làm]", TEXT_AMBER),
        "ready" => ("[Có thể nhận]", TEXT_JADE),
        "done" => ("[Hoàn thành]", TEXT_CYAN),
        _ => ("[Chưa đủ cấp]", TEXT_MUTED),
    }
}

pub fn sync_quest_ui(
    mut commands: Commands,
    f: Res<Form>,
    mut state: ResMut<QuestJournalState>,
    mut panel_q: Query<&mut Node, With<QuestPanel>>,
    body_q: Query<(Entity, Option<&Children>), With<QuestBody>>,
) {
    if !f.in_game {
        return;
    }
    let want_disp = if state.open {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut panel_q {
        if node.display != want_disp {
            node.display = want_disp;
        }
    }
    if !state.open || !state.dirty {
        return;
    }
    state.dirty = false;

    let Ok((body_entity, children)) = body_q.single() else {
        return;
    };
    if let Some(ch) = children {
        for child in ch.iter() {
            commands.entity(child).despawn();
        }
    }

    commands.entity(body_entity).with_children(|body| {
        body.spawn((
            BitmapText::label("HƯỚNG DẪN NHIỆM VỤ HIỆN TẠI", 12.0, TEXT_GOLD),
        ));

        let active_entries: Vec<&ClientQuestEntry> = state
            .entries
            .iter()
            .filter(|q| q.status != "done")
            .collect();

        if active_entries.is_empty() {
            body.spawn((
                BitmapText::label("Hiện không có nhiệm vụ nào chưa hoàn thành.", 12.5, TEXT_MUTED),
            ));
        } else {
            for q in active_entries {
                let (badge, badge_color) = status_badge(&q.status);
                body.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::all(Val::Px(8.0)),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(3.0),
                        border: UiRect::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(BG_CARD),
                    BorderColor::all(BORDER_DIM),
                ))
                .with_children(|card| {
                    card.spawn((
                        BitmapText::label(format!("{badge} {}", q.title), 13.0, badge_color).wrapped(480.0),
                    ));
                    if !q.location.is_empty() {
                        card.spawn((
                            BitmapText::label(format!("Vị trí: {}", q.location), 12.0, TEXT_GOLD).wrapped(480.0),
                        ));
                    }
                    if !q.desc.is_empty() {
                        card.spawn((
                            BitmapText::label(q.desc.clone(), 12.0, TEXT_MAIN).wrapped(480.0),
                        ));
                    }
                });
            }
        }

        if !state.notes.is_empty() {
            // Divider
            body.spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(1.0),
                    margin: UiRect::vertical(Val::Px(2.0)),
                    ..default()
                },
                BackgroundColor(BORDER_DIM),
            ));

            body.spawn((
                BitmapText::label("NHẬT KÝ NHIỆM VỤ ĐANG LÀM", 12.0, TEXT_GOLD),
            ));

            for note in state.notes.iter().take(10) {
                body.spawn((
                    BitmapText::label(format!("• {note}"), 12.0, TEXT_MAIN).wrapped(480.0),
                ));
            }
        }
    });
}
