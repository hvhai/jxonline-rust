//! Client character stats, skill metadata, original movement math, and modern Wuxia UI (`bevy::ui`).

use std::collections::HashMap;

use bevy::prelude::*;

use crate::audio::{Audio, UiSound};
use crate::bitmap_font::{Align, BitmapText};
use crate::dialog_ui::DialogState;
use crate::files::{full_frame_image, Files};
use crate::ui::{Rect4, Section};
use crate::ui_manager::{
    UiLayer, UiSurface, UiSurfaceKind, BOTTOM_HUD_H,
};
use crate::Form;
use jx_role::QUICK_SLOTS;
use crate::Player;

pub const GAME_FPS: f32 = 18.0;
const SKILL_ROWS: usize = 25;
pub const QUICK_KEY_COUNT: usize = 7;

pub const QUICK_KEY_CODES: [KeyCode; QUICK_KEY_COUNT] = [
    KeyCode::F2,
    KeyCode::F3,
    KeyCode::F4,
    KeyCode::F5,
    KeyCode::F6,
    KeyCode::F7,
    KeyCode::F8,
];

pub const QUICK_KEY_LABELS: [&str; QUICK_KEY_COUNT] = ["F2", "F3", "F4", "F5", "F6", "F7", "F8"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SkillSlotSide {
    Left,
    Right,
}

pub const BG_PANEL: Color = Color::srgba(0.075, 0.068, 0.060, 0.94);
pub const BG_CARD: Color = Color::srgba(0.125, 0.110, 0.092, 0.96);
pub const BG_HEADER: Color = Color::srgb_u8(34, 28, 22);
const BG_TRACK: Color = Color::srgb_u8(20, 17, 14);
pub const BG_BTN: Color = Color::srgb_u8(48, 40, 31);
pub const BG_BTN_HOVER: Color = Color::srgb_u8(76, 62, 45);
pub const BG_BTN_PRESS: Color = Color::srgb_u8(32, 26, 20);
const BG_BTN_DIS: Color = Color::srgb_u8(34, 32, 30);
const BG_BTN_GOLD: Color = Color::srgb_u8(126, 92, 34);
const BG_BTN_GOLD_HI: Color = Color::srgb_u8(162, 120, 44);
const BG_RUN_ON: Color = Color::srgb_u8(30, 96, 55);
const BG_RUN_ON_HI: Color = Color::srgb_u8(42, 126, 72);
const BG_WALK_OFF: Color = Color::srgb_u8(44, 50, 62);
const BG_WALK_OFF_HI: Color = Color::srgb_u8(60, 68, 84);
pub const BG_CLOSE: Color = Color::srgb_u8(94, 36, 34);
pub const BG_CLOSE_HI: Color = Color::srgb_u8(138, 48, 44);

pub const BORDER_GOLD: Color = Color::srgb_u8(186, 149, 86);
pub const BORDER_GOLD_HI: Color = Color::srgb_u8(244, 210, 126);
pub const BORDER_DIM: Color = Color::srgb_u8(88, 74, 54);
const BORDER_RUN: Color = Color::srgb_u8(116, 224, 142);

pub const TEXT_MAIN: Color = Color::srgb_u8(244, 235, 218);
pub const TEXT_MUTED: Color = Color::srgb_u8(182, 166, 140);
pub const TEXT_GOLD: Color = Color::srgb_u8(248, 216, 120);
pub const TEXT_JADE: Color = Color::srgb_u8(128, 228, 142);
pub const TEXT_RED: Color = Color::srgb_u8(240, 96, 88);

/// Player name color by camp, matching original `KNpc.cpp` (`m_CurrentCamp`):
/// - `0` (`camp_begin` / Tân thủ): White `(255, 255, 255)`
/// - `1` (`camp_justice` / Chính phái): Warm Orange `(255, 168, 94)`
/// - `2` (`camp_evil` / Tà phái): Pink-Purple `(255, 146, 255)`
/// - `3` (`camp_balance` / Trung lập): Green `(85, 255, 145)`
/// - `4` (`camp_free` / Xuất sư): Red `(255, 0, 0)`
pub fn camp_name_color(camp: i32) -> Color {
    match camp {
        0 => Color::srgb_u8(255, 255, 255),
        1 => Color::srgb_u8(255, 168, 94),
        2 => Color::srgb_u8(255, 146, 255),
        3 => Color::srgb_u8(85, 255, 145),
        4 => Color::srgb_u8(255, 0, 0),
        _ => Color::srgb_u8(255, 255, 255),
    }
}

const BAR_HP: Color = Color::srgb_u8(212, 48, 48);

/// Compute scene-space displacement for one frame (`BaseValue.ini` speed @ 18 FPS).
/// In JX Online, `ServeMove` steps `speed` units per tick in scene space `(MpsX, MpsY)`;
/// screen projection halves Y (`screen_y = scene_y / 2`).
pub fn scene_step(scene_dir: Vec2, speed_per_tick: i32, dt: f32) -> Vec2 {
    if scene_dir.length_squared() <= f32::EPSILON || speed_per_tick <= 0 || dt <= 0.0 {
        return Vec2::ZERO;
    }
    scene_dir.normalize() * (speed_per_tick as f32 * GAME_FPS * dt)
}

#[derive(Clone, Debug)]
pub struct SkillMeta {
    pub id: u16,
    pub name: String,
    pub icon: String,
    pub desc: String,
    pub skill_style: i32,
    pub is_physical: bool,
    #[allow(dead_code)]
    pub is_melee: bool,
    pub is_aura: bool,
    pub target_self: bool,
    pub target_ally: bool,
    pub target_enemy: bool,
    pub attack_radius: i32,
    #[allow(dead_code)]
    pub missles_form: i32,
    pub child_skill_id: u16,
    pub cost_type: i32,
    pub base_cost: i32,
    pub time_per_cast: i32,
    pub time_per_cast_on_horse: i32,
    #[allow(dead_code)]
    pub wait_time: i32,
    pub param1: i32,
    #[allow(dead_code)]
    pub param2: i32,
    #[allow(dead_code)]
    pub relative_pos_type: i32,
    pub child_skill_num: i32,
    pub req_level: i32,
    pub max_level: i32,
    pub horse_limit: i32,
    pub eqt_limit: i32,
    pub char_anim_id: i32,
    pub state_special_id: u16,
    pub pre_cast_spr: String,
    pub start_skill_id: u16,
    pub fly_skill_id: u16,
    pub fly_event_time: i32,
    pub colide_skill_id: u16,
    pub vanished_skill_id: u16,
    pub man_cast_snd: String,
    pub fm_cast_snd: String,
    pub lvl_set_script: String,
    pub lvl_settings: Vec<(String, String)>,
}

/// Vietnamese label for Kingsoft `Skills.txt` `EqtLimit` (`-2` = any weapon).
pub fn weapon_limit_name(eqt_limit: i32) -> Option<&'static str> {
    match eqt_limit {
        -1 => Some("Tay không (không cầm vũ khí)"),
        0 => Some("Kiếm"),
        1 => Some("Đao"),
        2 => Some("Côn / Bổng"),
        3 => Some("Thương"),
        4 => Some("Chùy"),
        5 => Some("Song Đao"),
        100 => Some("Phi Tiêu (Ám khí)"),
        101 => Some("Phi Đao (Ám khí)"),
        102 => Some("Tụ Tiễn / Nỏ (Ám khí)"),
        _ => None,
    }
}

impl SkillMeta {
    pub fn check_weapon(&self, weapon_code: i32) -> Result<(), &'static str> {
        if self.eqt_limit == -2 {
            return Ok(());
        }
        if self.eqt_limit == weapon_code {
            return Ok(());
        }
        Err(weapon_limit_name(self.eqt_limit).unwrap_or("Vũ khí phù hợp"))
    }

    pub fn check_horse(&self, on_horse: bool) -> Result<(), &'static str> {
        match self.horse_limit {
            1 if on_horse => Err("Kỹ năng này không thể thi triển khi đang cưỡi ngựa! Hãy bấm [M] để xuống ngựa."),
            2 if !on_horse => Err("Kỹ năng này phải cưỡi ngựa mới thi triển được! Hãy bấm [M] để lên ngựa."),
            _ => Ok(()),
        }
    }

    pub fn cast_snd(&self, sex: i32) -> &str {
        let primary = if sex != 0 {
            &self.fm_cast_snd
        } else {
            &self.man_cast_snd
        };
        if !primary.is_empty() {
            primary
        } else if sex != 0 {
            &self.man_cast_snd
        } else {
            &self.fm_cast_snd
        }
    }

    /// Authentic VLTK 1 cast/attack pose matching Kingsoft `KNpc::CastSkill` (`KNpc.cpp:1754-1797`)
    /// and `Skills.txt` `CharAnimId` (`9` = `cdo_attack` / `攻击1`, `10` = `cdo_attack1` / `攻击2`,
    /// `11` = `cdo_magic` / `魔法`).
    pub fn cast_action(&self, equipped_ranged: bool, swing_seq: u32) -> crate::npcres::PlayerAction {
        use crate::npcres::PlayerAction;
        if self.is_aura || matches!(self.skill_style, 2 | 3) {
            return PlayerAction::Magic;
        }
        // Đường Môn hidden-weapon skills (Phi Tiêu / Phi Đao / Tụ Tiễn) use `攻击1`/`攻击2` -> `暗器投掷` (MG01)
        let is_ranged_throw = matches!(self.eqt_limit, 100..=102)
            || (equipped_ranged
                && self.skill_style == 0
                && self.char_anim_id != 14
                && (self.is_physical || matches!(self.id, 1 | 2 | 53 | 45 | 54 | 249 | 250)));
        if is_ranged_throw {
            return if swing_seq % 3 == 2 {
                PlayerAction::Attack2
            } else {
                PlayerAction::Attack
            };
        }
        match self.char_anim_id {
            9 => {
                if swing_seq % 3 == 2 {
                    PlayerAction::Attack2
                } else {
                    PlayerAction::Attack
                }
            }
            10 => {
                if swing_seq % 3 == 2 {
                    PlayerAction::Attack
                } else {
                    PlayerAction::Attack2
                }
            }
            _ => {
                // Weapon-bound ngoại công martial skills (e.g. Vô Tướng Trảm, Huyền Âm Trảm,
                // Thiên Hạ Vô Cẩu, Ngạo Tuyết Tiêu Phong, Bổng Đả Ác Cẩu, Phong Hoa Tuyết Nguyệt)
                // execute `cdo_attack`/`cdo_attack1` per `KNpc.cpp:1775` (`IsPhysical` in VoLam_Client).
                let weapon_strike = self.eqt_limit >= 0
                    && matches!(self.skill_style, 0 | 1)
                    && (self.is_physical
                        || matches!(self.eqt_limit, 1..=5 | 100..=102)
                        || matches!(self.id, 85 | 155));
                if weapon_strike {
                    if swing_seq % 3 == 2 {
                        PlayerAction::Attack2
                    } else {
                        PlayerAction::Attack
                    }
                } else {
                    PlayerAction::Magic
                }
            }
        }
    }

    pub fn is_self_cast(&self) -> bool {
        self.skill_style == 2 || self.is_aura || ((self.target_self || self.target_ally) && !self.target_enemy)
    }

    /// Authentic VLOFFLINE per-skill cooldown in seconds (`TimePerCast` / `TimePerCastOnHorse` at 18 FPS).
    pub fn cooldown_secs(&self, on_horse: bool) -> f32 {
        let ticks = if on_horse && self.time_per_cast_on_horse > 0 {
            self.time_per_cast_on_horse
        } else {
            self.time_per_cast
        };
        if ticks > 0 {
            ticks as f32 / GAME_FPS
        } else {
            0.0
        }
    }

    /// `SkillStyle == 1` (`SKILL_SS_Melee`) with `MisslesForm == 12` (`Melee_ManyAttack`) and
    /// `ChildSkillNum > 1` (e.g. `323` Truy Tinh 5 hits, `325` Truy Phong 3 hits, `318` Đạt Ma 2 hits,
    /// `35` Dương Quan 3 hits, `41` Huyết Chiến 4 hits).
    pub fn is_melee_many_attack(&self) -> bool {
        self.skill_style == 1 && self.missles_form == 12 && self.child_skill_num > 1
    }

    /// Time between rapid consecutive strikes during a `Melee_ManyAttack` combo.
    pub fn melee_combo_interval_secs(&self) -> f32 {
        let ticks = if self.param1 > 0 { self.param1 } else { 9 }.clamp(5, 12);
        (ticks as f32 / GAME_FPS) * 0.42
    }

    /// VLOFFLINE Lua-exact `skill_misslenum_v` scaling by skill level.
    pub fn effective_missile_count(&self, skill_level: i32) -> usize {
        let lv = skill_level.max(1);
        let n = match self.id {
            // Phi Long Tại Thiên (gaibang.lua): 1..11 -> 1, 12..15 -> 2, 16..19 -> 3, 20+ -> 4
            357 => {
                if lv >= 20 { 4 } else if lv >= 16 { 3 } else if lv >= 12 { 2 } else { 1 }
            }
            // Thiên Hạ Vô Cẩu (gaibang.lua): 1 -> 1, 20+ -> 3
            359 => {
                if lv >= 18 { 3 } else if lv >= 10 { 2 } else { 1 }
            }
            // Băng Tung Vô Ảnh (cuiyan.lua): 1..5 -> 1, linear to 5 at Lv.20
            336 => {
                if lv <= 5 { 1 } else { (1 + ((lv - 5) * 4 + 7) / 15).min(5) }
            }
            // Thiên La Địa Võng (tangmen.lua): scales up to 5 homing blades
            58 => (1 + (lv / 4)).min(5),
            // Kháng Long Hữu Hối (gaibang.lua): 1..10 -> 1, scales up to 15 at Lv.20 (cap 12 for clarity)
            128 => {
                if lv <= 10 { 1 } else { (1 + ((lv - 10) * 14) / 10).min(12) }
            }
            // Vô Ngã Vô Kiếm (wudang.lua): 1 -> 1, scales to 8 at Lv.20
            165 => (1 + ((lv - 1) * 7) / 19).clamp(1, 8),
            // Phong Sương Toái Ảnh petals (emei.lua): 1..10 -> 2, 11..19 -> 3, 20+ -> 4
            331 => {
                if lv >= 20 { 4 } else if lv >= 11 { 3 } else { 2 }
            }
            _ => self.child_skill_num.max(1),
        };
        n.clamp(1, 16) as usize
    }

    /// VLOFFLINE Lua `skill_collideevent` + `Skills.txt` `ColideSkillId` (including 9x hidden burst sub-skills).
    pub fn effective_collide_skill(&self, skill_level: i32) -> u16 {
        let lv = skill_level.max(1);
        match self.id {
            // Băng Tung Vô Ảnh -> Băng Tâm Tuyết Liên (cuiyan.lua: Lv >= 10)
            336 if lv >= 10 => 382,
            // Phi Long Tại Thiên -> Long Chiến Vu Dã (gaibang.lua: Lv >= 10)
            357 if lv >= 10 => 389,
            // Nhân Kiếm Hợp Nhất -> Huyền Nhất Vô Tượng (wudang.lua: Lv >= 15)
            368 if lv >= 15 => 162,
            // Ngạo Tuyết Tiêu Phong -> Khiếu Phong Tam Liên Kích (kunlun.lua: Lv >= 10)
            372 if lv >= 10 => 373,
            _ => self.colide_skill_id,
        }
    }

    pub fn effective_start_skill(&self, _skill_level: i32) -> u16 {
        self.start_skill_id
    }

    pub fn effective_fly_skill(&self, _skill_level: i32) -> u16 {
        self.fly_skill_id
    }

    pub fn effective_vanish_skill(&self, _skill_level: i32) -> u16 {
        self.vanished_skill_id
    }
}

