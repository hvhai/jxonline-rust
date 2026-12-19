use std::collections::HashMap;

use jx_data::{DataRoot, IniFile, TabFile};
use jx_role::QuickPotionRef;

use crate::combat::damage_roll;
use crate::lua_vm::eval_skill_script_attribs;
use crate::item::{
    accrues, equip_slots_for_detail, grid_can_place, grid_ensure_all_placed, grid_find_first_fit, plan_exchange,
    grid_free_cells, ItemCatalog, ItemInstance, PotionTemplate, ACTIVATED_BY, BAG_GRID_H,
    BAG_GRID_W, BAG_TABS, EQUIP_SLOT_COUNT, ITEM_GENRE_EQUIP, ITEM_GENRE_MEDICINE,
    ITEM_GENRE_TOWNPORTAL, POTION_MAX_STACK,
    STORE_BOX_GRID_H, STORE_BOX_GRID_W, STORE_BOX_TABS,
};

#[derive(Clone, Debug)]
pub struct SeriesGrowth {
    pub life_per_level: i32,
    pub stamina_male_per_level: i32,
    pub stamina_female_per_level: i32,
    pub mana_per_level: i32,
    pub life_per_vitality: i32,
    pub stamina_per_vitality: i32,
    pub mana_per_energy: i32,
    pub fire_res: i32,
    pub cold_res: i32,
    pub poison_res: i32,
    pub light_res: i32,
    pub physics_res: i32,
}

