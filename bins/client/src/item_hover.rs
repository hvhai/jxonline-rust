//! The item popup and the item carried by the mouse.
//!
//! Originals: `MouseHover.cpp` (size and background), `AutoLocateWnd.cpp` (place),
//! `KItem::GetDesc` (text) and `Wnd_DragBegin` / `Wnd_RenderWindows` (carried item).

use std::collections::HashMap;

use bevy::prelude::*;

use crate::bag_layout::{item_rect, SCALE};
use crate::bitmap_font::{text_columns, wrap_words, Align, BitmapText};
use crate::dialog_ui::DialogState;
use crate::files::Files;
use crate::hud_ui::{load_icon, HudBtn, HudBtnAction, InGameUiState, PlayerStats, PotionCatalog};
use crate::inv_ui::{
    activators, bag_or_status_has_pointer, client_faction_id, equip_slot_for_detail, faction_label,
    format_magic_line_with_param3, grid_can_place_items,
    item_grid_pos, accrued_by, series_name, ClientItem, HeldOrigin, InvSlotRef, InventoryState, BAG_GRID_H,
    BAG_GRID_W, EQUIP_SLOT_LABELS,
};
use crate::jx_features::ShopState;
use crate::p0_ui::P0State;
use crate::ui_manager::{UiLayer, UiLayoutMetrics, UiPointerState, UiSurfaceKind};
use crate::Form;

const FONT: f32 = 12.0;
const LINE_H: f32 = FONT + 1.0;
/// `弹出说明文字.ini`: `Indent` and the background of all parts.
const INDENT: f32 = 6.0;
const BACKGROUND: Color = Color::srgba(0.0, 30.0 / 255.0, 19.0 / 255.0, 0.7);
/// `INFO_MIN_LEN`, in half-width characters.
const MIN_CHARS: usize = 26;
/// Longer lines, such as the item story, wrap.
const MAX_CHARS: usize = 40;
/// `弹出说明文字.ini`: the strip along the top and the bottom, one tile wide.
const BORDER_IMAGE: &str = r"\Spr\Ui\物品装备说明菜单\物品装备说明菜单边条3.spr";
const BORDER: Vec2 = Vec2::new(12.0, 9.0);
const ICON_FRAME: Color = Color::srgb(0.0, 168.0 / 255.0, 120.0 / 255.0);
const ICON_BACK: Color = Color::srgba(0.0, 70.0 / 255.0, 52.0 / 255.0, 0.8);
const CURSOR_H: f32 = 32.0;

/// `[ObjContColor]` of `UiPubLicSetting.ini`.
pub const CELL_MOUSE_OVER: Color = Color::srgba(3.0 / 255.0, 0.0, 68.0 / 255.0, 120.0 / 255.0);
pub const CELL_PUT_DOWN: Color = Color::srgba(138.0 / 255.0, 92.0 / 255.0, 25.0 / 255.0, 120.0 / 255.0);
pub const CELL_REFUSED: Color = Color::srgba(0.48, 0.12, 0.12, 0.92);

// `s_ColorTable` of `Text.cpp`.
const WHITE: Color = Color::WHITE;
const YELLOW: Color = Color::srgb(1.0, 1.0, 0.0);
const RED: Color = Color::srgb(1.0, 0.0, 0.0);
const BLUE: Color = Color::srgb(100.0 / 255.0, 100.0 / 255.0, 1.0);
const DARK_BLUE: Color = Color::srgb(120.0 / 255.0, 120.0 / 255.0, 120.0 / 255.0);

