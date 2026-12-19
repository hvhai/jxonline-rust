//! Client equipment (10 worn slots) and personal bag (30 slots) window (`F4`).

use std::collections::HashMap;
use std::f32::consts::TAU;

use bevy::prelude::*;
use bevy::ui::{AngularColorStop, BorderGradient, ConicGradient, Gradient, UiPosition};

use crate::bitmap_font::BitmapText;
use crate::audio::{Audio, UiSound};
use crate::dialog_ui::DialogState;
use crate::files::Files;
use crate::hud_ui::{load_icon, InGameUiState, PlayerStats, UiBlocker, BORDER_DIM, BORDER_GOLD_HI};
use crate::bag_layout::{
    cell_rect, item_rect, money_text, tab_colors, tab_rect, xu_text, BagBtn, BAG_IMG, CELL, GOLD_ICON, GOLD_RECT, GOLD_RGB,
    GRID_LEFT, GRID_ROWS, GRID_TOP, GRID_W, MONEY_FONT, MONEY_ICON, MONEY_RECT, MONEY_RGB, SCALE,
    TAB_FONT, TAB_TEXT_RGB, TITLE_IMG, TITLE_LEFT, TITLE_TOP,
};
use crate::item_hover::{put_down_cell, DropPreview, CELL_MOUSE_OVER, CELL_PUT_DOWN};
use crate::p0_ui::P0State;
use crate::ui_manager::{
    UiLayer, UiPointerState, UiSurface, UiSurfaceKind,
};
use crate::Form;

pub const EQUIP_SLOT_COUNT: usize = 11;
pub const BAG_GRID_W: usize = 6;
pub const BAG_GRID_H: usize = 10;
pub const BAG_TABS: u8 = 5;
pub const BAG_CAPACITY: usize = BAG_GRID_W * BAG_GRID_H;


const BORDER_WHITE: Color = Color::srgb_u8(216, 216, 222);
const BORDER_BLUE: Color = Color::srgb_u8(90, 180, 255);
const BORDER_HOANG_KIM: Color = Color::srgb_u8(255, 212, 48);
// [Settings] BGBorderColor and BGSpriteColor in the VLOFFLINE item panels.
const HOANG_KIM_GLOW_BASE: Color = Color::srgb_u8(100, 80, 30);
const HOANG_KIM_GLOW_LIGHT: Color = Color::srgb_u8(243, 194, 70);
const ITEM_GLOW_PERIOD: f32 = 6.0;
const ITEM_GLOW_GAP: f32 = 1.0 / 3.0;
const BORDER_BROKEN: Color = Color::srgb_u8(235, 72, 72);
const BG_WHITE: Color = Color::srgba(0.18, 0.18, 0.20, 0.94);
const BG_WHITE_EQ: Color = Color::srgba(0.20, 0.20, 0.22, 0.56);
const BG_MAGIC: Color = Color::srgba(0.11, 0.16, 0.25, 0.96);
const BG_HOANG_KIM: Color = Color::srgba(0.30, 0.21, 0.03, 0.94);
const BG_HOANG_KIM_EQ: Color = Color::srgba(0.38, 0.27, 0.04, 0.62);
const BG_SELECTED_GREEN: Color = Color::srgba(0.14, 0.55, 0.24, 0.28);

pub const EQUIP_SLOT_LABELS: [&str; EQUIP_SLOT_COUNT] = [
    "Mũ",
    "Dây chuyền",
    "Vũ khí",
    "Áo",
    "Đai lưng",
    "Bao tay",
    "Nhẫn 1",
    "Nhẫn 2",
    "Ngọc bội",
    "Giày",
    "Ngựa",
];

const ACTIVATED_BY: [[usize; 2]; EQUIP_SLOT_COUNT] = [
    [3, 1], // 0 Mũ         <- Áo, Dây chuyền
    [4, 7], // 1 Dây chuyền <- Đai lưng, Nhẫn 2
    [1, 3], // 2 Vũ khí     <- Dây chuyền, Áo
    [7, 4], // 3 Áo         <- Nhẫn 2, Đai lưng
    [8, 5], // 4 Đai lưng   <- Ngọc bội, Bao tay
    [9, 6], // 5 Bao tay    <- Giày, Nhẫn 1
    [2, 0], // 6 Nhẫn 1     <- Vũ khí, Mũ
    [5, 8], // 7 Nhẫn 2     <- Bao tay, Ngọc bội
    [9, 6], // 8 Ngọc bội   <- Giày, Nhẫn 1
    [2, 0], // 9 Giày       <- Vũ khí, Mũ
    [3, 9], // 10 Ngựa      <- Áo, Giày
];

/// The two worn slots that wake the hidden lines of the item in `slot`.
pub fn activators(slot: usize) -> [usize; 2] {
    ACTIVATED_BY[slot]
}

pub fn series_name(s: u8) -> &'static str {
    match s {
        0 => "Kim",
        1 => "Mộc",
        2 => "Thủy",
        3 => "Hỏa",
        _ => "Thổ",
    }
}

pub fn accrued_by(dst: u8) -> u8 {
    match dst {
        0 => 4,
        1 => 2,
        2 => 0,
        3 => 1,
        4 => 3,
        _ => 0,
    }
}

pub fn equip_slot_for_detail(detail: u16) -> usize {
    match detail {
        0 | 1 => 2,
        2 => 3,
        3 => 6,
        4 => 1,
        5 => 9,
        6 => 4,
        7 => 0,
        8 => 5,
        9 => 8,
        _ => 0,
    }
}

pub fn format_magic_line(attr_id: u16, val: i32) -> String {
    match attr_id {
        42 => format!("Giảm yêu cầu trang bị -{val}%"),
        43 => "Không thể phá hủy".into(),
        58 => format!("Bỏ qua né tránh đối phương {val}%"),
        85 => format!("Sinh lực tối đa +{val}"),
        88 => format!("Phục hồi sinh lực +{val}"),
        89 => format!("Nội lực tối đa +{val}"),
        92 => format!("Phục hồi nội lực +{val}"),
        93 => format!("Thể lực tối đa +{val}"),
        96 => format!("Phục hồi thể lực +{val}"),
        97 => format!("Sức mạnh +{val}"),
        98 => format!("Thân pháp +{val}"),
        99 => format!("Sinh khí +{val}"),
        100 => format!("Nội công +{val}"),
        101 => format!("Kháng độc +{val}%"),
        102 => format!("Kháng hỏa +{val}%"),
        103 => format!("Kháng lôi +{val}%"),
        104 => format!("Phòng thủ vật lý +{val}%"),
        105 => format!("Kháng băng +{val}%"),
        106 => format!("Thời gian làm chậm -{val}%"),
        108 => format!("Thời gian trúng độc -{val}%"),
        110 => format!("Thời gian choáng -{val}%"),
        111 => format!("Tốc độ di chuyển +{val}%"),
        112 => format!("Tầm nhìn ban đêm +{val}"),
        113 => format!("Thời gian phục hồi +{val}%"),
        114 => format!("Kháng tất cả +{val}%"),
        115 => format!("Tốc độ đánh ngoại công +{val}%"),
        116 => format!("Tốc độ xuất chiêu nội công +{val}%"),
        117 => format!("Phản đòn cận chiến +{val}"),
        121 => format!("Sát thương vật lý +{val}"),
        122 => format!("Hỏa sát ngoại công +{val}"),
        123 => format!("Băng sát ngoại công +{val}"),
        124 => format!("Lôi sát ngoại công +{val}"),
        125 => format!("Độc sát ngoại công +{val}"),
        126 => format!("Sát thương vật lý +{val}%"),
        134 => format!("Chuyển hóa sát thương thành nội lực +{val}%"),
        135 => format!("May mắn +{val}%"),
        136 => format!("Hút sinh lực {val}%"),
        137 => format!("Hút nội lực {val}%"),
        139 => format!("Kỹ năng vốn có +{val}"),
        140 => format!("Kỹ năng hệ Kim +{val}"),
        141 => format!("Kỹ năng hệ Mộc +{val}"),
        142 => format!("Kỹ năng hệ Thủy +{val}"),
        143 => format!("Kỹ năng hệ Hỏa +{val}"),
        144 => format!("Kỹ năng hệ Thổ +{val}"),
        150 => format!("Né tránh +{val}"),
        118 => format!("Phản đòn cận chiến +{val}%"),
        119 => format!("Phản đòn tầm xa +{val}"),
        120 => format!("Phản đòn tầm xa +{val}%"),
        146 => format!("Tỷ lệ chí mạng +{val}%"),
        164 => format!("Tăng sát thương độc +{val}%"),
        176 => format!("Tăng điểm kinh nghiệm +{val}%"),
        168 => format!("Sát thương vật lý nội công +{val}"),
        169 => format!("Băng sát nội công +{val}"),
        170 => format!("Hỏa sát nội công +{val}"),
        171 => format!("Lôi sát nội công +{val}"),
        172 => format!("Độc sát nội công +{val}"),
        166 => format!("Độ chính xác +{val}"),
        _ => format!("Thuộc tính ({attr_id}) +{val}"),
    }
}

