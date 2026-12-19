//! Centralized UI layer Z-order, Z-ordered pointer hit-testing, responsive dock layout,
//! mutual-exclusion rules, and unified top-most Escape handling.
//!
//! Every interactive UI root panel registers a [`UiSurface`] component with a layer from
//! [`UiLayer`]. At the start of each frame's UI input phase, [`resolve_ui_pointer`] computes
//! the single highest-layer surface under the cursor and writes it to [`UiPointerState`].
//! Individual UI modules only process hover/click when `ui_pointer.allows(kind)` is true,
//! eliminating click pass-through across overlapping surfaces (e.g. Inventory -> Minimap).

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use crate::audio::{Audio, UiSound};
use crate::dialog_ui::DialogState;
use crate::esc_menu::EscMenuState;
use crate::hud_ui::{InGameUiState, SkillsPanel, StatusPanel};
use crate::inv_ui::{HeldOrigin, InventoryPanel, InventoryState};
use crate::chat_ui::ChatState;
use crate::jx_features::{ShopState, WorldMapState};
use crate::minimap::MinimapState;
use crate::p0_ui::{AutoSettingsPanelRoot, DaTauPanelRoot, P0State, StoreBoxPanelRoot};
use crate::quest_ui::{QuestJournalState, QuestPanel};
use crate::{Form, Net};

/// Single source of truth for every `GlobalZIndex` in the client.
pub struct UiLayer;

impl UiLayer {
    pub const HUD_BASE: i32 = 10;
    pub const HUD_MINIMAP: i32 = 12;
    pub const HUD_CHAT: i32 = 14;
    pub const HUD_BOTTOM: i32 = 15;
    pub const HUD_QUICKBAR: i32 = 16;
    pub const DOCK_LEFT: i32 = 25;
    pub const DOCK_RIGHT: i32 = 26;
    pub const DOCK_RIGHT_AUX: i32 = 27;
    pub const POPUP: i32 = 35;
    pub const MODAL_MAP: i32 = 50;
    pub const MODAL_SHOP: i32 = 52;
    pub const MODAL_DIALOG: i32 = 60;
    pub const MODAL_DEATH: i32 = 70;
    pub const MODAL_ESC: i32 = 80;
    pub const MODAL_OPTIONS: i32 = 82;
    pub const CARRIED_ITEM: i32 = 89;
    pub const TOOLTIP: i32 = 90;
    pub const CHAR_SELECT: i32 = 100;
}

/// Logical identity of each interactive UI surface.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum UiSurfaceKind {
    TopHud,
    Minimap,
    Chat,
    BottomHud,
    AutoBar,
    StatusPanel,
    QuestPanel,
    AutoSettingsPanel,
    DaTauPanel,
    InventoryPanel,
    SkillsPanel,
    StoreBoxPanel,
    SkillPicker,
    WorldMapModal,
    ShopModal,
    SplitModal,
    DialogModal,
    DeathModal,
    EscMenu,
    TeamMenu,
    TeamInvite,
    TeamPanel,
}

/// Marker component placed on every interactive / pointer-blocking UI root panel.
#[derive(Component, Clone, Copy, Debug)]
pub struct UiSurface {
    pub kind: UiSurfaceKind,
    pub layer: i32,
}

impl UiSurface {
    pub const fn new(kind: UiSurfaceKind, layer: i32) -> Self {
        Self { kind, layer }
    }
}

/// Per-frame pointer occlusion state computed once before all UI and world input systems.
#[derive(Resource, Default, Debug)]
pub struct UiPointerState {
    pub cursor_phys: Option<Vec2>,
    pub cursor_logical: Option<Vec2>,
    pub top_surface: Option<UiSurfaceKind>,
    pub active_modal: Option<UiSurfaceKind>,
    pub pointer_over_ui: bool,
    pub left_consumed: bool,
    pub right_consumed: bool,
}

/// Ignores the mouse click that began before a modal opened.
///
/// Original `KUiMsgSel` activates a dialog row on `WM_LBUTTONDOWN`, and
/// `KWndButton` fires only when down and up land on the same control. A click
/// that started on the world therefore cannot select a row or press a shop
/// button on the window that appears before the button is released.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeldClickGuard {
    wait_for_release: bool,
}

impl HeldClickGuard {
    pub fn on_open(&mut self, mouse_pressed: bool) {
        self.wait_for_release = mouse_pressed;
    }

    pub fn on_close(&mut self) {
        self.wait_for_release = false;
    }

    /// Returns `false` while the opening click is still held or being released.
    pub fn allow_click(&mut self, pressed: bool, just_released: bool) -> bool {
        if self.wait_for_release {
            if just_released || !pressed {
                self.wait_for_release = false;
            }
            return false;
        }
        true
    }
}

impl UiPointerState {
    /// Returns `true` iff `kind` is the top-most surface currently under the pointer.
    #[inline]
    pub fn allows(&self, kind: UiSurfaceKind) -> bool {
        self.top_surface == Some(kind)
    }

    /// Returns `true` iff `kind` is top-most and the frame's left click has not been consumed.
    #[inline]
    pub fn allows_left(&self, kind: UiSurfaceKind) -> bool {
        !self.left_consumed && self.allows(kind)
    }

    /// Returns `true` iff `kind` is top-most and the frame's right click has not been consumed.
    #[inline]
    pub fn allows_right(&self, kind: UiSurfaceKind) -> bool {
        !self.right_consumed && self.allows(kind)
    }

    /// Another window is under the pointer, over the messages of the chat.
    pub fn covers_chat(&self) -> bool {
        !matches!(self.top_surface, None | Some(UiSurfaceKind::Chat))
    }