impl Default for SeriesGrowth {
    fn default() -> Self {
        // Wood (木系) defaults from SHXT 2006 level_add.txt
        Self {
            life_per_level: 3,
            stamina_male_per_level: 9,
            stamina_female_per_level: 8,
            mana_per_level: 2,
            life_per_vitality: 5,
            stamina_per_vitality: 0,
            mana_per_energy: 3,
            fire_res: 0,
            cold_res: 0,
            poison_res: 0,
            light_res: 25,
            physics_res: -15,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SkillElement {
    Cold,
    Poison,
    Light,
    Fire,
}

#[derive(Clone, Debug)]
pub struct SkillDef {
    pub req_level: i32,
    pub max_level: i32,
    pub attack_radius: i32,
    pub eqt_limit: i32,
    pub horse_limit: i32,
    pub skill_style: i32,
    pub missles_form: i32,
    pub child_skill_id: i32,
    pub child_skill_num: i32,
    pub missle_dmg_range: i32,
    pub missle_is_range_dmg: bool,
    pub missle_col_vanish: bool,
    pub missle_move_kind: i32,
    pub missle_speed: i32,
    pub is_physical: bool,
    pub is_melee: bool,
    pub is_use_ar: bool,
    pub time_per_cast: i32,
    pub time_per_cast_on_horse: i32,
    pub is_aura: bool,
    pub target_self: bool,
    pub target_ally: bool,
    pub target_enemy: bool,
    /// `Skills.txt` `Series`: `-1` = no element, `0..=4` = Kim/Mộc/Thủy/Hỏa/Thổ.
    pub series: i32,
    pub lvl_set_script: String,
    pub lvl_settings: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvaluatedSkillDamage {
    pub phys_dmg: i32,
    pub elem_dmg: i32,
    pub elem: Option<SkillElement>,
    pub poison_dmg: i32,
    pub poison_ticks: u8,
    pub poison_interval: u64,
    pub slow_frames: u64,
    pub stun_frames: u64,
    pub is_outer: bool,
    /// `magic_ignoredefense_p` from the skill data (`KSkills.cpp` damage attrib slot 1); not an equipment attribute in Minh Phụng.
    pub ignore_def: i32,
    /// Equipment elemental damage (attrs 122..125) snapshotted at cast time (`KNpc::AppendSkillEffect`, physical skills only).
    pub eq_fire: i32,
    pub eq_cold: i32,
    pub eq_light: i32,
    pub eq_poison: i32,
    /// `magic_poisonenhance_p`: shortens the poison tick interval by this percent (`KNpc::AppendSkillEffect`).
    pub poison_enh: i32,
    /// Skill `deadlystrike_p` + passive `deadlystrikeenhance_p`. Equipment `146` is added at hit time.
    pub deadly_pct: i32,
    /// Skill `steallife_p`. Equipment `136` is added at hit time.
    pub steal_life: i32,
    /// Skill `stealmana_p`. Equipment `137` is added at hit time.
    pub steal_mana: i32,
}

/// `KNpcAttribModify::MixPoisonDamage`: returns mixed `(damage, total_time, interval)`.
pub fn mix_poison(d1: u64, t1: u64, c1: u64, d2: u64, t2: u64, c2: u64) -> (u64, u64, u64) {
    if c1 == 0 || d1 == 0 {
        return (d2, t2, c2);
    }
    if c2 == 0 || d2 == 0 {
        return (d1, t1, c1);
    }
    let d = ((c1 + c2) * d1 / c1 + (c1 + c2) * d2 / c2) / 2;
    let t = (t1 * d1 * c2 + t2 * d2 * c1) / (d1 * c2 + d2 * c1);
    (d, t, ((c1 + c2) / 2).max(1))
}

/// Authentic VLTK 1 `EqtLimit` weapon requirement labels (`detail * 100 + particular`).
pub fn weapon_limit_name(eqt_limit: i32) -> Option<&'static str> {
    match eqt_limit {
        -2 => None,
        -1 => Some("Tay không (Tháo vũ khí)"),
        0 => Some("Kiếm"),
        1 => Some("Đao"),
        2 => Some("Côn / Bổng"),
        3 => Some("Thương"),
        4 => Some("Chùy"),
        5 => Some("Song Đao"),
        100 => Some("Phi Tiêu"),
        101 => Some("Phi Đao"),
        102 => Some("Tụ Tiễn (Nỏ)"),
        _ => None,
    }
}

impl SkillDef {
    pub fn check_weapon(&self, equipped_weapon_code: i32) -> Result<(), &'static str> {
        if self.eqt_limit == -2 || self.eqt_limit == equipped_weapon_code {
            Ok(())
        } else {
            Err(weapon_limit_name(self.eqt_limit).unwrap_or("Vũ khí môn phái"))
        }
    }

    pub fn check_horse(&self, on_horse: bool) -> Result<(), &'static str> {
        match self.horse_limit {
            1 if on_horse => Err("Kỹ năng này không thể thi triển khi đang cưỡi ngựa! Hãy bấm [M] để xuống ngựa."),
            2 if !on_horse => Err("Kỹ năng này phải cưỡi ngựa mới thi triển được! Hãy bấm [M] để lên ngựa."),
            _ => Ok(()),
        }
    }

    pub fn is_passive(&self) -> bool {
        self.skill_style == 3
    }

    pub fn is_buff_or_heal(&self) -> bool {
        self.skill_style == 2 || self.is_aura || ((self.target_self || self.target_ally) && !self.target_enemy)
    }

    pub fn aoe_radius(&self) -> f64 {
        if self.is_passive() || self.is_buff_or_heal() {
            return 0.0;
        }
        // In `KMissle::ProcessCollision`, `nRangeX = DmgRange / 2` cells (~32px/cell).
        // `DmgRange <= 1` with `IsRangeDmg == false` and `ColVanish == true` is single-target (e.g. Độc Sa Chưởng id=63 -> child=30).
        let cell_radius = if self.missle_dmg_range > 1 {
            (self.missle_dmg_range as f64 * 0.5) * 32.0
        } else if self.missle_is_range_dmg {
            64.0
        } else {
            0.0
        };
        let form_radius = match self.missles_form {
            3 | 4 | 5 | 6 | 12 => {
                if self.req_level >= 150 {
                    260.0
                } else if self.req_level >= 80 {
                    220.0
                } else {
                    170.0
                }
            }
            7 => 160.0,
            _ if self.req_level >= 150 => 220.0,
            _ if self.req_level >= 80 => 180.0,
            _ => 0.0,
        };
        let multi_bolt_bonus = if self.child_skill_num > 1 && cell_radius > 0.0 {
            32.0
        } else {
            0.0
        };
        cell_radius.max(form_radius) + multi_bolt_bonus
    }

    /// Flight time in 18 FPS ticks for ranged/thrown projectiles, matching client
    /// `spawn_skill_visuals` (`(dist / (speed.max(12) * 18)).clamp(min_dur, 0.85)`).
    /// Returns `0` for melee or stationary/instant skills.
    pub fn projectile_flight_frames(&self, skill_id: u16, dist: f64) -> u64 {
        if self.missle_move_kind == 0 || self.missle_speed <= 0 {
            return 0;
        }
        if self.is_melee && skill_id != 2 && self.attack_radius <= 120 {
            return 0;
        }
        let speed_per_sec = (self.missle_speed.max(12) as f64) * 18.0;
        let min_dur = if self.missle_move_kind == 7 { 0.34 } else { 0.14 };
        let secs = (dist.max(1.0) / speed_per_sec).clamp(min_dur, 0.85);
        (secs * 18.0).round().max(1.0) as u64
    }

    pub fn mana_cost(&self, level: i32) -> i32 {
        let lv = level.max(1);
        if self.req_level >= 150 {
            28 + lv
        } else if self.req_level >= 120 {
            22 + lv
        } else if self.req_level >= 80 {
            16 + lv / 2
        } else if self.req_level >= 50 {
            10 + lv / 2
        } else if self.req_level >= 20 {
            6 + lv / 3
        } else {
            4
        }
    }

    pub fn is_outer_attack(&self) -> bool {
        self.is_physical
    }

    pub fn has_physics_enhance_attr(&self, attrs: &HashMap<String, (i32, i32, i32)>) -> bool {
        self.is_physical
            || attrs
                .get("physicsenhance_p")
                .is_some_and(|(v1, _, _)| *v1 != 0)
    }

    fn roll_triple(triple: (i32, i32, i32), seed: u64) -> i32 {
        let (v1, _v2, v3) = triple;
        if v3 > v1 {
            damage_roll(v1, v3, seed)
        } else {
            v1
        }
    }

    fn detect_element_from_attrs(
        attrs: &HashMap<String, (i32, i32, i32)>,
        skill_id: u16,
    ) -> Option<SkillElement> {
        let has_nonzero = |key: &str| {
            attrs
                .get(key)
                .is_some_and(|(v1, _, v3)| *v1 != 0 || *v3 != 0)
        };
        if has_nonzero("poisondamage_v") || has_nonzero("addpoisondamage_v") || has_nonzero("addpoisonmagic_v") {
            return Some(SkillElement::Poison);
        }
        if has_nonzero("colddamage_v") || has_nonzero("addcolddamage_v") || has_nonzero("addcoldmagic_v") {
            return Some(SkillElement::Cold);
        }
        if has_nonzero("firedamage_v") || has_nonzero("addfiredamage_v") || has_nonzero("addfiremagic_v") {
            return Some(SkillElement::Fire);
        }
        if has_nonzero("lightingdamage_v") || has_nonzero("addlightingdamage_v") || has_nonzero("addlightingmagic_v") {
            return Some(SkillElement::Light);
        }
        if has_nonzero("magicdamage_v") || has_nonzero("addphysicsmagic_v") || has_nonzero("magicdamage_p") {
            return Self::element_effect(skill_id);
        }
        Self::element_effect(skill_id)
    }

    pub fn evaluate_skill_damage(
        root: &DataRoot,
        sdef: Option<&SkillDef>,
        skill_id: u16,
        base_dmg: i32,
        skill_lv: i32,
        seed: u64,
    ) -> EvaluatedSkillDamage {
        Self::evaluate_skill_damage_with_passives(root, None, &[], sdef, skill_id, base_dmg, skill_lv, seed)
    }

    /// Evaluates Minh Phụng-style outer vs inner skill damage from `Skills.txt` + `GetSkillLevelData`,
    /// combining any learned passive/support skills (`skill_style == 3` and `id != skill_id`)
    /// generically across all sects and elements (`Poison`, `Cold`, `Fire`, `Light`, `Physics`).
    pub fn evaluate_skill_damage_with_passives(
        root: &DataRoot,
        tables: Option<&PlayerTables>,
        learned_skills: &[PlayerSkill],
        sdef: Option<&SkillDef>,
        skill_id: u16,
        base_dmg: i32,
        skill_lv: i32,
        seed: u64,
    ) -> EvaluatedSkillDamage {
        let lv = skill_lv.max(1);
        if CharacterStats::is_basic_attack(skill_id) {
            return EvaluatedSkillDamage {
                phys_dmg: base_dmg.max(1),
                elem_dmg: 0,
                elem: None,
                is_outer: true,
                ..Default::default()
            };
        }
        let Some(d) = sdef else {
            let total = (base_dmg + lv * 8).max(1);
            let elem = Self::element_effect(skill_id);
            return if elem.is_some() {
                EvaluatedSkillDamage {
                    phys_dmg: 0,
                    elem_dmg: total,
                    elem,
                    is_outer: false,
                    ..Default::default()
                }
            } else {
                EvaluatedSkillDamage {
                    phys_dmg: total,
                    elem_dmg: 0,
                    elem: None,
                    is_outer: true,
                    ..Default::default()
                }
            };
        };

        let mut attrs = eval_skill_script_attribs(root, &d.lvl_set_script, &d.lvl_settings, lv);

        // Generic passive/support skill aggregation across all sects & elements:
        // any learned skill with `skill_style == 3` (`id != skill_id`) contributes its
        // level-evaluated attributes to the active skill's attribute map.
        if let Some(tbl) = tables {
            for sk in learned_skills {
                if sk.id == skill_id || sk.level <= 0 {
                    continue;
                }
                let Some(pdef) = tbl.skill_def(sk.id) else {
                    continue;
                };
                if pdef.skill_style != 3 {
                    continue;
                }
                let pattrs = eval_skill_script_attribs(root, &pdef.lvl_set_script, &pdef.lvl_settings, sk.level);
                for (k, (pv1, pv2, pv3)) in pattrs {
                    let entry = attrs.entry(k).or_insert((0, 0, 0));
                    entry.0 += pv1;
                    if pv2 > 0 && entry.1 == 0 {
                        entry.1 = pv2;
                    }
                    if pv3 > 0 && entry.2 == 0 {
                        entry.2 = pv3;
                    }
                }
            }
        }

        let is_outer = d.has_physics_enhance_attr(&attrs);
        let elem = Self::detect_element_from_attrs(&attrs, skill_id);

        let mut phys_dmg = 0i32;
        let mut elem_dmg = 0i32;

        if is_outer {
            let enh_pct = attrs
                .get("physicsenhance_p")
                .map(|(v1, _, _)| *v1)
                .unwrap_or(0);
            let mut outer_phys = (base_dmg.max(1) * (100 + enh_pct).max(0)) / 100;
            if let Some(&t) = attrs.get("physicsdamage_v") {
                outer_phys += Self::roll_triple(t, seed ^ 0x1101);
            }
            if let Some(&t) = attrs.get("addphysicsdamage_v") {
                outer_phys += Self::roll_triple(t, seed ^ 0x1102);
            }
            if let Some(&(pct, _, _)) = attrs.get("addphysicsdamage_p") {
                outer_phys += (base_dmg.max(1) * pct) / 100;
            }
            if d.skill_style == 1 && d.missles_form == 12 && d.child_skill_num > 1 {
                let combo_mult = 100 + ((d.child_skill_num - 1).min(3) * 15);
                outer_phys = (outer_phys * combo_mult) / 100;
            }
            phys_dmg = outer_phys.max(1);
        } else {
            if let Some(&t) = attrs.get("physicsdamage_v") {
                elem_dmg += Self::roll_triple(t, seed ^ 0x2201);
            }
            if let Some(&t) = attrs.get("addphysicsmagic_v") {
                elem_dmg += Self::roll_triple(t, seed ^ 0x2202);
            }
            if let Some(&(pct, _, _)) = attrs.get("magicdamage_p") {
                elem_dmg += (lv * 10 * (100 + pct).max(0)) / 100;
            }
        }

        for (key, salt) in [
            ("colddamage_v", 0x3301u64),
            ("addcolddamage_v", 0x3302),
            ("addcoldmagic_v", 0x3303),
            ("firedamage_v", 0x3304),
            ("addfiredamage_v", 0x3305),
            ("addfiremagic_v", 0x3306),
            ("lightingdamage_v", 0x3307),
            ("addlightingdamage_v", 0x3308),
            ("addlightingmagic_v", 0x3309),
            ("magicdamage_v", 0x330A),
        ] {
            if let Some(&t) = attrs.get(key) {
                elem_dmg += Self::roll_triple(t, seed ^ salt);
            }
        }

        let mut poison_dmg = 0i32;
        let mut poison_ticks = 0u8;
        let mut poison_interval = 18u64;
        for key in ["poisondamage_v", "addpoisondamage_v", "addpoisonmagic_v"] {
            if let Some(&(v1, v2, v3)) = attrs.get(key) {
                if v1 > 0 {
                    poison_dmg += v1;
                    if v2 > 0 {
                        let step = v3.max(1) as u64;
                        poison_interval = step;
                        poison_ticks = ((v2 as u64).div_ceil(step)).clamp(1, 255) as u8;
                    }
                    let contrib = if is_outer {
                        v1 * (poison_ticks.max(1) as i32) / 4
                    } else {
                        v1
                    };
                    elem_dmg += contrib.max(1);
                }
            }
        }

        let slow_frames = attrs
            .get("colddamage_v")
            .and_then(|(_, v2, _)| (*v2 > 0).then_some(*v2 as u64))
            .unwrap_or(0);
        let stun_frames = attrs
            .get("stun_p")
            .or_else(|| attrs.get("stun_v"))
            .and_then(|(_, v2, _)| (*v2 > 0).then_some(*v2 as u64))
            .unwrap_or(0);

        if phys_dmg == 0 && elem_dmg == 0 {
            if elem.is_some() {
                elem_dmg = (lv * 10).max(1);
            } else {
                phys_dmg = base_dmg.max(1);
            }
        }

        EvaluatedSkillDamage {
            phys_dmg,
            elem_dmg,
            elem,
            poison_dmg,
            poison_ticks,
            poison_interval,
            slow_frames,
            stun_frames,
            is_outer,
            ignore_def: attrs.get("ignoredefense_p").map(|(v1, _, _)| (*v1).clamp(0, 100)).unwrap_or(0),
            deadly_pct: attrs.get("deadlystrike_p").map(|(v1, _, _)| *v1).unwrap_or(0)
                + attrs.get("deadlystrikeenhance_p").map(|(v1, _, _)| *v1).unwrap_or(0),
            steal_life: attrs.get("steallife_p").map(|(v1, _, _)| *v1).unwrap_or(0),
            steal_mana: attrs.get("stealmana_p").map(|(v1, _, _)| *v1).unwrap_or(0),
            ..Default::default()
        }
    }

    pub fn element_effect(skill_id: u16) -> Option<SkillElement> {
        match skill_id {
            // Cold / Slow (Nga Mi, Thúy Yên, Đường Môn băng, Côn Lôn bùa làm chậm)
            56 | 57 | 80 | 82 | 88 | 90 | 91 | 99..=111 | 174 | 175 | 328 | 336 | 337 | 345 | 380 | 1061..=1065 => {
                Some(SkillElement::Cold)
            }
            // Poison / DoT (Ngũ Độc & bùa Ngũ Độc, Đường Môn độc)
            45 | 54 | 55 | 63..=76 | 302 | 303 | 351 | 353 | 355 | 384 | 390 | 1066 | 1067 | 1069..=1072 => {
                Some(SkillElement::Poison)
            }
            // Lightning / Stun (Thiếu Lâm Sư Tử Hống, Thiên Vương Đoạn Hồn Thích, Võ Đang, Côn Lôn, Đường Môn lôi)
            20 | 40 | 153..=190 | 349 | 365 | 368 | 372 | 375 | 392 | 393 | 394 | 1078..=1081 => {
                Some(SkillElement::Light)
            }
            // Fire / Burn (Cái Bang, Thiên Nhẫn & bùa Thiên Nhẫn, Đường Môn hỏa)
            116..=150 | 347 | 357 | 359 | 361 | 362 | 364 | 391 | 1073..=1077 => Some(SkillElement::Fire),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct PlayerTables {
    pub walk_speed: i32,
    pub run_speed: i32,
    pub attack_frame: i32,
    pub cast_frame: i32,
    pub level_exp: Vec<i32>,
    pub series: [SeriesGrowth; 5],
    pub skills: HashMap<u16, SkillDef>,
    pub skill_by_name: HashMap<String, u16>,
    /// `level_lead_exp.txt` rows: (lead EXP threshold to leave the level, party member count).
    pub lead_levels: Vec<(i64, i32)>,
    /// `level_add.txt` `LeadExpShare` per series (KLevelAdd::GetLeadExpShare).
    pub lead_exp_share: [i32; 5],
}

/// `MAX_LEAD_LEVEL` in `KPlayerSet.h`.
pub const MAX_LEAD_LEVEL: i32 = 100;

/// Authentic JX1 `KNpc::DoSkill` / `KNpc::DoAttack` frame duration formula:
/// `nTotalFrame = base_frame * 100 / (100 + speed)` at 18 FPS.
pub fn action_total_frames(base_frame: i32, speed: i32) -> i32 {
    let base = base_frame.max(1);
    let denom = (100 + speed).max(10);
    (base * 100 / denom).max(1)
}

impl PlayerTables {
    pub fn load(root: &DataRoot) -> Self {
        let (walk_speed, run_speed, attack_frame, cast_frame) =
            match root.read_text(r"\settings\npc\player\BaseValue.ini") {
                Ok(txt) => {
                    let ini = IniFile::parse(&txt);
                    (
                        ini.get_int("Common", "WalkSpeed", 5).max(1),
                        ini.get_int("Common", "RunSpeed", 10).max(1),
                        ini.get_int("Common", "AttackFrame", 18).max(1),
                        ini.get_int("Common", "CastFrame", 18).max(1),
                    )
                }
                Err(_) => (5, 10, 18, 18),
            };

        let mut level_exp = Vec::new();
        if let Ok(txt) = root.read_text(r"\settings\npc\player\level_exp.txt") {
            let tab = TabFile::parse(&txt);
            for row in 2..=tab.height() {
                let need = tab.get_int(row, "升级需要经验", 0);
                if need > 0 {
                    level_exp.push(need);
                }
            }
        }
        if level_exp.is_empty() {
            level_exp.push(100);
        }

        let mut series: [SeriesGrowth; 5] = std::array::from_fn(|_| SeriesGrowth::default());
        let mut lead_exp_share = [25; 5];
        if let Ok(txt) = root.read_text(r"\settings\npc\player\level_add.txt") {
            let tab = TabFile::parse(&txt);
            for (idx, row) in (2..=tab.height()).take(5).enumerate() {
                lead_exp_share[idx] = tab.get_int(row, "LeadExpShare", 25);
                let fallback_stamina_per_level = tab.get_int(row, "StaminaPerLevel", 9);
                series[idx] = SeriesGrowth {
                    life_per_level: tab.get_int(row, "LifePerLevel", 3),
                    stamina_male_per_level: tab.get_int(
                        row,
                        "StaminaMalePerLevel",
                        fallback_stamina_per_level,
                    ),
                    stamina_female_per_level: tab.get_int(
                        row,
                        "StaminaFemalePerLevel",
                        tab.get_int(row, "StaminaPerLevel", 8),
                    ),
                    mana_per_level: tab.get_int(row, "ManaPerLevel", 2),
                    life_per_vitality: tab.get_int(row, "LifePerVitality", 5),
                    stamina_per_vitality: tab.get_int(row, "StaminaPerVitality", 0),
                    mana_per_energy: tab.get_int(row, "ManaPerEnergy", 3),
                    fire_res: tab.get_int(row, "fireres", 0),
                    cold_res: tab.get_int(row, "coldres", 0),
                    poison_res: tab.get_int(row, "poisonres", 0),
                    light_res: tab.get_int(row, "lightingres", 0),
                    physics_res: tab.get_int(row, "physicres", 0),
                };
            }
        }

        // KTeamLeadExp::Init: column 2 = EXP, column 3 = member count. Thresholds exceed i32.
        let mut lead_levels = Vec::new();
        if let Ok(txt) = root.read_text(r"\settings\npc\player\level_lead_exp.txt") {
            let tab = TabFile::parse(&txt);
            for row in (2..=tab.height()).take(MAX_LEAD_LEVEL as usize) {
                let exp = tab
                    .get(row, "经验")
                    .and_then(|v| v.trim().parse::<i64>().ok())
                    .unwrap_or(0);
                lead_levels.push((exp, tab.get_int(row, "组队人数", 1)));
            }
        }

        let mut skills = HashMap::new();
        let mut skill_by_name = HashMap::new();
        let mut missle_meta: HashMap<i32, (i32, bool, bool, i32, i32)> = HashMap::new();
        if let Ok(txt) = root.read_text(r"\settings\Missles.txt") {
            let tab = TabFile::parse(&txt);
            for row in 2..=tab.height() {
                let mid = tab.get_int(row, "MissleId", 0);
                if mid <= 0 {
                    continue;
                }
                let dmg_range = tab.get_int(row, "DmgRange", 1).max(0);
                let is_range_dmg = tab.get_int(row, "IsRangeDmg", 0) != 0;
                let col_vanish = tab.get_int(row, "ColVanish", 1) != 0;
                let move_kind = tab.get_int(row, "MoveKind", 0);
                let speed = tab.get_int(row, "Speed", 0).max(0);
                missle_meta.insert(mid, (dmg_range, is_range_dmg, col_vanish, move_kind, speed));
            }
        }
        if let Ok(txt) = root.read_text(r"\settings\Skills.txt") {
            let tab = TabFile::parse(&txt);
            for row in 2..=tab.height() {
                let id = tab.get_int(row, "SkillId", 0);
                if id <= 0 || id > u16::MAX as i32 {
                    continue;
                }
                let sid = id as u16;
                let req_level = tab.get_int(row, "ReqLevel", 0).max(0);
                let raw_max = tab.get_int(row, "MaxLevel", 0);
                let max_level = if raw_max <= 0 { 20 } else { raw_max };
                let attack_radius = tab.get_int(row, "AttackRadius", 75).max(50);
                let eqt_limit = tab.get_int(row, "EqtLimit", -2);
                let horse_limit = tab.get_int(row, "HorseLimit", 0);
                let skill_style = tab.get_int(row, "SkillStyle", 0);
                let missles_form = tab.get_int(row, "MisslesForm", 1);
                let child_skill_id = tab.get_int(row, "ChildSkillId", 0);
                let child_skill_num = tab.get_int(row, "ChildSkillNum", 1);
                let (
                    missle_dmg_range,
                    missle_is_range_dmg,
                    missle_col_vanish,
                    missle_move_kind,
                    missle_speed,
                ) = missle_meta
                    .get(&child_skill_id)
                    .copied()
                    .unwrap_or((1, false, true, 0, 0));
                let is_physical = tab.get_int(row, "IsPhysical", 0) != 0;
                let is_melee = tab.get_int(row, "IsMelee", 0) != 0;
                let is_use_ar = tab.get_int(row, "IsUseAR", 0) != 0;
                let time_per_cast = tab.get_int(row, "TimePerCast", 0);
                let time_per_cast_on_horse = tab.get_int(row, "TimePerCastOnHorse", 0);
                let is_aura = tab.get_int(row, "IsAura", 0) != 0;
                let series = tab.get_int(row, "Series", -1);
                let target_self = tab.get_int(row, "TargetSelf", 0) != 0;
                let target_ally = tab.get_int(row, "TargetAlly", 0) != 0;
                let target_enemy = tab.get_int(row, "TargetEnemy", 1) != 0;
                let lvl_set_script = tab.get(row, "LvlSetScript").unwrap_or("").trim().to_string();
                let mut lvl_settings = Vec::new();
                for idx in 1..=10 {
                    let s_col = format!("LvlSetting{idx}");
                    let d_col = format!("LvlData{idx}");
                    let setting = tab.get(row, &s_col).unwrap_or("").trim().to_string();
                    if !setting.is_empty() {
                        let data = tab.get(row, &d_col).unwrap_or("").trim().to_string();
                        lvl_settings.push((setting, data));
                    }
                }
                let name = tab.get(row, "SkillName").unwrap_or("").trim().to_string();
                if !name.is_empty() {
                    skill_by_name.insert(name, sid);
                }
                skills.insert(
                    sid,
                    SkillDef {
                        req_level,
                        max_level,
                        attack_radius,
                        eqt_limit,
                        horse_limit,
                        skill_style,
                        missles_form,
                        child_skill_id,
                        child_skill_num,
                        missle_dmg_range,
                        missle_is_range_dmg,
                        missle_col_vanish,
                        missle_move_kind,
                        missle_speed,
                        is_physical,
                        is_melee,
                        is_use_ar,
                        time_per_cast,
                        time_per_cast_on_horse,
                        is_aura,
                        target_self,
                        target_ally,
                        target_enemy,
                        series,
                        lvl_set_script,
                        lvl_settings,
                    },
                );
            }
        }

        Self {
            walk_speed,
            run_speed,
            attack_frame,
            cast_frame,
            level_exp,
            series,
            skills,
            skill_by_name,
            lead_levels,
            lead_exp_share,
        }
    }

    /// Party members (leader excluded) a leader of `level` can lead (KTeamLeadExp::GetMemNumFromLevel).
    pub fn lead_member_count(&self, level: i32) -> i32 {
        if level < 1 {
            return 1;
        }
        self.lead_levels.get(level as usize - 1).map(|r| r.1).unwrap_or(1)
    }

    /// Lead EXP needed to leave `level` (KTeamLeadExp::GetLevelExp).
    pub fn lead_threshold(&self, level: i32) -> i64 {
        if level < 1 {
            return 0;
        }
        self.lead_levels.get(level as usize - 1).map(|r| r.0).unwrap_or(0)
    }

    /// First level whose threshold is above `exp` (KTeamLeadExp::GetLevel).
    pub fn lead_level_for(&self, exp: i64) -> i32 {
        if exp <= 0 {
            return 1;
        }
        self.lead_levels
            .iter()
            .position(|r| exp < r.0)
            .map(|i| i as i32 + 1)
            .unwrap_or(MAX_LEAD_LEVEL)
            .min(MAX_LEAD_LEVEL)
    }

    pub fn next_exp(&self, level: i32) -> i32 {
        let idx = level.saturating_sub(1) as usize;
        self.level_exp
            .get(idx)
            .copied()
            .filter(|&v| v > 0)
            .unwrap_or_else(|| self.level_exp.last().copied().unwrap_or(100))
    }

    pub fn skill_limits(&self, id: u16) -> (i32, i32) {
        self.skills
            .get(&id)
            .map(|d| (d.req_level, d.max_level))
            .unwrap_or((0, 1))
    }

    pub fn skill_id_by_name(&self, name: &str) -> Option<u16> {
        self.skill_by_name.get(name.trim()).copied()
    }

    pub fn skill_range(&self, id: u16) -> i32 {
        self.skills.get(&id).map(|d| d.attack_radius).unwrap_or(75)
    }

    pub fn skill_def(&self, id: u16) -> Option<&SkillDef> {
        self.skills.get(&id)
    }
}

/// Canonical official VLTK 1 skill IDs for all 10 sects (matching `skills_table.lua` & F5 grid order).

/// Alignment/camp from sect faction: 1 = Chính phái, 2 = Tà phái, 3 = Trung lập, 0 = chưa nhập phái.
pub fn faction_camp(faction: &str) -> i32 {
    match faction.trim() {
        "少林派" | "峨嵋派" | "丐帮" | "武当派" | "Shaolin" | "Emei" | "Gaibang" | "Wudang" => 1,
        "五毒教" | "天忍教" | "Wudu" | "Tianren" => 2,
        "天王帮" | "唐门" | "翠烟门" | "昆仑派" | "Tianwang" | "Tangmen" | "Cuiyan" | "Kunlun" => 3,
        _ => 0,
    }
}

pub fn sect_skill_list(faction: &str) -> &'static [u16] {
    match faction {
        // Thiếu Lâm (18 skills: 10x–120x + Khinh Công)
        "少林派" | "shaolin" | "thieulam" => &[
            14, 10, 8, 4, 6, 15, 16, 20, 271, 11, 19, 273, 21, 318, 319, 321, 709, 210,
        ],
        // Thiên Vương (21 skills: 10x–120x + Khinh Công)
        "天王帮" | "tianwang" | "thienvuong" => &[
            34, 30, 29, 26, 23, 24, 33, 37, 35, 31, 40, 42, 32, 36, 41, 324, 322, 323, 325, 708, 210,
        ],
        // Đường Môn (20 skills — exact VLTK 1 F5 grid order: 10x..60x + 5-element traps + 90x + 120x + Khinh Công)
        "唐门" | "tangmen" | "duongmon" => &[
            45, 43, 347, 303, 50,
            47, 54, 343, 345, 349,
            249, 341, 58, 48, 351,
            339, 342, 302, 710, 210,
        ],
        // Ngũ Độc (22 skills: 10x–120x + Khinh Công)
        "五毒教" | "wudu" | "ngudoc" => &[
            63, 65, 62, 60, 67, 70, 66, 68, 384, 64, 69, 356, 73, 72, 71, 75, 74, 353, 355, 390, 711, 210,
        ],
        // Nga Mi (19 skills: 10x–120x + Khinh Công)
        "峨嵋派" | "emei" | "ngami" => &[
            85, 80, 77, 79, 93, 385, 82, 89, 86, 92, 88, 252, 91, 282, 328, 380, 332, 712, 210,
        ],
        // Thúy Yên (16 skills: 10x–120x + Khinh Công)
        "翠烟门" | "cuiyan" | "thuyyen" => &[
            99, 102, 95, 97, 269, 105, 113, 100, 109, 108, 114, 111, 336, 337, 713, 210,
        ],
        // Cái Bang (16 skills: 10x–120x + Khinh Công)
        "丐帮" | "gaibang" | "caibang" => &[
            122, 119, 116, 115, 129, 274, 124, 277, 128, 125, 130, 360, 357, 359, 714, 210,
        ],
        // Thiên Nhẫn (19 skills: 10x–120x + Khinh Công)
        "天忍教" | "tianren" | "thiennhan" => &[
            135, 145, 132, 131, 136, 137, 141, 138, 140, 364, 143, 142, 150, 148, 361, 362, 391, 715, 210,
        ],
        // Võ Đang (16 skills: 10x–120x + Khinh Công)
        "武当派" | "wudang" | "vodang" => &[
            153, 155, 152, 151, 159, 164, 158, 160, 157, 165, 166, 267, 365, 368, 716, 210,
        ],
        // Côn Lôn (23 skills: 10x–120x + Khinh Công)
        "昆仑派" | "kunlun" | "conlon" => &[
            169, 179, 167, 168, 392, 171, 174, 178, 172, 393, 173, 175, 181, 176, 90, 275, 182, 630, 372, 375, 394, 717, 210,
        ],
        _ => &[210],
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MoveState {
    Stand,
    Walk,
    Run,
    Sit,
}

impl MoveState {
    pub fn parse(s: &str) -> Self {
        if s.eq_ignore_ascii_case("run") {
            Self::Run
        } else if s.eq_ignore_ascii_case("walk") {
            Self::Walk
        } else if s.eq_ignore_ascii_case("sit") {
            Self::Sit
        } else {
            Self::Stand
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StatKind {
    Strength,
    Dexterity,
    Vitality,
    Energy,
}

impl StatKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "str" | "strength" => Some(Self::Strength),
            "dex" | "dexterity" => Some(Self::Dexterity),
            "vit" | "vitality" => Some(Self::Vitality),
            "eng" | "energy" | "engergy" => Some(Self::Energy),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlayerSkill {
    pub id: u16,
    pub level: i32,
}

pub const GAME_UPDATE_TIME: i32 = 10;

/// Active potion HoT state matching `KState` (`m_LifeState` / `m_ManaState` in `KNpc.cpp` & `KNpcAttribModify.cpp`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PotionState {
    /// Amount restored every `GAME_UPDATE_TIME` (10) frames (`nValue[0]`).
    pub rate: i32,
    /// Remaining frames at 18 FPS (`nTime`).
    pub remaining_frames: i32,
}

impl PotionState {
    /// Exact `KNpcAttribModify::LifePotionV` / `ManaPotionV` stacking formula:
    /// `nTime = max(nY1, nY2); nValue[0] = (nX1 * nY1 + nX2 * nY2) / nTime;`
    pub fn apply(&mut self, add_rate: i32, add_frames: i32) {
        if add_rate <= 0 || add_frames <= 0 {
            return;
        }
        let x1 = self.rate as i64;
        let y1 = self.remaining_frames.max(0) as i64;
        let x2 = add_rate as i64;
        let y2 = add_frames as i64;
        let new_time = y1.max(y2);
        let new_rate = (x1 * y1 + x2 * y2) / new_time;
        self.remaining_frames = new_time as i32;
        self.rate = new_rate as i32;
    }

    /// Tick 1 server frame (18 FPS), matching `KNpc::ProcessState`:
    /// decrements `remaining_frames`; whenever `remaining_frames % 10 == 0`, returns `rate`.
    pub fn tick_frame(&mut self) -> (i32, bool) {
        if self.remaining_frames <= 0 {
            return (0, false);
        }
        self.remaining_frames -= 1;
        let heal = if self.remaining_frames % GAME_UPDATE_TIME == 0 {
            self.rate
        } else {
            0
        };
        let ended = if self.remaining_frames == 0 {
            self.rate = 0;
            true
        } else {
            false
        };
        (heal, ended)
    }

    pub fn clear(&mut self) {
        self.rate = 0;
        self.remaining_frames = 0;
    }
}

#[allow(dead_code)]
pub const STORE_BOX_CAPACITY: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillStateEntry {
    pub skill_id: u16,
    pub level: i32,
    pub remaining_frames: i32,
}

#[derive(Clone, Debug)]
pub struct CharacterStats {
    pub series: u8,
    pub level: i32,
    pub exp: i32,
    pub next_exp: i32,
    pub life: i32,
    pub life_max: i32,
    pub mana: i32,
    pub mana_max: i32,
    pub stamina: i32,
    pub stamina_max: i32,
    pub strength: i32,
    pub dexterity: i32,
    pub vitality: i32,
    pub energy: i32,
    pub attr_points: i32,
    pub skill_points: i32,
    pub walk_speed: i32,
    pub run_speed: i32,
    pub move_state: MoveState,
    pub skills: Vec<PlayerSkill>,
    pub faction: String,
    pub camp: i32,
    pub cur_camp: i32,
    pub rank: i32,
    pub sex: i32,
    pub cash: i32,
    pub rev_pos: (i32, i32),
    pub fight_state: i32,
    pub tasks: HashMap<i32, i32>,
    pub task_temps: HashMap<i32, i32>,
    pub event_items: HashMap<String, i32>,
    pub notes: Vec<String>,
    pub equipped: [Option<ItemInstance>; EQUIP_SLOT_COUNT],
    pub bag: Vec<ItemInstance>,
    pub store_box: Vec<ItemInstance>,
    pub store_cash: i32,
    pub portals: i32,
    /// Visited coach stations (`AddStation` / `GetStation`).
    pub stations: Vec<i32>,
    /// Visited cave waypoints (`AddTermini` / `GetWayPoint`).
    pub waypoints: Vec<i32>,
    /// Leadership level (统率等级); see `PlayerTables::lead_member_count`.
    pub lead_level: i32,
    /// Cumulative leadership EXP.
    pub lead_exp: i64,
    pub equip_hp_bonus: i32,
    pub equip_mp_bonus: i32,
    pub equip_sp_bonus: i32,
    pub equip_ws_bonus: i32,
    pub equip_speed_bonus: i32,
    pub horse: bool,
    pub quick_potions: jx_role::QuickPotions,
    pub life_potion: PotionState,
    pub mana_potion: PotionState,
    pub stamina_potion: PotionState,
    /// Persistent timed skill states (`AddSkillState`, e.g. 440 Tiên Thảo Lộ, 441 Thiên Sơn Bảo Lộ, 442 Bách Quả Lộ).
    pub skill_states: Vec<SkillStateEntry>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AbradeKind {
    Attack,
    Defend,
}

fn abrade_hash(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[derive(Default, Clone, Debug)]
pub struct EquipBonuses {
    pub base_min_dmg: i32,
    pub base_max_dmg: i32,
    pub base_defense: i32,
    pub hp: i32,
    pub mp: i32,
    pub sp: i32,
    pub hp_regen: i32,
    pub mp_regen: i32,
    pub sp_regen: i32,
    pub str_b: i32,
    pub dex_b: i32,
    pub vit_b: i32,
    pub eng_b: i32,
    pub ar: i32,
    /// `167`: base weapon accuracy % modifier (`magic_attackratingenhance_p`).
    pub ar_pct: i32,
    pub speed_pct: i32,
    pub attack_speed: i32,
    pub cast_speed: i32,
    pub dmg_pct: i32,
    pub flat_dmg: i32,
    pub fire_dmg: i32,
    pub cold_dmg: i32,
    pub light_dmg: i32,
    pub poison_dmg: i32,
    pub in_phys_dmg: i32,
    pub in_cold_dmg: i32,
    pub in_fire_dmg: i32,
    pub in_light_dmg: i32,
    pub in_poison_dmg: i32,
    pub def_flat: i32,
    pub rphy: i32,
    pub rcold: i32,
    pub rlight: i32,
    pub rfire: i32,
    pub rpois: i32,
    pub steal_life_pct: i32,
    pub steal_mana_pct: i32,
    pub freeze_reduce: i32,
    pub poison_reduce: i32,
    pub stun_reduce: i32,
    pub hit_recover: i32,
    pub dmg_to_mana: i32,
    pub melee_ret: i32,
    pub melee_ret_pct: i32,
    pub range_ret_pct: i32,
    pub poison_enhance: i32,
    pub exp_pct: i32,
    pub range_ret: i32,
    pub deadly_strike: i32,
    pub all_skill: i32,
    /// `140..=144`: Kim, Mộc, Thủy, Hỏa, Thổ.
    pub series_skill: [i32; 5],
    /// `139` with `param3 > 0`: per-skill level bonus (`(skill_id, bonus)`).
    pub specific_skills: Vec<(u16, i32)>,
}

impl EquipBonuses {
    pub fn specific_skill_bonus(&self, skill_id: u16) -> i32 {
        self.specific_skills
            .iter()
            .filter(|&&(sid, _)| sid == skill_id)
            .map(|&(_, v)| v)
            .sum()
    }
}

/// Map normalized or Chinese faction name to `magic_requiremenpai` (39) ID (`0..=9`).
pub fn faction_id_from_str(faction: &str) -> Option<u8> {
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

impl CharacterStats {
    /// Wood-element (`木系`, `series = 1`) Lv 1 starter matching `NewPlayerIni02.ini`.
    pub fn new_wood(tables: &PlayerTables) -> Self {
        Self {
            series: 1,
            level: 1,
            exp: 0,
            next_exp: tables.next_exp(1),
            life: 41,
            life_max: 41,
            mana: 38,
            mana_max: 38,
            stamina: 100,
            stamina_max: 100,
            strength: 20,
            dexterity: 35,
            vitality: 20,
            energy: 25,
            attr_points: 0,
            skill_points: 0,
            walk_speed: tables.walk_speed,
            run_speed: tables.run_speed,
            move_state: MoveState::Stand,
            skills: vec![
                PlayerSkill { id: 53, level: 1 }, // 短兵物理攻击
                PlayerSkill { id: 1, level: 1 },  // 长兵物理攻击
                PlayerSkill { id: 2, level: 1 },  // 远程物理攻击
            ],
            faction: String::new(),
            camp: 0,
            cur_camp: 0,
            rank: 0,
            sex: 0,
            cash: 0,
            rev_pos: (53, 0),
            fight_state: 0,
            tasks: HashMap::new(),
            task_temps: HashMap::new(),
            event_items: HashMap::new(),
            notes: Vec::new(),
            equipped: [const { None }; EQUIP_SLOT_COUNT],
            bag: Vec::new(),
            store_box: Vec::new(),
            store_cash: 0,
            portals: 5,
            stations: Vec::new(),
            waypoints: Vec::new(),
            lead_level: 1,
            lead_exp: 0,
            equip_hp_bonus: 0,
            equip_mp_bonus: 0,
            equip_sp_bonus: 0,
            equip_ws_bonus: 0,
            equip_speed_bonus: 0,
            horse: false,
            quick_potions: jx_role::starter_quick_potions(),
            life_potion: PotionState::default(),
            mana_potion: PotionState::default(),
            stamina_potion: PotionState::default(),
            skill_states: Vec::new(),
        }
    }

    pub fn is_basic_attack(skill_id: u16) -> bool {
        matches!(skill_id, 1 | 2 | 53)
    }

    /// Authentic Kingsoft weapon code (`-1` unarmed, `detail * 100 + particular` when equipped).
    pub fn equipped_weapon_code(&self) -> i32 {
        match &self.equipped[2] {
            None => -1,
            Some(w) => (w.detail as i32) * 100 + (w.particular as i32),
        }
    }

    pub fn is_dead(&self) -> bool {
        self.life <= 0
    }

    /// KPlayer::AddLeadExp: no gain at max level or while dead. Returns true when lead EXP changed.
    pub fn add_lead_exp(&mut self, amount: i64, tables: &PlayerTables) -> bool {
        if amount <= 0 || self.lead_level >= MAX_LEAD_LEVEL || self.is_dead() {
            return false;
        }
        self.lead_exp = self.lead_exp.saturating_add(amount);
        if self.lead_exp >= tables.lead_threshold(self.lead_level) {
            self.lead_level = tables.lead_level_for(self.lead_exp).max(self.lead_level);
        }
        true
    }

    /// Protocol line `lead <level> <exp> <next_threshold>`.
    pub fn lead_line(&self, tables: &PlayerTables) -> String {
        format!(
            "lead {} {} {}\n",
            self.lead_level,
            self.lead_exp,
            tables.lead_threshold(self.lead_level)
        )
    }

    /// Record a quest journal entry (`AddNote`), keeping the latest 30 distinct entries.
    pub fn add_note(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.notes.last().is_some_and(|last| last == trimmed) {
            return;
        }
        self.notes.push(trimmed.to_string());
        if self.notes.len() > 30 {
            let drop_n = self.notes.len() - 30;
            self.notes.drain(0..drop_n);
        }
    }

    /// Original `KNpc::DeathPunish(enumDEATH_MODE_NPC_KILL)`:
    /// - EXP loss: 2% of current level's `next_exp` if `level <= 10`, else 4% (clamped to `self.exp`, never de-levels).
    /// - Money loss: loses `cash / 2`; half of the lost amount (`lost_money / 2`) drops on the ground.
    /// Returns `(lost_exp, lost_money, dropped_money)`.
    pub fn apply_npc_death_punish(&mut self) -> (i32, i32, i32) {
        let lost_exp = if self.exp > 0 {
            let pct: i64 = if self.level <= 10 { 2 } else { 4 };
            let sub = ((self.next_exp as i64) * pct / 100) as i32;
            let actual = self.exp.min(sub);
            self.exp -= actual;
            actual
        } else {
            0
        };
        let lost_money = self.cash / 2;
        let dropped_money = if lost_money > 0 {
            self.cash -= lost_money;
            lost_money / 2
        } else {
            0
        };
        (lost_exp, lost_money, dropped_money)
    }

    pub fn learn_magic(&mut self, skill_id: u16, level: i32) {
        let lv = level.max(0);
        if let Some(entry) = self.skills.iter_mut().find(|s| s.id == skill_id) {
            entry.level = entry.level.max(lv);
        } else {
            self.skills.push(PlayerSkill { id: skill_id, level: lv });
        }
    }

    pub fn del_magic(&mut self, skill_id: u16) {
        self.skills.retain(|s| s.id != skill_id);
    }

    pub fn have_magic(&self, skill_id: u16) -> i32 {
        self.skills
            .iter()
            .find(|s| s.id == skill_id)
            .map(|s| s.level)
            .unwrap_or(-1)
    }

    /// Learned level plus equipment `139` (all skills) and `140..=144` (matching series).
    /// Basic attacks stay at the learned level. Capped at `MAX_SKILLLEVEL - 1` (63).
    pub fn effective_skill_level(&self, skill_id: u16, tables: &PlayerTables) -> i32 {
        let learned = self.have_magic(skill_id);
        if learned < 1 || Self::is_basic_attack(skill_id) {
            return learned;
        }
        let eb = self.compute_equip_bonuses();
        let mut bonus = eb.all_skill.max(0) + eb.specific_skill_bonus(skill_id).max(0);
        if let Some(def) = tables.skill_def(skill_id) {
            if (0..=4).contains(&def.series) {
                bonus += eb.series_skill[def.series as usize].max(0);
            }
        }
        (learned + bonus).clamp(1, 63)
    }

    pub fn skills_with_equip_bonus(&self, tables: &PlayerTables) -> Vec<PlayerSkill> {
        self.skills
            .iter()
            .map(|s| PlayerSkill {
                id: s.id,
                level: if s.level > 0 {
                    self.effective_skill_level(s.id, tables)
                } else {
                    s.level
                },
            })
            .collect()
    }

    /// Equipment steal (`136`/`137`) plus any skill steal on this hit.
    pub fn apply_steal(&mut self, dmg: i32, skill_life_pct: i32, skill_mana_pct: i32) {
        if dmg <= 0 {
            return;
        }
        let eb = self.compute_equip_bonuses();
        let life_pct = eb.steal_life_pct + skill_life_pct.max(0);
        let mana_pct = eb.steal_mana_pct + skill_mana_pct.max(0);
        if life_pct > 0 && self.life > 0 {
            let leech = (dmg * life_pct / 100).max(1);
            self.life = (self.life + leech).min(self.life_max);
        }
        if mana_pct > 0 {
            let leech = (dmg * mana_pct / 100).max(1);
            self.mana = (self.mana + leech).min(self.mana_max);
        }
    }

    /// Count how many hidden attributes (`0..=3`) on worn `slot` are unlocked via Five Elements,
    /// or all 3 if wearing the complete Hoàng Kim set (`gold_set_id` with `gold_set_total` distinct pieces).
    pub fn equip_active_count(&self, slot: usize) -> u8 {
        let Some(item) = self.equipped.get(slot).and_then(Option::as_ref) else {
            return 0;
        };
        if item.is_broken() {
            return 0;
        }
        if item.gold_set_id > 0 && item.gold_set_total > 0 {
            let mut distinct_ids: Vec<u16> = Vec::new();
            for other in self.equipped.iter().flatten() {
                if !other.is_broken()
                    && other.gold_set_id == item.gold_set_id
                    && other.gold_id > 0
                    && !distinct_ids.contains(&other.gold_id)
                {
                    distinct_ids.push(other.gold_id);
                }
            }
            if distinct_ids.len() >= item.gold_set_total as usize {
                return 3;
            }
        }
        let mut count = u8::from(accrues(self.series, item.series));
        for &act_slot in &ACTIVATED_BY[slot] {
            if let Some(other) = self.equipped.get(act_slot).and_then(Option::as_ref) {
                if !other.is_broken() && accrues(other.series, item.series) {
                    count += 1;
                }
            }
        }
        count
    }

    pub fn compute_equip_bonuses(&self) -> EquipBonuses {
        let mut b = EquipBonuses::default();
        for (slot, item_opt) in self.equipped.iter().enumerate() {
            let Some(item) = item_opt else { continue };
            if item.is_broken() {
                continue;
            }
            let active = self.equip_active_count(slot) as usize;
            b.base_min_dmg += item.min_dmg;
            b.base_max_dmg += item.max_dmg.max(item.min_dmg);
            b.base_defense += item.defense;
            b.ar_pct += item.attack_rating_pct;
            for (idx, line) in item.magic.iter().enumerate() {
                // Even indices (0,2,4) = dòng hiện; odd indices (1,3,5) = dòng ẩn unlocked by Five Elements.
                if (idx & 1) == 1 && (idx >> 1) >= active {
                    continue;
                }
                match line.attr_id {
                    85 => b.hp += line.val,
                    88 => b.hp_regen += line.val,
                    89 => b.mp += line.val,
                    92 => b.mp_regen += line.val,
                    93 => b.sp += line.val,
                    96 => b.sp_regen += line.val,
                    97 => b.str_b += line.val,
                    98 => b.dex_b += line.val,
                    99 => b.vit_b += line.val,
                    100 => b.eng_b += line.val,
                    101 => b.rpois += line.val,
                    102 => b.rfire += line.val,
                    103 => b.rlight += line.val,
                    104 => b.rphy += line.val,
                    105 => b.rcold += line.val,
                    111 => b.speed_pct += line.val,
                    106 => b.freeze_reduce += line.val,
                    108 => b.poison_reduce += line.val,
                    110 => b.stun_reduce += line.val,
                    113 => b.hit_recover += line.val,
                    117 => b.melee_ret += line.val,
                    118 => b.melee_ret_pct += line.val,
                    120 => b.range_ret_pct += line.val,
                    134 => b.dmg_to_mana += line.val,
                    164 => b.poison_enhance += line.val,
                    176 => b.exp_pct += line.val,
                    114 => {
                        b.rphy += line.val;
                        b.rcold += line.val;
                        b.rfire += line.val;
                        b.rlight += line.val;
                        b.rpois += line.val;
                    }
                    115 => b.attack_speed += line.val,
                    116 => b.cast_speed += line.val,
                    121 => b.flat_dmg += line.val,
                    122 => b.fire_dmg += line.val,
                    123 => b.cold_dmg += line.val,
                    124 => b.light_dmg += line.val,
                    125 => b.poison_dmg += line.val,
                    168 => b.in_phys_dmg += line.val,
                    169 => b.in_cold_dmg += line.val,
                    170 => b.in_fire_dmg += line.val,
                    171 => b.in_light_dmg += line.val,
                    172 => b.in_poison_dmg += line.val,
                    126 => b.dmg_pct += line.val,
                    119 => b.range_ret += line.val,
                    136 => b.steal_life_pct += line.val,
                    137 => b.steal_mana_pct += line.val,
                    139 => {
                        if line.param3 > 0 {
                            b.specific_skills.push((line.param3 as u16, line.val));
                        } else {
                            b.all_skill += line.val;
                        }
                    }
                    140 => b.series_skill[0] += line.val,
                    141 => b.series_skill[1] += line.val,
                    142 => b.series_skill[2] += line.val,
                    143 => b.series_skill[3] += line.val,
                    144 => b.series_skill[4] += line.val,
                    146 => b.deadly_strike += line.val,
                    150 => b.def_flat += line.val,
                    166 => b.ar += line.val,
                    _ => {}
                }
            }
        }
        for s in &self.skills {
            if s.level <= 0 {
                continue;
            }
            let lv = s.level;
            match s.id {
                // Weapon masteries across all 10 sects
                3..=12 | 21 | 29 | 34 | 36 | 43 | 44 | 77 | 79 | 95 | 97 | 114 | 132 | 151 | 167 | 168 => {
                    b.dmg_pct += lv * 3;
                    b.ar += lv * 10;
                }
                // Heart / Defense / 120x Passive skills (Tâm Nhãn, Kim Chung Tráo, Dịch Cân, Băng Tâm, 120x)
                20 | 42 | 48 | 51 | 55 | 87 | 92 | 252..=254 | 708 | 709 | 711 | 714 | 717 => {
                    b.hp += lv * 15;
                    b.mp += lv * 10;
                    b.rphy += lv / 2;
                    b.rcold += lv / 2;
                    b.rfire += lv / 2;
                    b.rlight += lv / 2;
                    b.rpois += lv / 2;
                }
                // Movement passives / auras (Lưu Thủy, Thê Vân Tung, Thanh Phong Phù, Mê Ảnh Tung)
                86 | 160 | 172 | 710 => {
                    b.speed_pct += lv * 2;
                }
                _ => {}
            }
        }
        b
    }

    /// True when wielding a non-broken ranged weapon (`detail == 1`: phi tiêu, phi đao, tụ tiễn).
    pub fn has_ranged_weapon(&self) -> bool {
        self.equipped[2]
            .as_ref()
            .is_some_and(|w| !w.is_broken() && w.detail == 1)
    }

    pub fn damage_min(&self) -> i32 {
        let eb = self.compute_equip_bonuses();
        // Mirrors KPlayer::SetNpcPhysicsDamage(): ranged weapons scale with Dexterity / 5, melee & unarmed with Strength / 5.
        let scaling_stat = if self.has_ranged_weapon() {
            self.dexterity + eb.dex_b
        } else {
            self.strength + eb.str_b
        };
        let eq = ((eb.base_min_dmg + eb.flat_dmg) * (100 + eb.dmg_pct) + 50) / 100;
        scaling_stat / 5 + 1 + eq
    }

    pub fn damage_max(&self) -> i32 {
        let eb = self.compute_equip_bonuses();
        let scaling_stat = if self.has_ranged_weapon() {
            self.dexterity + eb.dex_b
        } else {
            self.strength + eb.str_b
        };
        let eq = ((eb.base_max_dmg + eb.flat_dmg) * (100 + eb.dmg_pct) + 50) / 100;
        scaling_stat / 5 + 1 + eq
    }

    /// Mirrors `KNpc::AppendSkillEffect(bIsPhysical, ..)`: equipment elemental damage (attrs 122..125)
    /// is snapshotted into the missile at cast time, and only for physical (outer) skills.
    pub fn snapshot_equip_elem_damage(&self, eval: &mut EvaluatedSkillDamage) {
        // `magic_poisonenhance_p` (164): the poison interval becomes `interval * (100 - enhance) / 100`
        // while the total poison time stays, so poison ticks more often (applies to every skill).
        let enh = self.compute_equip_bonuses().poison_enhance.clamp(0, 99);
        eval.poison_enh = enh;
        if enh > 0 && eval.poison_dmg > 0 {
            let c_old = eval.poison_interval.max(1);
            let total = (eval.poison_ticks.max(1) as u64) * c_old;
            let c_new = (c_old * (100 - enh) as u64 / 100).max(1);
            eval.poison_interval = c_new;
            eval.poison_ticks = total.div_ceil(c_new).clamp(1, 255) as u8;
        }
        if !eval.is_outer {
            // Inner (nội công) skills: only the matching-element inner line adds to the skill's
            // own elemental damage (attrs 168..172: Kim=physics, Thủy=cold, Hỏa=fire, Thổ=light, Mộc=poison).
            if eval.elem_dmg > 0 {
                let eb = self.compute_equip_bonuses();
                let add = match eval.elem {
                    None => eb.in_phys_dmg,
                    Some(SkillElement::Cold) => eb.in_cold_dmg,
                    Some(SkillElement::Fire) => eb.in_fire_dmg,
                    Some(SkillElement::Light) => eb.in_light_dmg,
                    Some(SkillElement::Poison) => eb.in_poison_dmg,
                };
                eval.elem_dmg += add.max(0);
            }
            return;
        }
        let eb = self.compute_equip_bonuses();
        eval.eq_fire = eb.fire_dmg.max(0);
        eval.eq_cold = eb.cold_dmg.max(0);
        eval.eq_light = eb.light_dmg.max(0);
        let eq_poison = eb.poison_dmg.max(0);
        // `AppendSkillEffect` mixes equipment poison into the skill's own poison attrib at cast time
        // (`MixPoisonDamage`); without a skill poison it becomes the missile's poison on its own.
        if eq_poison > 0 && eval.elem == Some(SkillElement::Poison) && eval.poison_dmg > 0 {
            let c1 = eval.poison_interval.max(1);
            let t1 = (eval.poison_ticks.max(1) as u64) * c1;
            let (d, t, c) = mix_poison(eval.poison_dmg as u64, t1, c1, eq_poison as u64, 60, 10);
            eval.poison_dmg = d.clamp(1, i32::MAX as u64) as i32;
            eval.poison_interval = c;
            eval.poison_ticks = t.div_ceil(c).clamp(1, 255) as u8;
        } else {
            eval.eq_poison = eq_poison;
        }
    }

    /// `KNpc::SetImmediatelySkillEffect`: freeze time is `time * (100 - m_CurrentFreezeTimeReducePercent) / 100`.
    pub fn freeze_frames_after_reduce(&self, frames: u64) -> u64 {
        Self::reduce_frames(frames, self.compute_equip_bonuses().freeze_reduce)
    }

    /// Poison time is `time * (100 - m_CurrentPoisonTimeReducePercent) / 100`.
    pub fn poison_frames_after_reduce(&self, frames: u64) -> u64 {
        Self::reduce_frames(frames, self.compute_equip_bonuses().poison_reduce)
    }

    /// Stun time is `time * (100 - m_CurrentStunTimeReducePercent) / 100`.
    pub fn stun_frames_after_reduce(&self, frames: u64) -> u64 {
        Self::reduce_frames(frames, self.compute_equip_bonuses().stun_reduce)
    }

    fn reduce_frames(frames: u64, pct: i32) -> u64 {
        frames * (100 - pct.clamp(0, 100)) as u64 / 100
    }

    /// `KNpc::DoHurt`: at `m_CurrentHitRecover >= 100` the hit never staggers; otherwise the chance
    /// is `50 + recover * 50 / 100` percent and the stagger lasts `hurt_frame * (100 - recover) / 100`.
    pub fn hurt_chance_pct(&self) -> i32 {
        let r = self.compute_equip_bonuses().hit_recover;
        if r >= 100 { 0 } else { 50 + r.max(0) * 50 / 100 }
    }

    pub fn hurt_frames(&self, base_hurt_frame: i32) -> i32 {
        let r = self.compute_equip_bonuses().hit_recover.clamp(0, 100);
        base_hurt_frame * (100 - r) / 100
    }

    pub fn attack_rating(&self) -> i32 {
        let eb = self.compute_equip_bonuses();
        let eff_dex = self.dexterity + eb.dex_b;
        let base = (eff_dex * 4 - 28).max(0) + eb.ar;
        if eb.ar_pct != 0 {
            (base * (100 + eb.ar_pct).max(0) / 100).max(0)
        } else {
            base
        }
    }

    pub fn defense(&self) -> i32 {
        let eb = self.compute_equip_bonuses();
        let eff_dex = self.dexterity + eb.dex_b;
        let eq_def = eb.base_defense + eb.def_flat;
        let baiguolu = if self.has_skill_state(442) { 15 } else { 0 };
        eff_dex / 4 + eq_def + baiguolu
    }

    /// Authentic `KNpc::SetStateSkillEffect` semantics:
    /// - Same `skill_id` & same `level` -> reset `remaining_frames` (no stacking of duration or potency).
    /// - Same `skill_id` & higher `level` -> replace with higher level & new duration.
    /// - Same `skill_id` & lower `level` -> keep existing higher-level state unchanged.
    /// - New `skill_id` -> insert new state.
    pub fn apply_skill_state(&mut self, skill_id: u16, level: i32, frames: i32) -> bool {
        if skill_id == 0 || level <= 0 || frames <= 0 {
            return false;
        }
        if let Some(existing) = self.skill_states.iter_mut().find(|s| s.skill_id == skill_id) {
            if existing.level == level {
                existing.remaining_frames = frames;
                return true;
            } else if existing.level < level {
                existing.level = level;
                existing.remaining_frames = frames;
                return true;
            }
            return false;
        }
        self.skill_states.push(SkillStateEntry {
            skill_id,
            level,
            remaining_frames: frames,
        });
        true
    }

    /// Tick all active timed skill states by 1 server frame (18 FPS).
    /// Returns `true` if any state expired on this tick.
    pub fn tick_skill_states(&mut self) -> bool {
        if self.skill_states.is_empty() {
            return false;
        }
        let before = self.skill_states.len();
        for s in &mut self.skill_states {
            s.remaining_frames -= 1;
        }
        self.skill_states.retain(|s| s.remaining_frames > 0);
        self.skill_states.len() != before
    }

    pub fn has_skill_state(&self, skill_id: u16) -> bool {
        self.skill_states
            .iter()
            .any(|s| s.skill_id == skill_id && s.remaining_frames > 0)
    }

    /// Total character Lucky (`m_CurrentLucky`, capped at 100):
    /// base task/equipment lucky + 10 when skill 441 (Thiên Sơn Bảo Lộ) is active.
    pub fn lucky(&self) -> i32 {
        let base = self.tasks.get(&9991).copied().unwrap_or(0);
        let state_bonus = if self.has_skill_state(441) { 10 } else { 0 };
        (base + state_bonus).clamp(0, 100)
    }

    /// EXP multiplier from active skill states (2x when skill 440 Tiên Thảo Lộ is active).
    pub fn exp_multiplier(&self) -> i32 {
        if self.has_skill_state(440) { 2 } else { 1 }
    }

    /// SHXT extension attr `176` (G only): `+%` experience from kills. No Minh Phụng counterpart.
    pub fn exp_bonus_pct(&self) -> i32 {
        self.compute_equip_bonuses().exp_pct.max(0)
    }

    pub fn resistances(&self, tables: &PlayerTables) -> (i32, i32, i32, i32, i32) {
        let g = &tables.series[(self.series as usize).min(4)];
        let eb = self.compute_equip_bonuses();
        (
            (g.physics_res + eb.rphy).clamp(-100, 75),
            (g.cold_res + eb.rcold).clamp(-100, 75),
            (g.light_res + eb.rlight).clamp(-100, 75),
            (g.fire_res + eb.rfire).clamp(-100, 75),
            (g.poison_res + eb.rpois).clamp(-100, 75),
        )
    }

    pub fn recalc_equip_bonuses(&mut self, tables: &PlayerTables) {
        let g = &tables.series[(self.series as usize).min(4)];
        let eb = self.compute_equip_bonuses();
        let new_hp = eb.hp + eb.vit_b * g.life_per_vitality;
        let new_mp = eb.mp + eb.eng_b * g.mana_per_energy;
        let new_sp = eb.sp + eb.vit_b * g.stamina_per_vitality;
        let new_ws = if eb.speed_pct > 0 {
            (tables.walk_speed * eb.speed_pct / 100).max(1)
        } else {
            0
        };
        let new_rs = if eb.speed_pct > 0 {
            (tables.run_speed * eb.speed_pct / 100).max(1)
        } else {
            0
        };

        self.life_max = (self.life_max - self.equip_hp_bonus + new_hp).max(1);
        self.mana_max = (self.mana_max - self.equip_mp_bonus + new_mp).max(1);
        self.stamina_max = (self.stamina_max - self.equip_sp_bonus + new_sp).max(1);
        self.walk_speed = (self.walk_speed - self.equip_ws_bonus + new_ws).max(1);
        self.run_speed = (self.run_speed - self.equip_speed_bonus + new_rs).max(1);
        self.life = self.life.min(self.life_max);
        self.mana = self.mana.min(self.mana_max);
        self.stamina = self.stamina.min(self.stamina_max);

        self.equip_hp_bonus = new_hp;
        self.equip_mp_bonus = new_mp;
        self.equip_sp_bonus = new_sp;
        self.equip_ws_bonus = new_ws;
        self.equip_speed_bonus = new_rs;
    }

    /// Abrade worn equipment matching original `KItemSet.cpp` (`Attack`: Weapon 1/256;
    /// `Defend`: Head/Body/Belt/Cuff/Foot 1/64). Returns `(changed, notices)`.
    pub fn abrade_equipped(&mut self, kind: AbradeKind, seed: u64) -> (bool, Vec<String>) {
        let slots: &[(usize, u64)] = match kind {
            AbradeKind::Attack => &[(2, 256)],
            AbradeKind::Defend => &[(0, 64), (3, 64), (4, 64), (5, 64), (9, 64)],
        };
        let mut changed = false;
        let mut notices = Vec::new();
        for &(slot, range) in slots {
            let Some(item) = self.equipped.get_mut(slot).and_then(Option::as_mut) else {
                continue;
            };
            if item.max_durability <= 0 || item.durability <= 0 || item.is_indestructible() {
                continue;
            }
            let roll = abrade_hash(seed ^ ((slot as u64).wrapping_add(1).wrapping_mul(0x517C_C1B7)));
            if roll % range == 0 {
                item.durability = (item.durability - 1).max(0);
                changed = true;
                if item.durability == 0 {
                    notices.push(format!(
                        "Trang bị [{}] đã hỏng (độ bền 0/{})!",
                        item.name, item.max_durability
                    ));
                } else if item.durability <= 3 {
                    notices.push(format!(
                        "Trang bị [{}] sắp hỏng (độ bền {}/{})!",
                        item.name, item.durability, item.max_durability
                    ));
                }
            }
        }
        (changed, notices)
    }

    pub fn ensure_grids_placed(&mut self) {
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        grid_ensure_all_placed(&mut self.store_box, STORE_BOX_TABS, STORE_BOX_GRID_W, STORE_BOX_GRID_H);
    }

    fn find_stack_target(items: &[ItemInstance], tab: u8, gx: u8, gy: u8, exclude_uid: Option<u32>, src: &ItemInstance) -> Option<usize> {
        if !src.is_stackable() {
            return None;
        }
        items.iter().position(|dst| {
            exclude_uid != Some(dst.uid)
                && dst.grid_tab == tab
                && dst.grid_x != u8::MAX
                && dst.grid_y != u8::MAX
                && gx >= dst.grid_x
                && gx < dst.grid_x.saturating_add(dst.width.max(1))
                && gy >= dst.grid_y
                && gy < dst.grid_y.saturating_add(dst.height.max(1))
                && dst.can_stack_with(src)
                && dst.count < POTION_MAX_STACK
        })
    }

    fn set_place(items: &mut [ItemInstance], uid: u32, (tab, gx, gy): (u8, u8, u8)) {
        if let Some(it) = items.iter_mut().find(|i| i.uid == uid) {
            (it.grid_tab, it.grid_x, it.grid_y) = (tab, gx, gy);
        }
    }

    /// Moves item `uid` from one room to a place in the other, and the item that was there back.
    fn exchange_between(
        source: &mut Vec<ItemInstance>,
        target: &mut Vec<ItemInstance>,
        uid: u32,
        to: (u8, u8, u8),
        (other, back): (u32, (u8, u8, u8)),
    ) {
        let (Some(i), Some(j)) =
            (source.iter().position(|it| it.uid == uid), target.iter().position(|it| it.uid == other))
        else {
            return;
        };
        std::mem::swap(&mut source[i], &mut target[j]);
        Self::set_place(source, other, back);
        Self::set_place(target, uid, to);
    }

    pub fn add_to_bag(&mut self, mut item: ItemInstance) -> Result<(u8, u8, u8), ItemInstance> {
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        if item.is_stackable() && item.count > 0 {
            let mut last_pos = None;
            for existing in &mut self.bag {
                if item.count == 0 {
                    break;
                }
                if existing.can_stack_with(&item) && existing.count < POTION_MAX_STACK {
                    let add = (POTION_MAX_STACK - existing.count).min(item.count);
                    existing.count += add;
                    item.count -= add;
                    last_pos = Some((existing.grid_tab, existing.grid_x, existing.grid_y));
                }
            }
            if item.count == 0 {
                return Ok(last_pos.unwrap_or((0, 0, 0)));
            }
        }
        let (w, h) = item.dims();
        let pref_tab = (item.grid_tab < BAG_TABS).then_some(item.grid_tab);
        let Some((tab, gx, gy)) = grid_find_first_fit(&self.bag, BAG_TABS, pref_tab, BAG_GRID_W, BAG_GRID_H, w, h, None)
        else {
            return Err(item);
        };
        item.grid_tab = tab;
        item.grid_x = gx;
        item.grid_y = gy;
        self.bag.push(item);
        Ok((tab, gx, gy))
    }

    /// Returns the item that made room, if there was one.
    pub fn move_in_bag(&mut self, uid: u32, tab: u8, gx: u8, gy: u8) -> Result<Option<u32>, &'static str> {
        if tab >= BAG_TABS {
            return Err("invalid_tab");
        }
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        let idx = self.bag.iter().position(|i| i.uid == uid).ok_or("no_item")?;
        if let Some(dst_idx) = Self::find_stack_target(&self.bag, tab, gx, gy, Some(uid), &self.bag[idx]) {
            let space = POTION_MAX_STACK.saturating_sub(self.bag[dst_idx].count);
            let transfer = space.min(self.bag[idx].count);
            self.bag[dst_idx].count += transfer;
            self.bag[idx].count -= transfer;
            if self.bag[idx].count == 0 {
                self.bag.remove(idx);
            }
            return Ok(None);
        }
        let (w, h) = self.bag[idx].dims();
        if !grid_can_place(&self.bag, tab, BAG_GRID_W, BAG_GRID_H, gx as usize, gy as usize, w, h, Some(uid)) {
            let (other, back) =
                plan_exchange(&self.bag, BAG_TABS, None, uid, (tab, gx, gy), BAG_GRID_W, BAG_GRID_H).ok_or("no_space")?;
            Self::set_place(&mut self.bag, uid, (tab, gx, gy));
            Self::set_place(&mut self.bag, other, back);
            return Ok(Some(other));
        }
        self.bag[idx].grid_tab = tab;
        self.bag[idx].grid_x = gx;
        self.bag[idx].grid_y = gy;
        Ok(None)
    }

    pub fn split_in_bag(
        &mut self,
        uid: u32,
        split_qty: u16,
        next_uid: &mut impl FnMut() -> u32,
    ) -> Result<u32, &'static str> {
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        let idx = self.bag.iter().position(|i| i.uid == uid).ok_or("no_item")?;
        if !self.bag[idx].is_stackable() {
            return Err("not_stackable");
        }
        let cur = self.bag[idx].count;
        if cur <= 1 || split_qty == 0 || split_qty >= cur {
            return Err("bad_qty");
        }
        let (w, h) = self.bag[idx].dims();
        let pref_tab = Some(self.bag[idx].grid_tab);
        let Some((tab, gx, gy)) = grid_find_first_fit(&self.bag, BAG_TABS, pref_tab, BAG_GRID_W, BAG_GRID_H, w, h, None)
        else {
            return Err("bag_full");
        };
        self.bag[idx].count -= split_qty;
        let mut split_item = self.bag[idx].clone();
        let new_uid = next_uid();
        split_item.uid = new_uid;
        split_item.count = split_qty;
        split_item.grid_tab = tab;
        split_item.grid_x = gx;
        split_item.grid_y = gy;
        self.bag.push(split_item);
        Ok(new_uid)
    }

    /// Returns the name of the item, and the item that came back in exchange.
    pub fn put_in_store_box(
        &mut self,
        uid: u32,
        target: Option<(u8, u8, u8)>,
    ) -> Result<(String, Option<u32>), &'static str> {
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        grid_ensure_all_placed(&mut self.store_box, STORE_BOX_TABS, STORE_BOX_GRID_W, STORE_BOX_GRID_H);
        let pos = self.bag.iter().position(|i| i.uid == uid).ok_or("no_item")?;
        let name = self.bag[pos].name.clone();
        if let Some((ttab, tx, ty)) = target {
            if ttab >= STORE_BOX_TABS {
                return Err("invalid_tab");
            }
            if let Some(dst_idx) = Self::find_stack_target(&self.store_box, ttab, tx, ty, None, &self.bag[pos]) {
                let space = POTION_MAX_STACK.saturating_sub(self.store_box[dst_idx].count);
                let transfer = space.min(self.bag[pos].count);
                self.store_box[dst_idx].count += transfer;
                self.bag[pos].count -= transfer;
                if self.bag[pos].count == 0 {
                    self.bag.remove(pos);
                }
                return Ok((name, None));
            }
        } else if self.bag[pos].is_stackable() {
            for dst in &mut self.store_box {
                if self.bag[pos].count == 0 {
                    break;
                }
                if dst.can_stack_with(&self.bag[pos]) && dst.count < POTION_MAX_STACK {
                    let add = (POTION_MAX_STACK - dst.count).min(self.bag[pos].count);
                    dst.count += add;
                    self.bag[pos].count -= add;
                }
            }
            if self.bag[pos].count == 0 {
                self.bag.remove(pos);
                return Ok((name, None));
            }
        }
        let (w, h) = self.bag[pos].dims();
        let (tab, gx, gy) = match target {
            Some((ttab, tx, ty)) => {
                if !grid_can_place(
                    &self.store_box,
                    ttab,
                    STORE_BOX_GRID_W,
                    STORE_BOX_GRID_H,
                    tx as usize,
                    ty as usize,
                    w,
                    h,
                    None,
                ) {
                    let exchange =
                        plan_exchange(&self.bag, BAG_TABS, Some(&self.store_box), uid, (ttab, tx, ty), BAG_GRID_W, BAG_GRID_H)
                            .ok_or("box_no_space")?;
                    Self::exchange_between(&mut self.bag, &mut self.store_box, uid, (ttab, tx, ty), exchange);
                    return Ok((name, Some(exchange.0)));
                }
                (ttab, tx, ty)
            }
            None => grid_find_first_fit(
                &self.store_box,
                STORE_BOX_TABS,
                None,
                STORE_BOX_GRID_W,
                STORE_BOX_GRID_H,
                w,
                h,
                None,
            )
            .ok_or("box_full")?,
        };
        let mut item = self.bag.remove(pos);
        item.grid_tab = tab;
        item.grid_x = gx;
        item.grid_y = gy;
        self.store_box.push(item);
        Ok((name, None))
    }

    /// Returns the name of the item, and the item that came back in exchange.
    pub fn take_from_store_box(
        &mut self,
        uid: u32,
        target: Option<(u8, u8, u8)>,
    ) -> Result<(String, Option<u32>), &'static str> {
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        grid_ensure_all_placed(&mut self.store_box, STORE_BOX_TABS, STORE_BOX_GRID_W, STORE_BOX_GRID_H);
        let pos = self.store_box.iter().position(|i| i.uid == uid).ok_or("no_item")?;
        let name = self.store_box[pos].name.clone();
        if let Some((ttab, tx, ty)) = target {
            if ttab >= BAG_TABS {
                return Err("invalid_tab");
            }
            if let Some(dst_idx) = Self::find_stack_target(&self.bag, ttab, tx, ty, None, &self.store_box[pos]) {
                let space = POTION_MAX_STACK.saturating_sub(self.bag[dst_idx].count);
                let transfer = space.min(self.store_box[pos].count);
                self.bag[dst_idx].count += transfer;
                self.store_box[pos].count -= transfer;
                if self.store_box[pos].count == 0 {
                    self.store_box.remove(pos);
                }
                return Ok((name, None));
            }
        } else if self.store_box[pos].is_stackable() {
            for dst in &mut self.bag {
                if self.store_box[pos].count == 0 {
                    break;
                }
                if dst.can_stack_with(&self.store_box[pos]) && dst.count < POTION_MAX_STACK {
                    let add = (POTION_MAX_STACK - dst.count).min(self.store_box[pos].count);
                    dst.count += add;
                    self.store_box[pos].count -= add;
                }
            }
            if self.store_box[pos].count == 0 {
                self.store_box.remove(pos);
                return Ok((name, None));
            }
        }
        let (w, h) = self.store_box[pos].dims();
        let (tab, gx, gy) = match target {
            Some((ttab, tx, ty)) => {
                if !grid_can_place(
                    &self.bag,
                    ttab,
                    BAG_GRID_W,
                    BAG_GRID_H,
                    tx as usize,
                    ty as usize,
                    w,
                    h,
                    None,
                ) {
                    let exchange =
                        plan_exchange(&self.store_box, STORE_BOX_TABS, Some(&self.bag), uid, (ttab, tx, ty), STORE_BOX_GRID_W, STORE_BOX_GRID_H)
                            .ok_or("bag_no_space")?;
                    Self::exchange_between(&mut self.store_box, &mut self.bag, uid, (ttab, tx, ty), exchange);
                    return Ok((name, Some(exchange.0)));
                }
                (ttab, tx, ty)
            }
            None => grid_find_first_fit(
                &self.bag,
                BAG_TABS,
                None,
                BAG_GRID_W,
                BAG_GRID_H,
                w,
                h,
                None,
            )
            .ok_or("bag_full")?,
        };
        let mut item = self.store_box.remove(pos);
        item.grid_tab = tab;
        item.grid_x = gx;
        item.grid_y = gy;
        self.bag.push(item);
        Ok((name, None))
    }

    /// Returns the item that made room, if there was one.
    pub fn move_in_store_box(&mut self, uid: u32, tab: u8, gx: u8, gy: u8) -> Result<Option<u32>, &'static str> {
        if tab >= STORE_BOX_TABS {
            return Err("invalid_tab");
        }
        grid_ensure_all_placed(&mut self.store_box, STORE_BOX_TABS, STORE_BOX_GRID_W, STORE_BOX_GRID_H);
        let idx = self.store_box.iter().position(|i| i.uid == uid).ok_or("no_item")?;
        if let Some(dst_idx) = Self::find_stack_target(&self.store_box, tab, gx, gy, Some(uid), &self.store_box[idx]) {
            let space = POTION_MAX_STACK.saturating_sub(self.store_box[dst_idx].count);
            let transfer = space.min(self.store_box[idx].count);
            self.store_box[dst_idx].count += transfer;
            self.store_box[idx].count -= transfer;
            if self.store_box[idx].count == 0 {
                self.store_box.remove(idx);
            }
            return Ok(None);
        }
        let (w, h) = self.store_box[idx].dims();
        if !grid_can_place(
            &self.store_box,
            tab,
            STORE_BOX_GRID_W,
            STORE_BOX_GRID_H,
            gx as usize,
            gy as usize,
            w,
            h,
            Some(uid),
        ) {
            let (other, back) =
                plan_exchange(&self.store_box, STORE_BOX_TABS, None, uid, (tab, gx, gy), STORE_BOX_GRID_W, STORE_BOX_GRID_H).ok_or("box_no_space")?;
            Self::set_place(&mut self.store_box, uid, (tab, gx, gy));
            Self::set_place(&mut self.store_box, other, back);
            return Ok(Some(other));
        }
        self.store_box[idx].grid_tab = tab;
        self.store_box[idx].grid_x = gx;
        self.store_box[idx].grid_y = gy;
        Ok(None)
    }

    pub fn split_in_store_box(
        &mut self,
        uid: u32,
        split_qty: u16,
        next_uid: &mut impl FnMut() -> u32,
    ) -> Result<u32, &'static str> {
        grid_ensure_all_placed(&mut self.store_box, STORE_BOX_TABS, STORE_BOX_GRID_W, STORE_BOX_GRID_H);
        let idx = self.store_box.iter().position(|i| i.uid == uid).ok_or("no_item")?;
        if !self.store_box[idx].is_stackable() {
            return Err("not_stackable");
        }
        let cur = self.store_box[idx].count;
        if cur <= 1 || split_qty == 0 || split_qty >= cur {
            return Err("bad_qty");
        }
        let (w, h) = self.store_box[idx].dims();
        let pref_tab = Some(self.store_box[idx].grid_tab);
        let Some((tab, gx, gy)) = grid_find_first_fit(
            &self.store_box,
            STORE_BOX_TABS,
            pref_tab,
            STORE_BOX_GRID_W,
            STORE_BOX_GRID_H,
            w,
            h,
            None,
        ) else {
            return Err("box_full");
        };
        self.store_box[idx].count -= split_qty;
        let mut split_item = self.store_box[idx].clone();
        let new_uid = next_uid();
        split_item.uid = new_uid;
        split_item.count = split_qty;
        split_item.grid_tab = tab;
        split_item.grid_x = gx;
        split_item.grid_y = gy;
        self.store_box.push(split_item);
        Ok(new_uid)
    }

    pub fn equip_from_bag(&mut self, uid: u32, tables: &PlayerTables) -> Result<String, &'static str> {
        self.equip_from_bag_slot(uid, None, tables)
    }

    pub fn equip_from_bag_slot(
        &mut self,
        uid: u32,
        target_slot: Option<usize>,
        tables: &PlayerTables,
    ) -> Result<String, &'static str> {
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        let idx = self
            .bag
            .iter()
            .position(|i| i.uid == uid)
            .ok_or("no_item")?;
        let item = &self.bag[idx];
        if item.genre == ITEM_GENRE_MEDICINE {
            return Err("is_medicine");
        }
        if item.genre != ITEM_GENRE_EQUIP {
            return Err("not_equip");
        }
        if self.level < item.req_level {
            return Err("req_level");
        }
        if let Some(req_sex) = item.req_sex {
            if self.sex != req_sex as i32 {
                return Err("req_sex");
            }
        }
        if let Some(req_fac) = item.req_faction {
            if faction_id_from_str(&self.faction) != Some(req_fac) {
                return Err("req_faction");
            }
        }
        if item.req_str > 0 || item.req_dex > 0 {
            let eb = self.compute_equip_bonuses();
            if item.req_str > 0 && self.strength + eb.str_b < item.req_str {
                return Err("req_str");
            }
            if item.req_dex > 0 && self.dexterity + eb.dex_b < item.req_dex {
                return Err("req_dex");
            }
        }
        let slots = equip_slots_for_detail(item.detail);
        let slot = if let Some(req_slot) = target_slot {
            if !slots.contains(&req_slot) {
                return Err("wrong_slot");
            }
            req_slot
        } else {
            *slots
                .iter()
                .find(|&&s| self.equipped[s].is_none())
                .or_else(|| slots.first())
                .ok_or("invalid_slot")?
        };

        // Check if swapping out an existing worn item will fit in the bag after removing `uid`.
        let swap_pos = if let Some(old_item) = &self.equipped[slot] {
            let (ow, oh) = old_item.dims();
            let pref = (item.grid_tab, item.grid_x, item.grid_y);
            if pref.1 != u8::MAX
                && pref.2 != u8::MAX
                && grid_can_place(
                    &self.bag,
                    pref.0,
                    BAG_GRID_W,
                    BAG_GRID_H,
                    pref.1 as usize,
                    pref.2 as usize,
                    ow,
                    oh,
                    Some(uid),
                )
            {
                Some(pref)
            } else {
                Some(
                    grid_find_first_fit(
                        &self.bag,
                        BAG_TABS,
                        Some(item.grid_tab),
                        BAG_GRID_W,
                        BAG_GRID_H,
                        ow,
                        oh,
                        Some(uid),
                    )
                    .ok_or("bag_full")?,
                )
            }
        } else {
            None
        };

        let mut new_item = self.bag.remove(idx);
        new_item.grid_x = u8::MAX;
        new_item.grid_y = u8::MAX;
        new_item.grid_tab = 0;
        let name = new_item.name.clone();
        if let Some(mut old_item) = self.equipped[slot].replace(new_item) {
            let (tab, gx, gy) = swap_pos.unwrap_or((0, 0, 0));
            old_item.grid_tab = tab;
            old_item.grid_x = gx;
            old_item.grid_y = gy;
            self.bag.insert(idx, old_item);
        }
        self.recalc_equip_bonuses(tables);
        Ok(name)
    }

    pub fn equip_from_store_box(
        &mut self,
        uid: u32,
        target_slot: Option<usize>,
        tables: &PlayerTables,
    ) -> Result<String, &'static str> {
        grid_ensure_all_placed(&mut self.store_box, STORE_BOX_TABS, STORE_BOX_GRID_W, STORE_BOX_GRID_H);
        let idx = self
            .store_box
            .iter()
            .position(|i| i.uid == uid)
            .ok_or("no_item")?;
        let item = &self.store_box[idx];
        if item.genre == ITEM_GENRE_MEDICINE {
            return Err("is_medicine");
        }
        if item.genre != ITEM_GENRE_EQUIP {
            return Err("not_equip");
        }
        if self.level < item.req_level {
            return Err("req_level");
        }
        if let Some(req_sex) = item.req_sex {
            if self.sex != req_sex as i32 {
                return Err("req_sex");
            }
        }
        if let Some(req_fac) = item.req_faction {
            if faction_id_from_str(&self.faction) != Some(req_fac) {
                return Err("req_faction");
            }
        }
        if item.req_str > 0 || item.req_dex > 0 {
            let eb = self.compute_equip_bonuses();
            if item.req_str > 0 && self.strength + eb.str_b < item.req_str {
                return Err("req_str");
            }
            if item.req_dex > 0 && self.dexterity + eb.dex_b < item.req_dex {
                return Err("req_dex");
            }
        }
        let slots = equip_slots_for_detail(item.detail);
        let slot = if let Some(req_slot) = target_slot {
            if !slots.contains(&req_slot) {
                return Err("wrong_slot");
            }
            req_slot
        } else {
            *slots
                .iter()
                .find(|&&s| self.equipped[s].is_none())
                .or_else(|| slots.first())
                .ok_or("invalid_slot")?
        };

        let swap_pos = if let Some(old_item) = &self.equipped[slot] {
            let (ow, oh) = old_item.dims();
            let pref = (item.grid_tab, item.grid_x, item.grid_y);
            if pref.1 != u8::MAX
                && pref.2 != u8::MAX
                && grid_can_place(
                    &self.store_box,
                    pref.0,
                    STORE_BOX_GRID_W,
                    STORE_BOX_GRID_H,
                    pref.1 as usize,
                    pref.2 as usize,
                    ow,
                    oh,
                    Some(uid),
                )
            {
                Some(pref)
            } else {
                Some(
                    grid_find_first_fit(
                        &self.store_box,
                        STORE_BOX_TABS,
                        Some(item.grid_tab),
                        STORE_BOX_GRID_W,
                        STORE_BOX_GRID_H,
                        ow,
                        oh,
                        Some(uid),
                    )
                    .ok_or("box_full")?,
                )
            }
        } else {
            None
        };

        let mut new_item = self.store_box.remove(idx);
        new_item.grid_x = u8::MAX;
        new_item.grid_y = u8::MAX;
        new_item.grid_tab = 0;
        let name = new_item.name.clone();
        if let Some(mut old_item) = self.equipped[slot].replace(new_item) {
            let (tab, gx, gy) = swap_pos.unwrap_or((0, 0, 0));
            old_item.grid_tab = tab;
            old_item.grid_x = gx;
            old_item.grid_y = gy;
            self.store_box.insert(idx, old_item);
        }
        self.recalc_equip_bonuses(tables);
        Ok(name)
    }

    pub fn unequip_slot(&mut self, slot: usize, tables: &PlayerTables) -> Result<String, &'static str> {
        if slot >= EQUIP_SLOT_COUNT {
            return Err("invalid_slot");
        }
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        let Some(ref worn) = self.equipped[slot] else {
            return Err("empty_slot");
        };
        let (w, h) = worn.dims();
        let Some((tab, gx, gy)) = grid_find_first_fit(&self.bag, BAG_TABS, None, BAG_GRID_W, BAG_GRID_H, w, h, None)
        else {
            return Err("bag_full");
        };
        let mut item = self.equipped[slot].take().unwrap();
        if slot == 10 {
            self.horse = false;
        }
        let name = item.name.clone();
        item.grid_tab = tab;
        item.grid_x = gx;
        item.grid_y = gy;
        self.bag.push(item);
        self.recalc_equip_bonuses(tables);
        Ok(name)
    }