pub fn format_magic_line_with_param3(attr_id: u16, val: i32, param3: i32) -> String {
    if attr_id == 139 && param3 > 0 {
        let sname = crate::vi::skill_name(param3 as u16, "");
        if !sname.is_empty() {
            return format!("Kỹ năng {sname} +{val}");
        }
        return format!("Kỹ năng #{param3} +{val}");
    }
    format_magic_line(attr_id, val)
}

pub fn faction_label(fid: u8) -> &'static str {
    match fid {
        0 => "Thiếu Lâm",
        1 => "Thiên Vương",
        2 => "Đường Môn",
        3 => "Ngũ Độc",
        4 => "Nga Mi",
        5 => "Thúy Yên",
        6 => "Cái Bang",
        7 => "Thiên Nhẫn",
        8 => "Võ Đang",
        9 => "Côn Lôn",
        _ => "Môn phái",
    }
}

pub fn client_faction_id(faction: &str) -> Option<u8> {
    match faction {
        "少林派" | "shaolin" | "thieulam" => Some(0),
        "天王帮" | "tianwang" | "thienvuong" => Some(1),
        "唐门" | "tangmen" | "duongmon" => Some(2),
        "五毒教" | "wudu" | "ngudoc" => Some(3),
        "峨嵋派" | "emei" | "ngami" => Some(4),
        "翠烟门" | "cuiyan" | "thuyyen" => Some(5),
        "丐帮" | "gaibang" | "caibang" => Some(6),
        "天忍教" | "tianren" | "thiennhan" => Some(7),
        "武当派" | "wudang" | "vodang" => Some(8),
        "昆仑派" | "kunlun" | "conlon" => Some(9),
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct ClientItem {
    pub uid: u32,
    pub genre: u8,
    pub count: u16,
    pub price: i32,
    pub detail: u16,
    pub particular: u16,
    pub series: u8,
    pub level: i32,
    pub req_level: i32,
    pub req_sex: Option<u8>,
    pub req_str: i32,
    pub req_dex: i32,
    pub req_faction: Option<u8>,
    pub quality: u8,
    pub active_count: u8,
    pub min_dmg: i32,
    pub max_dmg: i32,
    pub defense: i32,
    pub attack_rating_pct: i32,
    pub durability: i32,
    pub max_durability: i32,
    pub width: u8,
    pub height: u8,
    pub grid_x: u8,
    pub grid_y: u8,
    pub grid_tab: u8,
    pub gold_set_id: u16,
    pub gold_set_total: u8,
    pub magic: Vec<(u16, i32)>,
    pub magic_times: Vec<i32>,
    pub icon: String,
    pub name: String,
}

impl ClientItem {
    pub fn dims(&self) -> (usize, usize) {
        (self.width.max(1) as usize, self.height.max(1) as usize)
    }

    pub fn is_broken(&self) -> bool {
        self.genre == 0 && self.max_durability > 0 && self.durability == 0
    }

    pub(crate) fn has_border_glow(&self) -> bool {
        self.genre == 0 && self.quality >= 2 && !self.is_broken()
    }

    pub fn is_indestructible(&self) -> bool {
        self.magic.iter().any(|&(a, _)| a == 43) || (self.max_durability > 0 && self.durability < 0)
    }

    /// Mirrors `KBuySell::Sell` (`KBuySell.cpp:217`): quest items (`genre == 4`) cannot be sold.
    pub fn is_sellable(&self) -> bool {
        self.genre != 4
    }

    /// Mirrors `KBuySell::Sell` (`KBuySell.cpp:225-228`, `BUY_SELL_SCALE = 4`): `(price / 4).max(1)` per unit.
    pub fn sell_price(&self) -> i32 {
        if !self.is_sellable() {
            return 0;
        }
        let unit = (self.price / 4).max(1);
        unit.saturating_mul(self.count.max(1) as i32)
    }

    pub fn parse_fields(p: &[&str]) -> Option<Self> {
        if p.len() < 16 {
            return None;
        }
        let n = |i: usize| p[i].parse::<i32>().ok();
        let uid = p[0].parse::<u32>().ok()?;
        let detail = n(1)?.clamp(0, u16::MAX as i32) as u16;
        let particular = n(2)?.clamp(0, u16::MAX as i32) as u16;
        let series = n(3)?.clamp(0, 4) as u8;
        let req_sex = match n(6)? {
            0 => Some(0),
            1 => Some(1),
            _ => None,
        };
        let price = n(12)?;
        let mut magic = Vec::new();
        let mut magic_times = Vec::new();
        if p[13] != "none" {
            for tok in p[13].split(',') {
                let mut parts = tok.split(':');
                let Some(a) = parts.next().and_then(|s| s.parse::<u16>().ok()) else {
                    continue;
                };
                let Some(v) = parts.next().and_then(|s| s.parse::<i32>().ok()) else {
                    continue;
                };
                let t = parts.next().and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                magic.push((a, v));
                magic_times.push(t);
            }
        }
        let icon_raw = p[14];
        let icon = if icon_raw == "none" {
            String::new()
        } else {
            icon_raw.to_string()
        };
        let (
            genre,
            count,
            durability,
            max_durability,
            width,
            height,
            grid_x,
            grid_y,
            grid_tab,
            req_str,
            req_dex,
            req_faction,
            attack_rating_pct,
            gold_set_id,
            gold_set_total,
            name_start,
        ) = if let Some(rest) = p[15].strip_prefix('g') {
            let segs: Vec<&str> = rest.split(':').collect();
            if segs.len() >= 2 {
                if let (Ok(g), Ok(c)) = (segs[0].parse::<u8>(), segs[1].parse::<u16>()) {
                    let dur = segs.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(-1);
                    let max_dur = segs.get(3).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                    let w = segs
                        .get(4)
                        .and_then(|s| s.parse::<u8>().ok())
                        .unwrap_or(1)
                        .clamp(1, BAG_GRID_W as u8);
                    let h = segs
                        .get(5)
                        .and_then(|s| s.parse::<u8>().ok())
                        .unwrap_or(1)
                        .clamp(1, BAG_GRID_H as u8);
                    let gx = segs.get(6).and_then(|s| s.parse::<u8>().ok()).unwrap_or(u8::MAX);
                    let gy = segs.get(7).and_then(|s| s.parse::<u8>().ok()).unwrap_or(u8::MAX);
                    let gtab = segs.get(8).and_then(|s| s.parse::<u8>().ok()).unwrap_or(0);
                    let r_str = segs.get(9).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0).max(0);
                    let r_dex = segs.get(10).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0).max(0);
                    let r_fac = segs
                        .get(11)
                        .and_then(|s| s.parse::<i32>().ok())
                        .and_then(|v| if (0..=9).contains(&v) { Some(v as u8) } else { None });
                    let ar_pct = segs.get(12).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
                    let gset = segs.get(13).and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
                    let gtot = segs.get(14).and_then(|s| s.parse::<u8>().ok()).unwrap_or(0);
                    (
                        g,
                        c.max(1),
                        dur,
                        max_dur,
                        w,
                        h,
                        gx,
                        gy,
                        gtab,
                        r_str,
                        r_dex,
                        r_fac,
                        ar_pct,
                        gset,
                        gtot,
                        16usize,
                    )
                } else {
                    (0u8, 1u16, -1i32, 0i32, 1u8, 1u8, u8::MAX, u8::MAX, 0u8, 0, 0, None, 0, 0, 0, 15usize)
                }
            } else {
                (0u8, 1u16, -1i32, 0i32, 1u8, 1u8, u8::MAX, u8::MAX, 0u8, 0, 0, None, 0, 0, 0, 15usize)
            }
        } else {
            (0u8, 1u16, -1i32, 0i32, 1u8, 1u8, u8::MAX, u8::MAX, 0u8, 0, 0, None, 0, 0, 0, 15usize)
        };
        let name = if name_start < p.len() {
            crate::vi::item_name(&p[name_start..].join(" ").replace('_', " "))
        } else {
            "Vật phẩm".to_string()
        };
        Some(Self {
            uid,
            genre,
            count,
            price,
            detail,
            particular,
            series,
            level: n(4)?,
            req_level: n(5)?,
            req_sex,
            req_str,
            req_dex,
            req_faction,
            quality: n(7)?.clamp(0, 3) as u8,
            active_count: n(8)?.clamp(0, 3) as u8,
            min_dmg: n(9)?,
            max_dmg: n(10)?,
            defense: n(11)?,
            attack_rating_pct,
            durability,
            max_durability,
            width,
            height,
            grid_x,
            grid_y,
            grid_tab,
            gold_set_id,
            gold_set_total,
            magic,
            magic_times,
            icon,
            name,
        })
    }

    pub fn format_medicine_effect(&self, idx: usize) -> Option<String> {
        let &(attr_id, rate) = self.magic.get(idx)?;
        let frames = self.magic_times.get(idx).copied().unwrap_or(0).max(1);
        let secs = frames as f32 / 18.0;
        let ticks = (frames / 10).max(1);
        let total = rate * ticks;
        Some(match attr_id {
            153 => format!("Hồi sinh lực +{rate}/0.56s trong {secs:.1}s (Tổng +{total})"),
            154 => format!("Hồi nội lực +{rate}/0.56s trong {secs:.1}s (Tổng +{total})"),
            95 => format!("Hồi thể lực +{rate}/0.56s trong {secs:.1}s (Tổng +{total})"),
            109 => format!("Giải độc (hiệu lực {rate})"),
            _ => format_magic_line(attr_id, rate),
        })
    }

    pub fn req_sex_label(&self) -> Option<&'static str> {
        match self.req_sex {
            Some(0) => Some("Nam"),
            Some(1) => Some("Nữ"),
            _ => None,
        }
    }

    pub fn stats_summary(&self) -> String {
        if self.genre == 1 {
            return format!(
                "Dược phẩm x{} · Giá {}l · Click trái: Uống",
                self.count, self.price
            );
        }
        let mut s = Vec::new();
        if self.max_dmg > 0 {
            s.push(format!("ST {}-{}", self.min_dmg, self.max_dmg));
        }
        if self.defense > 0 {
            s.push(format!("Né +{}", self.defense));
        }
        if self.max_durability > 0 {
            if self.is_indestructible() {
                s.push("Bền: không hỏng".to_string());
            } else {
                s.push(format!("Bền {}/{}", self.durability.max(0), self.max_durability));
            }
        }
        if !self.magic.is_empty() {
            let vis = (self.magic.len() + 1) / 2;
            let hid = self.magic.len() / 2;
            s.push(format!("{vis} hiện/{hid} ẩn"));
        }
        s.push(format!("Hệ {}", series_name(self.series)));
        s.push(format!("Cần Lv.{}", self.req_level));
        if let Some(sex_lbl) = self.req_sex_label() {
            s.push(sex_lbl.to_string());
        }
        s.join(" · ")
    }
}