    #[inline]
    pub fn consume_left(&mut self) {
        self.left_consumed = true;
    }

    #[inline]
    pub fn consume_right(&mut self) {
        self.right_consumed = true;
    }
}

/// Standard panel widths used by responsive layout math.
pub const MINIMAP_STRIP_W: f32 = 190.0; // 4px margin + 182px card + 4px pad
pub const MINIMAP_GAP: f32 = 8.0;
pub const INV_PANEL_W: f32 = crate::bag_layout::MAIN_W * crate::bag_layout::SCALE;
pub const INV_PANEL_H: f32 = crate::bag_layout::MAIN_H * crate::bag_layout::SCALE;
pub const SKILLS_PANEL_W: f32 = 244.0;
pub const STOREBOX_PANEL_W: f32 = 224.0;
pub const PANEL_GAP: f32 = 8.0;
pub const LEFT_DOCK_LEFT: f32 = 8.0;
pub const LEFT_DOCK_TOP: f32 = 54.0;
pub const RIGHT_DOCK_TOP: f32 = 46.0;
/// Height of the painted bottom bar, up to the top of the skill boxes.
pub const BOTTOM_HUD_H: f32 = 92.0;

/// Computed non-overlapping layout coordinates for the current window size and open docks.
#[derive(Resource, Clone, Copy, Debug)]
pub struct UiLayoutMetrics {
    pub win_w: f32,
    pub win_h: f32,
    pub left_dock_left: f32,
    pub left_dock_top: f32,
    pub left_dock_max_h: f32,
    pub quest_width: f32,
    pub right_dock_right: f32,
    pub right_dock_top: f32,
    pub storebox_right: f32,
    pub minimap_auto_collapsed: bool,
}

impl Default for UiLayoutMetrics {
    fn default() -> Self {
        compute_layout(1280.0, 720.0, false, false, false)
    }
}

/// Pure responsive layout calculator ensuring HUD, Left Dock, Right Dock, and Minimap never overlap.
pub fn compute_layout(
    win_w: f32,
    win_h: f32,
    inv_open: bool,
    skills_open: bool,
    storebox_open: bool,
) -> UiLayoutMetrics {
    let win_w = win_w.max(640.0);
    let win_h = win_h.max(480.0);

    let right_open = inv_open || skills_open || storebox_open;
    let right_content_w = if inv_open && storebox_open {
        INV_PANEL_W + PANEL_GAP + STOREBOX_PANEL_W
    } else if inv_open {
        INV_PANEL_W
    } else if storebox_open {
        STOREBOX_PANEL_W
    } else if skills_open {
        SKILLS_PANEL_W
    } else {
        0.0
    };

    let minimap_reserved = MINIMAP_STRIP_W + MINIMAP_GAP;
    // Keep at least 332px clear on the left side when keeping Minimap expanded next to Right Dock.
    let min_left_clear = 332.0;
    let fits_beside_minimap = !right_open || (win_w >= minimap_reserved + right_content_w + min_left_clear);

    let (right_dock_right, minimap_auto_collapsed) = if fits_beside_minimap {
        (minimap_reserved, false)
    } else {
        (8.0, true)
    };

    let storebox_right = if inv_open {
        right_dock_right + INV_PANEL_W + PANEL_GAP
    } else {
        right_dock_right
    };

    // Compute available horizontal room for Left Dock panels (e.g. Quest Journal) without
    // colliding with the left edge of the Right Dock or Minimap.
    let right_occ_left_edge = if right_open {
        win_w - right_dock_right - right_content_w
    } else {
        win_w - minimap_reserved
    };
    let avail_left_w = (right_occ_left_edge - LEFT_DOCK_LEFT - 12.0).max(260.0);
    let quest_width = 500.0_f32.min(avail_left_w);

    // Keep Left Dock strictly above bottom ChatPanel (~205px reserved from bottom on typical viewports).
    let chat_reserved = 212.0;
    let left_dock_max_h = (win_h - LEFT_DOCK_TOP - chat_reserved).clamp(220.0, 520.0);

    UiLayoutMetrics {
        win_w,
        win_h,
        left_dock_left: LEFT_DOCK_LEFT,
        left_dock_top: LEFT_DOCK_TOP,
        left_dock_max_h,
        quest_width,
        right_dock_right,
        right_dock_top: RIGHT_DOCK_TOP,
        storebox_right,
        minimap_auto_collapsed,
    }
}

/// Pure Z-order hit resolver: returns the highest-layer surface under the cursor.
/// When a full-screen modal is active, it always captures the pointer exclusively.
pub fn resolve_top_surface(
    hits: &[(UiSurfaceKind, i32)],
    active_modal: Option<UiSurfaceKind>,
) -> Option<UiSurfaceKind> {
    if let Some(modal) = active_modal {
        return Some(modal);
    }
    hits.iter()
        .copied()
        .max_by_key(|&(kind, layer)| (layer, kind as u8))
        .map(|(kind, _)| kind)
}