    pub fn remove_from_bag(&mut self, uid: u32) -> Option<ItemInstance> {
        let idx = self.bag.iter().position(|i| i.uid == uid)?;
        Some(self.bag.remove(idx))
    }

    pub fn clear_potion_states(&mut self) {
        self.life_potion.clear();
        self.mana_potion.clear();
        self.stamina_potion.clear();
    }

    /// Runs every server frame (18 FPS), applying `m_LifeState`/`m_ManaState` ticks every `GAME_UPDATE_TIME` (10) frames.
    pub fn tick_potions(&mut self) -> bool {
        if self.is_dead() {
            let had = self.life_potion.remaining_frames > 0
                || self.mana_potion.remaining_frames > 0
                || self.stamina_potion.remaining_frames > 0;
            self.clear_potion_states();
            return had;
        }
        let mut changed = false;
        let (hp_heal, hp_end) = self.life_potion.tick_frame();
        if hp_heal > 0 && self.life < self.life_max {
            self.life = (self.life + hp_heal).min(self.life_max);
            changed = true;
        } else if hp_end {
            changed = true;
        }
        let (mp_heal, mp_end) = self.mana_potion.tick_frame();
        if mp_heal > 0 && self.mana < self.mana_max {
            self.mana = (self.mana + mp_heal).min(self.mana_max);
            changed = true;
        } else if mp_end {
            changed = true;
        }
        let (sp_heal, sp_end) = self.stamina_potion.tick_frame();
        if sp_heal > 0 && self.stamina < self.stamina_max {
            self.stamina = (self.stamina + sp_heal).min(self.stamina_max);
            changed = true;
        } else if sp_end {
            changed = true;
        }
        changed
    }