pub fn clean_asset_path(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed == "0" {
        String::new()
    } else {
        trimmed.to_string()
    }
}

#[derive(Resource, Default)]
pub struct SkillCatalog(pub HashMap<u16, SkillMeta>);

#[derive(Clone, Debug)]
pub struct ClientPotionDef {
    pub name: String,
    pub price: i32,
    pub icon: String,
    pub effects: Vec<(u16, i32, i32)>,
}

impl ClientPotionDef {
    pub fn effect_summary(&self) -> String {
        let mut parts = Vec::new();
        for &(attr_id, rate, frames) in &self.effects {
            let secs = frames as f32 / GAME_FPS;
            let ticks = (frames / 10).max(1);
            let total = rate * ticks;
            match attr_id {
                153 => parts.push(format!("+{rate} HP/0.56s ({secs:.1}s · Tổng +{total})")),
                154 => parts.push(format!("+{rate} MP/0.56s ({secs:.1}s · Tổng +{total})")),
                95 => parts.push(format!("+{rate} Thể lực/0.56s ({secs:.1}s · Tổng +{total})")),
                109 => parts.push(format!("Giải độc ({rate})")),
                _ => {}
            }
        }
        parts.join(" · ")
    }
}

#[derive(Resource, Default)]
pub struct PotionCatalog(pub HashMap<(u8, i32), ClientPotionDef>);

impl PotionCatalog {
    pub fn load(files: &Files) -> Self {
        let mut map = HashMap::new();
        let Some(txt) = files.text("settings/item/potion.txt") else {
            warn!("missing settings/item/potion.txt");
            return Self(map);
        };
        let mut lines = txt.lines();
        let Some(hdr_line) = lines.next() else {
            return Self(map);
        };
        let hdr: Vec<&str> = hdr_line.trim_end_matches('\r').split('\t').map(str::trim).collect();
        let col_eq = |name: &str| hdr.iter().position(|h| h.eq_ignore_ascii_case(name));
        let col_prefix = |prefix: &str| hdr.iter().position(|h| h.starts_with(prefix));
        let c_name = col_eq("名称");
        let c_detail = col_eq("具体类别");
        let c_level = col_eq("等级");
        let c_price = col_eq("价格");
        let c_icon = col_eq("动画文件名");
        let eff_cols: Vec<(Option<usize>, Option<usize>, Option<usize>)> = (1..=5)
            .map(|i| {
                (
                    col_eq(&format!("药品属性{i}")),
                    col_eq(&format!("属性{i}数值")),
                    col_prefix(&format!("属性{i}时间")),
                )
            })
            .collect();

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
            if line.trim().is_empty() {
                continue;
            }
            let cells: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            let raw_name = cell_str(&cells, c_name);
            if raw_name.is_empty() {
                continue;
            }
            let detail = cell_i32(&cells, c_detail).clamp(0, 10) as u8;
            let level = cell_i32(&cells, c_level).max(1);
            let price = cell_i32(&cells, c_price).max(1);
            let icon = cell_str(&cells, c_icon);
            let mut effects = Vec::new();
            for &(ca, cv, ct) in &eff_cols {
                let attr_id = cell_i32(&cells, ca);
                let rate = cell_i32(&cells, cv);
                let frames = cell_i32(&cells, ct);
                if attr_id > 0 && rate > 0 {
                    effects.push((attr_id as u16, rate, frames.max(1)));
                }
            }
            map.insert(
                (detail, level),
                ClientPotionDef {
                    name: crate::vi::item_name(&raw_name),
                    price,
                    icon,
                    effects,
                },
            );
        }
        info!("loaded {} client potion definitions", map.len());
        Self(map)
    }
}

fn load_skill_names_vi(files: &Files) -> HashMap<u16, (String, String)> {
    let mut out = HashMap::new();
    let Some(txt) = files.text("settings/skill_names_vi.txt") else {
        return out;
    };
    for line in txt.lines().skip(1) {
        let mut parts = line.trim_end_matches('\r').splitn(3, '\t');
        let Some(id_s) = parts.next() else { continue };
        let Ok(id) = id_s.trim().parse::<u16>() else { continue };
        let name = parts.next().unwrap_or("").trim().to_string();
        let desc = parts.next().unwrap_or("").trim().to_string();
        out.insert(id, (name, desc));
    }
    out
}

impl SkillCatalog {
    pub fn load(files: &Files) -> Self {
        let mut map = HashMap::new();
        let vi_map = load_skill_names_vi(files);
        let Some(txt) = files.text("settings/Skills.txt") else {
            warn!("missing settings/Skills.txt");
            return Self(map);
        };
        let mut lines = txt.lines();
        let Some(hdr_line) = lines.next() else {
            return Self(map);
        };
        let hdr: Vec<&str> = hdr_line.trim_end_matches('\r').split('\t').map(str::trim).collect();
        let col = |name: &str| hdr.iter().position(|h| h.eq_ignore_ascii_case(name));
        let (Some(c_name), Some(c_id), Some(c_icon)) = (col("SkillName"), col("SkillId"), col("SkillIcon")) else {
            return Self(map);
        };
        let c_desc = col("SkillDesc");
        let c_style = col("SkillStyle");
        let c_phys = col("IsPhysical");
        let c_melee = col("IsMelee");
        let c_aura = col("IsAura");
        let c_target_self = col("TargetSelf");
        let c_target_ally = col("TargetAlly");
        let c_target_enemy = col("TargetEnemy");
        let c_radius = col("AttackRadius");
        let c_mform = col("MisslesForm");
        let c_child_id = col("ChildSkillId");
        let c_cost_type = col("SkillCostType");
        let c_cost_val = col("CostValue");
        let c_cast_time = col("TimePerCast");
        let c_cast_time_horse = col("TimePerCastOnHorse");
        let c_wait_time = col("WaitTime");
        let c_param1 = col("Param1");
        let c_param2 = col("Param2");
        let c_rel_pos = col("RelativePosType");
        let c_child_num = col("ChildSkillNum");
        let c_req_lv = col("ReqLevel");
        let c_max_lv = col("MaxLevel");
        let c_horse = col("HorseLimit");
        let c_eqt = col("EqtLimit");
        let c_char_anim = col("CharAnimId");
        let c_state_id = col("StateSpecialId");
        let c_pre_cast = col("PreCastSpr");
        let c_start_ev = col("StartEvent");
        let c_start_id = col("StartSkillId");
        let c_fly_ev = col("FlyEvent");
        let c_fly_id = col("FlySkillId");
        let c_fly_time = col("FlyEventTime");
        let c_colide_ev = col("ColideEvent").or_else(|| col("CollideEvent"));
        let c_colide_id = col("ColideSkillId").or_else(|| col("CollidSkillId"));
        let c_vanish_ev = col("VanishedEvent");
        let c_vanish_id = col("VanishedSkillId");
        let c_man_snd = col("ManCastSnd");
        let c_fm_snd = col("FMCastSnd");
        let c_script = col("LvlSetScript");
        let lvl_cols: Vec<(Option<usize>, Option<usize>)> = (1..=10)
            .map(|k| (col(&format!("LvlSetting{k}")), col(&format!("LvlData{k}"))))
            .collect();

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
        let cell_i32_or = |cells: &[&str], idx: Option<usize>, default: i32| -> i32 {
            idx.and_then(|i| cells.get(i))
                .and_then(|s| s.trim().parse::<i32>().ok())
                .unwrap_or(default)
        };

        for line in lines {
            let cells: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            let Ok(id) = cells.get(c_id).map(|s| s.trim()).unwrap_or("").parse::<u16>() else {
                continue;
            };
            let raw_name = cells.get(c_name).map(|s| s.trim()).unwrap_or("");
            let fallback_name = crate::vi::skill_name(id, raw_name);
            let icon = cells.get(c_icon).map(|s| s.trim()).unwrap_or("").to_string();
            let raw_desc = cell_str(&cells, c_desc);
            let (name, desc) = if let Some((vi_name, vi_desc)) = vi_map.get(&id) {
                (
                    if vi_name.is_empty() { fallback_name } else { vi_name.clone() },
                    if vi_desc.is_empty() { raw_desc } else { vi_desc.clone() },
                )
            } else {
                (fallback_name, raw_desc)
            };

            let mut lvl_settings = Vec::new();
            for &(cs, cd) in &lvl_cols {
                let setting = cell_str(&cells, cs);
                let data = cell_str(&cells, cd);
                // Match `KSkills.cpp:2109`: empty LvlData is passed through; only literal "0" skips.
                if !setting.is_empty() && data != "0" {
                    lvl_settings.push((setting, data));
                }
            }

            map.insert(
                id,
                SkillMeta {
                    id,
                    name,
                    icon,
                    desc,
                    skill_style: cell_i32(&cells, c_style),
                    is_physical: cell_i32(&cells, c_phys) != 0,
                    is_melee: cell_i32(&cells, c_melee) != 0,
                    is_aura: cell_i32(&cells, c_aura) != 0,
                    target_self: cell_i32(&cells, c_target_self) != 0,
                    target_ally: cell_i32(&cells, c_target_ally) != 0,
                    target_enemy: cell_i32_or(&cells, c_target_enemy, 1) != 0,
                    attack_radius: cell_i32(&cells, c_radius),
                    missles_form: cell_i32(&cells, c_mform),
                    child_skill_id: cell_i32(&cells, c_child_id).max(0) as u16,
                    cost_type: cell_i32(&cells, c_cost_type),
                    base_cost: cell_i32(&cells, c_cost_val),
                    time_per_cast: cell_i32(&cells, c_cast_time),
                    time_per_cast_on_horse: cell_i32(&cells, c_cast_time_horse),
                    wait_time: cell_i32(&cells, c_wait_time),
                    param1: cell_i32(&cells, c_param1),
                    param2: cell_i32(&cells, c_param2),
                    relative_pos_type: cell_i32(&cells, c_rel_pos),
                    child_skill_num: cell_i32(&cells, c_child_num),
                    req_level: cell_i32(&cells, c_req_lv),
                    max_level: cell_i32(&cells, c_max_lv),
                    horse_limit: cell_i32(&cells, c_horse),
                    eqt_limit: cell_i32_or(&cells, c_eqt, -2),
                    char_anim_id: cell_i32_or(&cells, c_char_anim, 11),
                    state_special_id: cell_i32(&cells, c_state_id).max(0) as u16,
                    pre_cast_spr: clean_asset_path(&cell_str(&cells, c_pre_cast)),
                    start_skill_id: if cell_i32(&cells, c_start_ev) != 0 {
                        cell_i32(&cells, c_start_id).max(0) as u16
                    } else {
                        0
                    },
                    fly_skill_id: if cell_i32(&cells, c_fly_ev) != 0 {
                        cell_i32(&cells, c_fly_id).max(0) as u16
                    } else {
                        0
                    },
                    fly_event_time: cell_i32(&cells, c_fly_time),
                    colide_skill_id: if cell_i32(&cells, c_colide_ev) != 0 {
                        cell_i32(&cells, c_colide_id).max(0) as u16
                    } else {
                        0
                    },
                    vanished_skill_id: if cell_i32(&cells, c_vanish_ev) != 0 {
                        cell_i32(&cells, c_vanish_id).max(0) as u16
                    } else {
                        0
                    },
                    man_cast_snd: clean_asset_path(&cell_str(&cells, c_man_snd)),
                    fm_cast_snd: clean_asset_path(&cell_str(&cells, c_fm_snd)),
                    lvl_set_script: cell_str(&cells, c_script),
                    lvl_settings,
                },
            );
        }
        info!("loaded {} client skill definitions", map.len());
        Self(map)
    }
}

