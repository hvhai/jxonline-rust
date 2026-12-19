//! Authentic Minh Phụng / Võ Lâm Truyền Kỳ gameplay & UI systems:
//! 1. `UiWorldMap` — World map modal (`G` or minimap world-map icon) with click-to-warp across loaded maps.
//! 2. `UiShop` — NPC Shop modal (`Sale()` in Lua or `B`) to buy potions & equipment with silver.
//! 3. Horse Riding visual aura & `H` / toolbar toggle (`horse` command).
//! 4. `KMissle` flying skill projectiles & impact burst visual effects.

use std::collections::HashMap;

use bevy::prelude::*;

use crate::bitmap_font::BitmapText;
use crate::audio::{Audio, UiSound};
use crate::chat_ui::ChatState;
use crate::dialog_ui::DialogState;
use crate::files::Files;
use crate::hud_ui::{
    clean_asset_path, HudActions, HudBtnAction, InGameUiState, PlayerStats, PotionCatalog,
    SkillCatalog, UiBlocker, GAME_FPS,
};
use crate::ui_manager::{HeldClickGuard, UiLayer, UiPointerState, UiSurface, UiSurfaceKind};
use crate::{Form, Net, Player};

const BG_MODAL: Color = Color::srgba(0.09, 0.07, 0.05, 0.94);
const BG_HEADER: Color = Color::srgba(0.18, 0.13, 0.08, 0.96);
const BG_CARD: Color = Color::srgba(0.14, 0.11, 0.08, 0.92);
const BG_BTN: Color = Color::srgba(0.22, 0.16, 0.10, 0.96);
const BG_BTN_HI: Color = Color::srgba(0.36, 0.26, 0.14, 0.98);
const BORDER_GOLD: Color = Color::srgb(0.76, 0.60, 0.30);
const BORDER_DIM: Color = Color::srgb(0.42, 0.34, 0.22);
const TEXT_GOLD: Color = Color::srgb(0.98, 0.85, 0.48);
const TEXT_MAIN: Color = Color::srgb(0.95, 0.92, 0.84);
const TEXT_MUTED: Color = Color::srgb(0.70, 0.66, 0.58);
const TEXT_JADE: Color = Color::srgb(0.45, 0.92, 0.65);

// ============================================================================
// 1. UiWorldMap — Physical-Coordinate Pure Rust World Map (`G` or Minimap btn)
// ============================================================================

const WORLD_MAP_CANVAS_W: f32 = 960.0;
const WORLD_MAP_CANVAS_H: f32 = 560.0;
const WORLD_MAP_PAD_X: f32 = 16.0;
const WORLD_MAP_HEADER_H: f32 = 46.0;
const WORLD_MAP_FOOTER_H: f32 = 42.0;
const WORLD_MAP_W: f32 = WORLD_MAP_CANVAS_W + WORLD_MAP_PAD_X * 2.0;
const WORLD_MAP_H: f32 = WORLD_MAP_HEADER_H + WORLD_MAP_CANVAS_H + WORLD_MAP_FOOTER_H + 16.0;

// Physical coordinate bounds matching `settings/maplist.ini` (`*_MapPos=x,y`)
const MAPPOS_MIN_X: f32 = 35.0;
const MAPPOS_MAX_X: f32 = 600.0;
const MAPPOS_MIN_Y: f32 = 160.0;
const MAPPOS_MAX_Y: f32 = 515.0;
const CANVAS_MARGIN_X: f32 = 56.0;
const CANVAS_MARGIN_Y: f32 = 26.0;
const WORLD_MAP_BOX_H: f32 = 24.0;
const WORLD_MAP_BOX_GAP: f32 = 4.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WorldMapKind {
    City,
    Town,
    Sect,
    Field,
}

#[derive(Clone, Copy, Debug)]
pub struct WorldMapNode {
    pub world_id: i32,
    pub name: &'static str,
    /// Exact physical `(x, y)` from `settings/maplist.ini` (`<id>_MapPos=x,y`).
    pub x: f32,
    pub y: f32,
    pub kind: WorldMapKind,
}

/// Loaded maps placed at their exact physical `(x, y)` coordinates from `maplist.ini`
/// (`*_MapPos`), scaled onto a clean pure-Rust canvas with automatic overlap separation.
pub const WORLD_MAP_NODES: &[WorldMapNode] = &[
    // Tây Bắc
    WorldMapNode { world_id: 131, name: "Côn Lôn Phái", x: 50.0, y: 164.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 121, name: "Long Môn Trấn", x: 145.0, y: 233.0, kind: WorldMapKind::Town },
    WorldMapNode { world_id: 7, name: "Tần Lăng", x: 233.0, y: 244.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 1, name: "Phượng Tường", x: 169.0, y: 287.0, kind: WorldMapKind::City },
    WorldMapNode { world_id: 2, name: "Hoa Sơn", x: 242.0, y: 291.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 99, name: "Vĩnh Lạc Trấn", x: 194.0, y: 322.0, kind: WorldMapKind::Town },
    // Trung Nguyên
    WorldMapNode { world_id: 49, name: "Thiên Nhẫn Giáo", x: 503.0, y: 214.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 103, name: "Thiếu Lâm Phái", x: 370.0, y: 259.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 37, name: "Biện Kinh", x: 424.0, y: 252.0, kind: WorldMapKind::City },
    WorldMapNode { world_id: 115, name: "Cái Bang", x: 528.0, y: 263.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 90, name: "Phục Ngưu Sơn", x: 303.0, y: 286.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 100, name: "Chu Tiên Trấn", x: 437.0, y: 285.0, kind: WorldMapKind::Town },
    WorldMapNode { world_id: 92, name: "Thục Cương Sơn", x: 493.0, y: 282.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 80, name: "Dương Châu", x: 555.0, y: 293.0, kind: WorldMapKind::City },
    WorldMapNode { world_id: 81, name: "Võ Đang Phái", x: 377.0, y: 335.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 101, name: "Đạo Hương Thôn", x: 501.0, y: 328.0, kind: WorldMapKind::Town },
    WorldMapNode { world_id: 78, name: "Tương Dương", x: 421.0, y: 342.0, kind: WorldMapKind::City },
    // Tây Nam
    WorldMapNode { world_id: 11, name: "Thành Đô", x: 145.0, y: 387.0, kind: WorldMapKind::City },
    WorldMapNode { world_id: 13, name: "Nga Mi Phái", x: 35.0, y: 410.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 20, name: "Giang Tân Thôn", x: 195.0, y: 416.0, kind: WorldMapKind::Town },
    WorldMapNode { world_id: 25, name: "Đường Môn", x: 159.0, y: 452.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 162, name: "Đại Lý Phủ", x: 190.0, y: 476.0, kind: WorldMapKind::City },
    WorldMapNode { world_id: 154, name: "Thúy Yên Môn", x: 260.0, y: 507.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 153, name: "Thạch Cổ Trấn", x: 198.0, y: 513.0, kind: WorldMapKind::Town },
    // Lưỡng Hồ
    WorldMapNode { world_id: 53, name: "Ba Lăng Huyện", x: 351.0, y: 391.0, kind: WorldMapKind::Town },
    WorldMapNode { world_id: 59, name: "Thiên Vương Bang", x: 427.0, y: 402.0, kind: WorldMapKind::Sect },
    WorldMapNode { world_id: 55, name: "Đào Hoa Nguyên", x: 260.0, y: 446.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 70, name: "Vũ Lăng Sơn", x: 324.0, y: 428.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 68, name: "Thanh Loa Đảo", x: 400.0, y: 405.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 56, name: "Hành Sơn Phái", x: 426.0, y: 446.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 74, name: "Thần Nông Giá", x: 342.0, y: 498.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 54, name: "Nam Nhạc Trấn", x: 399.0, y: 486.0, kind: WorldMapKind::Town },
    // Giang Nam
    WorldMapNode { world_id: 176, name: "Lâm An Phủ", x: 545.0, y: 342.0, kind: WorldMapKind::City },
    WorldMapNode { world_id: 179, name: "La Tiêu Sơn", x: 543.0, y: 376.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 195, name: "Nhạn Đãng Sơn", x: 596.0, y: 367.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 193, name: "Vũ Di Sơn", x: 560.0, y: 414.0, kind: WorldMapKind::Field },
    WorldMapNode { world_id: 174, name: "Long Tuyền Thôn", x: 489.0, y: 431.0, kind: WorldMapKind::Town },
    WorldMapNode { world_id: 183, name: "Ngũ Độc Giáo", x: 553.0, y: 463.0, kind: WorldMapKind::Sect },
];

#[derive(Clone, Copy, Debug)]
struct PlacedWorldMapBox {
    node: WorldMapNode,
    cx: f32,
    cy: f32,
    anchor_x: f32,
    anchor_y: f32,
    w: f32,
    h: f32,
}

fn project_world_map_pos(mx: f32, my: f32) -> (f32, f32) {
    let tx = (mx - MAPPOS_MIN_X) / (MAPPOS_MAX_X - MAPPOS_MIN_X);
    let ty = (my - MAPPOS_MIN_Y) / (MAPPOS_MAX_Y - MAPPOS_MIN_Y);
    (
        CANVAS_MARGIN_X + tx * (WORLD_MAP_CANVAS_W - 2.0 * CANVAS_MARGIN_X),
        CANVAS_MARGIN_Y + ty * (WORLD_MAP_CANVAS_H - 2.0 * CANVAS_MARGIN_Y),
    )
}

/// Place each landmark box at its projected physical `(x, y)` coordinate and run a
/// lightweight deterministic AABB separation pass so nearby boxes never overlap while
/// preserving true geographic distances and relative directions.
fn resolve_world_map_layout(nodes: &[WorldMapNode]) -> Vec<PlacedWorldMapBox> {
    let mut boxes: Vec<PlacedWorldMapBox> = nodes
        .iter()
        .map(|&node| {
            let (ax, ay) = project_world_map_pos(node.x, node.y);
            let w = (node.name.chars().count() as f32 * 6.4 + 14.0).max(58.0);
            PlacedWorldMapBox {
                node,
                cx: ax,
                cy: ay,
                anchor_x: ax,
                anchor_y: ay,
                w,
                h: WORLD_MAP_BOX_H,
            }
        })
        .collect();

    for _ in 0..80 {
        let mut moved = false;
        for i in 0..boxes.len() {
            for j in (i + 1)..boxes.len() {
                let dx = boxes[j].cx - boxes[i].cx;
                let dy = boxes[j].cy - boxes[i].cy;
                let ox = (boxes[i].w + boxes[j].w) * 0.5 + WORLD_MAP_BOX_GAP - dx.abs();
                let oy = (boxes[i].h + boxes[j].h) * 0.5 + WORLD_MAP_BOX_GAP - dy.abs();
                if ox > 0.0 && oy > 0.0 {
                    moved = true;
                    if ox < oy {
                        let push = ox * 0.52 * if dx >= 0.0 { 1.0 } else { -1.0 };
                        boxes[i].cx -= push;
                        boxes[j].cx += push;
                    } else {
                        let push = oy * 0.52 * if dy >= 0.0 { 1.0 } else { -1.0 };
                        boxes[i].cy -= push;
                        boxes[j].cy += push;
                    }
                }
            }
        }
        for b in &mut boxes {
            b.cx += (b.anchor_x - b.cx) * 0.04;
            b.cy += (b.anchor_y - b.cy) * 0.04;
            let hw = b.w * 0.5;
            let hh = b.h * 0.5;
            b.cx = b.cx.clamp(hw + 4.0, WORLD_MAP_CANVAS_W - hw - 4.0);
            b.cy = b.cy.clamp(hh + 4.0, WORLD_MAP_CANVAS_H - hh - 4.0);
        }
        if !moved {
            break;
        }
    }
    boxes
}

fn world_map_tile_colors(kind: WorldMapKind, is_cur: bool, hot: bool) -> (Color, Color, Color) {
    if is_cur {
        return (
            if hot {
                Color::srgb(0.14, 0.36, 0.24)
            } else {
                Color::srgb(0.10, 0.28, 0.19)
            },
            TEXT_JADE,
            Color::srgb(0.76, 1.0, 0.84),
        );
    }
    let (bg, border, text) = match kind {
        WorldMapKind::City => (
            Color::srgb(0.24, 0.17, 0.09),
            Color::srgb(0.76, 0.58, 0.26),
            TEXT_GOLD,
        ),
        WorldMapKind::Sect => (
            Color::srgb(0.11, 0.19, 0.27),
            Color::srgb(0.36, 0.62, 0.78),
            Color::srgb(0.80, 0.93, 1.0),
        ),
        WorldMapKind::Town => (
            Color::srgb(0.14, 0.21, 0.15),
            Color::srgb(0.42, 0.62, 0.44),
            Color::srgb(0.86, 0.95, 0.84),
        ),
        WorldMapKind::Field => (
            Color::srgb(0.18, 0.15, 0.12),
            Color::srgb(0.46, 0.40, 0.32),
            TEXT_MAIN,
        ),
    };
    if hot {
        (Color::srgb(0.32, 0.24, 0.13), Color::srgb(1.0, 0.86, 0.42), Color::WHITE)
    } else {
        (bg, border, text)
    }
}

#[derive(Resource, Default)]
pub struct WorldMapState {
    pub open: bool,
    pub current_world: i32,
}

#[derive(Component)]
pub struct WorldMapOverlay;

#[derive(Component)]
pub struct WorldMapCanvas;

#[derive(Component)]
pub struct WorldMapBtn {
    pub world_id: i32,
    pub name: &'static str,
    pub kind: WorldMapKind,
}

#[derive(Component)]
pub struct WorldMapBtnLabel {
    pub world_id: i32,
}

#[derive(Component)]
pub struct WorldMapStatusText;

#[derive(Component)]
pub struct WorldMapCloseBtn;

pub fn spawn_world_map_ui(
    commands: &mut Commands,
    _files: &Files,
    _images: &mut Assets<Image>,
    _wm: &mut WorldMapState,
) {
    let placed = resolve_world_map_layout(WORLD_MAP_NODES);

    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.65)),
            GlobalZIndex(UiLayer::MODAL_MAP),
            UiSurface::new(UiSurfaceKind::WorldMapModal, UiLayer::MODAL_MAP),
            WorldMapOverlay,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    width: Val::Px(WORLD_MAP_W),
                    height: Val::Px(WORLD_MAP_H),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::axes(Val::Px(WORLD_MAP_PAD_X), Val::Px(8.0)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.08, 0.07, 0.05, 0.96)),
                BorderColor::all(BORDER_GOLD),
                UiBlocker,
                WorldMapCanvas,
            ))
            .with_children(|canvas| {
                // Header bar
                canvas
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(WORLD_MAP_HEADER_H),
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            margin: UiRect::bottom(Val::Px(4.0)),
                            border: UiRect::bottom(Val::Px(1.0)),
                            ..default()
                        },
                        BorderColor::all(Color::srgba(0.70, 0.56, 0.28, 0.35)),
                    ))
                    .with_children(|hdr| {
                        hdr.spawn((
                            BitmapText::label("BẢN ĐỒ THẾ GIỚI — SƠN HÀ XÃ TẮC", 15.0, TEXT_GOLD),
                        ));
                        hdr.spawn((
                            BitmapText::label("Thành thị · Môn phái · Thôn trấn · Dã ngoại · [Xanh lá: Đang đứng]", 11.0, TEXT_MUTED),
                        ));
                    });

                // Physical-coordinate map canvas
                canvas
                    .spawn((
                        Node {
                            width: Val::Px(WORLD_MAP_CANVAS_W),
                            height: Val::Px(WORLD_MAP_CANVAS_H),
                            position_type: PositionType::Relative,
                            overflow: Overflow::clip(),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.06, 0.05, 0.04, 0.88)),
                        BorderColor::all(Color::srgba(0.55, 0.45, 0.26, 0.32)),
                    ))
                    .with_children(|area| {
                        // Subtle geographic region watermarks for instant spatial orientation
                        let region_marks = [
                            ("TÂY BẮC", 180.0, 42.0),
                            ("TRUNG NGUYÊN", 640.0, 26.0),
                            ("TÂY NAM", 70.0, 325.0),
                            ("LƯỠNG HỒ", 495.0, 526.0),
                            ("GIANG NAM", 820.0, 526.0),
                        ];
                        for (label, rx, ry) in region_marks {
                            area.spawn((
                                Node {
                                    position_type: PositionType::Absolute,
                                    left: Val::Px(rx),
                                    top: Val::Px(ry),
                                    ..default()
                                },
                                BitmapText::label(label, 14.0, Color::srgba(0.72, 0.62, 0.42, 0.22)),
                            ));
                        }

                        // Rectangular landmark boxes at physical coordinates
                        for b in &placed {
                            let (bg, border, text_col) = world_map_tile_colors(b.node.kind, false, false);
                            area.spawn((
                                Node {
                                    position_type: PositionType::Absolute,
                                    left: Val::Px(b.cx - b.w * 0.5),
                                    top: Val::Px(b.cy - b.h * 0.5),
                                    width: Val::Px(b.w),
                                    height: Val::Px(b.h),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    padding: UiRect::axes(Val::Px(5.0), Val::Px(1.0)),
                                    border: UiRect::all(Val::Px(1.2)),
                                    border_radius: BorderRadius::all(Val::Px(3.0)),
                                    ..default()
                                },
                                BackgroundColor(bg),
                                BorderColor::all(border),
                                WorldMapBtn {
                                    world_id: b.node.world_id,
                                    name: b.node.name,
                                    kind: b.node.kind,
                                },
                            ))
                            .with_children(|btn| {
                                btn.spawn((
                                    BitmapText::label(b.node.name, 11.0, text_col),
                                    WorldMapBtnLabel {
                                        world_id: b.node.world_id,
                                    },
                                ));
                            });
                        }
                    });

                // Footer bar: status + Close button
                canvas
                    .spawn(Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(WORLD_MAP_FOOTER_H),
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        margin: UiRect::top(Val::Px(4.0)),
                        ..default()
                    })
                    .with_children(|ftr| {
                        ftr.spawn((
                            BitmapText::label("Nhấp vào ô địa danh để dịch chuyển nhanh", 12.5, TEXT_MUTED),
                            WorldMapStatusText,
                        ));

                        ftr.spawn((
                            Node {
                                padding: UiRect::axes(Val::Px(18.0), Val::Px(6.0)),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(4.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.34, 0.13, 0.09)),
                            BorderColor::all(BORDER_GOLD),
                            WorldMapCloseBtn,
                        ))
                        .with_children(|b| {
                            b.spawn((
                                BitmapText::label("Đóng [G / Esc]", 12.0, TEXT_GOLD),
                            ));
                        });
                    });
            });
        });
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct WorldMapQueries<'w, 's> {
    overlay_q: Query<'w, 's, &'static mut Node, With<WorldMapOverlay>>,
    canvas_q: Query<
        'w,
        's,
        (&'static ComputedNode, &'static UiGlobalTransform),
        (With<WorldMapCanvas>, Without<WorldMapCloseBtn>),
    >,
    close_q: Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static mut BackgroundColor,
        ),
        (With<WorldMapCloseBtn>, Without<WorldMapBtn>),
    >,
    btns_q: Query<
        'w,
        's,
        (
            &'static WorldMapBtn,
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static mut BackgroundColor,
            &'static mut BorderColor,
        ),
        Without<WorldMapCloseBtn>,
    >,
    labels_q: Query<
        'w,
        's,
        (&'static WorldMapBtnLabel, &'static mut BitmapText),
        Without<WorldMapStatusText>,
    >,
    status_q: Query<
        'w,
        's,
        &'static mut BitmapText,
        (With<WorldMapStatusText>, Without<WorldMapBtnLabel>),
    >,
}