/// Compute a clamped logical `(left, top)` position for a floating tooltip near `cursor_logical`.
/// Prefers placing the tooltip to the left of the cursor (ideal for right-docked panels),
/// flipping to the right if that would go off-screen, and clamping cleanly between TopBar and BottomHUD.
pub fn place_tooltip_near_cursor(cursor_logical: Vec2, tip_size: Vec2, win_size: Vec2) -> Vec2 {
    let gap = 16.0;
    let min_x = 8.0;
    let max_x = (win_size.x - tip_size.x - 8.0).max(min_x);
    let min_y = 36.0;
    let max_y = (win_size.y - tip_size.y - BOTTOM_HUD_H).max(min_y);

    let prefer_left = cursor_logical.x - tip_size.x - gap;
    let x = if prefer_left >= min_x {
        prefer_left
    } else {
        cursor_logical.x + gap
    }
    .clamp(min_x, max_x);
    let y = (cursor_logical.y - 20.0).clamp(min_y, max_y);
    Vec2::new(x, y)
}

#[derive(SystemParam)]
pub struct PointerResolveParams<'w, 's> {
    f: Res<'w, Form>,
    win: Query<'w, 's, &'static Window>,
    dialog: Res<'w, DialogState>,
    esc: Res<'w, EscMenuState>,
    ui_scale: Res<'w, bevy::ui::UiScale>,
    shop: Res<'w, ShopState>,
    wm: Res<'w, WorldMapState>,
    minimap: Res<'w, MinimapState>,
    p0: Res<'w, P0State>,
    ui_state: ResMut<'w, InGameUiState>,
    pointer: ResMut<'w, UiPointerState>,
    layout: ResMut<'w, UiLayoutMetrics>,
    surfaces: Query<
        'w,
        's,
        (
            &'static UiSurface,
            &'static Node,
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
        ),
    >,
}

/// Runs at the very start of every frame's in-game UI phase.
/// Computes [`UiLayoutMetrics`], resolves the single top-most [`UiSurface`] under the cursor,
/// resets click consumption flags, and synchronizes `InGameUiState::pointer_over_ui`.
pub fn resolve_ui_pointer(mut p: PointerResolveParams) {
    p.pointer.left_consumed = false;
    p.pointer.right_consumed = false;

    if !p.f.in_game {
        p.pointer.cursor_phys = None;
        p.pointer.cursor_logical = None;
        p.pointer.top_surface = None;
        p.pointer.active_modal = None;
        p.pointer.pointer_over_ui = false;
        p.ui_state.pointer_over_ui = false;
        return;
    }

    let (win_w, win_h, cursor_phys, cursor_logical) = p
        .win
        .iter()
        .next()
        .map(|w| (
            w.width(),
            w.height(),
            w.physical_cursor_position(),
            w.cursor_position(),
        ))
        .unwrap_or((1280.0, 720.0, None, None));

    let ui_scale = p.ui_scale.0.max(0.01);
    *p.layout = compute_layout(
        win_w / ui_scale,
        win_h / ui_scale,
        p.ui_state.inventory_open,
        p.ui_state.skills_open,
        p.p0.box_open,
    );

    p.pointer.cursor_phys = cursor_phys;
    p.pointer.cursor_logical = cursor_logical.map(|c| c / ui_scale);

    let active_modal = if p.esc.open {
        Some(UiSurfaceKind::EscMenu)
    } else if p.dialog.dead {
        Some(UiSurfaceKind::DeathModal)
    } else if p.dialog.open {
        Some(UiSurfaceKind::DialogModal)
    } else if p.p0.split.is_some() {
        Some(UiSurfaceKind::SplitModal)
    } else if p.wm.open {
        Some(UiSurfaceKind::WorldMapModal)
    } else if p.minimap.expanded {
        Some(UiSurfaceKind::Minimap)
    } else {
        None
    };
    p.pointer.active_modal = active_modal;

    let mut hits: Vec<(UiSurfaceKind, i32)> = Vec::new();
    if active_modal.is_none() {
        if let Some(pt) = cursor_phys {
            for (surf, node, cn, tf, vis) in &p.surfaces {
                if node.display == Display::None || !vis.get() {
                    continue;
                }
                if cn.size.x > 0.0 && cn.size.y > 0.0 && cn.contains_point(*tf, pt) {
                    hits.push((surf.kind, surf.layer));
                }
            }
        }
    }

    let top = resolve_top_surface(&hits, active_modal);
    p.pointer.top_surface = top;
    p.pointer.pointer_over_ui = top.is_some();
    p.ui_state.pointer_over_ui = p.pointer.pointer_over_ui;
}

#[derive(Default, Clone, Copy)]
pub struct ExclusivityPrev {
    status: bool,
    quest: bool,
    auto_settings: bool,
    datau: bool,
    inventory: bool,
    skills: bool,
    storebox: bool,
    shop: bool,
    world_map: bool,
    minimap_expanded: bool,
}

#[derive(SystemParam)]
pub struct ExclusivityParams<'w> {
    f: Res<'w, Form>,
    net: Res<'w, Net>,
    dialog: Res<'w, DialogState>,
    ui_state: ResMut<'w, InGameUiState>,
    quest: ResMut<'w, QuestJournalState>,
    p0: ResMut<'w, P0State>,
    inv: ResMut<'w, InventoryState>,
    shop: ResMut<'w, ShopState>,
    wm: ResMut<'w, WorldMapState>,
    minimap: ResMut<'w, MinimapState>,
}