/// The equipment slots are in the status window (spec R6), and the bag code drives them,
/// so that code runs while the bag or the status window is open.
pub fn equip_slots_live(inventory_open: bool, status_open: bool) -> bool {
    inventory_open || status_open
}

/// Spec R6a (`ThrowAwayItem` of `ShortcutKey.cpp`): a left press on the game world, outside
/// every window, while a bag item is held, drops that item. Returns its uid.
pub fn world_click_drop(held: Option<HeldItem>, pressed: bool, over_ui: bool) -> Option<u32> {
    held.filter(|h| pressed && !over_ui && h.origin == HeldOrigin::Bag).map(|h| h.uid)
}

pub fn grid_used_cells(items: &[ClientItem]) -> usize {
    items
        .iter()
        .map(|it| {
            let (w, h) = it.dims();
            w * h
        })
        .sum()
}

pub fn grid_can_place_items(
    items: &[ClientItem],
    tab: u8,
    grid_w: usize,
    grid_h: usize,
    gx: usize,
    gy: usize,
    w: usize,
    h: usize,
    ignore_uid: Option<u32>,
) -> bool {
    if w == 0 || h == 0 || gx + w > grid_w || gy + h > grid_h {
        return false;
    }
    for (idx, it) in items.iter().enumerate() {
        if it.grid_tab != tab || ignore_uid == Some(it.uid) {
            continue;
        }
        let (ix, iy) = item_grid_pos(it, idx, grid_w, grid_h);
        let (iw, ih) = it.dims();
        let ox = gx < ix + iw && ix < gx + w;
        let oy = gy < iy + ih && iy < gy + h;
        if ox && oy {
            return false;
        }
    }
    true
}

/// The bag window and the status window (its equipment slots) both belong to the bag
/// code: it takes the pointer when either of them is the top surface under it.
pub fn bag_or_status_has_pointer(p: &UiPointerState) -> bool {
    p.allows(UiSurfaceKind::InventoryPanel) || p.allows(UiSurfaceKind::StatusPanel)
}

/// Bag indices of the items on page `tab`, in bag order. Grid tile `k` shows item
/// `page_items(..)[k]`; a page has at most `BAG_CAPACITY` items (one per cell).
pub fn page_items(bag: &[ClientItem], tab: u8) -> Vec<usize> {
    bag.iter().enumerate().filter(|(_, it)| it.grid_tab == tab).map(|(i, _)| i).take(BAG_CAPACITY).collect()
}