#[derive(Clone, Debug)]
pub struct SkillEntry {
    pub id: u16,
    pub level: i32,
    pub max_level: i32,
    pub req_level: i32,
    pub skill_style: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveSkillState {
    pub skill_id: u16,
    pub level: i32,
    pub remaining_secs: f32,
}

#[derive(Resource)]
pub struct PlayerStats {
    pub series: u8,
    pub level: i32,
    pub exp: i32,
    pub next_exp: i32,
    pub hp: i32,
    pub hp_max: i32,
    pub mp: i32,
    pub mp_max: i32,
    pub sp: i32,
    pub sp_max: i32,
    pub sp_smooth: f32,
    pub strength: i32,
    pub dexterity: i32,
    pub vitality: i32,
    pub energy: i32,
    pub attr_pts: i32,
    pub skill_pts: i32,
    pub walk_speed: i32,
    pub run_speed: i32,
    pub attack_frame: i32,
    pub cast_frame: i32,
    pub attack_speed: i32,
    pub cast_speed: i32,
    pub dmg: i32,
    pub dmg_max: i32,
    pub ar: i32,
    pub def: i32,
    pub rphy: i32,
    pub rcold: i32,
    pub rlight: i32,
    pub rfire: i32,
    pub rpois: i32,
    pub server_run: bool,
    pub server_sit: bool,
    pub fight_state: i32,
    pub sex: i32,
    pub synced: bool,
    pub faction: String,
    pub camp: i32,
    pub cur_camp: i32,
    pub cash: i32,
    pub ranged_weapon: bool,
    pub long_melee_weapon: bool,
    pub left_skill: u16,
    pub right_skill: Option<u16>,
    pub quick_keys: [Option<u16>; QUICK_KEY_COUNT],
    pub skills: Vec<SkillEntry>,
    pub horse: bool,
    /// Count left and item (genre, detail, level) of each quick slot.
    pub potions: [i32; QUICK_SLOTS],
    pub quick_potions: [Option<(u8, u8, i32)>; QUICK_SLOTS],
    pub hp_pot_frames: i32,
    pub mp_pot_frames: i32,
    pub portals: i32,
    pub lucky: i32,
    pub skill_states: Vec<ActiveSkillState>,
}

impl Default for PlayerStats {
    fn default() -> Self {
        Self {
            series: 1,
            level: 1,
            exp: 0,
            next_exp: 100,
            hp: 41,
            hp_max: 41,
            mp: 38,
            mp_max: 38,
            sp: 100,
            sp_max: 100,
            sp_smooth: 100.0,
            strength: 20,
            dexterity: 35,
            vitality: 20,
            energy: 25,
            attr_pts: 0,
            skill_pts: 0,
            walk_speed: 5,
            run_speed: 10,
            attack_frame: 18,
            cast_frame: 18,
            attack_speed: 0,
            cast_speed: 0,
            dmg: 5,
            dmg_max: 5,
            ar: 112,
            def: 8,
            rphy: -15,
            rcold: 0,
            rlight: 25,
            rfire: 0,
            rpois: 0,
            server_run: true,
            server_sit: false,
            fight_state: 0,
            sex: 0,
            synced: false,
            faction: String::new(),
            camp: 0,
            cur_camp: 0,
            cash: 0,
            ranged_weapon: false,
            long_melee_weapon: false,
            left_skill: 53,
            right_skill: None,
            quick_keys: [None; QUICK_KEY_COUNT],
            skills: Vec::new(),
            horse: false,
            potions: [0; QUICK_SLOTS],
            quick_potions: [None; QUICK_SLOTS],
            hp_pot_frames: 0,
            mp_pot_frames: 0,
            portals: 5,
            lucky: 0,
            skill_states: Vec::new(),
        }
    }
}

/// `qpot4` with prefix `qpot` is slot index 3.
fn quick_slot_index(key: &str, prefix: &str) -> Option<usize> {
    let n: usize = key.strip_prefix(prefix)?.parse().ok()?;
    (1..=QUICK_SLOTS).contains(&n).then(|| n - 1)
}

/// Keys `1` to `9`, the hotkeys of the quick slots.
pub const QUICK_SLOT_KEYS: [KeyCode; QUICK_SLOTS] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

/// 1-based quick slot whose key was pressed this frame.
pub fn pressed_quick_slot(keys: &ButtonInput<KeyCode>) -> Option<u8> {
    QUICK_SLOT_KEYS.iter().position(|&k| keys.just_pressed(k)).map(|i| i as u8 + 1)
}

impl PlayerStats {
    /// Parse `stat k=v ...` from server. Returns `true` if the player leveled up after initial sync.
    pub fn apply_stat_line(&mut self, line: &str) -> bool {
        let prev_level = self.level;
        let was_synced = self.synced;
        for token in line.split_whitespace().skip(1) {
            let Some((k, v)) = token.split_once('=') else { continue };
            if k == "faction" {
                self.faction = if v == "none" || v.is_empty() {
                    String::new()
                } else {
                    v.replace('_', " ")
                };
                continue;
            }
            if k == "sstates" {
                self.skill_states.clear();
                if v != "none" && !v.is_empty() {
                    for entry in v.split(',') {
                        let mut it = entry.split(':');
                        if let (Some(sid_s), Some(lv_s), Some(fr_s)) = (it.next(), it.next(), it.next()) {
                            if let (Ok(skill_id), Ok(level), Ok(frames)) =
                                (sid_s.parse::<u16>(), lv_s.parse::<i32>(), fr_s.parse::<i32>())
                            {
                                if skill_id > 0 && level > 0 && frames > 0 {
                                    self.skill_states.push(ActiveSkillState {
                                        skill_id,
                                        level,
                                        remaining_secs: frames as f32 / GAME_FPS,
                                    });
                                }
                            }
                        }
                    }
                }
                continue;
            }
            if let Some(slot_idx) = quick_slot_index(k, "qpot") {
                self.quick_potions[slot_idx] = if v == "none" {
                    None
                } else {
                    let parts: Vec<&str> = v.split(':').collect();
                    match parts.as_slice() {
                        [gs, ds, ls] => match (gs.parse::<u8>(), ds.parse::<u8>(), ls.parse::<i32>()) {
                            (Ok(g), Ok(d), Ok(l)) => Some((g, d, l)),
                            _ => self.quick_potions[slot_idx],
                        },
                        [ds, ls] => match (ds.parse::<u8>(), ls.parse::<i32>()) {
                            (Ok(d), Ok(l)) => Some((1, d, l)),
                            _ => self.quick_potions[slot_idx],
                        },
                        _ => self.quick_potions[slot_idx],
                    }
                };
                continue;
            }
            let Ok(val) = v.parse::<i32>() else { continue };
            if let Some(slot_idx) = quick_slot_index(k, "pot") {
                self.potions[slot_idx] = val.max(0);
                continue;
            }
            match k {
                "series" => self.series = val.clamp(0, 4) as u8,
                "level" => self.level = val.max(1),
                "exp" => self.exp = val.max(0),
                "next" => self.next_exp = val.max(1),
                "hp" => self.hp = val.max(0),
                "hpmax" => self.hp_max = val.max(1),
                "mp" => self.mp = val.max(0),
                "mpmax" => self.mp_max = val.max(1),
                "sp" => {
                    if !was_synced
                        || val == 0
                        || val == self.sp_max
                        || (self.sp_smooth - val as f32).abs() > 4.0
                    {
                        self.sp_smooth = val.max(0) as f32;
                    }
                    self.sp = val.max(0);
                }
                "spmax" => self.sp_max = val.max(1),
                "str" => self.strength = val,
                "dex" => self.dexterity = val,
                "vit" => self.vitality = val,
                "eng" => self.energy = val,
                "attr" => self.attr_pts = val.max(0),
                "spoint" => self.skill_pts = val.max(0),
                "ws" => self.walk_speed = val.max(1),
                "rs" => self.run_speed = val.max(1),
                "af" => self.attack_frame = val.max(1),
                "cf" => self.cast_frame = val.max(1),
                "as" => self.attack_speed = val,
                "cs" => self.cast_speed = val,
                "dmg" => {
                    self.dmg = val;
                    self.dmg_max = val;
                }
                "dmgmax" => self.dmg_max = val.max(self.dmg),
                "ar" => self.ar = val,
                "def" => self.def = val,
                "rphy" => self.rphy = val,
                "rcold" => self.rcold = val,
                "rlight" => self.rlight = val,
                "rfire" => self.rfire = val,
                "rpois" => self.rpois = val,
                "run" => self.server_run = val != 0,
                "sit" => self.server_sit = val != 0,
                "fight" => self.fight_state = val,
                "sex" => self.sex = val,
                "cash" => self.cash = val.max(0),
                "camp" => self.camp = val,
                "curcamp" => self.cur_camp = val,
                "horse" => self.horse = val != 0,
                "hpot" => self.hp_pot_frames = val.max(0),
                "mpot" => self.mp_pot_frames = val.max(0),
                "portals" => self.portals = val.max(0),
                "lucky" => self.lucky = val.max(0),
                _ => {}
            }
        }
        self.synced = true;
        was_synced && self.level > prev_level
    }

    /// Authentic JX1 `KNpc::DoSkill` / `KNpc::DoAttack` total frames (`base * 100 / (100 + speed)`).
    pub fn action_total_frames(&self, is_physical: bool) -> i32 {
        let (base, speed) = if is_physical {
            (self.attack_frame.max(1), self.attack_speed)
        } else {
            (self.cast_frame.max(1), self.cast_speed)
        };
        (base * 100 / (100 + speed).max(10)).max(1)
    }

    /// Authentic JX1 attack/cast cycle duration in seconds (`nTotalFrame / 18.0`).
    pub fn attack_cycle_secs(&self, is_physical: bool) -> f32 {
        self.action_total_frames(is_physical) as f32 / GAME_FPS
    }

    pub fn series_name(&self) -> &'static str {
        match self.series {
            0 => "Kim",
            1 => "Mộc",
            2 => "Thủy",
            3 => "Hỏa",
            4 => "Thổ",
            _ => "Vô",
        }
    }

    pub fn title_name(&self) -> &str {
        if !self.faction.is_empty() {
            return match self.faction.as_str() {
                "唐门" | "tangmen" => "Đường Môn",
                "天王帮" | "tianwang" => "Thiên Vương Bang",
                "少林派" | "shaolin" => "Thiếu Lâm",
                "五毒教" | "wudu" => "Ngũ Độc",
                "峨嵋派" | "emei" => "Nga Mi",
                "翠烟门" | "cuiyan" => "Thúy Yên",
                "丐帮" | "gaibang" => "Cái Bang",
                "天忍教" | "tianren" => "Thiên Nhẫn",
                "武当派" | "wudang" => "Võ Đang",
                "昆仑派" | "kunlun" => "Côn Lôn",
                other => other,
            };
        }
        match self.series {
            0 => "Tân thủ hệ Kim",
            1 => "Tân thủ hệ Mộc",
            2 => "Tân thủ hệ Thủy",
            3 => "Tân thủ hệ Hỏa",
            4 => "Tân thủ hệ Thổ",
            _ => "Tân thủ giang hồ",
        }
    }

    /// Basic attack skill matching `VLOFFLINE/Client/settings/ClientWeaponSkill.txt`:
    /// `2` = Ám khí (detail 1), `1` = Trường binh Côn/Thương (detail 0, particular 2/3), `53` = Đoản/Song binh/Tay không.
    pub fn basic_skill_id(&self) -> u16 {
        if self.ranged_weapon {
            2
        } else if self.long_melee_weapon {
            1
        } else {
            53
        }
    }

    pub fn skill_level(&self, skill_id: u16) -> i32 {
        self.skills
            .iter()
            .find(|s| s.id == skill_id)
            .map(|s| s.level)
            .unwrap_or(1)
    }

    /// Skills shown in the Võ công window: shows only the basic attack matching the equipped weapon (`1`, `2`, or `53`).
    pub fn visible_skills(&self) -> Vec<SkillEntry> {
        let active_basic = self.basic_skill_id();
        self.skills
            .iter()
            .filter(|s| !matches!(s.id, 1 | 2 | 53) || s.id == active_basic)
            .cloned()
            .collect()
    }