#[allow(clippy::too_many_arguments)]
pub fn update_world_map(
    f: Res<Form>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    dialog: Res<DialogState>,
    chat: Res<ChatState>,
    minimap: Res<crate::minimap::MinimapState>,
    net: Res<Net>,
    audio: Res<Audio>,
    mut wm: ResMut<WorldMapState>,
    mut ui_pointer: ResMut<UiPointerState>,
    mut q: WorldMapQueries,
) {
    if !f.in_game {
        return;
    }
    if let Some((wid, _, _)) = f.spawn {
        wm.current_world = wid;
    }
    if !chat.typing && !minimap.blocks_keyboard() && !dialog.open && ui_pointer.active_modal.is_none() {
        if keys.just_pressed(KeyCode::KeyG) {
            wm.open = !wm.open;
            audio.play_ui(UiSound::WndOpenClose);
        }
    }

    for mut n in &mut q.overlay_q {
        n.display = if wm.open { Display::Flex } else { Display::None };
    }
    if !wm.open {
        return;
    }

    let allow_ptr = ui_pointer.allows(UiSurfaceKind::WorldMapModal);
    let cursor = if allow_ptr { ui_pointer.cursor_phys } else { None };
    let released = mouse.just_released(MouseButton::Left) && ui_pointer.allows_left(UiSurfaceKind::WorldMapModal);

    // Close if user clicks outside the modal panel
    if released {
        if let Some(pt) = cursor {
            let in_canvas = q
                .canvas_q
                .iter()
                .any(|(cn, tf)| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
            if !in_canvas {
                wm.open = false;
                ui_pointer.consume_left();
                audio.play_ui(UiSound::WndOpenClose);
                return;
            }
        }
    }

    // Close button hover & click
    for (cn, tf, mut bg) in &mut q.close_q {
        let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
        bg.0 = if hot {
            Color::srgb(0.50, 0.19, 0.13)
        } else {
            Color::srgb(0.34, 0.13, 0.09)
        };
        if hot && released {
            wm.open = false;
            ui_pointer.consume_left();
            audio.play_ui(UiSound::WndOpenClose);
            return;
        }
    }

    // Landmark box hover, highlight current location, and exact click-to-warp
    let mut hovered: Option<(i32, &'static str, bool)> = None;
    for (btn, cn, tf, mut bg, mut border) in &mut q.btns_q {
        let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
        let is_cur = btn.world_id == wm.current_world;
        let (tile_bg, tile_border, _) = world_map_tile_colors(btn.kind, is_cur, hot);
        bg.0 = tile_bg;
        *border = BorderColor::all(tile_border);
        if hot {
            hovered = Some((btn.world_id, btn.name, is_cur));
            if released {
                let _ = net.tx.send(format!("warp {}", btn.world_id));
                wm.open = false;
                ui_pointer.consume_left();
                audio.play_ui(UiSound::WndOpenClose);
                return;
            }
        }
    }

    let hovered_wid = hovered.map(|(wid, _, _)| wid);
    for (lbl, mut tc) in &mut q.labels_q {
        let is_cur = lbl.world_id == wm.current_world;
        let hot = hovered_wid == Some(lbl.world_id);
        let kind = WORLD_MAP_NODES
            .iter()
            .find(|n| n.world_id == lbl.world_id)
            .map(|n| n.kind)
            .unwrap_or(WorldMapKind::Field);
        let (_, _, text_col) = world_map_tile_colors(kind, is_cur, hot);
        tc.color = text_col;
    }

    for mut txt in &mut q.status_q {
        if let Some((wid, name, is_cur)) = hovered {
            let (label, col) = if is_cur {
                (format!("{name} (ID {wid}) · Vị trí hiện tại"), TEXT_JADE)
            } else {
                (format!("{name} (ID {wid}) · Nhấp để dịch chuyển"), TEXT_GOLD)
            };
            if txt.text != label {
                txt.text = label;
            }
            txt.color = col;
        } else {
            let cur_name = WORLD_MAP_NODES
                .iter()
                .find(|n| n.world_id == wm.current_world)
                .map(|n| n.name);
            let label = match cur_name {
                Some(n) => format!("Đang đứng tại: {n} · Nhấp vào ô địa danh để dịch chuyển"),
                None => "Nhấp vào ô địa danh để dịch chuyển nhanh".to_string(),
            };
            if txt.text != label {
                txt.text = label;
            }
            txt.color = TEXT_MUTED;
        }
    }
}

// ============================================================================
// 2. UiShop — NPC Shop (`Sale()` in Lua or `B`)
// ============================================================================

const SHOP_PAGE_SIZE: usize = 8;

#[derive(Clone, Debug)]
pub struct ShopEntryView {
    pub buy_key: String,
    pub name: String,
    pub subtitle: String,
    pub price: i32,
    pub icon_spr: Option<String>,
    pub stackable: bool,
}

#[derive(Resource, Default)]
pub struct ShopCatalog {
    /// `shop_id` (1-based line in `settings/buysell.txt`) -> entries resolved from `goods.txt` + `settings/item/*.txt`
    pub shops: std::collections::HashMap<i32, Vec<ShopEntryView>>,
}

fn series_label_vi(series: u8) -> &'static str {
    match series {
        0 => "Hệ Kim",
        1 => "Hệ Mộc",
        2 => "Hệ Thủy",
        3 => "Hệ Hỏa",
        4 => "Hệ Thổ",
        _ => "",
    }
}

impl ShopCatalog {
    pub fn load(files: &Files, potions: &PotionCatalog) -> Self {
        let mut shops = std::collections::HashMap::new();
        let Some(bs_txt) = files.text("settings/buysell.txt") else {
            return Self { shops };
        };
        let Some(g_txt) = files.text("settings/goods.txt") else {
            return Self { shops };
        };

        // Load equipment tables (`genre = 0`) keyed by `(detail, particular, level)`.
        // Value: `(name_raw, price, icon_spr, req_level)`
        let mut equips: HashMap<(u8, u8, i32), (String, i32, String, i32)> = HashMap::new();
        const EQUIP_FILES: &[(&str, u8)] = &[
            ("settings/item/meleeweapon.txt", 0),
            ("settings/item/rangeweapon.txt", 1),
            ("settings/item/armor.txt", 2),
            ("settings/item/ring.txt", 3),
            ("settings/item/amulet.txt", 4),
            ("settings/item/boot.txt", 5),
            ("settings/item/belt.txt", 6),
            ("settings/item/helm.txt", 7),
            ("settings/item/cuff.txt", 8),
            ("settings/item/pendant.txt", 9),
            ("settings/item/horse.txt", 10),
        ];
        for &(path, default_detail) in EQUIP_FILES {
            let Some(txt) = files.text(path) else { continue };
            let mut it = txt.lines();
            let Some(hdr_line) = it.next() else { continue };
            let hdr: Vec<&str> = hdr_line.trim_end_matches('\r').split('\t').map(str::trim).collect();
            let col = |name: &str| hdr.iter().position(|h| h.eq_ignore_ascii_case(name));
            let c_name = col("名称");
            let c_det = col("具体类别");
            let c_part = col("详细类别");
            let c_icon = col("动画文件名");
            let c_price = col("价格");
            let c_lv = col("等级");
            let req_cols: Vec<(Option<usize>, Option<usize>)> = (1..=6)
                .map(|i| (col(&format!("需求属性{i}类型")), col(&format!("需求属性{i}数值"))))
                .collect();
            for raw in it {
                let line = raw.trim_end_matches('\r');
                if line.trim().is_empty() {
                    continue;
                }
                let cells: Vec<&str> = line.split('\t').collect();
                let name = c_name
                    .and_then(|i| cells.get(i))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                let detail = c_det
                    .and_then(|i| cells.get(i))
                    .and_then(|s| s.trim().parse::<u8>().ok())
                    .unwrap_or(default_detail);
                let particular = c_part
                    .and_then(|i| cells.get(i))
                    .and_then(|s| s.trim().parse::<u8>().ok())
                    .unwrap_or(0);
                let level = c_lv
                    .and_then(|i| cells.get(i))
                    .and_then(|s| s.trim().parse::<i32>().ok())
                    .unwrap_or(1);
                let price = c_price
                    .and_then(|i| cells.get(i))
                    .and_then(|s| s.trim().parse::<i32>().ok())
                    .unwrap_or(100)
                    .max(1);
                let icon = c_icon
                    .and_then(|i| cells.get(i))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                let mut req_lv = if level <= 1 { 1 } else { (level - 1) * 7 };
                for &(ct, cv) in &req_cols {
                    let ty = ct
                        .and_then(|i| cells.get(i))
                        .and_then(|s| s.trim().parse::<i32>().ok())
                        .unwrap_or(0);
                    if ty == 36 {
                        if let Some(v) = cv
                            .and_then(|i| cells.get(i))
                            .and_then(|s| s.trim().parse::<i32>().ok())
                        {
                            req_lv = v.max(1);
                        }
                    }
                }
                equips
                    .entry((detail, particular, level))
                    .or_insert((name, price, icon, req_lv));
            }
        }

        // Load simple items (`TownPortal.txt` genre=5, `questkey.txt` genre=4) keyed by `(genre, detail)`.
        let mut simples: HashMap<(u8, u16), (String, i32, String, String)> = HashMap::new();
        for &(path, def_genre, def_price) in &[
            ("settings/item/TownPortal.txt", 5u8, 500i32),
            ("settings/item/questkey.txt", 4u8, 100i32),
        ] {
            let Some(txt) = files.text(path) else { continue };
            let mut it = txt.lines();
            let Some(hdr_line) = it.next() else { continue };
            let hdr: Vec<&str> = hdr_line.trim_end_matches('\r').split('\t').map(str::trim).collect();
            let col = |name: &str| hdr.iter().position(|h| h.eq_ignore_ascii_case(name));
            let c_name = col("名称");
            let c_genre = col("道具种类");
            let c_det = col("具体类别");
            let c_icon = col("动画文件名");
            let c_price = col("价格");
            let c_desc = col("说明文字");
            for raw in it {
                let line = raw.trim_end_matches('\r');
                if line.trim().is_empty() {
                    continue;
                }
                let cells: Vec<&str> = line.split('\t').collect();
                let name = c_name
                    .and_then(|i| cells.get(i))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                if name.is_empty() {
                    continue;
                }
                let genre = c_genre
                    .and_then(|i| cells.get(i))
                    .and_then(|s| s.trim().parse::<u8>().ok())
                    .unwrap_or(def_genre);
                let detail = c_det
                    .and_then(|i| cells.get(i))
                    .and_then(|s| s.trim().parse::<u16>().ok())
                    .unwrap_or(0);
                let price = c_price
                    .and_then(|i| cells.get(i))
                    .and_then(|s| s.trim().parse::<i32>().ok())
                    .unwrap_or(def_price)
                    .max(1);
                let icon = c_icon
                    .and_then(|i| cells.get(i))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                let desc = c_desc
                    .and_then(|i| cells.get(i))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default();
                simples
                    .entry((genre, detail))
                    .or_insert((name, price, icon, desc));
            }
        }

        // Load `magicscript.txt` (genre=6) keyed by `(detail, particular)`.
        let mut magics: HashMap<(u16, u16), (String, i32, String, String, bool)> = HashMap::new();
        if let Some(txt) = files.text("settings/item/magicscript.txt") {
            let mut it = txt.lines();
            if let Some(hdr_line) = it.next() {
                let hdr: Vec<&str> = hdr_line.trim_end_matches('\r').split('\t').map(str::trim).collect();
                let col = |name: &str| hdr.iter().position(|h| h.eq_ignore_ascii_case(name));
                let c_name = col("名称");
                let c_det = col("DetailType");
                let c_part = col("ParticularType");
                let c_icon = col("动画文件名");
                let c_price = col("价格");
                let c_desc = col("说明文字");
                let c_stack = col("是否叠放");
                for raw in it {
                    let line = raw.trim_end_matches('\r');
                    if line.trim().is_empty() {
                        continue;
                    }
                    let cells: Vec<&str> = line.split('\t').collect();
                    let name = c_name
                        .and_then(|i| cells.get(i))
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default();
                    if name.is_empty() {
                        continue;
                    }
                    let detail = c_det
                        .and_then(|i| cells.get(i))
                        .and_then(|s| s.trim().parse::<u16>().ok())
                        .unwrap_or(0);
                    let particular = c_part
                        .and_then(|i| cells.get(i))
                        .and_then(|s| s.trim().parse::<u16>().ok())
                        .unwrap_or(0);
                    let price = c_price
                        .and_then(|i| cells.get(i))
                        .and_then(|s| s.trim().parse::<i32>().ok())
                        .unwrap_or(100)
                        .max(1);
                    let icon = c_icon
                        .and_then(|i| cells.get(i))
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default();
                    let desc = c_desc
                        .and_then(|i| cells.get(i))
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default();
                    let stackable = c_stack
                        .and_then(|i| cells.get(i))
                        .and_then(|s| s.trim().parse::<i32>().ok())
                        .unwrap_or(0)
                        > 0;
                    magics
                        .entry((detail, particular))
                        .or_insert((name, price, icon, desc, stackable));
                }
            }
        }

        // `goods.txt`: 1-based item index -> (genre, detail, particular, series, level, silver_price, coin_price)
        const KTC_COIN_TO_SILVER: i32 = 1;
        const KTC_SOURCE_SHOPS: &[i32] = &[93, 142, 94];
        let resolve_price = |silver: i32, coin: i32, base: i32| -> i32 {
            if coin > 0 {
                coin.saturating_mul(KTC_COIN_TO_SILVER).max(1)
            } else if silver > 0 {
                silver
            } else {
                base.max(1)
            }
        };
        let mut goods_rows: Vec<(u8, u16, u16, u8, i32, i32, i32)> = vec![(0, 0, 0, 0, 0, 0, 0)];
        for raw in g_txt.lines().skip(1) {
            let line = raw.trim_end_matches('\r');
            if line.trim().is_empty() {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').map(str::trim).collect();
            let g = cols.first().and_then(|s| s.parse::<u8>().ok()).unwrap_or(0);
            let d = cols.get(1).and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
            let p = cols.get(2).and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
            let s = cols.get(3).and_then(|s| s.parse::<u8>().ok()).unwrap_or(0);
            let lv = cols.get(4).and_then(|s| s.parse::<i32>().ok()).unwrap_or(1);
            let silver = cols.get(5).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0).max(0);
            let coin = cols.get(7).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0).max(0);
            goods_rows.push((g, d, p, s, lv, silver, coin));
        }

        // `buysell.txt`: row 0 is header; each subsequent row defines a shop (`shop_id` = 1-based data row index)
        let mut shop_idx: i32 = 0;
        for raw in bs_txt.lines().skip(1) {
            let line = raw.trim_end_matches('\r');
            if line.trim().is_empty() {
                continue;
            }
            shop_idx += 1;
            let mut entries = Vec::new();
            for cell in line.split('\t') {
                let Ok(g_id) = cell.trim().parse::<usize>() else {
                    continue;
                };
                let Some(&(genre, detail, part, series, level, silver, coin)) = goods_rows.get(g_id) else {
                    continue;
                };
                let buy_key = format!("good_{g_id}");
                match genre {
                    1 => {
                        if let Some(pot) = potions.0.get(&(detail as u8, level)) {
                            entries.push(ShopEntryView {
                                buy_key,
                                name: crate::vi::item_name(&pot.name),
                                subtitle: pot.effect_summary(),
                                price: resolve_price(silver, coin, pot.price),
                                icon_spr: Some(pot.icon.clone()),
                                stackable: true,
                            });
                        }
                    }
                    0 => {
                        if let (Ok(d8), Ok(p8)) = (u8::try_from(detail), u8::try_from(part)) {
                            if let Some((raw_name, price, icon, req_lv)) =
                                equips.get(&(d8, p8, level))
                            {
                                let s_lbl = series_label_vi(series);
                                let subtitle = if s_lbl.is_empty() {
                                    format!("Cấp {level} · Yêu cầu cấp {req_lv}")
                                } else {
                                    format!("Cấp {level} · {s_lbl} · Yêu cầu cấp {req_lv}")
                                };
                                entries.push(ShopEntryView {
                                    buy_key,
                                    name: crate::vi::item_name(raw_name),
                                    subtitle,
                                    price: resolve_price(silver, coin, *price),
                                    icon_spr: (!icon.is_empty()).then(|| icon.clone()),
                                    stackable: false,
                                });
                            }
                        }
                    }
                    4 | 5 => {
                        if let Some((raw_name, price, icon, desc)) =
                            simples.get(&(genre, detail)).or_else(|| simples.get(&(genre, 0)))
                        {
                            let subtitle = if genre == 5 {
                                "Dùng để hồi thành tức thì".to_string()
                            } else if !desc.is_empty() {
                                desc.chars().take(54).collect()
                            } else {
                                "Vật phẩm tạp hóa".to_string()
                            };
                            entries.push(ShopEntryView {
                                buy_key,
                                name: crate::vi::item_name(raw_name),
                                subtitle,
                                price: resolve_price(silver, coin, *price),
                                icon_spr: (!icon.is_empty()).then(|| icon.clone()),
                                stackable: genre == 5,
                            });
                        }
                    }
                    6 => {
                        if let Some((raw_name, price, icon, desc, stackable)) =
                            magics.get(&(detail, part))
                        {
                            let subtitle = if !desc.is_empty() {
                                desc.chars().take(54).collect()
                            } else {
                                "Kỳ Trân dị bảo".to_string()
                            };
                            entries.push(ShopEntryView {
                                buy_key,
                                name: crate::vi::item_name(raw_name),
                                subtitle,
                                price: resolve_price(silver, coin, *price),
                                icon_spr: (!icon.is_empty()).then(|| icon.clone()),
                                stackable: *stackable,
                            });
                        }
                    }
                    _ => {}
                }
            }
            if !entries.is_empty() {
                shops.insert(shop_idx, entries);
            }
        }

        // Kỳ Trân Các (`shop_id = 0`): merge classic KTC shops (93, 142, 94) deduplicated, payable in silver.
        let mut ktc_entries = Vec::new();
        let mut ktc_seen = std::collections::HashSet::new();
        for &src_shop in KTC_SOURCE_SHOPS {
            if let Some(list) = shops.get(&src_shop) {
                for entry in list {
                    if ktc_seen.insert(entry.buy_key.clone()) {
                        ktc_entries.push(entry.clone());
                    }
                }
            }
        }
        if !ktc_entries.is_empty() {
            shops.insert(0, ktc_entries);
        }

        Self { shops }
    }
}