fn series_text_color(series: u8) -> Color {
    match series {
        0 => Color::srgb_u8(246, 255, 117),
        1 => Color::srgb_u8(0, 255, 120),
        2 => Color::srgb_u8(78, 124, 255),
        3 => Color::srgb_u8(255, 90, 0),
        _ => Color::srgb_u8(254, 207, 179),
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct TipLine {
    pub text: String,
    pub color: Color,
}

fn line(text: impl Into<String>, color: Color) -> TipLine {
    TipLine { text: text.into(), color }
}

/// The item stories (`m_szIntro`) from the tables of the client; the server does not send them.
#[derive(Resource, Default)]
pub struct ItemStories {
    /// Plain equipment by `(detail, particular, level)`.
    equips: HashMap<(u16, u16, i32), String>,
    /// Everything else by name, with the level when the table has one.
    named: HashMap<(String, Option<i32>), String>,
}

impl ItemStories {
    pub fn load(files: &Files) -> Self {
        let mut out = Self::default();
        for name in [
            "meleeweapon", "rangeweapon", "armor", "ring", "amulet", "boot", "belt", "helm", "cuff", "pendant", "horse",
            "004/goldequip", "potion", "TownPortal", "questkey", "magicscript",
        ] {
            let path = format!("settings/item/{name}.txt");
            let Some(text) = files.text(&path) else {
                warn!("missing {path}; its items have no story");
                continue;
            };
            let mut rows = text.lines().map(|l| l.split('\t').map(str::trim).collect::<Vec<_>>());
            let Some(head) = rows.next() else { continue };
            let col = |n: &str| head.iter().position(|h| *h == n);
            let (c_name, c_story, c_level) = (col("名称"), col("说明文字"), col("等级"));
            let (c_detail, c_particular) = (col("具体类别"), col("详细类别"));
            let equip = !matches!(name, "004/goldequip" | "potion" | "TownPortal" | "questkey" | "magicscript");
            for row in rows {
                let cell = |c: Option<usize>| c.and_then(|c| row.get(c)).copied().unwrap_or("");
                let story = story_text(cell(c_story));
                if story.is_empty() {
                    continue;
                }
                let level = cell(c_level).parse::<i32>().ok();
                if equip {
                    if let (Ok(d), Ok(p), Some(l)) = (cell(c_detail).parse(), cell(c_particular).parse(), level) {
                        out.equips.entry((d, p, l)).or_insert(story);
                    }
                    continue;
                }
                let name = crate::vi::item_name(cell(c_name));
                out.named.entry((name.clone(), level)).or_insert_with(|| story.clone());
                out.named.entry((name, None)).or_insert(story);
            }
        }
        out
    }

    pub fn of(&self, item: &ClientItem) -> Option<&str> {
        let plain = || (item.genre == 0).then(|| self.equips.get(&(item.detail, item.particular, item.level))).flatten();
        let named = || {
            let key = |level| (item.name.clone(), level);
            self.named.get(&key(Some(item.level))).or_else(|| self.named.get(&key(None)))
        };
        // A golden item shares its numbers with a plain one.
        let story = if item.genre == 0 && item.quality < 2 { plain() } else { named() };
        story.map(String::as_str)
    }
}

/// Keeps the text and the line breaks. Untranslated stories are left out.
fn story_text(raw: &str) -> String {
    if crate::vi::has_cjk(raw) {
        return String::new();
    }
    let mut out = String::new();
    let mut rest = raw;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // Skill names also stand between these brackets, and stay.
        let tag = rest.find('>').map(|end| &rest[1..end]);
        match tag.map(str::to_ascii_lowercase) {
            Some(t) if t == "enter" => out.push('\n'),
            Some(t) if t.starts_with("color") || t.starts_with("bclr") => {}
            _ => {
                out.push('<');
                rest = &rest[1..];
                continue;
            }
        }
        rest = &rest[tag.map_or(0, str::len) + 2..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// `KItem::GetDesc`: name, price while trading, element, story, base values, requirements, magic.
pub fn item_lines(
    item: &ClientItem,
    story: Option<&str>,
    worn: Option<usize>,
    stats: &PlayerStats,
    trading: bool,
) -> Vec<TipLine> {
    let name_color = match item.quality {
        _ if item.genre != 0 => WHITE,
        0 => WHITE,
        1 => BLUE,
        _ => YELLOW,
    };
    let mut out = vec![line(item.name.clone(), name_color)];
    if trading && item.is_sellable() {
        out.push(line(format!("Giá: {}", item.sell_price()), WHITE));
    }
    let story = story.map(|s| line(s, WHITE));
    if item.genre != 0 {
        out.extend(story);
        if item.genre == 1 {
            out.push(line(format!("Cấp: {}", item.level), WHITE));
        }
        if item.count > 1 {
            out.push(line(format!("Số lượng: {}", item.count), WHITE));
        }
        if item.genre == 1 {
            out.extend((0..item.magic.len()).filter_map(|i| item.format_medicine_effect(i)).map(|t| line(t, BLUE)));
        }
        return out;
    }

    out.push(line(format!("Ngũ hành: {}", series_name(item.series)), series_text_color(item.series)));
    out.extend(story);
    out.push(line(format!("Cấp: {}", item.level), WHITE));
    if item.max_dmg > 0 {
        out.push(line(format!("Sát thương: {} - {}", item.min_dmg, item.max_dmg), WHITE));
    }
    if item.attack_rating_pct != 0 {
        out.push(line(format!("Độ chính xác: {:+}%", item.attack_rating_pct), WHITE));
    }
    if item.defense > 0 {
        out.push(line(format!("Né tránh: {}", item.defense), WHITE));
    }
    if item.max_durability > 0 {
        out.push(if item.is_indestructible() {
            line("Không thể phá hủy", YELLOW)
        } else {
            let color = if item.is_broken() { RED } else { WHITE };
            line(format!("Độ bền: {} / {}", item.durability.max(0), item.max_durability), color)
        });
    }

    let need = |ok: bool| if ok { WHITE } else { RED };
    if item.req_level > 0 {
        out.push(line(format!("Yêu cầu cấp: {}", item.req_level), need(stats.level >= item.req_level)));
    }
    if item.req_str > 0 {
        out.push(line(format!("Yêu cầu sức mạnh: {}", item.req_str), need(stats.strength >= item.req_str)));
    }
    if item.req_dex > 0 {
        out.push(line(format!("Yêu cầu thân pháp: {}", item.req_dex), need(stats.dexterity >= item.req_dex)));
    }
    if let (Some(sex), Some(label)) = (item.req_sex, item.req_sex_label()) {
        out.push(line(format!("Yêu cầu giới tính: {label}"), need(stats.sex == sex as i32)));
    }
    if let Some(faction) = item.req_faction {
        let ok = client_faction_id(&stats.faction) == Some(faction);
        out.push(line(format!("Yêu cầu môn phái: {}", faction_label(faction)), need(ok)));
    }

    let hidden = item.magic.len() / 2;
    let active = if worn.is_some() { (item.active_count as usize).min(hidden) } else { 0 };
    for (i, &(attr, value)) in item.magic.iter().enumerate() {
        // Every second line is hidden until a worn item of the right element wakes it.
        let on = i % 2 == 0 || i / 2 < active;
        let param3 = item.magic_times.get(i).copied().unwrap_or(0);
        out.push(line(format_magic_line_with_param3(attr, value, param3), if on { BLUE } else { DARK_BLUE }));
    }
    if hidden > 0 {
        let [a, b] = activators(worn.unwrap_or_else(|| equip_slot_for_detail(item.detail)));
        let need = accrued_by(item.series);
        let own = if need == stats.series { ", nhân vật" } else { "" };
        out.push(line(
            format!(
                "Kích ẩn {active}/{hidden}: hệ {} ({}, {}{own})",
                series_name(need),
                EQUIP_SLOT_LABELS[a],
                EQUIP_SLOT_LABELS[b],
            ),
            YELLOW,
        ));
    }
    out
}

/// Splits the lines that are too wide for the popup.
fn wrap_lines(lines: Vec<TipLine>) -> Vec<TipLine> {
    lines.into_iter().flat_map(|l| wrap_words(&l.text, MAX_CHARS).into_iter().map(move |t| line(t, l.color))).collect()
}

/// Where the parts of the popup go: the picture on the left, the text centred beside it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct PopupLayout {
    pub size: Vec2,
    pub icon: Rect,
    pub text: Rect,
}

/// `KMouseOver::Update`: font 12 is 6 px per character and 13 px per line.
pub fn popup_layout(lines: &[TipLine], icon: Vec2) -> PopupLayout {
    let widest = lines.iter().map(|l| text_columns(&l.text)).max().unwrap_or(0).max(MIN_CHARS);
    let text = Vec2::new(widest as f32 * FONT / 2.0, lines.len() as f32 * LINE_H);
    // The picture has a frame of 1 px.
    let frame = if icon == Vec2::ZERO { Vec2::ZERO } else { icon + Vec2::splat(2.0) };
    let icon_column = if icon == Vec2::ZERO { 0.0 } else { frame.x + INDENT };
    let inside = text.y.max(frame.y);
    // Whole tiles, so that the pattern of the border is not cut.
    let width = ((INDENT * 2.0 + icon_column + text.x) / BORDER.x).ceil() * BORDER.x;
    let text_left = INDENT + icon_column;
    let middle = |h: f32| BORDER.y + ((inside - h) / 2.0).floor();
    PopupLayout {
        size: Vec2::new(width, inside + BORDER.y * 2.0),
        icon: Rect::from_corners(Vec2::new(INDENT, BORDER.y), Vec2::new(INDENT, BORDER.y) + frame),
        text: Rect::new(text_left, middle(text.y), width - INDENT, middle(text.y) + text.y),
    }
}

/// `ALW_GetWndPosition`: centred on the cursor, above it in the lower half of the screen and
/// below it in the upper half, then kept inside the screen.
pub fn popup_position(cursor: Vec2, size: Vec2, screen: Vec2) -> Vec2 {
    let x = (cursor.x - size.x / 2.0).min(screen.x - size.x).max(0.0);
    let y = if cursor.y > (screen.y - CURSOR_H) / 2.0 { cursor.y - size.y } else { cursor.y + CURSOR_H };
    Vec2::new(x.floor(), y.min(screen.y - size.y).max(0.0).floor())
}

/// `KWndObjectMatrix::DropObject`: the item is centred on the cell under the cursor, then
/// kept inside the grid. Returns its top left cell.
pub fn put_down_cell(item: &ClientItem, cell: (u8, u8)) -> (u8, u8) {
    let (w, h) = item.dims();
    let first = |at: u8, size: usize, grid: usize| (at as usize + size.div_ceil(2)).min(grid).saturating_sub(size) as u8;
    (first(cell.0, w, BAG_GRID_W), first(cell.1, h, BAG_GRID_H))
}

/// The cells that a carried item would take in a grid.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct DropPreview {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    pub ok: bool,
}

impl DropPreview {
    /// `cell` is the one under the cursor. `from` is the grid the item comes from with its
    /// number of pages, or `None` when the item is moved inside `items`, which has `tabs` pages.
    pub fn new(
        item: &ClientItem,
        (items, tabs): (&[ClientItem], u8),
        tab: u8,
        cell: (u8, u8),
        from: Option<(&[ClientItem], u8)>,
    ) -> Self {
        let own = from.is_none().then_some(item.uid);
        let cell = put_down_cell(item, cell);
        let (x, y) = (cell.0 as usize, cell.1 as usize);
        let (w, h) = item.dims();
        // The server adds a stack to the same item in that cell.
        let stacks = |it: &ClientItem, i: usize| {
            let (ix, iy) = item_grid_pos(it, i, BAG_GRID_W, BAG_GRID_H);
            let (iw, ih) = it.dims();
            it.grid_tab == tab
                && own != Some(it.uid)
                && matches!(item.genre, 1 | 5)
                && (it.genre, it.detail, it.particular, it.level)
                    == (item.genre, item.detail, item.particular, item.level)
                && (ix..ix + iw).contains(&x)
                && (iy..iy + ih).contains(&y)
        };
        let ok = grid_can_place_items(items, tab, BAG_GRID_W, BAG_GRID_H, x, y, w, h, own)
            || items.iter().enumerate().any(|(i, it)| stacks(it, i))
            || Self::exchanges(item, (items, tabs), (tab, x, y), from);
        Self { x, y, w, h, ok }
    }

    /// The server puts the only item in the way in the old place of `item`, or in the first
    /// free place of the grid `item` comes from (`plan_exchange` in the GameServer).
    fn exchanges(
        item: &ClientItem,
        (items, tabs): (&[ClientItem], u8),
        (tab, x, y): (u8, usize, usize),
        from: Option<(&[ClientItem], u8)>,
    ) -> bool {
        let (w, h) = item.dims();
        let fits = |items: &[ClientItem], tab, x, y, (w, h)| {
            grid_can_place_items(items, tab, BAG_GRID_W, BAG_GRID_H, x, y, w, h, None)
        };
        if x + w > BAG_GRID_W || y + h > BAG_GRID_H {
            return false;
        }
        let mut in_the_way =
            items.iter().filter(|i| i.uid != item.uid && !fits(std::slice::from_ref(*i), tab, x, y, (w, h)));
        let (Some(other), None) = (in_the_way.next(), in_the_way.next()) else { return false };
        let (source, tabs) = from.unwrap_or((items, tabs));
        let mut after: Vec<ClientItem> =
            source.iter().filter(|i| i.uid != item.uid && i.uid != other.uid).cloned().collect();
        if from.is_none() {
            after.push(ClientItem { grid_tab: tab, grid_x: x as u8, grid_y: y as u8, ..item.clone() });
        }
        (0..tabs).any(|t| {
            (0..BAG_GRID_H).any(|y| (0..BAG_GRID_W).any(|x| fits(&after, t, x, y, other.dims())))
        })
    }

    /// Colour of the cells `x..x + w`, `y..y + h` when the carried item covers any of them.
    pub fn color_over(&self, x: usize, y: usize, w: usize, h: usize) -> Option<Color> {
        let hit = x < self.x + self.w && self.x < x + w && y < self.y + self.h && self.y < y + h;
        hit.then_some(if self.ok { CELL_PUT_DOWN } else { CELL_REFUSED })
    }
}

/// The item on the mouse. While there is one, it is drawn and the cursor is hidden.
pub fn carried_item<'a>(f: &Form, inv: &'a InventoryState, p0: &'a P0State) -> Option<&'a ClientItem> {
    inv.find_held_item(&p0.box_items).filter(|_| f.in_game)
}

/// Lets go of the carried item when its window closes, a shop opens, the player dies or talks,
/// or the right button is clicked anywhere. The item never left its grid, so nothing is sent.
#[allow(clippy::too_many_arguments)]
pub fn release_held_item(
    mouse: Res<ButtonInput<MouseButton>>,
    f: Res<Form>,
    ui_state: Res<InGameUiState>,
    dialog: Res<DialogState>,
    shop: Res<ShopState>,
    mut p0: ResMut<P0State>,
    mut inv: ResMut<InventoryState>,
    mut shop_was_open: Local<bool>,
) {
    let shop_opened = shop.open && !*shop_was_open;
    *shop_was_open = shop.open;
    let Some(held) = inv.held else { return };
    let window_open = match held.origin {
        HeldOrigin::Bag => ui_state.inventory_open,
        HeldOrigin::StoreBox => p0.box_open,
    };
    if !f.in_game
        || !window_open
        || shop_opened
        || dialog.open
        || dialog.dead
        || mouse.just_released(MouseButton::Right)
        || inv.find_held_item(&p0.box_items).is_none()
    {
        inv.held = None;
        p0.ui_dirty = true;
    }
}

#[derive(Component)]
pub struct ItemHoverPanel;

#[derive(Component)]
pub struct CarriedItemIcon;

pub fn spawn_item_hover(commands: &mut Commands) {
    let hidden = || Node { position_type: PositionType::Absolute, display: Display::None, ..default() };
    // Neither has a `UiSurface`, so the mouse goes through both.
    commands.spawn((hidden(), ImageNode::default(), GlobalZIndex(UiLayer::CARRIED_ITEM), CarriedItemIcon));
    commands.spawn((hidden(), BackgroundColor(BACKGROUND), GlobalZIndex(UiLayer::TOOLTIP), ItemHoverPanel));
}

pub fn sync_carried_item(
    f: Res<Form>,
    inv: Res<InventoryState>,
    p0: Res<P0State>,
    pointer: Res<UiPointerState>,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut cache: Local<HashMap<String, Handle<Image>>>,
    mut icon: Query<(&mut Node, &mut ImageNode), With<CarriedItemIcon>>,
) {
    for (mut node, mut img) in &mut icon {
        let shown = carried_item(&f, &inv, &p0).zip(pointer.cursor_logical);
        let Some((item, at)) = shown else {
            if node.display != Display::None {
                node.display = Display::None;
            }
            continue;
        };
        node.display = Display::Flex;
        // `CoreDrawGameObj`: the cursor is hidden, so the middle of the item is what the player aims with.
        let size = icon_size(item.dims());
        node.left = Val::Px((at.x - size.x / 2.0).floor());
        node.top = Val::Px((at.y - size.y / 2.0).floor());
        node.width = Val::Px(size.x);
        node.height = Val::Px(size.y);
        if let Some(h) = load_icon(&files, &mut images, &mut cache, &item.icon) {
            if img.image != h {
                img.image = h;
            }
        }
    }
}

/// Size of an item picture on the screen.
fn icon_size((w, h): (usize, usize)) -> Vec2 {
    let (_, _, px_w, px_h) = item_rect(0, 0, w, h);
    (Vec2::new(px_w - 2.0, px_h - 2.0) * SCALE).floor()
}

/// What the popup describes. A new one takes a new place; the same one stays where it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HoverTarget {
    Worn(usize),
    Item(u32),
    QuickSlot(u8),
}

#[derive(Default)]
pub struct ShownPopup {
    target: Option<HoverTarget>,
    cursor: Vec2,
    tip: ItemTip,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct ItemTip {
    icon: String,
    cells: (usize, usize),
    lines: Vec<TipLine>,
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct HoverSources<'w, 's> {
    f: Res<'w, Form>,
    ui_state: Res<'w, InGameUiState>,
    stats: Res<'w, PlayerStats>,
    inv: Res<'w, InventoryState>,
    p0: Res<'w, P0State>,
    shop: Res<'w, ShopState>,
    pointer: Res<'w, UiPointerState>,
    potions: Res<'w, PotionCatalog>,
    stories: Res<'w, ItemStories>,
    hud_btns: Query<'w, 's, &'static HudBtn>,
}

impl HoverSources<'_, '_> {
    fn describe(&self, item: &ClientItem, worn: Option<usize>) -> ItemTip {
        let trading = self.shop.open && worn.is_none();
        let lines = item_lines(item, self.stories.of(item), worn, &self.stats, trading);
        ItemTip { icon: item.icon.clone(), cells: item.dims(), lines: wrap_lines(lines) }
    }

    fn current(&self) -> Option<(HoverTarget, ItemTip)> {
        if !self.f.in_game {
            return None;
        }
        let of_item = |it: &ClientItem| Some((HoverTarget::Item(it.uid), self.describe(it, None)));
        if bag_or_status_has_pointer(&self.pointer) {
            match self.inv.hovered {
                Some(InvSlotRef::Equip(s)) => {
                    let it = self.inv.equipped.get(s)?.as_ref()?;
                    return Some((HoverTarget::Worn(s), self.describe(it, Some(s))));
                }
                Some(InvSlotRef::Bag(i)) => return of_item(self.inv.bag.get(i)?),
                None => {}
            }
        }
        if self.p0.box_open && self.pointer.allows(UiSurfaceKind::StoreBoxPanel) {
            let uid = self.p0.hovered_box_uid?;
            return of_item(self.p0.box_items.iter().find(|it| it.uid == uid)?);
        }
        if let Some(slot) = self.hovered_quick_slot() {
            let (genre, detail, level) = (*self.stats.quick_potions.get(slot as usize - 1)?)?;
            let in_bag = self
                .inv
                .bag
                .iter()
                .find(|it| it.genre == genre && (genre == 5 || (it.detail == detail as u16 && it.level == level)));
            let tip = match in_bag {
                Some(it) => self.describe(it, None),
                None => {
                    let (name, icon) = match genre {
                        5 => ("Thổ Địa Phù", ""),
                        _ => self.potions.0.get(&(detail, level)).map(|p| (p.name.as_str(), p.icon.as_str()))?,
                    };
                    ItemTip { icon: icon.into(), cells: (1, 1), lines: vec![line(name, WHITE)] }
                }
            };
            return Some((HoverTarget::QuickSlot(slot), tip));
        }
        if std::env::var_os("JX_SHOW_TIP").is_some() && self.ui_state.inventory_open {
            let worn = self.inv.equipped.iter().enumerate().find_map(|(s, it)| Some((s, it.as_ref()?)));
            return match worn {
                Some((s, it)) => Some((HoverTarget::Worn(s), self.describe(it, Some(s)))),
                None => of_item(self.inv.bag.first()?),
            };
        }
        None
    }

    fn hovered_quick_slot(&self) -> Option<u8> {
        self.hud_btns.iter().filter(|b| b.was_hot).find_map(|b| match b.action {
            HudBtnAction::UsePotion(slot) => Some(slot),
            _ => None,
        })
    }
}

pub fn sync_item_hover(
    mut commands: Commands,
    sources: HoverSources,
    layout: Res<UiLayoutMetrics>,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut cache: Local<HashMap<String, Handle<Image>>>,
    mut shown: Local<ShownPopup>,
    mut panel: Query<(Entity, &mut Node, &mut Visibility), With<ItemHoverPanel>>,
) {
    let Ok((entity, mut node, mut visibility)) = panel.single_mut() else { return };
    let Some((target, tip)) = sources.current() else {
        if node.display != Display::None {
            node.display = Display::None;
            *visibility = Visibility::Hidden;
        }
        shown.target = None;
        return;
    };
    // New text reaches the screen one frame after it is made; the box waits for it.
    if shown.target.is_some() && *visibility == Visibility::Hidden {
        *visibility = Visibility::Inherited;
    }
    let screen = Vec2::new(layout.win_w, layout.win_h);
    let moved = shown.target != Some(target);
    if moved {
        shown.cursor = sources.pointer.cursor_logical.unwrap_or(screen / 2.0);
    }
    if !moved && shown.tip == tip {
        return;
    }
    let icon = load_icon(&files, &mut images, &mut cache, &tip.icon);
    let border = load_icon(&files, &mut images, &mut cache, BORDER_IMAGE);
    let parts = popup_layout(&tip.lines, icon.as_ref().map_or(Vec2::ZERO, |_| icon_size(tip.cells)));
    let at = popup_position(shown.cursor, parts.size, screen);
    node.display = Display::Flex;
    node.left = Val::Px(at.x);
    node.top = Val::Px(at.y);
    node.width = Val::Px(parts.size.x);
    node.height = Val::Px(parts.size.y);
    let place = |r: Rect| Node {
        position_type: PositionType::Absolute,
        left: Val::Px(r.min.x),
        top: Val::Px(r.min.y),
        width: Val::Px(r.width()),
        height: Val::Px(r.height()),
        ..default()
    };
    commands.entity(entity).despawn_related::<Children>().with_children(|p| {
        if let Some(border) = border {
            for y in [0.0, parts.size.y - BORDER.y] {
                p.spawn((
                    place(Rect::new(0.0, y, parts.size.x, y + BORDER.y)),
                    ImageNode {
                        image: border.clone(),
                        image_mode: NodeImageMode::Tiled { tile_x: true, tile_y: false, stretch_value: 1.0 },
                        ..default()
                    },
                ));
            }
        }
        if let Some(icon) = icon {
            p.spawn((
                Node { border: UiRect::all(Val::Px(1.0)), ..place(parts.icon) },
                BorderColor::all(ICON_FRAME),
                BackgroundColor(ICON_BACK),
            ))
            .with_child((
                Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
                ImageNode::new(icon),
            ));
        }
        for (i, l) in tip.lines.iter().enumerate() {
            let top = parts.text.min.y + i as f32 * LINE_H;
            p.spawn((
                place(Rect::new(parts.text.min.x, top, parts.text.max.x, top + FONT)),
                BitmapText { text: l.text.clone(), color: l.color, align: Align::Center, ..default() },
            ));
        }
    });
    shown.target = Some(target);
    shown.tip = tip;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inv_ui::HeldItem;

    fn item(line: &str) -> ClientItem {
        ClientItem::parse_fields(&line.split_whitespace().collect::<Vec<_>>()).expect("item line")
    }

    /// uid detail particular series level req_level sex quality active min max def price magic icon genre name
    fn sword(quality: u8, active: u8, dur: i32, magic: &str) -> ClientItem {
        item(&format!("7 0 1 0 3 20 1 {quality} {active} 5 10 0 80 {magic} a.spr g0:1:{dur}:25:1:3:0:0 Kiem"))
    }

    fn find<'a>(lines: &'a [TipLine], text: &str) -> &'a TipLine {
        lines.iter().find(|l| l.text.contains(text)).unwrap_or_else(|| panic!("no {text:?} in {lines:?}"))
    }

    #[test]
    fn the_popup_sits_above_or_below_the_cursor_and_stays_on_the_screen() {
        let (size, screen) = (Vec2::new(200.0, 100.0), Vec2::new(800.0, 600.0));
        let at = |x: f32, y: f32| popup_position(Vec2::new(x, y), size, screen);
        assert_eq!(at(400.0, 284.0), Vec2::new(300.0, 316.0), "upper half: 32 px under the cursor");
        assert_eq!(at(400.0, 285.0), Vec2::new(300.0, 185.0), "lower half: on top of the cursor");
        assert_eq!(at(0.0, 0.0), Vec2::new(0.0, 32.0));
        assert_eq!(at(799.0, 0.0), Vec2::new(600.0, 32.0));
        assert_eq!(at(0.0, 599.0), Vec2::new(0.0, 499.0));
        assert_eq!(at(799.0, 599.0), Vec2::new(600.0, 499.0));
        let tall = popup_position(Vec2::new(400.0, 500.0), Vec2::new(200.0, 700.0), screen);
        assert_eq!(tall, Vec2::new(300.0, 0.0), "a popup taller than the screen shows its top");
    }

    #[test]
    fn the_popup_has_room_for_26_characters_and_the_picture() {
        let one = popup_layout(&[line("Kiếm", WHITE)], Vec2::ZERO);
        assert_eq!(one.size, Vec2::new(168.0, 13.0 + 18.0));
        assert_eq!(one.text, Rect::new(6.0, 9.0, 162.0, 22.0));
        // A tall picture makes room for itself and the text stays in the middle.
        let sword = popup_layout(&[line("Kiếm", WHITE), line("b", WHITE)], Vec2::new(32.0, 100.0));
        assert_eq!(sword.size, Vec2::new(216.0, 102.0 + 18.0));
        assert_eq!(sword.icon, Rect::new(6.0, 9.0, 40.0, 111.0));
        assert_eq!((sword.text.min, sword.text.max.x), (Vec2::new(46.0, 47.0), 210.0));
        for n in 1..60 {
            let p = popup_layout(&[line("a".repeat(n), WHITE)], Vec2::new(32.0, 32.0));
            assert_eq!(p.size.x % BORDER.x, 0.0);
            assert!(p.text.width() >= n as f32 * 6.0 && p.text.min.x > p.icon.max.x);
        }
    }

    #[test]
    fn a_long_story_wraps_and_keeps_its_colour() {
        let lines = wrap_lines(vec![line("Sắc nhọn khó bì, chém sắt đá cũng giống như chém vào bùn.", BLUE)]);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| text_columns(&l.text) <= MAX_CHARS && l.color == BLUE));
    }

    #[test]
    fn stories_come_from_the_tables_of_the_client() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        let stories = ItemStories::load(&Files::scan_with_pak(&root, None));
        let iron = item("7 0 0 0 1 1 -1 0 0 5 10 0 80 none a.spr g0:1:25:25:1:3:0:0 Kiem");
        assert!(stories.of(&iron).unwrap().starts_with("Loại kiếm nhỏ bằng sắt"));
        // Same numbers, but a golden item has a story of its own.
        let golden = item("7 0 0 0 10 1 -1 2 0 5 10 0 80 none a.spr g0:1:25:25:1:3:0:0 Vô_Gian_ỷ_Thiên_Kiếm");
        assert_eq!(stories.of(&golden), Some("Trang bị Hoàng Kim"));
        let lines = item_lines(&iron, stories.of(&iron), None, &PlayerStats::default(), false);
        assert!(lines[1].text.starts_with("Ngũ hành") && lines[2].text.starts_with("Loại kiếm"));
    }

    #[test]
    fn a_story_loses_its_tags_but_keeps_skill_names() {
        assert_eq!(story_text("<color=yellow>Một<enter>hai<color>"), "Một\nhai");
        assert_eq!(story_text("luyện tập <Phi Long Tại Thiên>."), "luyện tập <Phi Long Tại Thiên>.");
        assert_eq!(story_text("a < b"), "a < b");
        assert_eq!(story_text("天山冰蚕"), "");
    }

    #[test]
    fn the_name_colour_tells_white_magic_and_golden_items() {
        let stats = PlayerStats::default();
        let name = |it: &ClientItem| item_lines(it, None, None, &stats, false)[0].color;
        assert_eq!(name(&sword(0, 0, 25, "none")), WHITE);
        assert_eq!(name(&sword(1, 0, 25, "85:10")), BLUE);
        assert_eq!(name(&sword(2, 0, 25, "85:10")), YELLOW);
    }

    #[test]
    fn the_lines_follow_the_original_order_and_mark_what_the_player_lacks() {
        let mut stats = PlayerStats { level: 10, sex: 1, ..Default::default() };
        let it = sword(1, 0, 0, "85:10");
        let lines = item_lines(&it, None, None, &stats, true);
        let order: Vec<usize> = ["Giá:", "Ngũ hành", "Sát thương", "Độ bền", "Yêu cầu cấp", "Yêu cầu giới tính", "Sinh lực"]
            .iter()
            .map(|t| lines.iter().position(|l| l.text.contains(t)).unwrap_or_else(|| panic!("{t}")))
            .collect();
        assert!(order.is_sorted(), "{lines:?}");
        assert_eq!(find(&lines, "Độ bền").color, RED, "broken");
        assert_eq!(find(&lines, "Yêu cầu cấp").color, RED);
        assert_eq!(find(&lines, "Yêu cầu giới tính").color, WHITE);

        (stats.level, stats.sex) = (20, 0);
        let lines = item_lines(&it, None, None, &stats, false);
        assert!(!lines.iter().any(|l| l.text.contains("Giá:")), "no price outside a trade");
        assert_eq!(find(&lines, "Yêu cầu cấp").color, WHITE);
        assert_eq!(find(&lines, "Yêu cầu giới tính").color, RED);
    }

    #[test]
    fn a_golden_item_shows_its_accuracy_and_what_the_player_must_have() {
        let it = item("7 0 1 0 3 20 -1 2 0 5 10 0 80 139:2:53 a.spr g0:1:25:25:1:3:0:0:0:40:30:1:-15:0:0 Kiem");
        let mut stats = PlayerStats { strength: 40, dexterity: 29, faction: "shaolin".into(), ..Default::default() };
        let lines = item_lines(&it, None, None, &stats, false);
        assert_eq!(find(&lines, "Độ chính xác: -15%").color, WHITE);
        assert_eq!(find(&lines, "Yêu cầu sức mạnh: 40").color, WHITE);
        assert_eq!(find(&lines, "Yêu cầu thân pháp: 30").color, RED);
        assert_eq!(find(&lines, "Yêu cầu môn phái: Thiên Vương").color, RED);
        assert!(find(&lines, "Kỹ năng").text.ends_with("+2"));
        stats.faction = "tianwang".into();
        assert_eq!(find(&item_lines(&it, None, None, &stats, false), "môn phái").color, WHITE);
    }

    #[test]
    fn hidden_magic_lights_up_only_on_a_worn_item_that_is_activated() {
        let stats = PlayerStats::default();
        let it = sword(1, 1, 25, "85:10,89:20,97:3,98:4");
        let colors = |worn| {
            let lines = item_lines(&it, None, worn, &stats, false);
            ["Sinh lực", "Nội lực", "Sức mạnh", "Thân pháp"].map(|t| find(&lines, t).color)
        };
        assert_eq!(colors(Some(2)), [BLUE, BLUE, BLUE, DARK_BLUE]);
        assert_eq!(colors(None), [BLUE, DARK_BLUE, BLUE, DARK_BLUE]);
    }

    #[test]
    fn a_medicine_lists_its_effects_and_no_element() {
        let it = item("9 0 0 0 1 0 -1 0 0 0 0 0 40 153:10:100 p.spr g1:5 Kim_Sang");
        let lines = item_lines(&it, None, None, &PlayerStats::default(), false);
        assert_eq!(find(&lines, "Hồi sinh lực").color, BLUE);
        assert_eq!(find(&lines, "Số lượng: 5").color, WHITE);
        assert!(!lines.iter().any(|l| l.text.contains("Ngũ hành") || l.text.contains("Yêu cầu")));
    }

    #[test]
    fn an_item_is_put_down_around_the_cell_under_the_cursor() {
        let sized = |w: u8, h: u8| item(&format!("7 0 1 0 3 20 1 0 0 5 10 0 80 none a.spr g0:1:25:25:{w}:{h}:0:0 X"));
        assert_eq!(put_down_cell(&sized(1, 1), (3, 4)), (3, 4));
        assert_eq!(put_down_cell(&sized(1, 3), (3, 4)), (3, 3));
        assert_eq!(put_down_cell(&sized(2, 2), (3, 4)), (2, 3));
        assert_eq!(put_down_cell(&sized(2, 4), (0, 0)), (0, 0));
        assert_eq!(put_down_cell(&sized(2, 4), (5, 9)), (4, 6));
    }

    #[test]
    fn a_drop_is_golden_where_the_server_takes_it_and_red_elsewhere() {
        let potion = |uid: u32, x: u8| item(&format!("{uid} 0 0 0 1 0 -1 0 0 0 0 0 40 none p.spr g1:5:-1:0:1:1:{x}:0:0 P"));
        let blade = sword(0, 0, 25, "none");
        let items = [blade.clone(), potion(8, 2), potion(9, 3)];
        let drop = |it: &ClientItem, x, y| DropPreview::new(it, (&items, 1), 0, (x, y), None);
        assert!(drop(&blade, 4, 0).ok && drop(&blade, 0, 1).ok, "free cells and its own cells");
        assert!(drop(&blade, 2, 0).ok, "one potion makes room");
        let wide = ClientItem { width: 2, ..blade.clone() };
        assert!(!drop(&wide, 3, 0).ok, "two potions are in the way");
        assert!(drop(&blade, 4, 9).ok, "moved up to stay inside the grid");
        assert_eq!(drop(&blade, 4, 5).color_over(4, 4, 1, 1), Some(CELL_PUT_DOWN), "centred on the cursor");
        assert_eq!(drop(&blade, 4, 5).color_over(4, 7, 1, 1), None);
        assert!(drop(&items[1], 3, 0).ok, "the same potion takes the stack");
        assert!(drop(&items[1], 0, 2).ok, "the sword changes places with the potion");
        // From a grid that has no room for the sword.
        let full: Vec<ClientItem> = (0..60u8)
            .map(|i| ClientItem { uid: 100 + i as u32, grid_x: i % 6, grid_y: i / 6, ..potion(0, 0) })
            .collect();
        let held = &full[0];
        assert!(!DropPreview::new(held, (&items[..1], 3), 0, (0, 0), Some((&full, 1))).ok);
        assert!(DropPreview::new(held, (&items[..1], 3), 0, (0, 0), Some((&full, 2))).ok);
        let p = drop(&blade, 4, 0);
        assert_eq!(p.color_over(4, 2, 1, 1), Some(CELL_PUT_DOWN));
        assert_eq!(p.color_over(5, 0, 1, 1), None);
        assert_eq!(drop(&wide, 3, 0).color_over(2, 0, 1, 1), Some(CELL_REFUSED));
    }

    fn carrying(origin: HeldOrigin) -> (World, Schedule) {
        let mut world = World::new();
        world.init_resource::<ButtonInput<MouseButton>>();
        world.insert_resource(Form { in_game: true, ..Default::default() });
        world.insert_resource(InGameUiState { inventory_open: true, ..Default::default() });
        world.init_resource::<DialogState>();
        world.init_resource::<ShopState>();
        let it = sword(0, 0, 25, "none");
        world.insert_resource(P0State { box_open: true, box_items: vec![it.clone()], ..Default::default() });
        world.insert_resource(InventoryState {
            held: Some(HeldItem { origin, uid: it.uid }),
            bag: vec![it],
            ..Default::default()
        });
        let mut schedule = Schedule::default();
        schedule.add_systems(release_held_item);
        (world, schedule)
    }

    fn is_carrying(world: &World) -> bool {
        carried_item(world.resource::<Form>(), world.resource::<InventoryState>(), world.resource::<P0State>()).is_some()
    }

    /// The cursor is hidden exactly while `carried_item` gives an item.
    #[test]
    fn every_way_out_lets_go_of_the_item_and_shows_the_cursor() {
        use HeldOrigin::{Bag, StoreBox};
        type Change = fn(&mut World);
        let cases: [(&str, HeldOrigin, Change); 8] = [
            ("right click", Bag, |w| {
                let mut m = w.resource_mut::<ButtonInput<MouseButton>>();
                m.press(MouseButton::Right);
                m.release(MouseButton::Right);
            }),
            ("bag closed", Bag, |w| w.resource_mut::<InGameUiState>().inventory_open = false),
            ("chest closed", StoreBox, |w| w.resource_mut::<P0State>().box_open = false),
            ("shop opened", Bag, |w| w.resource_mut::<ShopState>().open = true),
            ("dead", Bag, |w| w.resource_mut::<DialogState>().dead = true),
            ("npc dialog", StoreBox, |w| w.resource_mut::<DialogState>().open = true),
            ("item gone", Bag, |w| w.resource_mut::<InventoryState>().bag.clear()),
            ("back to login", Bag, |w| w.resource_mut::<Form>().in_game = false),
        ];
        for (name, origin, change) in cases {
            let (mut world, mut schedule) = carrying(origin);
            schedule.run(&mut world);
            assert!(is_carrying(&world), "{name}: carried before");
            change(&mut world);
            schedule.run(&mut world);
            assert!(!is_carrying(&world) && world.resource::<InventoryState>().held.is_none(), "{name}");
        }
    }
}