    /// Update weapon mode when inventory syncs; auto-switches basic attack between `53` (short melee), `1` (long melee), and `2` (ranged).
    pub fn set_weapon_mode(&mut self, ranged: bool, long_melee: bool) {
        self.ranged_weapon = ranged;
        self.long_melee_weapon = !ranged && long_melee;
        let basic = self.basic_skill_id();
        if matches!(self.left_skill, 1 | 2 | 53) {
            self.left_skill = basic;
        }
        if let Some(rs) = self.right_skill {
            if matches!(rs, 1 | 2 | 53) {
                self.right_skill = Some(basic);
            }
        }
        for slot in &mut self.quick_keys {
            if let Some(sid) = *slot {
                if matches!(sid, 1 | 2 | 53) {
                    *slot = Some(basic);
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn set_ranged_weapon(&mut self, ranged: bool) {
        self.set_weapon_mode(ranged, false);
    }

    /// Learned active/non-passive skills (`level >= 1`) that can be placed into Left/Right hotbar slots or bound to `F2`..`F8`.
    pub fn usable_skills(&self) -> Vec<SkillEntry> {
        self.visible_skills()
            .into_iter()
            .filter(|s| s.level >= 1 && s.skill_style != 3)
            .collect()
    }

    /// Skills allowed in the Left or Right hotbar picker (`IsAura` skills are Right-slot only, matching `LRSkill = 2`).
    pub fn usable_skills_for_side(&self, side: Option<SkillSlotSide>, catalog: &SkillCatalog) -> Vec<SkillEntry> {
        let mut list = self.usable_skills();
        if side == Some(SkillSlotSide::Left) {
            list.retain(|s| !catalog.0.get(&s.id).is_some_and(|m| m.is_aura));
        }
        list
    }

    pub fn hotkey_label(&self, skill_id: u16) -> Option<&'static str> {
        self.quick_keys
            .iter()
            .position(|&s| s == Some(skill_id))
            .map(|i| QUICK_KEY_LABELS[i])
    }

    pub fn bind_quick_key(&mut self, key_idx: usize, skill_id: u16) {
        if key_idx >= QUICK_KEY_COUNT {
            return;
        }
        for slot in &mut self.quick_keys {
            if *slot == Some(skill_id) {
                *slot = None;
            }
        }
        self.quick_keys[key_idx] = Some(skill_id);
    }

    /// Keep Left/Right slots valid and auto-populate the empty Right slot when learning Khinh Công or a faction skill.
    pub fn on_skills_synced(&mut self) {
        let basic = self.basic_skill_id();
        let has_usable = |id: u16| self.skills.iter().any(|s| s.id == id && s.level >= 1);
        if matches!(self.left_skill, 1 | 2 | 53) || !has_usable(self.left_skill) {
            self.left_skill = basic;
        }
        if let Some(rs) = self.right_skill {
            if matches!(rs, 1 | 2 | 53) {
                self.right_skill = Some(basic);
            } else if !has_usable(rs) {
                self.right_skill = None;
            }
        }
        if self.right_skill.is_none() {
            if has_usable(210) {
                self.right_skill = Some(210);
            } else if let Some(sk) = self
                .skills
                .iter()
                .find(|s| !matches!(s.id, 1 | 2 | 53 | 210) && s.level >= 1 && s.skill_style != 3)
            {
                self.right_skill = Some(sk.id);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct TargetInfo {
    pub name: String,
    pub level: i16,
    pub hp: i32,
    pub hp_max: i32,
}

#[derive(Resource, Default)]
pub struct InGameUiState {
    pub status_open: bool,
    pub skills_open: bool,
    pub inventory_open: bool,
    pub skill_picker: Option<SkillSlotSide>,
    pub pointer_over_ui: bool,
    pub target: Option<TargetInfo>,
    pub map_name: String,
    pub player_coords: (i32, i32),
}

#[derive(Resource, Default)]
pub struct HudActions {
    pub toggle_run: bool,
    pub toggle_sit: bool,
    pub toggle_quests: bool,
    pub trigger_jump: bool,
    pub toggle_horse: bool,
    pub toggle_team: bool,
    pub open_system_menu: bool,
    pub open_shop: bool,
    pub use_potion: Option<u8>,
    pub pending_aura_skill: Option<u16>,
    pub pending_missiles: Vec<(u16, Vec2, Vec2)>,
    pub pending_hit_impacts: Vec<(u16, Vec2)>,
    pub pending_buffs: Vec<u16>,
    pub cast_skill: Option<u16>,
    pub add_stat: Option<&'static str>,
    pub add_skill: Option<u16>,
    pub add_exp: Option<i32>,
}

#[derive(Component)]
pub struct UiBlocker;

#[derive(Component)]
pub struct TargetPanel;

#[derive(Component)]
pub struct StatusPanel;

#[derive(Component)]
pub struct StatusPortrait {
    pub male: Handle<Image>,
    pub female: Handle<Image>,
}

#[derive(Component)]
pub struct SkillsPanel;

#[derive(Component)]
pub struct SkillPickerPanel;

#[derive(Component)]
pub struct SkillPickerTile(pub usize);

#[derive(Component)]
pub struct SkillPickerIcon(pub usize);

#[derive(Component)]
pub struct SkillPickerHotkey(pub usize);

#[derive(Component)]
pub struct SkillPickerTitle;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Always,
    Status,
    Inventory,
    Skills,
    SkillPicker,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HudBtnAction {
    OpenSkillPicker(SkillSlotSide),
    PickSkillTile(usize),
    ToggleRun,
    ToggleSit,
    ToggleStatus,
    ToggleInventory,
    ToggleSkills,
    ToggleQuests,
    CloseStatus,
    /// "Vật phẩm" of the status window: opens the bag.
    OpenInventory,
    /// A button of the bag window (`UiItem.ini`).
    Bag(crate::bag_layout::BagBtn),
    CloseSkills,
    ToggleHorse,
    ToggleTeam,
    OpenSystemMenu,
    OpenShop,
    UsePotion(u8),
    AddStat(&'static str),
    SkillRowAction(usize),
}

#[derive(Component)]
pub struct HudBtn {
    pub panel: PanelKind,
    pub action: HudBtnAction,
    pub disabled: bool,
    pub active: bool,
    pub highlight: bool,
    pub was_hot: bool,
}

#[derive(Component)]
pub struct SprBtnFrames {
    pub up: Handle<Image>,
    pub down: Handle<Image>,
    pub over: Handle<Image>,
}

impl SprBtnFrames {
    /// `Up=`, `Down=` and `Over=` name the frames. A `CheckBox` shows no hover frame.
    fn from_ini(files: &Files, images: &mut Assets<Image>, sec: &Section) -> Option<Self> {
        let frames = crate::ui::load_spr_frames(files, images, sec.str("Image")?);
        let frame = |k: &str| frames.get(sec.num(k).unwrap_or(0.0) as usize).or(frames.first()).cloned();
        let up = frame("Up")?;
        let checkbox = sec.num("CheckBox") == Some(1.0);
        Some(Self { down: frame("Down")?, over: if checkbox { up.clone() } else { frame("Over")? }, up })
    }
}

impl HudBtn {
    pub(crate) fn new(panel: PanelKind, action: HudBtnAction) -> Self {
        Self {
            panel,
            action,
            disabled: false,
            active: false,
            highlight: false,
            was_hot: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BarKind {
    Life,
    Mana,
    Stamina,
    Exp,
    TargetLife,
}

#[derive(Component)]
pub struct BarFill {
    pub kind: BarKind,
    /// Width of the bar image, for a bar that is cut and not stretched.
    pub image_px: Option<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HudTextKind {
    Level,
    HpText,
    MpText,
    SpText,
    ExpText,
    TargetTitle,
    TargetHp,
    LeftSlotBadge,
    RightSlotBadge,
    PotionCount(u8),
}

#[derive(Component)]
pub struct HudTextTag(pub HudTextKind);

#[derive(Component)]
pub struct HotbarSlotIcon(pub usize);

#[derive(Component)]
pub struct QuickPotionIcon(pub u8);

pub const MAX_BUFF_SLOTS: usize = 6;

#[derive(Component)]
pub struct BuffSlotRoot(pub usize);

#[derive(Component)]
pub struct BuffSlotIcon(pub usize);

#[derive(Component)]
pub struct BuffSlotTimer(pub usize);

/// Icon path for timed `AddSkillState` buffs (440 Tiên Thảo Lộ, 441 Thiên Sơn Bảo Lộ, 442 Bách Quả Lộ).
pub fn skill_state_icon(skill_id: u16) -> Option<&'static str> {
    match skill_id {
        440 => Some(r"\spr\item\medecine\xiancaolu.spr"),
        441 => Some(r"\spr\item\medecine\tianshanyulu.spr"),
        442 => Some(r"\spr\item\medecine\baiguolu.spr"),
        _ => None,
    }
}

/// Formats remaining buff duration as `MM:SS` (e.g. `59:59`, `04:05`).
pub fn format_buff_timer(secs: f32) -> String {
    let total = secs.max(0.0).ceil() as u32;
    let mins = total / 60;
    let rem = total % 60;
    format!("{mins:02}:{rem:02}")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatusField {
    Name,
    Title,
    Lucky,
    Repute,
    Level,
    Rank,
    Life,
    Mana,
    Stamina,
    Series,
    Strength,
    Vitality,
    Dexterity,
    Energy,
    Exp,
    LeftDmg,
    RightDmg,
    Accuracy,
    Defense,
    RunSpeed,
    AtkSpeed,
    AttrPts,
    RPhy,
    RCold,
    RLight,
    RFire,
    RPois,
}

#[derive(Component)]
pub struct StatusTextTag(pub StatusField);

#[derive(Component)]
pub struct SkillRow(pub usize);

#[derive(Component)]
pub struct SkillRowIcon(pub usize);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SkillRowField {
    Title,
    Sub,
    BtnLabel,
}

#[derive(Component)]
pub struct SkillRowText(pub usize, pub SkillRowField);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SkillPanelField {
    Points,
    FooterTip,
}

#[derive(Component)]
pub struct SkillPanelText(pub SkillPanelField);

pub(crate) fn load_icon(
    files: &Files,
    images: &mut Assets<Image>,
    cache: &mut HashMap<String, Handle<Image>>,
    vpath: &str,
) -> Option<Handle<Image>> {
    if vpath.is_empty() {
        return None;
    }
    if let Some(h) = cache.get(vpath) {
        return Some(h.clone());
    }
    let spr = files.spr(vpath)?;
    let img = full_frame_image(&spr, 0)?;
    let h = images.add(img);
    cache.insert(vpath.to_string(), h.clone());
    Some(h)
}

/// The ini coordinates are in an 800x600 frame, drawn unscaled and centred on the window.
const HUD_FRAME_W: f32 = 800.0;
const HUD_FRAME_H: f32 = 600.0;
/// The vitals bar with the numbers that hang below it.
const TOP_BAR_H: f32 = 27.0;
/// First painted row of the bottom part of `Main.spr`.
const BOTTOM_ART_TOP: f32 = 508.0;
/// First row of the tool buttons, which float above the art.
const BOTTOM_FRAME_TOP: f32 = 502.0;
/// Painted parts of the bottom bar: the long slab and the hump behind the two skills.
const BOTTOM_SOLID: [Rect4; 2] = [
    Rect4 { x: 0.0, y: 543.0, w: 800.0, h: 57.0 },
    Rect4 { x: 340.0, y: 508.0, w: 134.0, h: 35.0 },
];
/// Sections of `UiToolsControlBar.ini`. The client has no feature yet for the ones without an action.
const TOOL_BUTTONS: [(&str, Option<HudBtnAction>); 15] = [
    ("Run", Some(HudBtnAction::ToggleRun)),
    ("Sit", Some(HudBtnAction::ToggleSit)),
    ("Horse", Some(HudBtnAction::ToggleHorse)),
    ("Exchange", None),
    ("PK", None),
    ("Status", Some(HudBtnAction::ToggleStatus)),
    ("Items", Some(HudBtnAction::ToggleInventory)),
    ("ItemEx", None),
    ("Skills", Some(HudBtnAction::ToggleSkills)),
    ("Task", Some(HudBtnAction::ToggleQuests)),
    ("Friend", None),
    ("Team", Some(HudBtnAction::ToggleTeam)),
    ("Faction", None),
    ("ChatRoom", None),
    ("Options", Some(HudBtnAction::OpenSystemMenu)),
];

/// The sections of one `Ui/ui3` layout file.
struct Layout(Vec<Section>);

impl Layout {
    fn get(&self, name: &str) -> Option<&Section> {
        self.0.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }
}

fn load_layout(files: &Files, name: &str) -> Layout {
    let path = format!(r"\Ui\ui3\{name}.ini");
    let text = files.text(&path).unwrap_or_else(|| {
        warn!("missing layout {path}");
        String::new()
    });
    Layout(crate::ui::parse_ini(&text))
}

fn abs_node(r: Rect4, origin: Vec2) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(r.x + origin.x),
        top: Val::Px(r.y + origin.y),
        width: Val::Px(r.w),
        height: Val::Px(r.h),
        ..default()
    }
}

/// Visible part of a bar image, as the original `IR_UpdateImagePart`: whole pixels, and an
/// empty bar when the full value is not known yet.
fn bar_part(cur: f32, full: f32, image_px: f32) -> f32 {
    if full <= 0.0 || cur <= 0.0 {
        return 0.0;
    }
    (image_px * (cur / full).min(1.0)).floor()
}

/// One value of the vitals bar: the image that is cut by the value, and its number.
fn spawn_vital(
    bar: &mut ChildSpawnerCommands,
    files: &Files,
    images: &mut Assets<Image>,
    layout: &Layout,
    name: &str,
    kind: Option<BarKind>,
    text: HudTextKind,
) {
    let Some(sec) = layout.get(name) else { return };
    let origin = Vec2::new(sec.rect().x, sec.rect().y);
    let image_sec = layout.get(&format!("{name}_Image"));
    if let Some((kind, img)) = kind.zip(image_sec) {
        let path = img.str("Image").unwrap_or_default();
        if let (Some(spr), Some(h)) = (files.spr(path), crate::ui::load_spr_frame(files, images, path, 0)) {
            let (w, h_px) = (spr.width as f32, spr.height as f32);
            // `PartType=1` empties from the left, so the image keeps its right edge.
            let from_right = img.num("PartType") == Some(1.0);
            let at = Rect4 { x: img.rect().x, y: img.rect().y, w, h: h_px };
            bar.spawn(abs_node(at, origin)).with_children(|track| {
                let edge = |n: Node| if from_right {
                    Node { right: Val::Px(0.0), ..n }
                } else {
                    Node { left: Val::Px(0.0), ..n }
                };
                let base = Node {
                    position_type: PositionType::Absolute,
                    top: Val::Px(0.0),
                    height: Val::Px(h_px),
                    ..default()
                };
                track
                    .spawn((
                        edge(Node { width: Val::Px(0.0), overflow: Overflow::clip(), ..base.clone() }),
                        BarFill { kind, image_px: Some(w) },
                    ))
                    .with_children(|fill| {
                        fill.spawn((edge(Node { width: Val::Px(w), ..base }), ImageNode::new(h)));
                    });
            });
        }
    }
    if let Some(t) = layout.get(&format!("{name}_Text")) {
        bar.spawn((
            abs_node(t.rect(), origin),
            BitmapText {
                size: t.num("Font").unwrap_or(12.0) as u32,
                color: t.color("Color").unwrap_or(Color::WHITE),
                align: Align::from_ini(t.num("HAlign").unwrap_or(0.0)),
                ..default()
            },
            HudTextTag(text),
        ));
    }
}

/// The number on a quick slot. One item shows none, as in `KImmediaItem::PaintWindow`.
fn quick_count_text(bound: bool, count: i32) -> String {
    if bound && count != 1 { count.to_string() } else { String::new() }
}

fn spawn_quick_slot(frame: &mut ChildSpawnerCommands, r: Rect4, origin: Vec2, slot: u8) {
    frame
        .spawn((
            Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..abs_node(r, origin)
            },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
            HudBtn::new(PanelKind::Always, HudBtnAction::UsePotion(slot)),
        ))
        .with_children(|q| {
            q.spawn((
                ImageNode::default(),
                Node { width: Val::Px(26.0), height: Val::Px(26.0), ..default() },
                Visibility::Hidden,
                QuickPotionIcon(slot),
            ));
            // `KImmediaItem::PaintWindow`: font 12 in the bottom right corner.
            q.spawn((
                abs_node(Rect4 { x: 0.0, y: r.h - 13.0, w: r.w, h: 12.0 }, Vec2::ZERO),
                BitmapText {
                    color: Color::srgb_u8(255, 255, 0),
                    align: Align::Right,
                    ..default()
                },
                HudTextTag(HudTextKind::PotionCount(slot)),
            ));
        });
}

fn spawn_skill_slot(
    frame: &mut ChildSpawnerCommands,
    r: Rect4,
    origin: Vec2,
    index: usize,
    side: SkillSlotSide,
    badge: HudTextKind,
) {
    frame
        .spawn((
            Node { overflow: Overflow::clip(), ..abs_node(r, origin) },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
            HudBtn::new(PanelKind::Always, HudBtnAction::OpenSkillPicker(side)),
        ))
        .with_children(|slot| {
            slot.spawn((
                ImageNode::default(),
                abs_node(Rect4 { x: 0.0, y: 0.0, w: r.w, h: r.h }, Vec2::ZERO),
                Visibility::Hidden,
                HotbarSlotIcon(index),
            ));
            slot.spawn((
                abs_node(Rect4 { x: 0.0, y: r.h - 13.0, w: r.w, h: 12.0 }, Vec2::ZERO),
                BitmapText { color: TEXT_JADE, align: Align::Right, ..default() },
                HudTextTag(badge),
            ));
        });
}

/// A button from its ini section. Without an action it is only drawn.
fn spawn_ini_btn(
    frame: &mut ChildSpawnerCommands,
    files: &Files,
    images: &mut Assets<Image>,
    sec: &Section,
    origin: Vec2,
    action: Option<HudBtnAction>,
) {
    let path = sec.str("Image").unwrap_or_default();
    let (Some(spr), Some(frames)) = (files.spr(path), SprBtnFrames::from_ini(files, images, sec)) else {
        return;
    };
    // The original draws the sprite at its own size from the corner of the box.
    let at = Rect4 { w: spr.width as f32, h: spr.height as f32, ..sec.rect() };
    let mut btn = frame.spawn((
        abs_node(at, origin),
        ImageNode::new(frames.up.clone()),
        UiSurface::new(UiSurfaceKind::BottomHud, UiLayer::HUD_BOTTOM),
    ));
    if let Some(action) = action {
        btn.insert((
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
            frames,
            HudBtn::new(PanelKind::Always, action),
        ));
    }
}

fn spawn_bar_row(
    parent: &mut ChildSpawnerCommands,
    kind: BarKind,
    text_kind: HudTextKind,
    fill_color: Color,
    height: f32,
    font_size: f32,
    initial_text: &str,
) {
    parent
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Px(height),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                overflow: Overflow::clip(),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(BG_TRACK),
            BorderColor::all(BORDER_DIM),
        ))
        .with_children(|track| {
            track.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    ..default()
                },
                BackgroundColor(fill_color),
                BarFill { kind, image_px: None },
            ));
            track.spawn((
                BitmapText::label(initial_text, font_size, Color::WHITE),
                HudTextTag(text_kind),
            ));
        });
}

fn spawn_close_btn(parent: &mut ChildSpawnerCommands, panel: PanelKind, action: HudBtnAction) {
    parent
        .spawn((
            Node {
                width: Val::Px(34.0),
                height: Val::Px(30.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.5)),
                border_radius: BorderRadius::all(Val::Px(7.0)),
                ..default()
            },
            BackgroundColor(BG_CLOSE),
            BorderColor::all(BORDER_GOLD),
            HudBtn::new(panel, action),
        ))
        .with_children(|b| {
            b.spawn((
                BitmapText::label("×", 18.0, TEXT_MAIN),
            ));
        });
}

pub fn spawn_in_game_ui(
    commands: &mut Commands,
    files: &Files,
    images: &mut Assets<Image>,
    role_name: &str,
    open_panels: bool,
    ui_state: &mut InGameUiState,
) {
    ui_state.status_open = open_panels;
    ui_state.skills_open = open_panels;

    let header = load_layout(files, "UiHeaderControlBar");
    let player_bar = load_layout(files, "UiPlayerBar");
    let tools = load_layout(files, "UiToolsControlBar");

    // 1. Vitals bar (`UiHeaderControlBar.ini`), in an 800 px frame centred on the window.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            GlobalZIndex(UiLayer::HUD_BASE),
        ))
        .with_children(|wrap| {
            wrap.spawn(Node {
                width: Val::Px(HUD_FRAME_W),
                height: Val::Px(TOP_BAR_H),
                flex_shrink: 0.0,
                ..default()
            })
            .with_children(|frame| {
                let Some(main) = header.get("Main") else { return };
                let mut bar = frame.spawn((
                    abs_node(main.rect(), Vec2::ZERO),
                    UiSurface::new(UiSurfaceKind::TopHud, UiLayer::HUD_BASE),
                ));
                if let Some(h) = main.str("Image").and_then(|p| crate::ui::load_spr_frame(files, images, p, 0)) {
                    bar.insert(ImageNode::new(h));
                }
                bar.with_children(|bar| {
                    for (name, kind, text) in [
                        ("Stamina", BarKind::Stamina, HudTextKind::SpText),
                        ("Life", BarKind::Life, HudTextKind::HpText),
                        ("Mana", BarKind::Mana, HudTextKind::MpText),
                        ("Exp", BarKind::Exp, HudTextKind::ExpText),
                    ] {
                        spawn_vital(bar, files, images, &header, name, Some(kind), text);
                    }
                    spawn_vital(bar, files, images, &header, "Level", None, HudTextKind::Level);
                });

                // Active Effects Strip (Buffs & Debuffs) below the Stamina bar. Three fit beside
                // the target plate, which starts 290 px from the left of the frame.
                frame.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(main.rect().x + header.get("Stamina").map_or(0.0, |s| s.rect().x)),
                        top: Val::Px(TOP_BAR_H + 4.0),
                        max_width: Val::Px(114.0),
                        flex_direction: FlexDirection::Row,
                        flex_wrap: FlexWrap::Wrap,
                        column_gap: Val::Px(3.0),
                        row_gap: Val::Px(4.0),
                        ..default()
                    },
                ))
                .with_children(|row| {
                    for idx in 0..MAX_BUFF_SLOTS {
                        row.spawn((
                            Node {
                                display: Display::None,
                                width: Val::Px(36.0),
                                height: Val::Px(40.0),
                                flex_direction: FlexDirection::Column,
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                row_gap: Val::Px(1.0),
                                border: UiRect::all(Val::Px(1.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.05, 0.04, 0.03, 0.82)),
                            BorderColor::all(BORDER_GOLD),
                            BuffSlotRoot(idx),
                        ))
                        .with_children(|slot| {
                            slot.spawn((
                                ImageNode::default(),
                                Node {
                                    width: Val::Px(24.0),
                                    height: Val::Px(24.0),
                                    ..default()
                                },
                                Visibility::Hidden,
                                BuffSlotIcon(idx),
                            ));
                            slot.spawn((
                                BitmapText::label("", 10.0, Color::srgb_u8(255, 224, 102)),
                                BuffSlotTimer(idx),
                            ));
                        });
                    }
                });
            });
        });

    // 2. Top-Center Target Monster Plate (right below the enlarged top bar)
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(TOP_BAR_H + 6.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::FlexStart,
                ..default()
            },
            GlobalZIndex(UiLayer::HUD_BASE),
        ))
        .with_children(|wrap| {
            wrap.spawn((
                Node {
                    width: Val::Px(220.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(5.0),
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(7.0)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(9.0)),
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(BG_PANEL),
                BorderColor::all(TEXT_RED),
                UiSurface::new(UiSurfaceKind::TopHud, UiLayer::HUD_BASE),
                TargetPanel,
            ))
            .with_children(|tp| {
                tp.spawn((
                    BitmapText::label("", 13.0, TEXT_MAIN),
                    HudTextTag(HudTextKind::TargetTitle),
                ));
                spawn_bar_row(tp, BarKind::TargetLife, HudTextKind::TargetHp, BAR_HP, 15.0, 11.0, "");
            });
        });

    // 3. Title strip at the top left corner of `Main.spr`
    let main_art = player_bar.get("Main").and_then(|m| m.str("Image")).unwrap_or_default().to_string();
    let mut strip = commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Px(122.0),
            height: Val::Px(17.0),
            ..default()
        },
        GlobalZIndex(UiLayer::HUD_BASE),
        UiSurface::new(UiSurfaceKind::TopHud, UiLayer::HUD_BASE),
    ));
    if let Some(h) = crate::ui::load_spr_crop(files, images, &main_art, 0, 0, 0, 122, 17) {
        strip.insert(ImageNode::new(h));
    }
    if let Some(sec) = player_bar.get("DateTime") {
        strip.with_children(|strip| {
            strip.spawn((
                abs_node(sec.rect(), Vec2::ZERO),
                BitmapText {
                    text: "Võ Lâm Truyền Kỳ".into(),
                    color: sec.color("Color").unwrap_or(TEXT_GOLD),
                    align: Align::Center,
                    ..default()
                },
            ));
        });
    }

    // 4. Bottom bar: quick items, the two skills, shop (`UiPlayerBar.ini`) and tools (`UiToolsControlBar.ini`)
    let bottom_art = crate::ui::load_spr_crop(
        files,
        images,
        &main_art,
        0,
        0,
        BOTTOM_ART_TOP as u32,
        HUD_FRAME_W as u32,
        BOTTOM_HUD_H as u32,
    );
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                bottom: Val::Px(0.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            GlobalZIndex(UiLayer::HUD_BOTTOM),
        ))
        .with_children(|wrap| {
            wrap.spawn(Node {
                width: Val::Px(HUD_FRAME_W),
                height: Val::Px(HUD_FRAME_H - BOTTOM_FRAME_TOP),
                flex_shrink: 0.0,
                ..default()
            })
            .with_children(|frame| {
                let origin = Vec2::new(0.0, -BOTTOM_FRAME_TOP);
                if let Some(h) = bottom_art {
                    let art = Rect4 { x: 0.0, y: BOTTOM_ART_TOP, w: HUD_FRAME_W, h: BOTTOM_HUD_H };
                    frame.spawn((abs_node(art, origin), ImageNode::new(h)));
                }
                // Only the painted parts stop the mouse; a click beside them still walks.
                for solid in BOTTOM_SOLID {
                    frame.spawn((
                        abs_node(solid, origin),
                        UiSurface::new(UiSurfaceKind::BottomHud, UiLayer::HUD_BOTTOM),
                    ));
                }

                for slot in 1..=QUICK_SLOTS as u8 {
                    if let Some(sec) = player_bar.get(&format!("Item_{}", slot - 1)) {
                        spawn_quick_slot(frame, sec.rect(), origin, slot);
                    }
                }
                for (i, side, badge, name) in [
                    (0, SkillSlotSide::Left, HudTextKind::LeftSlotBadge, "ImediaLeftSkill"),
                    (1, SkillSlotSide::Right, HudTextKind::RightSlotBadge, "ImediaRightSkill"),
                ] {
                    if let Some(sec) = player_bar.get(name) {
                        spawn_skill_slot(frame, sec.rect(), origin, i, side, badge);
                    }
                }
                if let Some(sec) = player_bar.get("Market") {
                    spawn_ini_btn(frame, files, images, sec, origin, Some(HudBtnAction::OpenShop));
                }
                let tools_origin = tools.get("Main").map(|m| m.rect()).map_or(origin, |r| origin + Vec2::new(r.x, r.y));
                for (name, action) in TOOL_BUTTONS {
                    if let Some(sec) = tools.get(name) {
                        spawn_ini_btn(frame, files, images, sec, tools_origin, action);
                    }
                }
            });
        });

    // 5. Status Window (F3)
    spawn_status_panel(commands, files, images, role_name, open_panels);

    // 6. Skills Window (F5)
    spawn_skills_panel(commands, files, images, open_panels);

    // 7. Floating Skill Picker Popup (above Left/Right hotbar slots)
    spawn_skill_picker_panel(commands);
}