    pub fn potion_count(&self, detail: u8, level: i32) -> i32 {
        self.bag
            .iter()
            .filter(|i| i.genre == ITEM_GENRE_MEDICINE && i.detail == detail as u16 && i.level == level)
            .map(|i| i.count as i32)
            .sum()
    }

    pub fn bag_genre_count(&self, genre: u8) -> i32 {
        self.bag
            .iter()
            .filter(|i| i.genre == genre)
            .map(|i| i.count as i32)
            .sum()
    }

    pub fn consume_bag_genre(&mut self, genre: u8) -> bool {
        let Some((idx, _)) = self
            .bag
            .iter()
            .enumerate()
            .filter(|(_, i)| i.genre == genre && i.count > 0)
            .min_by_key(|(_, i)| i.count)
        else {
            return false;
        };
        if self.bag[idx].count <= 1 {
            self.bag.remove(idx);
        } else {
            self.bag[idx].count -= 1;
        }
        true
    }

    pub fn quick_potion_count(&self, slot_idx: usize) -> i32 {
        self.quick_potions
            .get(slot_idx)
            .and_then(|o| *o)
            .map(|q| match q.genre {
                ITEM_GENRE_MEDICINE => self.potion_count(q.detail, q.level),
                ITEM_GENRE_TOWNPORTAL => self.bag_genre_count(ITEM_GENRE_TOWNPORTAL),
                _ => 0,
            })
            .unwrap_or(0)
    }