/// Enforces mutual exclusion inside Left Dock (`Status | Quest | AutoSettings | DaTau`),
/// Right Dock (`Inventory [+ StoreBox] | Skills`), and Center Modals (`Shop | WorldMap | MinimapExpanded`).
pub fn enforce_window_exclusivity(mut p: ExclusivityParams, mut prev: Local<ExclusivityPrev>) {
    if !p.f.in_game {
        *prev = ExclusivityPrev::default();
        return;
    }

    // 1. Left Dock mutual exclusion: whichever Left Dock window just opened wins.
    let status_opened = p.ui_state.status_open && !prev.status;
    let quest_opened = p.quest.open && !prev.quest;
    let auto_opened = p.p0.auto.settings_open && !prev.auto_settings;
    let datau_opened = p.p0.datau.open && !prev.datau;

    if datau_opened {
        p.ui_state.status_open = false;
        p.quest.open = false;
        p.p0.auto.settings_open = false;
        p.p0.ui_dirty = true;
    } else if auto_opened {
        p.ui_state.status_open = false;
        p.quest.open = false;
        p.p0.datau.open = false;
        p.p0.ui_dirty = true;
    } else if quest_opened {
        p.ui_state.status_open = false;
        if p.p0.auto.settings_open || p.p0.datau.open {
            p.p0.auto.settings_open = false;
            p.p0.datau.open = false;
            p.p0.ui_dirty = true;
        }
    } else if status_opened {
        p.quest.open = false;
        if p.p0.auto.settings_open || p.p0.datau.open {
            p.p0.auto.settings_open = false;
            p.p0.datau.open = false;
            p.p0.ui_dirty = true;
        }
    }

    // 2. Right Dock mutual exclusion: Inventory [+ StoreBox] vs Skills.
    let skills_opened = p.ui_state.skills_open && !prev.skills;
    let inv_opened = p.ui_state.inventory_open && !prev.inventory;
    let box_opened = p.p0.box_open && !prev.storebox;

    if box_opened {
        p.ui_state.inventory_open = true;
        p.ui_state.skills_open = false;
    } else if skills_opened {
        p.ui_state.inventory_open = false;
        if p.p0.box_open {
            let _ = p.net.tx.send("box_close".into());
            p.p0.box_open = false;
            p.p0.cash_focused = false;
            p.p0.cash_input.clear();
            p.p0.hovered_box_cell = None;
            p.p0.hovered_box_uid = None;
            if p.inv.held.is_some_and(|h| h.origin == HeldOrigin::StoreBox) {
                p.inv.held = None;
            }
            p.p0.ui_dirty = true;
        }
    } else if inv_opened {
        p.ui_state.skills_open = false;
    }

    // 3. Center Modal mutual exclusion: Shop vs WorldMap vs Expanded Minimap.
    let shop_opened = p.shop.open && !prev.shop;
    let wm_opened = p.wm.open && !prev.world_map;
    let mm_opened = p.minimap.expanded && !prev.minimap_expanded;

    if shop_opened {
        p.wm.open = false;
        p.minimap.expanded = false;
        p.ui_state.skill_picker = None;
        p.ui_state.inventory_open = true;
        p.ui_state.skills_open = false;
        p.ui_state.status_open = false;
        p.quest.open = false;
        p.p0.auto.settings_open = false;
        p.p0.datau.open = false;
        if p.p0.box_open {
            let _ = p.net.tx.send("box_close".into());
            p.p0.box_open = false;
            p.p0.cash_focused = false;
            p.p0.cash_input.clear();
            p.p0.hovered_box_cell = None;
            p.p0.hovered_box_uid = None;
            p.p0.ui_dirty = true;
        }
    } else if wm_opened {
        if p.shop.open {
            p.shop.open = false;
            let _ = p.net.tx.send("shop_close".into());
        }
        p.minimap.expanded = false;
        p.ui_state.skill_picker = None;
    } else if mm_opened {
        if p.shop.open {
            p.shop.open = false;
            let _ = p.net.tx.send("shop_close".into());
        }
        p.wm.open = false;
        p.ui_state.skill_picker = None;
    }

    if p.dialog.open || p.dialog.dead {
        p.ui_state.skill_picker = None;
    }

    *prev = ExclusivityPrev {
        status: p.ui_state.status_open,
        quest: p.quest.open,
        auto_settings: p.p0.auto.settings_open,
        datau: p.p0.datau.open,
        inventory: p.ui_state.inventory_open,
        skills: p.ui_state.skills_open,
        storebox: p.p0.box_open,
        shop: p.shop.open,
        world_map: p.wm.open,
        minimap_expanded: p.minimap.expanded,
    };
}

#[derive(SystemParam)]
pub struct EscapeParams<'w> {
    f: Res<'w, Form>,
    keys: Res<'w, ButtonInput<KeyCode>>,
    net: Res<'w, Net>,
    audio: Res<'w, Audio>,
    chat: ResMut<'w, ChatState>,
    dialog: Res<'w, DialogState>,
    esc: ResMut<'w, EscMenuState>,
    inv: ResMut<'w, InventoryState>,
    ui_state: ResMut<'w, InGameUiState>,
    shop: ResMut<'w, ShopState>,
    wm: ResMut<'w, WorldMapState>,
    minimap: ResMut<'w, MinimapState>,
    p0: ResMut<'w, P0State>,
    quest: ResMut<'w, QuestJournalState>,
    team: ResMut<'w, crate::team_ui::TeamState>,
}

