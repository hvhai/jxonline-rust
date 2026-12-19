//! P0 Core Gameplay UI & Systems inspired by `VoLam_Client`:
//! 1. **Auto-Play (`UiAutoPlayNew` / `vt_auto_plus.ini` / `vt_quay_quai.ini`)**:
//!    Integrated auto-combat, ComboLife HP/MP potion drinker, periodic auto-buff,
//!    auto-loot filter, QuaiKet anti-stuck blacklist, return-to-anchor, and emergency TownPortal.
//! 2. **Rương Chứa Đồ (`UiStoreBox`, 60 slots + silver deposit/withdraw)** & **Thổ Địa Phù (`TownPortal`)**.
//! 3. **Dã Tẩu (`UiDaTau`, `Spr/datau/`)**: streak quest tracker & 5-reward selector.
//! 4. **Elite (Blue) & Boss Hoàng Kim (Gold) Ground Auras (`vongsangjackie*.spr`)**.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use jx_spr::Spr;

use crate::bitmap_font::BitmapText;
use crate::audio::{Audio, UiSound};
use crate::files::Files;
use crate::hud_ui::{load_icon, HudActions, PlayerStats, SkillCatalog};
use crate::item_hover::{put_down_cell, DropPreview, CELL_MOUSE_OVER};
use crate::inv_ui::{
    grid_used_cells, hoang_kim_border_glow, item_grid_pos, ClientItem,
    HeldItem, HeldOrigin, InventoryState, BAG_GRID_H, BAG_GRID_W,
};
use crate::chat_ui::ChatState;
use crate::ui_manager::{UiLayer, UiLayoutMetrics, UiPointerState, UiSurface, UiSurfaceKind};