fn spawn_skill_picker_panel(commands: &mut Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                bottom: Val::Px(BOTTOM_HUD_H + 4.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::End,
                ..default()
            },
            GlobalZIndex(UiLayer::POPUP),
        ))
        .with_children(|wrap| {
            wrap.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    padding: UiRect::all(Val::Px(9.0)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(BG_PANEL),
                BorderColor::all(BORDER_GOLD),
                UiSurface::new(UiSurfaceKind::SkillPicker, UiLayer::POPUP),
                SkillPickerPanel,
            ))
            .with_children(|panel| {
                panel.spawn((
                    BitmapText::label("Chọn chiêu · Di chuột + F2–F8 để gán phím", 12.0, TEXT_GOLD),
                    SkillPickerTitle,
                ));
                panel
                    .spawn(Node {
                        flex_direction: FlexDirection::Row,
                        flex_wrap: FlexWrap::Wrap,
                        max_width: Val::Px(460.0),
                        column_gap: Val::Px(6.0),
                        row_gap: Val::Px(6.0),
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        for i in 0..SKILL_ROWS {
                            row.spawn((
                                Node {
                                    width: Val::Px(46.0),
                                    height: Val::Px(46.0),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border: UiRect::all(Val::Px(1.5)),
                                    border_radius: BorderRadius::all(Val::Px(7.0)),
                                    overflow: Overflow::clip(),
                                    display: Display::None,
                                    ..default()
                                },
                                BackgroundColor(BG_CARD),
                                BorderColor::all(BORDER_DIM),
                                HudBtn::new(PanelKind::SkillPicker, HudBtnAction::PickSkillTile(i)),
                                SkillPickerTile(i),
                            ))
                            .with_children(|tile| {
                                tile.spawn((
                                    ImageNode::default(),
                                    Node {
                                        width: Val::Px(38.0),
                                        height: Val::Px(38.0),
                                        ..default()
                                    },
                                    SkillPickerIcon(i),
                                ));
                                tile.spawn((
                                    BitmapText::label("", 10.5, TEXT_JADE),
                                    Node {
                                        position_type: PositionType::Absolute,
                                        right: Val::Px(2.0),
                                        bottom: Val::Px(1.0),
                                        ..default()
                                    },
                                    SkillPickerHotkey(i),
                                ));
                            });
                        }
                    });
            });
        });
}

fn spawn_status_panel(
    commands: &mut Commands,
    files: &Files,
    images: &mut Assets<Image>,
    role_name: &str,
    open: bool,
) {
    crate::status_ui::spawn_status_window(commands, files, images, role_name, open);
}

fn spawn_skills_panel(
    commands: &mut Commands,
    files: &Files,
    images: &mut Assets<Image>,
    open: bool,
) {
    let top_scroll = crate::ui::load_spr_crop(files, images, r"\Spr\Ui3\状态与装备\装备和属性-男.spr", 0, 0, 0, 428, 22);
    // Crop out the bottom baked-in "trang 1 trang 2" strip (y >= 242) so it never bleeds behind Row 5
    let skill_bg = crate::ui::load_spr_crop(files, images, r"\Spr\Ui3\vltk_vi\skills_fight_opaque.spr", 0, 0, 0, 191, 240);
    let mut panel_ent = commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(12.0),
            top: Val::Px(54.0),
            width: Val::Px(244.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(6.0),
            padding: UiRect::all(Val::Px(8.0)),
            border: UiRect::all(Val::Px(2.0)),
            display: if open { Display::Flex } else { Display::None },
            ..default()
        },
        BackgroundColor(Color::srgba(0.08, 0.08, 0.07, 0.97)),
        BorderColor::all(Color::srgb(0.46, 0.38, 0.24)),
        GlobalZIndex(20),
        UiBlocker,
        UiSurface::new(UiSurfaceKind::SkillsPanel, UiLayer::DOCK_RIGHT),
        SkillsPanel,
    ));
    if let Some(h) = skill_bg {
        panel_ent.insert(ImageNode::new(h).with_color(Color::srgba(0.28, 0.28, 0.26, 0.24)));
    }
    panel_ent.with_children(|panel| {
            if let Some(h) = top_scroll {
                panel.spawn((
                    ImageNode::new(h),
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(16.0),
                        ..default()
                    },
                ));
            }
            // Authentic VLTK 1 Skills Header (UiSkillsSheet.ini)
            panel
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(7.0), Val::Px(4.0)),
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(BG_HEADER),
                    BorderColor::all(BORDER_DIM),
                ))
                .with_children(|hdr| {
                    hdr.spawn((
                        BitmapText::label("Võ công [F5]", 13.5, TEXT_GOLD),
                    ));
                    hdr.spawn((
                        BitmapText::label("Điểm: 0", 11.5, Color::srgb_u8(218, 255, 165)),
                        SkillPanelText(SkillPanelField::Points),
                    ));
                    spawn_close_btn(hdr, PanelKind::Skills, HudBtnAction::CloseSkills);
                });

            // Authentic VLTK 1 5x5 Skill Icon Grid (UiSkillsFightSub.ini: 36x36 icons + green level under)
            panel
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        min_height: Val::Px(232.0),
                        flex_direction: FlexDirection::Row,
                        flex_wrap: FlexWrap::Wrap,
                        align_content: AlignContent::FlexStart,
                        column_gap: Val::Px(6.0),
                        row_gap: Val::Px(6.0),
                        padding: UiRect::all(Val::Px(4.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.05, 0.05, 0.04, 0.65)),
                    BorderColor::all(BORDER_DIM),
                ))
                .with_children(|grid| {
                    for i in 0..SKILL_ROWS {
                        grid.spawn((
                            Node {
                                width: Val::Px(38.0),
                                flex_direction: FlexDirection::Column,
                                align_items: AlignItems::Center,
                                row_gap: Val::Px(1.0),
                                display: Display::None,
                                ..default()
                            },
                            SkillRow(i),
                        ))
                        .with_children(|cell| {
                            // 38x38 clickable skill icon tile
                            cell.spawn((
                                Node {
                                    width: Val::Px(38.0),
                                    height: Val::Px(38.0),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border: UiRect::all(Val::Px(1.5)),
                                    border_radius: BorderRadius::all(Val::Px(3.0)),
                                    overflow: Overflow::clip(),
                                    ..default()
                                },
                                BackgroundColor(BG_TRACK),
                                BorderColor::all(BORDER_DIM),
                                HudBtn::new(PanelKind::Skills, HudBtnAction::SkillRowAction(i)),
                            ))
                            .with_children(|ic| {
                                ic.spawn((
                                    ImageNode::default(),
                                    Node {
                                        width: Val::Px(34.0),
                                        height: Val::Px(34.0),
                                        ..default()
                                    },
                                    SkillRowIcon(i),
                                ));
                                // Top-left L / R / L+R active slot indicator
                                ic.spawn((
                                    BitmapText::label("", 9.0, TEXT_GOLD),
                                    Node {
                                        position_type: PositionType::Absolute,
                                        left: Val::Px(2.0),
                                        top: Val::Px(0.0),
                                        ..default()
                                    },
                                    SkillRowText(i, SkillRowField::Sub),
                                ));
                                // Bottom-right hotkey (F2-F8) or '+' upgrade indicator
                                ic.spawn((
                                    BitmapText::label("", 9.5, TEXT_JADE),
                                    Node {
                                        position_type: PositionType::Absolute,
                                        right: Val::Px(2.0),
                                        bottom: Val::Px(0.0),
                                        ..default()
                                    },
                                    SkillRowText(i, SkillRowField::BtnLabel),
                                ));
                            });
                            // Green skill level number directly beneath icon (UiSkillsFightSub.ini: Color=218,255,165)
                            cell.spawn((
                                BitmapText::label("", 11.0, Color::srgb_u8(218, 255, 165)),
                                SkillRowText(i, SkillRowField::Title),
                            ));
                        });
                    }
                });

            // Compact footer tip
            panel
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(5.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(BG_CARD),
                    BorderColor::all(BORDER_DIM),
                ))
                .with_children(|ft| {
                    ft.spawn((
                        BitmapText::label("Trái/Phải: Đặt L/R · Di chuột: Xem & F2–F8", 10.5, TEXT_JADE).wrapped(220.0),
                        SkillPanelText(SkillPanelField::FooterTip),
                    ));
                });
        });
}

/// Sync button enabled/active/highlight flags from latest stats & player state.
/// Click of an enabled bag button: "Trang bị" opens the status window, "Đóng" closes the bag,
/// "Gửi tiền" moves the focus to the money input of the open chest (`P0Btn::BoxCashInput`).
pub fn apply_bag_btn(b: crate::bag_layout::BagBtn, ui_state: &mut InGameUiState, p0: &mut crate::p0_ui::P0State) {
    use crate::bag_layout::BagBtn;
    match b {
        BagBtn::OpenStatus => ui_state.status_open = true,
        BagBtn::Close => ui_state.inventory_open = false,
        BagBtn::GetMoney if p0.box_open => {
            p0.cash_focused = true;
            p0.ui_dirty = true;
        }
        BagBtn::GetMoney | BagBtn::MakeAdv | BagBtn::MarkPrice | BagBtn::MakeStall => {}
    }
}

pub fn sync_button_states(
    f: Res<Form>,
    stats: Res<PlayerStats>,
    catalog: Option<Res<SkillCatalog>>,
    ui_state: Res<InGameUiState>,
    p0: Res<crate::p0_ui::P0State>,
    player: Query<&Player>,
    mut btns: Query<&mut HudBtn>,
) {
    if !f.in_game {
        return;
    }
    let (is_running, is_sitting) = player.single().map(|p| (p.running, p.sitting)).unwrap_or((true, false));
    let visible = stats.visible_skills();
    let usable = match catalog.as_deref() {
        Some(cat) => stats.usable_skills_for_side(ui_state.skill_picker, cat),
        None => stats.usable_skills(),
    };

    for mut b in &mut btns {
        match b.action {
            HudBtnAction::OpenSkillPicker(side) => {
                b.disabled = false;
                b.active = ui_state.skill_picker == Some(side);
                b.highlight = b.active || (side == SkillSlotSide::Right && stats.right_skill.is_some());
            }
            HudBtnAction::PickSkillTile(idx) => {
                if let Some(entry) = usable.get(idx) {
                    b.disabled = false;
                    let is_current = match ui_state.skill_picker {
                        Some(SkillSlotSide::Left) => stats.left_skill == entry.id,
                        Some(SkillSlotSide::Right) => stats.right_skill == Some(entry.id),
                        None => false,
                    };
                    b.active = is_current;
                    b.highlight = is_current;
                } else {
                    b.disabled = true;
                    b.active = false;
                    b.highlight = false;
                }
            }
            HudBtnAction::ToggleRun => {
                b.disabled = !is_running && (stats.sp <= 0 || stats.sp_smooth < 1.0);
                b.active = is_running;
                b.highlight = is_running;
            }
            HudBtnAction::ToggleSit => {
                b.disabled = false;
                b.active = is_sitting;
                b.highlight = is_sitting;
            }
            HudBtnAction::ToggleStatus => {
                b.disabled = false;
                b.active = ui_state.status_open;
                b.highlight = stats.attr_pts > 0 || ui_state.status_open;
            }
            HudBtnAction::ToggleInventory => {
                b.disabled = false;
                b.active = ui_state.inventory_open;
                b.highlight = ui_state.inventory_open;
            }
            HudBtnAction::ToggleSkills => {
                b.disabled = false;
                b.active = ui_state.skills_open;
                b.highlight = stats.skill_pts > 0 || ui_state.skills_open;
            }
            HudBtnAction::Bag(bag_btn) => {
                b.disabled = !bag_btn.enabled(p0.box_open);
                b.active = false;
                b.highlight = false;
            }
            HudBtnAction::AddStat(_) => {
                b.disabled = stats.attr_pts <= 0;
                b.active = false;
                b.highlight = stats.attr_pts > 0;
            }
            HudBtnAction::SkillRowAction(idx) => {
                if let Some(entry) = visible.get(idx) {
                    let is_basic = matches!(entry.id, 1 | 2 | 53);
                    let in_slot = stats.left_skill == entry.id || stats.right_skill == Some(entry.id);
                    if is_basic {
                        b.disabled = false;
                        b.active = in_slot;
                        b.highlight = in_slot;
                    } else if entry.id == 210 {
                        b.disabled = false;
                        b.active = in_slot;
                        b.highlight = in_slot || entry.level >= 1;
                    } else {
                        let can_up = stats.skill_pts > 0
                            && entry.level < entry.max_level
                            && stats.level >= entry.req_level + entry.level;
                        b.disabled = !can_up && entry.level <= 0;
                        b.active = entry.level >= 1 && in_slot;
                        b.highlight = can_up || b.active;
                    }
                } else {
                    b.disabled = true;
                    b.active = false;
                    b.highlight = false;
                }
            }
            _ => {
                b.disabled = false;
                b.active = false;
                b.highlight = false;
            }
        }
    }
}