/// Closes every open in-game window, like the original `UiCloseWndsInGame(false)`.
/// Returns `false` when no window was open.
fn close_windows_in_game(p: &mut EscapeParams) -> bool {
    let any_open = p.ui_state.status_open
        || p.ui_state.inventory_open
        || p.ui_state.skills_open
        || p.ui_state.skill_picker.is_some()
        || p.p0.box_open
        || p.p0.auto.settings_open
        || p.p0.datau.open
        || p.shop.open
        || p.wm.open
        || p.minimap.expanded
        || p.quest.open
        || p.team.panel_open;
    if !any_open {
        return false;
    }
    if p.shop.open {
        let _ = p.net.tx.send("shop_close".into());
    }
    if p.p0.box_open {
        let _ = p.net.tx.send("box_close".into());
        p.p0.cash_input.clear();
        p.p0.hovered_box_cell = None;
        p.p0.hovered_box_uid = None;
    }
    // A held item is only marked on the client: it is still in the bag or the chest.
    p.inv.held = None;
    p.ui_state.status_open = false;
    p.ui_state.inventory_open = false;
    p.ui_state.skills_open = false;
    p.ui_state.skill_picker = None;
    p.p0.box_open = false;
    p.p0.auto.settings_open = false;
    p.p0.datau.open = false;
    p.p0.ui_dirty = true;
    p.shop.open = false;
    p.wm.open = false;
    p.minimap.expanded = false;
    p.quest.open = false;
    p.team.panel_open = false;
    true
}

/// The only in-game Esc handler. As in the original client, popups and text inputs take the
/// key first; then one Esc closes all windows, and the system menu opens only when none was
/// open. Other systems must not close a window on Esc: this one runs after them in the same
/// frame, so it would then open the menu at once.
pub fn handle_escape_key(mut p: EscapeParams) {
    if !p.f.in_game || !p.keys.just_pressed(KeyCode::Escape) {
        return;
    }
    if p.esc.open {
        p.esc.open = false;
        p.audio.play_ui(UiSound::WndOpenClose);
        return;
    }
    if p.p0.split.is_some() {
        p.p0.split = None;
        p.p0.ui_dirty = true;
        p.audio.play_ui(UiSound::WndOpenClose);
        return;
    }
    if p.p0.box_open && p.p0.cash_focused {
        p.p0.cash_focused = false;
        p.p0.ui_dirty = true;
        return;
    }
    // Only the focus goes; the draft stays for the next Enter (original `KUiPlayerBar`).
    if p.chat.typing {
        p.chat.typing = false;
        return;
    }
    // The minimap coordinate input unfocuses itself and blocks the keyboard for that frame.
    if p.minimap.blocks_keyboard() || p.dialog.dead {
        return;
    }
    if p.team.menu.is_some() {
        p.team.menu = None;
        return;
    }
    // Both need an answer, and the original gives them the keyboard and ignores Esc
    // (`KUiMsgSel` for the NPC dialog, `KUiInformation` for the invite).
    if p.dialog.open || p.team.invite.is_some() {
        return;
    }
    if !close_windows_in_game(&mut p) {
        p.esc.open = true;
    }
    p.audio.play_ui(UiSound::WndOpenClose);
}

#[derive(SystemParam)]
pub struct DockLayoutParams<'w, 's> {
    f: Res<'w, Form>,
    layout: Res<'w, UiLayoutMetrics>,
    inv_q: Query<
        'w,
        's,
        &'static mut Node,
        (
            With<InventoryPanel>,
            Without<SkillsPanel>,
            Without<StatusPanel>,
            Without<QuestPanel>,
            Without<StoreBoxPanelRoot>,
            Without<AutoSettingsPanelRoot>,
            Without<DaTauPanelRoot>,
        ),
    >,
    skills_q: Query<
        'w,
        's,
        &'static mut Node,
        (
            With<SkillsPanel>,
            Without<InventoryPanel>,
            Without<StatusPanel>,
            Without<QuestPanel>,
            Without<StoreBoxPanelRoot>,
            Without<AutoSettingsPanelRoot>,
            Without<DaTauPanelRoot>,
        ),
    >,
    status_q: Query<
        'w,
        's,
        &'static mut Node,
        (
            With<StatusPanel>,
            Without<InventoryPanel>,
            Without<SkillsPanel>,
            Without<QuestPanel>,
            Without<StoreBoxPanelRoot>,
            Without<AutoSettingsPanelRoot>,
            Without<DaTauPanelRoot>,
        ),
    >,
    quest_q: Query<
        'w,
        's,
        &'static mut Node,
        (
            With<QuestPanel>,
            Without<InventoryPanel>,
            Without<SkillsPanel>,
            Without<StatusPanel>,
            Without<StoreBoxPanelRoot>,
            Without<AutoSettingsPanelRoot>,
            Without<DaTauPanelRoot>,
        ),
    >,
    box_q: Query<
        'w,
        's,
        &'static mut Node,
        (
            With<StoreBoxPanelRoot>,
            Without<InventoryPanel>,
            Without<SkillsPanel>,
            Without<StatusPanel>,
            Without<QuestPanel>,
            Without<AutoSettingsPanelRoot>,
            Without<DaTauPanelRoot>,
        ),
    >,
    auto_q: Query<
        'w,
        's,
        &'static mut Node,
        (
            With<AutoSettingsPanelRoot>,
            Without<InventoryPanel>,
            Without<SkillsPanel>,
            Without<StatusPanel>,
            Without<QuestPanel>,
            Without<StoreBoxPanelRoot>,
            Without<DaTauPanelRoot>,
        ),
    >,
    datau_q: Query<
        'w,
        's,
        &'static mut Node,
        (
            With<DaTauPanelRoot>,
            Without<InventoryPanel>,
            Without<SkillsPanel>,
            Without<StatusPanel>,
            Without<QuestPanel>,
            Without<StoreBoxPanelRoot>,
            Without<AutoSettingsPanelRoot>,
        ),
    >,
}