const PANEL_BG: Color = Color::srgba(0.08, 0.06, 0.04, 0.94);
const PANEL_BORDER: Color = Color::srgb(0.68, 0.54, 0.28);
const HEADER_BG: Color = Color::srgba(0.18, 0.12, 0.06, 0.96);
const BTN_BG: Color = Color::srgba(0.20, 0.15, 0.09, 0.95);
const BTN_ACTIVE: Color = Color::srgba(0.16, 0.44, 0.22, 0.96);
const BTN_GOLD: Color = Color::srgba(0.46, 0.34, 0.10, 0.96);
const BTN_DANGER: Color = Color::srgba(0.48, 0.14, 0.12, 0.96);
const TEXT_MAIN: Color = Color::srgb(0.95, 0.92, 0.84);
const TEXT_GOLD: Color = Color::srgb(1.0, 0.86, 0.32);
const TEXT_MUTED: Color = Color::srgb(0.72, 0.68, 0.60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickupFilter {
    All,
    GoldAndMoney,
    Off,
}

impl PickupFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::GoldAndMoney,
            Self::GoldAndMoney => Self::Off,
            Self::Off => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Tất cả",
            Self::GoldAndMoney => "Hoàng Kim & Tiền",
            Self::Off => "Tắt",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AutoPlayConfig {
    pub enabled: bool,
    pub settings_open: bool,
    pub radius: f32,
    pub hp_pct: i32,
    pub mp_pct: i32,
    pub auto_buff: bool,
    pub pickup: PickupFilter,
    pub return_to_anchor: bool,
    pub auto_portal: bool,
    pub anchor: Option<Vec2>,
    pub potion_cd: f32,
    pub buff_cd: f32,
    pub pickup_cd: f32,
    pub stuck_target: Option<u32>,
    pub stuck_hp: i32,
    pub stuck_t: f32,
    pub blacklist: HashMap<u32, f32>,
    pub warned_safe_zone: bool,
}

impl Default for AutoPlayConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            settings_open: false,
            radius: 750.0,
            hp_pct: 65,
            mp_pct: 40,
            auto_buff: true,
            pickup: PickupFilter::All,
            return_to_anchor: true,
            auto_portal: false,
            anchor: None,
            potion_cd: 0.0,
            buff_cd: 0.0,
            pickup_cd: 0.0,
            stuck_target: None,
            stuck_hp: 0,
            stuck_t: 0.0,
            blacklist: HashMap::new(),
            warned_safe_zone: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DaTauState {
    pub open: bool,
    pub streak: i32,
    pub kind: i32,
    pub target: i32,
    pub need: i32,
    pub done: i32,
    pub reward_ready: bool,
}

impl DaTauState {
    pub fn quest_desc(&self) -> String {
        match self.kind {
            0 => "Chưa nhận nhiệm vụ. Bấm [Nhận Nhiệm Vụ] để bắt đầu chuỗi Dã Tẩu!".to_string(),
            1 => format!(
                "Luyện công diệt quái: Tiêu diệt {} quái vật bất kỳ (Tiến độ: {}/{})",
                self.need, self.done, self.need
            ),
            2 => format!(
                "Đóng góp ngân lượng: Nộp {} lượng bạc cho Dã Tẩu",
                self.need
            ),
            3 => format!(
                "Thăm dò giang hồ: Đi Xa Phu tới bản đồ số {} ({})",
                self.target,
                if self.done >= 1 { "Đã đến!" } else { "Chưa đến" }
            ),
            _ => "Nhiệm vụ Dã Tẩu".to_string(),
        }
    }

    pub fn is_completable(&self, cash: i32) -> bool {
        if self.reward_ready || self.kind == 0 {
            return false;
        }
        match self.kind {
            2 => cash >= self.need,
            _ => self.done >= self.need && self.need > 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SplitPrompt {
    pub origin: HeldOrigin,
    pub uid: u32,
    pub name: String,
    pub max_qty: u16,
    pub input: String,
}

#[derive(Resource, Default)]
pub struct P0State {
    pub auto: AutoPlayConfig,
    pub box_open: bool,
    pub box_active_tab: u8,
    pub store_cash: i32,
    pub cash_input: String,
    pub cash_focused: bool,
    pub box_items: Vec<ClientItem>,
    pub incoming_box: Vec<ClientItem>,
    pub hovered_box_cell: Option<(u8, u8)>,
    pub hovered_box_uid: Option<u32>,
    pub split: Option<SplitPrompt>,
    pub datau: DaTauState,
    pub ui_dirty: bool,
    pub bar_sig: (bool, bool),
}

impl P0State {
    pub fn blocks_keyboard(&self) -> bool {
        (self.box_open && self.cash_focused) || self.split.is_some()
    }

    pub fn any_modal_open(&self) -> bool {
        self.auto.settings_open || self.box_open || self.datau.open || self.split.is_some()
    }

    pub fn close_modals(&mut self) {
        self.auto.settings_open = false;
        self.box_open = false;
        self.cash_focused = false;
        self.cash_input.clear();
        self.hovered_box_cell = None;
        self.hovered_box_uid = None;
        self.split = None;
        self.datau.open = false;
        self.ui_dirty = true;
    }

    pub fn handle_server_line(&mut self, msg: &str) -> bool {
        if msg == "box_open" {
            self.box_open = true;
            self.incoming_box.clear();
            self.ui_dirty = true;
            return true;
        }
        if let Some(rest) = msg.strip_prefix("box_cash ") {
            if let Ok(v) = rest.trim().parse::<i32>() {
                self.store_cash = v.max(0);
                self.ui_dirty = true;
            }
            return true;
        }
        if let Some(rest) = msg.strip_prefix("box_item ") {
            let fields: Vec<&str> = rest.split_whitespace().collect();
            if let Some(it) = ClientItem::parse_fields(&fields) {
                self.incoming_box.push(it);
            }
            return true;
        }
        if msg == "box_end" {
            self.box_items = std::mem::take(&mut self.incoming_box);
            self.ui_dirty = true;
            return true;
        }
        if msg == "datau_open" {
            self.datau.open = true;
            self.ui_dirty = true;
            return true;
        }
        if let Some(rest) = msg.strip_prefix("datau ") {
            let nums: Vec<i32> = rest.split_whitespace().filter_map(|s| s.parse().ok()).collect();
            if nums.len() >= 6 {
                self.datau.streak = nums[0];
                self.datau.kind = nums[1];
                self.datau.target = nums[2];
                self.datau.need = nums[3];
                self.datau.done = nums[4];
                self.datau.reward_ready = nums[5] != 0;
                self.ui_dirty = true;
            }
            return true;
        }
        false
    }
}

/// Animated ground aura sprite attached to `KNpcGold` (`elite >= 1`) monsters.
#[derive(Component)]
pub struct NpcEliteAura {
    pub npc_id: u32,
    pub elite: u8,
    pub t: f32,
}

#[derive(Resource, Default)]
pub struct EliteAuraAssets {
    pub loaded: bool,
    pub frames: Vec<(Handle<Image>, Vec2)>,
}

fn decode_spr_frames(
    spr: &Arc<Spr>,
    images: &mut Assets<Image>,
) -> Vec<(Handle<Image>, Vec2)> {
    let mut out = Vec::with_capacity(spr.frames.len());
    for i in 0..spr.frames.len() {
        let Some(f) = spr.frame(i) else { continue };
        if f.width == 0 || f.height == 0 {
            continue;
        }
        let img = Image::new(
            bevy::render::render_resource::Extent3d {
                width: f.width as u32,
                height: f.height as u32,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            f.rgba.clone(),
            bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        );
        out.push((images.add(img), Vec2::new(f.width as f32, f.height as f32)));
    }
    out
}

pub fn ensure_elite_aura_assets(
    files: &Files,
    images: &mut Assets<Image>,
    assets: &mut EliteAuraAssets,
) {
    if assets.loaded {
        return;
    }
    assets.loaded = true;
    for path in [
        r"\spr\vongsangjackie1_15frame.spr",
        r"\spr\vongsangjackie2_20frame.spr",
        r"\spr\vongsangjackie9_10frame.spr",
        r"\spr\vongsangjackie15_10frame.spr",
        r"\spr\vongsangjackie10_10frame.spr",
        r"\spr\vongsangjackie12_15frame.spr",
        crate::GOLDEN_HALO_SPR,
    ] {
        if let Some(spr) = files.spr(path) {
            let frames = decode_spr_frames(&spr, images);
            if !frames.is_empty() {
                assets.frames = frames;
                break;
            }
        }
    }
}

pub fn animate_elite_auras(
    time: Res<Time>,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut assets: ResMut<EliteAuraAssets>,
    npcs_q: Query<&crate::NpcMark>,
    mut q: Query<(&mut NpcEliteAura, &mut Sprite, &mut Transform, &mut Visibility)>,
) {
    if q.is_empty() {
        return;
    }
    ensure_elite_aura_assets(&files, &mut images, &mut assets);
    let dt = time.delta_secs();
    for (mut aura, mut sp, mut tf, mut vis) in &mut q {
        let alive = npcs_q
            .iter()
            .find(|n| n.id == aura.npc_id)
            .is_some_and(|n| n.action != crate::npcres::NpcAction::Dead);
        if !alive {
            *vis = Visibility::Hidden;
            continue;
        }
        *vis = Visibility::Inherited;
        aura.t += dt;
        let frames = &assets.frames;
        if !frames.is_empty() {
            let idx = ((aura.t * 11.0) as usize) % frames.len();
            let (ref h, _sz) = frames[idx];
            if sp.image != *h {
                sp.image = h.clone();
            }
            sp.color = Color::srgba(1.30, 1.10, 0.35, 0.90);
            sp.custom_size = None;
        } else {
            let pulse = 0.85 + 0.15 * (aura.t * 4.0).sin();
            sp.custom_size = Some(Vec2::new(64.0 * pulse, 32.0 * pulse));
            sp.color = Color::srgba(1.0, 0.82, 0.15, 0.42 * pulse);
            tf.scale = Vec3::ONE;
        }
    }
}

/// Detect gold/elite NPC (`1`) from `[Tinh Anh]` / `[Boss]` prefix; `0` for normal NPCs.
pub fn elite_rank_of(name: &str) -> u8 {
    if name.starts_with("[Boss]") || name.starts_with("[Tinh Anh]") {
        1
    } else {
        0
    }
}

// ============================================================================
// P0 Quick Action Bar + Interactive Panels (Auto-Play, Rương Chứa Đồ, Dã Tẩu)
// ============================================================================

#[derive(Component)]
pub struct P0BarRoot;

#[derive(Component)]
pub struct P0PanelRoot;

#[derive(Component)]
pub struct AutoSettingsPanelRoot;

#[derive(Component)]
pub struct StoreBoxPanelRoot;

#[derive(Component)]
pub struct DaTauPanelRoot;

#[derive(Component)]
pub struct StoreBoxCell(pub u8, pub u8);

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum P0Btn {
    ToggleAuto,
    OpenAutoSettings,
    CloseModals,
    // Auto settings
    AutoCycleRadius,
    AutoCycleHpPct,
    AutoCycleMpPct,
    AutoToggleBuff,
    AutoCyclePickup,
    AutoToggleReturn,
    AutoTogglePortal,
    // StoreBox
    BoxTab(u8),
    BoxCashInput,
    BoxDeposit,
    BoxWithdraw,
    BoxCell(u8, u8),
    BoxItem(u32),
    // Dã Tẩu
    DaTauAccept,
    DaTauComplete,
    DaTauCancel,
    DaTauReward(u8),
    // Split stack modal
    SplitStep(i32),
    SplitHalf,
    SplitConfirm,
    SplitCancel,
}

fn spawn_btn(
    parent: &mut ChildSpawnerCommands,
    label: impl Into<String>,
    action: P0Btn,
    bg: Color,
    text_color: Color,
    font_px: f32,
) {
    parent
        .spawn((
            action,
            Node {
                padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            BackgroundColor(bg),
            BorderColor::all(PANEL_BORDER),
        ))
        .with_children(|b| {
            b.spawn((
                BitmapText::label(label, font_px, text_color),
            ));
        });
}

pub fn rebuild_p0_bar(
    mut commands: Commands,
    mut p0: ResMut<P0State>,
    in_game: Query<(), With<crate::Player>>,
    existing: Query<Entity, With<P0BarRoot>>,
) {
    if in_game.is_empty() {
        for e in &existing {
            commands.entity(e).despawn();
        }
        return;
    }
    let sig = (p0.auto.enabled, p0.auto.settings_open);
    if !existing.is_empty() && p0.bar_sig == sig && !p0.ui_dirty {
        return;
    }
    p0.bar_sig = sig;
    for e in &existing {
        commands.entity(e).despawn();
    }

    let auto_bg = if p0.auto.enabled { BTN_ACTIVE } else { BTN_BG };
    let auto_lbl = if p0.auto.enabled {
        "[Z] Auto: BẬT"
    } else {
        "[Z] Auto: Tắt"
    };
    let cfg_bg = if p0.auto.settings_open { BTN_GOLD } else { BTN_BG };

    commands
        .spawn((
            P0BarRoot,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(21.0),
                left: Val::Px(6.0),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(4.0),
                padding: UiRect::axes(Val::Px(5.0), Val::Px(3.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.06, 0.05, 0.03, 0.86)),
            BorderColor::all(Color::srgba(0.62, 0.48, 0.24, 0.82)),
            GlobalZIndex(UiLayer::HUD_QUICKBAR),
            UiSurface::new(UiSurfaceKind::AutoBar, UiLayer::HUD_QUICKBAR),
        ))
        .with_children(|row| {
            spawn_btn(row, auto_lbl, P0Btn::ToggleAuto, auto_bg, TEXT_MAIN, 11.5);
            spawn_btn(row, "Cài đặt", P0Btn::OpenAutoSettings, cfg_bg, TEXT_GOLD, 11.5);
        });
}

const BOX_CELL_PX: f32 = 25.0;
const BOX_GAP_PX: f32 = 2.0;
const BOX_PAD_PX: f32 = 3.0;
pub const BOX_TABS: u8 = 3;
const BOX_GRID_W_PX: f32 =
    BAG_GRID_W as f32 * BOX_CELL_PX + (BAG_GRID_W - 1) as f32 * BOX_GAP_PX + BOX_PAD_PX * 2.0 + 2.0;
const BOX_GRID_H_PX: f32 =
    BAG_GRID_H as f32 * BOX_CELL_PX + (BAG_GRID_H - 1) as f32 * BOX_GAP_PX + BOX_PAD_PX * 2.0 + 2.0;

#[allow(clippy::too_many_arguments)]
fn spawn_storebox_grid(
    parent: &mut ChildSpawnerCommands,
    files: &Files,
    images: &mut Assets<Image>,
    icon_cache: &mut HashMap<String, Handle<Image>>,
    items: &[ClientItem],
    active_tab: u8,
    held: Option<HeldItem>,
) {
    parent
        .spawn((
            Node {
                width: Val::Px(BOX_GRID_W_PX),
                height: Val::Px(BOX_GRID_H_PX),
                position_type: PositionType::Relative,
                align_self: AlignSelf::Center,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.05, 0.05, 0.04, 0.95)),
            BorderColor::all(PANEL_BORDER),
        ))
        .with_children(|grid| {
            // 6x10 background cells (with StoreBoxCell for live green/red placement preview)
            for gy in 0..BAG_GRID_H {
                for gx in 0..BAG_GRID_W {
                    let left = BOX_PAD_PX + gx as f32 * (BOX_CELL_PX + BOX_GAP_PX);
                    let top = BOX_PAD_PX + gy as f32 * (BOX_CELL_PX + BOX_GAP_PX);
                    grid.spawn((
                        StoreBoxCell(gx as u8, gy as u8),
                        P0Btn::BoxCell(gx as u8, gy as u8),
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(left),
                            top: Val::Px(top),
                            width: Val::Px(BOX_CELL_PX),
                            height: Val::Px(BOX_CELL_PX),
                            border: UiRect::all(Val::Px(1.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.14, 0.13, 0.11, 0.92)),
                        BorderColor::all(Color::srgb(0.30, 0.25, 0.18)),
                    ));
                }
            }
            // Multi-cell item tiles
            for (idx, it) in items.iter().enumerate() {
                if it.grid_tab != active_tab {
                    continue;
                }
                let (gx, gy) = item_grid_pos(it, idx, BAG_GRID_W, BAG_GRID_H);
                let (w, h) = it.dims();
                let left = BOX_PAD_PX + gx as f32 * (BOX_CELL_PX + BOX_GAP_PX);
                let top = BOX_PAD_PX + gy as f32 * (BOX_CELL_PX + BOX_GAP_PX);
                let px_w = w as f32 * BOX_CELL_PX + (w.saturating_sub(1)) as f32 * BOX_GAP_PX;
                let px_h = h as f32 * BOX_CELL_PX + (h.saturating_sub(1)) as f32 * BOX_GAP_PX;
                let is_held = held
                    == Some(HeldItem {
                        origin: HeldOrigin::StoreBox,
                        uid: it.uid,
                    });
                // The carried item is on the mouse, not in its cells.
                if is_held {
                    continue;
                }
                let bg = box_item_fill(it);
                let border = if it.quality >= 2 {
                    Color::srgb(1.0, 0.84, 0.20)
                } else if it.quality > 0 {
                    Color::srgb(0.35, 0.72, 1.0)
                } else if it.genre == 0 {
                    Color::srgb(0.84, 0.84, 0.88)
                } else {
                    PANEL_BORDER
                };
                let icon_h = load_icon(files, images, icon_cache, &it.icon);
                let mut tile = grid.spawn((
                    P0Btn::BoxItem(it.uid),
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(left),
                        top: Val::Px(top),
                        width: Val::Px(px_w),
                        height: Val::Px(px_h),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.5)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(bg),
                    BorderColor::all(border),
                ));
                if it.has_border_glow() {
                    tile.insert(hoang_kim_border_glow());
                }
                tile.with_children(|tile| {
                    if let Some(handle) = icon_h {
                        tile.spawn((
                            ImageNode::new(handle),
                            Node {
                                width: Val::Px((px_w - 4.0).max(16.0)),
                                height: Val::Px((px_h - 4.0).max(16.0)),
                                ..default()
                            },
                        ));
                    } else {
                        let short: String = it.name.chars().take(4).collect();
                        tile.spawn((
                            BitmapText::label(short, 9.0, item_quality_color(it.quality)),
                        ));
                    }
                    if it.genre == 1 || it.genre == 5 || it.count > 1 {
                        tile.spawn((
                            BitmapText::label(format!("x{}", it.count), 9.0, Color::WHITE),
                            Node {
                                position_type: PositionType::Absolute,
                                right: Val::Px(1.0),
                                bottom: Val::Px(0.0),
                                ..default()
                            },
                        ));
                    }
                });
            }
        });
}

#[allow(clippy::too_many_arguments)]
pub fn rebuild_p0_panels(
    mut commands: Commands,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut icon_cache: Local<HashMap<String, Handle<Image>>>,
    stats: Res<PlayerStats>,
    inv: Res<InventoryState>,
    layout: Res<UiLayoutMetrics>,
    mut p0: ResMut<P0State>,
    in_game: Query<(), With<crate::Player>>,
    existing: Query<Entity, With<P0PanelRoot>>,
) {
    if in_game.is_empty() {
        for e in &existing {
            commands.entity(e).despawn();
        }
        return;
    }
    if !p0.ui_dirty {
        return;
    }
    p0.ui_dirty = false;
    for e in &existing {
        commands.entity(e).despawn();
    }

    if !p0.any_modal_open() {
        return;
    }

    // 1. Auto-Play Settings Panel (Left Dock)
    if p0.auto.settings_open {
        let a = p0.auto.clone();
        commands
            .spawn((
                P0PanelRoot,
                AutoSettingsPanelRoot,
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Px(layout.left_dock_top),
                    left: Val::Px(layout.left_dock_left),
                    width: Val::Px(370.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(7.0),
                    padding: UiRect::all(Val::Px(12.0)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..default()
                },
                BackgroundColor(PANEL_BG),
                BorderColor::all(PANEL_BORDER),
                GlobalZIndex(UiLayer::DOCK_LEFT),
                UiSurface::new(UiSurfaceKind::AutoSettingsPanel, UiLayer::DOCK_LEFT),
            ))
            .with_children(|col| {
                col.spawn((
                    Node {
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(HEADER_BG),
                ))
                .with_children(|h| {
                    h.spawn((
                        BitmapText::label("Cấu Hình Auto Luyện Công [Z]", 14.0, TEXT_GOLD),
                    ));
                    spawn_btn(h, "X", P0Btn::CloseModals, BTN_DANGER, TEXT_MAIN, 12.0);
                });

                let row_item = |parent: &mut ChildSpawnerCommands, label: &str, btn_lbl: String, act: P0Btn, active: bool| {
                    parent
                        .spawn(Node {
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            ..default()
                        })
                        .with_children(|r| {
                            r.spawn((
                                BitmapText::label(label, 12.5, TEXT_MAIN),
                            ));
                            spawn_btn(r, btn_lbl, act, if active { BTN_ACTIVE } else { BTN_BG }, TEXT_MAIN, 12.0);
                        });
                };

                row_item(col, "Trạng thái Auto:", if a.enabled { "ĐANG CHẠY".into() } else { "Đang tắt".into() }, P0Btn::ToggleAuto, a.enabled);
                row_item(col, "Bán kính đánh quanh bãi:", format!("{} px", a.radius as i32), P0Btn::AutoCycleRadius, false);
                row_item(col, "Tự bơm Sinh lực (Ô 1 & 3):", format!("< {}%", a.hp_pct), P0Btn::AutoCycleHpPct, true);
                row_item(col, "Tự bơm Nội lực (Ô 2):", format!("< {}%", a.mp_pct), P0Btn::AutoCycleMpPct, true);
                row_item(col, "Tự Buff phụ trợ (mỗi 24s):", if a.auto_buff { "Bật".into() } else { "Tắt".into() }, P0Btn::AutoToggleBuff, a.auto_buff);
                row_item(col, "Tự Nhặt vật phẩm & bạc:", a.pickup.label().into(), P0Btn::AutoCyclePickup, a.pickup != PickupFilter::Off);
                row_item(col, "Tự quay về tâm bãi:", if a.return_to_anchor { "Bật".into() } else { "Tắt".into() }, P0Btn::AutoToggleReturn, a.return_to_anchor);
                row_item(col, "Tự Thổ Địa Phù khi HP<18%:", if a.auto_portal { "Bật".into() } else { "Tắt".into() }, P0Btn::AutoTogglePortal, a.auto_portal);

                col.spawn((
                    BitmapText::label("Mẹo: Gán chiêu đánh vào ô Phải (chuột phải) hoặc F2–F8, bật [Z] ngoài thành để Auto tự đánh, tự buff, tự bơm thuốc & bỏ qua quái kẹt.", 11.0, TEXT_MUTED).wrapped(340.0),
                ));
            });
    }

    // 2. Rương Chứa Đồ Panel (3 tabs × 6×10 StoreBox grid docked left of InventoryPanel [I])
    if p0.box_open {
        let store_cash = p0.store_cash;
        let active_tab = p0.box_active_tab.min(BOX_TABS - 1);
        let box_items = p0.box_items.clone();
        let box_used = grid_used_cells(&box_items);
        let total_box_cells = BAG_GRID_W * BAG_GRID_H * BOX_TABS as usize;
        let held = inv.held;
        let held_label = inv.find_held_item(&box_items).map(|i| {
            let (w, h) = i.dims();
            format!("Đang cầm: {} ({w}×{h}) — Bấm ô trống để đặt", i.name)
        });
        commands
            .spawn((
                P0PanelRoot,
                StoreBoxPanelRoot,
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Px(layout.right_dock_top),
                    right: Val::Px(layout.storebox_right),
                    width: Val::Px(224.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    padding: UiRect::all(Val::Px(8.0)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..default()
                },
                BackgroundColor(PANEL_BG),
                BorderColor::all(PANEL_BORDER),
                GlobalZIndex(UiLayer::DOCK_RIGHT_AUX),
                UiSurface::new(UiSurfaceKind::StoreBoxPanel, UiLayer::DOCK_RIGHT_AUX),
            ))
            .with_children(|col| {
                col.spawn((
                    Node {
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(HEADER_BG),
                ))
                .with_children(|h| {
                    h.spawn((
                        BitmapText::label(format!("Rương T{} ({box_used}/{total_box_cells} ô)", active_tab + 1), 12.5, TEXT_GOLD),
                    ));
                    spawn_btn(h, "Đóng", P0Btn::CloseModals, BTN_DANGER, TEXT_MAIN, 11.0);
                });

                // 3 StoreBox tabs: Rương 1 / Rương 2 / Rương 3
                col.spawn(Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(4.0),
                    ..default()
                })
                .with_children(|trow| {
                    for (t_idx, t_lbl) in [(0u8, "Rương 1"), (1u8, "Rương 2"), (2u8, "Rương 3")] {
                        let is_sel = t_idx == active_tab;
                        spawn_btn(
                            trow,
                            t_lbl,
                            P0Btn::BoxTab(t_idx),
                            if is_sel { BTN_GOLD } else { BTN_BG },
                            if is_sel { TEXT_MAIN } else { TEXT_MUTED },
                            10.5,
                        );
                    }
                });

                // Cash row: display + single numeric input + Nạp / Rút
                col.spawn((
                    BitmapText::label(format!("Bạc Rương: {} lượng", store_cash), 11.0, TEXT_GOLD),
                ));
                let input_display = if p0.cash_input.is_empty() {
                    if p0.cash_focused {
                        "|".to_string()
                    } else {
                        "Nhập số bạc...".to_string()
                    }
                } else if p0.cash_focused {
                    format!("{}|", p0.cash_input)
                } else {
                    p0.cash_input.clone()
                };
                let input_border = if p0.cash_focused {
                    Color::srgb(1.0, 0.88, 0.30)
                } else {
                    PANEL_BORDER
                };
                let input_text_col = if p0.cash_input.is_empty() && !p0.cash_focused {
                    TEXT_MUTED
                } else {
                    TEXT_MAIN
                };
                col.spawn(Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(4.0),
                    ..default()
                })
                .with_children(|r| {
                    r.spawn((
                        P0Btn::BoxCashInput,
                        Node {
                            flex_grow: 1.0,
                            height: Val::Px(24.0),
                            padding: UiRect::axes(Val::Px(6.0), Val::Px(3.0)),
                            align_items: AlignItems::Center,
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.05, 0.04, 0.03, 0.96)),
                        BorderColor::all(input_border),
                    ))
                    .with_children(|inp| {
                        inp.spawn((
                            BitmapText::label(input_display, 11.0, input_text_col),
                        ));
                    });
                    spawn_btn(r, "Nạp", P0Btn::BoxDeposit, BTN_ACTIVE, TEXT_MAIN, 11.0);
                    spawn_btn(r, "Rút", P0Btn::BoxWithdraw, BTN_GOLD, TEXT_MAIN, 11.0);
                });

                // Active tab 6×10 StoreBox grid
                spawn_storebox_grid(
                    col,
                    &files,
                    &mut images,
                    &mut icon_cache,
                    &box_items,
                    active_tab,
                    held,
                );

                let hint_txt = held_label.unwrap_or_else(|| {
                    "Trái: Nhấc rồi bấm ô trống/ô Trang bị · Phải: Lấy nhanh".to_string()
                });
                col.spawn((
                    BitmapText::label(hint_txt, 10.0, if held.is_some() { Color::srgb(0.45, 0.96, 0.60) } else { TEXT_MUTED }).wrapped(200.0),
                ));
            });
    }

    // 3. Dã Tẩu Panel (UiDaTau + 5 Reward Buttons)
    if p0.datau.open {
        let dt = p0.datau.clone();
        let can_complete = dt.is_completable(stats.cash);
        commands
            .spawn((
                P0PanelRoot,
                DaTauPanelRoot,
                Node {
                    position_type: PositionType::Absolute,
                    top: Val::Px(layout.left_dock_top),
                    left: Val::Px(layout.left_dock_left),
                    width: Val::Px(430.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    padding: UiRect::all(Val::Px(14.0)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..default()
                },
                BackgroundColor(PANEL_BG),
                BorderColor::all(PANEL_BORDER),
                GlobalZIndex(UiLayer::DOCK_LEFT),
                UiSurface::new(UiSurfaceKind::DaTauPanel, UiLayer::DOCK_LEFT),
            ))
            .with_children(|col| {
                col.spawn((
                    Node {
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(HEADER_BG),
                ))
                .with_children(|h| {
                    h.spawn((
                        BitmapText::label(format!("Nhiệm Vụ Dã Tẩu — Chuỗi liên hoàn: {}", dt.streak), 14.0, TEXT_GOLD),
                    ));
                    spawn_btn(h, "X", P0Btn::CloseModals, BTN_DANGER, TEXT_MAIN, 12.0);
                });

                col.spawn((
                    BitmapText::label(dt.quest_desc(), 12.5, TEXT_MAIN).wrapped(400.0),
                ));

                if dt.reward_ready {
                    col.spawn((
                        BitmapText::label("Chúc mừng hoàn thành! Chọn 1 trong 5 phần thưởng Dã Tẩu:", 12.5, TEXT_GOLD),
                    ));
                    let next_streak = dt.streak + 1;
                    let equip_lbl = if next_streak % 5 == 0 {
                        "3. Trang Bị HOÀNG KIM (Mốc chuỗi 5!)"
                    } else {
                        "3. Trang Bị Xanh / Hoàng Kim"
                    };
                    spawn_btn(col, "1. Kinh Nghiệm Lớn (Exp)", P0Btn::DaTauReward(0), BTN_ACTIVE, TEXT_MAIN, 12.0);
                    spawn_btn(col, "2. Ngân Lượng Dồi Dào (Money)", P0Btn::DaTauReward(1), BTN_GOLD, TEXT_MAIN, 12.0);
                    spawn_btn(col, equip_lbl, P0Btn::DaTauReward(2), BTN_BG, Color::srgb(0.45, 0.85, 1.0), 12.0);
                    spawn_btn(col, "4. +2 Tiềm Năng & +3 Thổ Địa Phù", P0Btn::DaTauReward(3), BTN_BG, Color::srgb(0.86, 0.62, 1.0), 12.0);
                    spawn_btn(col, "5. Ngẫu Nhiên May Mắn (Lucky)", P0Btn::DaTauReward(4), BTN_DANGER, TEXT_GOLD, 12.0);
                } else {
                    col.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        column_gap: Val::Px(8.0),
                        ..default()
                    })
                    .with_children(|r| {
                        if dt.kind == 0 {
                            spawn_btn(r, "Nhận Nhiệm Vụ Mới", P0Btn::DaTauAccept, BTN_ACTIVE, TEXT_MAIN, 12.5);
                        } else {
                            if can_complete {
                                spawn_btn(r, "Hoàn Thành & Nhận Thưởng!", P0Btn::DaTauComplete, BTN_GOLD, TEXT_MAIN, 12.5);
                            }
                            spawn_btn(r, "Hủy Nhiệm Vụ", P0Btn::DaTauCancel, BTN_DANGER, TEXT_MAIN, 12.0);
                        }
                    });
                }

                col.spawn((
                    BitmapText::label("Mốc chuỗi 5, 10, 15... chắc chắn thưởng Trang bị Hoàng Kim khi chọn mục 3!", 11.0, TEXT_MUTED).wrapped(400.0),
                ));
            });
    }
    // 4. Tách Vật Phẩm Popup (Shift + Click chuột trái lên vật phẩm xếp chồng)
    if let Some(sp) = p0.split.clone() {
        let total = sp.max_qty.saturating_add(1);
        let display_val = if sp.input.is_empty() {
            "|".to_string()
        } else {
            format!("{}|", sp.input)
        };
        commands
            .spawn((
                P0PanelRoot,
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.48)),
                GlobalZIndex(UiLayer::MODAL_DIALOG - 1),
                UiSurface::new(UiSurfaceKind::SplitModal, UiLayer::MODAL_DIALOG - 1),
            ))
            .with_children(|root| {
                root.spawn((
                    Node {
                        width: Val::Px(310.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(8.0),
                        padding: UiRect::all(Val::Px(12.0)),
                        border: UiRect::all(Val::Px(1.5)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..default()
                    },
                    BackgroundColor(PANEL_BG),
                    BorderColor::all(PANEL_BORDER),
                ))
                .with_children(|col| {
                    col.spawn((
                        Node {
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(HEADER_BG),
                    ))
                    .with_children(|h| {
                        h.spawn((
                            BitmapText::label(format!("Tách: {}", sp.name), 13.0, TEXT_GOLD),
                        ));
                        spawn_btn(h, "X", P0Btn::SplitCancel, BTN_DANGER, TEXT_MAIN, 11.5);
                    });

                    col.spawn((
                        BitmapText::label(format!("Hiện có: x{total} · Nhập số lượng tách (1..={}):", sp.max_qty), 11.5, TEXT_MAIN),
                    ));

                    col.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(6.0),
                        ..default()
                    })
                    .with_children(|row| {
                        spawn_btn(row, "-", P0Btn::SplitStep(-1), BTN_BG, TEXT_MAIN, 12.0);
                        row.spawn((
                            Node {
                                flex_grow: 1.0,
                                height: Val::Px(26.0),
                                padding: UiRect::axes(Val::Px(8.0), Val::Px(3.0)),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(4.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.05, 0.04, 0.03, 0.96)),
                            BorderColor::all(PANEL_BORDER),
                        ))
                        .with_children(|inp| {
                            inp.spawn((
                                BitmapText::label(display_val, 13.0, TEXT_GOLD),
                            ));
                        });
                        spawn_btn(row, "+", P0Btn::SplitStep(1), BTN_BG, TEXT_MAIN, 12.0);
                        spawn_btn(row, "1/2", P0Btn::SplitHalf, BTN_BG, TEXT_GOLD, 11.0);
                    });

                    col.spawn(Node {
                        flex_direction: FlexDirection::Row,
                        justify_content: JustifyContent::FlexEnd,
                        column_gap: Val::Px(8.0),
                        ..default()
                    })
                    .with_children(|row| {
                        spawn_btn(row, "Tách [Enter]", P0Btn::SplitConfirm, BTN_ACTIVE, TEXT_MAIN, 11.5);
                        spawn_btn(row, "Hủy [Esc]", P0Btn::SplitCancel, BTN_DANGER, TEXT_MAIN, 11.5);
                    });
                });
            });
    }
}

fn item_quality_color(q: u8) -> Color {
    match q {
        2.. => Color::srgb(1.0, 0.86, 0.22),
        1 => Color::srgb(0.45, 0.82, 1.0),
        _ => TEXT_MAIN,
    }

}

fn box_item_fill(it: &ClientItem) -> Color {
    match (it.quality, it.genre) {
        (2.., _) => Color::srgba(0.30, 0.21, 0.03, 0.95),
        (1, _) => Color::srgba(0.11, 0.16, 0.26, 0.95),
        (_, 0) => Color::srgba(0.19, 0.19, 0.21, 0.94),
        _ => BTN_BG,
    }
}

/// Live gold/red multi-cell placement preview on StoreBox 6×10 cells while holding any item.
pub fn sync_storebox_grid_preview(
    p0: Res<P0State>,
    inv: Res<InventoryState>,
    mut cells_q: Query<(&StoreBoxCell, &mut BackgroundColor, &mut BorderColor)>,
    mut tiles_q: Query<(&P0Btn, &mut BackgroundColor), Without<StoreBoxCell>>,
) {
    if !p0.box_open {
        return;
    }
    let tab = p0.box_active_tab.min(BOX_TABS - 1);
    let held_preview = inv.find_held_item(&p0.box_items).zip(p0.hovered_box_cell).map(|(it, cell)| {
        let in_bag = inv.held.is_some_and(|h| h.origin == HeldOrigin::Bag);
        let from = in_bag.then_some((inv.bag.as_slice(), crate::inv_ui::BAG_TABS));
        DropPreview::new(it, (&p0.box_items, BOX_TABS), tab, cell, from)
    });
    for (cell, mut bg, mut border) in &mut cells_q {
        let over = held_preview.and_then(|p| p.color_over(cell.0 as usize, cell.1 as usize, 1, 1));
        bg.0 = over.unwrap_or(Color::srgba(0.14, 0.13, 0.11, 0.92));
        *border = BorderColor::all(Color::srgb(0.30, 0.25, 0.18));
    }
    for (btn, mut bg) in &mut tiles_q {
        let P0Btn::BoxItem(uid) = *btn else { continue };
        let Some((i, it)) = p0.box_items.iter().enumerate().find(|(_, it)| it.uid == uid) else { continue };
        let (x, y) = item_grid_pos(it, i, BAG_GRID_W, BAG_GRID_H);
        let (w, h) = it.dims();
        bg.0 = match held_preview.and_then(|p| p.color_over(x, y, w, h)) {
            Some(c) => c,
            None if p0.hovered_box_uid == Some(uid) => CELL_MOUSE_OVER,
            None => box_item_fill(it),
        };
    }
}

fn surface_for_p0_btn(btn: P0Btn, top: Option<UiSurfaceKind>) -> Option<UiSurfaceKind> {
    match btn {
        P0Btn::ToggleAuto | P0Btn::OpenAutoSettings => {
            // ToggleAuto appears both on AutoBar and inside AutoSettingsPanel.
            if btn == P0Btn::ToggleAuto && top == Some(UiSurfaceKind::AutoSettingsPanel) {
                Some(UiSurfaceKind::AutoSettingsPanel)
            } else {
                Some(UiSurfaceKind::AutoBar)
            }
        }
        P0Btn::CloseModals => match top {
            Some(UiSurfaceKind::AutoSettingsPanel)
            | Some(UiSurfaceKind::StoreBoxPanel)
            | Some(UiSurfaceKind::DaTauPanel) => top,
            _ => None,
        },
        P0Btn::AutoCycleRadius
        | P0Btn::AutoCycleHpPct
        | P0Btn::AutoCycleMpPct
        | P0Btn::AutoToggleBuff
        | P0Btn::AutoCyclePickup
        | P0Btn::AutoToggleReturn
        | P0Btn::AutoTogglePortal => Some(UiSurfaceKind::AutoSettingsPanel),
        P0Btn::BoxTab(_)
        | P0Btn::BoxCashInput
        | P0Btn::BoxDeposit
        | P0Btn::BoxWithdraw
        | P0Btn::BoxCell(_, _)
        | P0Btn::BoxItem(_) => Some(UiSurfaceKind::StoreBoxPanel),
        P0Btn::DaTauAccept
        | P0Btn::DaTauComplete
        | P0Btn::DaTauCancel
        | P0Btn::DaTauReward(_) => Some(UiSurfaceKind::DaTauPanel),
        P0Btn::SplitStep(_)
        | P0Btn::SplitHalf
        | P0Btn::SplitConfirm
        | P0Btn::SplitCancel => Some(UiSurfaceKind::SplitModal),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn handle_p0_buttons_and_keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut kb: MessageReader<KeyboardInput>,
    mouse: Res<ButtonInput<MouseButton>>,
    audio: Res<Audio>,
    mut p0: ResMut<P0State>,
    mut inv: ResMut<InventoryState>,
    mut chat: ResMut<ChatState>,
    mut ui_pointer: ResMut<UiPointerState>,
    net: Res<crate::Net>,
    player_q: Query<&crate::Player>,
    btn_q: Query<(&P0Btn, &ComputedNode, &UiGlobalTransform)>,
) {
    let Ok(player) = player_q.single() else {
        return;
    };

    if p0.split.is_some() {
        let mut confirm_split = false;
        for ev in kb.read() {
            if !ev.state.is_pressed() {
                continue;
            }
            match &ev.logical_key {
                Key::Enter => {
                    confirm_split = true;
                }
                Key::Backspace => {
                    if let Some(sp) = p0.split.as_mut() {
                        if sp.input.pop().is_some() {
                            p0.ui_dirty = true;
                        }
                    }
                }
                _ => {
                    if let (Some(t), Some(sp)) = (&ev.text, p0.split.as_mut()) {
                        let mut changed = false;
                        for ch in t.chars().filter(|c| c.is_ascii_digit()) {
                            if sp.input.len() < 2 {
                                if sp.input == "0" {
                                    sp.input.clear();
                                }
                                sp.input.push(ch);
                                changed = true;
                            }
                        }
                        if changed {
                            p0.ui_dirty = true;
                        }
                    }
                }
            }
        }
        if confirm_split {
            if let Some(sp) = p0.split.take() {
                let qty = sp.input.parse::<u16>().unwrap_or(0);
                if qty >= 1 && qty <= sp.max_qty {
                    let cmd = match sp.origin {
                        HeldOrigin::Bag => format!("bag_split {} {qty}", sp.uid),
                        HeldOrigin::StoreBox => format!("box_split {} {qty}", sp.uid),
                    };
                    let _ = net.tx.send(cmd);
                    audio.play_ui(UiSound::PickPutItem);
                } else {
                    chat.push_sys(&format!("Số lượng tách phải từ 1 đến {}!", sp.max_qty));
                    p0.split = Some(sp);
                }
                p0.ui_dirty = true;
            }
        }
    } else if p0.blocks_keyboard() {
        for ev in kb.read() {
            if !ev.state.is_pressed() {
                continue;
            }
            match &ev.logical_key {
                Key::Backspace => {
                    if p0.cash_input.pop().is_some() {
                        p0.ui_dirty = true;
                    }
                }
                _ => {
                    if let Some(t) = &ev.text {
                        let mut changed = false;
                        for ch in t.chars().filter(|c| c.is_ascii_digit()) {
                            if p0.cash_input.len() < 9 {
                                if p0.cash_input == "0" {
                                    p0.cash_input.clear();
                                }
                                p0.cash_input.push(ch);
                                changed = true;
                            }
                        }
                        if changed {
                            p0.ui_dirty = true;
                        }
                    }
                }
            }
        }
    } else {
        kb.clear();
    }

    // Hotkeys (disabled while typing in chat, StoreBox cash input, or when a modal is active)
    if !chat.typing && !p0.blocks_keyboard() && ui_pointer.active_modal.is_none() {
        if keys.just_pressed(KeyCode::KeyZ) {
            toggle_auto(&mut p0, player.pos, &mut chat);
        }
    }

    let Some(cursor) = ui_pointer.cursor_phys else {
        p0.hovered_box_cell = None;
        p0.hovered_box_uid = None;
        return;
    };

    // Track hovered buttons strictly within the top-most UiSurface under the cursor.
    let mut hovered_other: Option<(P0Btn, UiSurfaceKind)> = None;
    let mut hovered_item: Option<u32> = None;
    let mut hovered_cell: Option<(u8, u8)> = None;
    for (btn, node, gt) in &btn_q {
        let Some(surf) = surface_for_p0_btn(*btn, ui_pointer.top_surface) else {
            continue;
        };
        if !ui_pointer.allows(surf) {
            continue;
        }
        if node.size.x > 0.0 && node.contains_point(*gt, cursor) {
            match *btn {
                P0Btn::BoxItem(uid) => hovered_item = Some(uid),
                P0Btn::BoxCell(gx, gy) => hovered_cell = Some((gx, gy)),
                other => hovered_other = Some((other, surf)),
            }
        }
    }
    if p0.box_open && ui_pointer.allows(UiSurfaceKind::StoreBoxPanel) {
        p0.hovered_box_cell = hovered_cell;
        p0.hovered_box_uid = hovered_item;
    } else {
        p0.hovered_box_cell = None;
        p0.hovered_box_uid = None;
    }

    let left_click = mouse.just_released(MouseButton::Left);
    let right_click = mouse.just_released(MouseButton::Right);
    if (left_click || right_click)
        && p0.cash_focused
        && !matches!(
            hovered_other.map(|(b, _)| b),
            Some(P0Btn::BoxCashInput | P0Btn::BoxDeposit | P0Btn::BoxWithdraw)
        )
    {
        p0.cash_focused = false;
        p0.ui_dirty = true;
    }
    if (!left_click && !right_click) || inv.click_consumed {
        return;
    }

    if right_click {
        if p0.box_open && ui_pointer.allows_right(UiSurfaceKind::StoreBoxPanel) {
            if inv.held.is_some() {
                inv.held = None;
                p0.ui_dirty = true;
                ui_pointer.consume_right();
                audio.play_ui(UiSound::PickPutItem);
            } else if let Some(uid) = hovered_item {
                let _ = net.tx.send(format!("box_take {uid}"));
                ui_pointer.consume_right();
                audio.play_ui(UiSound::PickPutItem);
            }
        } else if inv.held.is_some() && !ui_pointer.right_consumed {
            inv.held = None;
            p0.ui_dirty = true;
            ui_pointer.consume_right();
            audio.play_ui(UiSound::PickPutItem);
        }
        return;
    }

    if let Some((btn, surf)) = hovered_other {
        if !ui_pointer.allows_left(surf) {
            return;
        }
        ui_pointer.consume_left();
        match btn {
            P0Btn::ToggleAuto => toggle_auto(&mut p0, player.pos, &mut chat),
            P0Btn::OpenAutoSettings => {
                p0.auto.settings_open = !p0.auto.settings_open;
                p0.ui_dirty = true;
            }
            P0Btn::CloseModals => {
                if surf == UiSurfaceKind::StoreBoxPanel && p0.box_open {
                    let _ = net.tx.send("box_close".into());
                    p0.box_open = false;
                    p0.cash_focused = false;
                    p0.cash_input.clear();
                    p0.hovered_box_cell = None;
                    p0.hovered_box_uid = None;
                    if inv.held.is_some_and(|h| h.origin == HeldOrigin::StoreBox) {
                        inv.held = None;
                    }
                } else if surf == UiSurfaceKind::AutoSettingsPanel {
                    p0.auto.settings_open = false;
                } else if surf == UiSurfaceKind::DaTauPanel {
                    p0.datau.open = false;
                }
                p0.ui_dirty = true;
            }
            P0Btn::AutoCycleRadius => {
                p0.auto.radius = match p0.auto.radius as i32 {
                    0..=500 => 750.0,
                    501..=900 => 1100.0,
                    _ => 450.0,
                };
                p0.ui_dirty = true;
            }
            P0Btn::AutoCycleHpPct => {
                p0.auto.hp_pct = match p0.auto.hp_pct {
                    0..=55 => 65,
                    56..=72 => 80,
                    _ => 50,
                };
                p0.ui_dirty = true;
            }
            P0Btn::AutoCycleMpPct => {
                p0.auto.mp_pct = match p0.auto.mp_pct {
                    0..=35 => 45,
                    36..=52 => 60,
                    _ => 30,
                };
                p0.ui_dirty = true;
            }
            P0Btn::AutoToggleBuff => {
                p0.auto.auto_buff = !p0.auto.auto_buff;
                p0.ui_dirty = true;
            }
            P0Btn::AutoCyclePickup => {
                p0.auto.pickup = p0.auto.pickup.next();
                p0.ui_dirty = true;
            }
            P0Btn::AutoToggleReturn => {
                p0.auto.return_to_anchor = !p0.auto.return_to_anchor;
                p0.ui_dirty = true;
            }
            P0Btn::AutoTogglePortal => {
                p0.auto.auto_portal = !p0.auto.auto_portal;
                p0.ui_dirty = true;
            }
            P0Btn::BoxTab(t_idx) => {
                p0.box_active_tab = t_idx.min(BOX_TABS - 1);
                p0.hovered_box_cell = None;
                p0.hovered_box_uid = None;
                p0.ui_dirty = true;
                audio.play_ui(UiSound::PickPutItem);
            }
            P0Btn::BoxCashInput => {
                p0.cash_focused = true;
                p0.ui_dirty = true;
            }
            P0Btn::BoxDeposit => {
                let amt = p0.cash_input.trim().parse::<i32>().unwrap_or(0);
                if amt > 0 {
                    let _ = net.tx.send(format!("box_deposit {amt}"));
                    p0.cash_input.clear();
                    p0.cash_focused = false;
                    p0.ui_dirty = true;
                } else {
                    p0.cash_focused = true;
                    p0.ui_dirty = true;
                    chat.push_sys("Vui lòng nhập số lượng bạc cần nạp vào Rương!");
                }
            }
            P0Btn::BoxWithdraw => {
                let amt = p0.cash_input.trim().parse::<i32>().unwrap_or(0);
                if amt > 0 {
                    let _ = net.tx.send(format!("box_withdraw {amt}"));
                    p0.cash_input.clear();
                    p0.cash_focused = false;
                    p0.ui_dirty = true;
                } else {
                    p0.cash_focused = true;
                    p0.ui_dirty = true;
                    chat.push_sys("Vui lòng nhập số lượng bạc cần rút từ Rương!");
                }
            }
            P0Btn::DaTauAccept => {
                let _ = net.tx.send("datau_accept".into());
            }
            P0Btn::DaTauComplete => {
                let _ = net.tx.send("datau_complete".into());
            }
            P0Btn::DaTauCancel => {
                let _ = net.tx.send("datau_cancel".into());
            }
            P0Btn::DaTauReward(choice) => {
                let _ = net.tx.send(format!("datau_reward {choice}"));
            }
            P0Btn::SplitStep(delta) => {
                if let Some(sp) = p0.split.as_mut() {
                    let cur = sp.input.parse::<i32>().unwrap_or(1);
                    let next = (cur + delta).clamp(1, sp.max_qty as i32);
                    sp.input = next.to_string();
                    p0.ui_dirty = true;
                }
            }
            P0Btn::SplitHalf => {
                if let Some(sp) = p0.split.as_mut() {
                    let total = sp.max_qty.saturating_add(1);
                    let half = (total / 2).clamp(1, sp.max_qty);
                    sp.input = half.to_string();
                    p0.ui_dirty = true;
                }
            }
            P0Btn::SplitConfirm => {
                if let Some(sp) = p0.split.take() {
                    let qty = sp.input.parse::<u16>().unwrap_or(0);
                    if qty >= 1 && qty <= sp.max_qty {
                        let cmd = match sp.origin {
                            HeldOrigin::Bag => format!("bag_split {} {qty}", sp.uid),
                            HeldOrigin::StoreBox => format!("box_split {} {qty}", sp.uid),
                        };
                        let _ = net.tx.send(cmd);
                        audio.play_ui(UiSound::PickPutItem);
                    } else {
                        chat.push_sys(&format!("Số lượng tách phải từ 1 đến {}!", sp.max_qty));
                        p0.split = Some(sp);
                    }
                    p0.ui_dirty = true;
                }
            }
            P0Btn::SplitCancel => {
                p0.split = None;
                p0.ui_dirty = true;
                audio.play_ui(UiSound::WndOpenClose);
            }
            P0Btn::BoxCell(_, _) | P0Btn::BoxItem(_) => {}
        }
        return;
    }

    if !p0.box_open || !ui_pointer.allows_left(UiSurfaceKind::StoreBoxPanel) {
        return;
    }

    if let Some(held) = inv.held {
        ui_pointer.consume_left();
        // Between the cells the item stays on the mouse.
        let Some(cell) = hovered_cell else { return };
        let (gx, gy) = inv.find_held_item(&p0.box_items).map_or(cell, |it| put_down_cell(it, cell));
        let dst_tab = p0.box_active_tab.min(BOX_TABS - 1);
        match held.origin {
            HeldOrigin::StoreBox => {
                let same_pos = p0
                    .box_items
                    .iter()
                    .find(|i| i.uid == held.uid)
                    .is_some_and(|i| i.grid_tab == dst_tab && i.grid_x == gx && i.grid_y == gy);
                if !same_pos {
                    let _ = net.tx.send(format!("box_move {} {dst_tab} {gx} {gy}", held.uid));
                }
            }
            HeldOrigin::Bag => {
                let _ = net.tx.send(format!("box_put {} {dst_tab} {gx} {gy}", held.uid));
            }
        }
        inv.held = None;
        p0.ui_dirty = true;
        audio.play_ui(UiSound::PickPutItem);
    } else if let Some(uid) = hovered_item {
        let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
        if shift {
            if let Some(it) = p0
                .box_items
                .iter()
                .find(|i| i.uid == uid && (i.genre == 1 || i.genre == 5) && i.count > 1)
            {
                let max_qty = it.count - 1;
                p0.split = Some(SplitPrompt {
                    origin: HeldOrigin::StoreBox,
                    uid,
                    name: it.name.clone(),
                    max_qty,
                    input: (it.count / 2).clamp(1, max_qty).to_string(),
                });
                p0.ui_dirty = true;
                ui_pointer.consume_left();
                audio.play_ui(UiSound::WndOpenClose);
                return;
            }
        }
        inv.held = Some(HeldItem {
            origin: HeldOrigin::StoreBox,
            uid,
        });
        p0.ui_dirty = true;
        audio.play_ui(UiSound::PickPutItem);
    }
}

fn toggle_auto(p0: &mut P0State, pos: Vec2, chat: &mut ChatState) {
    p0.auto.enabled = !p0.auto.enabled;
    p0.auto.warned_safe_zone = false;
    p0.auto.stuck_target = None;
    p0.auto.stuck_t = 0.0;
    p0.auto.blacklist.clear();
    if p0.auto.enabled {
        p0.auto.anchor = Some(pos);
        chat.push_sys(format!(
            "Auto Luyện Công: ĐÃ BẬT (bán kính {}px, bơm HP<{}%, MP<{}%). Bấm [Z] để tắt.",
            p0.auto.radius as i32, p0.auto.hp_pct, p0.auto.mp_pct
        ));
    } else {
        chat.push_sys("Auto Luyện Công: ĐÃ TẮT.");
    }
    p0.ui_dirty = true;
}

/// Core Auto-Play tick (runs inside `walk` or right before movement so player moves/attacks seamlessly).
pub fn tick_auto_play(
    time: Res<Time>,
    mut p0: ResMut<P0State>,
    stats: Res<PlayerStats>,
    dialog: Res<crate::dialog_ui::DialogState>,
    shop: Res<crate::jx_features::ShopState>,
    inv: Res<InventoryState>,
    catalog: Res<SkillCatalog>,
    loot: Res<crate::GroundLoot>,
    mut chat: ResMut<ChatState>,
    mut actions: ResMut<HudActions>,
    net: Res<crate::Net>,
    mut player_q: Query<&mut crate::Player>,
    npcs_q: Query<&crate::NpcMark>,
) {
    if !p0.auto.enabled || dialog.dead || dialog.open || p0.box_open || shop.open {
        return;
    }
    let Ok(mut p) = player_q.single_mut() else {
        return;
    };
    let dt = time.delta_secs().min(0.1);
    p0.auto.potion_cd = (p0.auto.potion_cd - dt).max(0.0);
    p0.auto.buff_cd = (p0.auto.buff_cd - dt).max(0.0);
    p0.auto.pickup_cd = (p0.auto.pickup_cd - dt).max(0.0);
    p0.auto.blacklist.retain(|_, ttl| {
        *ttl -= dt;
        *ttl > 0.0
    });

    // 1. ComboLife auto HP/MP potion drinker + emergency TownPortal
    let hp_pct = (stats.hp * 100) / stats.hp_max.max(1);
    let mp_pct = (stats.mp * 100) / stats.mp_max.max(1);
    if p0.auto.auto_portal && hp_pct > 0 && hp_pct <= 18 && stats.potions[0] == 0 && stats.potions[2] == 0 {
        p0.auto.enabled = false;
        let _ = net.tx.send("use_portal".into());
        chat.push_sys("Auto: Sinh lực nguy kịch & hết thuốc — tự dùng Thổ Địa Phù hồi thành!");
        p0.ui_dirty = true;
        return;
    }
    if p0.auto.potion_cd <= 0.0 {
        if hp_pct <= 35 && stats.potions[2] > 0 {
            let _ = net.tx.send("usepotion 3".into());
            p0.auto.potion_cd = 0.85;
        } else if hp_pct <= p0.auto.hp_pct && stats.potions[0] > 0 {
            let _ = net.tx.send("usepotion 1".into());
            p0.auto.potion_cd = 0.85;
        } else if mp_pct <= p0.auto.mp_pct && stats.potions[1] > 0 {
            let _ = net.tx.send("usepotion 2".into());
            p0.auto.potion_cd = 0.85;
        }
    }

    // 2. Periodic Auto-Buff (respects HorseLimit & EqtLimit)
    if p0.auto.auto_buff && p0.auto.buff_cd <= 0.0 && p.jump.is_none() {
        let weapon_code = inv.equipped_weapon_code();
        for sk in &stats.skills {
            if sk.level < 1 {
                continue;
            }
            let Some(meta) = catalog.0.get(&sk.id) else { continue };
            let is_buff = meta.skill_style == 2 || meta.is_aura;
            if is_buff
                && meta.check_horse(stats.horse).is_ok()
                && meta.check_weapon(weapon_code).is_ok()
            {
                actions.pending_buffs.push(sk.id);
                let _ = net.tx.send(format!("cast {}", sk.id));
                p0.auto.buff_cd = 24.0;
                break;
            }
        }
    }

    // 3. Auto-Pickup nearby drops (All / GoldAndMoney)
    if p0.auto.pickup != PickupFilter::Off && p.pickup_target.is_none() && p0.auto.pickup_cd <= 0.0 {
        let anchor = p0.auto.anchor.unwrap_or(p.pos);
        let best_drop = loot
            .positions
            .iter()
            .filter_map(|(&id, &pos)| {
                let d_anchor = pos.distance(anchor);
                if d_anchor > p0.auto.radius.max(550.0) {
                    return None;
                }
                let ok = match p0.auto.pickup {
                    PickupFilter::All => true,
                    PickupFilter::GoldAndMoney => {
                        loot.meta.get(&id).is_some_and(|&(is_money, q)| is_money || q >= 1)
                    }
                    PickupFilter::Off => false,
                };
                ok.then_some((id, pos.distance(p.pos)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((did, dist)) = best_drop {
            if dist <= 520.0 {
                p.pickup_target = Some(did);
                p.attack_target = None;
                p0.auto.pickup_cd = 0.6;
                return;
            }
        }
    }
    if p.pickup_target.is_some() {
        return;
    }

    // 4. Safe-zone check
    if stats.fight_state == 0 {
        if !p0.auto.warned_safe_zone {
            p0.auto.warned_safe_zone = true;
            chat.push_sys("Auto: Bạn đang trong khu an toàn — hãy ra ngoài thành hoặc đi Xa Phu tới bản đồ luyện công.");
        }
        return;
    }
    p0.auto.warned_safe_zone = false;

    // 5. Anti-stuck monitor (QuaiKet: if target HP doesn't change for 4.0s, blacklist for 12s)
    if let Some(cur_id) = p.attack_target {
        if let Some(npc) = npcs_q
            .iter()
            .find(|n| n.id == cur_id && n.kind == 0 && n.action != crate::npcres::NpcAction::Dead)
        {
            if p0.auto.stuck_target == Some(cur_id) && npc.hp == p0.auto.stuck_hp {
                p0.auto.stuck_t += dt;
                // VT120: if mob HP <= 10%, keep finishing it rather than blacklisting
                let mob_hp_pct = (npc.hp * 100) / npc.hp_max.max(1);
                if p0.auto.stuck_t >= 4.0 && mob_hp_pct > 10 {
                    p0.auto.blacklist.insert(cur_id, 12.0);
                    p.attack_target = None;
                    p0.auto.stuck_target = None;
                    p0.auto.stuck_t = 0.0;
                }
            } else {
                p0.auto.stuck_target = Some(cur_id);
                p0.auto.stuck_hp = npc.hp;
                p0.auto.stuck_t = 0.0;
            }
        } else {
            p.attack_target = None;
            p0.auto.stuck_target = None;
            p0.auto.stuck_t = 0.0;
        }
    }

    // 6. Pick best combat skill (prefer Right-click skill if valid for current weapon/horse, else F2..F8, else basic)
    let weapon_code = inv.equipped_weapon_code();
    let pick_skill = || -> u16 {
        let mut cands: Vec<u16> = Vec::new();
        if let Some(rs) = stats.right_skill {
            cands.push(rs);
        }
        for q in stats.quick_keys.iter().flatten() {
            cands.push(*q);
        }
        cands.push(stats.left_skill);
        for sid in cands {
            if matches!(sid, 210 | 710 | 40 | 713) {
                continue;
            }
            if let Some(meta) = catalog.0.get(&sid) {
                if meta.skill_style == 2 || meta.skill_style == 3 || meta.is_aura {
                    continue;
                }
                if meta.check_weapon(weapon_code).is_ok() && meta.check_horse(stats.horse).is_ok() {
                    return sid;
                }
            } else if matches!(sid, 1 | 2 | 53) {
                return sid;
            }
        }
        stats.basic_skill_id()
    };

    // 7. Acquire nearest alive monster within anchor radius (or return to anchor)
    let anchor = *p0.auto.anchor.get_or_insert(p.pos);
    if p.attack_target.is_none() {
        let radius = p0.auto.radius;
        let next_mob = npcs_q
            .iter()
            .filter(|n| {
                n.kind == 0
                    && n.action != crate::npcres::NpcAction::Dead
                    && !p0.auto.blacklist.contains_key(&n.id)
                    && n.render_pos.distance(anchor) <= radius
            })
            .min_by(|a, b| {
                // Prioritize already-injured monsters (<= 20% HP), then nearest
                let a_low = (a.hp * 100) / a.hp_max.max(1) <= 20;
                let b_low = (b.hp * 100) / b.hp_max.max(1) <= 20;
                b_low
                    .cmp(&a_low)
                    .then_with(|| a.render_pos.distance(p.pos).total_cmp(&b.render_pos.distance(p.pos)))
            })
            .map(|n| n.id);

        if let Some(nid) = next_mob {
            p.sitting = false;
            p.attack_target = Some(nid);
            p.attack_skill = pick_skill();
            p.talk_target = None;
        } else if p0.auto.return_to_anchor && p.pos.distance(anchor) > 180.0 && p.target.is_none() {
            p.sitting = false;
            p.target = Some(anchor);
        }
    }
}