/// Processes hotkeys (`C`, `I`, `S`, `F2`..`F8`, `F9`; Esc is in `ui_manager::handle_escape_key`), blocks clicks over UI panels, and dispatches button actions.
pub fn update_ui_input(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    ui_pointer: Res<crate::ui_manager::UiPointerState>,
    f: Res<Form>,
    catalog: Res<SkillCatalog>,
    minimap: Res<crate::minimap::MinimapState>,
    mut p0: ResMut<crate::p0_ui::P0State>,
    mut inv: ResMut<crate::inv_ui::InventoryState>,
    mut chat: ResMut<crate::chat_ui::ChatState>,
    mut stats: ResMut<PlayerStats>,
    dialog: Res<DialogState>,
    mut ui_state: ResMut<InGameUiState>,
    mut actions: ResMut<HudActions>,
    audio: Res<Audio>,
    blockers: Query<(&ComputedNode, &UiGlobalTransform), (With<UiBlocker>, Without<HudBtn>)>,
    mut btns: Query<
        (
            &mut HudBtn,
            &ComputedNode,
            &UiGlobalTransform,
            &mut BackgroundColor,
            &mut BorderColor,
            Option<(&SprBtnFrames, &mut ImageNode)>,
            Has<crate::status_ui::IniBtnArt>,
        ),
        Without<UiBlocker>,
    >,
) {
    if !f.in_game {
        ui_state.pointer_over_ui = false;
        return;
    }

    if dialog.open || dialog.dead {
        ui_state.pointer_over_ui = true;
        for (mut b, _, _, _, _, _, _) in &mut btns {
            b.was_hot = false;
        }
        return;
    }

    if !chat.typing && !minimap.blocks_keyboard() && !p0.blocks_keyboard() {
        if keys.just_pressed(KeyCode::KeyC) {
            ui_state.status_open = !ui_state.status_open;
            audio.play_ui(UiSound::WndOpenClose);
        }
        if keys.just_pressed(KeyCode::KeyI) {
            ui_state.inventory_open = !ui_state.inventory_open;
            if ui_state.inventory_open {
                ui_state.skills_open = false;
            }
            audio.play_ui(UiSound::WndOpenClose);
        }
        if keys.just_pressed(KeyCode::KeyS) {
            ui_state.skills_open = !ui_state.skills_open;
            if ui_state.skills_open {
                ui_state.inventory_open = false;
            }
            audio.play_ui(UiSound::WndOpenClose);
        }
        if keys.just_pressed(KeyCode::F9) {
            actions.add_exp = Some(((stats.next_exp + 1) / 2).max(50));
        }
    }

    let phys_cursor = ui_pointer.cursor_phys;
    ui_state.pointer_over_ui = phys_cursor.is_some_and(|pt| {
        blockers
            .iter()
            .any(|(cn, tf)| cn.size.x > 0.0 && cn.contains_point(*tf, pt))
    });

    let pressed = mouse.pressed(MouseButton::Left);
    let released = mouse.just_released(MouseButton::Left);
    let right_released = mouse.just_released(MouseButton::Right);
    let visible = stats.visible_skills();
    let usable = stats.usable_skills_for_side(ui_state.skill_picker, &catalog);
    let mut hovered_skill_id: Option<u16> = None;

    for (mut btn, cn, tf, mut bg, mut border, spr_opt, ini_art) in &mut btns {
        let panel_visible = match btn.panel {
            PanelKind::Always => ui_pointer.allows(UiSurfaceKind::BottomHud),
            PanelKind::Status => ui_state.status_open,
            PanelKind::Inventory => ui_state.inventory_open,
            PanelKind::Skills => ui_state.skills_open,
            PanelKind::SkillPicker => ui_state.skill_picker.is_some(),
        };
        let hot = panel_visible
            && !btn.disabled
            && cn.size.x > 0.0
            && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt));

        if hot {
            match btn.action {
                HudBtnAction::PickSkillTile(idx) => {
                    hovered_skill_id = usable.get(idx).map(|s| s.id);
                }
                HudBtnAction::SkillRowAction(idx) => {
                    hovered_skill_id = visible.get(idx).filter(|s| s.level >= 1).map(|s| s.id);
                }
                _ => {}
            }
        }

        if hot && !btn.was_hot {
            audio.play_ui(UiSound::OverOutgameBtn);
        }
        btn.was_hot = hot;

        if hot && right_released {
            if let HudBtnAction::SkillRowAction(idx) = btn.action {
                if let Some(entry) = visible.get(idx) {
                    let is_passive = entry.skill_style == 3
                        || catalog.0.get(&entry.id).is_some_and(|m| m.skill_style == 3);
                    if entry.level >= 1 && !is_passive {
                        stats.right_skill = Some(entry.id);
                        let is_aura = catalog.0.get(&entry.id).is_some_and(|m| m.is_aura);
                        if is_aura {
                            actions.pending_aura_skill = Some(entry.id);
                        }
                        audio.play_ui(UiSound::WndOpenClose);
                    }
                }
            }
        }

        // The right button uses the item. With a held item it only lets go of that one.
        if hot && mouse.just_pressed(MouseButton::Right) && inv.held.is_none() {
            if let HudBtnAction::UsePotion(slot) = btn.action {
                actions.use_potion = Some(slot);
            }
        }

        if hot && released {
            if !matches!(btn.action, HudBtnAction::UsePotion(_)) {
                audio.play_ui(UiSound::WndOpenClose);
            }
            match btn.action {
                HudBtnAction::OpenSkillPicker(side) => {
                    ui_state.skill_picker = if ui_state.skill_picker == Some(side) {
                        None
                    } else {
                        Some(side)
                    };
                }
                HudBtnAction::PickSkillTile(idx) => {
                    if let Some(entry) = usable.get(idx) {
                        let is_aura = catalog.0.get(&entry.id).is_some_and(|m| m.is_aura);
                        match ui_state.skill_picker {
                            Some(SkillSlotSide::Left) if !is_aura => {
                                stats.left_skill = entry.id;
                            }
                            Some(SkillSlotSide::Right) => {
                                stats.right_skill = Some(entry.id);
                            }
                            _ => {}
                        }
                        ui_state.skill_picker = None;
                    }
                }
                HudBtnAction::ToggleRun => actions.toggle_run = true,
                HudBtnAction::ToggleSit => actions.toggle_sit = true,
                HudBtnAction::ToggleStatus => ui_state.status_open = !ui_state.status_open,
                HudBtnAction::ToggleInventory => {
                    ui_state.inventory_open = !ui_state.inventory_open;
                    if ui_state.inventory_open {
                        ui_state.skills_open = false;
                    }
                }
                HudBtnAction::ToggleSkills => {
                    ui_state.skills_open = !ui_state.skills_open;
                    if ui_state.skills_open {
                        ui_state.inventory_open = false;
                    }
                }
                HudBtnAction::ToggleQuests => actions.toggle_quests = true,
                HudBtnAction::CloseStatus => ui_state.status_open = false,
                HudBtnAction::Bag(bag_btn) => apply_bag_btn(bag_btn, &mut ui_state, &mut p0),
                HudBtnAction::OpenInventory => {
                    ui_state.inventory_open = true;
                    ui_state.skills_open = false;
                }
                HudBtnAction::CloseSkills => ui_state.skills_open = false,
                HudBtnAction::ToggleTeam => actions.toggle_team = true,
                HudBtnAction::OpenSystemMenu => actions.open_system_menu = true,
                HudBtnAction::ToggleHorse => actions.toggle_horse = true,
                HudBtnAction::OpenShop => actions.open_shop = true,
                HudBtnAction::UsePotion(slot) => {
                    // `KWndObjectBox`: the left button only puts down the held item.
                    if let Some(held) = inv.held.filter(|h| h.origin == crate::inv_ui::HeldOrigin::Bag) {
                        if let Some((genre, detail, level)) = inv
                            .bag
                            .iter()
                            .find(|i| i.uid == held.uid && (i.genre == 1 || i.genre == 5))
                            .map(|i| (i.genre, i.detail as u8, i.level))
                        {
                            inv.pending_bind_potion = Some((slot, genre, detail, level));
                            inv.held = None;
                            inv.click_consumed = true;
                            audio.play_ui(UiSound::PickPutItem);
                        }
                    }
                }
                HudBtnAction::AddStat(stat) => actions.add_stat = Some(stat),
                HudBtnAction::SkillRowAction(idx) => {
                    if let Some(entry) = visible.get(idx) {
                        let is_basic = matches!(entry.id, 1 | 2 | 53);
                        if is_basic {
                            stats.left_skill = entry.id;
                        } else if entry.id == 210 {
                            stats.right_skill = Some(210);
                        } else if stats.skill_pts > 0
                            && entry.level < entry.max_level
                            && stats.level >= entry.req_level + entry.level
                        {
                            actions.add_skill = Some(entry.id);
                        } else if entry.level >= 1 {
                            if catalog.0.get(&entry.id).is_some_and(|m| m.is_aura) {
                                stats.right_skill = Some(entry.id);
                            } else {
                                stats.left_skill = entry.id;
                            }
                        }
                    }
                }
            }
        }

        // `status_ui::sync_status_window` draws the frames of the ini buttons.
        if ini_art {
            bg.0 = Color::NONE;
            *border = BorderColor::all(Color::NONE);
            continue;
        }
        if let Some((frames, mut img)) = spr_opt {
            let want = if btn.active || (hot && pressed) {
                &frames.down
            } else if hot {
                &frames.over
            } else {
                &frames.up
            };
            if img.image != *want {
                img.image = want.clone();
            }
            bg.0 = Color::NONE;
            *border = BorderColor::all(Color::NONE);
            continue;
        }

        let (fill, edge) = match btn.action {
            // The bar art already paints these boxes.
            HudBtnAction::UsePotion(_) | HudBtnAction::OpenSkillPicker(_) => (Color::NONE, Color::NONE),
            HudBtnAction::CloseStatus | HudBtnAction::CloseSkills => (
                if hot { BG_CLOSE_HI } else { BG_CLOSE },
                if hot { BORDER_GOLD_HI } else { BORDER_GOLD },
            ),
            HudBtnAction::ToggleRun | HudBtnAction::ToggleSit => {
                if btn.active {
                    (if hot { BG_RUN_ON_HI } else { BG_RUN_ON }, BORDER_RUN)
                } else {
                    (
                        if hot { BG_WALK_OFF_HI } else { BG_WALK_OFF },
                        if hot { BORDER_GOLD_HI } else { BORDER_DIM },
                    )
                }
            }
            _ if btn.disabled => (BG_BTN_DIS, BORDER_DIM),
            _ if btn.highlight && !btn.active && matches!(btn.action, HudBtnAction::AddStat(_) | HudBtnAction::SkillRowAction(_)) => (
                if hot { BG_BTN_GOLD_HI } else { BG_BTN_GOLD },
                if hot { BORDER_GOLD_HI } else { BORDER_GOLD },
            ),
            _ => (
                if hot && pressed {
                    BG_BTN_PRESS
                } else if hot {
                    BG_BTN_HOVER
                } else {
                    BG_BTN
                },
                if btn.active || hot || btn.highlight {
                    BORDER_GOLD_HI
                } else {
                    BORDER_DIM
                },
            ),
        };
        bg.0 = fill;
        *border = BorderColor::all(edge);
    }

    // F2..F8: hover a learned skill in Skill Picker or Võ công panel to bind; press in-game to quick-cast
    if !chat.typing && !minimap.blocks_keyboard() {
        for (idx, &kc) in QUICK_KEY_CODES.iter().enumerate() {
            if !keys.just_pressed(kc) {
                continue;
            }
            if let Some(sid) = hovered_skill_id {
                let is_passive = catalog.0.get(&sid).is_some_and(|m| m.skill_style == 3);
                if is_passive {
                    chat.push_sys("Kỹ năng bị động chỉ hỗ trợ cộng điểm, không thể gán phím hoặc đặt vào ô skill!".to_string());
                } else {
                    stats.bind_quick_key(idx, sid);
                    let sname = if sid == 2 {
                        "Đánh xa (Ám khí)"
                    } else if sid == 53 {
                        "Đánh thường"
                    } else {
                        catalog.0.get(&sid).map(|m| m.name.as_str()).unwrap_or("Võ công")
                    };
                    chat.push_sys(format!("Đã gán phím [{}] cho 「{sname}」!", QUICK_KEY_LABELS[idx]));
                    audio.play_ui(UiSound::WndOpenClose);
                }
            } else if let Some(sid) = stats.quick_keys[idx] {
                if stats.skills.iter().any(|s| s.id == sid && s.level >= 1 && s.skill_style != 3) {
                    stats.right_skill = Some(sid);
                    actions.cast_skill = Some(sid);
                    ui_state.skill_picker = None;
                }
            }
        }
    }
}