#[derive(Resource, Default)]
pub struct ShopState {
    pub open: bool,
    pub shop_id: i32,
    pub loaded_shop_id: i32,
    pub loaded_qty: u16,
    pub loaded_page: usize,
    pub loaded_sell_mode: bool,
    pub loaded_bag_sig: u64,
    pub qty: u16,
    pub page: usize,
    pub sell_mode: bool,
    pub held_click: HeldClickGuard,
}

#[derive(Component)]
pub struct ShopOverlay;

#[derive(Component)]
pub struct ShopTitleText;

#[derive(Component)]
pub struct ShopCashText;

#[derive(Component)]
pub struct ShopItemsContainer;

#[derive(Component)]
pub struct ShopModeBtn(pub bool);

#[derive(Component)]
pub struct ShopQtyStepBtn(pub i32);

#[derive(Component)]
pub struct ShopQtyPresetBtn(pub u16);

#[derive(Component)]
pub struct ShopPageBtn(pub i32);

#[derive(Component)]
pub struct ShopQtyLabel;

#[derive(Component)]
pub struct ShopBuyBtn {
    pub key: String,
    pub stackable: bool,
}

#[derive(Component)]
pub struct ShopSellBtn(pub u32);

#[derive(Component)]
pub struct ShopSellWhiteBtn;

#[derive(Component)]
pub struct ShopCloseBtn;

#[derive(bevy::ecs::system::SystemParam)]
pub struct ShopInputParams<'w> {
    chat: ResMut<'w, ChatState>,
    actions: ResMut<'w, HudActions>,
    shop: ResMut<'w, ShopState>,
    inv: Res<'w, crate::inv_ui::InventoryState>,
    catalog: Res<'w, ShopCatalog>,
    files: Res<'w, Files>,
    images: ResMut<'w, Assets<Image>>,
}

fn bag_signature(bag: &[crate::inv_ui::ClientItem]) -> u64 {
    let mut h: u64 = bag.len() as u64;
    for it in bag {
        h = h.wrapping_mul(31).wrapping_add(it.uid as u64);
        h = h.wrapping_mul(31).wrapping_add(it.count as u64);
    }
    h
}

fn shop_heading_for_id(shop_id: i32) -> String {
    match shop_id {
        0 => "Kỳ Trân Các".to_string(),
        12 => "Hiệu Thuốc Phượng Tường".to_string(),
        20 => "Tiệm Tạp Hóa Phượng Tường".to_string(),
        id if id > 0 => format!("Cửa Hàng (Sale {id})"),
        _ => "Cửa Hàng".to_string(),
    }
}

fn spawn_shop_entry_row(
    page: &mut ChildSpawnerCommands,
    files: &Files,
    images: &mut Assets<Image>,
    entry: &ShopEntryView,
    qty: u16,
) {
    let icon = entry
        .icon_spr
        .as_deref()
        .and_then(|spr| crate::ui::load_spr_frame(files, images, spr, 0));
    let eff_qty = if entry.stackable { qty.clamp(1, 20) } else { 1 };
    let total = entry.price.saturating_mul(eff_qty as i32);
    let btn_label = if entry.stackable {
        format!("Mua x{eff_qty} ({total}l)")
    } else {
        format!("Mua ({total}l)")
    };
    page.spawn((
        Node {
            width: Val::Percent(100.0),
            padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: Val::Px(6.0),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(5.0)),
            ..default()
        },
        BackgroundColor(BG_CARD),
        BorderColor::all(BORDER_DIM),
    ))
    .with_children(|row| {
        row.spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|left| {
            if let Some(h) = icon {
                left.spawn((
                    ImageNode::new(h),
                    Node {
                        width: Val::Px(26.0),
                        height: Val::Px(26.0),
                        ..default()
                    },
                ));
            }
            left.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(1.0),
                ..default()
            })
            .with_children(|col| {
                col.spawn((
                    BitmapText::label(format!("{} ({}l)", entry.name, entry.price), 12.5, TEXT_MAIN),
                ));
                if !entry.subtitle.is_empty() {
                    col.spawn((
                        BitmapText::label(entry.subtitle.clone(), 10.0, TEXT_MUTED),
                    ));
                }
            });
        });
        row.spawn((
            Node {
                padding: UiRect::axes(Val::Px(9.0), Val::Px(5.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(BG_BTN),
            BorderColor::all(BORDER_GOLD),
            ShopBuyBtn {
                key: entry.buy_key.clone(),
                stackable: entry.stackable,
            },
        ))
        .with_children(|b| {
            b.spawn((
                BitmapText::label(btn_label, 11.0, TEXT_GOLD),
            ));
        });
    });
}

fn spawn_sell_entry_row(
    page: &mut ChildSpawnerCommands,
    files: &Files,
    images: &mut Assets<Image>,
    it: &crate::inv_ui::ClientItem,
) {
    let icon = (!it.icon.is_empty())
        .then(|| crate::ui::load_spr_frame(files, images, &it.icon, 0))
        .flatten();
    let sell_val = it.sell_price();
    let title = if it.count > 1 {
        format!("{} x{}", it.name, it.count)
    } else if it.quality >= 2 {
        format!("[Hoàng Kim] {} (Cấp {})", it.name, it.level)
    } else if it.genre == 0 {
        format!("{} (Cấp {})", it.name, it.level)
    } else {
        it.name.clone()
    };
    let name_color = if it.quality >= 2 {
        Color::srgb(1.0, 0.86, 0.22)
    } else if it.quality > 0 {
        Color::srgb(0.45, 0.82, 1.0)
    } else if it.genre == 1 || it.genre == 5 {
        TEXT_JADE
    } else {
        TEXT_MAIN
    };
    let subtitle = if it.genre == 0 {
        it.stats_summary()
    } else if it.genre == 5 {
        "Thổ Địa Phù · Giá gốc 500l".to_string()
    } else {
        format!("Dược phẩm · Giá gốc {}l/bình", it.price)
    };
    page.spawn((
        Node {
            width: Val::Percent(100.0),
            padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: Val::Px(6.0),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(5.0)),
            ..default()
        },
        BackgroundColor(BG_CARD),
        BorderColor::all(BORDER_DIM),
    ))
    .with_children(|row| {
        row.spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|left| {
            if let Some(h) = icon {
                left.spawn((
                    ImageNode::new(h),
                    Node {
                        width: Val::Px(26.0),
                        height: Val::Px(26.0),
                        ..default()
                    },
                ));
            }
            left.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(1.0),
                ..default()
            })
            .with_children(|col| {
                col.spawn((
                    BitmapText::label(title, 12.0, name_color),
                ));
                if !subtitle.is_empty() {
                    col.spawn((
                        BitmapText::label(subtitle, 9.8, TEXT_MUTED),
                    ));
                }
            });
        });
        row.spawn((
            Node {
                padding: UiRect::axes(Val::Px(9.0), Val::Px(5.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.18, 0.28, 0.14, 0.96)),
            BorderColor::all(BORDER_GOLD),
            ShopSellBtn(it.uid),
        ))
        .with_children(|b| {
            b.spawn((
                BitmapText::label(format!("Bán (+{sell_val}l)"), 11.0, TEXT_JADE),
            ));
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn rebuild_shop_contents(
    commands: &mut Commands,
    container_entity: Entity,
    shop_id: i32,
    qty: u16,
    page_idx: usize,
    sell_mode: bool,
    catalog: &ShopCatalog,
    bag: &[crate::inv_ui::ClientItem],
    files: &Files,
    images: &mut Assets<Image>,
) {
    commands.entity(container_entity).despawn_related::<Children>();
    let qty = qty.clamp(1, 20);
    let sellable_items: Vec<&crate::inv_ui::ClientItem> =
        bag.iter().filter(|it| it.is_sellable()).collect();
    let sell_count = sellable_items.len();

    commands.entity(container_entity).with_children(|panel| {
        // Mode switcher: Mua hàng | Bán đồ (N)
        panel
            .spawn(Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(6.0),
                ..default()
            })
            .with_children(|mrow| {
                for (is_sell, label) in [
                    (false, "Mua hàng".to_string()),
                    (true, format!("Bán đồ ({sell_count})")),
                ] {
                    let active = sell_mode == is_sell;
                    mrow.spawn((
                        Node {
                            flex_grow: 1.0,
                            padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(if active { BG_BTN_HI } else { BG_BTN }),
                        BorderColor::all(if active { BORDER_GOLD } else { BORDER_DIM }),
                        ShopModeBtn(is_sell),
                    ))
                    .with_children(|b| {
                        b.spawn((
                            BitmapText::label(label, 12.0, if active { TEXT_GOLD } else { TEXT_MAIN }),
                        ));
                    });
                }
            });

        let total_pages: usize;
        let clamped_page: usize;

        if sell_mode {
            let white_count = sellable_items
                .iter()
                .filter(|it| it.genre == 0 && it.quality == 0)
                .count();
            let white_total: i32 = sellable_items
                .iter()
                .filter(|it| it.genre == 0 && it.quality == 0)
                .map(|it| it.sell_price())
                .sum();

            panel
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(BG_HEADER),
                    BorderColor::all(BORDER_DIM),
                ))
                .with_children(|srow| {
                    srow.spawn((
                        BitmapText::label("Giá thu mua: 25% giá gốc (tối thiểu 1l)", 10.5, TEXT_MUTED),
                    ));
                    if white_count > 0 {
                        srow.spawn((
                            Node {
                                padding: UiRect::axes(Val::Px(8.0), Val::Px(3.0)),
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(4.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.32, 0.22, 0.10, 0.96)),
                            BorderColor::all(BORDER_GOLD),
                            ShopSellWhiteBtn,
                        ))
                        .with_children(|b| {
                            b.spawn((
                                BitmapText::label(format!("Bán {white_count} đồ trắng (+{white_total}l)"), 10.5, TEXT_GOLD),
                            ));
                        });
                    }
                });

            total_pages = sellable_items.len().div_ceil(SHOP_PAGE_SIZE).max(1);
            clamped_page = page_idx.min(total_pages - 1);
            let start = clamped_page * SHOP_PAGE_SIZE;
            let end = (start + SHOP_PAGE_SIZE).min(sellable_items.len());
            let visible = if start < end { &sellable_items[start..end] } else { &[] };

            panel
                .spawn(Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(5.0),
                    ..default()
                })
                .with_children(|list| {
                    if visible.is_empty() {
                        list.spawn((
                            BitmapText::label("Hành trang không có vật phẩm nào có thể bán.", 12.0, TEXT_MUTED),
                        ));
                    } else {
                        for it in visible {
                            spawn_sell_entry_row(list, files, images, it);
                        }
                    }
                });
        } else {
            let all_entries = catalog.shops.get(&shop_id).cloned().unwrap_or_default();
            let has_stackable = all_entries.iter().any(|e| e.stackable);
            total_pages = all_entries.len().div_ceil(SHOP_PAGE_SIZE).max(1);
            clamped_page = page_idx.min(total_pages - 1);
            let start = clamped_page * SHOP_PAGE_SIZE;
            let end = (start + SHOP_PAGE_SIZE).min(all_entries.len());
            let visible_entries = if start < end {
                &all_entries[start..end]
            } else {
                &[]
            };

            if has_stackable {
                panel
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(BG_HEADER),
                        BorderColor::all(BORDER_DIM),
                    ))
                    .with_children(|qrow| {
                        qrow.spawn((
                            BitmapText::label(format!("Số lượng mua: x{qty}"), 11.5, TEXT_GOLD),
                            ShopQtyLabel,
                        ));
                        qrow.spawn(Node {
                            flex_direction: FlexDirection::Row,
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(4.0),
                            ..default()
                        })
                        .with_children(|ctrl| {
                            for (delta, lbl) in [(-1i32, "-"), (1i32, "+")] {
                                ctrl.spawn((
                                    Node {
                                        padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(3.0)),
                                        ..default()
                                    },
                                    BackgroundColor(BG_BTN),
                                    BorderColor::all(BORDER_GOLD),
                                    ShopQtyStepBtn(delta),
                                ))
                                .with_children(|b| {
                                    b.spawn((
                                        BitmapText::label(lbl, 11.5, TEXT_MAIN),
                                    ));
                                });
                            }
                            for preset in [1u16, 5u16, 10u16, 20u16] {
                                let active = qty == preset;
                                ctrl.spawn((
                                    Node {
                                        padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(3.0)),
                                        ..default()
                                    },
                                    BackgroundColor(if active { BG_BTN_HI } else { BG_BTN }),
                                    BorderColor::all(if active { BORDER_GOLD } else { BORDER_DIM }),
                                    ShopQtyPresetBtn(preset),
                                ))
                                .with_children(|b| {
                                    b.spawn((
                                        BitmapText::label(format!("{preset}"), 11.0, TEXT_GOLD),
                                    ));
                                });
                            }
                        });
                    });
            }

            panel
                .spawn(Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(5.0),
                    ..default()
                })
                .with_children(|list| {
                    if visible_entries.is_empty() {
                        list.spawn((
                            BitmapText::label("Không có vật phẩm nào trong quầy này.", 12.0, TEXT_MUTED),
                        ));
                    } else {
                        for entry in visible_entries {
                            spawn_shop_entry_row(list, files, images, entry, qty);
                        }
                    }
                });
        }

        if total_pages > 1 {
            panel
                .spawn(Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(12.0),
                    padding: UiRect::top(Val::Px(2.0)),
                    ..default()
                })
                .with_children(|pager| {
                    pager
                        .spawn((
                            Node {
                                padding: UiRect::axes(Val::Px(10.0), Val::Px(3.0)),
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(4.0)),
                                ..default()
                            },
                            BackgroundColor(BG_BTN),
                            BorderColor::all(BORDER_GOLD),
                            ShopPageBtn(-1),
                        ))
                        .with_children(|b| {
                            b.spawn((
                                BitmapText::label("< Trước", 11.0, TEXT_GOLD),
                            ));
                        });
                    pager.spawn((
                        BitmapText::label(format!("Trang {} / {}", clamped_page + 1, total_pages), 11.5, TEXT_MAIN),
                    ));
                    pager
                        .spawn((
                            Node {
                                padding: UiRect::axes(Val::Px(10.0), Val::Px(3.0)),
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(4.0)),
                                ..default()
                            },
                            BackgroundColor(BG_BTN),
                            BorderColor::all(BORDER_GOLD),
                            ShopPageBtn(1),
                        ))
                        .with_children(|b| {
                            b.spawn((
                                BitmapText::label("Sau >", 11.0, TEXT_GOLD),
                            ));
                        });
                });
        }

        panel.spawn((
            BitmapText::label("Mẹo: Chuột phải vào vật phẩm trong Hành trang bên phải để bán nhanh!", 10.0, TEXT_MUTED),
        ));
    });
}