pub fn item_grid_pos(it: &ClientItem, fallback_idx: usize, grid_w: usize, grid_h: usize) -> (usize, usize) {
    let (w, h) = it.dims();
    if it.grid_x != u8::MAX && it.grid_y != u8::MAX {
        let gx = (it.grid_x as usize).min(grid_w.saturating_sub(w));
        let gy = (it.grid_y as usize).min(grid_h.saturating_sub(h));
        (gx, gy)
    } else {
        let gx = (fallback_idx % grid_w).min(grid_w.saturating_sub(w));
        let gy = (fallback_idx / grid_w).min(grid_h.saturating_sub(h));
        (gx, gy)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum HeldOrigin {
    Bag,
    StoreBox,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HeldItem {
    pub origin: HeldOrigin,
    pub uid: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InvSlotRef {
    Equip(usize),
    Bag(usize),
}

#[derive(Resource, Default)]
pub struct InventoryState {
    pub equipped: [Option<ClientItem>; EQUIP_SLOT_COUNT],
    pub bag: Vec<ClientItem>,
    pub active_tab: u8,
    pub incoming_eq: [Option<ClientItem>; EQUIP_SLOT_COUNT],
    pub incoming_bag: Vec<ClientItem>,
    pub hovered: Option<InvSlotRef>,
    pub hovered_bag_cell: Option<(u8, u8)>,
    pub selected_bag_uid: Option<u32>,
    pub held: Option<HeldItem>,
    pub click_consumed: bool,
    pub pending_equip: Option<(u32, Option<usize>)>,
    pub pending_box_equip: Option<(u32, Option<usize>)>,
    pub pending_unequip: Option<usize>,
    pub pending_drop: Option<u32>,
    pub pending_sell: Option<u32>,
    pub pending_use_item: Option<u32>,
    pub pending_bag_move: Option<(u32, u8, u8, u8)>,
    pub pending_box_put: Option<(u32, Option<(u8, u8, u8)>)>,
    pub pending_box_take: Option<(u32, Option<(u8, u8, u8)>)>,
    pub pending_bind_potion: Option<(u8, u8, u8, i32)>,
}

impl InventoryState {
    pub fn find_held_item<'a>(&'a self, box_items: &'a [ClientItem]) -> Option<&'a ClientItem> {
        let held = self.held?;
        match held.origin {
            HeldOrigin::Bag => self.bag.iter().find(|i| i.uid == held.uid),
            HeldOrigin::StoreBox => box_items.iter().find(|i| i.uid == held.uid),
        }
    }

    pub fn hovered_is_medicine(&self) -> bool {
        matches!(self.hovered, Some(InvSlotRef::Bag(idx)) if self.bag.get(idx).is_some_and(|i| i.genre == 1))
    }

    /// Kingsoft `EqtLimit` weapon code for the currently equipped weapon (slot 2):
    /// `-1` if unarmed, otherwise `detail * 100 + particular`
    /// (`0`=Kiếm, `1`=Đao, `2`=Côn, `3`=Thương, `4`=Chùy, `5`=Song Đao, `100`=Phi Tiêu, `101`=Phi Đao, `102`=Tụ Tiễn/Nỏ).
    pub fn equipped_weapon_code(&self) -> i32 {
        match &self.equipped[2] {
            Some(it) if it.detail <= 1 => (it.detail as i32) * 100 + (it.particular as i32),
            _ => -1,
        }
    }
}

#[derive(Component)]
pub struct InventoryPanel;

#[derive(Component)]
pub struct InvEquipSlotBtn(pub usize);

#[derive(Component)]
pub struct InvBagTabBtn(pub u8);

#[derive(Component)]
pub struct InvBagCell(pub u8, pub u8);

#[derive(Component)]
/// Grid tile `k` of the active page; it shows the bag item `page_items(..)[k]`.
pub struct InvBagSlotBtn(pub usize);

#[derive(Component)]
pub struct InvEquipIcon(pub usize);

#[derive(Component)]
pub struct InvBagIcon(pub usize);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InvTextKind {
    Money,
    Xu,
    BagCount(usize),
}

#[derive(Component)]
pub struct InvTextTag(pub InvTextKind);

fn rgb((r, g, b): (u8, u8, u8)) -> Color {
    Color::srgb_u8(r, g, b)
}

/// A sprite at its own size, placed at ini pixels (`left`, `top`) of the window.
fn spawn_spr_at(w: &mut ChildSpawnerCommands, files: &Files, images: &mut Assets<Image>, path: &str, left: f32, top: f32) {
    let Some(spr) = files.spr(path) else { return };
    let Some(h) = crate::ui::load_spr_frame(files, images, path, 0) else { return };
    w.spawn((
        ImageNode::new(h),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(left * SCALE),
            top: Val::Px(top * SCALE),
            width: Val::Px(spr.width as f32 * SCALE),
            height: Val::Px(spr.height as f32 * SCALE),
            ..default()
        },
    ));
}

/// A text line centred in an ini rect.
fn spawn_ini_text(
    w: &mut ChildSpawnerCommands,
    r: (f32, f32, f32, f32),
    size: f32,
    color: (u8, u8, u8),
    text: &str,
    tag: impl Bundle,
) {
    let (l, t, rw, rh) = r;
    w.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(l * SCALE),
        top: Val::Px(t * SCALE),
        width: Val::Px(rw * SCALE),
        height: Val::Px(rh * SCALE),
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        overflow: Overflow::clip(),
        ..default()
    })
    .with_children(|c| {
        c.spawn((
            BitmapText::label(text, size * SCALE, rgb(color)),
            tag,
        ));
    });
}

/// The VLOFFLINE bag window (`UiItem.ini`, spec R2 to R4) in the Right Dock.
pub fn spawn_inventory_panel(
    commands: &mut Commands,
    files: &Files,
    images: &mut Assets<Image>,
    open: bool,
) {
    let bg = crate::ui::load_spr_frame(files, images, BAG_IMG, 0);
    let mut root = commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(6.0),
            top: Val::Px(54.0),
            width: Val::Px(crate::ui_manager::INV_PANEL_W),
            height: Val::Px(crate::ui_manager::INV_PANEL_H),
            display: if open { Display::Flex } else { Display::None },
            ..default()
        },
        GlobalZIndex(UiLayer::DOCK_RIGHT),
        UiBlocker,
        UiSurface::new(UiSurfaceKind::InventoryPanel, UiLayer::DOCK_RIGHT),
        InventoryPanel,
    ));
    match bg {
        Some(h) => root.insert(ImageNode::new(h)),
        None => root.insert(BackgroundColor(Color::srgba(0.11, 0.11, 0.10, 0.96))),
    };
    root.with_children(|w| {
        spawn_spr_at(w, files, images, TITLE_IMG, TITLE_LEFT, TITLE_TOP);

        // Page tabs "1" to "5" on the old title band (R3).
        for t_idx in 0..BAG_TABS {
            let (l, t, tw, th) = tab_rect(t_idx);
            let (fill, border) = tab_colors(t_idx == 0);
            w.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(l * SCALE),
                    top: Val::Px(t * SCALE),
                    width: Val::Px(tw * SCALE),
                    height: Val::Px(th * SCALE),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(rgb(fill)),
                BorderColor::all(rgb(border)),
                InvBagTabBtn(t_idx),
            ))
            .with_children(|tb| {
                tb.spawn((
                    BitmapText::label((t_idx + 1).to_string(), TAB_FONT * SCALE, rgb(TAB_TEXT_RGB)),
                ));
            });
        }

        // The 6x10 grid: the art draws the cells; the nodes take the hover, the held-item
        // preview and the item tiles.
        w.spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(GRID_LEFT * SCALE),
            top: Val::Px(GRID_TOP * SCALE),
            width: Val::Px(GRID_W * SCALE),
            height: Val::Px(GRID_ROWS as f32 * CELL * SCALE),
            ..default()
        })
        .with_children(|grid| {
            for gy in 0..BAG_GRID_H {
                for gx in 0..BAG_GRID_W {
                    let (l, t, cw, ch) = cell_rect(gx, gy);
                    grid.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px((l - GRID_LEFT) * SCALE),
                            top: Val::Px((t - GRID_TOP) * SCALE),
                            width: Val::Px(cw * SCALE),
                            height: Val::Px(ch * SCALE),
                            border: UiRect::all(Val::Px(1.0)),
                            ..default()
                        },
                        BackgroundColor(Color::NONE),
                        BorderColor::all(Color::NONE),
                        InvBagCell(gx as u8, gy as u8),
                    ));
                }
            }
            // Pool of item tiles, placed by `sync_inventory_ui` from (grid_x, grid_y, w, h).
            for idx in 0..BAG_CAPACITY {
                grid.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Px(CELL * SCALE),
                        height: Val::Px(CELL * SCALE),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.5)),
                        overflow: Overflow::clip(),
                        display: Display::None,
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    BorderColor::all(BORDER_DIM),
                    BorderGradient::default(),
                    InvBagSlotBtn(idx),
                ))
                .with_children(|cell| {
                    cell.spawn((
                        ImageNode::default(),
                        Node { width: Val::Px(CELL * SCALE), height: Val::Px(CELL * SCALE), ..default() },
                        Visibility::Hidden,
                        InvBagIcon(idx),
                    ));
                    cell.spawn((
                        BitmapText::label("", 9.0 * SCALE, Color::WHITE),
                        Node { position_type: PositionType::Absolute, right: Val::Px(1.0), bottom: Val::Px(0.0), ..default() },
                        InvTextTag(InvTextKind::BagCount(idx)),
                    ));
                });
            }
        });

        // Tiền and Xu lines (R2, R2a).
        spawn_spr_at(w, files, images, MONEY_ICON.0, MONEY_ICON.1, MONEY_ICON.2);
        spawn_ini_text(w, MONEY_RECT, MONEY_FONT, MONEY_RGB, &money_text(0), InvTextTag(InvTextKind::Money));
        spawn_spr_at(w, files, images, GOLD_ICON.0, GOLD_ICON.1, GOLD_ICON.2);
        spawn_ini_text(w, GOLD_RECT, MONEY_FONT, GOLD_RGB, &xu_text(0), InvTextTag(InvTextKind::Xu));

        // Buttons with their sprite frames (R4); `status_ui::sync_status_window` draws them.
        for b in BagBtn::ALL {
            let spec = b.spec();
            let frames = crate::ui::load_spr_frames(files, images, spec.path);
            let mut e = w.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(spec.left * SCALE),
                    top: Val::Px(spec.top * SCALE),
                    width: Val::Px(spec.w * SCALE),
                    height: Val::Px(spec.h * SCALE),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                BorderColor::all(Color::NONE),
                crate::hud_ui::HudBtn::new(crate::hud_ui::PanelKind::Inventory, crate::hud_ui::HudBtnAction::Bag(b)),
            ));
            if let Some(up) = frames.get(spec.up) {
                e.insert(ImageNode::new(up.clone()));
            }
            e.insert(crate::status_ui::IniBtnArt { spec, frames });
        }

    });

}