pub fn sync_top_and_bars(
    f: Res<Form>,
    stats: Res<PlayerStats>,
    ui_state: Res<InGameUiState>,
    catalog: Res<SkillCatalog>,
    potions: Res<PotionCatalog>,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut icon_cache: Local<HashMap<String, Handle<Image>>>,
    mut bars: Query<
        (&BarFill, &mut Node),
        (Without<TargetPanel>, Without<StatusPanel>, Without<SkillsPanel>, Without<HudTextTag>),
    >,
    mut labels: Query<(&HudTextTag, &mut BitmapText)>,
    mut panels: Query<
        (&mut Node, Option<&TargetPanel>, Option<&StatusPanel>, Option<&SkillsPanel>),
        (Without<BarFill>, Or<(With<TargetPanel>, With<StatusPanel>, With<SkillsPanel>)>),
    >,
    mut slot_icons: Query<(&HotbarSlotIcon, &mut ImageNode, &mut Visibility), Without<QuickPotionIcon>>,
    mut quick_pot_icons: Query<(&QuickPotionIcon, &mut ImageNode, &mut Visibility), Without<HotbarSlotIcon>>,
) {
    if !f.in_game {
        return;
    }

    for (mut node, tp, sp, sk) in &mut panels {
        node.display = if tp.is_some() {
            if ui_state.target.is_some() { Display::Flex } else { Display::None }
        } else if sp.is_some() {
            if ui_state.status_open { Display::Flex } else { Display::None }
        } else if sk.is_some() {
            if ui_state.skills_open { Display::Flex } else { Display::None }
        } else {
            node.display
        };
    }

    for (bar, mut node) in &mut bars {
        let (cur, full) = match bar.kind {
            BarKind::Life => (stats.hp as f32, stats.hp_max as f32),
            BarKind::Mana => (stats.mp as f32, stats.mp_max as f32),
            BarKind::Stamina => (stats.sp_smooth, stats.sp_max as f32),
            BarKind::Exp => (stats.exp as f32, stats.next_exp as f32),
            BarKind::TargetLife => ui_state.target.as_ref().map_or((0.0, 0.0), |t| (t.hp as f32, t.hp_max as f32)),
        };
        let width = match bar.image_px {
            Some(px) => Val::Px(bar_part(cur, full, px)),
            None => Val::Percent(bar_part(cur, full, 100.0)),
        };
        if node.width != width {
            node.width = width;
        }
    }

    for (tag, mut t) in &mut labels {
        let hotkey = |skill: Option<u16>| skill.and_then(|id| stats.hotkey_label(id)).unwrap_or("").to_string();
        let want = match tag.0 {
            HudTextKind::Level => stats.level.to_string(),
            HudTextKind::HpText => format!("{}/{}", stats.hp, stats.hp_max),
            HudTextKind::MpText => format!("{}/{}", stats.mp, stats.mp_max),
            HudTextKind::SpText => format!("{}/{}", stats.sp_smooth.round() as i32, stats.sp_max),
            HudTextKind::ExpText => format!("{}%", bar_part(stats.exp as f32, stats.next_exp as f32, 100.0)),
            HudTextKind::LeftSlotBadge => hotkey(Some(stats.left_skill)),
            HudTextKind::RightSlotBadge => hotkey(stats.right_skill),
            HudTextKind::PotionCount(slot) => {
                let idx = (slot.saturating_sub(1) as usize).min(QUICK_SLOTS - 1);
                quick_count_text(stats.quick_potions[idx].is_some(), stats.potions[idx])
            }
            HudTextKind::TargetTitle => match &ui_state.target {
                Some(tg) => format!("{}  Lv.{}", tg.name, tg.level),
                None => continue,
            },
            HudTextKind::TargetHp => match &ui_state.target {
                Some(tg) => format!("{}/{}", tg.hp.max(0), tg.hp_max),
                None => continue,
            },
        };
        // Writing the same text again would redraw the label every frame.
        if t.text != want {
            t.text = want;
        }
    }

    for (icon, mut img, mut vis) in &mut quick_pot_icons {
        let idx = (icon.0.saturating_sub(1) as usize).min(QUICK_SLOTS - 1);
        let icon_path: Option<String> = match stats.quick_potions[idx] {
            Some((1, d, l)) => potions.0.get(&(d, l)).map(|def| def.icon.clone()),
            Some((5, _, _)) => Some(r"\spr\item\special\Obj_TownPortal.spr".to_string()),
            _ => None,
        };
        if let Some(path) = icon_path {
            if let Some(h) = load_icon(&files, &mut images, &mut icon_cache, &path) {
                if img.image != h {
                    img.image = h;
                }
                img.color = if stats.potions[idx] == 0 {
                    Color::srgba(0.45, 0.45, 0.45, 0.85)
                } else {
                    Color::WHITE
                };
                *vis = Visibility::Inherited;
                continue;
            }
        }
        *vis = Visibility::Hidden;
    }

    for (icon, mut img, mut vis) in &mut slot_icons {
        let sid_opt = match icon.0 {
            0 => Some(stats.left_skill),
            1 => stats.right_skill,
            _ => None,
        };
        if let Some(sid) = sid_opt {
            if let Some(meta) = catalog.0.get(&sid) {
                if let Some(h) = load_icon(&files, &mut images, &mut icon_cache, &meta.icon) {
                    if img.image != h {
                        img.image = h;
                    }
                    img.color = Color::WHITE;
                    *vis = Visibility::Inherited;
                    continue;
                }
            }
        }
        *vis = Visibility::Hidden;
    }
}

/// Ticks client-side display countdowns for active `AddSkillState` buffs and updates the top-left buff HUD.
#[allow(clippy::too_many_arguments)]
pub fn sync_buff_hud(
    f: Res<Form>,
    time: Res<Time>,
    mut stats: ResMut<PlayerStats>,
    catalog: Res<SkillCatalog>,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut icon_cache: Local<HashMap<String, Handle<Image>>>,
    mut roots: Query<(&BuffSlotRoot, &mut Node)>,
    mut icons: Query<(&BuffSlotIcon, &mut ImageNode, &mut Visibility)>,
    mut timers: Query<(&BuffSlotTimer, &mut BitmapText)>,
) {
    if !f.in_game {
        for (_, mut node) in &mut roots {
            node.display = Display::None;
        }
        return;
    }
    let dt = time.delta_secs();
    if dt > 0.0 && !stats.skill_states.is_empty() {
        for s in &mut stats.skill_states {
            s.remaining_secs = (s.remaining_secs - dt).max(0.0);
        }
        stats.skill_states.retain(|s| s.remaining_secs > 0.0);
    }

    for (root, mut node) in &mut roots {
        let want = if root.0 < stats.skill_states.len() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != want {
            node.display = want;
        }
    }

    for (icon, mut img, mut vis) in &mut icons {
        if let Some(st) = stats.skill_states.get(icon.0) {
            let path = skill_state_icon(st.skill_id)
                .map(|s| s.to_string())
                .or_else(|| catalog.0.get(&st.skill_id).map(|m| m.icon.clone()).filter(|s| !s.is_empty()));
            if let Some(p) = path {
                if let Some(h) = load_icon(&files, &mut images, &mut icon_cache, &p) {
                    if img.image != h {
                        img.image = h;
                    }
                    *vis = Visibility::Inherited;
                    continue;
                }
            }
        }
        *vis = Visibility::Hidden;
    }

    for (timer, mut txt) in &mut timers {
        if let Some(st) = stats.skill_states.get(timer.0) {
            let formatted = format_buff_timer(st.remaining_secs);
            if txt.text != formatted {
                txt.text = formatted;
            }
        } else if !txt.text.is_empty() {
            txt.text.clear();
        }
    }
}

pub fn sync_skill_picker(
    f: Res<Form>,
    stats: Res<PlayerStats>,
    ui_state: Res<InGameUiState>,
    catalog: Res<SkillCatalog>,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut icon_cache: Local<HashMap<String, Handle<Image>>>,
    mut panel_q: Query<&mut Node, With<SkillPickerPanel>>,
    mut title_q: Query<&mut BitmapText, (With<SkillPickerTitle>, Without<SkillPickerHotkey>)>,
    mut tiles_q: Query<(&SkillPickerTile, &mut Node), Without<SkillPickerPanel>>,
    mut icons_q: Query<(&SkillPickerIcon, &mut ImageNode)>,
    mut hotkeys_q: Query<(&SkillPickerHotkey, &mut BitmapText), Without<SkillPickerTitle>>,
) {
    if !f.in_game {
        return;
    }
    let want_disp = if ui_state.skill_picker.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut panel_q {
        if node.display != want_disp {
            node.display = want_disp;
        }
    }
    let Some(side) = ui_state.skill_picker else {
        return;
    };
    let side_txt = match side {
        SkillSlotSide::Left => "Ô Trái (L)",
        SkillSlotSide::Right => "Ô Phải (R)",
    };
    for mut t in &mut title_q {
        t.text = format!("Đặt chiêu {side_txt} · Di chuột + F2–F8 để gán phím");
    }
    let usable = stats.usable_skills_for_side(Some(side), &catalog);
    for (tile, mut node) in &mut tiles_q {
        node.display = if tile.0 < usable.len() {
            Display::Flex
        } else {
            Display::None
        };
    }
    for (icon, mut img) in &mut icons_q {
        let Some(entry) = usable.get(icon.0) else { continue };
        let Some(meta) = catalog.0.get(&entry.id) else { continue };
        if let Some(h) = load_icon(&files, &mut images, &mut icon_cache, &meta.icon) {
            if img.image != h {
                img.image = h;
            }
        }
    }
    for (hk, mut t) in &mut hotkeys_q {
        t.text = usable
            .get(hk.0)
            .and_then(|e| stats.hotkey_label(e.id))
            .unwrap_or("")
            .to_string();
    }
}

pub fn sync_status_panel(
    f: Res<Form>,
    stats: Res<PlayerStats>,
    ui_state: Res<InGameUiState>,
    mut texts: Query<(&StatusTextTag, &mut BitmapText)>,
    mut portraits: Query<(&StatusPortrait, &mut ImageNode)>,
) {
    if !f.in_game || !ui_state.status_open {
        return;
    }
    for (p, mut img) in &mut portraits {
        let want = if stats.sex == 1 { &p.female } else { &p.male };
        if img.image != *want {
            img.image = want.clone();
        }
    }
    for (tag, mut t) in &mut texts {
        match tag.0 {
            StatusField::Name => t.text = f.role.clone(),
            StatusField::Title => t.text = stats.title_name().to_string(),
            StatusField::Lucky => t.text = stats.lucky.to_string(),
            StatusField::Repute => t.text = "100".into(),
            StatusField::Level => t.text = stats.level.to_string(),
            StatusField::Rank => t.text = if stats.level >= 100 { "1".into() } else { "99".into() },
            StatusField::Life => t.text = format!("{}/{}", stats.hp, stats.hp_max),
            StatusField::Mana => t.text = format!("{}/{}", stats.mp, stats.mp_max),
            StatusField::Stamina => t.text = format!("{}/{}", stats.sp_smooth.round() as i32, stats.sp_max),
            StatusField::Series => t.text = stats.series_name().to_string(),
            StatusField::Strength => t.text = stats.strength.to_string(),
            StatusField::Vitality => t.text = stats.vitality.to_string(),
            StatusField::Dexterity => t.text = stats.dexterity.to_string(),
            StatusField::Energy => t.text = stats.energy.to_string(),
            StatusField::Exp => t.text = format!("{} / {}", stats.exp, stats.next_exp),
            StatusField::LeftDmg => t.text = format!("{} - {}", stats.dmg, stats.dmg_max.max(stats.dmg)),
            StatusField::RightDmg => t.text = format!("{} - {}", stats.dmg, stats.dmg_max.max(stats.dmg)),
            StatusField::Accuracy => t.text = stats.ar.to_string(),
            StatusField::Defense => t.text = stats.def.to_string(),
            StatusField::RunSpeed => t.text = stats.run_speed.to_string(),
            StatusField::AtkSpeed => t.text = format!("{}%", (100 + stats.attack_speed).max(1)),
            StatusField::AttrPts => t.text = stats.attr_pts.to_string(),
            StatusField::RPhy => t.text = format!("{}%", stats.rphy),
            StatusField::RCold => t.text = format!("{}%", stats.rcold),
            StatusField::RLight => t.text = format!("{}%", stats.rlight),
            StatusField::RFire => t.text = format!("{}%", stats.rfire),
            StatusField::RPois => t.text = format!("{}%", stats.rpois),
        }
    }
}