pub fn spawn_shop_ui(
    commands: &mut Commands,
    files: &Files,
    images: &mut Assets<Image>,
) {
    let _ = (&files, &images);
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(14.0),
                top: Val::Px(52.0),
                width: Val::Px(510.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::all(Val::Px(12.0)),
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                display: Display::None,
                ..default()
            },
            BackgroundColor(BG_MODAL),
            BorderColor::all(BORDER_GOLD),
            GlobalZIndex(UiLayer::DOCK_LEFT),
            UiSurface::new(UiSurfaceKind::ShopModal, UiLayer::DOCK_LEFT),
            UiBlocker,
            ShopOverlay,
        ))
        .with_children(|panel| {
            panel
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                        column_gap: Val::Px(12.0),
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(Val::Px(5.0)),
                        ..default()
                    },
                    BackgroundColor(BG_HEADER),
                ))
                .with_children(|hdr| {
                    hdr.spawn((
                        BitmapText::label("Cửa Hàng", 14.5, TEXT_GOLD),
                        ShopTitleText,
                    ));
                    hdr.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(10.0),
                        ..default()
                    })
                    .with_children(|right| {
                        right.spawn((
                            BitmapText::label("Ngân lượng: 0 lượng", 12.0, TEXT_JADE),
                            ShopCashText,
                        ));
                        right.spawn((
                            Node {
                                width: Val::Px(26.0),
                                height: Val::Px(24.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(4.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.45, 0.14, 0.12)),
                            BorderColor::all(BORDER_GOLD),
                            ShopCloseBtn,
                        ))
                        .with_children(|b| {
                            b.spawn((
                                BitmapText::label("×", 15.0, Color::WHITE),
                            ));
                        });
                    });
                });

            panel.spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    ..default()
                },
                ShopItemsContainer,
            ));
        });
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct ShopUiQueries<'w, 's> {
    overlay_q: Query<'w, 's, &'static mut Node, (With<ShopOverlay>, Without<ShopItemsContainer>)>,
    container_q: Query<'w, 's, Entity, With<ShopItemsContainer>>,
    title_q: Query<'w, 's, &'static mut Text, (With<ShopTitleText>, Without<ShopCashText>)>,
    cash_q: Query<'w, 's, &'static mut Text, (With<ShopCashText>, Without<ShopTitleText>)>,
    close_q: Query<
        'w,
        's,
        (&'static ComputedNode, &'static UiGlobalTransform),
        (
            With<ShopCloseBtn>,
            Without<ShopModeBtn>,
            Without<ShopQtyStepBtn>,
            Without<ShopQtyPresetBtn>,
            Without<ShopPageBtn>,
            Without<ShopBuyBtn>,
            Without<ShopSellBtn>,
            Without<ShopSellWhiteBtn>,
        ),
    >,
    mode_q: Query<
        'w,
        's,
        (
            &'static ShopModeBtn,
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static mut BackgroundColor,
            &'static mut BorderColor,
        ),
        (
            Without<ShopCloseBtn>,
            Without<ShopQtyStepBtn>,
            Without<ShopQtyPresetBtn>,
            Without<ShopPageBtn>,
            Without<ShopBuyBtn>,
            Without<ShopSellBtn>,
            Without<ShopSellWhiteBtn>,
        ),
    >,
    step_q: Query<
        'w,
        's,
        (&'static ShopQtyStepBtn, &'static ComputedNode, &'static UiGlobalTransform, &'static mut BackgroundColor),
        (
            Without<ShopCloseBtn>,
            Without<ShopModeBtn>,
            Without<ShopQtyPresetBtn>,
            Without<ShopPageBtn>,
            Without<ShopBuyBtn>,
            Without<ShopSellBtn>,
            Without<ShopSellWhiteBtn>,
        ),
    >,
    preset_q: Query<
        'w,
        's,
        (
            &'static ShopQtyPresetBtn,
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static mut BackgroundColor,
            &'static mut BorderColor,
        ),
        (
            Without<ShopCloseBtn>,
            Without<ShopModeBtn>,
            Without<ShopQtyStepBtn>,
            Without<ShopPageBtn>,
            Without<ShopBuyBtn>,
            Without<ShopSellBtn>,
            Without<ShopSellWhiteBtn>,
        ),
    >,
    page_q: Query<
        'w,
        's,
        (&'static ShopPageBtn, &'static ComputedNode, &'static UiGlobalTransform, &'static mut BackgroundColor),
        (
            Without<ShopCloseBtn>,
            Without<ShopModeBtn>,
            Without<ShopQtyStepBtn>,
            Without<ShopQtyPresetBtn>,
            Without<ShopBuyBtn>,
            Without<ShopSellBtn>,
            Without<ShopSellWhiteBtn>,
        ),
    >,
    btns_q: Query<
        'w,
        's,
        (&'static ShopBuyBtn, &'static ComputedNode, &'static UiGlobalTransform, &'static mut BackgroundColor),
        (
            Without<ShopCloseBtn>,
            Without<ShopModeBtn>,
            Without<ShopQtyStepBtn>,
            Without<ShopQtyPresetBtn>,
            Without<ShopPageBtn>,
            Without<ShopSellBtn>,
            Without<ShopSellWhiteBtn>,
        ),
    >,
    sell_q: Query<
        'w,
        's,
        (&'static ShopSellBtn, &'static ComputedNode, &'static UiGlobalTransform, &'static mut BackgroundColor),
        (
            Without<ShopCloseBtn>,
            Without<ShopModeBtn>,
            Without<ShopQtyStepBtn>,
            Without<ShopQtyPresetBtn>,
            Without<ShopPageBtn>,
            Without<ShopBuyBtn>,
            Without<ShopSellWhiteBtn>,
        ),
    >,
    sell_white_q: Query<
        'w,
        's,
        (&'static ComputedNode, &'static UiGlobalTransform, &'static mut BackgroundColor),
        (
            With<ShopSellWhiteBtn>,
            Without<ShopCloseBtn>,
            Without<ShopModeBtn>,
            Without<ShopQtyStepBtn>,
            Without<ShopQtyPresetBtn>,
            Without<ShopPageBtn>,
            Without<ShopBuyBtn>,
            Without<ShopSellBtn>,
        ),
    >,
}

pub fn update_shop_ui(
    mut commands: Commands,
    f: Res<Form>,
    mouse: Res<ButtonInput<MouseButton>>,
    stats: Res<PlayerStats>,
    net: Res<Net>,
    audio: Res<Audio>,
    mut ui_pointer: ResMut<UiPointerState>,
    mut inp: ShopInputParams,
    mut q: ShopUiQueries,
    mut was_open: Local<bool>,
) {
    if !f.in_game {
        return;
    }
    if std::mem::take(&mut inp.actions.open_shop) {
        if inp.shop.open {
            inp.shop.open = false;
            let _ = net.tx.send("shop_close".into());
            audio.play_ui(UiSound::WndOpenClose);
        } else if stats.fight_state != 0 {
            inp.chat.push_sys("Chỉ có thể mở Kỳ Trân Các trong thành hoặc thôn trấn (khu vực an toàn)!");
        } else {
            let _ = net.tx.send("ktc_open".into());
            audio.play_ui(UiSound::WndOpenClose);
        }
    }

    for mut n in &mut q.overlay_q {
        n.display = if inp.shop.open { Display::Flex } else { Display::None };
    }
    if !inp.shop.open {
        inp.shop.held_click.on_close();
        *was_open = false;
        return;
    }
    if !*was_open {
        inp.shop.held_click.on_open(mouse.pressed(MouseButton::Left));
        *was_open = true;
    }

    if inp.shop.qty == 0 {
        inp.shop.qty = 1;
    }
    if inp.shop.loaded_shop_id != inp.shop.shop_id {
        inp.shop.page = 0;
        inp.shop.sell_mode = false;
    }

    let shop_heading = shop_heading_for_id(inp.shop.shop_id);
    for mut t in &mut q.title_q {
        if t.0 != shop_heading {
            t.0 = shop_heading.clone();
        }
    }
    for mut t in &mut q.cash_q {
        t.0 = format!("Ngân lượng: {} lượng", stats.cash);
    }

    let allow_ptr = ui_pointer.allows(UiSurfaceKind::ShopModal);
    let cursor = if allow_ptr { ui_pointer.cursor_phys } else { None };
    let left_held = mouse.pressed(MouseButton::Left);
    let left_just_released = mouse.just_released(MouseButton::Left);
    let click_ready = inp.shop.held_click.allow_click(left_held, left_just_released);
    if !click_ready && left_just_released {
        ui_pointer.consume_left();
    }
    let released = click_ready
        && left_just_released
        && ui_pointer.allows_left(UiSurfaceKind::ShopModal);

    if released {
        if let Some(pt) = cursor {
            if q.close_q.iter().any(|(cn, tf)| cn.size.x > 0.0 && cn.contains_point(*tf, pt)) {
                inp.shop.open = false;
                ui_pointer.consume_left();
                let _ = net.tx.send("shop_close".into());
                audio.play_ui(UiSound::WndOpenClose);
                return;
            }
        }
    }

    let mut dirty = false;
    for (mbtn, cn, tf, mut bg, mut border) in &mut q.mode_q {
        let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
        if hot && released && inp.shop.sell_mode != mbtn.0 {
            inp.shop.sell_mode = mbtn.0;
            inp.shop.page = 0;
            dirty = true;
            ui_pointer.consume_left();
            audio.play_ui(UiSound::WndOpenClose);
        }
        let active = inp.shop.sell_mode == mbtn.0;
        bg.0 = if active || hot { BG_BTN_HI } else { BG_BTN };
        *border = BorderColor::all(if active { BORDER_GOLD } else { BORDER_DIM });
    }

    for (step, cn, tf, mut bg) in &mut q.step_q {
        let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
        bg.0 = if hot { BG_BTN_HI } else { BG_BTN };
        if hot && released {
            let next_qty = (inp.shop.qty as i32 + step.0).clamp(1, 20) as u16;
            if next_qty != inp.shop.qty {
                inp.shop.qty = next_qty;
                dirty = true;
            }
            ui_pointer.consume_left();
            audio.play_ui(UiSound::WndOpenClose);
        }
    }

    for (preset, cn, tf, mut bg, mut border) in &mut q.preset_q {
        let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
        if hot && released && inp.shop.qty != preset.0 {
            inp.shop.qty = preset.0;
            dirty = true;
            ui_pointer.consume_left();
            audio.play_ui(UiSound::WndOpenClose);
        }
        let active = inp.shop.qty == preset.0;
        bg.0 = if active || hot { BG_BTN_HI } else { BG_BTN };
        *border = BorderColor::all(if active { BORDER_GOLD } else { BORDER_DIM });
    }

    let total_pages = if inp.shop.sell_mode {
        inp.inv
            .bag
            .iter()
            .filter(|i| i.is_sellable())
            .count()
            .div_ceil(SHOP_PAGE_SIZE)
            .max(1)
    } else {
        inp.catalog
            .shops
            .get(&inp.shop.shop_id)
            .map(|v| v.len().div_ceil(SHOP_PAGE_SIZE).max(1))
            .unwrap_or(1)
    };
    if inp.shop.page >= total_pages {
        inp.shop.page = total_pages - 1;
        dirty = true;
    }
    for (pbtn, cn, tf, mut bg) in &mut q.page_q {
        let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
        bg.0 = if hot { BG_BTN_HI } else { BG_BTN };
        if hot && released {
            let next_page = (inp.shop.page as i32 + pbtn.0).clamp(0, total_pages as i32 - 1) as usize;
            if next_page != inp.shop.page {
                inp.shop.page = next_page;
                dirty = true;
            }
            ui_pointer.consume_left();
            audio.play_ui(UiSound::WndOpenClose);
        }
    }

    let cur_bag_sig = bag_signature(&inp.inv.bag);
    let mut rebuilt = false;
    if inp.shop.loaded_shop_id != inp.shop.shop_id
        || inp.shop.loaded_qty != inp.shop.qty
        || inp.shop.loaded_page != inp.shop.page
        || inp.shop.loaded_sell_mode != inp.shop.sell_mode
        || inp.shop.loaded_bag_sig != cur_bag_sig
        || dirty
    {
        if let Ok(container_ent) = q.container_q.single() {
            rebuild_shop_contents(
                &mut commands,
                container_ent,
                inp.shop.shop_id,
                inp.shop.qty,
                inp.shop.page,
                inp.shop.sell_mode,
                &inp.catalog,
                &inp.inv.bag,
                &inp.files,
                &mut inp.images,
            );
            inp.shop.loaded_shop_id = inp.shop.shop_id;
            inp.shop.loaded_qty = inp.shop.qty;
            inp.shop.loaded_page = inp.shop.page;
            inp.shop.loaded_sell_mode = inp.shop.sell_mode;
            inp.shop.loaded_bag_sig = cur_bag_sig;
            rebuilt = true;
        }
    }

    let buy_qty = inp.shop.qty.clamp(1, 20);
    if !rebuilt {
        for (btn, cn, tf, mut bg) in &mut q.btns_q {
            let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
            bg.0 = if hot { BG_BTN_HI } else { BG_BTN };
            if hot && released {
                ui_pointer.consume_left();
                if btn.stackable && buy_qty > 1 {
                    let _ = net.tx.send(format!("buy {} {}", btn.key, buy_qty));
                } else {
                    let _ = net.tx.send(format!("buy {}", btn.key));
                }
            }
        }
        for (sbtn, cn, tf, mut bg) in &mut q.sell_q {
            let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
            bg.0 = if hot {
                Color::srgba(0.28, 0.42, 0.20, 0.98)
            } else {
                Color::srgba(0.18, 0.28, 0.14, 0.96)
            };
            if hot && released {
                ui_pointer.consume_left();
                let _ = net.tx.send(format!("sell {}", sbtn.0));
                audio.play_ui(UiSound::PickPutItem);
            }
        }
        for (cn, tf, mut bg) in &mut q.sell_white_q {
            let hot = cursor.is_some_and(|pt| cn.size.x > 0.0 && cn.contains_point(*tf, pt));
            bg.0 = if hot {
                Color::srgba(0.46, 0.32, 0.14, 0.98)
            } else {
                Color::srgba(0.32, 0.22, 0.10, 0.96)
            };
            if hot && released {
                ui_pointer.consume_left();
                let _ = net.tx.send("sell_white".into());
                audio.play_ui(UiSound::PickPutItem);
            }
        }
    }
}

// ============================================================================
// 3. Horse Riding (`H` / toolbar button) & Quick-Slot Potions (`1` to `9`)
// ============================================================================

#[derive(Component)]
pub struct HorseAura;

pub fn handle_horse_and_potions(
    f: Res<Form>,
    keys: Res<ButtonInput<KeyCode>>,
    dialog: Res<DialogState>,
    chat: Res<ChatState>,
    minimap: Res<crate::minimap::MinimapState>,
    p0: Res<crate::p0_ui::P0State>,
    ui_state: Res<InGameUiState>,
    inv: Res<crate::inv_ui::InventoryState>,
    net: Res<Net>,
    audio: Res<Audio>,
    mut actions: ResMut<HudActions>,
    stats: Res<PlayerStats>,
    mut aura_q: Query<(&mut Transform, &mut Visibility), With<HorseAura>>,
    player_q: Query<&Player>,
    mut auto_mounted: Local<bool>,
) {
    if !f.in_game {
        return;
    }
    if !*auto_mounted && std::env::var_os("JX_MOUNT").is_some() {
        *auto_mounted = true;
        let _ = net.tx.send("horse".into());
    }
    if dialog.dead || stats.hp <= 0 {
        actions.use_potion = None;
    } else if !chat.typing && !minimap.blocks_keyboard() && !p0.blocks_keyboard() && !dialog.open {
        if keys.just_pressed(KeyCode::KeyH) || std::mem::take(&mut actions.toggle_horse) {
            let _ = net.tx.send("horse".into());
            audio.play_ui(UiSound::WndOpenClose);
        }
        let allow_pot_hotkeys = !(ui_state.inventory_open && inv.hovered_is_medicine());
        let pot_slot = allow_pot_hotkeys
            .then(|| crate::hud_ui::pressed_quick_slot(&keys))
            .flatten()
            .or_else(|| actions.use_potion.take());
        if let Some(slot) = pot_slot {
            let _ = net.tx.send(format!("usepotion {slot}"));
        }
    }

    // Legacy flat HorseAura hidden now that PlayerHorse renders the real 8-dir steed sprite
    if let (Ok(_p), Ok((_tf, mut vis))) = (player_q.single(), aura_q.single_mut()) {
        *vis = Visibility::Hidden;
    }
}

// ============================================================================
// 4. KMissle — Data-Driven Skill Projectiles & Impact Burst Visuals
// ============================================================================

/// Map screen-space vector `(vx, vy_screen)` (down positive) to `dirs` evenly spaced directions
/// clockwise starting from South (matching `KMissleRes` and `npcres::dir8_from_screen`).
pub fn dir_from_screen(vx: f32, vy_screen: f32, dirs: usize) -> usize {
    if dirs <= 1 {
        return 0;
    }
    let angle = (-vx).atan2(vy_screen).rem_euclid(std::f32::consts::TAU);
    ((angle / std::f32::consts::TAU) * dirs as f32).round() as usize % dirs
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnimInfo {
    pub total_frames: usize,
    pub dirs: usize,
    pub interval: u32,
}

impl AnimInfo {
    pub fn parse(cell: &str) -> Self {
        let clean = cell.trim().trim_matches('"');
        let mut parts = clean.split(',').filter_map(|s| s.trim().parse::<u32>().ok());
        let total_frames = parts.next().unwrap_or(0) as usize;
        let dirs = parts.next().unwrap_or(1).max(1) as usize;
        let interval = parts.next().unwrap_or(1).max(1);
        Self {
            total_frames,
            dirs,
            interval,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MissleDef {
    #[allow(dead_code)]
    pub id: u16,
    pub move_kind: i32,
    pub height: i32,
    pub speed: i32,
    pub z_speed: i32,
    pub z_acc: i32,
    pub life_time: i32,
    pub loop_play: bool,
    pub start_spr: String,
    pub start_info: AnimInfo,
    pub start_snd: String,
    pub fly_spr: String,
    pub fly_info: AnimInfo,
    pub fly_snd: String,
    pub vanish_spr: String,
    pub vanish_info: AnimInfo,
    pub vanish_snd: String,
    pub collide_spr: String,
    pub collide_info: AnimInfo,
    pub collide_snd: String,
}

#[derive(Resource, Default)]
pub struct MissleCatalog(pub HashMap<u16, MissleDef>);

impl MissleCatalog {
    pub fn load(files: &Files) -> Self {
        let mut map = HashMap::new();
        let Some(txt) = files.text("settings/Missles.txt") else {
            warn!("missing settings/Missles.txt");
            return Self(map);
        };
        let mut lines = txt.lines();
        let Some(hdr_line) = lines.next() else {
            return Self(map);
        };
        let hdr: Vec<&str> = hdr_line.trim_end_matches('\r').split('\t').map(str::trim).collect();
        let col = |name: &str| hdr.iter().position(|h| h.eq_ignore_ascii_case(name));
        let Some(c_id) = col("MissleId") else {
            return Self(map);
        };
        let c_mk = col("MoveKind");
        let c_h = col("MissleHeight");
        let c_spd = col("Speed");
        let c_zspd = col("Zspeed");
        let c_zacc = col("Zacc");
        let c_lt = col("LifeTime");
        let c_loop = col("LoopPlay");
        let c_a1 = col("AnimFile1");
        let c_i1 = col("AnimFileInfo1");
        let c_s1 = col("SndFile1");
        let c_a2 = col("AnimFile2");
        let c_i2 = col("AnimFileInfo2");
        let c_s2 = col("SndFile2");
        let c_a3 = col("AnimFile3");
        let c_i3 = col("AnimFileInfo3");
        let c_s3 = col("SndFile3");
        let c_a4 = col("AnimFile4");
        let c_i4 = col("AnimFileInfo4");
        let c_s4 = col("SndFile4");

        let cell_str = |cells: &[&str], idx: Option<usize>| -> String {
            idx.and_then(|i| cells.get(i))
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let cell_i32 = |cells: &[&str], idx: Option<usize>| -> i32 {
            idx.and_then(|i| cells.get(i))
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(0)
        };

        for line in lines {
            let cells: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            let Ok(id) = cells.get(c_id).map(|s| s.trim()).unwrap_or("").parse::<u16>() else {
                continue;
            };
            map.insert(
                id,
                MissleDef {
                    id,
                    move_kind: cell_i32(&cells, c_mk),
                    height: cell_i32(&cells, c_h),
                    speed: cell_i32(&cells, c_spd),
                    z_speed: cell_i32(&cells, c_zspd),
                    z_acc: cell_i32(&cells, c_zacc),
                    life_time: cell_i32(&cells, c_lt),
                    loop_play: cell_i32(&cells, c_loop) != 0,
                    start_spr: clean_asset_path(&cell_str(&cells, c_a1)),
                    start_info: AnimInfo::parse(&cell_str(&cells, c_i1)),
                    start_snd: clean_asset_path(&cell_str(&cells, c_s1)),
                    fly_spr: clean_asset_path(&cell_str(&cells, c_a2)),
                    fly_info: AnimInfo::parse(&cell_str(&cells, c_i2)),
                    fly_snd: clean_asset_path(&cell_str(&cells, c_s2)),
                    vanish_spr: clean_asset_path(&cell_str(&cells, c_a3)),
                    vanish_info: AnimInfo::parse(&cell_str(&cells, c_i3)),
                    vanish_snd: clean_asset_path(&cell_str(&cells, c_s3)),
                    collide_spr: clean_asset_path(&cell_str(&cells, c_a4)),
                    collide_info: AnimInfo::parse(&cell_str(&cells, c_i4)),
                    collide_snd: clean_asset_path(&cell_str(&cells, c_s4)),
                },
            );
        }
        info!("loaded {} client missle definitions", map.len());
        Self(map)
    }

    pub fn for_skill<'a>(&'a self, skills: &SkillCatalog, skill_id: u16) -> Option<&'a MissleDef> {
        let meta = skills.0.get(&skill_id)?;
        if meta.child_skill_id == 0 {
            return None;
        }
        // In Kingsoft VLTK 1, melee skills (SkillStyle == 1) and buffs (SkillStyle == 2)
        // reference a sub-SkillId in ChildSkillId rather than a direct MissleId.
        if matches!(meta.skill_style, 1 | 2) && meta.child_skill_id != skill_id {
            if let Some(sub) = skills.0.get(&meta.child_skill_id) {
                if sub.child_skill_id > 0 {
                    return self.0.get(&sub.child_skill_id);
                }
            }
        }
        self.0.get(&meta.child_skill_id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StateLayer {
    Head,
    Body,
    Foot,
}

#[derive(Clone, Debug)]
pub struct StateGraphicDef {
    #[allow(dead_code)]
    pub id: u16,
    pub spr_path: String,
    pub layer: StateLayer,
    pub fps: f32,
}

#[derive(Resource, Default)]
pub struct StateGraphicCatalog(pub HashMap<u16, StateGraphicDef>);

impl StateGraphicCatalog {
    pub fn load(files: &Files) -> Self {
        let mut map = HashMap::new();
        let Some(txt) = files.text("settings/NpcRes/状态图形对照表.txt") else {
            warn!("missing settings/NpcRes/状态图形对照表.txt");
            return Self(map);
        };
        for (row_idx, line) in txt.lines().skip(1).enumerate() {
            let trimmed = line.trim_end_matches('\r');
            if trimmed.trim().is_empty() {
                continue;
            }
            let cells: Vec<&str> = trimmed.split('\t').collect();
            let id_from_col0: Option<u16> = cells
                .first()
                .and_then(|s| {
                    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
                    digits.parse::<u16>().ok()
                });
            let id = id_from_col0.unwrap_or((row_idx + 1) as u16);
            let raw_spr = cells.get(1).copied().unwrap_or("").trim();
            if raw_spr.is_empty() || raw_spr.eq_ignore_ascii_case("special") || raw_spr == "特殊" || raw_spr == "0" {
                continue;
            }
            let spr_path = clean_asset_path(raw_spr);
            let pos_str = cells.get(2).copied().unwrap_or("").trim();
            let layer = if pos_str.eq_ignore_ascii_case("head") || pos_str == "头顶" {
                StateLayer::Head
            } else if pos_str.eq_ignore_ascii_case("foot") || pos_str == "脚底" {
                StateLayer::Foot
            } else {
                StateLayer::Body
            };
            let raw_fps = cells
                .get(8)
                .and_then(|s| s.trim().parse::<f32>().ok())
                .unwrap_or(14.0);
            let fps = raw_fps.clamp(8.0, 22.0);
            map.insert(
                id,
                StateGraphicDef {
                    id,
                    spr_path,
                    layer,
                    fps,
                },
            );
        }
        info!("loaded {} client state graphic definitions", map.len());
        Self(map)
    }
}

#[derive(Component)]
pub struct PlayerBuffEffect {
    pub skill_id: u16,
    pub is_aura: bool,
    pub is_skill_state: bool,
    pub layer: StateLayer,
    pub spr_path: String,
    pub t: f32,
    pub duration: f32,
    pub fps: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum MissileMotion {
    /// Stationary at `target_scene` (ground traps, target-zone bursts, falling sky-drops).
    Stationary,
    /// Straight line from `start_scene` to `target_scene` (`MoveKind == 1`).
    Straight,
    /// Cubic Bézier curve `P0 -> C1 -> C2 -> P3` with dynamic tangent orientation `B'(u)`.
    /// Used for authentic VLTK 1 converging trajectories:
    /// - `MoveKind == 100`: Cửu Cung Phi Tinh (`342`) & Tán Hoa Tiêu (`341`) 5-star converging fan
    /// - `MoveKind == 5` on `form == 3`: Phong Sương Toái Ảnh (`380->331`) 4 frost petals arcing out then converging on target
    /// - `MoveKind == 5` on `form == 0/1`: Phi Long Tại Thiên (`357`), Thiên Hạ Vô Cẩu (`359`), Thiên La Địa Võng (`58`)
    CubicBezier { c1: Vec2, c2: Vec2 },
    /// Orbiting circle around `target_scene` (`MoveKind == 3`, e.g. Bách Độc Xuyên Tâm `384`).
    Orbit { radius: f32, start_angle: f32 },
}

#[derive(Component)]
pub struct SkillMissile {
    pub start_scene: Vec2,
    pub target_scene: Vec2,
    pub dir_vec: Vec2,
    pub height: i32,
    pub z_speed: i32,
    pub z_acc: i32,
    pub move_kind: i32,
    pub motion: MissileMotion,
    pub delay: f32,
    pub t: f32,
    pub duration: f32,
    pub loop_play: bool,
    pub interval: u32,
    pub spr_path: String,
    pub end_spr: String,
    pub end_info: AnimInfo,
    pub end_snd: String,
    pub fly_skill_id: u16,
    pub fly_interval: f32,
    pub fly_timer: f32,
    pub fly_emitted: u8,
    pub end_skill_id: u16,
    pub skill_level: i32,
    pub depth: u8,
}

#[derive(Component)]
pub struct ImpactBurst {
    pub scene_pos: Vec2,
    pub height: i32,
    pub delay: f32,
    pub t: f32,
    pub duration: f32,
    pub spr_path: String,
    pub snd_path: String,
}

/// Rotate a scene-space vector by `angle_rad` in isometric 2:1 screen space so
/// circles, fans, and parallel walls look geometrically balanced on screen.
fn rotate_iso(v: Vec2, angle_rad: f32) -> Vec2 {
    let sx = v.x;
    let sy = v.y * 0.5;
    let (s, c) = angle_rad.sin_cos();
    Vec2::new(sx * c - sy * s, (sx * s + sy * c) * 2.0)
}

/// Evaluate cubic Bézier position `B(u)` and instantaneous velocity tangent `B'(u)`.
fn eval_cubic_bezier(p0: Vec2, c1: Vec2, c2: Vec2, p3: Vec2, u: f32) -> (Vec2, Vec2) {
    let v = 1.0 - u;
    let pos = p0 * (v * v * v)
        + c1 * (3.0 * v * v * u)
        + c2 * (3.0 * v * u * u)
        + p3 * (u * u * u);
    let tan = (c1 - p0) * (3.0 * v * v)
        + (c2 - c1) * (6.0 * v * u)
        + (p3 - c2) * (3.0 * u * u);
    (pos, tan)
}

fn position_spr_effect(
    files: &Files,
    cache: &mut crate::AnimCache,
    images: &mut Assets<Image>,
    spr_path: &str,
    frame_idx: usize,
    scene_pos: Vec2,
    height: i32,
    z_bias: f32,
    tf: &mut Transform,
    sp: &mut Sprite,
    vis: &mut Visibility,
) -> Option<(usize, usize)> {
    let spr = files.spr(spr_path)?;
    let dirs = (spr.directions as usize).max(1);
    let fpd = (spr.frames.len() / dirs).max(1);
    let clamped_frame = frame_idx.min(spr.frames.len().saturating_sub(1));
    if let (Some(f), Some(img)) = (
        spr.frame(clamped_frame),
        cache.get_or_insert(images, spr_path, &spr, clamped_frame),
    ) {
        if sp.image != img {
            sp.image = img;
        }
        let (cx, cy) = spr.ref_spot();
        let base_x = scene_pos.x;
        let base_y = -scene_pos.y * 0.5 + (height as f32) * 0.866;
        let z = crate::world::depth(scene_pos.y * 0.5) + z_bias;
        tf.translation = Vec3::new(
            base_x + (f.offset_x as i32 - cx) as f32,
            base_y - (f.offset_y as i32 - cy) as f32,
            z,
        );
        *vis = Visibility::Visible;
        Some((dirs, fpd))
    } else {
        None
    }
}

fn burst_duration(files: &Files, spr_path: &str, info: AnimInfo) -> f32 {
    let fpd = if info.total_frames > 0 {
        (info.total_frames / info.dirs.max(1)).max(1)
    } else if let Some(spr) = files.spr(spr_path) {
        let dirs = (spr.directions as usize).max(1);
        (spr.frames.len() / dirs).max(1)
    } else {
        6
    };
    let interval = info.interval.clamp(1, 3);
    let ticks = (fpd as u32 * interval).max(3);
    (ticks as f32 / GAME_FPS).clamp(0.18, 1.2)
}

fn spawn_impact_burst_delayed(
    commands: &mut Commands,
    files: &Files,
    spr_path: &str,
    info: AnimInfo,
    snd_path: &str,
    scene_pos: Vec2,
    height: i32,
    delay: f32,
) {
    if spr_path.is_empty() {
        return;
    }
    let duration = burst_duration(files, spr_path, info);
    commands.spawn((
        Sprite::default(),
        bevy::sprite::Anchor::TOP_LEFT,
        Transform::from_xyz(
            scene_pos.x,
            -scene_pos.y * 0.5 + (height as f32) * 0.866,
            crate::world::depth(scene_pos.y * 0.5) + 0.06,
        ),
        Visibility::Hidden,
        ImpactBurst {
            scene_pos,
            height,
            delay,
            t: 0.0,
            duration,
            spr_path: spr_path.to_string(),
            snd_path: snd_path.to_string(),
        },
    ));
}

fn spawn_impact_burst(
    commands: &mut Commands,
    files: &Files,
    spr_path: &str,
    info: AnimInfo,
    scene_pos: Vec2,
    height: i32,
) {
    spawn_impact_burst_delayed(commands, files, spr_path, info, "", scene_pos, height, 0.0);
}

#[allow(clippy::too_many_arguments)]
fn spawn_skill_visuals(
    commands: &mut Commands,
    files: &Files,
    skills: &SkillCatalog,
    missles: &MissleCatalog,
    states: &StateGraphicCatalog,
    audio: &Audio,
    sex: i32,
    skill_id: u16,
    skill_level: i32,
    from_scene: Vec2,
    to_scene: Vec2,
    base_delay: f32,
    depth: u8,
) {
    if depth > 2 {
        return;
    }
    let Some(meta) = skills.0.get(&skill_id) else {
        return;
    };
    if depth == 0 && base_delay <= 0.0 {
        audio.play_skill_sfx(meta.cast_snd(sex));
        if !meta.pre_cast_spr.is_empty() && files.spr(&meta.pre_cast_spr).is_some() {
            spawn_impact_burst(
                commands,
                files,
                &meta.pre_cast_spr,
                AnimInfo::default(),
                from_scene,
                10,
            );
            // Blink skills (e.g. 710 Mê Ảnh Tung) leave an afterimage at departure AND arrival!
            if skill_id == 710 && from_scene.distance_squared(to_scene) > 64.0 {
                spawn_impact_burst(
                    commands,
                    files,
                    &meta.pre_cast_spr,
                    AnimInfo::default(),
                    to_scene,
                    10,
                );
            }
        }
    }
    let start_skill_id = meta.effective_start_skill(skill_level);
    if start_skill_id > 0 && start_skill_id != skill_id && depth < 2 {
        // Target-zone skills (MisslesForm == 6, e.g. 380 Phong Sương Toái Ảnh -> 331, 82 Tứ Tượng Đồng Quy -> 243)
        // anchor their StartSkillId at `to_scene` (around the target) instead of the caster!
        let start_from = if meta.missles_form == 6 { to_scene } else { from_scene };
        spawn_skill_visuals(
            commands,
            files,
            skills,
            missles,
            states,
            audio,
            sex,
            start_skill_id,
            skill_level,
            start_from,
            to_scene,
            base_delay,
            depth + 1,
        );
    }

    // Melee (SkillStyle == 1) and buff/debuff (SkillStyle == 2) skills delegate to their
    // sub-skill's MisslesForm & ChildSkillNum (e.g. 318->317, 322->326, 323->327, 324->407, 325->408).
    // For `Melee_ManyAttack` (`MisslesForm == 12, ChildSkillNum > 1`, e.g. Truy Tinh 5 hits, Truy Phong 3 hits,
    // Đạt Ma 2 hits, Dương Quan 3 hits, Huyết Chiến 4 hits), emit staggered multi-hit waves!
    if matches!(meta.skill_style, 1 | 2)
        && meta.child_skill_id > 0
        && meta.child_skill_id != skill_id
        && skills.0.contains_key(&meta.child_skill_id)
    {
        let waves = if meta.is_melee_many_attack() {
            meta.child_skill_num.clamp(1, 6) as usize
        } else {
            1
        };
        let step_s = meta.melee_combo_interval_secs();
        for w in 0..waves {
            spawn_skill_visuals(
                commands,
                files,
                skills,
                missles,
                states,
                audio,
                sex,
                meta.child_skill_id,
                skill_level,
                from_scene,
                to_scene,
                base_delay + w as f32 * step_s,
                depth + 1,
            );
        }
        return;
    }

    let Some(def) = missles.for_skill(skills, skill_id) else {
        return;
    };
    if !def.start_spr.is_empty() {
        spawn_impact_burst_delayed(
            commands,
            files,
            &def.start_spr,
            def.start_info,
            &def.start_snd,
            from_scene,
            def.height,
            base_delay,
        );
        if base_delay <= 0.0 {
            audio.play_skill_sfx(&def.start_snd);
        }
    }

    let vanish_sid = meta.effective_vanish_skill(skill_level);
    let collide_sid = meta.effective_collide_skill(skill_level);
    let end_skill_id = if vanish_sid > 0 && vanish_sid != skill_id {
        vanish_sid
    } else if collide_sid > 0 && collide_sid != skill_id {
        collide_sid
    } else {
        0
    };

    if def.fly_spr.is_empty() || files.spr(&def.fly_spr).is_none() {
        if base_delay <= 0.0 {
            audio.play_skill_sfx(&def.fly_snd);
        }
        // Target curse/debuff skills (e.g. Ngũ Độc/Thiên Nhẫn/Côn Lôn bùa chú) use StateSpecialId with empty M20 fly_spr!
        if meta.state_special_id > 0 && meta.skill_style != 2 && !meta.is_aura && from_scene.distance_squared(to_scene) > 4.0 {
            if let Some(st) = states.0.get(&meta.state_special_id) {
                if files.spr(&st.spr_path).is_some() {
                    let h = match st.layer {
                        StateLayer::Foot => 0,
                        StateLayer::Body => 22,
                        StateLayer::Head => 56,
                    };
                    commands.spawn((
                        Sprite::default(),
                        bevy::sprite::Anchor::TOP_LEFT,
                        Transform::from_xyz(
                            to_scene.x,
                            -to_scene.y * 0.5 + (h as f32) * 0.866,
                            crate::world::depth(to_scene.y * 0.5) + 0.06,
                        ),
                        Visibility::Hidden,
                        SkillMissile {
                            start_scene: to_scene,
                            target_scene: to_scene,
                            dir_vec: Vec2::new(0.0, 1.0),
                            height: h,
                            z_speed: 0,
                            z_acc: 0,
                            move_kind: 0,
                            motion: MissileMotion::Stationary,
                            delay: base_delay,
                            t: 0.0,
                            duration: 2.6,
                            loop_play: true,
                            interval: 1,
                            spr_path: st.spr_path.clone(),
                            end_spr: String::new(),
                            end_info: AnimInfo::default(),
                            end_snd: String::new(),
                            fly_skill_id: 0,
                            fly_interval: 1.0,
                            fly_timer: 1.0,
                            fly_emitted: 0,
                            end_skill_id: 0,
                            skill_level,
                            depth: depth + 1,
                        },
                    ));
                }
            }
        }
        // Skills with no flight sprite (e.g. 322->326 Phá Thiên Trảm 3-slash wall, 323->327 Truy Tinh 5-hit,
        // 249 Tiểu Lý Phi Đao) still show their full formation hit/vanish bursts cleanly!
        if !matches!(skill_id, 1 | 2 | 53) {
            let (burst_spr, burst_info, burst_snd) = if !def.collide_spr.is_empty() {
                (&def.collide_spr, def.collide_info, &def.collide_snd)
            } else {
                (&def.vanish_spr, def.vanish_info, &def.vanish_snd)
            };
            if !burst_spr.is_empty() {
                let burst_count = meta.effective_missile_count(skill_level).min(5);
                if burst_count > 1 && meta.missles_form == 0 {
                    let aim = {
                        let d = to_scene - from_scene;
                        if d.length_squared() > 1.0 { d.normalize() } else { Vec2::new(0.0, 1.0) }
                    };
                    let perp = rotate_iso(aim, std::f32::consts::FRAC_PI_2);
                    let perp_norm = if perp.length_squared() > 0.001 {
                        perp / (perp.x * perp.x + (perp.y * 0.5) * (perp.y * 0.5)).sqrt().max(0.001)
                    } else {
                        Vec2::new(1.0, 0.0)
                    };
                    for i in 0..burst_count {
                        let offset_idx = i as f32 - (burst_count as f32 - 1.0) * 0.5;
                        let pos = to_scene + perp_norm * (offset_idx * 26.0);
                        let snd = if i == 0 { burst_snd.as_str() } else { "" };
                        spawn_impact_burst_delayed(
                            commands,
                            files,
                            burst_spr,
                            burst_info,
                            snd,
                            pos,
                            def.height,
                            base_delay + i as f32 * 0.04,
                        );
                    }
                } else {
                    spawn_impact_burst_delayed(
                        commands,
                        files,
                        burst_spr,
                        burst_info,
                        burst_snd,
                        to_scene,
                        def.height,
                        base_delay,
                    );
                }
                if base_delay <= 0.0 {
                    audio.play_skill_sfx(burst_snd);
                }
            }
        }
        if end_skill_id > 0 && depth < 2 {
            spawn_skill_visuals(
                commands,
                files,
                skills,
                missles,
                states,
                audio,
                sex,
                end_skill_id,
                skill_level,
                to_scene,
                to_scene,
                base_delay,
                depth + 1,
            );
        }
        return;
    }

    if base_delay <= 0.0 {
        audio.play_skill_sfx(&def.fly_snd);
    }
    let count = meta.effective_missile_count(skill_level);
    let aim = {
        let d = to_scene - from_scene;
        if d.length_squared() > 1.0 {
            d
        } else {
            Vec2::new(0.0, 140.0)
        }
    };
    let aim_dist = aim.length().clamp(96.0, 440.0);
    let aim_unit = aim.normalize();
    let stationary = def.move_kind == 0 || (def.speed == 0 && def.move_kind != 3);
    let is_homing = def.move_kind == 5 || def.move_kind == 100;

    // Build authentic VLTK 1 missile trajectories: (start, target, delay, motion, duration_override).
    let mut trajectories: Vec<(Vec2, Vec2, f32, MissileMotion, Option<f32>)> = Vec::with_capacity(count);
    if def.move_kind == 3 {
        // Orbiting missile around target (e.g. 384 Bách Độc Xuyên Tâm)
        let orbit_n = count.max(1);
        for i in 0..orbit_n {
            let start_angle = std::f32::consts::TAU * (i as f32 / orbit_n as f32);
            let start_pt = to_scene + rotate_iso(Vec2::new(66.0, 0.0), start_angle);
            trajectories.push((
                start_pt,
                to_scene,
                0.0,
                MissileMotion::Orbit { radius: 66.0, start_angle },
                Some(1.05),
            ));
        }
    } else {
        match meta.missles_form {
            // 0: Parallel Wall — straight (328 Tam Nga Tề Tuyết 3 kiếm) OR homing converging wall
            //    (357 Phi Long Tại Thiên 4 rồng, 359 Thiên Hạ Vô Cẩu 3 bổng: fan wide then converge on target!)
            0 if count > 1 => {
                let perp = rotate_iso(aim_unit, std::f32::consts::FRAC_PI_2);
                let perp_norm = if perp.length_squared() > 0.001 {
                    perp / (perp.x * perp.x + (perp.y * 0.5) * (perp.y * 0.5)).sqrt().max(0.001)
                } else {
                    Vec2::new(1.0, 0.0)
                };
                if is_homing {
                    let mid1 = from_scene.lerp(to_scene, 0.36);
                    let mid2 = from_scene.lerp(to_scene, 0.74);
                    let dur = (aim_dist / ((def.speed.max(18) as f32) * GAME_FPS)).clamp(0.40, 0.78);
                    for i in 0..count {
                        let offset_idx = i as f32 - (count as f32 - 1.0) * 0.5;
                        let c1 = mid1 + perp_norm * (offset_idx * 68.0);
                        let c2 = mid2 + perp_norm * (offset_idx * 24.0);
                        trajectories.push((
                            from_scene,
                            to_scene,
                            0.0,
                            MissileMotion::CubicBezier { c1, c2 },
                            Some(dur),
                        ));
                    }
                } else {
                    for i in 0..count {
                        let offset_idx = i as f32 - (count as f32 - 1.0) * 0.5;
                        let off = perp_norm * (offset_idx * 30.0);
                        trajectories.push((
                            from_scene + off * 0.55,
                            to_scene + off,
                            0.0,
                            MissileMotion::Straight,
                            None,
                        ));
                    }
                }
            }
            // 1: Line Burst — staggered straight (50 Truy Tâm Tiễn, 368 Nhân Kiếm) OR homing converging fan (58 Thiên La Địa Võng!)
            1 if is_homing => {
                let n = count.max(3);
                let cone = 76.0_f32.to_radians();
                let dur = (aim_dist / ((def.speed.max(16) as f32) * GAME_FPS)).clamp(0.42, 0.78);
                for i in 0..n {
                    let frac = i as f32 / (n - 1).max(1) as f32;
                    let angle = -cone * 0.5 + cone * frac;
                    let c1 = from_scene + rotate_iso(aim_unit * (aim_dist * 0.52).max(110.0), angle);
                    let c2 = to_scene + rotate_iso(-aim_unit * (aim_dist * 0.25).max(48.0), -angle * 0.35);
                    trajectories.push((
                        from_scene,
                        to_scene,
                        0.0,
                        MissileMotion::CubicBezier { c1, c2 },
                        Some(dur),
                    ));
                }
            }
            1 if count > 1 => {
                let capped = count.min(6);
                for i in 0..capped {
                    trajectories.push((
                        from_scene,
                        to_scene,
                        i as f32 * 0.08,
                        MissileMotion::Straight,
                        None,
                    ));
                }
            }
            // 2: Fan Spread
            //    - MoveKind == 100 / 5 (342 Cửu Cung Phi Tinh, 341 Tán Hoa Tiêu): 5 stars fan out WIDE then CURVE INWARD & CONVERGE on target!
            //    - MoveKind == 1 (336 Băng Tung Vô Ảnh, 128 Kháng Long Hữu Hối): crisp straight fan
            2 if count > 1 => {
                if is_homing {
                    let cone = 92.0_f32.to_radians();
                    let dur = (aim_dist / ((def.speed.max(22) as f32) * GAME_FPS)).clamp(0.38, 0.72);
                    for i in 0..count {
                        let frac = i as f32 / (count - 1) as f32;
                        let angle = -cone * 0.5 + cone * frac;
                        let c1 = from_scene + rotate_iso(aim_unit * (aim_dist * 0.54).max(115.0), angle);
                        let c2 = to_scene + rotate_iso(-aim_unit * (aim_dist * 0.26).max(52.0), -angle * 0.4);
                        trajectories.push((
                            from_scene,
                            to_scene,
                            0.0,
                            MissileMotion::CubicBezier { c1, c2 },
                            Some(dur),
                        ));
                    }
                } else {
                    let n = count.min(8);
                    let cone = ((n.saturating_sub(1) as f32) * 12.0_f32.to_radians())
                        .min(64.0_f32.to_radians());
                    let fly_len = aim_dist.max(220.0);
                    for i in 0..n {
                        let frac = i as f32 / (n - 1) as f32;
                        let angle = -cone * 0.5 + cone * frac;
                        let ray = rotate_iso(aim_unit * fly_len, angle);
                        trajectories.push((
                            from_scene,
                            from_scene + ray,
                            0.0,
                            MissileMotion::Straight,
                            None,
                        ));
                    }
                }
            }
            // 3: 360° Circle
            //    - MoveKind == 5 (380->331 Phong Sương Toái Ảnh): 4 frost petals burst OUT from target then CURVE BACK & CONVERGE into target!
            //    - Skill 243 (82->243 Tứ Tượng Đồng Quy): 4 ice pillars rush INWARD from diamond ring into target!
            //    - Standard (301 Bạo Vũ Lê Hoa 8-way, 112 Bích Hải Triều Sinh 16-way): radiate outward in 360°
            3 => {
                let n = count.max(1);
                if def.move_kind == 5 {
                    // Authentic Phong Sương Toái Ảnh (380 -> 331): 4 frost beams shoot outward in petals, then curve inward & converge onto target!
                    let petal_r = 165.0;
                    for i in 0..n {
                        let angle = std::f32::consts::TAU * (i as f32 / n as f32)
                            + std::f32::consts::FRAC_PI_4;
                        let c1 = to_scene + rotate_iso(Vec2::new(petal_r, 0.0), angle - 0.55);
                        let c2 = to_scene + rotate_iso(Vec2::new(petal_r, 0.0), angle + 0.55);
                        trajectories.push((
                            to_scene,
                            to_scene,
                            0.0,
                            MissileMotion::CubicBezier { c1, c2 },
                            Some(0.68),
                        ));
                    }
                } else if skill_id == 243 {
                    // Authentic Tứ Tượng Đồng Quy (82 -> 243): 4 ice crystals converge inward onto target
                    for i in 0..n {
                        let angle = std::f32::consts::TAU * (i as f32 / n as f32);
                        let start = to_scene + rotate_iso(Vec2::new(96.0, 0.0), angle);
                        trajectories.push((start, to_scene, 0.0, MissileMotion::Straight, Some(0.42)));
                    }
                } else {
                    let origin = from_scene;
                    let radius = if stationary {
                        48.0
                    } else {
                        (def.speed.max(16) as f32 * def.life_time.clamp(8, 22) as f32 * 0.45)
                            .clamp(110.0, 210.0)
                    };
                    for i in 0..n {
                        let angle = std::f32::consts::TAU * (i as f32 / n as f32);
                        let ray = rotate_iso(Vec2::new(radius, 0.0), angle);
                        let start = if stationary { origin + ray } else { origin };
                        let motion = if stationary {
                            MissileMotion::Stationary
                        } else {
                            MissileMotion::Straight
                        };
                        trajectories.push((start, origin + ray, 0.0, motion, None));
                    }
                }
            }
            // 6: Target Zone / Rain Multi-Drop (302 Bạo Vũ core, 362 Meteor, 105 Vũ Đả Lê Hoa, 108 Mục Dã Lưu Tinh, 375 Lôi Động 4 bolts)
            6 if count > 1 => {
                for i in 0..count {
                    let pos = if i == 0 {
                        to_scene
                    } else {
                        let angle = std::f32::consts::TAU * ((i - 1) as f32 / (count - 1) as f32)
                            + 0.4;
                        to_scene + rotate_iso(Vec2::new(50.0, 0.0), angle)
                    };
                    let start = if stationary { pos } else { from_scene };
                    let motion = if stationary {
                        MissileMotion::Stationary
                    } else {
                        MissileMotion::Straight
                    };
                    trajectories.push((start, pos, i as f32 * 0.08, motion, None));
                }
            }
            // 7: Ground Trap / Self or Target Ring (303..351 traps, 363 fire field, 329 lotus)
            7 if count > 1 => {
                for i in 0..count {
                    let angle = std::f32::consts::TAU * (i as f32 / count as f32);
                    let pos = to_scene + rotate_iso(Vec2::new(42.0, 0.0), angle);
                    let start = if stationary { pos } else { from_scene };
                    let motion = if stationary {
                        MissileMotion::Stationary
                    } else {
                        MissileMotion::Straight
                    };
                    trajectories.push((start, pos, 0.0, motion, None));
                }
            }
            // 12 or other multi-missile special forms
            _ if count > 1 => {
                let cone = 26.0_f32.to_radians();
                for i in 0..count {
                    let frac = i as f32 / (count - 1) as f32;
                    let angle = -cone * 0.5 + cone * frac;
                    let ray = rotate_iso(aim_unit * aim_dist.max(140.0), angle);
                    trajectories.push((
                        from_scene,
                        from_scene + ray,
                        i as f32 * 0.06,
                        MissileMotion::Straight,
                        None,
                    ));
                }
            }
            // Single projectile or stationary zone
            _ => {
                let start = if stationary { to_scene } else { from_scene };
                let motion = if stationary {
                    MissileMotion::Stationary
                } else {
                    MissileMotion::Straight
                };
                trajectories.push((start, to_scene, 0.0, motion, None));
            }
        }
    }

    let fly_sid = meta.effective_fly_skill(skill_level);
    let fly_skill_id = if fly_sid > 0 && fly_sid != skill_id && depth < 2 {
        fly_sid
    } else {
        0
    };
    let fly_interval = if meta.fly_event_time > 0 {
        (meta.fly_event_time as f32 / GAME_FPS).clamp(0.18, 0.52)
    } else {
        0.45
    };

    let (end_spr, end_info, end_snd) = if stationary {
        if !def.vanish_spr.is_empty() {
            (def.vanish_spr.clone(), def.vanish_info, def.vanish_snd.clone())
        } else {
            (def.collide_spr.clone(), def.collide_info, def.collide_snd.clone())
        }
    } else if !def.collide_spr.is_empty() {
        (def.collide_spr.clone(), def.collide_info, def.collide_snd.clone())
    } else {
        (def.vanish_spr.clone(), def.vanish_info, def.vanish_snd.clone())
    };

    let fpd = if def.fly_info.total_frames > 0 {
        (def.fly_info.total_frames / def.fly_info.dirs.max(1)).max(1)
    } else {
        8
    };
    let interval = def.fly_info.interval.max(1);

    for (idx, (s_pos, t_pos, delay, motion, dur_override)) in trajectories.into_iter().enumerate() {
        let dir_vec = {
            let d = t_pos - s_pos;
            if d.length_squared() > 1.0 {
                d
            } else {
                aim
            }
        };
        let is_stat = matches!(motion, MissileMotion::Stationary);
        let is_sky_drop = def.height >= 200 && (def.z_speed < 0 || is_stat);
        let duration = if let Some(d_ov) = dur_override {
            d_ov
        } else if is_stat {
            if fly_skill_id > 0 {
                (def.life_time.clamp(24, 48) as f32 / GAME_FPS).clamp(1.1, 2.2)
            } else if is_sky_drop {
                (def.life_time.max(8) as f32 / GAME_FPS).clamp(0.45, 0.95)
            } else if meta.missles_form == 7 && def.life_time >= 54 {
                (def.life_time as f32 / GAME_FPS).clamp(1.4, 3.2)
            } else {
                let ticks = (fpd as u32 * interval).max(def.life_time.max(0) as u32).max(4);
                (ticks as f32 / GAME_FPS).clamp(0.28, 1.6)
            }
        } else {
            let speed_per_sec = (def.speed.max(12) as f32) * GAME_FPS;
            let seg_dist = s_pos.distance(t_pos).max(1.0);
            let min_dur = if def.move_kind == 7 { 0.34 } else { 0.14 };
            (seg_dist / speed_per_sec).clamp(min_dur, 0.85)
        };
        // Only the primary missile emits chained fly/end sub-skills so multi-missile skills don't explode quadratically.
        let emit_fly = if idx == 0 { fly_skill_id } else { 0 };
        let emit_end = if idx == 0 { end_skill_id } else { 0 };
        let init_h = def.height;
        commands.spawn((
            Sprite::default(),
            bevy::sprite::Anchor::TOP_LEFT,
            Transform::from_xyz(
                s_pos.x,
                -s_pos.y * 0.5 + (init_h as f32) * 0.866,
                crate::world::depth(s_pos.y * 0.5) + 0.05,
            ),
            Visibility::Hidden,
            SkillMissile {
                start_scene: s_pos,
                target_scene: t_pos,
                dir_vec,
                height: def.height,
                z_speed: def.z_speed,
                z_acc: def.z_acc,
                move_kind: def.move_kind,
                motion,
                delay: base_delay + delay,
                t: 0.0,
                duration,
                loop_play: def.loop_play
                    || (is_stat
                        && (fly_skill_id > 0 || (meta.missles_form == 7 && def.life_time >= 54))),
                interval,
                spr_path: def.fly_spr.clone(),
                end_spr: end_spr.clone(),
                end_info,
                end_snd: end_snd.clone(),
                fly_skill_id: emit_fly,
                fly_interval,
                fly_timer: 0.06,
                fly_emitted: 0,
                end_skill_id: emit_end,
                skill_level,
                depth,
            },
        ));
    }
}

pub fn tick_skill_missiles(
    mut commands: Commands,
    time: Res<Time>,
    files: Res<Files>,
    skills: Res<SkillCatalog>,
    missles: Res<MissleCatalog>,
    states: Res<StateGraphicCatalog>,
    stats: Res<PlayerStats>,
    audio: Res<Audio>,
    mut cache: ResMut<crate::AnimCache>,
    mut images: ResMut<Assets<Image>>,
    mut actions: ResMut<HudActions>,
    mut missiles: Query<(Entity, &mut Transform, &mut Sprite, &mut Visibility, &mut SkillMissile)>,
    mut bursts: Query<
        (Entity, &mut Transform, &mut Sprite, &mut Visibility, &mut ImpactBurst),
        Without<SkillMissile>,
    >,
) {
    for (skill_id, from_scene, to_scene) in actions.pending_missiles.drain(..) {
        let lv = stats.skill_level(skill_id);
        spawn_skill_visuals(
            &mut commands,
            &files,
            &skills,
            &missles,
            &states,
            &audio,
            stats.sex,
            skill_id,
            lv,
            from_scene,
            to_scene,
            0.0,
            0,
        );
    }

    for (skill_id, target_scene) in actions.pending_hit_impacts.drain(..) {
        let Some(def) = missles.for_skill(&skills, skill_id) else {
            continue;
        };
        if def.fly_spr.is_empty() && matches!(skill_id, 1 | 2 | 53) {
            let (spr, info, snd) = if !def.collide_spr.is_empty() {
                (&def.collide_spr, def.collide_info, &def.collide_snd)
            } else {
                (&def.vanish_spr, def.vanish_info, &def.vanish_snd)
            };
            if !spr.is_empty() {
                spawn_impact_burst(&mut commands, &files, spr, info, target_scene, def.height);
                audio.play_skill_sfx(snd);
            }
        }
    }

    let dt = time.delta_secs();
    let mut deferred_spawns: Vec<(u16, i32, Vec2, Vec2, u8)> = Vec::new();

    for (e, mut tf, mut sp, mut vis, mut m) in &mut missiles {
        if m.delay > 0.0 {
            m.delay -= dt;
            *vis = Visibility::Hidden;
            continue;
        }
        m.t += dt;
        let u = (m.t / m.duration).clamp(0.0, 1.0);
        let (scene_pos, face_dir) = match m.motion {
            MissileMotion::Stationary => (m.target_scene, m.dir_vec),
            MissileMotion::Straight => (m.start_scene.lerp(m.target_scene, u), m.dir_vec),
            MissileMotion::CubicBezier { c1, c2 } => {
                let (pos, tan) = eval_cubic_bezier(m.start_scene, c1, c2, m.target_scene, u);
                let dir = if tan.length_squared() > 0.01 { tan } else { m.dir_vec };
                (pos, dir)
            }
            MissileMotion::Orbit { radius, start_angle } => {
                let ang = start_angle + u * std::f32::consts::TAU * 1.5;
                let pos = m.target_scene + rotate_iso(Vec2::new(radius, 0.0), ang);
                let tan = rotate_iso(Vec2::new(0.0, 1.0), ang);
                (pos, tan)
            }
        };

        let is_sky_drop =
            m.height >= 200 && (m.z_speed < 0 || matches!(m.motion, MissileMotion::Stationary));
        let cur_height = if m.move_kind == 7 {
            // Parabolic lob (e.g. 45 Phích Lịch Đơn, M9 Zacc=40960 in VLOFFLINE)
            let boost = if m.z_acc > 10_000 { 1.15 } else { 1.0 };
            let arc = ((m.z_speed.abs() as f32 / 140.0) * boost).clamp(52.0, 108.0);
            m.height + (arc * 4.0 * u * (1.0 - u)).round() as i32
        } else if is_sky_drop {
            // Sky-drop falling meteor / ice rain (105 Vũ Đả Lê Hoa, 108 Mục Dã Lưu Tinh, 362 Thiên Ngoại Lưu Tinh)
            ((m.height as f32) * (1.0 - u) + 10.0 * u).round() as i32
        } else {
            m.height
        };

        if m.fly_skill_id > 0 && m.depth < 2 && m.fly_emitted < 3 {
            m.fly_timer -= dt;
            if m.fly_timer <= 0.0 {
                m.fly_emitted += 1;
                m.fly_timer = m.fly_interval;
                deferred_spawns.push((m.fly_skill_id, m.skill_level, scene_pos, m.target_scene, m.depth + 1));
            }
        }

        if let Some(spr) = files.spr(&m.spr_path) {
            let dirs = (spr.directions as usize).max(1);
            let fpd = (spr.frames.len() / dirs).max(1);
            let dir = dir_from_screen(face_dir.x, face_dir.y * 0.5, dirs);
            let frame_in_dir = if m.loop_play {
                ((m.t * GAME_FPS / m.interval.max(1) as f32) as usize) % fpd
            } else {
                ((u * fpd as f32) as usize).min(fpd - 1)
            };
            let frame_idx = dir * fpd + frame_in_dir;
            position_spr_effect(
                &files,
                &mut cache,
                &mut images,
                &m.spr_path,
                frame_idx,
                scene_pos,
                cur_height,
                0.05,
                &mut tf,
                &mut sp,
                &mut vis,
            );
            sp.color = Color::WHITE;
        }

        if u >= 1.0 {
            let end_spr = m.end_spr.clone();
            let end_info = m.end_info;
            let end_snd = m.end_snd.clone();
            let tp = m.target_scene;
            let end_h = if is_sky_drop { 10 } else { m.height };
            let end_sid = m.end_skill_id;
            let end_lv = m.skill_level;
            let next_depth = m.depth + 1;
            commands.entity(e).despawn();
            if !end_spr.is_empty() {
                spawn_impact_burst(&mut commands, &files, &end_spr, end_info, tp, end_h);
                audio.play_skill_sfx(&end_snd);
            }
            if end_sid > 0 && next_depth <= 2 {
                deferred_spawns.push((end_sid, end_lv, tp, tp, next_depth));
            }
        }
    }

    for (sid, slv, from_s, to_s, d) in deferred_spawns {
        spawn_skill_visuals(
            &mut commands,
            &files,
            &skills,
            &missles,
            &states,
            &audio,
            stats.sex,
            sid,
            slv,
            from_s,
            to_s,
            0.0,
            d,
        );
    }

    for (e, mut tf, mut sp, mut vis, mut b) in &mut bursts {
        if b.delay > 0.0 {
            b.delay -= dt;
            if b.delay <= 0.0 && !b.snd_path.is_empty() {
                audio.play_skill_sfx(&b.snd_path);
            }
            *vis = Visibility::Hidden;
            continue;
        }
        b.t += dt;
        let u = (b.t / b.duration).clamp(0.0, 1.0);
        if let Some(spr) = files.spr(&b.spr_path) {
            let dirs = (spr.directions as usize).max(1);
            let fpd = (spr.frames.len() / dirs).max(1);
            let frame_idx = ((u * fpd as f32) as usize).min(fpd - 1);
            position_spr_effect(
                &files,
                &mut cache,
                &mut images,
                &b.spr_path,
                frame_idx,
                b.scene_pos,
                b.height,
                0.06,
                &mut tf,
                &mut sp,
                &mut vis,
            );
            sp.color = Color::srgba(1.0, 1.0, 1.0, (1.0 - u * 0.2).clamp(0.0, 1.0));
        }
        if u >= 1.0 {
            commands.entity(e).despawn();
        }
    }
}

/// Render persistent VLTK 1 buff & aura overlays (`StateSpecialId` from `状态图形对照表.txt`)
/// following the player (Foot auras like Lưu Thủy / Mộng Điệp / La Hán Trận / Thất Tinh Trận / Vô Hình Cổ,
/// Body shields like Kim Chung Tráo / Hộ Thể Hàn Băng / Túy Điệp Cuồng Vũ,
/// Head buffs like Tọa Vọng Vô Ngã / Tĩnh Tâm Quyết / Thiên Ma Giải Thể).
#[allow(clippy::too_many_arguments)]
pub fn tick_player_buff_effects(
    mut commands: Commands,
    time: Res<Time>,
    files: Res<Files>,
    skills: Res<SkillCatalog>,
    states: Res<StateGraphicCatalog>,
    stats: Res<PlayerStats>,
    mut cache: ResMut<crate::AnimCache>,
    mut images: ResMut<Assets<Image>>,
    mut actions: ResMut<HudActions>,
    player_q: Query<Ref<crate::Player>>,
    mut last_right_aura: Local<Option<u16>>,
    mut effects: Query<(Entity, &mut Transform, &mut Sprite, &mut Visibility, &mut PlayerBuffEffect)>,
) {
    let Ok(player) = player_q.single() else {
        return;
    };
    // New player entity (game entered again after "Thoát game"): re-apply the aura.
    if player.is_added() {
        *last_right_aura = None;
    }

    // Authentic VLTK 1 behavior: selecting an Aura skill (`IsAura == 1`) onto the Right-Click slot
    // immediately activates its foot aura under the character, and switching away turns it off!
    let active_right_aura = stats.right_skill.filter(|sid| {
        skills
            .0
            .get(sid)
            .is_some_and(|m| m.is_aura && m.state_special_id > 0)
            && stats.skills.iter().any(|s| s.id == *sid && s.level >= 1)
    });
    if active_right_aura != *last_right_aura {
        *last_right_aura = active_right_aura;
        for (e, _, _, _, existing) in &effects {
            if existing.is_aura {
                commands.entity(e).despawn();
            }
        }
        if let Some(aid) = active_right_aura {
            actions.pending_buffs.push(aid);
        }
    }

    for sid in actions.pending_buffs.drain(..) {
        let Some(meta) = skills.0.get(&sid) else {
            continue;
        };
        if meta.state_special_id == 0 {
            continue;
        }
        let Some(st) = states.0.get(&meta.state_special_id) else {
            continue;
        };
        if files.spr(&st.spr_path).is_none() {
            continue;
        }
        for (e, _, _, _, existing) in &effects {
            if (meta.is_aura && existing.is_aura) || existing.skill_id == sid {
                commands.entity(e).despawn();
            }
        }
        let duration = if meta.is_aura { 180.0 } else { 35.0 };
        commands.spawn((
            Sprite::default(),
            bevy::sprite::Anchor::TOP_LEFT,
            Transform::from_xyz(player.pos.x, -player.pos.y * 0.5, crate::world::depth(player.pos.y * 0.5)),
            Visibility::Hidden,
            PlayerBuffEffect {
                skill_id: sid,
                is_aura: meta.is_aura,
                is_skill_state: false,
                layer: st.layer,
                spr_path: st.spr_path.clone(),
                t: 0.0,
                duration,
                fps: st.fps,
            },
        ));
    }

    // Sync persistent server-driven `AddSkillState` visuals (e.g. skill 441 Thiên Sơn Bảo Lộ -> StateSpecialId 67 `lucky.spr`).
    for active in &stats.skill_states {
        if active.remaining_secs <= 0.0 {
            continue;
        }
        let already = effects
            .iter()
            .any(|(_, _, _, _, b)| b.is_skill_state && b.skill_id == active.skill_id);
        if already {
            continue;
        }
        let Some(meta) = skills.0.get(&active.skill_id) else {
            continue;
        };
        if meta.state_special_id == 0 {
            continue;
        }
        let Some(st) = states.0.get(&meta.state_special_id) else {
            continue;
        };
        if files.spr(&st.spr_path).is_none() {
            continue;
        }
        commands.spawn((
            Sprite::default(),
            bevy::sprite::Anchor::TOP_LEFT,
            Transform::from_xyz(player.pos.x, -player.pos.y * 0.5, crate::world::depth(player.pos.y * 0.5)),
            Visibility::Hidden,
            PlayerBuffEffect {
                skill_id: active.skill_id,
                is_aura: false,
                is_skill_state: true,
                layer: st.layer,
                spr_path: st.spr_path.clone(),
                t: 0.0,
                duration: active.remaining_secs.max(1.0),
                fps: st.fps,
            },
        ));
    }

    let dt = time.delta_secs();
    let riding = stats.horse;
    let dead = stats.hp <= 0;
    for (e, mut tf, mut sp, mut vis, mut b) in &mut effects {
        b.t += dt;
        if b.is_skill_state {
            if let Some(st) = stats.skill_states.iter().find(|s| s.skill_id == b.skill_id && s.remaining_secs > 0.0) {
                b.duration = b.t + st.remaining_secs;
            } else {
                commands.entity(e).despawn();
                continue;
            }
        } else if b.is_aura {
            if active_right_aura != Some(b.skill_id) {
                commands.entity(e).despawn();
                continue;
            }
            b.duration = b.t + 10.0;
        }
        if dead || b.t >= b.duration {
            commands.entity(e).despawn();
            continue;
        }
        if let Some(spr) = files.spr(&b.spr_path) {
            let dirs = (spr.directions as usize).max(1);
            let fpd = (spr.frames.len() / dirs).max(1);
            let frame_idx = ((b.t * b.fps) as usize) % fpd;
            let (h, z_bias) = match b.layer {
                StateLayer::Foot => (0, -0.015),
                StateLayer::Body => (if riding { 34 } else { 22 }, 0.04),
                StateLayer::Head => (if riding { 74 } else { 58 }, 0.06),
            };
            position_spr_effect(
                &files,
                &mut cache,
                &mut images,
                &b.spr_path,
                frame_idx,
                player.pos,
                h,
                z_bias,
                &mut tf,
                &mut sp,
                &mut vis,
            );
            sp.color = Color::WHITE;
        }
    }
}

#[allow(dead_code)]
pub fn _keep_hud_action_import(_: HudBtnAction) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn dir_from_screen_maps_1_8_16_directions() {
        assert_eq!(dir_from_screen(1.0, -1.0, 1), 0);
        assert_eq!(dir_from_screen(0.0, 1.0, 8), 0);   // S
        assert_eq!(dir_from_screen(-1.0, 1.0, 8), 1);  // SW
        assert_eq!(dir_from_screen(-1.0, 0.0, 8), 2);  // W
        assert_eq!(dir_from_screen(-1.0, -1.0, 8), 3); // NW
        assert_eq!(dir_from_screen(0.0, -1.0, 8), 4);  // N
        assert_eq!(dir_from_screen(1.0, -1.0, 8), 5);  // NE
        assert_eq!(dir_from_screen(1.0, 0.0, 8), 6);   // E
        assert_eq!(dir_from_screen(1.0, 1.0, 8), 7);   // SE

        assert_eq!(dir_from_screen(0.0, 1.0, 16), 0);   // S
        assert_eq!(dir_from_screen(-1.0, 0.0, 16), 4);  // W
        assert_eq!(dir_from_screen(0.0, -1.0, 16), 8);  // N
        assert_eq!(dir_from_screen(1.0, 0.0, 16), 12);  // E
    }

    #[test]
    fn loads_skills_and_missles_from_client_tree() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = Files::scan(&root);
        let skills = SkillCatalog::load(&files);
        let missles = MissleCatalog::load(&files);

        // 53 (Đoản binh vật lý / đánh thường cận chiến) -> M63, không có fly_spr, hit ra 刀剑爆炸.spr
        let m53 = missles.for_skill(&skills, 53).expect("skill 53 missle");
        assert_eq!(m53.id, 63);
        assert!(m53.fly_spr.is_empty());
        assert!(m53.collide_spr.ends_with("刀剑爆炸.spr"), "got {}", m53.collide_spr);
        assert!(files.spr(&m53.collide_spr).is_some(), "missing {}", m53.collide_spr);
        assert!(skills.0[&53].cast_snd(0).is_empty(), "0 in ManCastSnd should clean to empty");

        // 2 (Đánh xa cơ bản) -> M65, 远程攻击.spr (16 hướng)
        let m2 = missles.for_skill(&skills, 2).expect("skill 2 missle");
        assert_eq!(m2.id, 65);
        assert!(m2.fly_spr.ends_with("远程攻击.spr"));
        assert_eq!(m2.fly_info.dirs, 16);
        assert!(files.spr(&m2.fly_spr).is_some());

        // 63 (Độc Sa Chưởng) -> M30, VLOFFLINE 16-dir flying poison orb 玄冥吸星.spr + hit burst bz_du1_爆炸.spr
        let m63 = missles.for_skill(&skills, 63).expect("skill 63 missle");
        assert_eq!(m63.id, 30);
        assert!(m63.fly_spr.ends_with("玄冥吸星.spr"), "got {}", m63.fly_spr);
        assert!(files.spr(&m63.fly_spr).is_some());
        assert!(m63.collide_spr.ends_with("bz_du1_爆炸.spr"));
        assert!(files.spr(&m63.collide_spr).is_some());

        // 65 (Huyết Đao Độc Sát) -> M31, wdu_02_大手印.spr + bz_du1_爆炸.spr
        let m65 = missles.for_skill(&skills, 65).expect("skill 65 missle");
        assert_eq!(m65.id, 31);
        assert!(m65.fly_spr.ends_with("wdu_02_大手印.spr"));
        assert!(m65.collide_spr.ends_with("bz_du1_爆炸.spr"));
        assert!(files.spr(&m65.fly_spr).is_some());
        assert!(files.spr(&m65.collide_spr).is_some());

        // 68 (U Minh Khô Lâu) -> M32, wdu_03_骷髅炸弹.spr (16 hướng) + bz_du2_爆炸.spr
        let m68 = missles.for_skill(&skills, 68).expect("skill 68 missle");
        assert_eq!(m68.id, 32);
        assert!(m68.fly_spr.ends_with("wdu_03_骷髅炸弹.spr"));
        assert_eq!(m68.fly_info.dirs, 16);
        assert!(m68.collide_spr.ends_with("bz_du2_爆炸.spr"));
        assert!(files.spr(&m68.fly_spr).is_some());
        assert!(files.spr(&m68.collide_spr).is_some());

        // 71 (Thiên Cương Địa Sát) -> M33, MoveKind=0 (tại chỗ), wdu_04_九阴白骨抓.spr + vanish wdu_04_九阴白骨抓消亡.spr
        let m71 = missles.for_skill(&skills, 71).expect("skill 71 missle");
        assert_eq!(m71.id, 33);
        assert_eq!(m71.move_kind, 0);
        assert!(m71.fly_spr.ends_with("wdu_04_九阴白骨抓.spr"));
        assert!(m71.vanish_spr.ends_with("wdu_04_九阴白骨抓消亡.spr"));
        assert!(files.spr(&m71.fly_spr).is_some());
        assert!(files.spr(&m71.vanish_spr).is_some());

        // 45, 80, 128, 135, 153
        let expected = [
            (45u16, "tm_03_霹雳弹.spr"),
            (80u16, "mag_em_01_飘雪穿云.spr"),
            (128u16, "mag_gb_05_亢龙有悔.spr"),
            (135u16, "mag_tr_01_残阳如雪.spr"),
            (153u16, "wd_01_怒雷指.spr"),
        ];
        for (sid, spr_tail) in expected {
            let m = missles.for_skill(&skills, sid).unwrap_or_else(|| panic!("missing missle for {sid}"));
            assert!(
                m.fly_spr.ends_with(spr_tail),
                "skill {sid}: expected *{spr_tail}, got {}",
                m.fly_spr
            );
            assert!(files.spr(&m.fly_spr).is_some(), "missing SPR {}", m.fly_spr);
        }
    }

    #[test]
    fn physical_world_map_layout_is_valid_and_non_overlapping() {
        for (wid, expected_name) in [
            (174, "Long Tuyền Thôn"),
            (179, "La Tiêu Sơn"),
            (193, "Vũ Di Sơn"),
            (195, "Nhạn Đãng Sơn"),
        ] {
            assert!(
                WORLD_MAP_NODES
                    .iter()
                    .any(|n| n.world_id == wid && n.name == expected_name),
                "{expected_name} ({wid}) missing from WORLD_MAP_NODES"
            );
        }
        let mut seen_ids = std::collections::HashSet::new();
        for n in WORLD_MAP_NODES {
            assert!(seen_ids.insert(n.world_id), "duplicate world_id {}", n.world_id);
        }
        let placed = resolve_world_map_layout(WORLD_MAP_NODES);
        for b in &placed {
            assert!(
                b.cx - b.w * 0.5 >= 0.0
                    && b.cx + b.w * 0.5 <= WORLD_MAP_CANVAS_W
                    && b.cy - b.h * 0.5 >= 0.0
                    && b.cy + b.h * 0.5 <= WORLD_MAP_CANVAS_H,
                "box {} out of canvas bounds",
                b.node.name
            );
        }
        for i in 0..placed.len() {
            for j in (i + 1)..placed.len() {
                let a = &placed[i];
                let b = &placed[j];
                let ox = (a.w + b.w) * 0.5 - (a.cx - b.cx).abs();
                let oy = (a.h + b.h) * 0.5 - (a.cy - b.cy).abs();
                assert!(
                    !(ox > 0.0 && oy > 0.0),
                    "overlap between {} and {} (ox={ox:.1}, oy={oy:.1})",
                    a.node.name,
                    b.node.name
                );
            }
        }
    }

    #[test]
    fn authentic_skill_formations_chains_and_weapon_limits_match_vltk1() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = Files::scan(&root);
        let skills = SkillCatalog::load(&files);
        let missles = MissleCatalog::load(&files);

        // Authentic weapon requirements (EqtLimit)
        assert_eq!(skills.0[&302].eqt_limit, 102, "Bạo Vũ Lê Hoa requires Nỏ (102)");
        assert_eq!(skills.0[&342].eqt_limit, 100, "Cửu Cung Phi Tinh requires Phi Tiêu (100)");
        assert_eq!(skills.0[&339].eqt_limit, 101, "Nhiếp Hồn Nguyệt Ảnh requires Phi Đao (101)");
        assert_eq!(skills.0[&249].eqt_limit, 101, "Tiểu Lý Phi Đao requires Phi Đao (101)");
        assert_eq!(skills.0[&318].eqt_limit, -1, "Đạt Ma Độ Giang requires Tay không (-1)");
        assert_eq!(skills.0[&45].eqt_limit, -2, "Phích Lịch Đơn accepts any weapon (-2)");
        assert!(skills.0[&302].check_weapon(102).is_ok());
        assert!(skills.0[&302].check_weapon(101).is_err());

        // Multi-stage skill chains & multi-missile formations (SHXT 2006 90x skills)
        assert_eq!(skills.0[&302].fly_skill_id, 301);
        assert_eq!(skills.0[&301].missles_form, 3);
        assert_eq!(skills.0[&301].child_skill_num, 8);
        assert_eq!(skills.0[&342].missles_form, 2);
        assert_eq!(skills.0[&342].child_skill_num, 5);
        assert_eq!(skills.0[&357].missles_form, 0);
        assert_eq!(skills.0[&357].child_skill_num, 3);
        assert_eq!(skills.0[&362].vanished_skill_id, 363);

        // Parabolic arc & sky-drop vertical physics + sub-missile SPR presence
        let m45 = missles.for_skill(&skills, 45).expect("M35");
        assert_eq!(m45.move_kind, 7);
        assert!(m45.z_speed > 0);
        let m362 = missles.for_skill(&skills, 362).expect("M171");
        assert!(m362.height >= 300 && m362.z_speed < 0);

        for sid in [301u16, 302, 329, 342, 357, 362, 363, 371] {
            let m = missles.for_skill(&skills, sid).unwrap_or_else(|| panic!("missing missle for {sid}"));
            assert!(
                files.spr(&m.fly_spr).is_some(),
                "missing fly SPR for skill {sid}: {}",
                m.fly_spr
            );
        }

        // Melee SkillStyle == 1 sub-skill indirection for Thiếu Lâm & Thiên Vương 90x
        for (sid, expect_mid) in [
            (318u16, 134u16),
            (322, 138),
            (323, 139),
            (324, 140),
            (325, 141),
        ] {
            let m = missles
                .for_skill(&skills, sid)
                .unwrap_or_else(|| panic!("missing melee sub-missle for skill {sid}"));
            assert_eq!(m.id, expect_mid, "skill {sid} should resolve to M{expect_mid}");
            let any_spr = (!m.fly_spr.is_empty() && files.spr(&m.fly_spr).is_some())
                || (!m.collide_spr.is_empty() && files.spr(&m.collide_spr).is_some());
            assert!(any_spr, "skill {sid} (M{expect_mid}) has no loadable fly/collide SPR");
        }

        // Converging Bézier curve math: Phong Sương Toái Ảnh petal loop & Cửu Cung Phi Tinh fan
        let target = Vec2::new(500.0, 500.0);
        let c1 = target + rotate_iso(Vec2::new(165.0, 0.0), 0.2);
        let c2 = target + rotate_iso(Vec2::new(165.0, 0.0), 1.3);
        let (p_start, _) = eval_cubic_bezier(target, c1, c2, target, 0.0);
        let (p_mid, _) = eval_cubic_bezier(target, c1, c2, target, 0.5);
        let (p_end, _) = eval_cubic_bezier(target, c1, c2, target, 1.0);
        assert!(p_start.distance(target) < 0.01);
        assert!(p_mid.distance(target) > 80.0, "petal should arc outward before converging");
        assert!(p_end.distance(target) < 0.01, "petal must converge back onto target");

        // Authentic 10x-120x converging trajectories
        assert_eq!(skills.0[&380].start_skill_id, 331, "Phong Sương Toái Ảnh -> 331");
        assert_eq!(skills.0[&331].missles_form, 3);
        assert_eq!(skills.0[&331].child_skill_num, 4);
        assert_eq!(missles.for_skill(&skills, 331).expect("M144").move_kind, 5);
        assert_eq!(skills.0[&82].start_skill_id, 243, "Tứ Tượng Đồng Quy -> 243");
        assert_eq!(skills.0[&243].child_skill_num, 4);
        assert_eq!(missles.for_skill(&skills, 342).expect("M152").move_kind, 100);
        assert_eq!(missles.for_skill(&skills, 341).expect("M151").move_kind, 100);
        assert_eq!(missles.for_skill(&skills, 58).expect("M67").move_kind, 5);
        assert_eq!(missles.for_skill(&skills, 357).expect("M166").move_kind, 5);
        assert_eq!(missles.for_skill(&skills, 359).expect("M168").move_kind, 5);

        // CollideEvent chains (Nhiếp Hồn Nguyệt Ảnh 339 -> 340 golden falling blade, traps, Thiên La, Huyền Âm, Lôi Động)
        for (sid, expect_colide, expect_mid) in [
            (339u16, 340u16, 150u16),
            (58, 227, 36),
            (303, 304, 128),
            (343, 344, 154),
            (345, 346, 156),
            (347, 348, 158),
            (349, 350, 160),
            (351, 352, 162),
            (355, 383, 204),
            (375, 387, 193),
        ] {
            assert_eq!(
                skills.0[&sid].colide_skill_id, expect_colide,
                "skill {sid} should chain CollideSkillId={expect_colide}"
            );
            let m = missles
                .for_skill(&skills, expect_colide)
                .unwrap_or_else(|| panic!("missing missle for collide skill {expect_colide}"));
            assert_eq!(m.id, expect_mid);
            assert!(
                files.spr(&m.fly_spr).is_some(),
                "missing collide sub-skill SPR for {expect_colide}: {}",
                m.fly_spr
            );
        }

        // Support / Buff / Aura StateGraphicCatalog (状态图形对照表.txt) across all 10 sects
        let states = StateGraphicCatalog::load(&files);
        assert!(states.0.len() >= 60, "expected full StateGraphicCatalog, got {}", states.0.len());
        for (sid, expect_state_id) in [
            (16u16, 45u16),  // La Hán Trận (Thiếu Lâm)
            (15, 52),        // Bất Động Minh Vương (Thiếu Lâm)
            (273, 53),       // Như Lai Thiên Diệp (Thiếu Lâm)
            (33, 46),        // Tĩnh Tâm Quyết (Thiên Vương)
            (42, 49),        // Kim Chung Tráo (Thiên Vương)
            (69, 6),         // Vô Hình Cổ (Ngũ Độc)
            (86, 39),        // Lưu Thủy (Nga Mi)
            (89, 40),        // Mộng Điệp (Nga Mi)
            (92, 41),        // Phật Tâm Từ Hữu (Nga Mi)
            (282, 55),       // Thanh Âm Phạn Xướng (Nga Mi)
            (332, 56),       // Phổ Độ Chúng Sinh (Nga Mi)
            (100, 31),       // Hộ Thể Hàn Băng (Thúy Yên)
            (109, 33),       // Tuyết Ảnh (Thúy Yên)
            (277, 57),       // Hoạt Bất Lưu Thủ (Cái Bang)
            (130, 43),       // Túy Điệp Cuồng Vũ (Cái Bang)
            (150, 30),       // Thiên Ma Giải Thể (Thiên Nhẫn)
            (157, 19),       // Tọa Vọng Vô Ngã (Võ Đang)
            (159, 20),       // Thất Tinh Trận (Võ Đang)
            (178, 16),       // Nhất Khí Tam Thanh (Côn Lôn)
        ] {
            let meta = skills.0.get(&sid).unwrap_or_else(|| panic!("missing support skill {sid}"));
            assert_eq!(meta.state_special_id, expect_state_id, "skill {sid} StateSpecialId");
            let st = states
                .0
                .get(&expect_state_id)
                .unwrap_or_else(|| panic!("missing StateGraphic {expect_state_id} for skill {sid}"));
            assert!(
                files.spr(&st.spr_path).is_some(),
                "missing buff/aura SPR for skill {sid} (state {expect_state_id}): {}",
                st.spr_path
            );
        }
        // PreCastSpr instant support skills (Sư Tử Hống 20)
        for sid in [20u16] {
            let pc = &skills.0[&sid].pre_cast_spr;
            assert!(!pc.is_empty() && files.spr(pc).is_some(), "missing PreCastSpr for {sid}: {pc}");
        }

        // Authentic VLTK 1 HorseLimit rules
        for no_horse_sid in [210u16, 339, 342, 357, 380, 328, 336, 362, 365, 375] {
            assert_eq!(skills.0[&no_horse_sid].horse_limit, 1, "skill {no_horse_sid} requires dismounted");
            assert!(skills.0[&no_horse_sid].check_horse(true).is_err());
            assert!(skills.0[&no_horse_sid].check_horse(false).is_ok());
        }
        for horse_ok_sid in [302u16, 58, 321, 322, 40, 355, 361] {
            assert_eq!(skills.0[&horse_ok_sid].horse_limit, 0, "skill {horse_ok_sid} works on horseback");
            assert!(skills.0[&horse_ok_sid].check_horse(true).is_ok());
        }

        // Authentic VLOFFLINE 9x hidden Lua collide chains + extracted SPR verification
        for (sid, lv, expect_sub, expect_mid) in [
            (336u16, 20, 382u16, 188u16), // Băng Tung Vô Ảnh -> Băng Tâm Tuyết Liên (冰心雪莲爆炸.spr)
            (357, 20, 389, 195),          // Phi Long Tại Thiên -> Long Chiến Vu Dã
            (368, 20, 162, 27),           // Nhân Kiếm Hợp Nhất -> Huyền Nhất Vô Tượng
            (372, 20, 373, 179),          // Ngạo Tuyết Tiêu Phong -> Khiếu Phong Tam Liên Kích (傲雪萧风.spr)
            (375, 20, 387, 193),          // Lôi Động Cửu Thiên -> 387
        ] {
            let sub = skills.0[&sid].effective_collide_skill(lv);
            assert_eq!(sub, expect_sub, "skill {sid} Lv.{lv} collide sub-skill");
            let m = missles.for_skill(&skills, sub).unwrap_or_else(|| panic!("missing missle for sub {sub}"));
            assert_eq!(m.id, expect_mid);
            let spr = if !m.fly_spr.is_empty() { &m.fly_spr } else { &m.collide_spr };
            assert!(files.spr(spr).is_some(), "missing SPR for VLOFFLINE sub-skill {sub}: {spr}");
        }

        // SHXT 2006 Melee_ManyAttack multi-hit combos & TimePerCast cooldowns & level scaling
        assert!(skills.0[&323].is_melee_many_attack() && skills.0[&323].child_skill_num == 5);
        assert_eq!(skills.0[&325].child_skill_num, 1);
        assert!(skills.0[&318].is_melee_many_attack() && skills.0[&318].child_skill_num == 2);
        assert!(skills.0[&35].is_melee_many_attack() && skills.0[&35].child_skill_num == 3);
        assert!(skills.0[&41].is_melee_many_attack() && skills.0[&41].child_skill_num == 4);
        assert_eq!(skills.0[&20].cooldown_secs(false), 0.0, "Sư Tử Hống TimePerCast=0 in SHXT 2006");
        assert!((skills.0[&40].cooldown_secs(false) - 1.5).abs() < 0.05, "Đoạn Hồn Thích 1.5s CD");
        assert_eq!(skills.0[&357].effective_missile_count(1), 1);
        assert_eq!(skills.0[&357].effective_missile_count(12), 2);
        assert_eq!(skills.0[&357].effective_missile_count(16), 3);
        assert_eq!(skills.0[&357].effective_missile_count(20), 4);
        assert_eq!(skills.0[&336].effective_missile_count(1), 1);
        assert_eq!(skills.0[&336].effective_missile_count(20), 5);
        // VLOFFLINE enemy-targeted curses (Bùa Ngũ Độc/Thiên Nhẫn/Côn Lôn) must NOT self-cast!
        for curse_sid in [20u16, 64, 67, 70, 72, 73, 90, 136, 137, 140, 143, 174, 175, 181] {
            assert!(!skills.0[&curse_sid].is_self_cast(), "curse {curse_sid} must target enemies");
        }
        // SHXT 2006 self/ally buffs & heals must self-cast
        for buff_sid in [15u16, 93, 171, 173, 178, 269, 277] {
            assert!(skills.0[&buff_sid].is_self_cast(), "buff {buff_sid} must self-cast");
        }
        // ClientWeaponSkill.txt basic attacks: 53 short melee, 1 long melee (Côn/Thương), 2 ranged (Ám khí)
        let mut st = PlayerStats::default();
        st.set_weapon_mode(false, false);
        assert_eq!(st.basic_skill_id(), 53);
        st.set_weapon_mode(false, true);
        assert_eq!(st.basic_skill_id(), 1);
        st.set_weapon_mode(true, false);
        assert_eq!(st.basic_skill_id(), 2);
    }
}