    pub fn add_potion<'a>(
        &mut self,
        catalog: &'a ItemCatalog,
        detail: u8,
        level: i32,
        qty: u16,
        next_uid: &mut impl FnMut() -> u32,
    ) -> Result<&'a PotionTemplate, &'static str> {
        let tpl = catalog.potion(detail, level).ok_or("no_potion")?;
        if qty == 0 {
            return Err("bad_qty");
        }
        let existing_space: usize = self
            .bag
            .iter()
            .filter(|i| i.genre == ITEM_GENRE_MEDICINE && i.detail == detail as u16 && i.level == level)
            .map(|i| POTION_MAX_STACK.saturating_sub(i.count) as usize)
            .sum();
        grid_ensure_all_placed(&mut self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        let free_slots = grid_free_cells(&self.bag, BAG_TABS, BAG_GRID_W, BAG_GRID_H);
        if existing_space + free_slots * (POTION_MAX_STACK as usize) < qty as usize {
            return Err("bag_full");
        }

        let mut rem = qty;
        for it in &mut self.bag {
            if rem == 0 {
                break;
            }
            if it.genre == ITEM_GENRE_MEDICINE
                && it.detail == detail as u16
                && it.level == level
                && it.count < POTION_MAX_STACK
            {
                let add = (POTION_MAX_STACK - it.count).min(rem);
                it.count += add;
                rem -= add;
            }
        }
        while rem > 0 {
            let chunk = rem.min(POTION_MAX_STACK);
            if let Some(stack) = catalog.make_potion(next_uid(), detail, level, chunk) {
                if self.add_to_bag(stack).is_err() {
                    return Err("bag_full");
                }
            }
            rem -= chunk;
        }
        if detail <= 2 {
            let slot_idx = detail as usize;
            if self.quick_potions[slot_idx].is_none() || self.quick_potion_count(slot_idx) == 0 {
                self.quick_potions[slot_idx] = Some(QuickPotionRef { genre: ITEM_GENRE_MEDICINE, detail, level });
            }
        }
        Ok(tpl)
    }

    pub fn consume_potion(&mut self, detail: u8, level: i32) -> bool {
        let Some((idx, _)) = self
            .bag
            .iter()
            .enumerate()
            .filter(|(_, i)| {
                i.genre == ITEM_GENRE_MEDICINE
                    && i.detail == detail as u16
                    && i.level == level
                    && i.count > 0
            })
            .min_by_key(|(_, i)| i.count)
        else {
            return false;
        };
        self.bag[idx].count -= 1;
        if self.bag[idx].count == 0 {
            self.bag.remove(idx);
        }
        true
    }

    pub fn apply_potion_template(&mut self, tpl: &PotionTemplate) -> Result<(), &'static str> {
        if self.is_dead() {
            return Err("player_dead");
        }
        for eff in &tpl.effects {
            match eff.attr_id {
                153 => self.life_potion.apply(eff.rate, eff.frames),
                154 => self.mana_potion.apply(eff.rate, eff.frames),
                95 => self.stamina_potion.apply(eff.rate, eff.frames),
                109 => {}
                _ => {}
            }
        }
        if self.move_state == MoveState::Sit {
            self.move_state = MoveState::Stand;
        }
        Ok(())
    }

    pub fn inv_lines(&self) -> String {
        let mut out = String::new();
        for (slot, item_opt) in self.equipped.iter().enumerate() {
            if let Some(item) = item_opt {
                let act = self.equip_active_count(slot);
                out.push_str(&format!("eq {slot} {}\n", item.protocol_fields(act)));
            }
        }
        for (idx, item) in self.bag.iter().enumerate() {
            out.push_str(&format!("bag {idx} {}\n", item.protocol_fields(0)));
        }
        out.push_str("inv_end\n");
        out
    }

    /// Runs every `GAME_UPDATE_TIME = 10` ticks (10/18s = 0.556s):
    /// Running outside safe zones (`fight_state != 0`) drains 3 stamina (forcing Walk at 0);
    /// inside safe zones / towns (`fight_state == 0`), running does NOT drain stamina and recovers +1.
    /// Walking recovers +1, standing/sitting recover +2.
    /// When sitting (`do_sit` in `KNpc::ProcessState`), recovers 0.3% max HP & MP (min 1) per tick.
    pub fn tick_update(&mut self) {
        if self.is_dead() {
            self.move_state = MoveState::Stand;
            return;
        }
        match self.move_state {
            MoveState::Run => {
                if self.fight_state == 0 {
                    self.stamina = (self.stamina + 1).min(self.stamina_max);
                } else {
                    self.stamina = (self.stamina - 3).max(0);
                    if self.stamina == 0 {
                        self.move_state = MoveState::Walk;
                    }
                }
            }
            MoveState::Walk => {
                self.stamina = (self.stamina + 1).min(self.stamina_max);
            }
            MoveState::Stand => {
                self.stamina = (self.stamina + 2).min(self.stamina_max);
            }
            MoveState::Sit => {
                self.stamina = (self.stamina + 2).min(self.stamina_max);
                if self.life > 0 && self.life < self.life_max {
                    let add = (self.life_max * 3 / 1000).max(1);
                    self.life = (self.life + add).min(self.life_max);
                }
                if self.mana < self.mana_max {
                    let add = (self.mana_max * 3 / 1000).max(1);
                    self.mana = (self.mana + add).min(self.mana_max);
                }
            }
        }
    }

    /// Runs every 20 ticks (~1.11s): recovers mana naturally, and recovers HP only when out of combat.
    pub fn tick_regen(&mut self, in_combat: bool) -> bool {
        if self.is_dead() {
            return false;
        }
        let eb = self.compute_equip_bonuses();
        let mut changed = false;
        if !in_combat && self.life > 0 && self.life < self.life_max {
            self.life = (self.life + 1 + eb.hp_regen.max(0)).min(self.life_max);
            changed = true;
        }
        if self.mana < self.mana_max {
            self.mana = (self.mana + 1 + eb.mp_regen.max(0)).min(self.mana_max);
            changed = true;
        }
        if eb.sp_regen > 0 && self.stamina < self.stamina_max && self.move_state != MoveState::Run {
            self.stamina = (self.stamina + eb.sp_regen).min(self.stamina_max);
            changed = true;
        }
        changed
    }

    pub fn add_combat_exp(&mut self, raw_exp: i32, target_level: i32, tables: &PlayerTables) -> (i32, i32) {
        if raw_exp <= 0 {
            return (0, 0);
        }
        let sub = self.level - target_level;
        let gained = if sub <= 5 {
            raw_exp
        } else if sub <= 15 {
            raw_exp * (295 - 19 * sub) / 200
        } else {
            raw_exp / 20
        }
        .max(1);
        let levels = self.add_exp(gained, tables);
        (gained, levels)
    }

    pub fn add_exp(&mut self, amount: i32, tables: &PlayerTables) -> i32 {
        if amount <= 0 {
            return 0;
        }
        self.exp = self.exp.saturating_add(amount);
        let growth = &tables.series[(self.series as usize).min(4)];
        let mut gained = 0;
        while self.level < 200 && self.exp >= self.next_exp {
            self.exp -= self.next_exp;
            self.level += 1;
            self.attr_points += 5;
            self.skill_points += 1;
            self.life_max += growth.life_per_level;
            self.stamina_max += if self.sex == 1 {
                growth.stamina_female_per_level
            } else {
                growth.stamina_male_per_level
            };
            self.mana_max += growth.mana_per_level;
            self.life = self.life_max;
            self.mana = self.mana_max;
            self.stamina = self.stamina_max;
            self.next_exp = tables.next_exp(self.level);
            gained += 1;
        }
        gained
    }

    pub fn add_stat(&mut self, kind: StatKind, amount: i32, tables: &PlayerTables) -> Result<(), &'static str> {
        if amount <= 0 || amount > self.attr_points {
            return Err("no_points");
        }
        let growth = &tables.series[(self.series as usize).min(4)];
        match kind {
            StatKind::Strength => self.strength += amount,
            StatKind::Dexterity => self.dexterity += amount,
            StatKind::Vitality => {
                self.vitality += amount;
                self.life_max += growth.life_per_vitality * amount;
                self.stamina_max += growth.stamina_per_vitality * amount;
            }
            StatKind::Energy => {
                self.energy += amount;
                self.mana_max += growth.mana_per_energy * amount;
            }
        }
        self.attr_points -= amount;
        Ok(())
    }

    pub fn add_skill(&mut self, skill_id: u16, tables: &PlayerTables) -> Result<i32, &'static str> {
        if Self::is_basic_attack(skill_id) {
            return Err("cannot_upgrade_basic");
        }
        let Some(entry) = self.skills.iter_mut().find(|s| s.id == skill_id) else {
            return Err("not_learned");
        };
        if self.skill_points < 1 {
            return Err("no_skill_point");
        }
        let (req_level, max_level) = tables.skill_limits(skill_id);
        let next_lv = entry.level + 1;
        if next_lv > max_level {
            return Err("max_level");
        }
        if self.level < req_level || next_lv > self.level - req_level + 1 {
            return Err("req_level");
        }
        self.skill_points -= 1;
        entry.level = next_lv;
        Ok(entry.level)
    }

    /// Authentic JX1 per-attack/cast cycle duration in milliseconds (`nTotalFrame * 1000 / 18`).
    pub fn attack_interval_ms(&self, tables: &PlayerTables, skill_id: u16) -> u128 {
        let is_phys = Self::is_basic_attack(skill_id)
            || tables.skill_def(skill_id).map(|d| d.is_physical).unwrap_or(true);
        let eb = self.compute_equip_bonuses();
        let frames = if is_phys {
            action_total_frames(tables.attack_frame, eb.attack_speed)
        } else {
            action_total_frames(tables.cast_frame, eb.cast_speed)
        };
        (frames as u128 * 1000) / 18
    }

    pub fn stat_line(&self, tables: &PlayerTables) -> String {
        let eb = self.compute_equip_bonuses();
        let (rphy, rcold, rlight, rfire, rpois) = self.resistances(tables);
        let eff_str = self.strength + eb.str_b;
        let eff_dex = self.dexterity + eb.dex_b;
        let eff_vit = self.vitality + eb.vit_b;
        let eff_eng = self.energy + eb.eng_b;
        let run = if self.move_state == MoveState::Run && (self.fight_state == 0 || self.stamina > 0) { 1 } else { 0 };
        let sit = if self.move_state == MoveState::Sit { 1 } else { 0 };
        let faction = if self.faction.is_empty() {
            "none".to_string()
        } else {
            self.faction.replace(' ', "_")
        };
        let qpot = |opt: Option<QuickPotionRef>| -> String {
            match opt {
                Some(q) if q.genre == ITEM_GENRE_MEDICINE => format!("{}:{}", q.detail, q.level),
                Some(q) => format!("{}:{}:{}", q.genre, q.detail, q.level),
                None => "none".to_string(),
            }
        };
        let sstates = if self.skill_states.is_empty() {
            "none".to_string()
        } else {
            self.skill_states
                .iter()
                .filter(|s| s.remaining_frames > 0)
                .map(|s| format!("{}:{}:{}", s.skill_id, s.level, s.remaining_frames))
                .collect::<Vec<_>>()
                .join(",")
        };
        let sstates = if sstates.is_empty() { "none".to_string() } else { sstates };
        let slots: String = self
            .quick_potions
            .iter()
            .enumerate()
            .map(|(i, q)| format!(" pot{n}={} qpot{n}={}", self.quick_potion_count(i), qpot(*q), n = i + 1))
            .collect();
        format!(
            "stat series={} level={} exp={} next={} hp={} hpmax={} mp={} mpmax={} sp={} spmax={} str={} dex={} vit={} eng={} attr={} spoint={} ws={} rs={} af={} cf={} as={} cs={} dmg={} dmgmax={} ar={} def={} rphy={} rcold={} rlight={} rfire={} rpois={} run={} sit={} fight={} sex={} faction={} cash={} camp={} curcamp={} horse={}{} hpot={} mpot={} portals={} lucky={} sstates={}\n",
            self.series,
            self.level,
            self.exp,
            self.next_exp,
            self.life,
            self.life_max,
            self.mana,
            self.mana_max,
            self.stamina,
            self.stamina_max,
            eff_str,
            eff_dex,
            eff_vit,
            eff_eng,
            self.attr_points,
            self.skill_points,
            self.walk_speed,
            self.run_speed + if self.horse { 6 } else { 0 },
            tables.attack_frame,
            tables.cast_frame,
            eb.attack_speed,
            eb.cast_speed,
            self.damage_min(),
            self.damage_max(),
            self.attack_rating(),
            self.defense(),
            rphy,
            rcold,
            rlight,
            rfire,
            rpois,
            run,
            sit,
            self.fight_state,
            self.sex,
            faction,
            self.cash,
            self.camp,
            self.cur_camp,
            if self.horse { 1 } else { 0 },
            slots,
            self.life_potion.remaining_frames.max(0),
            self.mana_potion.remaining_frames.max(0),
            self.portals.max(0),
            self.lucky(),
            sstates,
        )
    }

    pub fn skill_lines(&self, tables: &PlayerTables) -> String {
        let mut out = String::new();
        for sk in &self.skills {
            let (req, max) = tables.skill_limits(sk.id);
            out.push_str(&format!("skill {} {} {} {}\n", sk.id, sk.level, max, req));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::ITEM_GENRE_EQUIP;
    use std::path::Path;

    fn load_tables() -> Option<PlayerTables> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        DataRoot::open(path).ok().map(|r| PlayerTables::load(&r))
    }

    #[test]
    fn leadership_table_matches_level_lead_exp() {
        let Some(tables) = load_tables() else { return };
        assert_eq!(tables.lead_member_count(1), 3);
        assert_eq!(tables.lead_member_count(5), 3);
        assert_eq!(tables.lead_member_count(6), 4);
        assert_eq!(tables.lead_member_count(12), 5);
        assert_eq!(tables.lead_member_count(19), 6);
        assert_eq!(tables.lead_member_count(27), 7);
        assert_eq!(tables.lead_member_count(100), 7);
        // Out of range falls back to 1 (KTeamLeadExp::GetMemNumFromLevel).
        assert_eq!(tables.lead_member_count(0), 1);
        assert_eq!(tables.lead_threshold(1), 100);
        assert_eq!(tables.lead_threshold(100), 4_139_977_600);
        assert_eq!(tables.lead_exp_share, [25; 5]);
    }

    #[test]
    fn add_lead_exp_levels_up_like_kplayer_add_lead_exp() {
        let Some(tables) = load_tables() else { return };
        let mut stats = CharacterStats::new_wood(&tables);
        assert_eq!((stats.lead_level, stats.lead_exp), (1, 0));
        assert!(stats.add_lead_exp(99, &tables));
        assert_eq!((stats.lead_level, stats.lead_exp), (1, 99));
        assert!(stats.add_lead_exp(1, &tables));
        assert_eq!(stats.lead_level, 2);
        // One big gain skips several levels: 18_000 is the level-6 threshold.
        stats.add_lead_exp(18_000 - 100, &tables);
        assert_eq!((stats.lead_level, stats.lead_exp), (7, 18_000));
        stats.add_lead_exp(10_000_000_000, &tables);
        assert_eq!(stats.lead_level, 100);
        // Max level: no more gain.
        let before = stats.lead_exp;
        assert!(!stats.add_lead_exp(5, &tables));
        assert_eq!(stats.lead_exp, before);
        // Dead role gains nothing.
        let mut dead = CharacterStats::new_wood(&tables);
        dead.life = 0;
        assert!(!dead.add_lead_exp(500, &tables));
        assert_eq!((dead.lead_level, dead.lead_exp), (1, 0));
        assert!(!dead.add_lead_exp(0, &tables));
    }

    #[test]
    fn wood_starter_stats_match_original_tables() {
        let Some(tables) = load_tables() else { return };
        assert_eq!(tables.walk_speed, 5);
        assert_eq!(tables.run_speed, 10);
        assert_eq!(tables.next_exp(1), 100);
        assert_eq!(tables.series[1].life_per_level, 3);
        assert_eq!(tables.series[1].life_per_vitality, 5);
        assert_eq!(tables.series[1].mana_per_energy, 3);
        assert_eq!(tables.series[1].light_res, 25);
        assert_eq!(tables.series[1].physics_res, -15);

        let stats = CharacterStats::new_wood(&tables);
        assert_eq!(stats.series, 1);
        assert_eq!(stats.level, 1);
        assert_eq!(stats.strength, 20);
        assert_eq!(stats.dexterity, 35);
        assert_eq!(stats.vitality, 20);
        assert_eq!(stats.energy, 25);
        assert_eq!(stats.life_max, 41);
        assert_eq!(stats.mana_max, 38);
        assert_eq!(stats.stamina_max, 100);
        assert_eq!(stats.damage_min(), 5);
        assert_eq!(stats.damage_max(), 5);
        assert_eq!(stats.attack_rating(), 112);
        assert_eq!(stats.defense(), 8);
    }

    #[test]
    fn level_up_and_stat_allocation_follow_wood_formulas() {
        let Some(tables) = load_tables() else { return };
        let mut stats = CharacterStats::new_wood(&tables);
        assert_eq!(stats.skills.iter().map(|s| s.id).collect::<Vec<_>>(), vec![53, 1, 2]);
        stats.life = 10;
        stats.mana = 5;
        stats.stamina = 20;

        let gained = stats.add_exp(150, &tables);
        assert_eq!(gained, 1);
        assert_eq!(stats.level, 2);
        assert_eq!(stats.exp, 50);
        assert_eq!(stats.next_exp, 500);
        assert_eq!(stats.attr_points, 5);
        assert_eq!(stats.skill_points, 1);
        assert_eq!(stats.life_max, 44);
        assert_eq!(stats.mana_max, 40);
        assert_eq!(stats.stamina_max, 109);
        assert_eq!(stats.life, 44);
        assert_eq!(stats.mana, 40);
        assert_eq!(stats.stamina, 109);

        stats.add_stat(StatKind::Vitality, 2, &tables).unwrap();
        assert_eq!(stats.vitality, 22);
        assert_eq!(stats.life_max, 54);
        assert_eq!(stats.stamina_max, 109);
        stats.add_stat(StatKind::Energy, 2, &tables).unwrap();
        assert_eq!(stats.energy, 27);
        assert_eq!(stats.mana_max, 46);
        assert_eq!(stats.attr_points, 1);

        // Cannot upgrade basic attacks or unlearned faction skills
        assert_eq!(stats.add_skill(53, &tables), Err("cannot_upgrade_basic"));
        assert_eq!(stats.add_skill(45, &tables), Err("not_learned"));

        // At Lv 10 after Lua AddMagic(45), player can upgrade 45 from 0 -> 1,
        // and a second point at Lv 10 fails with req_level (needs Lv 11 for skill Lv 2).
        stats.level = 10;
        stats.skill_points = 2;
        stats.learn_magic(45, 0);
        assert_eq!(stats.add_skill(45, &tables), Ok(1));
        assert_eq!(stats.skill_points, 1);
        assert_eq!(stats.add_skill(45, &tables), Err("req_level"));
    }

    #[test]
    fn stamina_drains_on_run_and_forces_walk_at_zero() {
        let Some(tables) = load_tables() else { return };
        let mut stats = CharacterStats::new_wood(&tables);

        // In town / safe zone (fight_state == 0): running never drains stamina, recovers +1.
        stats.fight_state = 0;
        stats.stamina = 98;
        stats.move_state = MoveState::Run;
        stats.tick_update();
        assert_eq!(stats.stamina, 99);
        assert_eq!(stats.move_state, MoveState::Run);
        stats.stamina = 0;
        stats.tick_update();
        assert_eq!(stats.stamina, 1);
        assert_eq!(stats.move_state, MoveState::Run);

        // Outside town / combat zone (fight_state == 1): running drains -3 and forces Walk at 0.
        stats.fight_state = 1;
        stats.stamina = 5;
        stats.move_state = MoveState::Run;
        stats.tick_update();
        assert_eq!(stats.stamina, 2);
        assert_eq!(stats.move_state, MoveState::Run);

        stats.tick_update();
        assert_eq!(stats.stamina, 0);
        assert_eq!(stats.move_state, MoveState::Walk);

        stats.tick_update();
        assert_eq!(stats.stamina, 1);

        stats.move_state = MoveState::Stand;
        stats.tick_update();
        assert_eq!(stats.stamina, 3);

        // Meditation (do_sit): recovers HP & MP by max(max*3/1000, 1) and stamina +2
        stats.life = 10;
        stats.mana = 5;
        stats.move_state = MoveState::Sit;
        stats.tick_update();
        assert_eq!(stats.life, 11);
        assert_eq!(stats.mana, 6);
        assert_eq!(stats.stamina, 5);

        stats.life_max = 1000;
        stats.mana_max = 1000;
        stats.life = 500;
        stats.mana = 500;
        stats.tick_update();
        assert_eq!(stats.life, 503);
        assert_eq!(stats.mana, 503);
    }

    #[test]
    fn equip_and_unequip_applies_and_reverts_stats() {
        use crate::item::MagicLine;

        let Some(tables) = load_tables() else { return };
        let mut stats = CharacterStats::new_wood(&tables);
        let base_hp = stats.life_max;
        let base_dmg = stats.damage_min();
        let base_def = stats.defense();
        let base_spd = stats.run_speed;

        stats.bag.push(ItemInstance {
            uid: 101,
            name: "铁匕首".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 0,
            particular: 0,
            series: 3, // Hỏa (được Mộc của nhân vật kích 1 dòng ẩn!)
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            icon: "\\spr\\item\\equip\\closeweapon\\obj-sword01.spr".into(),
            obj_idx: 9,
            min_dmg: 4,
            max_dmg: 7,
            defense: 0,
            attack_rating_pct: 0,
            durability: 20,
            max_durability: 20,
            width: 1,
            height: 2,
            grid_x: 0,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![MagicLine { attr_id: 85, val: 15, param3: 0 }],
            magic_times: Vec::new(),
        });
        stats.bag.push(ItemInstance {
            uid: 102,
            name: "草鞋".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 5,
            particular: 0,
            series: 0,
            level: 2,
            req_level: 1,
            req_sex: Some(0),
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 200,
            icon: "\\spr\\item\\equip\\boots\\obj-shoes01.spr".into(),
            obj_idx: 28,
            min_dmg: 0,
            max_dmg: 0,
            defense: 12,
            attack_rating_pct: 0,
            durability: 20,
            max_durability: 20,
            width: 2,
            height: 2,
            grid_x: 1,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![MagicLine { attr_id: 111, val: 15, param3: 0 }], // +15% walk/run speed -> +1..+2
            magic_times: Vec::new(),
        });

        stats.equip_from_bag(101, &tables).expect("equip weapon");
        assert_eq!(stats.bag.len(), 1);
        assert_eq!(stats.damage_min(), base_dmg + 4);
        assert_eq!(stats.damage_max(), base_dmg + 7);
        assert_eq!(stats.life_max, base_hp + 15);
        assert_eq!(stats.defense(), base_def);

        stats.equip_from_bag(102, &tables).expect("equip boots");
        assert!(stats.bag.is_empty());
        assert_eq!(stats.defense(), base_def + 12);
        assert_eq!(stats.run_speed, base_spd + 1);

        stats.unequip_slot(2, &tables).expect("unequip weapon");
        stats.unequip_slot(9, &tables).expect("unequip boots");
        assert_eq!(stats.bag.len(), 2);
        assert_eq!(stats.damage_min(), base_dmg);
        assert_eq!(stats.life_max, base_hp);
        assert_eq!(stats.run_speed, base_spd);
        assert_eq!(stats.defense(), base_def);
    }

    #[test]
    fn five_elements_hidden_lines_activate_and_deactivate_accurately() {
        use crate::item::MagicLine;

        let Some(tables) = load_tables() else { return };
        // Player is Wood (series = 1). Wood accrues Fire (3), NOT Earth (4).
        let mut stats = CharacterStats::new_wood(&tables);
        let (_, _, _, base_fire, base_poison) = stats.resistances(&tables);
        let base_hp = stats.life_max;

        // Armor (slot 3) of Metal (0), activated by: player's Earth? No -> active_count = 0 initially;
        // ACTIVATED_BY[3] = [7 (Nhẫn 2), 4 (Đai lưng)], needing Earth (4) to activate Metal (0).
        stats.bag.push(ItemInstance {
            uid: 201,
            name: "测试铁甲".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 2, // armor -> slot 3
            particular: 0,
            series: 0, // Metal
            level: 1,
            req_level: 1,
            req_sex: Some(0),
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            icon: String::new(),
            obj_idx: 22,
            min_dmg: 0,
            max_dmg: 0,
            defense: 40,
            attack_rating_pct: 0,
            durability: 15,
            max_durability: 15,
            width: 2,
            height: 3,
            grid_x: 0,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![
                MagicLine { attr_id: 85, val: 20, param3: 0 },  // idx 0: Dòng hiện -> Sinh +20 (always active)
                MagicLine { attr_id: 101, val: 15, param3: 0 }, // idx 1: Dòng ẩn 1 -> Kháng độc +15%
                MagicLine { attr_id: 89, val: 30, param3: 0 },  // idx 2: Dòng hiện -> Nội +30 (always active)
                MagicLine { attr_id: 102, val: 18, param3: 0 }, // idx 3: Dòng ẩn 2 -> Kháng hỏa +18%
            ],
            magic_times: Vec::new(),
        });
        // Belt (slot 4) of Earth (4) activates Armor's 1st hidden line (Earth -> Metal).
        stats.bag.push(ItemInstance {
            uid: 202,
            name: "测试腰带".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 6, // belt -> slot 4
            particular: 0,
            series: 4, // Earth
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 0,
            price: 50,
            icon: String::new(),
            obj_idx: 22,
            min_dmg: 0,
            max_dmg: 0,
            defense: 5,
            attack_rating_pct: 0,
            durability: 15,
            max_durability: 15,
            width: 2,
            height: 1,
            grid_x: 2,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![],
            magic_times: Vec::new(),
        });
        // Ring (detail 3 -> fills slot 6 Nhẫn 1 first; second ring goes into slot 7 Nhẫn 2!) of Earth (4).
        stats.bag.push(ItemInstance {
            uid: 203,
            name: "测试绿戒1".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 3,
            particular: 0,
            series: 2,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 0,
            price: 50,
            icon: String::new(),
            obj_idx: 22,
            min_dmg: 0,
            max_dmg: 0,
            defense: 0,
            attack_rating_pct: 0,
            durability: -1,
            max_durability: 0,
            width: 1,
            height: 1,
            grid_x: 4,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![],
            magic_times: Vec::new(),
        });
        stats.bag.push(ItemInstance {
            uid: 204,
            name: "测试土戒2".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 3,
            particular: 0,
            series: 4, // Earth in slot 7 activates Armor's 2nd hidden line!
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 0,
            price: 50,
            icon: String::new(),
            obj_idx: 22,
            min_dmg: 0,
            max_dmg: 0,
            defense: 0,
            attack_rating_pct: 0,
            durability: -1,
            max_durability: 0,
            width: 1,
            height: 1,
            grid_x: 5,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![],
            magic_times: Vec::new(),
        });

        stats.equip_from_bag(201, &tables).unwrap();
        assert_eq!(stats.equip_active_count(3), 0);
        assert_eq!(stats.life_max, base_hp + 20); // visible active
        assert_eq!(stats.resistances(&tables).4, base_poison); // hidden 1 inactive
        assert_eq!(stats.resistances(&tables).3, base_fire);   // hidden 2 inactive

        stats.equip_from_bag(202, &tables).unwrap(); // equips Belt (slot 4, Earth)
        assert_eq!(stats.equip_active_count(3), 1);
        assert_eq!(stats.resistances(&tables).4, base_poison + 15); // hidden 1 unlocked!
        assert_eq!(stats.resistances(&tables).3, base_fire);        // hidden 2 still locked

        stats.equip_from_bag(203, &tables).unwrap(); // Nhẫn 1
        stats.equip_from_bag(204, &tables).unwrap(); // Nhẫn 2 (Earth)
        assert_eq!(stats.equip_active_count(3), 2);
        assert_eq!(stats.resistances(&tables).4, base_poison + 15);
        assert_eq!(stats.resistances(&tables).3, base_fire + 18); // hidden 2 unlocked!

        // Remove Belt -> active drops back to 1 (hidden 2 turns off cleanly)
        stats.unequip_slot(4, &tables).unwrap();
        assert_eq!(stats.equip_active_count(3), 1);
        assert_eq!(stats.resistances(&tables).4, base_poison + 15);
        assert_eq!(stats.resistances(&tables).3, base_fire);
    }

    #[test]
    fn male_character_cannot_equip_female_only_item() {
        let Some(tables) = load_tables() else { return };
        let mut stats = CharacterStats::new_wood(&tables);
        assert_eq!(stats.sex, 0); // Male

        stats.bag.push(ItemInstance {
            uid: 301,
            name: "铜项链".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 4, // amulet -> slot 1
            particular: 0,
            series: 0,
            level: 1,
            req_level: 1,
            req_sex: Some(1), // Female only
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 0,
            price: 50,
            icon: String::new(),
            obj_idx: 22,
            min_dmg: 0,
            max_dmg: 0,
            defense: 5,
            attack_rating_pct: 0,
            durability: -1,
            max_durability: 0,
            width: 2,
            height: 1,
            grid_x: 0,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![],
            magic_times: Vec::new(),
        });
        stats.bag.push(ItemInstance {
            uid: 302,
            name: "沙弥服".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 2, // armor -> slot 3
            particular: 0,
            series: 0,
            level: 1,
            req_level: 1,
            req_sex: Some(0), // Male only
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 0,
            price: 50,
            icon: String::new(),
            obj_idx: 22,
            min_dmg: 0,
            max_dmg: 0,
            defense: 10,
            attack_rating_pct: 0,
            durability: 15,
            max_durability: 15,
            width: 2,
            height: 3,
            grid_x: 2,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![],
            magic_times: Vec::new(),
        });

        assert_eq!(stats.equip_from_bag(301, &tables), Err("req_sex"));
        assert!(stats.equipped[1].is_none());
        assert!(stats.bag.iter().any(|i| i.uid == 301));

        assert_eq!(stats.equip_from_bag(302, &tables), Ok("沙弥服".to_string()));
        assert!(stats.equipped[3].is_some());
    }

    #[test]
    fn equipment_durability_abrades_and_broken_gear_loses_bonuses() {
        use crate::item::MagicLine;

        let Some(tables) = load_tables() else { return };
        let mut stats = CharacterStats::new_wood(&tables);
        let base_dmg = stats.damage_min();
        let base_hp = stats.life_max;

        stats.bag.push(ItemInstance {
            uid: 401,
            name: "铁匕首".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 0,
            particular: 0,
            series: 0,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            icon: String::new(),
            obj_idx: 9,
            min_dmg: 10,
            max_dmg: 15,
            defense: 0,
            attack_rating_pct: 0,
            durability: 1,
            max_durability: 20,
            width: 1,
            height: 2,
            grid_x: 0,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![MagicLine { attr_id: 85, val: 50, param3: 0 }],
            magic_times: Vec::new(),
        });
        stats.equip_from_bag(401, &tables).unwrap();
        assert_eq!(stats.damage_min(), base_dmg + 10);
        assert_eq!(stats.life_max, base_hp + 50);

        // Abrade until weapon durability hits 0 (1/256 per attack)
        let mut broke = false;
        for seed in 0..5000u64 {
            let (changed, notices) = stats.abrade_equipped(AbradeKind::Attack, seed);
            if changed {
                broke = notices.iter().any(|n| n.contains("đã hỏng"));
                break;
            }
        }
        assert!(broke, "expected weapon to abrade to 0 durability");
        assert_eq!(stats.equipped[2].as_ref().unwrap().durability, 0);
        assert!(stats.equipped[2].as_ref().unwrap().is_broken());
        stats.recalc_equip_bonuses(&tables);
        assert_eq!(stats.damage_min(), base_dmg);
        assert_eq!(stats.life_max, base_hp);
    }

    #[test]
    fn npc_death_punish_matches_original_minhphung_formula() {
        let Some(tables) = load_tables() else { return };
        let mut stats = CharacterStats::new_wood(&tables);
        // Level <= 10: loses 2% of next_exp, loses 50% cash, drops half of lost cash
        stats.level = 5;
        stats.next_exp = 1000;
        stats.exp = 500;
        stats.cash = 400;
        let (lost_exp, lost_money, dropped_money) = stats.apply_npc_death_punish();
        assert_eq!((lost_exp, lost_money, dropped_money), (20, 200, 100));
        assert_eq!(stats.exp, 480);
        assert_eq!(stats.cash, 200);

        // Level > 10: loses 4% of next_exp, clamped at 0 exp (never de-levels)
        stats.level = 15;
        stats.next_exp = 10000;
        stats.exp = 150;
        stats.cash = 3; // lost = 1, dropped = 0
        let (lost_exp, lost_money, dropped_money) = stats.apply_npc_death_punish();
        assert_eq!((lost_exp, lost_money, dropped_money), (150, 1, 0));
        assert_eq!(stats.exp, 0);
        assert_eq!(stats.cash, 2);
    }

    #[test]
    fn potion_hot_and_stacking_merge_match_original_minhphung_formula() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let tables = PlayerTables::load(&root);
        let catalog = ItemCatalog::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);
        stats.life_max = 10_000;
        stats.mana_max = 10_000;
        stats.life = 100;
        stats.mana = 50;

        let mut next_uid = 1u32;
        stats
            .add_potion(&catalog, 0, 1, 5, &mut || {
                let id = next_uid;
                next_uid += 1;
                id
            })
            .unwrap();
        assert_eq!(stats.quick_potion_count(0), 5);
        assert!(stats.consume_potion(0, 1));
        assert_eq!(stats.quick_potion_count(0), 4);

        let hp1 = catalog.potion(0, 1).unwrap();
        stats.move_state = MoveState::Sit;
        stats.apply_potion_template(hp1).unwrap();
        // Sitting canceled on potion drink (KItemList.cpp:1077-1080)
        assert_eq!(stats.move_state, MoveState::Stand);
        // No instant heal on drink
        assert_eq!(stats.life, 100);

        // Tick 20 frames -> 2 ticks * 10 HP = +20 HP, 80 frames left
        for _ in 0..20 {
            stats.tick_potions();
        }
        assert_eq!(stats.life, 120);
        assert_eq!(stats.life_potion.remaining_frames, 80);

        // Drink 2nd Kim Sáng Tiểu at 80 frames left:
        // nTime = max(80, 100) = 100; nRate = (10*80 + 10*100) / 100 = 18
        stats.apply_potion_template(hp1).unwrap();
        assert_eq!(stats.life_potion.remaining_frames, 100);
        assert_eq!(stats.life_potion.rate, 18);
        for _ in 0..100 {
            stats.tick_potions();
        }
        assert_eq!(stats.life, 120 + 180);
        assert_eq!(stats.life_potion.remaining_frames, 0);

        // Ngũ Hoa Ngọc Lộ Hoàn heals both HP and MP over 100 frames (500 per 10 frames)
        let y5 = catalog.potion(2, 5).unwrap();
        stats.apply_potion_template(y5).unwrap();
        for _ in 0..100 {
            stats.tick_potions();
        }
        assert_eq!(stats.life, 300 + 5000);
        assert_eq!(stats.mana, 50 + 5000);

        // Dead player cannot drink and dying clears active HoT states
        stats.apply_potion_template(y5).unwrap();
        assert!(stats.life_potion.remaining_frames > 0);
        stats.life = 0;
        assert_eq!(stats.apply_potion_template(hp1), Err("player_dead"));
        stats.tick_potions();
        assert_eq!(stats.life_potion.remaining_frames, 0);
        assert_eq!(stats.mana_potion.remaining_frames, 0);
    }

    #[test]
    fn ranged_weapon_scales_with_dexterity_and_energy_gear_scales_mana() {
        use crate::item::MagicLine;

        let Some(tables) = load_tables() else { return };
        let mut stats = CharacterStats::new_wood(&tables);
        // Wood starter: str=20 (20/5=4), dex=35 (35/5=7), eng=25, mana_max=38, mana_per_energy=3
        assert_eq!(stats.damage_min(), 20 / 5 + 1);
        assert_eq!(stats.mana_max, 38);

        // Equip ranged weapon (detail = 1, phi tiêu) with min=10, max=14 and +10 Nội công (attr 100)
        stats.bag.push(ItemInstance {
            uid: 501,
            name: "飞镖".into(),
            genre: ITEM_GENRE_EQUIP,
            count: 1,
            detail: 1, // ranged weapon -> slot 2
            particular: 0,
            series: 1,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            icon: String::new(),
            obj_idx: 9,
            min_dmg: 10,
            max_dmg: 14,
            defense: 0,
            attack_rating_pct: 0,
            durability: 20,
            max_durability: 20,
            width: 1,
            height: 2,
            grid_x: 0,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![MagicLine { attr_id: 100, val: 10, param3: 0 }],
            magic_times: Vec::new(),
        });
        stats.equip_from_bag(501, &tables).unwrap();

        assert!(stats.has_ranged_weapon());
        // Ranged weapon scales with dex / 5 (= 7), not str / 5 (= 4)
        assert_eq!(stats.damage_min(), 35 / 5 + 1 + 10);
        assert_eq!(stats.damage_max(), 35 / 5 + 1 + 14);
        // +10 Nội công -> +30 mana_max for Wood (mana_per_energy = 3) and eng=35 in stat_line
        assert_eq!(stats.mana_max, 38 + 30);
        assert!(stats.stat_line(&tables).contains("eng=35 "));

        // Adding 5 dex points increases ranged damage by +1 (5 / 5)
        stats.attr_points = 5;
        stats.add_stat(StatKind::Dexterity, 5, &tables).unwrap();
        assert_eq!(stats.damage_min(), 40 / 5 + 1 + 10);
        assert_eq!(stats.damage_max(), 40 / 5 + 1 + 14);

        // Unequip reverts to unarmed (str / 5) and base mana_max
        stats.unequip_slot(2, &tables).unwrap();
        assert!(!stats.has_ranged_weapon());
        assert_eq!(stats.damage_min(), 20 / 5 + 1);
        assert_eq!(stats.mana_max, 38);
        assert!(stats.stat_line(&tables).contains("eng=25 "));
    }

    #[test]
    fn split_skill_damage_distinguishes_inner_and_outer_skills() {
        let root = DataRoot::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server"))
            .expect("open server DataRoot");
        let tables = PlayerTables::load(&root);
        // Độc Sa chưởng (63): inner/elemental poison skill (IsPhysical=0)
        let inner_def = tables.skill_def(63);
        // Huyết Đao Độc Sát (65): outer poison skill (IsPhysical=1)
        let outer_def = tables.skill_def(65);
        // Ngũ Độc Chưởng Pháp (62): inner palm passive/martial art (IsPhysical=0)
        let palm_def = tables.skill_def(62).expect("skill 62");
        assert!(!palm_def.is_outer_attack(), "Ngũ Độc Chưởng Pháp (62) must be inner");

        let ev_inner = SkillDef::evaluate_skill_damage(&root, inner_def, 63, 100, 5, 42);
        let ev_outer = SkillDef::evaluate_skill_damage(&root, outer_def, 65, 100, 5, 42);

        assert_eq!(ev_inner.elem, Some(SkillElement::Poison));
        assert_eq!(ev_outer.elem, Some(SkillElement::Poison));
        assert!(!ev_inner.is_outer);
        assert!(ev_outer.is_outer);
        assert_eq!(ev_inner.phys_dmg, 0, "inner skill should not scale outer physical weapon damage");
        assert!(ev_outer.phys_dmg > 0, "outer skill should scale physical weapon damage");
        assert!(ev_inner.elem_dmg > 0 && ev_outer.elem_dmg > 0);
        // In SHXT 2006 wudu.lua (`dusha_zhang`), poisondamage_v interpolates from {1,2} to {20,26} => floor(2 + 24*4/19) = 7 at lv.5
        assert_eq!(ev_inner.poison_dmg, 7);

        let mut npc = crate::combat::NpcInstance {
            id: 1,
            world: 1,
            template: 0,
            name: "TestNpc".into(),
            base_name: "TestNpc".into(),
            script: String::new(),
            kind: 0,
            level: 10,
            elite: 0,
            can_be_gold: false,
            gold_type: None,
            cur_frame: 0,
            spawn_x: 0,
            spawn_y: 0,
            x: 0,
            y: 0,
            hp: 1000,
            hp_max: 1000,
            exp: 0,
            ar: 0,
            def: 0,
            min_dmg: 0,
            max_dmg: 0,
            walk_speed: 0,
            ai_mode: 4,
            vision_radius: 400,
            active_radius: 700,
            phys_res: 80,
            fire_res: 0,
            cold_res: 0,
            light_res: 0,
            poison_res: 0,
            base_hp_max: 1000,
            base_exp: 0,
            base_ar: 0,
            base_def: 0,
            base_min_dmg: 0,
            base_max_dmg: 0,
            base_walk_speed: 0,
            base_has_drops: false,
            revive_ticks: 960,
            has_drops: false,
            drop_rate_file: String::new(),
            state: crate::combat::NpcState::Stand,
            aggro: None,
            next_attack_tick: 0,
            patrol_target: None,
            next_patrol_tick: 0,
            slow_until: 0,
            stun_until: 0,
            poison_ticks: 0,
            poison_dmg: 0,
            next_poison_tick: 0,
            poison_interval: 0,
        };

        // High physical resistance (80%) penalizes outer physical skill while inner poison skill keeps full poison channel
        let dmg_inner = npc.apply_split_resist(ev_inner.phys_dmg, ev_inner.elem_dmg, ev_inner.elem);
        let dmg_outer = npc.apply_split_resist(ev_outer.phys_dmg, ev_outer.elem_dmg, ev_outer.elem);
        assert!(dmg_inner > 0 && dmg_outer > 0);

        npc.phys_res = 0;
        npc.poison_res = 80;
        let dmg_inner_high_pois_res = npc.apply_split_resist(ev_inner.phys_dmg, ev_inner.elem_dmg, ev_inner.elem);
        assert!(dmg_inner_high_pois_res < dmg_inner);
    }

    #[test]
    fn missles_txt_aoe_matches_wudu_dusha_vs_u_minh_and_chu_cap() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let tables = PlayerTables::load(&root);

        let dusha = tables.skills.get(&63).expect("skill 63 Độc Sa Chưởng");
        assert_eq!(dusha.missle_dmg_range, 1);
        assert!(!dusha.missle_is_range_dmg);
        assert!(dusha.missle_col_vanish);
        assert_eq!(dusha.aoe_radius(), 0.0, "Độc Sa Chưởng is single-target");

        let u_minh = tables.skills.get(&68).expect("skill 68 U Minh Khô Lâu");
        assert_eq!(u_minh.missle_dmg_range, 1);
        assert!(!u_minh.missle_is_range_dmg);

        let chu_cap = tables.skills.get(&74).expect("skill 74 Chu Cáp Thanh Minh");
        assert_eq!(chu_cap.missle_dmg_range, 2);
        assert!(chu_cap.missle_is_range_dmg);
        assert_eq!(chu_cap.child_skill_num, 2);
        assert!(chu_cap.aoe_radius() > 0.0, "Chu Cáp Thanh Minh has DmgRange=2 & IsRangeDmg=true in SHXT 2006");
    }

    #[test]
    fn non_equip_items_cannot_be_equipped_into_weapon_or_any_slot() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let tables = PlayerTables::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);
        stats.level = 50;

        let mk_item = |uid: u32, genre: u8, detail: u16, particular: u16| ItemInstance {
            uid,
            name: format!("Item {genre}:{detail}:{particular}"),
            genre,
            count: 1,
            detail,
            particular,
            series: 0,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 0,
            min_dmg: 0,
            max_dmg: 0,
            defense: 0,
            attack_rating_pct: 0,
            durability: -1,
            max_durability: 0,
            width: 1,
            height: 1,
            grid_x: u8::MAX,
            grid_y: u8::MAX,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            price: 0,
            obj_idx: 0,
            icon: String::new(),
            magic: Vec::new(),
            magic_times: Vec::new(),
        };

        // MagicScript (6,1,131) Túi thư của Long Ngũ has detail=1 which matches range weapon if genre is unchecked
        let bag_cases = [
            (101, crate::item::ITEM_GENRE_MAGIC, 1, 131, "not_equip"),
            (102, crate::item::ITEM_GENRE_QUEST, 1, 1, "not_equip"),
            (103, ITEM_GENRE_TOWNPORTAL, 0, 0, "not_equip"),
            (104, ITEM_GENRE_MEDICINE, 0, 1, "is_medicine"),
        ];
        for (uid, genre, detail, particular, expected_err) in bag_cases {
            stats.add_to_bag(mk_item(uid, genre, detail, particular)).unwrap();
            assert_eq!(
                stats.equip_from_bag_slot(uid, None, &tables),
                Err(expected_err),
                "bag equip should reject genre={genre} detail={detail}"
            );
            assert_eq!(
                stats.equip_from_bag_slot(uid, Some(2), &tables),
                Err(expected_err),
                "bag equip into weapon slot 2 should reject genre={genre}"
            );
            assert!(stats.equipped[2].is_none(), "weapon slot must remain empty");
        }

        // Same enforcement for store_box -> equip
        stats.store_box.push(mk_item(201, crate::item::ITEM_GENRE_MAGIC, 1, 131));
        assert_eq!(stats.equip_from_store_box(201, None, &tables), Err("not_equip"));
        assert_eq!(stats.equip_from_store_box(201, Some(2), &tables), Err("not_equip"));
        assert!(stats.equipped[2].is_none());
    }

    #[test]
    fn attack_and_cast_speed_follow_base_value_and_equip_attrs() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);
        assert_eq!(tables.attack_frame, 18);
        assert_eq!(tables.cast_frame, 18);

        // Authentic JX1 formula: nTotalFrame = base * 100 / (100 + speed)
        assert_eq!(action_total_frames(18, 0), 18);
        assert_eq!(action_total_frames(18, 20), 15);
        assert_eq!(action_total_frames(18, 30), 13);
        assert_eq!(action_total_frames(18, 50), 12);
        assert_eq!(action_total_frames(18, 100), 9);

        let mut stats = CharacterStats::new_wood(&tables);
        // Basic attack (53) with 0% attack speed -> 18 frames = 1000 ms
        assert_eq!(stats.attack_interval_ms(&tables, 53), 1000);
        assert!(stats.stat_line(&tables).contains("af=18 cf=18 as=0 cs=0 "));

        // Equip weapon with +30% attack speed (attr 115, dòng hiện) and +20% cast speed (attr 116, dòng hiện at idx 2)
        stats.equipped[2] = Some(ItemInstance {
            uid: 9001,
            name: "Fast Blade".into(),
            genre: 0,
            detail: 0,
            particular: 1,
            series: 1,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            count: 1,
            min_dmg: 5,
            max_dmg: 10,
            defense: 0,
            attack_rating_pct: 0,
            durability: 30,
            max_durability: 30,
            width: 1,
            height: 3,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            grid_x: 0,
            grid_y: 0,
            obj_idx: 0,
            icon: String::new(),
            magic: vec![
                crate::item::MagicLine { attr_id: 115, val: 30, param3: 0 },
                crate::item::MagicLine { attr_id: 115, val: 10, param3: 0 }, // hidden idx 1, inactive (same series Wood does not accrue Wood)
                crate::item::MagicLine { attr_id: 116, val: 20, param3: 0 },
            ],
            magic_times: Vec::new(),
        });
        let eb = stats.compute_equip_bonuses();
        assert_eq!(eb.attack_speed, 30);
        assert_eq!(eb.cast_speed, 20);
        // 18 * 100 / 130 = 13 frames -> 13 * 1000 / 18 = 722 ms
        assert_eq!(stats.attack_interval_ms(&tables, 53), 722);
        assert!(stats.stat_line(&tables).contains("af=18 cf=18 as=30 cs=20 "));
    }

    #[test]
    fn projectile_flight_frames_delays_ranged_but_not_melee_or_stationary() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);

        // Melee basic attacks (53 short, 1 long) -> instant (0 frames)
        assert_eq!(tables.skill_def(53).unwrap().projectile_flight_frames(53, 60.0), 0);
        assert_eq!(tables.skill_def(1).unwrap().projectile_flight_frames(1, 90.0), 0);

        // Ranged basic throw / phi tiêu (2 -> Missle 65: MoveKind=1, Speed=16 -> 288 px/s)
        let s2 = tables.skill_def(2).unwrap();
        assert_eq!(s2.missle_move_kind, 1);
        assert_eq!(s2.missle_speed, 16);
        let f_near = s2.projectile_flight_frames(2, 100.0);
        let f_far = s2.projectile_flight_frames(2, 320.0);
        assert!(f_near >= 3 && f_near < f_far, "near={f_near}, far={f_far}");
        assert_eq!(f_far, 15, "320px at 288px/s clamps to 0.85s -> 15 frames");

        // Stationary / instant AoE (302 Bạo Vũ Lê Hoa: MoveKind=0, Speed=0) -> 0 frames
        let s302 = tables.skill_def(302).unwrap();
        assert_eq!(s302.projectile_flight_frames(302, 300.0), 0);
    }

    #[test]
    fn skill_states_follow_knpc_set_state_skill_effect_no_stacking_and_bonuses() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);

        assert_eq!(stats.lucky(), 0);
        assert_eq!(stats.exp_multiplier(), 1);
        let base_def = stats.defense();
        assert!(stats.stat_line(&tables).contains("lucky=0 sstates=none"));

        // Apply Thiên Sơn Bảo Lộ (441, lv 1, 64800 frames = 1 hour)
        assert!(stats.apply_skill_state(441, 1, 64800));
        assert_eq!(stats.lucky(), 10);
        assert!(stats.stat_line(&tables).contains("lucky=10 sstates=441:1:64800"));

        // Tick 100 frames, then re-apply same skill/level -> resets to 64800, does NOT stack time or lucky
        for _ in 0..100 {
            assert!(!stats.tick_skill_states());
        }
        assert_eq!(stats.skill_states[0].remaining_frames, 64700);
        assert!(stats.apply_skill_state(441, 1, 64800));
        assert_eq!(stats.skill_states.len(), 1);
        assert_eq!(stats.skill_states[0].remaining_frames, 64800);
        assert_eq!(stats.lucky(), 10);

        // Higher level replaces; lower level is ignored
        assert!(stats.apply_skill_state(441, 2, 1000));
        assert_eq!(stats.skill_states[0].level, 2);
        assert_eq!(stats.skill_states[0].remaining_frames, 1000);
        assert!(!stats.apply_skill_state(441, 1, 64800));
        assert_eq!(stats.skill_states[0].level, 2);
        assert_eq!(stats.skill_states[0].remaining_frames, 1000);

        // Distinct skills 440 (Tiên Thảo Lộ) & 442 (Bách Quả Lộ) coexist
        assert!(stats.apply_skill_state(440, 1, 2));
        assert!(stats.apply_skill_state(442, 1, 2));
        assert_eq!(stats.exp_multiplier(), 2);
        assert_eq!(stats.defense(), base_def + 15);

        // Expire 440 & 442 after 2 ticks
        assert!(!stats.tick_skill_states());
        assert!(stats.tick_skill_states());
        assert_eq!(stats.exp_multiplier(), 1);
        assert_eq!(stats.defense(), base_def);
        assert_eq!(stats.lucky(), 10);
    }

    #[test]
    fn magic_150_adds_flat_defense_and_114_adds_all_five_resists() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);
        let base_def = stats.defense();
        stats.equipped[3] = Some(ItemInstance {
            uid: 9002,
            name: "Test Armor".into(),
            genre: 0,
            detail: 2,
            particular: 1,
            series: 1,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            count: 1,
            min_dmg: 0,
            max_dmg: 0,
            defense: 100,
            attack_rating_pct: 0,
            durability: 30,
            max_durability: 30,
            width: 2,
            height: 3,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            grid_x: 0,
            grid_y: 0,
            obj_idx: 0,
            icon: String::new(),
            magic: vec![
                crate::item::MagicLine { attr_id: 114, val: 7, param3: 0 },
                crate::item::MagicLine { attr_id: 0, val: 0, param3: 0 },
                crate::item::MagicLine { attr_id: 150, val: 25, param3: 0 },
            ],
            magic_times: Vec::new(),
        });
        let eb = stats.compute_equip_bonuses();
        assert_eq!(eb.def_flat, 25);
        assert_eq!((eb.rphy, eb.rcold, eb.rfire, eb.rlight, eb.rpois), (7, 7, 7, 7, 7));
        assert_eq!(stats.defense(), base_def + 125);
    }

    #[test]
    fn magic_122_125_are_split_elemental_channels_snapshotted_only_for_outer_skills() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);
        let filler = crate::item::MagicLine { attr_id: 0, val: 0, param3: 0 };
        stats.equipped[2] = Some(ItemInstance {
            uid: 9003,
            name: "Elem Blade".into(),
            genre: 0,
            detail: 0,
            particular: 1,
            series: 1,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            count: 1,
            min_dmg: 5,
            max_dmg: 10,
            defense: 0,
            attack_rating_pct: 0,
            durability: 30,
            max_durability: 30,
            width: 1,
            height: 3,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            grid_x: 0,
            grid_y: 0,
            obj_idx: 0,
            icon: String::new(),
            magic: vec![
                crate::item::MagicLine { attr_id: 122, val: 11, param3: 0 },
                filler.clone(),
                crate::item::MagicLine { attr_id: 123, val: 12, param3: 0 },
                filler.clone(),
                crate::item::MagicLine { attr_id: 124, val: 13, param3: 0 },
                filler,
                crate::item::MagicLine { attr_id: 125, val: 14, param3: 0 },
            ],
            magic_times: Vec::new(),
        });
        let eb = stats.compute_equip_bonuses();
        assert_eq!((eb.fire_dmg, eb.cold_dmg, eb.light_dmg, eb.poison_dmg), (11, 12, 13, 14));
        assert_eq!(eb.flat_dmg, 0, "elemental lines must not merge into physical flat damage");

        let mut outer = EvaluatedSkillDamage { is_outer: true, ..Default::default() };
        stats.snapshot_equip_elem_damage(&mut outer);
        assert_eq!((outer.eq_fire, outer.eq_cold, outer.eq_light, outer.eq_poison), (11, 12, 13, 14));

        let mut inner = EvaluatedSkillDamage::default();
        stats.snapshot_equip_elem_damage(&mut inner);
        assert_eq!((inner.eq_fire, inner.eq_cold, inner.eq_light, inner.eq_poison), (0, 0, 0, 0));
    }

    #[test]
    fn magic_168_172_add_only_to_matching_element_inner_skills() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);
        let f = || crate::item::MagicLine { attr_id: 0, val: 0, param3: 0 };
        let l = |attr_id, val| crate::item::MagicLine { attr_id, val, param3: 0 };
        stats.equipped[2] = Some(ItemInstance {
            uid: 9004,
            name: "Inner Blade".into(),
            genre: 0,
            detail: 0,
            particular: 1,
            series: 1,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            count: 1,
            min_dmg: 5,
            max_dmg: 10,
            defense: 0,
            attack_rating_pct: 0,
            durability: 30,
            max_durability: 30,
            width: 1,
            height: 3,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            grid_x: 0,
            grid_y: 0,
            obj_idx: 0,
            icon: String::new(),
            magic: vec![l(168, 1), f(), l(169, 2), f(), l(170, 3), f(), l(171, 4), f(), l(172, 5)],
            magic_times: Vec::new(),
        });
        let eb = stats.compute_equip_bonuses();
        assert_eq!((eb.in_phys_dmg, eb.in_cold_dmg, eb.in_fire_dmg, eb.in_light_dmg, eb.in_poison_dmg), (1, 2, 3, 4, 5));

        let run = |elem, outer| {
            let mut e = EvaluatedSkillDamage { elem_dmg: 100, elem, is_outer: outer, ..Default::default() };
            stats.snapshot_equip_elem_damage(&mut e);
            e.elem_dmg
        };
        assert_eq!(run(None, false), 101);
        assert_eq!(run(Some(SkillElement::Cold), false), 102);
        assert_eq!(run(Some(SkillElement::Fire), false), 103);
        assert_eq!(run(Some(SkillElement::Light), false), 104);
        assert_eq!(run(Some(SkillElement::Poison), false), 105);
        assert_eq!(run(Some(SkillElement::Cold), true), 100, "outer skills never take inner lines");
    }

    #[test]
    fn status_time_reduction_and_hit_recover_follow_knpc_formulas() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);
        assert_eq!(stats.freeze_frames_after_reduce(60), 60);
        assert_eq!(stats.hurt_chance_pct(), 50);
        let l = |attr_id, val| crate::item::MagicLine { attr_id, val, param3: 0 };
        let f = || l(0, 0);
        stats.equipped[2] = Some(ItemInstance {
            uid: 9005,
            name: "Calm Blade".into(),
            genre: 0,
            detail: 0,
            particular: 1,
            series: 1,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            count: 1,
            min_dmg: 5,
            max_dmg: 10,
            defense: 0,
            attack_rating_pct: 0,
            durability: 30,
            max_durability: 30,
            width: 1,
            height: 3,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            grid_x: 0,
            grid_y: 0,
            obj_idx: 0,
            icon: String::new(),
            magic: vec![l(106, 25), f(), l(108, 50), f(), l(110, 10), f(), l(113, 40)],
            magic_times: Vec::new(),
        });
        assert_eq!(stats.freeze_frames_after_reduce(60), 45);
        assert_eq!(stats.poison_frames_after_reduce(60), 30);
        assert_eq!(stats.stun_frames_after_reduce(60), 54);
        assert_eq!(stats.hurt_chance_pct(), 70);
        assert_eq!(stats.hurt_frames(10), 6);
    }

    #[test]
    fn phase4_bonuses_parse_and_poison_enhance_shortens_interval() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);
        let l = |attr_id, val| crate::item::MagicLine { attr_id, val, param3: 0 };
        let f = || l(0, 0);
        stats.equipped[2] = Some(ItemInstance {
            uid: 9006,
            name: "Phase4 Blade".into(),
            genre: 0,
            detail: 0,
            particular: 1,
            series: 1,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            count: 1,
            min_dmg: 5,
            max_dmg: 10,
            defense: 0,
            attack_rating_pct: 0,
            durability: 30,
            max_durability: 30,
            width: 1,
            height: 3,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            grid_x: 0,
            grid_y: 0,
            obj_idx: 0,
            icon: String::new(),
            magic: vec![
                l(117, 3), f(), l(118, 10), f(), l(120, 7), f(), l(134, 20), f(), l(164, 50), f(), l(176, 15),
            ],
            magic_times: Vec::new(),
        });
        let eb = stats.compute_equip_bonuses();
        assert_eq!(
            (eb.melee_ret, eb.melee_ret_pct, eb.range_ret_pct, eb.dmg_to_mana, eb.poison_enhance, eb.exp_pct),
            (3, 10, 7, 20, 50, 15)
        );
        assert_eq!(stats.exp_bonus_pct(), 15);

        // Skill poison: 6 ticks x 10 frames = 60 frames; enhance 50% -> interval 5, 12 ticks.
        let mut ev = EvaluatedSkillDamage {
            poison_dmg: 10,
            poison_ticks: 6,
            poison_interval: 10,
            ..Default::default()
        };
        stats.snapshot_equip_elem_damage(&mut ev);
        assert_eq!((ev.poison_interval, ev.poison_ticks, ev.poison_enh), (5, 12, 50));
    }

    #[test]
    fn phase4_deadly_skill_bonus_and_steal_helpers() {
        let root = DataRoot::open("../../data/server").unwrap();
        let tables = PlayerTables::load(&root);
        let mut stats = CharacterStats::new_wood(&tables);
        let l = |attr_id, val| crate::item::MagicLine { attr_id, val, param3: 0 };
        let f = || l(0, 0);
        stats.equipped[2] = Some(ItemInstance {
            uid: 9007,
            name: "Phase4b Blade".into(),
            genre: 0,
            detail: 0,
            particular: 1,
            series: 1,
            level: 1,
            req_level: 1,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 1,
            price: 100,
            count: 1,
            min_dmg: 5,
            max_dmg: 10,
            defense: 0,
            attack_rating_pct: 0,
            durability: 30,
            max_durability: 30,
            width: 1,
            height: 3,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            grid_x: 0,
            grid_y: 0,
            obj_idx: 0,
            icon: String::new(),
            magic: vec![l(119, 4), f(), l(139, 2), f(), l(141, 1), f(), l(146, 25)],
            magic_times: Vec::new(),
        });
        let eb = stats.compute_equip_bonuses();
        assert_eq!((eb.range_ret, eb.all_skill, eb.series_skill[1], eb.deadly_strike), (4, 2, 1, 25));

        stats.learn_magic(45, 5); // Tích Lịch đơn, hệ Mộc
        let metal_id = tables
            .skills
            .iter()
            .find(|(_, d)| d.series == 0)
            .map(|(id, _)| *id)
            .expect("a metal skill");
        stats.learn_magic(metal_id, 4);
        assert_eq!(stats.effective_skill_level(53, &tables), 1);
        assert_eq!(stats.effective_skill_level(45, &tables), 8); // +2 all +1 wood
        assert_eq!(stats.effective_skill_level(metal_id, &tables), 6); // +2 all only

        stats.life = 10;
        stats.life_max = 100;
        stats.mana = 10;
        stats.mana_max = 100;
        stats.apply_steal(50, 10, 4);
        assert_eq!(stats.life, 15);
        assert_eq!(stats.mana, 12);

        assert_eq!(crate::combat::apply_deadly_strike(40, 0, 1), 40);
        let mut doubled = 0;
        for seed in 0..200u64 {
            if crate::combat::apply_deadly_strike(40, 100, seed) == 80 {
                doubled += 1;
            }
        }
        assert_eq!(doubled, 200);
    }

    #[test]
    fn gold_equip_reqs_base_167_param3_skill_and_full_set_activation() {
        let root = DataRoot::open(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/server"),
        )
        .unwrap();
        let tables = PlayerTables::load(&root);
        let cat = crate::item::ItemCatalog::load(&root);

        let mut stats = CharacterStats::new_wood(&tables);
        stats.level = 100;
        stats.sex = 0;

        // 1. req_faction & req_str enforcement on gold_id 6 (Shaolin weapon, base_prop 167 = -10%)
        let staff = cat.make_gold_equip_by_id(6, 700, 1).expect("gold_id 6");
        let staff_skill_id = staff
            .magic
            .iter()
            .find(|m| m.attr_id == 139 && m.param3 > 0)
            .expect("139+param3")
            .param3 as u16;
        let staff_skill_bonus = staff
            .magic
            .iter()
            .find(|m| m.attr_id == 139 && m.param3 > 0)
            .unwrap()
            .val;
        let staff_ar_flat: i32 = staff
            .magic
            .iter()
            .enumerate()
            .filter(|&(idx, m)| (idx & 1) == 0 && m.attr_id == 166)
            .map(|(_, m)| m.val)
            .sum();
        stats.add_to_bag(staff).unwrap();

        // Wrong faction -> blocked
        stats.faction = "wudu".into();
        stats.strength = 500;
        assert_eq!(stats.equip_from_bag(700, &tables), Err("req_faction"));

        // Right faction, insufficient strength -> blocked
        stats.faction = "shaolin".into();
        stats.strength = 10;
        assert_eq!(stats.equip_from_bag(700, &tables), Err("req_str"));

        // Meets all reqs -> equips, applies base 167 (-10% AR) and param3 specific skill bonus
        stats.strength = 500;
        let ar_before = stats.attack_rating();
        assert!(stats.equip_from_bag(700, &tables).is_ok());
        assert_eq!(stats.attack_rating(), (ar_before + staff_ar_flat) * 90 / 100);

        // 2. Full set activation: equip all 4 pieces of Định Quốc (set 37: IDs 186..=189)
        let mut set_stats = CharacterStats::new_wood(&tables);
        set_stats.level = 100;
        set_stats.sex = 0;
        set_stats.strength = 500;
        set_stats.dexterity = 500;
        set_stats.series = 0; // Kim
        for (i, gid) in (186..=189).enumerate() {
            let mut piece = cat.make_gold_equip_by_id(gid, 800 + i as u32, 42).unwrap();
            // Force non-accruing series to prove full-set unlocks all 3 hidden lines regardless of Five Elements
            piece.series = 0;
            piece.req_sex = None;
            let uid = piece.uid;
            set_stats.add_to_bag(piece).unwrap();
            set_stats.equip_from_bag(uid, &tables).unwrap();
        }
        let worn_set_slots: Vec<usize> = set_stats
            .equipped
            .iter()
            .enumerate()
            .filter_map(|(s, o)| o.as_ref().filter(|it| it.gold_set_id == 37).map(|_| s))
            .collect();
        assert_eq!(worn_set_slots.len(), 4);
        for s in &worn_set_slots {
            assert_eq!(set_stats.equip_active_count(*s), 3, "slot {s} should be fully active");
        }

        // Remove 1 piece -> no longer full set -> drops back to normal Five Elements activation (0)
        set_stats.unequip_slot(worn_set_slots[0], &tables).unwrap();
        assert_eq!(set_stats.equip_active_count(worn_set_slots[1]), 0);

        // Verify param3 specific skill bonus applies only to matching skill_id when active
        stats.learn_magic(staff_skill_id, 5);
        stats.learn_magic(45, 5);
        // Activate weapon slot's hidden lines by setting full set on staff for this check
        if let Some(w) = stats.equipped[2].as_mut() {
            w.gold_set_id = 999;
            w.gold_set_total = 1;
        }
        assert_eq!(
            stats.effective_skill_level(staff_skill_id, &tables),
            5 + staff_skill_bonus
        );
        assert_eq!(stats.effective_skill_level(45, &tables), 5);
    }
}