pub fn sync_skills_panel(
    f: Res<Form>,
    stats: Res<PlayerStats>,
    ui_state: Res<InGameUiState>,
    catalog: Res<SkillCatalog>,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut icon_cache: Local<HashMap<String, Handle<Image>>>,
    mut rows: Query<(&SkillRow, &mut Node)>,
    mut row_icons: Query<(&SkillRowIcon, &mut ImageNode), Without<SkillRow>>,
    mut row_texts: Query<(&SkillRowText, &mut BitmapText), Without<SkillRow>>,
    mut panel_texts: Query<(&SkillPanelText, &mut BitmapText), (Without<SkillRow>, Without<SkillRowText>)>,
) {
    if !f.in_game || !ui_state.skills_open {
        return;
    }

    let visible = stats.visible_skills();

    for (row, mut node) in &mut rows {
        node.display = if row.0 < visible.len() {
            Display::Flex
        } else {
            Display::None
        };
    }

    for (icon, mut img) in &mut row_icons {
        let Some(entry) = visible.get(icon.0) else { continue };
        let Some(meta) = catalog.0.get(&entry.id) else { continue };
        let h = load_icon(&files, &mut images, &mut icon_cache, &meta.icon)
            .or_else(|| load_icon(&files, &mut images, &mut icon_cache, r"\spr\Ui\技能图标\icon_sk_ty_ap.spr"));
        if let Some(h) = h {
            if img.image != h {
                img.image = h;
            }
        }
        img.color = if entry.level <= 0 {
            Color::srgba(0.55, 0.55, 0.55, 0.9)
        } else {
            Color::WHITE
        };
    }

    for (rt, mut t) in &mut row_texts {
        let Some(entry) = visible.get(rt.0) else { continue };
        let is_basic = matches!(entry.id, 1 | 2 | 53);
        let is_left = stats.left_skill == entry.id;
        let is_right = stats.right_skill == Some(entry.id);
        let is_selected = is_left || is_right;
        let can_up = !is_basic
            && stats.skill_pts > 0
            && entry.level < entry.max_level
            && stats.level >= entry.req_level + entry.level;
        let hk_badge = stats
            .hotkey_label(entry.id)
            .map(|k| format!(" [{k}]"))
            .unwrap_or_default();

        match rt.1 {
            SkillRowField::Title => {
                // Authentic VLTK 1 green level number beneath the 36x36 skill icon
                t.text = format!("{}", entry.level);
                t.color = if is_selected {
                    TEXT_GOLD
                } else if entry.level > 0 {
                    Color::srgb_u8(218, 255, 165)
                } else {
                    TEXT_MUTED
                };
            }
            SkillRowField::Sub => {
                // Top-left L / R active slot badge
                t.text = match (is_left, is_right) {
                    (true, true) => "L/R".into(),
                    (true, false) => "L".into(),
                    (false, true) => "R".into(),
                    (false, false) => String::new(),
                };
                t.color = TEXT_GOLD;
            }
            SkillRowField::BtnLabel => {
                // Bottom-right '+' upgrade indicator or bound hotkey (F2..F8)
                if can_up {
                    t.text = "+".into();
                    t.color = Color::srgb_u8(255, 224, 64);
                } else if !hk_badge.is_empty() {
                    t.text = stats.hotkey_label(entry.id).unwrap_or("").to_string();
                    t.color = TEXT_JADE;
                } else {
                    t.text.clear();
                }
            }
        }
    }

    let has_faction = stats.skills.iter().any(|s| !matches!(s.id, 1 | 2 | 53 | 210));
    for (pt, mut t) in &mut panel_texts {
        match pt.0 {
            SkillPanelField::Points => t.text = format!("Điểm: {}", stats.skill_pts),
            SkillPanelField::FooterTip => {
                t.text = if !has_faction {
                    "Lv.10 tìm Sứ giả môn phái để nhập phái học võ công.".into()
                } else {
                    "Trái/Phải: Đặt ô L/R · Di chuột: Xem & F2–F8".into()
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn bag_buttons_open_the_status_window_and_close_the_bag() {
        use crate::bag_layout::BagBtn;
        let mut p0 = crate::p0_ui::P0State::default();
        let mut ui = InGameUiState { inventory_open: true, ..Default::default() };
        apply_bag_btn(BagBtn::OpenStatus, &mut ui, &mut p0);
        assert!(ui.status_open && ui.inventory_open);
        apply_bag_btn(BagBtn::Close, &mut ui, &mut p0);
        assert!(!ui.inventory_open && ui.status_open);
        for b in [BagBtn::MakeAdv, BagBtn::MarkPrice, BagBtn::MakeStall] {
            let mut ui = InGameUiState { inventory_open: true, ..Default::default() };
            apply_bag_btn(b, &mut ui, &mut p0);
            assert!(ui.inventory_open && !ui.status_open);
        }
    }

    /// Spec R4: "Gửi tiền" moves the focus to the money input of the open chest.
    #[test]
    fn get_money_focuses_the_chest_money_input_only_while_the_chest_is_open() {
        use crate::bag_layout::BagBtn;
        let mut ui = InGameUiState { inventory_open: true, ..Default::default() };
        let mut p0 = crate::p0_ui::P0State::default();
        apply_bag_btn(BagBtn::GetMoney, &mut ui, &mut p0);
        assert!(!p0.cash_focused);
        p0.box_open = true;
        apply_bag_btn(BagBtn::GetMoney, &mut ui, &mut p0);
        assert!(p0.cash_focused && p0.ui_dirty);
        assert!(p0.cash_input.is_empty(), "the click sends no money by itself");
    }

    /// Spec R4: the button system enables "Gửi tiền" only while the chest is open; the
    /// stall buttons stay disabled. Runs the real `sync_button_states` system.
    #[test]
    fn the_button_system_enables_get_money_only_while_the_chest_is_open() {
        use crate::bag_layout::BagBtn;
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let mut form = crate::Form::default();
        form.in_game = true;
        world.insert_resource(form);
        world.insert_resource(PlayerStats::default());
        world.insert_resource(InGameUiState { inventory_open: true, ..Default::default() });
        world.insert_resource(crate::p0_ui::P0State::default());
        let btns: Vec<(BagBtn, Entity)> = BagBtn::ALL
            .iter()
            .map(|&b| (b, world.spawn(HudBtn::new(PanelKind::Inventory, HudBtnAction::Bag(b))).id()))
            .collect();
        let disabled = |world: &World, want: BagBtn| {
            let e = btns.iter().find(|(b, _)| *b == want).expect("button").1;
            world.get::<HudBtn>(e).expect("HudBtn").disabled
        };

        world.run_system_once(sync_button_states).expect("run without chest");
        assert!(disabled(&world, BagBtn::GetMoney), "no chest: Gửi tiền is disabled");
        assert!(!disabled(&world, BagBtn::OpenStatus) && !disabled(&world, BagBtn::Close));

        world.resource_mut::<crate::p0_ui::P0State>().box_open = true;
        world.run_system_once(sync_button_states).expect("run with chest");
        assert!(!disabled(&world, BagBtn::GetMoney), "chest open: Gửi tiền is enabled");
        for b in [BagBtn::MakeAdv, BagBtn::MarkPrice, BagBtn::MakeStall] {
            assert!(disabled(&world, b), "the client has no stall: {b:?} stays disabled");
        }
    }

    use super::*;
    use std::path::Path;

    #[test]
    fn scene_step_matches_original_walk_and_run_speeds() {
        // WalkSpeed = 5 @ 18 FPS => 90 scene/s (90 px/s E/W, 45 px/s screen N/S)
        let east_walk = scene_step(Vec2::new(1.0, 0.0), 5, 1.0);
        assert!((east_walk.x - 90.0).abs() < 0.01 && east_walk.y.abs() < 0.01);

        let south_walk = scene_step(Vec2::new(0.0, 2.0), 5, 1.0);
        assert!((south_walk.y - 90.0).abs() < 0.01 && south_walk.x.abs() < 0.01);
        assert!((south_walk.y * 0.5 - 45.0).abs() < 0.01);

        // RunSpeed = 10 @ 18 FPS => 180 scene/s
        let east_run = scene_step(Vec2::new(1.0, 0.0), 10, 1.0);
        assert!((east_run.x - 180.0).abs() < 0.01);
        let south_run = scene_step(Vec2::new(0.0, 2.0), 10, 1.0);
        assert!((south_run.y * 0.5 - 90.0).abs() < 0.01);
    }

    #[test]
    fn player_stats_parses_server_stat_line_and_loads_skills() {
        let mut st = PlayerStats::default();
        let lvl_first = st.apply_stat_line(
            "stat series=1 level=1 exp=0 next=100 hp=41 hpmax=41 mp=38 mpmax=38 sp=100 spmax=100 str=20 dex=35 vit=20 eng=25 attr=0 spoint=0 ws=5 rs=10 dmg=5 ar=112 def=8 rphy=-15 rcold=0 rlight=25 rfire=0 rpois=0 run=0 faction=none cash=0",
        );
        assert!(!lvl_first);
        assert_eq!(st.series_name(), "Mộc");
        assert_eq!(st.title_name(), "Tân thủ hệ Mộc");
        assert_eq!(st.hp_max, 41);
        assert_eq!(st.mp_max, 38);
        assert_eq!(st.dexterity, 35);

        let lvl_up = st.apply_stat_line(
            "stat series=1 level=2 exp=20 next=500 hp=44 hpmax=44 mp=40 mpmax=40 sp=101 spmax=101 str=20 dex=35 vit=20 eng=25 attr=5 spoint=1 ws=5 rs=10 dmg=5 ar=112 def=8 rphy=-15 rcold=0 rlight=25 rfire=0 rpois=0 run=0 faction=唐门 cash=10",
        );
        assert!(lvl_up);
        assert_eq!(st.level, 2);
        assert_eq!(st.attr_pts, 5);
        assert_eq!(st.skill_pts, 1);
        assert_eq!(st.title_name(), "Đường Môn");
        assert_eq!(st.cash, 10);

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = Files::scan(&root);
        let cat = SkillCatalog::load(&files);
        for id in [53u16, 1, 2, 210, 45, 63] {
            let meta = cat.0.get(&id).expect("skill meta present");
            assert!(files.find(&meta.icon).is_some(), "missing skill icon {}", meta.icon);
        }
    }

    #[test]
    fn skill_slots_collapse_basic_attacks_and_bind_f2_f8() {
        let mut st = PlayerStats::default();
        st.skills = vec![
            SkillEntry { id: 53, level: 1, max_level: 20, req_level: 0, skill_style: 0 },
            SkillEntry { id: 1, level: 1, max_level: 1, req_level: 0, skill_style: 0 },
            SkillEntry { id: 2, level: 1, max_level: 1, req_level: 0, skill_style: 0 },
            SkillEntry { id: 45, level: 1, max_level: 20, req_level: 10, skill_style: 0 },
            SkillEntry { id: 62, level: 17, max_level: 20, req_level: 10, skill_style: 3 },
            SkillEntry { id: 210, level: 1, max_level: 1, req_level: 0, skill_style: 10 },
        ];
        st.on_skills_synced();
        let vis: Vec<u16> = st.visible_skills().iter().map(|s| s.id).collect();
        assert_eq!(vis, vec![53, 45, 62, 210]);
        let usable: Vec<u16> = st.usable_skills().iter().map(|s| s.id).collect();
        assert_eq!(usable, vec![53, 45, 210]);
        assert_eq!(st.left_skill, 53);
        assert_eq!(st.right_skill, Some(210));

        st.bind_quick_key(0, 45);
        assert_eq!(st.hotkey_label(45), Some("F2"));
        // Rebinding same skill to F8 moves it cleanly without duplicates
        st.bind_quick_key(6, 45);
        assert_eq!(st.hotkey_label(45), Some("F8"));
        assert_eq!(st.quick_keys[0], None);
        assert_eq!(st.quick_keys[6], Some(45));

        // Equipping a ranged weapon (phi tiêu) switches basic attack 53 -> 2 while keeping passive skill 62 visible in Võ công
        st.set_ranged_weapon(true);
        let vis_ranged: Vec<u16> = st.visible_skills().iter().map(|s| s.id).collect();
        assert_eq!(vis_ranged, vec![2, 45, 62, 210]);
        assert_eq!(st.left_skill, 2);

        // Unequipping / switching to melee reverts 2 -> 53
        st.set_ranged_weapon(false);
        let vis_melee: Vec<u16> = st.visible_skills().iter().map(|s| s.id).collect();
        assert_eq!(vis_melee, vec![53, 45, 62, 210]);
        assert_eq!(st.left_skill, 53);
    }

    #[test]
    fn loads_potion_catalog_and_parses_quick_potion_stat_line() {
        let mut st = PlayerStats::default();
        st.apply_stat_line(
            "stat series=1 level=5 hp=100 hpmax=200 mp=50 mpmax=100 pot1=4 pot2=9 pot3=1 qpot1=0:4 qpot2=1:4 qpot3=2:5 hpot=80 mpot=60",
        );
        assert_eq!(st.potions[..3], [4, 9, 1]);
        assert_eq!(st.quick_potions[..4], [Some((1, 0, 4)), Some((1, 1, 4)), Some((1, 2, 5)), None]);
        st.apply_stat_line("stat pot9=12 qpot9=5:0:1 qpot10=1:1 qpot0=1:1");
        assert_eq!((st.potions[8], st.quick_potions[8]), (12, Some((5, 0, 1))));
        st.apply_stat_line("stat qpot9=none");
        assert_eq!(st.quick_potions[8], None);
        st.apply_stat_line("stat qpot3=5:0:1");
        assert_eq!(st.quick_potions[2], Some((5, 0, 1)));
        assert_eq!(st.hp_pot_frames, 80);
        assert_eq!(st.mp_pot_frames, 60);

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = Files::scan(&root);
        crate::vi::load_dict(&files);
        let potions = PotionCatalog::load(&files);
        for d in 0..=2u8 {
            for lv in 1..=5i32 {
                let p = potions.0.get(&(d, lv)).unwrap_or_else(|| panic!("missing potion ({d},{lv})"));
                assert!(!p.name.is_empty());
                assert!(p.price > 0);
                assert!(files.find(&p.icon).is_some(), "missing potion spr {}", p.icon);
            }
        }
        let y5 = &potions.0[&(2, 5)];
        assert_eq!(y5.name, "Trung Ngũ Hoa Ngọc Lộ hoàn");
        assert_eq!(y5.price, 3000);
        assert_eq!(y5.effects, vec![(153, 500, 100), (154, 500, 100)]);
    }

    #[test]
    fn attack_speed_parses_stat_line_and_matches_jx1_frame_formula() {
        let mut st = PlayerStats::default();
        assert_eq!(st.action_total_frames(true), 18);
        assert_eq!(st.action_total_frames(false), 18);
        assert!((st.attack_cycle_secs(true) - 1.0).abs() < 1e-5);

        st.apply_stat_line("stat af=18 cf=18 as=30 cs=50");
        assert_eq!(st.attack_frame, 18);
        assert_eq!(st.cast_frame, 18);
        assert_eq!(st.attack_speed, 30);
        assert_eq!(st.cast_speed, 50);
        // 18 * 100 / 130 = 13 frames; 18 * 100 / 150 = 12 frames
        assert_eq!(st.action_total_frames(true), 13);
        assert_eq!(st.action_total_frames(false), 12);
        assert!((st.attack_cycle_secs(true) - 13.0 / 18.0).abs() < 1e-5);
        assert!((st.attack_cycle_secs(false) - 12.0 / 18.0).abs() < 1e-5);

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if root.is_dir() {
            let files = Files::scan(&root);
            let res = crate::npcres::PlayerRes::load(&files);
            assert_eq!(res.attack_frame, 18);
            assert_eq!(res.cast_frame, 18);
        }
    }

    #[test]
    fn skill_states_stat_line_buff_timer_and_assets_work() {
        let mut st = PlayerStats::default();
        st.apply_stat_line("stat lucky=10 sstates=441:1:64800,440:1:900");
        assert_eq!(st.lucky, 10);
        assert_eq!(st.skill_states.len(), 2);
        assert_eq!(st.skill_states[0].skill_id, 441);
        assert!((st.skill_states[0].remaining_secs - 3600.0).abs() < 1e-3);
        assert_eq!(st.skill_states[1].skill_id, 440);
        assert!((st.skill_states[1].remaining_secs - 50.0).abs() < 1e-3);

        assert_eq!(format_buff_timer(3600.0), "60:00");
        assert_eq!(format_buff_timer(65.0), "01:05");
        assert_eq!(format_buff_timer(0.2), "00:01");

        st.apply_stat_line("stat lucky=0 sstates=none");
        assert_eq!(st.lucky, 0);
        assert!(st.skill_states.is_empty());

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if root.is_dir() {
            let files = Files::scan(&root);
            for sid in [440u16, 441, 442] {
                let p = skill_state_icon(sid).expect("buff icon");
                assert!(files.find(p).is_some(), "missing buff icon {p}");
            }
            let states = crate::jx_features::StateGraphicCatalog::load(&files);
            let s67 = states.0.get(&67).expect("Status67 lucky graphic");
            assert!(files.find(&s67.spr_path).is_some(), "missing {}", s67.spr_path);
        }
    }

    #[test]
    fn aura_skills_are_excluded_from_left_slot_picker_but_allowed_on_right() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return;
        }
        let files = Files::scan(&root);
        let catalog = SkillCatalog::load(&files);
        let mut st = PlayerStats::default();
        st.skills = vec![
            SkillEntry {
                id: 53,
                level: 1,
                max_level: 1,
                req_level: 1,
                skill_style: 0,
            },
            SkillEntry {
                id: 69, // Vô Hình Độc (IsAura = 1, LRSkill = 2)
                level: 10,
                max_level: 20,
                req_level: 10,
                skill_style: 2,
            },
        ];
        let left_ids: Vec<u16> = st
            .usable_skills_for_side(Some(SkillSlotSide::Left), &catalog)
            .into_iter()
            .map(|s| s.id)
            .collect();
        let right_ids: Vec<u16> = st
            .usable_skills_for_side(Some(SkillSlotSide::Right), &catalog)
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert!(!left_ids.contains(&69), "aura skill 69 must not appear in Left slot picker");
        assert!(right_ids.contains(&69), "aura skill 69 must appear in Right slot picker");
    }

    #[test]
    fn vital_bars_are_cut_by_whole_pixels_and_survive_a_zero_maximum() {
        assert_eq!([0.0, 50.0, 100.0, 250.0, -5.0].map(|cur| bar_part(cur, 100.0, 106.0)), [0.0, 53.0, 106.0, 106.0, 0.0]);
        assert_eq!(bar_part(1.0, 3.0, 106.0), 35.0);
        assert_eq!(bar_part(10.0, 0.0, 106.0), 0.0);
    }

    #[test]
    fn a_quick_slot_shows_a_number_only_when_it_tells_something() {
        assert_eq!(quick_count_text(false, 0), "");
        assert_eq!(quick_count_text(true, 1), "");
        assert_eq!(quick_count_text(true, 12), "12");
        assert_eq!(quick_count_text(true, 0), "0");
    }

    /// The HUD comes from the layout files, so every section it draws must be there.
    #[test]
    fn the_hud_layout_files_have_every_slot_and_button_with_its_image() {
        let files = Files::scan_with_pak(std::path::Path::new("../../data/client"), None);
        let (header, bar, tools) = (
            load_layout(&files, "UiHeaderControlBar"),
            load_layout(&files, "UiPlayerBar"),
            load_layout(&files, "UiToolsControlBar"),
        );
        let has_image = |l: &Layout, name: &str| {
            let path = l.get(name).and_then(|s| s.str("Image")).unwrap_or_default();
            assert!(files.spr(path).is_some(), "[{name}] image {path:?}");
        };
        for name in ["Main", "Stamina_Image", "Life_Image", "Mana_Image", "Exp_Image"] {
            has_image(&header, name);
        }
        for (name, _) in TOOL_BUTTONS {
            has_image(&tools, name);
        }
        has_image(&bar, "Main");
        has_image(&bar, "Market");
        let skill = bar.get("ImediaLeftSkill").expect("left skill").rect();
        for i in 0..QUICK_SLOTS {
            let r = bar.get(&format!("Item_{i}")).expect("quick slot").rect();
            assert!(r.x + r.w <= skill.x, "slot {i} runs under the left skill");
            assert!(BOTTOM_SOLID.iter().any(|s| s.contains(Vec2::new(r.x, r.y))), "slot {i} lets clicks through");
        }
    }
}