#[allow(clippy::too_many_arguments)]
pub fn update_inventory_ui(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut f: ResMut<Form>,
    audio: Res<Audio>,
    dialog: Res<DialogState>,
    shop: Res<crate::jx_features::ShopState>,
    mut p0: ResMut<P0State>,
    ui_state: Res<InGameUiState>,
    mut inv: ResMut<InventoryState>,
    mut ui_pointer: ResMut<UiPointerState>,
    tab_q: Query<(&InvBagTabBtn, &ComputedNode, &UiGlobalTransform), (Without<InvEquipSlotBtn>, Without<InvBagSlotBtn>, Without<InvBagCell>)>,
    eq_q: Query<(&InvEquipSlotBtn, &ComputedNode, &UiGlobalTransform), (Without<InvBagSlotBtn>, Without<InvBagCell>, Without<InvBagTabBtn>)>,
    bag_q: Query<(&InvBagSlotBtn, &ComputedNode, &UiGlobalTransform), (Without<InvEquipSlotBtn>, Without<InvBagCell>, Without<InvBagTabBtn>)>,
    bag_cell_q: Query<(&InvBagCell, &ComputedNode, &UiGlobalTransform), (Without<InvEquipSlotBtn>, Without<InvBagSlotBtn>, Without<InvBagTabBtn>)>,
) {
    inv.click_consumed = false;

    if let Some(held) = inv.held {
        let valid = match held.origin {
            HeldOrigin::Bag => ui_state.inventory_open && inv.bag.iter().any(|it| it.uid == held.uid),
            HeldOrigin::StoreBox => p0.box_open && p0.box_items.iter().any(|it| it.uid == held.uid),
        };
        if !valid {
            inv.held = None;
        }
    }

    if f.in_game && !dialog.open && !dialog.dead {
        let pressed = mouse.just_pressed(MouseButton::Left);
        if let Some(uid) = world_click_drop(inv.held, pressed, ui_pointer.pointer_over_ui) {
            inv.pending_drop = Some(uid);
            inv.held = None;
            inv.selected_bag_uid = None;
            // `walk` acts on an armed press only: the player does not move or attack.
            f.mouse_armed = false;
            audio.play_ui(UiSound::PickPutItem);
            return;
        }
    }

    if !f.in_game || !equip_slots_live(ui_state.inventory_open, ui_state.status_open) || dialog.open || dialog.dead {
        inv.hovered = None;
        inv.hovered_bag_cell = None;
        if !p0.box_open {
            inv.held = None;
        }
        return;
    }

    let allow_ptr = bag_or_status_has_pointer(&ui_pointer);
    let phys_cursor = if allow_ptr { ui_pointer.cursor_phys } else { None };
    let hovered_tab = if allow_ptr {
        tab_q
            .iter()
            .find(|(_, cn, tf)| cn.size.x > 0.0 && phys_cursor.is_some_and(|pt| cn.contains_point(**tf, pt)))
            .map(|(t, _, _)| t.0)
    } else {
        None
    };
    let mut new_hover = None;
    if allow_ptr {
        for (slot, cn, tf) in &eq_q {
            if cn.size.x > 0.0 && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt)) {
                new_hover = Some(InvSlotRef::Equip(slot.0));
                break;
            }
        }
        if new_hover.is_none() {
            let page = page_items(&inv.bag, inv.active_tab);
            for (tile, cn, tf) in &bag_q {
                if let Some(&idx) = page.get(tile.0) {
                    if cn.size.x > 0.0 && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt)) {
                        new_hover = Some(InvSlotRef::Bag(idx));
                        break;
                    }
                }
            }
        }
    }
    inv.hovered = new_hover;

    let mut hovered_cell = None;
    if allow_ptr {
        for (cell, cn, tf) in &bag_cell_q {
            if cn.size.x > 0.0 && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt)) {
                hovered_cell = Some((cell.0, cell.1));
                break;
            }
        }
    }
    inv.hovered_bag_cell = hovered_cell;

    let left_click = mouse.just_released(MouseButton::Left) && !ui_pointer.left_consumed && allow_ptr;
    let right_click = mouse.just_released(MouseButton::Right) && !ui_pointer.right_consumed && allow_ptr;

    if left_click {
        if let Some(t_idx) = hovered_tab {
            inv.active_tab = t_idx.min(BAG_TABS - 1);
            inv.click_consumed = true;
            ui_pointer.consume_left();
            audio.play_ui(UiSound::PickPutItem);
            return;
        }
        if let Some(held) = inv.held {
            if let Some(InvSlotRef::Equip(slot)) = inv.hovered {
                match held.origin {
                    HeldOrigin::Bag => {
                        inv.pending_equip = Some((held.uid, Some(slot)));
                    }
                    HeldOrigin::StoreBox => {
                        inv.pending_box_equip = Some((held.uid, Some(slot)));
                    }
                }
                inv.held = None;
                inv.click_consumed = true;
                ui_pointer.consume_left();
                p0.ui_dirty = true;
                audio.play_ui(UiSound::PickPutItem);
            } else if let Some(cell) = inv.hovered_bag_cell {
                let (gx, gy) = inv.find_held_item(&p0.box_items).map_or(cell, |it| put_down_cell(it, cell));
                let dst_tab = inv.active_tab;
                match held.origin {
                    HeldOrigin::Bag => {
                        let same_pos = inv
                            .bag
                            .iter()
                            .find(|i| i.uid == held.uid)
                            .is_some_and(|i| i.grid_tab == dst_tab && i.grid_x == gx && i.grid_y == gy);
                        if !same_pos {
                            inv.pending_bag_move = Some((held.uid, dst_tab, gx, gy));
                        }
                    }
                    HeldOrigin::StoreBox => {
                        inv.pending_box_take = Some((held.uid, Some((dst_tab, gx, gy))));
                    }
                }
                inv.held = None;
                inv.click_consumed = true;
                ui_pointer.consume_left();
                p0.ui_dirty = true;
                audio.play_ui(UiSound::PickPutItem);
            }
            // Anywhere else in the window the item stays on the mouse, as in the original.
        } else {
            match inv.hovered {
                Some(InvSlotRef::Equip(slot)) if inv.equipped.get(slot).and_then(Option::as_ref).is_some() => {
                    inv.pending_unequip = Some(slot);
                    inv.click_consumed = true;
                    ui_pointer.consume_left();
                    audio.play_ui(UiSound::PickPutItem);
                }
                Some(InvSlotRef::Bag(idx)) => {
                    if let Some((uid, genre, count, item_name)) = inv
                        .bag
                        .get(idx)
                        .map(|item| (item.uid, item.genre, item.count, item.name.clone()))
                    {
                        let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
                        if shift && (genre == 1 || genre == 5) && count > 1 {
                            let max_qty = count - 1;
                            p0.split = Some(crate::p0_ui::SplitPrompt {
                                origin: HeldOrigin::Bag,
                                uid,
                                name: item_name,
                                max_qty,
                                input: (count / 2).clamp(1, max_qty).to_string(),
                            });
                            inv.selected_bag_uid = Some(uid);
                            inv.click_consumed = true;
                            ui_pointer.consume_left();
                            p0.ui_dirty = true;
                            audio.play_ui(UiSound::WndOpenClose);
                        } else {
                            inv.selected_bag_uid = Some(uid);
                            inv.held = Some(HeldItem {
                                origin: HeldOrigin::Bag,
                                uid,
                            });
                            inv.click_consumed = true;
                            ui_pointer.consume_left();
                            p0.ui_dirty = true;
                            audio.play_ui(UiSound::PickPutItem);
                        }
                    }
                }
                _ => {}
            }
        }
    } else if right_click {
        if inv.held.is_some() {
            inv.held = None;
            inv.click_consumed = true;
            ui_pointer.consume_right();
            p0.ui_dirty = true;
            audio.play_ui(UiSound::PickPutItem);
        } else {
            match inv.hovered {
                Some(InvSlotRef::Bag(idx)) => {
                    if let Some((uid, genre, quality, sellable)) = inv
                        .bag
                        .get(idx)
                        .map(|item| (item.uid, item.genre, item.quality, item.is_sellable()))
                    {
                        inv.selected_bag_uid = Some(uid);
                        inv.click_consumed = true;
                        ui_pointer.consume_right();
                        if p0.box_open {
                            inv.pending_box_put = Some((uid, None));
                            audio.play_ui(UiSound::PickPutItem);
                        } else if shop.open {
                            if sellable && quality < 2 {
                                inv.pending_sell = Some(uid);
                                audio.play_ui(UiSound::PickPutItem);
                            }
                        } else if genre == 1 || genre == 5 || genre == 6 {
                            inv.pending_use_item = Some(uid);
                        } else if genre == 0 {
                            inv.pending_equip = Some((uid, None));
                            audio.play_ui(UiSound::PickPutItem);
                        }
                    }
                }
                Some(InvSlotRef::Equip(slot))
                    if !p0.box_open && inv.equipped.get(slot).and_then(Option::as_ref).is_some() =>
                {
                    inv.pending_unequip = Some(slot);
                    inv.click_consumed = true;
                    ui_pointer.consume_right();
                    audio.play_ui(UiSound::PickPutItem);
                }
                _ => {}
            }
        }
    }

    if !p0.blocks_keyboard() && allow_ptr {
        if let Some(InvSlotRef::Bag(idx)) = inv.hovered {
            if let Some((genre, detail, level)) = inv
                .bag
                .get(idx)
                .filter(|i| i.genre == 1 || i.genre == 5)
                .map(|i| (i.genre, i.detail as u8, i.level))
            {
                if let Some(slot_num) = crate::hud_ui::pressed_quick_slot(&keys) {
                    inv.pending_bind_potion = Some((slot_num, genre, detail, level));
                    audio.play_ui(UiSound::PickPutItem);
                }
            }
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct InvSyncRes<'w> {
    f: Res<'w, Form>,
    ui_state: Res<'w, InGameUiState>,
    stats: Res<'w, PlayerStats>,
    inv: Res<'w, InventoryState>,
    p0: Res<'w, P0State>,
    files: Res<'w, Files>,
}

#[allow(clippy::too_many_arguments)]
pub fn sync_inventory_ui(
    res: InvSyncRes,
    mut images: ResMut<Assets<Image>>,
    mut icon_cache: Local<HashMap<String, Handle<Image>>>,
    mut panel_q: Query<&mut Node, (With<InventoryPanel>, Without<InvBagSlotBtn>, Without<InvBagIcon>, Without<InvEquipIcon>)>,
    mut tab_btns: Query<(&InvBagTabBtn, &mut BackgroundColor, &mut BorderColor), (Without<InvBagSlotBtn>, Without<InvBagCell>, Without<InvEquipSlotBtn>, Without<InventoryPanel>)>,
    mut eq_btns: Query<(&InvEquipSlotBtn, &mut BackgroundColor, &mut BorderColor, &mut BorderGradient), (Without<InvBagSlotBtn>, Without<InvBagCell>, Without<InvBagTabBtn>, Without<InventoryPanel>)>,
    mut bag_cells: Query<(&InvBagCell, &mut BackgroundColor, &mut BorderColor), (Without<InvEquipSlotBtn>, Without<InvBagSlotBtn>, Without<InvBagTabBtn>, Without<InventoryPanel>)>,
    mut bag_btns: Query<(&InvBagSlotBtn, &mut Node, &mut BackgroundColor, &mut BorderColor, &mut BorderGradient), (Without<InvEquipSlotBtn>, Without<InvBagCell>, Without<InvBagTabBtn>, Without<InventoryPanel>, Without<InvBagIcon>, Without<InvEquipIcon>)>,
    mut eq_icons: Query<(&InvEquipIcon, &mut Node, &mut ImageNode, &mut Visibility), (Without<InvBagIcon>, Without<InvTextTag>, Without<InventoryPanel>, Without<InvBagSlotBtn>)>,
    mut bag_icons: Query<(&InvBagIcon, &mut Node, &mut ImageNode, &mut Visibility), (Without<InvEquipIcon>, Without<InvTextTag>, Without<InventoryPanel>, Without<InvBagSlotBtn>)>,
    mut texts: Query<(&InvTextTag, &mut BitmapText), (Without<InvEquipIcon>, Without<InvBagIcon>)>,
) {
    let f = &res.f;
    let ui_state = &res.ui_state;
    let stats = &res.stats;
    let inv = &res.inv;
    let p0 = &res.p0;
    let files = &res.files;
    if !f.in_game {
        return;
    }
    let want_disp = if ui_state.inventory_open {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut panel_q {
        if node.display != want_disp {
            node.display = want_disp;
        }
    }
    if !equip_slots_live(ui_state.inventory_open, ui_state.status_open) {
        return;
    }

    for (tbtn, mut bg, mut border) in &mut tab_btns {
        let (fill, line) = tab_colors(tbtn.0 == inv.active_tab);
        bg.0 = rgb(fill);
        *border = BorderColor::all(rgb(line));
    }

    for (btn, mut bg, mut border, glow) in &mut eq_btns {
        let hot = inv.hovered == Some(InvSlotRef::Equip(btn.0));
        let hot_fill = if inv.held.is_some() { CELL_PUT_DOWN } else { CELL_MOUSE_OVER };
        let item = inv.equipped.get(btn.0).and_then(Option::as_ref);
        sync_item_border_glow(glow, !hot && item.is_some_and(ClientItem::has_border_glow));
        bg.0 = if let Some(it) = item {
            if hot {
                hot_fill
            } else if it.is_broken() {
                Color::srgba(0.32, 0.07, 0.07, 0.85)
            } else if it.quality >= 2 {
                BG_HOANG_KIM_EQ
            } else if it.quality > 0 {
                Color::srgba(0.10, 0.22, 0.45, 0.52)
            } else {
                BG_WHITE_EQ
            }
        } else if hot {
            hot_fill
        } else {
            Color::srgba(0.0, 0.0, 0.0, 0.14)
        };
        *border = BorderColor::all(if hot {
            BORDER_GOLD_HI
        } else if let Some(it) = item {
            if it.is_broken() {
                BORDER_BROKEN
            } else if it.quality >= 2 {
                BORDER_HOANG_KIM
            } else if it.quality > 0 {
                BORDER_BLUE
            } else {
                BORDER_WHITE
            }
        } else {
            Color::srgba(0.45, 0.42, 0.35, 0.45)
        });
    }

    let held_preview = inv.find_held_item(&p0.box_items).zip(inv.hovered_bag_cell).map(|(it, cell)| {
        let in_chest = inv.held.is_some_and(|h| h.origin == HeldOrigin::StoreBox);
        let from = in_chest.then_some((p0.box_items.as_slice(), crate::p0_ui::BOX_TABS));
        DropPreview::new(it, (&inv.bag, BAG_TABS), inv.active_tab, cell, from)
    });
    for (cell, mut bg, mut border) in &mut bag_cells {
        // The art draws the empty cells.
        bg.0 = held_preview.and_then(|p| p.color_over(cell.0 as usize, cell.1 as usize, 1, 1)).unwrap_or(Color::NONE);
        *border = BorderColor::all(Color::NONE);
    }

    let page = page_items(&inv.bag, inv.active_tab);
    for (btn, mut node, mut bg, mut border, glow) in &mut bag_btns {
        // The carried item is on the mouse, not in its cells.
        let carried = |it: &ClientItem| inv.held == Some(HeldItem { origin: HeldOrigin::Bag, uid: it.uid });
        let Some((idx, it)) = page.get(btn.0).map(|&i| (i, &inv.bag[i])).filter(|(_, it)| !carried(it)) else {
            if node.display != Display::None {
                node.display = Display::None;
            }
            sync_item_border_glow(glow, false);
            continue;
        };
        sync_item_border_glow(glow, it.has_border_glow());
        let (gx, gy) = item_grid_pos(it, idx, BAG_GRID_W, BAG_GRID_H);
        let (w, h) = it.dims();
        let (l, t, px_w, px_h) = item_rect(gx, gy, w, h);
        node.display = Display::Flex;
        node.left = Val::Px(l * SCALE);
        node.top = Val::Px(t * SCALE);
        node.width = Val::Px(px_w * SCALE);
        node.height = Val::Px(px_h * SCALE);

        let hot = inv.hovered == Some(InvSlotRef::Bag(idx));
        let selected = Some(it.uid) == inv.selected_bag_uid;
        bg.0 = if let Some(c) = held_preview.and_then(|p| p.color_over(gx, gy, w, h)) {
            c
        } else if hot {
            CELL_MOUSE_OVER
        } else if selected {
            BG_SELECTED_GREEN
        } else {
            Color::NONE
        };
        *border = BorderColor::all(if it.is_broken() {
            BORDER_BROKEN
        } else if it.quality >= 2 {
            BORDER_HOANG_KIM
        } else if it.quality > 0 {
            BORDER_BLUE
        } else {
            BORDER_WHITE
        });
    }

    for (icon, mut node, mut img, mut vis) in &mut eq_icons {
        let item = inv.equipped.get(icon.0).and_then(Option::as_ref);
        if let Some(h) = item.and_then(|it| load_icon(&files, &mut images, &mut icon_cache, &it.icon)) {
            if let Some(tex) = images.get(&h) {
                let (w, h_px) = equip_icon_size(icon.0, tex.size_f32());
                node.width = Val::Px(w);
                node.height = Val::Px(h_px);
            }
            if img.image != h {
                img.image = h;
            }
            *vis = Visibility::Inherited;
        } else {
            *vis = Visibility::Hidden;
        }
    }

    for (icon, mut node, mut img, mut vis) in &mut bag_icons {
        let item = page.get(icon.0).map(|&i| &inv.bag[i]);
        if let Some(it) = item {
            let (w, h) = it.dims();
            // Inside the 2 px grid lines (`UnitBorder=2`).
            let (_, _, px_w, px_h) = item_rect(0, 0, w, h);
            node.width = Val::Px((px_w - 2.0) * SCALE);
            node.height = Val::Px((px_h - 2.0) * SCALE);
            if let Some(handle) = load_icon(&files, &mut images, &mut icon_cache, &it.icon) {
                if img.image != handle {
                    img.image = handle;
                }
                *vis = Visibility::Inherited;
                continue;
            }
        }
        *vis = Visibility::Hidden;
    }

    for (tag, mut t) in &mut texts {
        match tag.0 {
            InvTextKind::Money => t.text = money_text(stats.cash as i64),
            // The game has no Xu currency yet (spec R2).
            InvTextKind::Xu => t.text = xu_text(0),
            InvTextKind::BagCount(idx) => {
                if let Some(it) = page.get(idx).map(|&i| &inv.bag[i]) {
                    if it.genre == 1 || it.genre == 5 || it.count > 1 {
                        t.text = format!("x{}", it.count);
                        t.color = Color::WHITE;
                    } else {
                        t.text.clear();
                    }
                } else {
                    t.text.clear();
                }
            }
        }
    }

}

/// Computes the display `(width, height)` in UI pixels for an equipped item's sprite inside
/// `status_ui::slot_rect(slot)`: renders at native SPR size × `SCALE` and only scales down
/// uniformly if the sprite exceeds the slot's inner box (never stretches small icons like darts
/// or narrow swords to fill the whole slot).
pub(crate) fn equip_icon_size(slot: usize, img_size: Vec2) -> (f32, f32) {
    let (_, _, slot_w, slot_h) = crate::status_ui::slot_rect(slot);
    let max_w = (slot_w * SCALE - 2.0).max(1.0);
    let max_h = (slot_h * SCALE - 2.0).max(1.0);
    let want_w = img_size.x.max(1.0) * SCALE;
    let want_h = img_size.y.max(1.0) * SCALE;
    let fit = (max_w / want_w).min(max_h / want_h).min(1.0);
    (want_w * fit, want_h * fit)
}

pub(crate) fn hoang_kim_border_glow() -> BorderGradient {
    ConicGradient::new(
        UiPosition::CENTER,
        vec![
            AngularColorStop::new(HOANG_KIM_GLOW_BASE, 0.0),
            AngularColorStop::new(HOANG_KIM_GLOW_LIGHT, TAU * 0.065),
            AngularColorStop::new(HOANG_KIM_GLOW_BASE, TAU * 0.105),
            AngularColorStop::new(HOANG_KIM_GLOW_BASE, TAU * (ITEM_GLOW_GAP + 0.015)),
            AngularColorStop::new(HOANG_KIM_GLOW_LIGHT, TAU * (ITEM_GLOW_GAP + 0.04)),
            AngularColorStop::new(Color::srgb_u8(255, 244, 183), TAU * (ITEM_GLOW_GAP + 0.065)),
            AngularColorStop::new(HOANG_KIM_GLOW_BASE, TAU * (ITEM_GLOW_GAP + 0.105)),
            AngularColorStop::new(HOANG_KIM_GLOW_BASE, TAU),
        ],
    )
    .into()
}

fn sync_item_border_glow(mut glow: Mut<BorderGradient>, enabled: bool) {
    if enabled && glow.0.is_empty() {
        *glow = hoang_kim_border_glow();
    } else if !enabled && !glow.0.is_empty() {
        glow.0.clear();
    }
}

pub(crate) fn animate_item_border_glows(
    time: Res<Time>,
    mut glows: Query<
        (&InheritedVisibility, &mut BorderGradient),
        Or<(With<InvBagSlotBtn>, With<InvEquipSlotBtn>, With<crate::p0_ui::P0Btn>)>,
    >,
) {
    let angle = (time.elapsed_secs() / ITEM_GLOW_PERIOD).fract() * TAU;
    for (visible, mut glow) in &mut glows {
        if visible.get() && !glow.0.is_empty() {
            if let Gradient::Conic(sweep) = &mut glow.0[0] {
                sweep.start = angle;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tip_has(item: &ClientItem, text: &str) -> bool {
        crate::item_hover::item_lines(item, None, None, &PlayerStats::default(), false).iter().any(|l| l.text == text)
    }

    #[test]
    fn hoang_kim_border_sweeps_only_on_eligible_equipment() {
        let line = "77 0 1 0 1 1 -1 2 0 5 10 0 80 none sword.spr g0:1:18:25:1:3:2:4 Sword";
        let mut item = ClientItem::parse_fields(&line.split_whitespace().collect::<Vec<_>>()).unwrap();
        assert!(item.has_border_glow());
        item.quality = 1;
        assert!(!item.has_border_glow());
        item.quality = 2;
        item.durability = 0;
        assert!(!item.has_border_glow());

        let mut app = App::new();
        let mut time: Time = Time::default();
        time.advance_by(std::time::Duration::from_secs_f32(ITEM_GLOW_PERIOD / 4.0));
        app.insert_resource(time).add_systems(Last, animate_item_border_glows);
        let visible = app
            .world_mut()
            .spawn((InvBagSlotBtn(0), InheritedVisibility::VISIBLE, hoang_kim_border_glow()))
            .id();
        let hidden = app
            .world_mut()
            .spawn((InvEquipSlotBtn(0), InheritedVisibility::HIDDEN, hoang_kim_border_glow()))
            .id();
        app.update();

        for (slot, expected) in [(visible, TAU / 4.0), (hidden, 0.0)] {
            let glow = app.world().get::<BorderGradient>(slot).unwrap();
            let [Gradient::Conic(sweep)] = glow.0.as_slice() else {
                panic!("expected a single conic border gradient");
            };
            assert!((sweep.start - expected).abs() < 1e-5);
            let bright_stops = sweep.stops.iter().filter(|stop| stop.color != HOANG_KIM_GLOW_BASE);
            let [trailing, leading_tail, leading] = bright_stops.collect::<Vec<_>>()[..] else {
                panic!("expected two highlights with a brighter leading tip");
            };
            let trailing_angle = trailing.angle.unwrap();
            let leading_tail_angle = leading_tail.angle.unwrap();
            assert!(sweep.stops.iter().any(|stop| {
                let angle = stop.angle.unwrap();
                stop.color == HOANG_KIM_GLOW_BASE
                    && (trailing_angle..leading_tail_angle).contains(&angle)
            }));
            assert!((leading.angle.unwrap() - trailing_angle - TAU / 3.0).abs() < 1e-5);
        }
    }

    #[test]
    fn parses_protocol_item_and_formats_evasion_and_hidden_lines() {
        let line = "42 2 3 0 1 1 0 1 1 0 0 36 100 85:20,101:15,150:25 \\spr\\item\\equip\\armor\\obj-ma-cloth01-1.spr 锁子甲";
        let fields: Vec<&str> = line.split_whitespace().collect();
        let item = ClientItem::parse_fields(&fields).expect("parse item");
        assert_eq!(item.uid, 42);
        assert_eq!(item.detail, 2);
        assert_eq!(item.particular, 3);
        assert_eq!(item.series, 0);
        assert_eq!(item.req_sex, Some(0));
        assert_eq!(item.req_sex_label(), Some("Nam"));
        assert_eq!(item.active_count, 1);
        assert_eq!(item.defense, 36);
        assert_eq!(item.magic, vec![(85, 20), (101, 15), (150, 25)]);
        assert!(tip_has(&item, "Né tránh: 36"));
        assert_eq!(format_magic_line(150, 25), "Né tránh +25");
        assert_eq!(series_name(accrued_by(0)), "Thổ");

        let med_line = "500 2 0 0 5 1 -1 0 0 0 0 0 3000 153:500:100,154:500:100 \\spr\\item\\medecine\\obj-potion13.spr g1:5 五花玉露丸";
        let med_fields: Vec<&str> = med_line.split_whitespace().collect();
        let med = ClientItem::parse_fields(&med_fields).expect("parse medicine");
        assert_eq!(med.genre, 1);
        assert_eq!(med.count, 5);
        assert_eq!(med.price, 3000);
        assert_eq!(med.magic, vec![(153, 500), (154, 500)]);
        assert_eq!(med.magic_times, vec![100, 100]);
        assert!(med.format_medicine_effect(0).unwrap().contains("+500"));
        assert!(med.format_medicine_effect(1).unwrap().contains("+5000"));

        let dur_line = "77 0 1 0 1 1 -1 0 0 5 10 0 80 none \\spr\\item\\equip\\closeweapon\\obj-sword01.spr g0:1:18:25:1:3:2:4 铁剑";
        let dur_fields: Vec<&str> = dur_line.split_whitespace().collect();
        let sword = ClientItem::parse_fields(&dur_fields).expect("parse sword with durability");
        assert_eq!(sword.durability, 18);
        assert_eq!(sword.max_durability, 25);
        assert_eq!((sword.width, sword.height, sword.grid_x, sword.grid_y), (1, 3, 2, 4));
        assert!(tip_has(&sword, "Độ bền: 18 / 25"));
        assert!(!sword.is_broken());
        assert_eq!(grid_used_cells(&[sword.clone()]), 3);
        assert!(!grid_can_place_items(&[sword.clone()], 0, BAG_GRID_W, BAG_GRID_H, 2, 5, 1, 1, None));
        assert!(grid_can_place_items(&[sword.clone()], 0, BAG_GRID_W, BAG_GRID_H, 3, 4, 2, 2, None));
        let mut sword_t1 = sword;
        sword_t1.grid_tab = 1;
        assert!(!grid_can_place_items(&[sword_t1.clone()], 1, BAG_GRID_W, BAG_GRID_H, 2, 5, 1, 1, None));
        assert!(grid_can_place_items(&[sword_t1], 0, BAG_GRID_W, BAG_GRID_H, 2, 5, 1, 1, None));
    }

    /// Spec `vlo-bag-status-window-spec.md`, "Where the art goes": every VLOFFLINE
    /// sprite of the bag and status windows loads with its canvas size and frame count.
    #[test]
    fn vloffline_bag_and_status_art_is_in_the_client_data() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = crate::files::Files::scan(&root);
        let want: [(&str, u16, u16, usize); 15] = [
            (r"\spr\ui3\道具\daojumianban.spr", 214, 474, 1),
            (r"\Spr\Ui3\道具\name.spr", 202, 30, 1),
            (r"\spr\ui3\道具\yingliangtubiao.spr", 18, 18, 1),
            (r"\spr\item\tongqian.spr", 24, 24, 1),
            (r"\Spr\Ui3\vltk_vi\bag_getmoney.spr", 64, 28, 3),
            (r"\Spr\Ui3\vltk_vi\bag_equip.spr", 72, 28, 3),
            (r"\Spr\Ui3\vltk_vi\bag_close.spr", 65, 28, 3),
            (r"\spr\Ui3\道具\道具－摆摊广告.spr", 64, 20, 3),
            (r"\spr\Ui3\道具\道具－摆摊标价.spr", 64, 20, 3),
            (r"\spr\Ui3\道具\道具－摆摊开关.spr", 64, 20, 2),
            (r"\Spr\thuoctinh\f3nam.spr", 428, 430, 1),
            (r"\Spr\thuoctinh\f3nu.spr", 428, 430, 1),
            (r"\Spr\Ui3\vltk_vi\status_item.spr", 207, 29, 3),
            (r"\spr\Ui3\状态与装备\装备和属性－关闭.spr", 207, 29, 3),
            (r"\Spr\Ui3\状态与装备\状态加点按钮改.spr", 14, 14, 3),
        ];
        for (path, w, h, frames) in want {
            let spr = files.spr(path).unwrap_or_else(|| panic!("{path} is missing"));
            assert_eq!((spr.width, spr.height, spr.frames.len()), (w, h, frames), "{path}");
        }
    }

    /// Spec R7: 5 bag pages of 6x10 cells.
    #[test]
    fn bag_has_five_pages_of_sixty_cells() {
        assert_eq!(BAG_CAPACITY * BAG_TABS as usize, 300);
    }

    /// Spec R6: the equipment slots live in the status window, so they work while the bag
    /// or the status window is open.
    #[test]
    fn equipment_slots_work_while_the_bag_or_the_status_window_is_open() {
        assert!(equip_slots_live(true, false));
        assert!(equip_slots_live(false, true));
        assert!(equip_slots_live(true, true));
        assert!(!equip_slots_live(false, false));
    }

    /// Spec R6a: a press on the game world with a held bag item drops that item.
    #[test]
    fn a_world_click_with_a_held_bag_item_drops_it() {
        let bag = Some(HeldItem { origin: HeldOrigin::Bag, uid: 7 });
        let chest = Some(HeldItem { origin: HeldOrigin::StoreBox, uid: 8 });
        assert_eq!(world_click_drop(bag, true, false), Some(7));
        // A press on a window, no press, or a chest item: no drop.
        assert_eq!(world_click_drop(bag, true, true), None);
        assert_eq!(world_click_drop(bag, false, false), None);
        assert_eq!(world_click_drop(chest, true, false), None);
        assert_eq!(world_click_drop(None, true, false), None);
    }

    /// A developer without the VLOFFLINE paks (`JX_PAK_ROOT`) sees every item icon: each
    /// `动画文件名` of the server item tables is a loose file in `data/client`.
    #[test]
    fn every_item_icon_of_the_server_tables_is_in_the_client_data() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let (client, settings) = (base.join("client"), base.join("server/settings"));
        if !client.is_dir() || !settings.is_dir() {
            return;
        }
        let files = crate::files::Files::scan(&client);
        let mut stack = vec![settings];
        let (mut seen, mut missing) = (0, Vec::new());
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("txt")) {
                    continue;
                }
                // `magicscript.txt` is a server-only post-2006 event item table whose event icons
                // are not part of the SHXT 2006 client `spr.pak`.
                if p.file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("magicscript.txt"))
                {
                    continue;
                }
                let text = jx_data::decode_text_utf8_first(&std::fs::read(&p).unwrap());
                let mut rows = text.lines();
                let Some(col) = rows.next().and_then(|h| h.split('\t').position(|c| c.trim() == "动画文件名")) else {
                    continue;
                };
                for row in rows {
                    let icon = row.split('\t').nth(col).unwrap_or("").trim();
                    if icon.is_empty() {
                        continue;
                    }
                    seen += 1;
                    if files.find(icon).is_none() {
                        missing.push(icon.to_string());
                    }
                }
            }
        }
        assert!(seen > 1000, "read only {seen} icon paths");
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "{} icons missing, e.g. {:?}", missing.len(), &missing[..missing.len().min(5)]);
    }

    /// The 60 item tiles show the items of the active page. A bag of more than 60 items
    /// (5 pages, spec R7) shows each item of each page.
    #[test]
    fn the_grid_tiles_show_the_items_of_the_active_page() {
        let line = "42 2 3 0 1 1 0 1 1 0 0 36 100 85:20 \\spr\\item\\x.spr x";
        let fields: Vec<&str> = line.split_whitespace().collect();
        let base = ClientItem::parse_fields(&fields).expect("parse item");
        // 60 items on page 1, then one item on page 3: bag index 60.
        let mut bag: Vec<ClientItem> = (0..61)
            .map(|i| ClientItem { uid: i as u32 + 1, grid_tab: if i < 60 { 0 } else { 2 }, ..base.clone() })
            .collect();
        assert_eq!(page_items(&bag, 2), vec![60]);
        assert_eq!(page_items(&bag, 0), (0..60).collect::<Vec<_>>());
        assert!(page_items(&bag, 1).is_empty());
        // Items of one page keep the bag order.
        bag[3].grid_tab = 2;
        assert_eq!(page_items(&bag, 2), vec![3, 60]);
    }

    /// Spec R5: the equipment slots are in the status window, so the bag code takes the
    /// pointer over the status window too, also while the bag window is closed.
    #[test]
    fn the_bag_code_takes_the_pointer_over_the_bag_and_the_status_window() {
        use crate::ui_manager::{UiPointerState, UiSurfaceKind};
        let on = |k| UiPointerState { top_surface: Some(k), ..Default::default() };
        assert!(bag_or_status_has_pointer(&on(UiSurfaceKind::InventoryPanel)));
        assert!(bag_or_status_has_pointer(&on(UiSurfaceKind::StatusPanel)));
        assert!(!bag_or_status_has_pointer(&on(UiSurfaceKind::SkillsPanel)));
        assert!(!bag_or_status_has_pointer(&UiPointerState::default()), "pointer on the world");
    }

    #[test]
    fn equip_icon_size_preserves_native_aspect_without_stretching_small_weapons() {
        // Weapon slot 2 is 50x102 ini px (62x126.48 scaled, 60x124.48 inner).
        // Phi tiêu (24x24) stays square at native * SCALE instead of stretching to 62x126.48.
        let (dw, dh) = equip_icon_size(2, Vec2::new(24.0, 24.0));
        assert!((dw - 24.0 * SCALE).abs() < 1e-3);
        assert!((dh - 24.0 * SCALE).abs() < 1e-3);
        assert!((dw - dh).abs() < 1e-3);

        // Thiết Trủy thủ (24x76) keeps narrow 24:76 aspect ratio inside the 50x102 weapon slot.
        let (sw, sh) = equip_icon_size(2, Vec2::new(24.0, 76.0));
        assert!((sw - 24.0 * SCALE).abs() < 1e-3);
        assert!((sh - 76.0 * SCALE).abs() < 1e-3);

        // Oversized sprite scales down uniformly to fit inside the inner box while preserving ratio.
        let (bw, bh) = equip_icon_size(2, Vec2::new(100.0, 100.0));
        assert!((bw - (50.0 * SCALE - 2.0)).abs() < 1e-3);
        assert!((bw - bh).abs() < 1e-3);
    }
}