/// Applies [`UiLayoutMetrics`] dynamically to all docked panels on every frame.
pub fn sync_responsive_dock_layout(mut p: DockLayoutParams) {
    if !p.f.in_game {
        return;
    }
    let m = *p.layout;

    for mut n in &mut p.inv_q {
        n.right = Val::Px(m.right_dock_right);
        n.top = Val::Px(m.right_dock_top);
    }
    for mut n in &mut p.skills_q {
        n.right = Val::Px(m.right_dock_right);
        n.top = Val::Px(m.right_dock_top);
    }
    for mut n in &mut p.status_q {
        n.left = Val::Px(m.left_dock_left);
        n.top = Val::Px(m.left_dock_top);
    }
    for mut n in &mut p.quest_q {
        n.left = Val::Px(m.left_dock_left);
        n.top = Val::Px(m.left_dock_top);
        n.width = Val::Px(m.quest_width);
        n.max_height = Val::Px(m.left_dock_max_h);
    }
    for mut n in &mut p.box_q {
        n.right = Val::Px(m.storebox_right);
        n.top = Val::Px(m.right_dock_top);
    }
    for mut n in &mut p.auto_q {
        n.left = Val::Px(m.left_dock_left);
        n.top = Val::Px(m.left_dock_top);
    }
    for mut n in &mut p.datau_q {
        n.left = Val::Px(m.left_dock_left);
        n.top = Val::Px(m.left_dock_top);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bag_dock_has_the_size_of_the_scaled_bag_art() {
        use crate::bag_layout::{MAIN_H, MAIN_W, SCALE};
        assert_eq!((INV_PANEL_W, INV_PANEL_H), (MAIN_W * SCALE, MAIN_H * SCALE));
    }

    use super::*;

    #[derive(Clone, Copy, Debug)]
    struct Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    }

    impl Rect {
        fn intersects(self, other: Rect) -> bool {
            self.x < other.x + other.w
                && self.x + self.w > other.x
                && self.y < other.y + other.h
                && self.y + self.h > other.y
        }
    }

    #[test]
    fn z_order_hit_testing_blocks_minimap_under_inventory_and_modals() {
        let hits = vec![
            (UiSurfaceKind::Minimap, UiLayer::HUD_MINIMAP),
            (UiSurfaceKind::InventoryPanel, UiLayer::DOCK_RIGHT),
        ];
        assert_eq!(resolve_top_surface(&hits, None), Some(UiSurfaceKind::InventoryPanel));

        // Modal always wins over any HUD or dock surface.
        assert_eq!(
            resolve_top_surface(&hits, Some(UiSurfaceKind::ShopModal)),
            Some(UiSurfaceKind::ShopModal),
        );
        assert_eq!(
            resolve_top_surface(&[], Some(UiSurfaceKind::DialogModal)),
            Some(UiSurfaceKind::DialogModal),
        );

        // AutoBar stays strictly below dock panels and modals.
        assert!(UiLayer::HUD_QUICKBAR < UiLayer::DOCK_LEFT);
        assert!(UiLayer::DOCK_RIGHT_AUX < UiLayer::MODAL_MAP);
        assert!(UiLayer::MODAL_MAP < UiLayer::MODAL_DIALOG);
        assert!(UiLayer::MODAL_DIALOG < UiLayer::MODAL_DEATH);
        assert!(UiLayer::MODAL_DEATH < UiLayer::TOOLTIP);
    }

    #[test]
    fn layout_has_zero_overlap_across_standard_resolutions() {
        let cases = [
            (1920.0, 1080.0),
            (1600.0, 900.0),
            (1440.0, 900.0),
            (1366.0, 768.0),
            (1280.0, 720.0),
            (1024.0, 768.0),
            (800.0, 600.0),
        ];

        for &(w, h) in &cases {
            for &(inv, box_open) in &[(false, false), (true, false), (true, true)] {
                let m = compute_layout(w, h, inv, false, box_open);
                let auto_bar = Rect { x: 6.0, y: 21.0, w: 170.0, h: 26.0 };
                let quest = Rect { x: m.left_dock_left, y: m.left_dock_top, w: m.quest_width, h: m.left_dock_max_h };
                let minimap_h = if m.minimap_auto_collapsed { 36.0 } else { 210.0 };
                let minimap = Rect { x: w - 4.0 - 182.0, y: 4.0, w: 182.0, h: minimap_h };

                // AutoBar never overlaps Quest / Left Dock
                assert!(
                    !auto_bar.intersects(quest),
                    "auto_bar overlapped quest at {w}x{h} (inv={inv}, box={box_open})"
                );

                if inv {
                    let inv_rect = Rect {
                        x: w - m.right_dock_right - INV_PANEL_W,
                        y: m.right_dock_top,
                        w: INV_PANEL_W,
                        h: INV_PANEL_H,
                    };
                    assert!(
                        !inv_rect.intersects(minimap),
                        "inventory overlapped minimap at {w}x{h} (collapsed={})",
                        m.minimap_auto_collapsed
                    );
                    if box_open {
                        let box_rect = Rect {
                            x: w - m.storebox_right - STOREBOX_PANEL_W,
                            y: m.right_dock_top,
                            w: STOREBOX_PANEL_W,
                            h: 400.0,
                        };
                        assert!(!inv_rect.intersects(box_rect), "inventory overlapped storebox at {w}x{h}");
                        assert!(!box_rect.intersects(minimap), "storebox overlapped minimap at {w}x{h}");
                        if w >= 1280.0 {
                            assert!(!quest.intersects(box_rect), "quest overlapped storebox at {w}x{h}");
                        }
                    } else if w >= 1024.0 {
                        assert!(!quest.intersects(inv_rect), "quest overlapped inventory at {w}x{h}");
                    }
                }
            }
        }
    }

    #[test]
    fn tooltip_clamps_inside_viewport_and_flips_when_near_left_edge() {
        let win = Vec2::new(1280.0, 720.0);
        let tip = Vec2::new(268.0, 200.0);
        // Right-side hover -> placed cleanly to the left of cursor
        let pos_r = place_tooltip_near_cursor(Vec2::new(1000.0, 300.0), tip, win);
        assert!(pos_r.x + tip.x < 1000.0);
        assert!(pos_r.y >= 36.0 && pos_r.y + tip.y <= win.y - BOTTOM_HUD_H);

        // Left-side hover -> flips to the right of cursor, never clipped off left edge
        let pos_l = place_tooltip_near_cursor(Vec2::new(100.0, 680.0), tip, win);
        assert!(pos_l.x > 100.0);
        assert!(pos_l.y + tip.y <= win.y - BOTTOM_HUD_H);
    }

    #[test]
    fn held_click_guard_ignores_the_click_that_opened_the_modal() {
        let mut guard = HeldClickGuard::default();
        guard.on_open(true);
        assert!(!guard.allow_click(true, false), "still holding the opening click");
        assert!(!guard.allow_click(false, true), "release of the opening click");
        assert!(guard.allow_click(false, false), "ready for a fresh click");
        assert!(guard.allow_click(true, false));
    }

    #[test]
    fn held_click_guard_allows_clicks_when_the_modal_opens_after_release() {
        let mut guard = HeldClickGuard::default();
        guard.on_open(false);
        assert!(guard.allow_click(false, false));
        assert!(guard.allow_click(true, false));
    }

    /// A world with the two systems that read Esc in game, in their order in `main.rs`.
    /// Returns the receiver of the commands that the client sends to the server.
    fn esc_world() -> (World, Schedule, std::sync::mpsc::Receiver<String>) {
        let mut world = World::new();
        let (tx, sent) = std::sync::mpsc::channel();
        let (_, rx) = std::sync::mpsc::channel();
        world.insert_resource(Net { tx, rx: std::sync::Mutex::new(rx) });
        world.insert_resource(Form { in_game: true, ..Default::default() });
        world.insert_resource(Audio::silent());
        world.init_resource::<ButtonInput<KeyCode>>();
        world.init_resource::<ButtonInput<MouseButton>>();
        world.init_resource::<crate::hud_ui::SkillCatalog>();
        world.init_resource::<crate::hud_ui::PlayerStats>();
        world.init_resource::<crate::hud_ui::HudActions>();
        world.init_resource::<UiPointerState>();
        world.init_resource::<InGameUiState>();
        world.init_resource::<ChatState>();
        world.init_resource::<DialogState>();
        world.init_resource::<EscMenuState>();
        world.init_resource::<InventoryState>();
        world.init_resource::<ShopState>();
        world.init_resource::<WorldMapState>();
        world.init_resource::<MinimapState>();
        world.init_resource::<P0State>();
        world.init_resource::<QuestJournalState>();
        world.init_resource::<crate::team_ui::TeamState>();
        let mut schedule = Schedule::default();
        schedule.add_systems((crate::hud_ui::update_ui_input, handle_escape_key).chain());
        (world, schedule, sent)
    }

    fn press_esc(world: &mut World, schedule: &mut Schedule) {
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::Escape);
        world.insert_resource(keys);
        schedule.run(world);
    }

    fn menu_open(world: &World) -> bool {
        world.resource::<EscMenuState>().open
    }

    /// Original `UiCloseWndsInGame(false)`: one Esc closes every open window.
    #[test]
    fn esc_closes_all_open_windows_at_once_and_the_next_esc_opens_the_menu() {
        let (mut world, mut schedule, sent) = esc_world();
        {
            let mut ui = world.resource_mut::<InGameUiState>();
            ui.inventory_open = true;
            ui.status_open = true;
            ui.skills_open = true;
            ui.skill_picker = Some(crate::hud_ui::SkillSlotSide::Left);
        }
        {
            let mut p0 = world.resource_mut::<P0State>();
            p0.box_open = true;
            p0.auto.settings_open = true;
            p0.datau.open = true;
        }
        world.resource_mut::<ShopState>().open = true;
        world.resource_mut::<WorldMapState>().open = true;
        world.resource_mut::<MinimapState>().expanded = true;
        world.resource_mut::<QuestJournalState>().open = true;
        world.resource_mut::<crate::team_ui::TeamState>().panel_open = true;

        press_esc(&mut world, &mut schedule);
        let ui = world.resource::<InGameUiState>();
        assert!(!ui.inventory_open && !ui.status_open && !ui.skills_open && ui.skill_picker.is_none());
        let p0 = world.resource::<P0State>();
        assert!(!p0.box_open && !p0.auto.settings_open && !p0.datau.open && p0.ui_dirty);
        assert!(!world.resource::<ShopState>().open);
        assert!(!world.resource::<WorldMapState>().open && !world.resource::<MinimapState>().expanded);
        assert!(!world.resource::<QuestJournalState>().open);
        assert!(!world.resource::<crate::team_ui::TeamState>().panel_open);
        let mut cmds: Vec<String> = sent.try_iter().collect();
        cmds.sort();
        assert_eq!(cmds, ["box_close", "shop_close"], "the server knows that both are closed");
        assert!(!menu_open(&world), "the Esc that closes the windows does not open the menu");

        press_esc(&mut world, &mut schedule);
        assert!(menu_open(&world), "no window is open: Esc opens the menu");
        press_esc(&mut world, &mut schedule);
        assert!(!menu_open(&world), "Esc closes the menu");
    }

    /// Each window alone keeps the menu closed, so none is missing from the list.
    #[test]
    fn esc_with_any_single_window_open_does_not_open_the_menu() {
        let open: [(&str, fn(&mut World)); 11] = [
            ("bag", |w| w.resource_mut::<InGameUiState>().inventory_open = true),
            ("status", |w| w.resource_mut::<InGameUiState>().status_open = true),
            ("skills", |w| w.resource_mut::<InGameUiState>().skills_open = true),
            ("chest", |w| w.resource_mut::<P0State>().box_open = true),
            ("auto settings", |w| w.resource_mut::<P0State>().auto.settings_open = true),
            ("da tau", |w| w.resource_mut::<P0State>().datau.open = true),
            ("shop", |w| w.resource_mut::<ShopState>().open = true),
            ("world map", |w| w.resource_mut::<WorldMapState>().open = true),
            ("minimap", |w| w.resource_mut::<MinimapState>().expanded = true),
            ("quests", |w| w.resource_mut::<QuestJournalState>().open = true),
            ("party", |w| w.resource_mut::<crate::team_ui::TeamState>().panel_open = true),
        ];
        for (name, open) in open {
            let (mut world, mut schedule, _sent) = esc_world();
            open(&mut world);
            press_esc(&mut world, &mut schedule);
            assert!(!menu_open(&world), "{name}: the first Esc closes it");
            press_esc(&mut world, &mut schedule);
            assert!(menu_open(&world), "{name}: the second Esc opens the menu");
        }
    }

    #[test]
    fn esc_cancels_the_split_popup_and_the_chest_input_before_the_windows_behind() {
        let (mut world, mut schedule, sent) = esc_world();
        world.resource_mut::<InGameUiState>().inventory_open = true;
        {
            let mut p0 = world.resource_mut::<P0State>();
            p0.box_open = true;
            p0.cash_focused = true;
            p0.split = Some(crate::p0_ui::SplitPrompt {
                origin: HeldOrigin::Bag,
                uid: 1,
                name: "x".into(),
                max_qty: 5,
                input: "1".into(),
            });
        }

        press_esc(&mut world, &mut schedule);
        let p0 = world.resource::<P0State>();
        assert!(p0.split.is_none() && p0.cash_focused && p0.box_open, "1st Esc: the split popup");

        press_esc(&mut world, &mut schedule);
        let p0 = world.resource::<P0State>();
        assert!(!p0.cash_focused && p0.box_open, "2nd Esc: the money input");
        assert!(sent.try_recv().is_err(), "the chest is still open on the server");

        press_esc(&mut world, &mut schedule);
        assert!(!world.resource::<P0State>().box_open && !world.resource::<InGameUiState>().inventory_open);
        assert!(!menu_open(&world), "3rd Esc: the chest and the bag");
    }

    /// Original `KUiInformation`: a box with two buttons ignores Esc and is exclusive.
    #[test]
    fn esc_does_nothing_while_a_party_invite_waits_for_an_answer() {
        let (mut world, mut schedule, sent) = esc_world();
        world.resource_mut::<InGameUiState>().inventory_open = true;
        world.resource_mut::<crate::team_ui::TeamState>().invite = Some((11, "A".into()));
        press_esc(&mut world, &mut schedule);
        assert!(world.resource::<crate::team_ui::TeamState>().invite.is_some());
        assert!(sent.try_recv().is_err(), "no reply goes to the server");
        assert!(world.resource::<InGameUiState>().inventory_open && !menu_open(&world));
    }

    /// Original `KUiPlayerBar`: Esc in the chat input only drops the focus.
    #[test]
    fn esc_leaves_the_chat_input_and_keeps_the_draft() {
        let (mut world, mut schedule, _sent) = esc_world();
        world.resource_mut::<InGameUiState>().inventory_open = true;
        {
            let mut chat = world.resource_mut::<ChatState>();
            chat.typing = true;
            chat.draft = "xin chao".into();
        }
        press_esc(&mut world, &mut schedule);
        let chat = world.resource::<ChatState>();
        assert!(!chat.typing && chat.draft == "xin chao");
        assert!(world.resource::<InGameUiState>().inventory_open && !menu_open(&world));
    }

    /// Original `KUiMsgSel`: the NPC dialog is exclusive and its `WM_KEYDOWN` ignores Esc.
    #[test]
    fn esc_does_nothing_while_an_npc_dialog_is_open() {
        let (mut world, mut schedule, sent) = esc_world();
        world.resource_mut::<InGameUiState>().inventory_open = true;
        world.resource_mut::<DialogState>().open = true;
        press_esc(&mut world, &mut schedule);
        assert!(world.resource::<DialogState>().open);
        assert!(sent.try_recv().is_err(), "the dialog stays open on the server");
        assert!(world.resource::<InGameUiState>().inventory_open && !menu_open(&world));
    }

    /// The original has no Esc step for a dragged item: the windows close at once.
    #[test]
    fn esc_with_a_held_item_closes_the_windows_in_the_same_press() {
        let (mut world, mut schedule, _sent) = esc_world();
        world.resource_mut::<InGameUiState>().inventory_open = true;
        world.resource_mut::<InventoryState>().held =
            Some(crate::inv_ui::HeldItem { origin: HeldOrigin::Bag, uid: 1 });
        press_esc(&mut world, &mut schedule);
        assert!(!world.resource::<InGameUiState>().inventory_open && !menu_open(&world));
        assert!(world.resource::<InventoryState>().held.is_none(), "the item goes back to the bag");
    }
}
