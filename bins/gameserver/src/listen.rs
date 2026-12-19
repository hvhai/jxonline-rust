use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use jx_data::DataRoot;
use jx_role::net::read_line_capped;
use jx_role::{
    ClientError, GoddessClient, GsToBishop, ItemData, MagicLineData, QuickPotionRef, RoleData,
    SkillData, SkillStateData, EQUIP_SLOTS, SCHEMA_VERSION,
};

use crate::bishop_link::{spawn_bishop_link, PendingTicket};

use crate::combat::{
    apply_deadly_strike, build_npcs, check_hit_target, damage_roll, scene_dist, tick_npcs, NpcDeathEvent,
    NpcGoldTemplateTable, NpcInstance, NpcState, NpcTemplateTable,
};
use crate::item::{
    GroundItem, GroundKind, ItemCatalog, ItemInstance, MagicLine, PotionTemplate,
    EQUIP_SLOT_COUNT, ITEM_GENRE_MAGIC, ITEM_GENRE_MEDICINE, ITEM_GENRE_TOWNPORTAL,
};
use crate::lua_vm::{LuaDialog, ScriptOutcome, ScriptPlayerView};
use crate::player::{
    AbradeKind, CharacterStats, MoveState, PlayerSkill, PlayerTables, SkillStateEntry, StatKind,
};
use crate::quest_guide::QuestGuideIndex;
use crate::region::LoadedMap;

const TICK: Duration = Duration::from_millis(1000 / 18);

pub(crate) enum ActiveDialog {
    Talk {
        script: String,
        pages: Vec<String>,
        cursor: usize,
        callback: String,
    },
    Select {
        script: String,
        options: Vec<(String, String)>,
    },
}

pub(crate) struct Role {
    pub name: String,
    pub world: i32,
    pub x: i32,
    pub y: i32,
    pub stats: CharacterStats,
    pub stat_dirty: bool,
    pub inv_dirty: bool,
    pub last_combat_tick: u64,
    pub last_trap_id: u32,
    pub dialog: Option<ActiveDialog>,
    pub pending_events: Vec<String>,
    pub pending_msgs: Vec<String>,
    pub pending_warp: Option<(i32, i32, i32)>,
    /// Active StoreBox session opened via NPC/Object `OpenBox()` at `(world, x, y)`.
    pub open_box_at: Option<(i32, i32, i32)>,
    /// Active NPC Shop session opened via NPC `Sale()` at `(world, x, y)`.
    pub open_shop_at: Option<(i32, i32, i32)>,
    /// Active `shop_id` from `buysell.txt` for the currently open NPC shop (`0` if none).
    pub open_shop_id: i32,
    /// Active Kỳ Trân Các session (only allowed while `fight_state == 0`).
    pub open_ktc: bool,
    /// Active toggleable aura skill (`(skill_id, level)`) toggled via `cast <sid>` when `is_aura` is set in `Skills.txt`.
    pub active_aura: Option<(u16, i32)>,
    /// Anti-cheat timing for movement and attacks (server wall clock).
    pub last_move_at: Option<Instant>,
    pub last_attack_at: Option<Instant>,
    /// Party id from `World.teams` (0 = no party). Set only by `team::apply`.
    pub team_id: u32,
}

impl Role {
    pub(crate) fn is_near_open_box(&self) -> bool {
        let Some((w, x, y)) = self.open_box_at else {
            return false;
        };
        w == self.world && scene_dist(self.x, self.y, x, y) <= 220.0
    }

    pub(crate) fn is_near_open_shop(&self) -> bool {
        let Some((w, x, y)) = self.open_shop_at else {
            return false;
        };
        w == self.world && scene_dist(self.x, self.y, x, y) <= 420.0
    }

    pub(crate) fn can_buy_shop(&self) -> bool {
        self.is_near_open_shop() || (self.open_ktc && self.stats.fight_state == 0)
    }

    pub(crate) fn is_movement_locked(&self) -> bool {
        self.open_box_at.is_some()
            || self.open_shop_at.is_some()
            || self.open_ktc
            || self.dialog.is_some()
    }
}

fn item_to_data(it: &ItemInstance) -> ItemData {
    ItemData {
        uid: it.uid,
        name: it.name.clone(),
        genre: it.genre,
        count: it.count,
        detail: it.detail,
        particular: it.particular,
        series: it.series,
        level: it.level,
        req_level: it.req_level,
        req_sex: it.req_sex,
        req_str: it.req_str,
        req_dex: it.req_dex,
        req_faction: it.req_faction,
        quality: it.quality,
        price: it.price,
        icon: it.icon.clone(),
        obj_idx: it.obj_idx,
        min_dmg: it.min_dmg,
        max_dmg: it.max_dmg,
        defense: it.defense,
        attack_rating_pct: it.attack_rating_pct,
        durability: it.durability,
        max_durability: it.max_durability,
        width: it.width.max(1),
        height: it.height.max(1),
        grid_x: it.grid_x,
        grid_y: it.grid_y,
        grid_tab: it.grid_tab,
        gold_id: it.gold_id,
        gold_set_id: it.gold_set_id,
        gold_set_total: it.gold_set_total,
        magic: it
            .magic
            .iter()
            .map(|m| MagicLineData {
                attr_id: m.attr_id,
                val: m.val,
                param3: m.param3,
            })
            .collect(),
    }
}

fn item_from_data(d: &ItemData, catalog: &ItemCatalog) -> ItemInstance {
    let mut it = ItemInstance {
        uid: d.uid,
        name: d.name.clone(),
        genre: d.genre,
        count: d.count.max(1),
        detail: d.detail,
        particular: d.particular,
        series: d.series,
        level: d.level,
        req_level: d.req_level,
        req_sex: d.req_sex,
        req_str: d.req_str,
        req_dex: d.req_dex,
        req_faction: d.req_faction,
        quality: d.quality,
        price: d.price,
        icon: d.icon.clone(),
        obj_idx: d.obj_idx,
        min_dmg: d.min_dmg,
        max_dmg: d.max_dmg,
        defense: d.defense,
        attack_rating_pct: d.attack_rating_pct,
        durability: d.durability,
        max_durability: d.max_durability,
        width: d.width.max(1),
        height: d.height.max(1),
        grid_x: d.grid_x,
        grid_y: d.grid_y,
        grid_tab: d.grid_tab,
        gold_id: d.gold_id,
        gold_set_id: d.gold_set_id,
        gold_set_total: d.gold_set_total,
        magic: d
            .magic
            .iter()
            .map(|m| MagicLine {
                attr_id: m.attr_id,
                val: m.val,
                param3: m.param3,
            })
            .collect(),
        magic_times: Vec::new(),
    };
    catalog.hydrate_item(&mut it);
    it
}

impl Role {
    pub(crate) fn to_role_data(&self, account: &str) -> RoleData {
        let mut equipped = [const { None }; EQUIP_SLOTS];
        for (dst, src) in equipped.iter_mut().zip(self.stats.equipped.iter()) {
            *dst = src.as_ref().map(item_to_data);
        }
        RoleData {
            version: SCHEMA_VERSION,
            name: self.name.clone(),
            account: account.to_ascii_lowercase(),
            world: self.world,
            x: self.x,
            y: self.y,
            rev_pos: self.stats.rev_pos,
            series: self.stats.series,
            sex: self.stats.sex,
            level: self.stats.level,
            exp: self.stats.exp,
            next_exp: self.stats.next_exp,
            life: self.stats.life,
            life_max: (self.stats.life_max - self.stats.equip_hp_bonus).max(1),
            mana: self.stats.mana,
            mana_max: (self.stats.mana_max - self.stats.equip_mp_bonus).max(1),
            stamina: self.stats.stamina,
            stamina_max: (self.stats.stamina_max - self.stats.equip_sp_bonus).max(1),
            strength: self.stats.strength,
            dexterity: self.stats.dexterity,
            vitality: self.stats.vitality,
            energy: self.stats.energy,
            attr_points: self.stats.attr_points,
            skill_points: self.stats.skill_points,
            faction: self.stats.faction.clone(),
            camp: self.stats.camp,
            // A party changes cur_camp only while it lasts; parties are not saved (spec R7).
            cur_camp: if self.team_id != 0 { self.stats.camp } else { self.stats.cur_camp },
            rank: self.stats.rank,
            cash: self.stats.cash,
            fight_state: self.stats.fight_state,
            skills: self
                .stats
                .skills
                .iter()
                .map(|s| SkillData {
                    id: s.id,
                    level: s.level,
                })
                .collect(),
            tasks: self
                .stats
                .tasks
                .iter()
                .map(|(&k, &v)| (k, v))
                .collect::<BTreeMap<_, _>>(),
            task_temps: self
                .stats
                .task_temps
                .iter()
                .map(|(&k, &v)| (k, v))
                .collect::<BTreeMap<_, _>>(),
            event_items: self
                .stats
                .event_items
                .iter()
                .map(|(k, &v)| (k.clone(), v))
                .collect::<BTreeMap<_, _>>(),
            notes: self.stats.notes.clone(),
            equipped,
            bag: self.stats.bag.iter().map(item_to_data).collect(),
            store_box: self.stats.store_box.iter().map(item_to_data).collect(),
            store_cash: self.stats.store_cash,
            portals: self.stats.portals,
            quick_potions: self.stats.quick_potions,
            lead_level: self.stats.lead_level,
            lead_exp: self.stats.lead_exp,
            skill_states: self
                .stats
                .skill_states
                .iter()
                .filter(|s| s.remaining_frames > 0)
                .map(|s| SkillStateData {
                    skill_id: s.skill_id,
                    level: s.level,
                    remaining_frames: s.remaining_frames,
                })
                .collect(),
            saved_at_unix: 0,
        }
    }

    pub(crate) fn from_role_data(
        data: &RoleData,
        tables: &PlayerTables,
        catalog: &ItemCatalog,
        obstacles: &HashMap<(i32, i32, i32), jx_data::Obstacles>,
        default_spawn: (i32, i32, i32),
    ) -> Self {
        let mut equipped = [const { None }; EQUIP_SLOT_COUNT];
        for (dst, src) in equipped.iter_mut().zip(data.equipped.iter()) {
            *dst = src.as_ref().map(|it| item_from_data(it, catalog));
        }
        let mut stats = CharacterStats::new_wood(tables);
        stats.series = data.series.min(4);
        stats.sex = data.sex;
        stats.level = data.level.clamp(1, 200);
        stats.exp = data.exp.max(0);
        stats.next_exp = if data.next_exp > 0 {
            data.next_exp
        } else {
            tables.next_exp(stats.level)
        };
        stats.life_max = data.life_max.max(1);
        stats.mana_max = data.mana_max.max(1);
        stats.stamina_max = data.stamina_max.max(1);
        stats.strength = data.strength.max(1);
        stats.dexterity = data.dexterity.max(1);
        stats.vitality = data.vitality.max(1);
        stats.energy = data.energy.max(1);
        stats.attr_points = data.attr_points.max(0);
        stats.skill_points = data.skill_points.max(0);
        stats.faction = data.faction.clone();
        stats.camp = data.camp;
        stats.cur_camp = data.cur_camp;
        if stats.camp == 0 && !stats.faction.is_empty() {
            let c = crate::player::faction_camp(&stats.faction);
            stats.camp = c;
            stats.cur_camp = c;
        }
        stats.rank = data.rank;
        stats.cash = data.cash.max(0);
        stats.rev_pos = data.rev_pos;
        stats.fight_state = data.fight_state;
        stats.skills = data
            .skills
            .iter()
            .map(|s| PlayerSkill {
                id: s.id,
                level: s.level,
            })
            .collect();
        for &(basic, lv) in &[(53u16, 1), (1, 1), (2, 1)] {
            if !stats.skills.iter().any(|s| s.id == basic) {
                stats.skills.push(PlayerSkill { id: basic, level: lv });
            }
        }
        stats.tasks = data.tasks.iter().map(|(&k, &v)| (k, v)).collect();
        stats.task_temps = data.task_temps.iter().map(|(&k, &v)| (k, v)).collect();
        stats.event_items = data.event_items.iter().map(|(k, &v)| (k.clone(), v)).collect();
        stats.notes = data.notes.clone();
        stats.equipped = equipped;
        stats.bag = data.bag.iter().map(|it| item_from_data(it, catalog)).collect();
        stats.store_box = data.store_box.iter().map(|it| item_from_data(it, catalog)).collect();
        stats.ensure_grids_placed();
        stats.store_cash = data.store_cash.max(0);
        stats.portals = data.portals.max(0);
        stats.lead_level = data.lead_level.clamp(1, crate::player::MAX_LEAD_LEVEL);
        stats.lead_exp = data.lead_exp.max(0);
        if data.quick_potions.iter().all(Option::is_none) {
            for d in 0..=2u8 {
                let lv = stats
                    .bag
                    .iter()
                    .find(|i| i.genre == ITEM_GENRE_MEDICINE && i.detail == d as u16 && i.count > 0)
                    .map(|i| i.level)
                    .unwrap_or(1);
                stats.quick_potions[d as usize] = Some(QuickPotionRef { genre: ITEM_GENRE_MEDICINE, detail: d, level: lv });
            }
        } else {
            stats.quick_potions = data.quick_potions;
        }
        stats.equip_hp_bonus = 0;
        stats.equip_mp_bonus = 0;
        stats.equip_sp_bonus = 0;
        stats.equip_ws_bonus = 0;
        stats.equip_speed_bonus = 0;
        stats.walk_speed = tables.walk_speed;
        stats.run_speed = tables.run_speed;
        stats.skill_states = data
            .skill_states
            .iter()
            .filter(|s| s.skill_id > 0 && s.level > 0 && s.remaining_frames > 0)
            .map(|s| SkillStateEntry {
                skill_id: s.skill_id,
                level: s.level,
                remaining_frames: s.remaining_frames,
            })
            .collect();
        stats.recalc_equip_bonuses(tables);

        let ((rx, ry), cell, dx, dy) = jx_data::locate_with_offset(data.x, data.y);
        let pos_valid = (data.x != 0 || data.y != 0)
            && obstacles
                .get(&(data.world, rx, ry))
                .is_some_and(|g| !jx_data::is_blocked_at(g, cell, dx, dy));
        let (mut world_id, mut x, mut y) = if pos_valid {
            (data.world, data.x, data.y)
        } else {
            default_spawn
        };

        if data.life <= 0 {
            world_id = default_spawn.0;
            x = default_spawn.1;
            y = default_spawn.2;
            stats.life = stats.life_max;
            stats.mana = stats.mana_max;
            stats.stamina = stats.stamina_max;
        } else {
            stats.life = data.life.clamp(1, stats.life_max);
            stats.mana = data.mana.clamp(0, stats.mana_max);
            stats.stamina = data.stamina.clamp(0, stats.stamina_max);
        }

        Self {
            name: data.name.clone(),
            world: world_id,
            x,
            y,
            stats,
            stat_dirty: false,
            inv_dirty: false,
            last_combat_tick: 0,
            last_trap_id: 0,
            dialog: None,
            pending_events: Vec::new(),
            pending_msgs: Vec::new(),
            pending_warp: None,
            open_box_at: None,
            open_shop_at: None,
            open_shop_id: 0,
            open_ktc: false,
            active_aura: None,
            last_move_at: None,
            last_attack_at: None,
            team_id: 0,
        }
    }
}

pub(crate) struct Account {
    pub password: String,
    pub role: Option<Role>,
    pub active_session: Option<u64>,
}

struct SaveJob {
    data: RoleData,
    unlock: bool,
    reply: Option<mpsc::SyncSender<Result<(), String>>>,
}

#[derive(Debug, Clone)]
pub struct MapObjInstance {
    pub id: u32,
    pub world: i32,
    pub x: i32,
    pub y: i32,
    pub data_id: i32,
    pub dir: i16,
    pub name: String,
    pub script: String,
}

fn build_map_objs(root: &DataRoot, maps: &[LoadedMap]) -> Vec<MapObjInstance> {
    let mut obj_names: HashMap<i32, String> = HashMap::new();
    if let Ok(txt) = root.read_text(r"\settings\obj\ObjData.txt") {
        let mut lines = txt.lines();
        if let Some(hdr_line) = lines.next() {
            let hdr: Vec<&str> = hdr_line.trim_end_matches('\r').split('\t').map(str::trim).collect();
            let col = |name: &str| hdr.iter().position(|h| h.eq_ignore_ascii_case(name));
            if let (Some(c_id), Some(c_name)) = (col("DataID"), col("Name")) {
                for line in lines {
                    let cols: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
                    let Ok(id) = cols.get(c_id).map(|s| s.trim()).unwrap_or("").parse::<i32>() else {
                        continue;
                    };
                    let nm = cols.get(c_name).map(|s| s.trim()).unwrap_or("");
                    if !nm.is_empty() {
                        obj_names.insert(id, nm.to_string());
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut next_id = 1u32;
    for m in maps {
        for o in &m.objs {
            if o.script.trim().is_empty() {
                continue;
            }
            let name = obj_names
                .get(&o.data_id)
                .cloned()
                .unwrap_or_default();
            out.push(MapObjInstance {
                id: next_id,
                world: m.id,
                x: o.x,
                y: o.y,
                data_id: o.data_id,
                dir: o.dir,
                name,
                script: o.script.clone(),
            });
            next_id += 1;
        }
    }
    out
}

pub(crate) struct World {
    pub(crate) accounts: Mutex<HashMap<String, Account>>,
    pub(crate) spawn_world: i32,
    pub(crate) spawn_x: i32,
    pub(crate) spawn_y: i32,
    pub(crate) frames: AtomicU64,
    next_session: AtomicU64,
    goddess: Option<Arc<GoddessClient>>,
    save_tx: Option<mpsc::Sender<SaveJob>>,
    tickets: Arc<Mutex<HashMap<String, PendingTicket>>>,
    online_count: Arc<AtomicU32>,
    bishop_tx: Option<mpsc::Sender<GsToBishop>>,
    pub(crate) root: Mutex<DataRoot>,
    pub(crate) player_tables: PlayerTables,
    pub(crate) loaded_worlds: HashMap<i32, (i32, i32)>,
    indoor_worlds: HashSet<i32>,
    /// (world, rev_id) -> (x, y) from `\settings\RevivePos.ini`
    revive_positions: HashMap<(i32, i32), (i32, i32)>,
    /// world -> first (x, y) entry in `\settings\RevivePos.ini`
    pub(crate) default_revive: HashMap<i32, (i32, i32)>,
    /// Strictly lock `accounts` BEFORE `npcs` BEFORE `ground_items`.
    pub(crate) npcs: Mutex<Vec<NpcInstance>>,
    map_objs: Vec<MapObjInstance>,
    gold_templates: NpcGoldTemplateTable,
    pub(crate) item_catalog: ItemCatalog,
    pub(crate) ground_items: Mutex<Vec<GroundItem>>,
    pub(crate) next_uid: AtomicU32,
    /// (world, region x, region y) -> obstacle kinds
    pub(crate) obstacles: HashMap<(i32, i32, i32), jx_data::Obstacles>,
    /// Server-authoritative player trade sessions.
    pub(crate) trades: Mutex<crate::trade::TradeManager>,
    /// In-memory parties. Lock order: accounts -> trades -> teams -> ground_items.
    pub(crate) teams: Mutex<crate::team::TeamManager>,
    /// In-flight ranged/thrown projectiles awaiting impact at `impact_tick` (18 FPS).
    pub(crate) projectiles: Mutex<Vec<PendingProjectile>>,
    /// (world, cell gx, cell gy) -> trap script ID
    traps: HashMap<(i32, i32, i32), u32>,
    /// Pak-style filename hash -> virtual Lua script path
    trap_scripts: HashMap<u32, String>,
    /// Towns/sects with gate-bounded non-combat safe zones: world_id -> walkable safe cells (gx, gy)
    pub(crate) safe_zones: HashMap<i32, HashSet<(i32, i32)>>,
    /// Trap IDs whose scripts toggle SetFightState(0 <-> 1)
    toggle_gate_tids: HashSet<u32>,
    /// Live NPC & doorway coordinate index for the F12 Quest Guide
    quest_guide: QuestGuideIndex,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingProjectile {
    pub acct: String,
    pub world_id: i32,
    pub npc_id: u32,
    pub skill_lv: i32,
    pub impact_tick: u64,
    pub player_ar: i32,
    pub seed: u64,
    pub aoe_radius: f64,
    pub uses_ar: bool,
    pub phys_base: i32,
    pub elem_base: i32,
    pub elem: Option<crate::player::SkillElement>,
    pub eval_dmg: crate::player::EvaluatedSkillDamage,
    pub prev_temps: [i32; 3],
}

fn load_revive_positions(root: &DataRoot) -> (HashMap<(i32, i32), (i32, i32)>, HashMap<i32, (i32, i32)>) {
    let mut exact = HashMap::new();
    let mut defaults = HashMap::new();
    let Ok(txt) = root.read_text(r"\settings\RevivePos.ini") else {
        return (exact, defaults);
    };
    let mut cur_world: Option<i32> = None;
    for raw in txt.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with("//") {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            cur_world = line[1..line.len() - 1].trim().parse::<i32>().ok();
            continue;
        }
        let Some(wid) = cur_world else { continue };
        let Some((k, v)) = line.split_once('=') else { continue };
        let Ok(rev_id) = k.trim().parse::<i32>() else { continue };
        let mut nums = v.split(',').filter_map(|p| p.trim().parse::<i32>().ok());
        let (Some(x), Some(y)) = (nums.next(), nums.next()) else { continue };
        exact.insert((wid, rev_id), (x, y));
        defaults.entry(wid).or_insert((x, y));
    }
    (exact, defaults)
}

impl World {
    fn validate_revive_candidate(&self, w: i32, x: i32, y: i32) -> Option<(i32, i32, i32)> {
        if !self.loaded_worlds.contains_key(&w) {
            return None;
        }
        let min_cells = if self.indoor_worlds.contains(&w) {
            1
        } else {
            MIN_OUTDOOR_OPEN_CELLS
        };
        find_nearest_open_walkable(&self.obstacles, w, x, y, min_cells, 64)
            .map(|(nx, ny)| (w, nx, ny))
    }

    fn resolve_revive_pos(&self, rev_world: i32, rev_id: i32, cur_world: i32) -> (i32, i32, i32) {
        if let Some(&(x, y)) = self.revive_positions.get(&(rev_world, rev_id)) {
            if let Some(pos) = self.validate_revive_candidate(rev_world, x, y) {
                return pos;
            }
        }
        if let Some(&(x, y)) = self.default_revive.get(&rev_world) {
            if let Some(pos) = self.validate_revive_candidate(rev_world, x, y) {
                return pos;
            }
        }
        if let Some(&(x, y)) = self.default_revive.get(&cur_world) {
            if let Some(pos) = self.validate_revive_candidate(cur_world, x, y) {
                return pos;
            }
        }
        if let Some(&(x, y)) = self.loaded_worlds.get(&rev_world) {
            if let Some(pos) = self.validate_revive_candidate(rev_world, x, y) {
                return pos;
            }
        }
        if let Some(&(x, y)) = self.loaded_worlds.get(&cur_world) {
            if let Some(pos) = self.validate_revive_candidate(cur_world, x, y) {
                return pos;
            }
        }
        (self.spawn_world, self.spawn_x, self.spawn_y)
    }
}

fn index_trap_scripts(root: &DataRoot) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    for rel in root.list_under("/script") {
        if !rel.to_ascii_lowercase().ends_with(".lua") {
            continue;
        }
        let vpath = format!("\\{}", rel.trim_start_matches('/').replace('/', "\\"));
        let gbk = jx_data::encode_gbk(&vpath);
        let id = jx_pak::file_name_to_id(&gbk);
        map.entry(id).or_insert(vpath);
    }
    map
}

fn parse_set_pos_args(code_line: &str) -> Option<(i32, i32)> {
    let idx = code_line.find("SetPos")?;
    let rest = &code_line[idx + "SetPos".len()..];
    let open = rest.find('(')?;
    let close = rest[open + 1..].find(')')?;
    let inner = &rest[open + 1..open + 1 + close];
    let (a, b) = inner.split_once(',')?;
    let x = a.trim().parse::<i32>().ok()?;
    let y = b.trim().parse::<i32>().ok()?;
    Some((x, y))
}

fn build_safe_zones(
    root: &DataRoot,
    maps: &[LoadedMap],
    trap_scripts: &HashMap<u32, String>,
) -> (HashMap<i32, HashSet<(i32, i32)>>, HashSet<u32>) {
    let mut toggle_in_seeds: HashMap<u32, Option<(i32, i32)>> = HashMap::new();
    for (&tid, vpath) in trap_scripts {
        let Ok(txt) = root.read_text(vpath) else { continue };
        let mut has_fight_0 = false;
        let mut has_fight_1 = false;
        let mut last_pos: Option<(i32, i32)> = None;
        let mut in_seed: Option<(i32, i32)> = None;
        for raw in txt.lines() {
            let code = raw.split("--").next().unwrap_or("");
            if let Some(pt) = parse_set_pos_args(code) {
                last_pos = Some(pt);
            }
            let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
            if compact.contains("SetFightState(0)") {
                has_fight_0 = true;
                if in_seed.is_none() {
                    in_seed = last_pos;
                }
            }
            if compact.contains("SetFightState(1)") {
                has_fight_1 = true;
            }
        }
        if has_fight_0 && has_fight_1 {
            toggle_in_seeds.insert(tid, in_seed);
        }
    }

    let toggle_gate_tids: HashSet<u32> = toggle_in_seeds.keys().copied().collect();
    let mut safe_zones = HashMap::new();

    for map in maps {
        let gate_cells: HashSet<(i32, i32)> = map
            .traps
            .iter()
            .filter(|(_, tid)| toggle_gate_tids.contains(tid))
            .map(|(&cell, _)| cell)
            .collect();
        if gate_cells.is_empty() {
            if let Some((cx, cy, radius)) = crate::map_spawns::dynamic_town_safe_zone(map.id) {
                let r_cells = (radius / 32).max(1);
                let gcx = cx.div_euclid(32);
                let gcy = cy.div_euclid(32);
                let r2 = (radius as i64) * (radius as i64);
                let mut safe = HashSet::new();
                for gy in (gcy - r_cells)..=(gcy + r_cells) {
                    for gx in (gcx - r_cells)..=(gcx + r_cells) {
                        let dx = (gx * 32 + 16 - cx) as i64;
                        let dy = (gy * 32 + 16 - cy) as i64;
                        if dx * dx + dy * dy <= r2 {
                            safe.insert((gx, gy));
                        }
                    }
                }
                if !safe.is_empty() {
                    safe_zones.insert(map.id, safe);
                }
            }
            continue;
        }

        let cell_raw = |gx: i32, gy: i32| -> Option<u8> {
            let rx = gx.div_euclid(16);
            let ry = gy.div_euclid(32);
            let cx = gx.rem_euclid(16) as usize;
            let cy = gy.rem_euclid(32) as usize;
            map.obstacles
                .get(&(rx, ry))
                .map(|g| jx_data::obstacle_raw(g, cx * 32 + cy))
        };
        let walk_s = |gx: i32, gy: i32| -> bool {
            cell_raw(gx, gy)
                .is_some_and(|raw| jx_data::raw_obstacle_kind(raw) == jx_data::OBSTACLE_NULL)
        };
        let edge_open = |raw: u8, dx: i32, dy: i32| -> bool {
            if jx_data::raw_obstacle_kind(raw) == jx_data::OBSTACLE_NULL {
                return true;
            }
            match jx_data::raw_obstacle_type(raw) {
                jx_data::OBSTACLE_TYPE_LT => matches!((dx, dy), (1, 0) | (0, 1)),
                jx_data::OBSTACLE_TYPE_RT => matches!((dx, dy), (-1, 0) | (0, 1)),
                jx_data::OBSTACLE_TYPE_LB => matches!((dx, dy), (1, 0) | (0, -1)),
                jx_data::OBSTACLE_TYPE_RB => matches!((dx, dy), (-1, 0) | (0, -1)),
                _ => false,
            }
        };
        let can_step = |ux: i32, uy: i32, dx: i32, dy: i32| -> bool {
            let (Some(ru), Some(rv)) = (cell_raw(ux, uy), cell_raw(ux + dx, uy + dy)) else {
                return false;
            };
            edge_open(ru, dx, dy) && edge_open(rv, -dx, -dy)
        };

        let mut barrier = HashSet::with_capacity(gate_cells.len() * 9);
        for &(gx, gy) in &gate_cells {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    barrier.insert((gx + dx, gy + dy));
                }
            }
        }

        let mut seeds = Vec::new();
        let present_tids: HashSet<u32> = map
            .traps
            .values()
            .copied()
            .filter(|tid| toggle_gate_tids.contains(tid))
            .collect();
        for tid in present_tids {
            if let Some(Some(pt)) = toggle_in_seeds.get(&tid) {
                if walk_s(pt.0, pt.1) {
                    if !barrier.contains(pt) {
                        seeds.push(*pt);
                    } else {
                        'ring: for r in 1..=3 {
                            for dx in -r..=r {
                                for dy in -r..=r {
                                    let c = (pt.0 + dx, pt.1 + dy);
                                    if walk_s(c.0, c.1) && !barrier.contains(&c) {
                                        seeds.push(c);
                                        break 'ring;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if seeds.is_empty() {
            let sp = (map.spawn_x.div_euclid(32), map.spawn_y.div_euclid(32));
            if walk_s(sp.0, sp.1) && !barrier.contains(&sp) {
                seeds.push(sp);
            }
        }

        let mut safe: HashSet<(i32, i32)> = seeds.iter().copied().collect();
        let mut q: VecDeque<(i32, i32)> = seeds.into_iter().collect();
        while let Some((ux, uy)) = q.pop_front() {
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                let v = (ux + dx, uy + dy);
                if safe.contains(&v) || barrier.contains(&v) || !can_step(ux, uy, dx, dy) {
                    continue;
                }
                safe.insert(v);
                q.push_back(v);
            }
        }

        let halo_in: Vec<(i32, i32)> = barrier
            .difference(&gate_cells)
            .copied()
            .filter(|&(x, y)| {
                [(-1, 0), (1, 0), (0, -1), (0, 1)]
                    .iter()
                    .any(|&(dx, dy)| {
                        safe.contains(&(x + dx, y + dy)) && can_step(x + dx, y + dy, -dx, -dy)
                    })
            })
            .collect();
        safe.extend(halo_in);

        if !safe.is_empty() {
            safe_zones.insert(map.id, safe);
        }
    }

    (safe_zones, toggle_gate_tids)
}

fn sync_zone_fight_state(
    safe_zones: &HashMap<i32, HashSet<(i32, i32)>>,
    role: &mut Role,
) -> Option<&'static str> {
    let safe = safe_zones.get(&role.world)?;
    let cell = (role.x.div_euclid(32), role.y.div_euclid(32));
    let want = if safe.contains(&cell) { 0 } else { 1 };
    if role.stats.fight_state == want {
        return None;
    }
    role.stats.fight_state = want;
    role.stat_dirty = true;
    Some(if want != 0 {
        "Bạn đã rời khu an toàn trong thành (Chiến đấu — chạy sẽ tiêu hao thể lực)."
    } else {
        "Bạn đã vào khu an toàn trong thành (Phi chiến đấu — không thể chiến đấu, chạy không tốn thể lực)."
    })
}

/// General fight-state rule across map/script/warp transitions:
/// - When `role.world` has a `safe_zones` table, delegate to `sync_zone_fight_state`.
/// - When `role.world` has no `safe_zones` table (wilderness/cave maps like 195 Nhạn Đãng Sơn)
///   and the player moved from another map (`prev_world != role.world`) while previously in
///   non-combat state (`prev_fight_state == 0`) without the script explicitly enabling safe/peace
///   mode (`role.stats.fight_state == 0`), default to combat mode (`fight_state = 1`).
fn sync_world_transition_fight_state(
    safe_zones: &HashMap<i32, HashSet<(i32, i32)>>,
    prev_world: i32,
    prev_fight_state: i32,
    role: &mut Role,
) -> Option<&'static str> {
    if safe_zones.contains_key(&role.world) {
        return sync_zone_fight_state(safe_zones, role);
    }
    if prev_world != role.world && prev_fight_state == 0 && role.stats.fight_state == 0 {
        role.stats.fight_state = 1;
        role.stat_dirty = true;
    }
    None
}

pub fn serve(
    port: u16,
    root: DataRoot,
    maps: &[LoadedMap],
    player_tables: PlayerTables,
    goddess_addr: Option<String>,
    bishop_addr: Option<String>,
    public_host: String,
) -> std::io::Result<()> {
    let (spawn_world, spawn_x, spawn_y) = spawn_of(maps);
    let templates = NpcTemplateTable::load(&root);
    let gold_templates = NpcGoldTemplateTable::load(&root);
    let item_catalog = ItemCatalog::load(&root);
    let npc_instances = build_npcs(&root, maps, &templates);
    let map_objs = build_map_objs(&root, maps);
    let loaded_worlds: HashMap<i32, (i32, i32)> = maps.iter().map(|m| (m.id, (m.spawn_x, m.spawn_y))).collect();
    let (revive_positions, default_revive) = load_revive_positions(&root);
    let trap_scripts = index_trap_scripts(&root);
    let (safe_zones, toggle_gate_tids) = build_safe_zones(&root, maps, &trap_scripts);
    let quest_guide = QuestGuideIndex::build(&root, maps, &npc_instances, &trap_scripts);
    let traps: HashMap<(i32, i32, i32), u32> = maps
        .iter()
        .flat_map(|m| m.traps.iter().map(move |(&(gx, gy), &tid)| ((m.id, gx, gy), tid)))
        .collect();
    println!(
        "initialized {} npcs, {} items, {} traps ({} scripts indexed), computed safe zones for {} town maps",
        npc_instances.len(),
        item_catalog.templates.len(),
        traps.len(),
        trap_scripts.len(),
        safe_zones.len()
    );

    let (goddess, save_tx) = if let Some(addr) = goddess_addr {
        let owner_id = format!("gs-{port}-{}", std::process::id());
        let client = Arc::new(GoddessClient::new(&addr, owner_id));
        match client.ping() {
            Ok((roles, accts, locked)) => {
                let _ = client.unlock_all();
                println!("goddess: connected to {addr} ({accts} accounts, {roles} roles, {locked} locked)");
            }
            Err(err) => {
                eprintln!("goddess: not reachable at {addr} ({err}); will retry on demand and fallback to RAM if needed");
            }
        }
        let (tx, rx) = mpsc::channel::<SaveJob>();
        let bg_client = Arc::clone(&client);
        thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                let res = bg_client
                    .save_role(job.data, job.unlock)
                    .map_err(|e| e.to_string());
                if let Some(reply) = job.reply {
                    let _ = reply.send(res);
                } else if let Err(err) = res {
                    eprintln!("goddess autosave failed: {err}");
                }
            }
        });
        (Some(client), Some(tx))
    } else {
        println!("goddess: disabled (running with RAM-only accounts)");
        (None, None)
    };

    let tickets: Arc<Mutex<HashMap<String, PendingTicket>>> = Arc::new(Mutex::new(HashMap::new()));
    let online_count = Arc::new(AtomicU32::new(0));
    let bishop_tx = bishop_addr.map(|addr| {
        let mut map_ids: Vec<i32> = loaded_worlds.keys().copied().collect();
        map_ids.sort_unstable();
        spawn_bishop_link(
            addr,
            format!("gs-{port}"),
            public_host,
            port,
            map_ids,
            500,
            Arc::clone(&tickets),
            Arc::clone(&online_count),
        )
    });
    if bishop_tx.is_none() {
        println!("bishop: disabled");
    }

    let world = Arc::new(World {
        accounts: Mutex::new(HashMap::new()),
        spawn_world,
        spawn_x,
        spawn_y,
        frames: AtomicU64::new(0),
        next_session: AtomicU64::new(1),
        goddess,
        save_tx,
        tickets,
        online_count,
        bishop_tx,
        root: Mutex::new(root),
        player_tables,
        loaded_worlds,
        indoor_worlds: maps.iter().filter(|m| m.indoor).map(|m| m.id).collect(),
        revive_positions,
        default_revive,
        obstacles: maps
            .iter()
            .flat_map(|m| m.obstacles.iter().map(move |(k, g)| ((m.id, k.0, k.1), g.clone())))
            .collect(),
        traps,
        trap_scripts,
        safe_zones,
        toggle_gate_tids,
        quest_guide,
        npcs: Mutex::new(npc_instances),
        map_objs,
        gold_templates,
        item_catalog,
        ground_items: Mutex::new(Vec::new()),
        next_uid: AtomicU32::new(1),
        trades: Mutex::new(crate::trade::TradeManager::default()),
        teams: Mutex::new(crate::team::TeamManager::default()),
        projectiles: Mutex::new(Vec::new()),
    });
    crate::admin::spawn(Arc::clone(&world));
    let listen_host = std::env::var("JX_GS_LISTEN_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let listener = TcpListener::bind((listen_host.as_str(), port))?;
    listener.set_nonblocking(true)?;
    println!("listening {listen_host}:{port}");
    println!("entry:  token <handoff-token> (login via bishop gateway only)");
    println!("spawn world {spawn_world} at {spawn_x},{spawn_y}");

    let max_conns: usize = std::env::var("JX_MAX_CONNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(512)
        .max(1);
    let active_conns = Arc::new(AtomicU32::new(0));
    let started = Instant::now();
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if active_conns.fetch_add(1, Ordering::Relaxed) as usize >= max_conns {
                    active_conns.fetch_sub(1, Ordering::Relaxed);
                    drop(stream);
                } else {
                    let world = Arc::clone(&world);
                    let guard = Arc::clone(&active_conns);
                    thread::spawn(move || {
                        if let Err(err) = client(stream, world) {
                            eprintln!("client: {err}");
                        }
                        guard.fetch_sub(1, Ordering::Relaxed);
                    });
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(err) => return Err(err),
        }
        {
            let now = world.frames.fetch_add(1, Ordering::Relaxed) + 1;
            let mut autosave_batch: Vec<RoleData> = Vec::new();
            let mut accounts = world.accounts.lock().expect("accounts");
            for acc in accounts.values_mut() {
                if let Some(role) = acc.role.as_mut() {
                    if role.stats.tick_potions() {
                        role.stat_dirty = true;
                    }
                    if role.stats.tick_skill_states() {
                        role.stat_dirty = true;
                    }
                }
            }
            if now % 10 == 0 {
                for acc in accounts.values_mut() {
                    if let Some(role) = acc.role.as_mut() {
                        role.stats.tick_update();
                        role.stat_dirty = true;
                    }
                }
            }
            if now % 20 == 0 {
                for acc in accounts.values_mut() {
                    if let Some(role) = acc.role.as_mut() {
                        let in_combat = now < role.last_combat_tick.saturating_add(54);
                        if role.stats.tick_regen(in_combat) {
                            role.stat_dirty = true;
                        }
                    }
                }
            }
            if now % (18 * 30) == 0 && world.save_tx.is_some() {
                for (acct_name, acc) in accounts.iter() {
                    if let Some(role) = acc.role.as_ref() {
                        autosave_batch.push(role.to_role_data(acct_name));
                    }
                }
            }
            let poison_deaths = {
                let mut npcs = world.npcs.lock().expect("npcs");
                let mut ground = world.ground_items.lock().expect("ground_items");
                let mut deaths = {
                    let root = world.root.lock().expect("root");
                    crate::aura::tick_auras(
                        now,
                        &root,
                        &world.player_tables,
                        &world.safe_zones,
                        &mut accounts,
                        &mut npcs,
                    )
                };
                deaths.extend(tick_npcs(
                    now,
                    &mut accounts,
                    &mut npcs,
                    &world.gold_templates,
                    &mut ground,
                    &world.next_uid,
                    &world.obstacles,
                    &world.safe_zones,
                ));
                deaths
            };
            drop(accounts);
            for ev in &poison_deaths {
                finalize_background_npc_death(&world, now, ev);
            }
            tick_projectiles(&world, now);
            crate::trade::tick(&world, now);
            crate::team::tick(&world, now);
            for data in autosave_batch {
                queue_save_data(&world, data);
            }
            if now % 90 == 0 {
                let mut ground = world.ground_items.lock().expect("ground_items");
                ground.retain(|g| now.saturating_sub(g.spawned_tick) <= 18 * 180);
            }
            if now % (18 * 30) == 0 {
                println!("tick {}  up {}s", now, started.elapsed().as_secs());
            }
        }
        thread::sleep(TICK);
    }
}

fn spawn_of(maps: &[LoadedMap]) -> (i32, i32, i32) {
    if let Some(map) = maps.iter().find(|map| map.id == 53) {
        return (map.id, map.spawn_x, map.spawn_y);
    }
    if let Some(map) = maps.first() {
        return (map.id, map.spawn_x, map.spawn_y);
    }
    (0, 0, 0)
}

fn queue_save_data(world: &World, data: RoleData) {
    if let Some(tx) = &world.save_tx {
        let _ = tx.send(SaveJob {
            data,
            unlock: false,
            reply: None,
        });
    }
}

fn save_role_sync(world: &World, data: RoleData, unlock: bool) -> Result<(), String> {
    let Some(tx) = &world.save_tx else {
        return Err("goddess disabled".into());
    };
    let (rtx, rrx) = mpsc::sync_channel(1);
    tx.send(SaveJob {
        data,
        unlock,
        reply: Some(rtx),
    })
    .map_err(|_| "saver thread stopped".to_string())?;
    rrx.recv().map_err(|_| "saver worker dropped reply".to_string())?
}

fn save_account_snapshot(world: &World, acct_name: &str) {
    if world.save_tx.is_none() {
        return;
    }
    let data = {
        let accounts = world.accounts.lock().expect("accounts");
        accounts
            .get(acct_name)
            .and_then(|a| a.role.as_ref())
            .map(|r| r.to_role_data(acct_name))
    };
    if let Some(data) = data {
        queue_save_data(world, data);
    }
}

/// Runs the NPC's `OnDeath` Lua script (if any) without holding `accounts` or `npcs` locks,
/// commits the resulting `stats` snapshot back to the killer's role, and returns any
/// death messages plus whether learned skills changed.
fn run_ondeath_script(world: &World, ev: &NpcDeathEvent) -> (Vec<String>, bool) {
    if ev.script.is_empty() {
        return (Vec::new(), false);
    }
    let Ok((outcome, snap)) = run_role_script(world, &ev.acct, &ev.script, "OnDeath") else {
        return (Vec::new(), false);
    };
    let mut death_msgs = outcome.messages;
    let death_skills_changed = outcome.skills_changed;
    let mut accounts = world.accounts.lock().expect("accounts");
    if let Some(role) = accounts.get_mut(&ev.acct).and_then(|a| a.role.as_mut()) {
        role.stats = snap.stats;
        for (idx, (tid, label)) in [(28, "Mộc Cọc"), (29, "Bao Cát"), (30, "Mộc Nhân")]
            .iter()
            .enumerate()
        {
            let cur = role.stats.task_temps.get(tid).copied().unwrap_or(0);
            if cur > ev.prev_temps[idx] {
                if cur >= 50 {
                    let suffix = if *tid == 30 { " để học Khinh Công!" } else { "." };
                    death_msgs.push(format!(
                        "Đã hoàn thành 50/50 {label}! Hãy quay lại gặp Võ Sư{suffix}"
                    ));
                } else {
                    death_msgs.push(format!("Luyện công {label}: {cur}/50"));
                }
            }
        }
    }
    (death_msgs, death_skills_changed)
}

/// Unified post-death rewards for any kill path (direct hit, AOE splash, or Poison DoT):
/// awards combat EXP + level-ups, Dã Tẩu progress, money/equip drops, `OnDeath` messages,
/// updated skill list, and F12 quest guide lines. Caller holds `accounts` lock (`npcs` unlocked).
fn apply_npc_death_rewards(
    world: &World,
    now: u64,
    role: &mut Role,
    ev: &NpcDeathEvent,
    party_exp: Option<(i32, i32)>,
    death_msgs: Vec<String>,
    death_skills_changed: bool,
    out: &mut String,
) {
    // `party_exp` is the killer's share from `team::share_kill_exp` (spec R6); None = solo kill.
    let (gained, levels) = match party_exp {
        Some(share) => share,
        None => {
            let exp_mult = role.stats.exp_multiplier();
            let exp_pct = role.stats.exp_bonus_pct();
            role.stats.add_combat_exp(
                (ev.exp.saturating_mul(exp_mult) as i64 * (100 + exp_pct) as i64 / 100) as i32,
                ev.npc_level as i32,
                &world.player_tables,
            )
        }
    };
    out.push_str(&format!("kill {} {gained} {levels}\n", ev.npc_id));
    if gained > 0 {
        let display_npc = {
            let root = world.root.lock().expect("root");
            crate::combat::translate_npc_name_vi(&root, &ev.npc_name)
        };
        out.push_str(&format!(
            "msg Đánh bại {display_npc}, nhận được {gained} điểm kinh nghiệm!\n"
        ));
    }
    if levels > 0 {
        out.push_str(&format!(
            "msg Chúc mừng bạn đã lên cấp {}!\n",
            role.stats.level
        ));
    }
    datau_on_kill(role, out);
    if ev.has_drops || ev.npc_elite > 0 {
        let seed = now ^ ((ev.npc_id as u64) << 16) ^ (ev.npc_x as u64);
        let df = (!ev.drop_rate_file.is_empty()).then_some(ev.drop_rate_file.as_str());
        let money_amt = world
            .item_catalog
            .roll_money_drop_for_world(ev.npc_world, df, ev.npc_level, seed);
        let mut drops_to_spawn = Vec::new();
        let mut drop_notice = String::new();
        if money_amt > 0 {
            let money_id = world.next_uid.fetch_add(1, Ordering::Relaxed);
            drops_to_spawn.push(GroundItem {
                id: money_id,
                world: ev.npc_world,
                x: ev.npc_x,
                y: ev.npc_y,
                spawned_tick: now,
                kind: GroundKind::Money(money_amt),
            });
            drop_notice = format!("Rơi {money_amt} lượng bạc");
        }
        let item_uid = world.next_uid.fetch_add(1, Ordering::Relaxed);
        let rolled_item = world
            .item_catalog
            .roll_equip_drop_for_world_with_luck(
                ev.npc_world,
                df,
                ev.npc_level,
                role.stats.lucky(),
                item_uid,
                seed ^ 0x9933,
            );
        if let Some(item) = rolled_item {
            let ((rx, ry), cell, dx, dy) =
                jx_data::locate_with_offset(ev.npc_x + 28, ev.npc_y + 20);
            let offset_ok = world
                .obstacles
                .get(&(ev.npc_world, rx, ry))
                .is_some_and(|g| !jx_data::is_blocked_at(g, cell, dx, dy));
            let (ix, iy) = if offset_ok && money_amt > 0 {
                (ev.npc_x + 28, ev.npc_y + 20)
            } else {
                (ev.npc_x, ev.npc_y)
            };
            if drop_notice.is_empty() {
                drop_notice = format!("Rơi [{}]", item.name);
            } else {
                drop_notice.push_str(&format!(" và [{}]", item.name));
            }
            drops_to_spawn.push(GroundItem {
                id: item_uid,
                world: ev.npc_world,
                x: ix,
                y: iy,
                spawned_tick: now,
                kind: GroundKind::Item(item),
            });
        }
        if !drops_to_spawn.is_empty() {
            {
                let mut ground = world.ground_items.lock().expect("ground_items");
                ground.extend(drops_to_spawn);
            }
            out.push_str(&format!(
                "msg {drop_notice} — bấm chuột vào vật phẩm để nhặt!\n"
            ));
        }
    }
    for m in death_msgs {
        out.push_str(&format!("msg {}\n", clean_line(&m)));
    }
    if death_skills_changed {
        out.push_str(&role.stats.skill_lines(&world.player_tables));
        out.push_str("skills_end\n");
    }
    out.push_str(&world.quest_guide.protocol_lines(role.world, &role.stats));
    role.stat_dirty = true;
}

/// Party EXP share of a kill. Caller holds `accounts`; this takes `teams` (lock order).
fn party_kill_exp(world: &World, accounts: &mut HashMap<String, Account>, ev: &NpcDeathEvent) -> Option<(i32, i32)> {
    let teams = world.teams.lock().expect("teams");
    crate::team::share_kill_exp(
        &mut crate::team::People::new(accounts),
        &teams,
        &world.player_tables,
        &ev.acct,
        ev.exp,
        ev.npc_level as i32,
        (ev.npc_world, ev.npc_x, ev.npc_y),
    )
}

/// Completes a background kill (Poison DoT tick, AOE splash kill, or delayed projectile kill)
/// with NO locks held, queueing all protocol lines onto `role.pending_events` and persisting the snapshot.
fn finalize_background_npc_death(world: &World, now: u64, ev: &NpcDeathEvent) {
    let (death_msgs, death_skills_changed) = run_ondeath_script(world, ev);
    let mut buf = String::new();
    {
        let mut accounts = world.accounts.lock().expect("accounts");
        let party_exp = party_kill_exp(world, &mut accounts, ev);
        if let Some(role) = accounts.get_mut(&ev.acct).and_then(|a| a.role.as_mut()) {
            apply_npc_death_rewards(
                world,
                now,
                role,
                ev,
                party_exp,
                death_msgs,
                death_skills_changed,
                &mut buf,
            );
            for line in buf.lines() {
                role.pending_events.push(line.to_string());
            }
        }
    }
    save_account_snapshot(world, &ev.acct);
}

/// Applies the skill's own element effect, then the equipment elemental channels
/// (`KNpcAttribModify::AddFire/Cold/Lighting/PoisonDamageV`) snapshotted at cast time.
fn apply_skill_element_effect(
    target: &mut crate::combat::NpcInstance,
    now: u64,
    skill_lv: i32,
    eval_dmg: &crate::player::EvaluatedSkillDamage,
    elem: Option<crate::player::SkillElement>,
    base: i32,
) -> i32 {
    let skill_dmg = apply_skill_element_effect_inner(target, now, skill_lv, eval_dmg, elem, base);
    skill_dmg + apply_equip_elem_effect(target, now, eval_dmg)
}

/// Each equipment channel is resisted separately (`KNpc::CalcDamage` per `DAMAGE_TYPE`).
/// Cold slows for `defNORMAL_COLD_TIME` (60) frames; poison deals per-tick damage for
/// `defPOISON_DAMAGE_TIME` (60) frames every `defPOISON_DAMAGE_INTERVAL` (10) frames and is mixed
/// with any existing poison (`KNpcAttribModify::MixPoisonDamage`).
fn apply_equip_elem_effect(
    target: &mut crate::combat::NpcInstance,
    now: u64,
    eval_dmg: &crate::player::EvaluatedSkillDamage,
) -> i32 {
    use crate::player::SkillElement;
    const COLD_TIME: u64 = 60;
    const POISON_TIME: u64 = 60;
    const POISON_INTERVAL: u64 = 10;
    let mut extra = 0;
    if eval_dmg.eq_fire > 0 {
        extra += target.apply_resist(eval_dmg.eq_fire, Some(SkillElement::Fire));
    }
    if eval_dmg.eq_light > 0 {
        extra += target.apply_resist(eval_dmg.eq_light, Some(SkillElement::Light));
    }
    if eval_dmg.eq_cold > 0 {
        extra += target.apply_resist(eval_dmg.eq_cold, Some(SkillElement::Cold));
        target.slow_until = target.slow_until.max(now + COLD_TIME);
    }
    if eval_dmg.eq_poison > 0 {
        let d2 = target.apply_resist(eval_dmg.eq_poison, Some(SkillElement::Poison)) as u64;
        let c2 = (POISON_INTERVAL * (100 - eval_dmg.poison_enh.clamp(0, 99)) as u64 / 100).max(1);
        let t2 = POISON_TIME;
        if target.poison_ticks > 0 && target.poison_dmg > 0 {
            let d1 = target.poison_dmg as u64;
            let c1 = (if target.poison_interval > 0 { target.poison_interval } else { 18 }).clamp(1, 120);
            let t1 = (target.poison_ticks as u64).saturating_mul(c1).max(c1);
            let mixed_d = (((c1 + c2) * d1 / c1) + ((c1 + c2) * d2 / c2)) / 2;
            let mixed_t = (t1 * d1 * c2 + t2 * d2 * c1) / (d1 * c2 + d2 * c1).max(1);
            let mixed_c = ((c1 + c2) / 2).max(1);
            target.poison_dmg = mixed_d.clamp(1, i32::MAX as u64) as i32;
            target.poison_ticks = mixed_t.div_ceil(mixed_c).clamp(1, 255) as u8;
            target.poison_interval = mixed_c;
            target.next_poison_tick = target.next_poison_tick.min(now + mixed_c);
        } else {
            target.poison_dmg = d2.max(1) as i32;
            target.poison_ticks = (t2 / c2) as u8;
            target.poison_interval = c2;
            target.next_poison_tick = now + c2;
        }
    }
    extra
}

fn hit_deadly_pct(stats: &CharacterStats, eval: &crate::player::EvaluatedSkillDamage) -> i32 {
    eval.deadly_pct + stats.compute_equip_bonuses().deadly_strike
}

fn apply_skill_element_effect_inner(
    target: &mut crate::combat::NpcInstance,
    now: u64,
    skill_lv: i32,
    eval_dmg: &crate::player::EvaluatedSkillDamage,
    elem: Option<crate::player::SkillElement>,
    base: i32,
) -> i32 {
    match elem {
        Some(crate::player::SkillElement::Cold) => {
            let dur = if eval_dmg.slow_frames > 0 { eval_dmg.slow_frames } else { 54 };
            target.slow_until = now + dur;
            base
        }
        Some(crate::player::SkillElement::Poison) => {
            let new_ticks = if eval_dmg.poison_ticks > 0 { eval_dmg.poison_ticks } else { 4 };
            let d2 = if eval_dmg.poison_dmg > 0 {
                eval_dmg.poison_dmg
            } else {
                (15 + skill_lv * 3).max(10)
            };
            let c2 = (if eval_dmg.poison_interval > 0 { eval_dmg.poison_interval } else { 18 }).max(1);
            let t2 = (new_ticks as u64).saturating_mul(c2).max(c2);
            if target.poison_ticks > 0 && target.poison_dmg > 0 {
                let d1 = target.poison_dmg as u64;
                let c1 = (if target.poison_interval > 0 { target.poison_interval } else { 18 }).clamp(1, 120);
                let t1 = (target.poison_ticks as u64).saturating_mul(c1).max(c1);
                let d2u = d2 as u64;
                let mixed_d = (((c1 + c2) * d1 / c1) + ((c1 + c2) * d2u / c2)) / 2;
                let denom = (d1 * c2 + d2u * c1).max(1);
                let mixed_t = (t1 * d1 * c2 + t2 * d2u * c1) / denom;
                let mixed_c = ((c1 + c2) / 2).max(1);
                target.poison_dmg = mixed_d.clamp(1, i32::MAX as u64) as i32;
                target.poison_ticks = (mixed_t.div_ceil(mixed_c)).clamp(1, 255) as u8;
                target.poison_interval = mixed_c;
                target.next_poison_tick = target.next_poison_tick.min(now + mixed_c);
            } else {
                target.poison_ticks = new_ticks;
                target.poison_dmg = d2;
                target.poison_interval = c2;
                target.next_poison_tick = now + c2;
            }
            base
        }
        Some(crate::player::SkillElement::Light) => {
            let dur = if eval_dmg.stun_frames > 0 { eval_dmg.stun_frames } else { 22 };
            target.stun_until = now + dur;
            base
        }
        Some(crate::player::SkillElement::Fire) => (base * 125) / 100,
        None => base,
    }
}

/// Resolves in-flight ranged/thrown projectiles whose `impact_tick <= now`.
fn tick_projectiles(world: &World, now: u64) {
    let due: Vec<PendingProjectile> = {
        let mut projs = world.projectiles.lock().expect("projectiles");
        if projs.is_empty() {
            return;
        }
        let mut ready = Vec::new();
        let mut i = 0;
        while i < projs.len() {
            if projs[i].impact_tick <= now {
                ready.push(projs.swap_remove(i));
            } else {
                i += 1;
            }
        }
        ready
    };

    for proj in due {
        let mut deaths: Vec<NpcDeathEvent> = Vec::new();
        {
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&proj.acct).and_then(|a| a.role.as_mut()) else {
                continue;
            };
            let mut npcs = world.npcs.lock().expect("npcs");
            let Some(primary_idx) = npcs
                .iter()
                .position(|n| n.id == proj.npc_id && n.world == proj.world_id)
            else {
                continue;
            };
            if npcs[primary_idx].kind != 0 || npcs[primary_idx].state.is_dead() {
                continue;
            }
            let (tx, ty, tworld) = (
                npcs[primary_idx].x,
                npcs[primary_idx].y,
                npcs[primary_idx].world,
            );
            let mut primary_dmg: Option<i32> = None;
            {
                let npc = &mut npcs[primary_idx];
                let was_unaggroed = npc.aggro.is_none();
                if !proj.uses_ar || check_hit_target(proj.player_ar, npc.def, proj.eval_dmg.ignore_def, proj.seed) {
                    let mitigated = npc.apply_split_resist(proj.phys_base, proj.elem_base, proj.elem);
                    let dmg = apply_deadly_strike(
                        apply_skill_element_effect(
                            npc,
                            now,
                            proj.skill_lv,
                            &proj.eval_dmg,
                            proj.elem,
                            mitigated,
                        )
                        .max(1),
                        hit_deadly_pct(&role.stats, &proj.eval_dmg),
                        proj.seed ^ 0xC817,
                    );
                    primary_dmg = Some(dmg);
                    npc.hp = (npc.hp - dmg).max(0);
                    if npc.hp <= 0 {
                        npc.state = NpcState::Dead {
                            death_tick: now,
                            revive_at: now + npc.revive_ticks,
                        };
                        npc.aggro = None;
                        let hp_max = npc.hp_max;
                        deaths.push(NpcDeathEvent {
                            acct: proj.acct.clone(),
                            npc_id: npc.id,
                            exp: npc.exp,
                            npc_level: npc.level,
                            npc_elite: npc.elite,
                            npc_name: npc.name.clone(),
                            npc_world: npc.world,
                            npc_x: npc.x,
                            npc_y: npc.y,
                            has_drops: npc.has_drops,
                            drop_rate_file: npc.drop_rate_file.clone(),
                            script: npc.script.clone(),
                            prev_temps: proj.prev_temps,
                        });
                        npc.recover_gold_data();
                        role.pending_events
                            .push(format!("hit {} {} 0 {}", proj.npc_id, dmg, hp_max));
                    } else {
                        if !matches!(npc.state, NpcState::Attack { .. }) {
                            npc.state = NpcState::Hurt { until: now + 4 };
                        }
                        if was_unaggroed {
                            npc.next_attack_tick = now + 8;
                        }
                        npc.aggro = Some(proj.acct.clone());
                        role.pending_events.push(format!(
                            "hit {} {} {} {}",
                            proj.npc_id, dmg, npc.hp, npc.hp_max
                        ));
                    }
                } else {
                    if was_unaggroed {
                        npc.next_attack_tick = now + 8;
                    }
                    npc.aggro = Some(proj.acct.clone());
                    role.pending_events.push(format!("miss {}", proj.npc_id));
                }
            }

            if let Some(dmg) = primary_dmg {
                role.stats
                    .apply_steal(dmg, proj.eval_dmg.steal_life, proj.eval_dmg.steal_mana);
                role.stat_dirty = true;
            }

            if proj.aoe_radius > 0.0 {
                let mut splash_count = 0usize;
                let splash_phys = ((proj.phys_base * 75) / 100).max(0);
                let splash_elem = ((proj.elem_base * 75) / 100).max(0);
                for (idx, other) in npcs.iter_mut().enumerate() {
                    if idx == primary_idx
                        || other.world != tworld
                        || other.kind != 0
                        || other.state.is_dead()
                    {
                        continue;
                    }
                    if scene_dist(other.x, other.y, tx, ty) > proj.aoe_radius {
                        continue;
                    }
                    let smitigated = other.apply_split_resist(splash_phys, splash_elem, proj.elem);
                    let sdmg = apply_deadly_strike(
                        apply_skill_element_effect(
                            other,
                            now,
                            proj.skill_lv,
                            &proj.eval_dmg,
                            proj.elem,
                            smitigated,
                        )
                        .max(1),
                        hit_deadly_pct(&role.stats, &proj.eval_dmg),
                        proj.seed ^ 0xC817 ^ (other.id as u64),
                    );
                    other.hp = (other.hp - sdmg).max(0);
                    role.stats
                        .apply_steal(sdmg, proj.eval_dmg.steal_life, proj.eval_dmg.steal_mana);
                    if other.hp <= 0 {
                        other.state = NpcState::Dead {
                            death_tick: now,
                            revive_at: now + other.revive_ticks,
                        };
                        other.aggro = None;
                        let hp_max = other.hp_max;
                        deaths.push(NpcDeathEvent {
                            acct: proj.acct.clone(),
                            npc_id: other.id,
                            exp: other.exp,
                            npc_level: other.level,
                            npc_elite: other.elite,
                            npc_name: other.name.clone(),
                            npc_world: other.world,
                            npc_x: other.x,
                            npc_y: other.y,
                            has_drops: other.has_drops,
                            drop_rate_file: other.drop_rate_file.clone(),
                            script: other.script.clone(),
                            prev_temps: proj.prev_temps,
                        });
                        other.recover_gold_data();
                        role.pending_events
                            .push(format!("hit {} {} 0 {}", other.id, sdmg, hp_max));
                    } else {
                        if !matches!(other.state, NpcState::Attack { .. }) {
                            other.state = NpcState::Hurt { until: now + 4 };
                        }
                        if other.aggro.is_none() {
                            other.next_attack_tick = now + 10;
                        }
                        other.aggro = Some(proj.acct.clone());
                        role.pending_events.push(format!(
                            "hit {} {} {} {}",
                            other.id, sdmg, other.hp, other.hp_max
                        ));
                    }
                    splash_count += 1;
                    if splash_count >= 6 {
                        break;
                    }
                }
            }
        }
        for ev in &deaths {
            finalize_background_npc_death(world, now, ev);
        }
    }
}

fn disconnect_session(world: &World, account: Option<&str>, session_id: u64) {
    let Some(acct_name) = account else { return };
    {
        let accounts = world.accounts.lock().expect("accounts");
        let active = accounts
            .get(acct_name)
            .is_some_and(|a| a.active_session == Some(session_id));
        if !active {
            return;
        }
    }
    crate::trade::close_for_player(world, acct_name, "disconnected");
    crate::team::leave_party(world, acct_name);
    let (data, online) = {
        let mut accounts = world.accounts.lock().expect("accounts");
        let Some(acc) = accounts.get_mut(acct_name) else {
            return;
        };
        if acc.active_session != Some(session_id) {
            return;
        }
        acc.active_session = None;
        let data = acc.role.take().map(|r| r.to_role_data(acct_name));
        let online = accounts.values().filter(|a| a.role.is_some()).count() as u32;
        (data, online)
    };
    world.online_count.store(online, Ordering::Relaxed);
    if let Some(data) = data {
        if let Some(btx) = &world.bishop_tx {
            let _ = btx.send(GsToBishop::PlayerState {
                account: acct_name.to_string(),
                role: data.name.clone(),
                online: false,
            });
        }
        if world.save_tx.is_some() {
            if let Err(err) = save_role_sync(world, data, true) {
                eprintln!("goddess save+unlock on disconnect failed: {err}");
            }
        }
    }
}

fn client(stream: TcpStream, world: Arc<World>) -> std::io::Result<()> {
    // On macOS/BSD, accepted sockets inherit O_NONBLOCK from the nonblocking listener.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(120)))?;
    let session_id = world.next_session.fetch_add(1, Ordering::Relaxed);
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    let mut account: Option<String> = None;
    const MAX_LINE: usize = 4096;
    let res = loop {
        let line = match read_line_capped(&mut reader, MAX_LINE) {
            Ok(Some(l)) => l,
            Ok(None) => break Ok(()),
            Err(err) => break Err(err),
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let first = trimmed.split_whitespace().next().unwrap_or("");
        if matches!(first, "login" | "enter") {
            let reply = "fail use_gateway\n";
            if let Err(err) = writer.write_all(reply.as_bytes()).and_then(|_| writer.flush()) {
                break Err(err);
            }
            continue;
        }
        let reply = command(trimmed, &mut account, session_id, &world);
        if reply.is_empty() {
            continue;
        }
        if reply == "bye\n" {
            disconnect_session(&world, account.as_deref(), session_id);
        }
        if let Err(err) = writer.write_all(reply.as_bytes()).and_then(|_| writer.flush()) {
            break Err(err);
        }
        if reply == "bye\n" {
            break Ok(());
        }
    };
    disconnect_session(&world, account.as_deref(), session_id);
    res
}

fn clean_line(s: &str) -> String {
    s.replace('\r', "").replace('\n', " ")
}

fn escape_dlg_text(s: &str) -> String {
    s.replace('\r', "").replace('\n', "\\n")
}

fn flush_pending(role: &mut Role, tables: &PlayerTables, out: &mut String) {
    for ev in role.pending_events.drain(..) {
        out.push_str(&format!("{ev}\n"));
    }
    for msg in role.pending_msgs.drain(..) {
        out.push_str(&format!("msg {}\n", clean_line(&msg)));
    }
    if let Some((w, x, y)) = role.pending_warp.take() {
        out.push_str(&format!("warp {w} {x} {y}\n"));
    }
    if role.inv_dirty {
        role.inv_dirty = false;
        role.stats.recalc_equip_bonuses(tables);
        role.stat_dirty = true;
        out.push_str(&role.stats.inv_lines());
    }
    if role.stat_dirty {
        role.stat_dirty = false;
        out.push_str(&role.stats.stat_line(tables));
    }
}

const DATAU_TASK_STREAK: i32 = 9001;
const DATAU_TASK_KIND: i32 = 9002;
const DATAU_TASK_TARGET: i32 = 9003;
const DATAU_TASK_NEED: i32 = 9004;
const DATAU_TASK_DONE: i32 = 9005;
const DATAU_TASK_REWARD_READY: i32 = 9006;

/// Tail of the reply to a move: the item that made room. The client puts it on the mouse.
fn exchanged(other: Option<u32>) -> String {
    other.map(|uid| format!(" {uid}")).unwrap_or_default()
}

fn emit_store_box_lines(role: &Role, out: &mut String) {
    out.push_str("box_open\n");
    out.push_str(&format!("box_cash {}\n", role.stats.store_cash));
    for it in &role.stats.store_box {
        out.push_str(&format!("box_item {}\n", it.protocol_fields(0)));
    }
    out.push_str("box_end\n");
}

fn emit_datau_lines(role: &Role, open_ui: bool, out: &mut String) {
    let streak = role.stats.tasks.get(&DATAU_TASK_STREAK).copied().unwrap_or(0);
    let kind = role.stats.tasks.get(&DATAU_TASK_KIND).copied().unwrap_or(0);
    let target = role.stats.tasks.get(&DATAU_TASK_TARGET).copied().unwrap_or(0);
    let need = role.stats.tasks.get(&DATAU_TASK_NEED).copied().unwrap_or(0);
    let done = role.stats.tasks.get(&DATAU_TASK_DONE).copied().unwrap_or(0);
    let ready = role.stats.tasks.get(&DATAU_TASK_REWARD_READY).copied().unwrap_or(0);
    if open_ui {
        out.push_str("datau_open\n");
    }
    out.push_str(&format!("datau {streak} {kind} {target} {need} {done} {ready}\n"));
}

fn datau_on_kill(role: &mut Role, out: &mut String) {
    let kind = role.stats.tasks.get(&DATAU_TASK_KIND).copied().unwrap_or(0);
    let ready = role.stats.tasks.get(&DATAU_TASK_REWARD_READY).copied().unwrap_or(0);
    if kind != 1 || ready != 0 {
        return;
    }
    let need = role.stats.tasks.get(&DATAU_TASK_NEED).copied().unwrap_or(10).max(1);
    let done = role.stats.tasks.get(&DATAU_TASK_DONE).copied().unwrap_or(0);
    if done >= need {
        return;
    }
    let new_done = (done + 1).min(need);
    role.stats.tasks.insert(DATAU_TASK_DONE, new_done);
    if new_done >= need {
        out.push_str("msg Dã Tẩu: Đã hoàn thành nhiệm vụ diệt quái! Bấm [U] hoặc gặp Dã Tẩu để chọn thưởng.\n");
    } else if new_done == need / 2 || new_done % 5 == 0 || new_done == 1 {
        out.push_str(&format!("msg Dã Tẩu: Tiến độ diệt quái ({new_done}/{need}).\n"));
    }
    emit_datau_lines(role, false, out);
}

fn datau_on_enter_world(role: &mut Role, out: &mut String) {
    let kind = role.stats.tasks.get(&DATAU_TASK_KIND).copied().unwrap_or(0);
    let ready = role.stats.tasks.get(&DATAU_TASK_REWARD_READY).copied().unwrap_or(0);
    if kind != 3 || ready != 0 {
        return;
    }
    let target_w = role.stats.tasks.get(&DATAU_TASK_TARGET).copied().unwrap_or(0);
    let done = role.stats.tasks.get(&DATAU_TASK_DONE).copied().unwrap_or(0);
    if target_w > 0 && role.world == target_w && done == 0 {
        role.stats.tasks.insert(DATAU_TASK_DONE, 1);
        out.push_str("msg Dã Tẩu: Đã thăm dò thành công bản đồ chỉ định! Bấm [U] hoặc gặp Dã Tẩu để chọn thưởng.\n");
        emit_datau_lines(role, false, out);
    }
}

fn emit_script_outcome(
    script: String,
    outcome: ScriptOutcome,
    role: &mut Role,
    tables: &PlayerTables,
    quest_guide: &QuestGuideIndex,
    item_catalog: &ItemCatalog,
    next_uid: &AtomicU32,
    out: &mut String,
) {
    for m in &outcome.messages {
        out.push_str(&format!("msg {}\n", clean_line(m)));
    }
    let mut inv_changed = false;
    for &gold_id in &outcome.gold_items {
        if gold_id <= 0 {
            continue;
        }
        let uid = next_uid.fetch_add(1, Ordering::Relaxed);
        let seed = (uid as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ ((gold_id as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
        if let Some(item) = item_catalog.make_gold_equip_by_id(gold_id, uid, seed) {
            let iname = item.name.clone();
            if role.stats.add_to_bag(item).is_ok() {
                inv_changed = true;
            } else {
                out.push_str(&format!(
                    "msg Hành trang không đủ chỗ trống để nhận [{}]!\n",
                    clean_line(&iname)
                ));
            }
        } else {
            eprintln!("[lua] AddGoldItem: unknown gold_id={gold_id}");
        }
    }
    for spec in &outcome.added_items {
        let uid = next_uid.fetch_add(1, Ordering::Relaxed);
        if let Some(item) = item_catalog.make_lua_item_with_levels(
            spec.genre,
            spec.detail,
            spec.particular,
            spec.level,
            spec.series,
            spec.luck,
            spec.magic_levels,
            uid,
        ) {
            let iname = item.name.clone();
            if role.stats.add_to_bag(item).is_ok() {
                inv_changed = true;
            } else {
                out.push_str(&format!(
                    "msg Hành trang đã đầy, không thể nhận [{iname}]!\n"
                ));
            }
        }
    }
    for &(genre, detail, particular, count) in &outcome.ver_items {
        let mut added = false;
        let g = genre.clamp(0, 255) as u8;
        let d = detail.clamp(0, u16::MAX as i32) as u16;
        let p = particular.clamp(0, u16::MAX as i32) as u16;
        for _ in 0..count.max(1) {
            let uid = next_uid.fetch_add(1, Ordering::Relaxed);
            let item = item_catalog
                .make_lua_item(g, d, p, 1, 0, uid)
                .unwrap_or_else(|| crate::item::ItemInstance {
                    uid,
                    name: format!("Vật phẩm [{genre}:{detail}:{particular}]"),
                    genre: g,
                    count: 1,
                    detail: d,
                    particular: p,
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
                });
            if role.stats.add_to_bag(item).is_ok() {
                added = true;
                inv_changed = true;
            }
        }
        if !added {
            out.push_str(&format!(
                "msg Hành trang đã đầy, không thể nhận vật phẩm ({genre}/{detail}/{particular})!\n"
            ));
        }
    }
    for &(uid, dur) in &outcome.durability_updates {
        if let Some(it) = role.stats.bag.iter_mut().find(|it| it.uid == uid as u32) {
            it.durability = dur;
            inv_changed = true;
        }
    }
    for &(skill_id, level, frames) in &outcome.skill_states {
        if skill_id > 0 && skill_id <= u16::MAX as i32 {
            role.stats.apply_skill_state(skill_id as u16, level, frames);
        }
    }
    if inv_changed {
        out.push_str(&role.stats.inv_lines());
    }
    out.push_str(&role.stats.stat_line(tables));
    role.stat_dirty = false;
    if outcome.skills_changed {
        out.push_str(&role.stats.skill_lines(tables));
        out.push_str("skills_end\n");
    }
    if let Some((w, x, y)) = outcome.warped {
        role.open_box_at = None;
        role.open_shop_at = None;
        role.open_shop_id = 0;
        role.open_ktc = false;
        out.push_str(&format!("warp {w} {x} {y}\n"));
        datau_on_enter_world(role, out);
    }
    if let Some(shop_id) = outcome.open_shop {
        role.open_shop_at = Some((role.world, role.x, role.y));
        role.open_shop_id = shop_id;
        role.open_ktc = false;
        out.push_str(&format!("shop_open {shop_id}\n"));
    }
    if outcome.open_box {
        role.open_box_at = Some((role.world, role.x, role.y));
        role.stats.ensure_grids_placed();
        emit_store_box_lines(role, out);
    }
    if outcome.open_datau {
        emit_datau_lines(role, true, out);
    }
    for (obj_id, w, x, y, label) in &outcome.minimap_objs {
        out.push_str(&format!("minimap_obj {obj_id} {w} {x} {y} {}\n", clean_line(label)));
    }
    if let Some((title, prompt, cb)) = &outcome.give_item_ui {
        out.push_str(&format!(
            "give_item_ui {}|{}|{}\n",
            clean_line(title),
            clean_line(prompt),
            clean_line(cb)
        ));
    }
    out.push_str(&quest_guide.protocol_lines(role.world, &role.stats));
    match outcome.dialog {
        Some(LuaDialog::Talk { pages, callback }) => {
            if let Some(first) = pages.first().cloned() {
                let opt_label = if pages.len() == 1 && callback.is_empty() {
                    "Xác nhận"
                } else {
                    "Tiếp tục đối thoại"
                };
                role.dialog = Some(ActiveDialog::Talk {
                    script,
                    pages,
                    cursor: 0,
                    callback,
                });
                out.push_str(&format!("dlg_text {}\n", escape_dlg_text(&first)));
                out.push_str(&format!("dlg_opt 0 {opt_label}\n"));
                out.push_str("dlg_end\n");
            } else {
                role.dialog = None;
                out.push_str("dlg_close\n");
            }
        }
        Some(LuaDialog::Select { text, options }) => {
            let opts = if options.is_empty() {
                vec![("Xác nhận".to_string(), String::new())]
            } else {
                options
            };
            role.dialog = Some(ActiveDialog::Select {
                script,
                options: opts.clone(),
            });
            out.push_str(&format!("dlg_text {}\n", escape_dlg_text(&text)));
            for (i, (label, _)) in opts.iter().enumerate() {
                out.push_str(&format!("dlg_opt {i} {}\n", clean_line(label)));
            }
            out.push_str("dlg_end\n");
        }
        None => {
            role.dialog = None;
            out.push_str("dlg_close\n");
        }
    }
}

fn run_role_script(
    world: &World,
    acct_name: &str,
    script: &str,
    func: &str,
) -> Result<(ScriptOutcome, RoleSnapshot), String> {
    run_role_script_arg(world, acct_name, script, func, 0)
}

fn run_role_script_arg(
    world: &World,
    acct_name: &str,
    script: &str,
    func: &str,
    arg_idx: i64,
) -> Result<(ScriptOutcome, RoleSnapshot), String> {
    let mut pv = {
        let accounts = world.accounts.lock().expect("accounts");
        let role = accounts
            .get(acct_name)
            .and_then(|a| a.role.as_ref())
            .ok_or_else(|| "enter first".to_string())?;
        // Lock order: accounts -> teams.
        let team = world
            .teams
            .lock()
            .expect("teams")
            .team_of(acct_name)
            .map(|t| crate::lua_vm::ScriptTeamView {
                id: t.id,
                is_leader: t.leader == acct_name,
                members: t.people().iter().map(|p| crate::team::fnv1a(p)).collect(),
            })
            .unwrap_or_default();
        ScriptPlayerView {
            team,
            world: role.world,
            x: role.x,
            y: role.y,
            stats: role.stats.clone(),
        }
    };
    let outcome = {
        let root = world.root.lock().expect("root");
        crate::lua_vm::run_script_with_arg(
            &root,
            &world.player_tables,
            &world.loaded_worlds,
            script,
            func,
            arg_idx,
            &mut pv,
        )?
    };
    if outcome.leave_team {
        crate::team::leave_party(world, acct_name);
    }
    Ok((outcome, RoleSnapshot { world: pv.world, x: pv.x, y: pv.y, stats: pv.stats }))
}

struct RoleSnapshot {
    world: i32,
    x: i32,
    y: i32,
    stats: CharacterStats,
}

fn compute_jump_pos(
    obstacles: &HashMap<(i32, i32, i32), jx_data::Obstacles>,
    traps: &HashMap<(i32, i32, i32), u32>,
    toggle_gate_tids: &HashSet<u32>,
    world_id: i32,
    x0: i32,
    y0: i32,
    tx: i32,
    ty: i32,
) -> Option<(i32, i32)> {
    const MAX_DIST: f64 = 400.0;
    const JUMP_STEP: f64 = 12.0;

    let dx = (tx - x0) as f64;
    let dy = (ty - y0) as f64;
    let raw_dist = (dx * dx + dy * dy).sqrt();
    if raw_dist < 16.0 {
        return None;
    }
    let steps = (raw_dist.min(MAX_DIST) / JUMP_STEP).floor() as i32;
    if steps < 1 {
        return None;
    }
    let ux = dx / raw_dist;
    let uy = dy / raw_dist;
    let mut last_valid = None;

    for i in 1..=steps {
        let sx = x0 + (ux * JUMP_STEP * i as f64).round() as i32;
        let sy = y0 + (uy * JUMP_STEP * i as f64).round() as i32;
        let ((rx, ry), cell, dx, dy) = jx_data::locate_with_offset(sx, sy);
        let Some(grid) = obstacles.get(&(world_id, rx, ry)) else {
            break;
        };
        if traps
            .get(&(world_id, sx.div_euclid(32), sy.div_euclid(32)))
            .is_some_and(|tid| !toggle_gate_tids.contains(tid))
        {
            break;
        }
        match jx_data::obstacle_kind_at(grid, cell, dx, dy) {
            jx_data::OBSTACLE_NULL => last_valid = Some((sx, sy)),
            jx_data::OBSTACLE_NORMAL | jx_data::OBSTACLE_FLY => break,
            _ => {} // OBSTACLE_JUMP | OBSTACLE_JUMP_FLY: leap over
        }
    }

    last_valid.filter(|&(lx, ly)| scene_dist(x0, y0, lx, ly) >= 16.0)
}

fn is_walkable_pos(
    obstacles: &HashMap<(i32, i32, i32), jx_data::Obstacles>,
    world_id: i32,
    x: i32,
    y: i32,
) -> bool {
    let ((rx, ry), cell, dx, dy) = jx_data::locate_with_offset(x, y);
    obstacles
        .get(&(world_id, rx, ry))
        .is_some_and(|g| !jx_data::is_blocked_at(g, cell, dx, dy))
}

const MIN_OUTDOOR_OPEN_CELLS: usize = 64;

/// Checks that `(x, y)` is walkable and connected to at least `min_cells` walkable cells
/// so isolated obstacle pockets (such as `.wor` midpoint pockets) are rejected.
fn is_open_walkable_pos(
    obstacles: &HashMap<(i32, i32, i32), jx_data::Obstacles>,
    world_id: i32,
    x: i32,
    y: i32,
    min_cells: usize,
) -> bool {
    if !is_walkable_pos(obstacles, world_id, x, y) {
        return false;
    }
    if min_cells <= 1 {
        return true;
    }
    let start = (x.div_euclid(32), y.div_euclid(32));
    let mut visited = HashSet::with_capacity(min_cells);
    let mut queue = VecDeque::new();
    visited.insert(start);
    queue.push_back(start);
    while let Some((gx, gy)) = queue.pop_front() {
        for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let nx = gx + dx;
            let ny = gy + dy;
            if visited.contains(&(nx, ny)) {
                continue;
            }
            if is_walkable_pos(obstacles, world_id, nx * 32 + 16, ny * 32 + 16) {
                visited.insert((nx, ny));
                if visited.len() >= min_cells {
                    return true;
                }
                queue.push_back((nx, ny));
            }
        }
    }
    false
}

fn find_nearest_open_walkable(
    obstacles: &HashMap<(i32, i32, i32), jx_data::Obstacles>,
    world_id: i32,
    x: i32,
    y: i32,
    min_cells: usize,
    max_radius: i32,
) -> Option<(i32, i32)> {
    if is_open_walkable_pos(obstacles, world_id, x, y, min_cells) {
        return Some((x, y));
    }
    let gx = x.div_euclid(32);
    let gy = y.div_euclid(32);
    for r in 1..=max_radius {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let cx = (gx + dx) * 32 + 16;
                let cy = (gy + dy) * 32 + 16;
                if is_open_walkable_pos(obstacles, world_id, cx, cy, min_cells) {
                    return Some((cx, cy));
                }
            }
        }
    }
    None
}

fn resolve_starter_spawn(
    obstacles: &HashMap<(i32, i32, i32), jx_data::Obstacles>,
    loaded_worlds: &HashMap<i32, (i32, i32)>,
    revive_positions: &HashMap<(i32, i32), (i32, i32)>,
    default_revive: &HashMap<i32, (i32, i32)>,
    fallback: (i32, i32, i32),
    target_world: i32,
) -> (i32, i32, i32) {
    if target_world > 0 && loaded_worlds.contains_key(&target_world) {
        if let Some(&(rx, ry)) = default_revive.get(&target_world) {
            if is_open_walkable_pos(obstacles, target_world, rx, ry, MIN_OUTDOOR_OPEN_CELLS) {
                return (target_world, rx, ry);
            }
        }
        let mut candidates: Vec<(i32, i32, i32)> = revive_positions
            .iter()
            .filter_map(|(&(w, id), &(rx, ry))| (w == target_world).then_some((id, rx, ry)))
            .collect();
        candidates.sort_by_key(|c| c.0);
        for (_, rx, ry) in candidates {
            if is_open_walkable_pos(obstacles, target_world, rx, ry, MIN_OUTDOOR_OPEN_CELLS) {
                return (target_world, rx, ry);
            }
        }
        if let Some(&(wx, wy)) = loaded_worlds.get(&target_world) {
            if let Some((nx, ny)) = find_nearest_open_walkable(
                obstacles,
                target_world,
                wx,
                wy,
                MIN_OUTDOOR_OPEN_CELLS,
                40,
            ) {
                return (target_world, nx, ny);
            }
        }
    }
    fallback
}

fn enter_role(world: &World, acct_name: &str, role_name: &str, session_id: u64) -> String {
    let mut cached_reply: Option<(String, bool)> = None;
    // Switching to another role of this account leaves the party (spec R5).
    let switching = world
        .accounts
        .lock()
        .expect("accounts")
        .get(acct_name)
        .and_then(|a| a.role.as_ref())
        .is_some_and(|r| r.name != role_name);
    if switching {
        crate::team::leave_party(world, acct_name);
    }
    // If switching away from a different loaded role on this account, flush + unlock the old role first.
    let old_role_data = {
        let mut accounts = world.accounts.lock().expect("accounts");
        let record = accounts
            .entry(acct_name.to_string())
            .or_insert_with(|| Account {
                password: String::new(),
                role: None,
                active_session: Some(session_id),
            });
        if let Some(existing) = record.role.as_mut() {
            if existing.name == role_name {
                record.active_session = Some(session_id);
                let min_cells = if world.indoor_worlds.contains(&existing.world) {
                    1
                } else {
                    MIN_OUTDOOR_OPEN_CELLS
                };
                let mut relocated = false;
                if !is_open_walkable_pos(&world.obstacles, existing.world, existing.x, existing.y, min_cells) {
                    let safe = world.resolve_revive_pos(
                        existing.stats.rev_pos.0,
                        existing.stats.rev_pos.1,
                        existing.world,
                    );
                    existing.world = safe.0;
                    existing.x = safe.1;
                    existing.y = safe.2;
                    existing.last_trap_id = 0;
                    let _ = sync_zone_fight_state(&world.safe_zones, existing);
                    existing.pending_msgs.push(
                        "Hệ thống phát hiện vị trí bị kẹt và đã đưa bạn về điểm hồi sinh an toàn."
                            .into(),
                    );
                    relocated = true;
                }
                cached_reply = Some((
                    format!("ok {} {} {} {}\n", existing.name, existing.world, existing.x, existing.y),
                    relocated,
                ));
                None
            } else {
                record.role.take().map(|r| r.to_role_data(acct_name))
            }
        } else {
            None
        }
    };
    if let Some((reply, relocated)) = cached_reply {
        if relocated {
            save_account_snapshot(world, acct_name);
        }
        // The role stays in its party; the new client has no party data yet.
        crate::team::on_enter_same_role(world, acct_name);
        return reply;
    }
    if let Some(old_data) = old_role_data {
        if world.save_tx.is_some() {
            let _ = save_role_sync(world, old_data, true);
        }
    }

    let apply_vip_if_needed = |s: &mut CharacterStats| {
        let lower = acct_name.to_ascii_lowercase();
        let is_female = matches!(
            lower.as_str(),
            "nu" | "ngami" | "thuyyen" | "gm_nu" | "vip_nu" | "girl" | "female"
        ) || lower.ends_with("_nu") || lower.ends_with("_f");
        if is_female {
            s.sex = 1;
        }
        let is_vip = matches!(
            lower.as_str(),
            "gm" | "vip" | "duongmon" | "thieulam" | "thienvuong" | "ngudoc" | "nu" | "ngami"
                | "thuyyen" | "caibang" | "thiennhan" | "vodang" | "conlon" | "gm_nu" | "vip_nu"
        );
        let vip_faction = match lower.as_str() {
            "thieulam" => "少林派",
            "thienvuong" => "天王帮",
            "ngudoc" => "五毒教",
            "nu" | "ngami" | "gm_nu" | "vip_nu" => "峨嵋派",
            "thuyyen" => "翠烟门",
            "caibang" => "丐帮",
            "thiennhan" => "天忍教",
            "vodang" => "武当派",
            "conlon" => "昆仑派",
            _ => if is_female { "峨嵋派" } else { "唐门" },
        };
        let vip_series: u8 = match vip_faction {
            "少林派" | "天王帮" => 0,
            "唐门" | "五毒教" => 1,
            "峨嵋派" | "翠烟门" => 2,
            "丐帮" | "天忍教" => 3,
            "武当派" | "昆仑派" => 4,
            _ => s.series,
        };
        let required_weapon_codes: &[i32] = match vip_faction {
            "唐门" => &[100, 101, 102],
            "少林派" => &[1, 2],
            "天王帮" => &[1, 3, 4],
            "五毒教" => &[1],
            "翠烟门" => &[1, 5],
            "丐帮" => &[2],
            "天忍教" => &[3],
            "昆仑派" => &[0, 1],
            _ => &[0],
        };
        let canonical = crate::player::sect_skill_list(vip_faction);
        let has_canonical_skills = canonical.iter().all(|&sid| s.have_magic(sid) >= 1)
            && !s.skills.iter().any(|sk| sk.id >= 1000);
        let has_gold = s
            .equipped
            .iter()
            .flatten()
            .any(|i| i.quality >= 2 && i.detail != 10);
        let needs_sect_weapons = !required_weapon_codes.iter().all(|&wc| {
            s.equipped[2].as_ref().is_some_and(|w| (w.detail as i32) * 100 + w.particular as i32 == wc)
                || s.bag.iter().any(|it| it.quality >= 2 && (it.detail as i32) * 100 + it.particular as i32 == wc)
        });
        let needs_vip_stats = s.strength < 150 || s.dexterity < 150 || s.vitality < 150 || s.energy < 100 || s.equipped[10].is_none();
        if is_vip && (s.level < 150 || s.series != vip_series || !has_gold || !has_canonical_skills || needs_sect_weapons || needs_vip_stats) {
            s.series = vip_series;
            while s.level < 150 {
                let need = s.next_exp.max(1);
                s.add_exp(need, &world.player_tables);
            }
            let needed_pts = (150 - s.strength).max(0)
                + (150 - s.dexterity).max(0)
                + (150 - s.vitality).max(0)
                + (100 - s.energy).max(0);
            if s.attr_points < needed_pts + 295 {
                s.attr_points = needed_pts + 295;
            }
            if s.skill_points < 149 {
                s.skill_points = 149;
            }
            if s.strength < 150 {
                let _ = s.add_stat(StatKind::Strength, 150 - s.strength, &world.player_tables);
            }
            if s.dexterity < 150 {
                let _ = s.add_stat(StatKind::Dexterity, 150 - s.dexterity, &world.player_tables);
            }
            if s.vitality < 150 {
                let _ = s.add_stat(StatKind::Vitality, 150 - s.vitality, &world.player_tables);
            }
            if s.energy < 100 {
                let _ = s.add_stat(StatKind::Energy, 100 - s.energy, &world.player_tables);
            }
            s.cash = s.cash.max(100_000_000);
            for detail in 0..=2u8 {
                let have = s.potion_count(detail, 5);
                if have < 50 {
                    let _ = s.add_potion(&world.item_catalog, detail, 5, (50 - have) as u16, &mut || {
                        world.next_uid.fetch_add(1, Ordering::Relaxed)
                    });
                }
                s.quick_potions[detail as usize] = Some(QuickPotionRef { genre: ITEM_GENRE_MEDICINE, detail, level: 5 });
            }
            s.faction = vip_faction.to_string();
            let camp = crate::player::faction_camp(&s.faction);
            if s.camp == 0 {
                s.camp = camp;
            }
            s.cur_camp = camp;
            // Place exact canonical sect skillbook first (matching VLTK 1 F5 grid order), then basic attacks
            let basics: Vec<_> = s
                .skills
                .iter()
                .filter(|sk| CharacterStats::is_basic_attack(sk.id))
                .cloned()
                .collect();
            s.skills.clear();
            for &sid in canonical {
                let lv = if sid == 210 { 10 } else { 20 };
                s.learn_magic(sid, lv);
            }
            for b in basics {
                s.skills.push(b);
            }
            s.recalc_equip_bonuses(&world.player_tables);
            if s.equipped[10].is_none() {
                let horse_uid = world.next_uid.fetch_add(1, Ordering::Relaxed);
                let horse_item = crate::item::ItemCatalog::make_horse(
                    horse_uid,
                    "照夜玉狮子",
                    80,
                    r"\spr\item\equip\horse\horse012.spr",
                );
                if s.add_to_bag(horse_item).is_ok() {
                    let _ = s.equip_from_bag(horse_uid, &world.player_tables);
                }
            }
            if !has_gold {
                let gold_set = crate::item::ItemCatalog::make_gold_set(s.sex as u8, &mut || {
                    world.next_uid.fetch_add(1, Ordering::Relaxed)
                });
                for it in gold_set {
                    let uid = it.uid;
                    if s.add_to_bag(it).is_ok() {
                        let _ = s.equip_from_bag(uid, &world.player_tables);
                    }
                }
            }
            // Ensure sect-specific Hoàng Kim weapons (e.g. Phi Đao + Nỏ + Phi Tiêu for Đường Môn)
            let sect_wps = crate::item::ItemCatalog::make_sect_gold_weapons(vip_faction, &mut || {
                world.next_uid.fetch_add(1, Ordering::Relaxed)
            });
            for (idx, wp) in sect_wps.into_iter().enumerate() {
                let wc = (wp.detail as i32) * 100 + wp.particular as i32;
                let already = s.equipped[2]
                    .as_ref()
                    .is_some_and(|w| (w.detail as i32) * 100 + w.particular as i32 == wc)
                    || s.bag
                        .iter()
                        .any(|it| it.quality >= 2 && (it.detail as i32) * 100 + it.particular as i32 == wc);
                if !already {
                    let uid = wp.uid;
                    if s.add_to_bag(wp).is_ok() && idx == 0 {
                        let _ = s.equip_from_bag(uid, &world.player_tables);
                    }
                }
            }
            s.life = s.life_max;
            s.mana = s.mana_max;
            s.stamina = s.stamina_max;
            true
        } else {
            false
        }
    };

    let grant_starter_potions = |s: &mut CharacterStats| {
        for &(detail, level, qty) in &[(0u8, 1i32, 5u16), (1, 1, 5), (2, 1, 2)] {
            let _ = s.add_potion(&world.item_catalog, detail, level, qty, &mut || {
                world.next_uid.fetch_add(1, Ordering::Relaxed)
            });
        }
    };

    let make_starter = || {
        let mut s = CharacterStats::new_wood(&world.player_tables);
        if !apply_vip_if_needed(&mut s) {
            s.cash = 500;
            grant_starter_potions(&mut s);
        }
        let mut r = Role {
            name: role_name.to_string(),
            world: world.spawn_world,
            x: world.spawn_x,
            y: world.spawn_y,
            stats: s,
            stat_dirty: false,
            inv_dirty: false,
            last_combat_tick: 0,
            last_trap_id: 0,
            dialog: None,
            pending_events: Vec::new(),
            pending_msgs: Vec::new(),
            pending_warp: None,
            open_box_at: None,
            open_shop_at: None,
            open_shop_id: 0,
            open_ktc: false,
            active_aura: None,
            last_move_at: None,
            last_attack_at: None,
            team_id: 0,
        };
        let _ = sync_zone_fight_state(&world.safe_zones, &mut r);
        r.stat_dirty = false;
        r
    };

    let (loaded_role, rescued) = if let Some(goddess) = &world.goddess {
        match goddess.load_role(role_name) {
            Ok(data) => {
                if !data.account.eq_ignore_ascii_case(acct_name) {
                    let _ = goddess.unlock_role(role_name);
                    return "fail role_taken\n".to_string();
                }
                world
                    .next_uid
                    .fetch_max(data.max_item_uid().saturating_add(1), Ordering::Relaxed);
                let default_spawn = if data.x == 0 && data.y == 0 {
                    resolve_starter_spawn(
                        &world.obstacles,
                        &world.loaded_worlds,
                        &world.revive_positions,
                        &world.default_revive,
                        (world.spawn_world, world.spawn_x, world.spawn_y),
                        data.world,
                    )
                } else {
                    world.resolve_revive_pos(data.rev_pos.0, data.rev_pos.1, data.world)
                };
                let is_brand_new = data.x == 0 && data.y == 0 && data.bag.is_empty();
                let mut r = Role::from_role_data(
                    &data,
                    &world.player_tables,
                    &world.item_catalog,
                    &world.obstacles,
                    default_spawn,
                );
                let vip_upgraded = apply_vip_if_needed(&mut r.stats);
                if is_brand_new && !vip_upgraded {
                    grant_starter_potions(&mut r.stats);
                }
                let min_cells = if world.indoor_worlds.contains(&r.world) {
                    1
                } else {
                    MIN_OUTDOOR_OPEN_CELLS
                };
                let rescued = if !is_open_walkable_pos(&world.obstacles, r.world, r.x, r.y, min_cells) {
                    r.world = default_spawn.0;
                    r.x = default_spawn.1;
                    r.y = default_spawn.2;
                    r.last_trap_id = 0;
                    r.pending_msgs.push(
                        "Hệ thống phát hiện vị trí bị kẹt và đã đưa bạn về điểm hồi sinh an toàn."
                            .into(),
                    );
                    true
                } else {
                    is_brand_new || vip_upgraded || r.world != data.world || r.x != data.x || r.y != data.y
                };
                let _ = sync_zone_fight_state(&world.safe_zones, &mut r);
                r.stat_dirty = false;
                (r, rescued)
            }
            Err(ClientError::Remote { code, .. }) if code == "not_found" => {
                let starter = make_starter();
                let init_data = starter.to_role_data(acct_name);
                if let Err(err) = goddess.create_role(init_data) {
                    match err.remote_code() {
                        Some(rc) => return format!("fail {rc}\n"),
                        None => {
                            eprintln!("goddess create fallback to RAM ({err})");
                        }
                    }
                } else if let Err(err) = goddess.load_role(role_name) {
                    if let Some(rc) = err.remote_code() {
                        return format!("fail {rc}\n");
                    }
                }
                (starter, false)
            }
            Err(ClientError::Remote { code, .. }) => {
                return format!("fail {code}\n");
            }
            Err(ClientError::Transport(err)) => {
                eprintln!("goddess enter fallback to RAM ({err})");
                (make_starter(), false)
            }
        }
    } else {
        (make_starter(), false)
    };

    let (reply, role_out, online) = {
        let mut accounts = world.accounts.lock().expect("accounts");
        let record = accounts
            .entry(acct_name.to_string())
            .or_insert_with(|| Account {
                password: String::new(),
                role: None,
                active_session: Some(session_id),
            });
        record.active_session = Some(session_id);
        let role_out = loaded_role.name.clone();
        let reply = format!(
            "ok {} {} {} {}\n",
            loaded_role.name, loaded_role.world, loaded_role.x, loaded_role.y
        );
        record.role = Some(loaded_role);
        let online = accounts.values().filter(|a| a.role.is_some()).count() as u32;
        (reply, role_out, online)
    };
    if rescued {
        save_account_snapshot(world, acct_name);
    }
    world.online_count.store(online, Ordering::Relaxed);
    if let Some(btx) = &world.bishop_tx {
        let _ = btx.send(GsToBishop::PlayerState {
            account: acct_name.to_string(),
            role: role_out,
            online: true,
        });
    }
    reply
}

/// 1-based quick slot number from a command argument.
fn parse_quick_slot(arg: &str) -> Option<usize> {
    arg.parse().ok().filter(|n| (1..=jx_role::QUICK_SLOTS).contains(n))
}

fn format_potion_use_msg(tpl: &PotionTemplate) -> String {
    let mut parts = Vec::new();
    for eff in &tpl.effects {
        let secs = eff.frames as f32 / 18.0;
        match eff.attr_id {
            153 => parts.push(format!("+{} Sinh lực/0.56s trong {secs:.1}s", eff.rate)),
            154 => parts.push(format!("+{} Nội lực/0.56s trong {secs:.1}s", eff.rate)),
            95 => parts.push(format!("+{} Thể lực/0.56s trong {secs:.1}s", eff.rate)),
            109 => parts.push("Giải độc".to_string()),
            _ => {}
        }
    }
    if parts.is_empty() {
        format!("Đã dùng [{}].", tpl.name)
    } else {
        format!("Đã dùng [{}] ({}).", tpl.name, parts.join(", "))
    }
}

fn attack_player_target(world: &World, attacker_name: &str, target_hash: u32, skill_id: u16, now: u64) -> String {
    let mut accounts = world.accounts.lock().expect("accounts");
    let Some(target_key) = accounts
        .iter()
        .find(|(k, a)| a.role.is_some() && crate::team::fnv1a(k) == target_hash)
        .map(|(k, _)| k.clone())
    else {
        return "fail no_npc\n".to_string();
    };
    if target_key == attacker_name {
        return "fail no_self\n".to_string();
    }
    let [racc, tacc] = accounts.get_disjoint_mut([attacker_name, target_key.as_str()]);
    let (Some(racc), Some(tacc)) = (racc, tacc) else {
        return "fail no_npc\n".to_string();
    };
    let Some(attacker) = racc.role.as_mut() else {
        return "fail enter first\n".to_string();
    };
    let Some(target) = tacc.role.as_mut() else {
        return "fail no_npc\n".to_string();
    };
    if attacker.stats.is_dead() {
        return "fail player_dead\n".to_string();
    }
    if attacker.stats.fight_state == 0 {
        return "fail safe_zone\n".to_string();
    }
    if target.stats.is_dead() {
        return "fail target_dead\n".to_string();
    }
    if target.stats.fight_state == 0 {
        return "fail target_safe\n".to_string();
    }
    if target.world != attacker.world {
        return "fail no_npc\n".to_string();
    }
    let now_instant = Instant::now();
    let min_interval_ms = (attacker
        .stats
        .attack_interval_ms(&world.player_tables, skill_id)
        * 85
        / 100)
        .max(150);
    if let Some(last) = attacker.last_attack_at {
        if now_instant.duration_since(last).as_millis() < min_interval_ms {
            return "fail too_fast\n".to_string();
        }
    }
    let skill_lv = if CharacterStats::is_basic_attack(skill_id) {
        1
    } else {
        if attacker.stats.have_magic(skill_id) < 1 {
            return "fail skill_not_learned\n".to_string();
        }
        let lv = attacker.stats.effective_skill_level(skill_id, &world.player_tables);
        lv
    };
    let sdef = world.player_tables.skill_def(skill_id);
    if !CharacterStats::is_basic_attack(skill_id) {
        if let Some(d) = sdef {
            if d.skill_style == 3 {
                return "msg Kỹ năng bị động chỉ hỗ trợ cộng điểm, không thể trực tiếp thi triển.\nfail passive_skill\n".to_string();
            }
            if d.is_aura {
                return "msg Kỹ năng vòng sáng chỉ hỗ trợ, không thể dùng để tấn công trực tiếp.\nfail aura_skill\n".to_string();
            }
            if let Err(err_msg) = d.check_horse(attacker.stats.horse) {
                return format!("msg {err_msg}\nfail horse_limit\n");
            }
            if let Err(req_wp) = d.check_weapon(attacker.stats.equipped_weapon_code()) {
                return format!(
                    "msg Kỹ năng này yêu cầu vũ khí: {req_wp}! Hãy mở Hành trang [F4] để đổi vũ khí.\nfail wrong_weapon\n"
                );
            }
        }
    }
    let mana_cost = if CharacterStats::is_basic_attack(skill_id) {
        0
    } else {
        sdef.map(|d| d.mana_cost(skill_lv)).unwrap_or(4)
    };
    if attacker.stats.mana < mana_cost {
        return "fail no_mana\n".to_string();
    }
    let max_range = world.player_tables.skill_range(skill_id) as f64 + 64.0;
    if scene_dist(target.x, target.y, attacker.x, attacker.y) > max_range {
        return "fail too_far\n".to_string();
    }
    attacker.last_attack_at = Some(now_instant);
    attacker.stats.mana -= mana_cost;
    if attacker.stats.move_state == MoveState::Sit {
        attacker.stats.move_state = MoveState::Stand;
    }
    attacker.last_combat_tick = now;
    let seed = now ^ (target_hash as u64) << 13 ^ (attacker.x as u64);
    let raw = damage_roll(attacker.stats.damage_min(), attacker.stats.damage_max(), seed ^ 0xA55A).max(1);
    let mut dmg = (raw - target.stats.defense() / 4).max(1);
    let eval = {
        let root = world.root.lock().expect("root");
        let sdef = world.player_tables.skill_def(skill_id);
        let boosted = attacker.stats.skills_with_equip_bonus(&world.player_tables);
        let mut ev = crate::player::SkillDef::evaluate_skill_damage_with_passives(
            &root,
            Some(&world.player_tables),
            &boosted,
            sdef,
            skill_id,
            raw,
            skill_lv,
            seed ^ 0x5A5A,
        );
        attacker.stats.snapshot_equip_elem_damage(&mut ev);
        ev
    };
    dmg = apply_deadly_strike(dmg, hit_deadly_pct(&attacker.stats, &eval), seed ^ 0xC817);
    target.stats.life = (target.stats.life - dmg).max(0);
    attacker.stats.apply_steal(dmg, eval.steal_life, eval.steal_mana);
    if dmg > 0 {
        let tb = target.stats.compute_equip_bonuses();
        if tb.dmg_to_mana > 0 {
            target.stats.mana = (target.stats.mana + tb.dmg_to_mana * dmg / 100).min(target.stats.mana_max);
        }
        let melee = if CharacterStats::is_basic_attack(skill_id) {
            skill_id != 2
        } else {
            world
                .player_tables
                .skill_def(skill_id)
                .map(|d| d.is_melee)
                .unwrap_or(true)
        };
        let reflect = if melee {
            tb.melee_ret.max(0) + dmg * tb.melee_ret_pct.max(0) / 100
        } else {
            tb.range_ret.max(0) + dmg * tb.range_ret_pct.max(0) / 100
        };
        if reflect > 0 {
            attacker.stats.life = (attacker.stats.life - reflect).max(0);
            attacker.pending_events.push(format!("phit {target_hash} {reflect}"));
        }
    }
    target.last_combat_tick = now;
    let attacker_hash = crate::team::fnv1a(attacker_name);
    target.pending_events.push(format!("phit {attacker_hash} {dmg}"));
    let tname = target.name.clone();
    let thp = target.stats.life;
    let thp_max = target.stats.life_max;
    if target.stats.life <= 0 {
        target.stats.clear_potion_states();
        let (lost_exp, lost_money, dropped_money) = target.stats.apply_npc_death_punish();
        target.stats.move_state = MoveState::Stand;
        target.dialog = None;
        if dropped_money > 0 {
            let mut ground = world.ground_items.lock().expect("ground_items");
            ground.push(GroundItem {
                id: world.next_uid.fetch_add(1, Ordering::Relaxed),
                world: target.world,
                x: target.x,
                y: target.y,
                spawned_tick: now,
                kind: GroundKind::Money(dropped_money),
            });
        }
        target.pending_events.push(format!("pdead {lost_exp} {lost_money} {dropped_money}"));
    }
    if attacker.stats.life <= 0 {
        attacker.stats.clear_potion_states();
        let (lost_exp, lost_money, dropped_money) = attacker.stats.apply_npc_death_punish();
        attacker.stats.move_state = MoveState::Stand;
        attacker.dialog = None;
        if dropped_money > 0 {
            let mut ground = world.ground_items.lock().expect("ground_items");
            ground.push(GroundItem {
                id: world.next_uid.fetch_add(1, Ordering::Relaxed),
                world: attacker.world,
                x: attacker.x,
                y: attacker.y,
                spawned_tick: now,
                kind: GroundKind::Money(dropped_money),
            });
        }
        attacker
            .pending_events
            .push(format!("pdead {lost_exp} {lost_money} {dropped_money}"));
    }
    format!(
        "hit {target_hash} {dmg} {thp} {thp_max}\nmsg Bạn đã tấn công [{tname}] gây {dmg} sát thương!\nok attack {target_hash}\n"
    )
}

fn command(line: &str, account: &mut Option<String>, session_id: u64, world: &World) -> String {
    let mut parts = line.split_whitespace();
    let Some(verb) = parts.next() else {
        return "fail empty\n".to_string();
    };
    match verb {
        "login" => {
            let Some(name) = parts.next() else {
                return "fail login <account> <password>\n".to_string();
            };
            let Some(password) = parts.next() else {
                return "fail login <account> <password>\n".to_string();
            };
            let acct_key = name.trim().to_ascii_lowercase();
            if acct_key.is_empty() {
                return "fail login <account> <password>\n".to_string();
            }

            if let Some(goddess) = &world.goddess {
                match goddess.auth_account(&acct_key, password) {
                    Ok((created, _roles)) => {
                        let mut accounts = world.accounts.lock().expect("accounts");
                        let entry = accounts.entry(acct_key.clone()).or_insert_with(|| Account {
                            password: password.to_string(),
                            role: None,
                            active_session: Some(session_id),
                        });
                        entry.password = password.to_string();
                        entry.active_session = Some(session_id);
                        *account = Some(acct_key);
                        return if created { "ok new\n".to_string() } else { "ok\n".to_string() };
                    }
                    Err(ClientError::Remote { code, .. }) => {
                        return format!("fail {code}\n");
                    }
                    Err(ClientError::Transport(err)) => {
                        eprintln!("goddess auth fallback to RAM ({err})");
                    }
                }
            }

            let mut accounts = world.accounts.lock().expect("accounts");
            match accounts.get_mut(&acct_key) {
                Some(existing) if existing.password != password => "fail password\n".to_string(),
                Some(existing) => {
                    existing.active_session = Some(session_id);
                    *account = Some(acct_key);
                    "ok\n".to_string()
                }
                None => {
                    accounts.insert(
                        acct_key.clone(),
                        Account {
                            password: password.to_string(),
                            role: None,
                            active_session: Some(session_id),
                        },
                    );
                    *account = Some(acct_key);
                    "ok new\n".to_string()
                }
            }
        }
        "roles" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            if let Some(goddess) = &world.goddess {
                if let Ok(list) = goddess.get_role_list(&name) {
                    let mut out = String::new();
                    for r in &list {
                        let fac = if r.faction.is_empty() {
                            "none".to_string()
                        } else {
                            r.faction.replace(' ', "_")
                        };
                        out.push_str(&format!(
                            "role {} {} {} {} {}\n",
                            r.name, r.series, r.level, r.world, fac
                        ));
                    }
                    out.push_str(&format!("ok roles {}\n", list.len()));
                    return out;
                }
            }
            let accounts = world.accounts.lock().expect("accounts");
            if let Some(role) = accounts.get(&name).and_then(|a| a.role.as_ref()) {
                let fac = if role.stats.faction.is_empty() {
                    "none".to_string()
                } else {
                    role.stats.faction.replace(' ', "_")
                };
                format!(
                    "role {} {} {} {} {}\nok roles 1\n",
                    role.name, role.stats.series, role.stats.level, role.world, fac
                )
            } else {
                "ok roles 0\n".to_string()
            }
        }
        "token" => {
            let Some(ticket) = parts.next() else {
                return "fail invalid_token\n".to_string();
            };
            let pending = {
                let mut tickets = world.tickets.lock().expect("tickets");
                let now = Instant::now();
                tickets.retain(|_, t| t.expires_at > now);
                tickets.remove(ticket)
            };
            let Some(pending) = pending else {
                return "fail invalid_token\n".to_string();
            };
            let acct_key = pending.account.trim().to_ascii_lowercase();
            let reply = enter_role(world, &acct_key, &pending.role, session_id);
            if reply.starts_with("ok ") {
                *account = Some(acct_key);
            }
            reply
        }
        "enter" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(role_name) = parts.next() else {
                return "fail enter <role name>\n".to_string();
            };
            enter_role(world, &name, role_name, session_id)
        }
        "save" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            if world.save_tx.is_none() {
                return "fail goddess_offline\n".to_string();
            }
            let data = {
                let accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get(&name).and_then(|a| a.role.as_ref()) else {
                    return "fail enter first\n".to_string();
                };
                role.to_role_data(&name)
            };
            match save_role_sync(world, data, false) {
                Ok(()) => "msg Đã lưu dữ liệu nhân vật!\nok save\n".to_string(),
                Err(err) => format!("fail save {}\n", clean_line(&err)),
            }
        }
        // move <x> <y> [stand|walk|run]
        "move" => {
            let (Some(name), Some(x), Some(y)) = (
                account.clone(),
                parts.next().and_then(|v| v.parse::<i32>().ok()),
                parts.next().and_then(|v| v.parse::<i32>().ok()),
            ) else {
                return "fail move <x> <y> [stand|walk|run]\n".to_string();
            };
            let req_state = parts.next().map(MoveState::parse).unwrap_or(MoveState::Stand);
            let (prev_fight, trap_vpath): (i32, Option<String>) = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                if role.is_movement_locked() {
                    return format!("fail blocked {} {}\n", role.x, role.y);
                }
                // Anti-cheat: cap effective movement speed by wall-clock time budget.
                // Uses scene units (screen Y scaled by 0.5). Generous slack preserves
                // legitimate client interpolation/jump packets.
                let now_instant = Instant::now();
                let budget_ms = role
                    .last_move_at
                    .map(|t| now_instant.duration_since(t).as_millis().min(5000) as f64)
                    .unwrap_or(1000.0);
                let dist_scene = scene_dist(role.x, role.y, x, y);
                let max_scene = 260.0 + 0.42 * budget_ms;
                if dist_scene > max_scene {
                    role.last_move_at = Some(now_instant);
                    return format!("fail speed_hack {} {}\n", role.x, role.y);
                }
                role.last_move_at = Some(now_instant);
                let prev_fight = role.stats.fight_state;
                role.stats.move_state =
                    if req_state == MoveState::Run && role.stats.fight_state != 0 && role.stats.stamina <= 0 {
                        MoveState::Walk
                    } else {
                        req_state
                    };
                // A region with no file is empty: treat it as blocked. Inside
                // a loaded region check both obstacle kind and half-diagonal shape.
                let ((rx, ry), cell, dx, dy) = jx_data::locate_with_offset(x, y);
                let free = world
                    .obstacles
                    .get(&(role.world, rx, ry))
                    .is_some_and(|g| !jx_data::is_blocked_at(g, cell, dx, dy));
                if !free || (x - role.x).abs() > 1200 || (y - role.y).abs() > 2400 {
                    return format!("fail blocked {} {}\n", role.x, role.y);
                }
                let old_x = role.x;
                let old_y = role.y;
                role.x = x;
                role.y = y;

                let has_safe_zone = world.safe_zones.contains_key(&role.world);
                let steps = ((x - old_x).abs().max((y - old_y).abs()) / 16).max(1);
                let mut hit_trap: Option<u32> = None;
                for i in 0..=steps {
                    let sx = old_x + (x - old_x) * i / steps;
                    let sy = old_y + (y - old_y) * i / steps;
                    if let Some(&tid) = world.traps.get(&(role.world, sx.div_euclid(32), sy.div_euclid(32))) {
                        if has_safe_zone && world.toggle_gate_tids.contains(&tid) {
                            continue;
                        }
                        hit_trap = Some(tid);
                        break;
                    }
                }
                // Many indoor doorway traps (e.g. Wudu Zongzhai, Shaolin halls) sit on
                // obstacle-blocked threshold cells; trigger them when the player walks up adjacent.
                if hit_trap.is_none() && (x != old_x || y != old_y) {
                    let gx = x.div_euclid(32);
                    let gy = y.div_euclid(32);
                    'adj: for (dx, dy) in [
                        (-1, 0), (1, 0), (0, -1), (0, 1),
                        (-1, -1), (1, -1), (-1, 1), (1, 1),
                    ] {
                        let nx = gx + dx;
                        let ny = gy + dy;
                        let Some(&tid) = world.traps.get(&(role.world, nx, ny)) else {
                            continue;
                        };
                        if has_safe_zone && world.toggle_gate_tids.contains(&tid) {
                            continue;
                        }
                        let ((nrx, nry), ncell) = jx_data::locate(nx * 32 + 16, ny * 32 + 16);
                        let is_blocked_trap = world
                            .obstacles
                            .get(&(role.world, nrx, nry))
                            .is_none_or(|g| jx_data::is_blocked(g, ncell));
                        if is_blocked_trap {
                            hit_trap = Some(tid);
                            break 'adj;
                        }
                    }
                }
                let vpath = if let Some(tid) = hit_trap {
                    if tid != role.last_trap_id {
                        role.last_trap_id = tid;
                        world.trap_scripts.get(&tid).cloned()
                    } else {
                        None
                    }
                } else {
                    role.last_trap_id = 0;
                    None
                };
                (prev_fight, vpath)
            };

            let trap_result = trap_vpath
                .as_ref()
                .and_then(|vp| run_role_script(world, &name, vp, "main").ok());

            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            let mut out = String::new();
            let mut tr_prev_world = role.world;
            let mut tr_prev_fight = role.stats.fight_state;
            if let Some((outcome, snap)) = trap_result {
                tr_prev_world = role.world;
                tr_prev_fight = role.stats.fight_state;
                let keep_move = role.stats.move_state;
                role.world = snap.world;
                role.x = snap.x;
                role.y = snap.y;
                role.stats = snap.stats;
                role.stats.move_state = keep_move;
                if outcome.warped.is_some() {
                    role.last_trap_id = 0;
                }
                for m in outcome.messages {
                    out.push_str(&format!("msg {}\n", clean_line(&m)));
                }
                if let Some((w, wx, wy)) = outcome.warped {
                    out.push_str(&format!("warp {w} {wx} {wy}\n"));
                    out.push_str(&world.quest_guide.protocol_lines(role.world, &role.stats));
                }
            }
            let _ = sync_world_transition_fight_state(&world.safe_zones, tr_prev_world, tr_prev_fight, role);
            if role.stats.fight_state != 0 {
                role.open_ktc = false;
            }
            if role.open_box_at.is_some() && !role.is_near_open_box() {
                role.open_box_at = None;
            }
            if role.open_shop_at.is_some() && !role.is_near_open_shop() {
                role.open_shop_at = None;
                role.open_shop_id = 0;
            }
            if role.stats.fight_state != prev_fight {
                if role.stats.fight_state != 0 {
                    out.push_str("msg Bạn đã rời khu an toàn trong thành (Chiến đấu — chạy sẽ tiêu hao thể lực).\n");
                } else {
                    out.push_str("msg Bạn đã vào khu an toàn trong thành (Phi chiến đấu — không thể chiến đấu, chạy không tốn thể lực).\n");
                }
            }
            let fx = role.x;
            let fy = role.y;
            out.push_str(&role.stats.stat_line(&world.player_tables));
            role.stat_dirty = false;
            flush_pending(role, &world.player_tables, &mut out);
            out.push_str(&format!("ok move {fx} {fy}\n"));
            out
        }
        "stats" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            role.stat_dirty = false;
            format!(
                "{}{}ok stats\n",
                role.stats.stat_line(&world.player_tables),
                role.stats.lead_line(&world.player_tables)
            )
        }
        "skills" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get(&name).and_then(|a| a.role.as_ref()) else {
                return "fail enter first\n".to_string();
            };
            format!("{}ok skills\n", role.stats.skill_lines(&world.player_tables))
        }
        "quests" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get(&name).and_then(|a| a.role.as_ref()) else {
                return "fail enter first\n".to_string();
            };
            format!(
                "{}ok quests\n",
                world.quest_guide.protocol_lines(role.world, &role.stats)
            )
        }
        "addstat" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(kind) = parts.next().and_then(StatKind::parse) else {
                return "fail addstat <str|dex|vit|eng> [amount]\n".to_string();
            };
            let amount = parts.next().and_then(|v| v.parse::<i32>().ok()).unwrap_or(1);
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                match role.stats.add_stat(kind, amount, &world.player_tables) {
                    Ok(()) => format!("{}ok addstat\n", role.stats.stat_line(&world.player_tables)),
                    Err(reason) => return format!("fail {reason}\n"),
                }
            };
            save_account_snapshot(world, &name);
            reply
        }
        "addskill" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(skill_id) = parts.next().and_then(|v| v.parse::<u16>().ok()) else {
                return "fail addskill <id>\n".to_string();
            };
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                match role.stats.add_skill(skill_id, &world.player_tables) {
                    Ok(_) => format!(
                        "{}{}ok addskill {skill_id}\n",
                        role.stats.stat_line(&world.player_tables),
                        role.stats.skill_lines(&world.player_tables)
                    ),
                    Err(reason) => return format!("fail {reason}\n"),
                }
            };
            save_account_snapshot(world, &name);
            reply
        }
        "addexp" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let amount = parts.next().and_then(|v| v.parse::<i32>().ok()).unwrap_or(100);
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                role.stats.cash = role.stats.cash.saturating_add(50);
                let levels = role.stats.add_exp(amount, &world.player_tables);
                format!(
                    "{}{}ok addexp {levels}\n",
                    role.stats.stat_line(&world.player_tables),
                    world.quest_guide.protocol_lines(role.world, &role.stats)
                )
            };
            save_account_snapshot(world, &name);
            reply
        }
        // jump <tx> <ty> [skill_id]  (210 Khinh Công, 710 Mê Ảnh Tung, 40 Đoạn Hồn Thích)
        "jump" => {
            let (Some(name), Some(tx), Some(ty)) = (
                account.clone(),
                parts.next().and_then(|v| v.parse::<i32>().ok()),
                parts.next().and_then(|v| v.parse::<i32>().ok()),
            ) else {
                return "fail jump <tx> <ty>\n".to_string();
            };
            let skill_id = parts
                .next()
                .and_then(|v| v.parse::<u16>().ok())
                .filter(|&id| matches!(id, 210 | 710 | 40))
                .unwrap_or(210);
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            if role.stats.is_dead() {
                return "fail player_dead\n".to_string();
            }
            if role.is_movement_locked() {
                return format!("fail blocked {} {}\n", role.x, role.y);
            }
            if role.stats.have_magic(skill_id) < 1 {
                return "fail skill_not_learned\n".to_string();
            }
            if let Some(d) = world.player_tables.skill_def(skill_id) {
                if let Err(err_msg) = d.check_horse(role.stats.horse) {
                    return format!("msg {err_msg}\nfail horse_limit\n");
                }
            }
            let mana_cost = match skill_id {
                710 => 18,
                40 => 12,
                _ => 1,
            };
            if role.stats.mana < mana_cost {
                return "fail no_mana\n".to_string();
            }
            let Some((lx, ly)) = compute_jump_pos(
                &world.obstacles,
                &world.traps,
                &world.toggle_gate_tids,
                role.world,
                role.x,
                role.y,
                tx,
                ty,
            ) else {
                return format!("fail blocked {} {}\n", role.x, role.y);
            };
            role.stats.mana -= mana_cost;
            if role.stats.move_state == MoveState::Sit {
                role.stats.move_state = MoveState::Stand;
            }
            role.x = lx;
            role.y = ly;
            let mut out = String::new();
            if let Some(zone_msg) = sync_zone_fight_state(&world.safe_zones, role) {
                out.push_str(&format!("msg {zone_msg}\n"));
            }
            out.push_str(&role.stats.stat_line(&world.player_tables));
            role.stat_dirty = false;
            flush_pending(role, &world.player_tables, &mut out);
            out.push_str(&format!("ok jump {lx} {ly}\n"));
            out
        }
        // talk <npc_id>
        "talk" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(npc_id) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail talk <npc_id>\n".to_string();
            };
            let script = {
                let accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get(&name).and_then(|a| a.role.as_ref()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                let npcs = world.npcs.lock().expect("npcs");
                let Some(npc) = npcs.iter().find(|n| n.id == npc_id && n.world == role.world) else {
                    return "fail no_npc\n".to_string();
                };
                if npc.kind != 3 {
                    return "fail not_talker\n".to_string();
                }
                if scene_dist(npc.x, npc.y, role.x, role.y) > 400.0 {
                    return "fail too_far\n".to_string();
                }
                if npc.script.is_empty() {
                    let greeting = format!("{} : Xin chào thiếu hiệp! Chúc hành tẩu giang hồ bình an.", npc.name);
                    return format!(
                        "dlg_text {}\ndlg_opt 0 Xác nhận\ndlg_end\nok talk\n",
                        escape_dlg_text(&greeting)
                    );
                }
                npc.script.clone()
            };
            let (outcome, snap) = match run_role_script(world, &name, &script, "main") {
                Ok(r) => r,
                Err(e) => return format!("fail lua {}\n", clean_line(&e)),
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                let prev_world = role.world;
                let prev_fight = role.stats.fight_state;
                role.world = snap.world;
                role.x = snap.x;
                role.y = snap.y;
                role.stats = snap.stats;
                let _ = sync_world_transition_fight_state(&world.safe_zones, prev_world, prev_fight, role);
                let mut out = String::new();
                emit_script_outcome(
                    script,
                    outcome,
                    role,
                    &world.player_tables,
                    &world.quest_guide,
                    &world.item_catalog,
                    &world.next_uid,
                    &mut out,
                );
                out.push_str("ok talk\n");
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        // useobj <obj_id>
        "useobj" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(obj_id) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail useobj <obj_id>\n".to_string();
            };
            let script = {
                let accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get(&name).and_then(|a| a.role.as_ref()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                let Some(obj) = world.map_objs.iter().find(|o| o.id == obj_id && o.world == role.world) else {
                    return "fail no_obj\n".to_string();
                };
                if scene_dist(obj.x, obj.y, role.x, role.y) > 400.0 {
                    return "fail too_far\n".to_string();
                }
                if obj.script.is_empty() {
                    return "ok useobj\n".to_string();
                }
                obj.script.clone()
            };
            let (outcome, snap) = match run_role_script(world, &name, &script, "main") {
                Ok(r) => r,
                Err(e) => return format!("fail lua {}\n", clean_line(&e)),
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                let prev_world = role.world;
                let prev_fight = role.stats.fight_state;
                role.world = snap.world;
                role.x = snap.x;
                role.y = snap.y;
                role.stats = snap.stats;
                let _ = sync_world_transition_fight_state(&world.safe_zones, prev_world, prev_fight, role);
                let mut out = String::new();
                emit_script_outcome(
                    script,
                    outcome,
                    role,
                    &world.player_tables,
                    &world.quest_guide,
                    &world.item_catalog,
                    &world.next_uid,
                    &mut out,
                );
                out.push_str("ok useobj\n");
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        // choose <idx>
        "choose" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(idx) = parts.next().and_then(|v| v.parse::<usize>().ok()) else {
                return "fail choose <idx>\n".to_string();
            };
            let action = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                match role.dialog.take() {
                    None => return "dlg_close\nok choose\n".to_string(),
                    Some(ActiveDialog::Talk {
                        script,
                        pages,
                        cursor,
                        callback,
                    }) => {
                        if cursor + 1 < pages.len() {
                            let next_cur = cursor + 1;
                            let text = pages[next_cur].clone();
                            let opt_label = if next_cur + 1 >= pages.len() && callback.is_empty() {
                                "Xác nhận"
                            } else {
                                "Tiếp tục đối thoại"
                            };
                            role.dialog = Some(ActiveDialog::Talk {
                                script,
                                pages,
                                cursor: next_cur,
                                callback,
                            });
                            return format!(
                                "dlg_text {}\ndlg_opt 0 {opt_label}\ndlg_end\nok choose\n",
                                escape_dlg_text(&text)
                            );
                        } else if !callback.is_empty() {
                            Some((script, callback))
                        } else {
                            None
                        }
                    }
                    Some(ActiveDialog::Select { script, options }) => {
                        if let Some((_, cb)) = options.get(idx) {
                            if !cb.is_empty() {
                                Some((script, cb.clone()))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                }
            };
            let Some((script, cb)) = action else {
                return "dlg_close\nok choose\n".to_string();
            };
            let (outcome, snap) = match run_role_script_arg(world, &name, &script, &cb, idx as i64) {
                Ok(r) => r,
                Err(e) => return format!("fail lua {}\n", clean_line(&e)),
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                let prev_world = role.world;
                let prev_fight = role.stats.fight_state;
                role.world = snap.world;
                role.x = snap.x;
                role.y = snap.y;
                role.stats = snap.stats;
                let _ = sync_world_transition_fight_state(&world.safe_zones, prev_world, prev_fight, role);
                let mut out = String::new();
                emit_script_outcome(
                    script,
                    outcome,
                    role,
                    &world.player_tables,
                    &world.quest_guide,
                    &world.item_catalog,
                    &world.next_uid,
                    &mut out,
                );
                out.push_str("ok choose\n");
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        // attack <npc_id> [skill_id]
        "cast" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(skill_id) = parts.next().and_then(|v| v.parse::<u16>().ok()) else {
                return "fail cast <skill_id>\n".to_string();
            };
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            if role.stats.is_dead() {
                return "fail player_dead\n".to_string();
            }
            if role.stats.have_magic(skill_id) < 1 {
                return "fail skill_not_learned\n".to_string();
            }
            let lv = role.stats.effective_skill_level(skill_id, &world.player_tables);
            let sdef = world.player_tables.skill_def(skill_id);
            if let Some(d) = sdef {
                if let Err(err_msg) = d.check_horse(role.stats.horse) {
                    return format!("msg {err_msg}\nfail horse_limit\n");
                }
                if let Err(req_wp) = d.check_weapon(role.stats.equipped_weapon_code()) {
                    return format!(
                        "msg Kỹ năng này yêu cầu vũ khí: {req_wp}! Hãy mở Hành trang [F4] để đổi vũ khí.\nfail wrong_weapon\n"
                    );
                }
            }
            let mana_cost = sdef.map(|d| d.mana_cost(lv)).unwrap_or(6);
            if role.stats.mana < mana_cost {
                return "fail no_mana\n".to_string();
            }
            let is_aura = sdef.is_some_and(|d| d.is_aura);
            let msg = if is_aura {
                if role.active_aura.is_some_and(|(aid, _)| aid == skill_id) {
                    role.active_aura = Some((skill_id, lv));
                    "Vòng sáng hỗ trợ đang bật!".to_string()
                } else {
                    role.stats.mana -= mana_cost;
                    role.active_aura = Some((skill_id, lv));
                    "Đã bật vòng sáng hỗ trợ!".to_string()
                }
            } else {
                role.stats.mana -= mana_cost;
                match skill_id {
                    // Heal / Restore HP+MP (Từ Hàng Phổ Độ, Băng Tâm Thiện Duyên, Phổ Độ Chúng Sinh, Mộng Điệp, Bế Nguyệt Phất Trần)
                    93 | 269 | 332 | 712 => {
                        let heal = (role.stats.life_max * (20 + lv).min(55)) / 100;
                        role.stats.life = (role.stats.life + heal).min(role.stats.life_max);
                        format!("Thi triển võ công hồi phục +{heal} Sinh lực!")
                    }
                    89 => {
                        let mp_gain = (role.stats.mana_max * (20 + lv).min(50)) / 100;
                        role.stats.mana = (role.stats.mana + mp_gain).min(role.stats.mana_max);
                        format!("Thi triển Mộng Điệp hồi phục +{mp_gain} Nội lực!")
                    }
                    _ => {
                        let hp_gain = (role.stats.life_max / 10).max(40);
                        role.stats.life = (role.stats.life + hp_gain).min(role.stats.life_max);
                        role.stats.stamina = role.stats.stamina_max;
                        "Kích hoạt võ công hỗ trợ thành công!".to_string()
                    }
                }
            };
            format!(
                "msg {msg}\n{}ok cast {skill_id}\n",
                role.stats.stat_line(&world.player_tables)
            )
        }
        "aura" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let skill_id = parts.next().and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            if skill_id == 0 {
                role.active_aura = None;
                return "ok aura 0\n".to_string();
            }
            if role.stats.is_dead() {
                return "fail player_dead\n".to_string();
            }
            if role.stats.have_magic(skill_id) < 1 {
                return "fail skill_not_learned\n".to_string();
            }
            let sdef = world.player_tables.skill_def(skill_id);
            if !sdef.is_some_and(|d| d.is_aura) {
                role.active_aura = None;
                return "ok aura 0\n".to_string();
            }
            let lv = role.stats.effective_skill_level(skill_id, &world.player_tables);
            role.active_aura = Some((skill_id, lv));
            format!("ok aura {skill_id}\n")
        }
        "attack" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(npc_id) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail attack <npc_id> [skill_id]\n".to_string();
            };
            let skill_id = parts.next().and_then(|v| v.parse::<u16>().ok()).unwrap_or(53);
            if skill_id == 210 {
                return "fail not_attack_skill\n".to_string();
            }
            let now = world.frames.load(Ordering::Relaxed);
            let is_npc = world
                .npcs
                .lock()
                .expect("npcs")
                .iter()
                .any(|n| n.id == npc_id);
            if !is_npc {
                return attack_player_target(world, &name, npc_id, skill_id, now);
            }

            enum CombatStep {
                Hit { dmg: i32, hp: i32, hp_max: i32 },
                Kill {
                    dmg: i32,
                    hp_max: i32,
                    ev: NpcDeathEvent,
                },
                Miss,
            }

            let mut splash_deaths: Vec<NpcDeathEvent> = Vec::new();
            let step = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                if role.stats.fight_state == 0 {
                    return "fail safe_zone\n".to_string();
                }
                // Anti-cheat: enforce JX1 AttackFrame/CastFrame cadence with 15% network jitter margin.
                let now_instant = Instant::now();
                let min_interval_ms = (role
                    .stats
                    .attack_interval_ms(&world.player_tables, skill_id)
                    * 85
                    / 100)
                    .max(150);
                if let Some(last) = role.last_attack_at {
                    if now_instant.duration_since(last).as_millis() < min_interval_ms {
                        return "fail too_fast\n".to_string();
                    }
                }
                role.last_attack_at = Some(now_instant);
                let prev_temps = [
                    role.stats.task_temps.get(&28).copied().unwrap_or(0),
                    role.stats.task_temps.get(&29).copied().unwrap_or(0),
                    role.stats.task_temps.get(&30).copied().unwrap_or(0),
                ];
                let skill_lv = if CharacterStats::is_basic_attack(skill_id) {
                    1
                } else {
                    if role.stats.have_magic(skill_id) < 1 {
                        return "fail skill_not_learned\n".to_string();
                    }
                    role.stats.effective_skill_level(skill_id, &world.player_tables)
                };
                let sdef = world.player_tables.skill_def(skill_id);
                if !CharacterStats::is_basic_attack(skill_id) {
                    if let Some(d) = sdef {
                        if d.skill_style == 3 {
                            return "msg Kỹ năng bị động chỉ hỗ trợ cộng điểm, không thể trực tiếp thi triển.\nfail passive_skill\n".to_string();
                        }
                        if d.is_aura {
                            return "msg Kỹ năng vòng sáng chỉ hỗ trợ, không thể dùng để tấn công trực tiếp.\nfail aura_skill\n".to_string();
                        }
                        if let Err(err_msg) = d.check_horse(role.stats.horse) {
                            return format!("msg {err_msg}\nfail horse_limit\n");
                        }
                        if let Err(req_wp) = d.check_weapon(role.stats.equipped_weapon_code()) {
                            return format!(
                                "msg Kỹ năng này yêu cầu vũ khí: {req_wp}! Hãy mở Hành trang [F4] để đổi vũ khí.\nfail wrong_weapon\n"
                            );
                        }
                    }
                }
                let mana_cost = if CharacterStats::is_basic_attack(skill_id) {
                    0
                } else {
                    sdef.map(|d| d.mana_cost(skill_lv)).unwrap_or(4)
                };
                if role.stats.mana < mana_cost {
                    return "fail no_mana\n".to_string();
                }
                let max_range = world.player_tables.skill_range(skill_id) as f64 + 64.0;
                let aoe_radius = if CharacterStats::is_basic_attack(skill_id) {
                    0.0
                } else {
                    sdef.map(|d| d.aoe_radius()).unwrap_or(0.0)
                };
                let player_ar = role.stats.attack_rating();
                let seed = now ^ ((npc_id as u64) << 12) ^ (role.x as u64);
                let base_dmg = damage_roll(role.stats.damage_min(), role.stats.damage_max(), seed ^ 0xA55A);
                let eval_dmg = {
                    let root = world.root.lock().expect("root");
                    let boosted = role.stats.skills_with_equip_bonus(&world.player_tables);
                    let mut ev = crate::player::SkillDef::evaluate_skill_damage_with_passives(
                        &root,
                        Some(&world.player_tables),
                        &boosted,
                        sdef,
                        skill_id,
                        base_dmg,
                        skill_lv,
                        seed ^ 0x5A5A,
                    );
                    role.stats.snapshot_equip_elem_damage(&mut ev);
                    ev
                };
                let phys_base = eval_dmg.phys_dmg;
                let elem_base = eval_dmg.elem_dmg;
                let elem = eval_dmg.elem;

                let mut npcs = world.npcs.lock().expect("npcs");
                let primary_idx = match npcs.iter().position(|n| n.id == npc_id && n.world == role.world) {
                    Some(idx) => idx,
                    None => {
                        drop(npcs);
                        return "fail no_npc\n".to_string();
                    }
                };
                if npcs[primary_idx].kind != 0 {
                    return "fail not_hostile\n".to_string();
                }
                if npcs[primary_idx].state.is_dead() {
                    return "fail dead\n".to_string();
                }
                let (tx, ty, tworld) = (npcs[primary_idx].x, npcs[primary_idx].y, npcs[primary_idx].world);
                let dist = scene_dist(tx, ty, role.x, role.y);
                if dist > max_range {
                    return "fail too_far\n".to_string();
                }

                role.stats.mana -= mana_cost;
                if role.stats.move_state == MoveState::Sit {
                    role.stats.move_state = MoveState::Stand;
                }
                role.last_combat_tick = now;

                // Check hit via `AttackRating` (`player_ar` vs `npc.def`) when basic attack,
                // `IsUseAR` is enabled on `SkillDef`, or outer physical attack (`eval_dmg.is_outer`).
                let uses_ar = CharacterStats::is_basic_attack(skill_id)
                    || sdef.is_some_and(|d| d.is_use_ar)
                    || eval_dmg.is_outer;

                let flight_frames = sdef
                    .map(|d| d.projectile_flight_frames(skill_id, dist))
                    .unwrap_or(0);
                if flight_frames > 0 {
                    drop(npcs);
                    let abrade_seed = now ^ ((npc_id as u64) << 12) ^ (role.x as u64) ^ 0x4142_5241;
                    let (abraded, notices) = role.stats.abrade_equipped(AbradeKind::Attack, abrade_seed);
                    if abraded {
                        role.inv_dirty = true;
                        role.pending_msgs.extend(notices);
                    }
                    role.stat_dirty = true;
                    let mut out = String::new();
                    flush_pending(role, &world.player_tables, &mut out);
                    out.push_str(&format!("ok attack {npc_id}\n"));
                    drop(accounts);
                    world.projectiles.lock().expect("projectiles").push(PendingProjectile {
                        acct: name,
                        world_id: tworld,
                        npc_id,
                        skill_lv,
                        impact_tick: now + flight_frames,
                        player_ar,
                        seed,
                        aoe_radius,
                        uses_ar,
                        phys_base,
                        elem_base,
                        elem,
                        eval_dmg,
                        prev_temps,
                    });
                    return out;
                }

                let apply_elem = |target: &mut crate::combat::NpcInstance, base: i32| -> i32 {
                    apply_skill_element_effect(target, now, skill_lv, &eval_dmg, elem, base)
                };

                let primary_step = {
                    let npc = &mut npcs[primary_idx];
                    let was_unaggroed = npc.aggro.is_none();
                    if !uses_ar || check_hit_target(player_ar, npc.def, eval_dmg.ignore_def, seed) {
                        let mitigated = npc.apply_split_resist(phys_base, elem_base, elem);
                        let dmg = apply_deadly_strike(
                            apply_elem(npc, mitigated).max(1),
                            hit_deadly_pct(&role.stats, &eval_dmg),
                            seed ^ 0xC817,
                        );
                        npc.hp = (npc.hp - dmg).max(0);
                        if npc.hp <= 0 {
                            npc.state = NpcState::Dead {
                                death_tick: now,
                                revive_at: now + npc.revive_ticks,
                            };
                            npc.aggro = None;
                            let kill_step = CombatStep::Kill {
                                dmg,
                                hp_max: npc.hp_max,
                                ev: NpcDeathEvent {
                                    acct: name.clone(),
                                    npc_id: npc.id,
                                    exp: npc.exp,
                                    npc_level: npc.level,
                                    npc_elite: npc.elite,
                                    npc_name: npc.name.clone(),
                                    npc_world: npc.world,
                                    npc_x: npc.x,
                                    npc_y: npc.y,
                                    has_drops: npc.has_drops,
                                    drop_rate_file: npc.drop_rate_file.clone(),
                                    script: npc.script.clone(),
                                    prev_temps,
                                },
                            };
                            // Mirrors KNpc.cpp:1076 (`m_cGold.RecoverBackData()` on death)
                            npc.recover_gold_data();
                            kill_step
                        } else {
                            if !matches!(npc.state, NpcState::Attack { .. }) {
                                npc.state = NpcState::Hurt { until: now + 4 };
                            }
                            if was_unaggroed {
                                npc.next_attack_tick = now + 8;
                            }
                            npc.aggro = Some(name.clone());
                            CombatStep::Hit {
                                dmg,
                                hp: npc.hp,
                                hp_max: npc.hp_max,
                            }
                        }
                    } else {
                        if was_unaggroed {
                            npc.next_attack_tick = now + 8;
                        }
                        npc.aggro = Some(name.clone());
                        CombatStep::Miss
                    }
                };

                // AOE multi-target splash for area/multi-missile skills (up to 6 additional nearby mobs)
                if aoe_radius > 0.0 {
                    let mut splash_count = 0usize;
                    let splash_phys = ((phys_base * 75) / 100).max(0);
                    let splash_elem = ((elem_base * 75) / 100).max(0);
                    for (idx, other) in npcs.iter_mut().enumerate() {
                        if idx == primary_idx
                            || other.world != tworld
                            || other.kind != 0
                            || other.state.is_dead()
                        {
                            continue;
                        }
                        if scene_dist(other.x, other.y, tx, ty) > aoe_radius {
                            continue;
                        }
                        let smitigated = other.apply_split_resist(splash_phys, splash_elem, elem);
                        let sdmg = apply_deadly_strike(
                            apply_elem(other, smitigated).max(1),
                            hit_deadly_pct(&role.stats, &eval_dmg),
                            seed ^ 0xC817 ^ (other.id as u64),
                        );
                        other.hp = (other.hp - sdmg).max(0);
                        role.stats
                            .apply_steal(sdmg, eval_dmg.steal_life, eval_dmg.steal_mana);
                        if other.hp <= 0 {
                            other.state = NpcState::Dead {
                                death_tick: now,
                                revive_at: now + other.revive_ticks,
                            };
                            other.aggro = None;
                            let hp_max = other.hp_max;
                            splash_deaths.push(NpcDeathEvent {
                                acct: name.clone(),
                                npc_id: other.id,
                                exp: other.exp,
                                npc_level: other.level,
                                npc_elite: other.elite,
                                npc_name: other.name.clone(),
                                npc_world: other.world,
                                npc_x: other.x,
                                npc_y: other.y,
                                has_drops: other.has_drops,
                                drop_rate_file: other.drop_rate_file.clone(),
                                script: other.script.clone(),
                                prev_temps,
                            });
                            other.recover_gold_data();
                            role.pending_events
                                .push(format!("hit {} {} 0 {}", other.id, sdmg, hp_max));
                        } else {
                            if !matches!(other.state, NpcState::Attack { .. }) {
                                other.state = NpcState::Hurt { until: now + 4 };
                            }
                            if other.aggro.is_none() {
                                other.next_attack_tick = now + 10;
                            }
                            other.aggro = Some(name.clone());
                            role.pending_events.push(format!(
                                "hit {} {} {} {}",
                                other.id, sdmg, other.hp, other.hp_max
                            ));
                        }
                        splash_count += 1;
                        if splash_count >= 6 {
                            break;
                        }
                    }
                }
                match &primary_step {
                    CombatStep::Hit { dmg, .. } | CombatStep::Kill { dmg, .. } => {
                        role.stats
                            .apply_steal(*dmg, eval_dmg.steal_life, eval_dmg.steal_mana);
                    }
                    CombatStep::Miss => {}
                }
                primary_step
            };

            for sev in &splash_deaths {
                finalize_background_npc_death(world, now, sev);
            }

            let (death_msgs, death_skills_changed) = if let CombatStep::Kill { ref ev, .. } = step {
                run_ondeath_script(world, ev)
            } else {
                (Vec::new(), false)
            };

            let was_kill = matches!(step, CombatStep::Kill { .. });
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let party_exp = match &step {
                    CombatStep::Kill { ev, .. } => party_kill_exp(world, &mut accounts, ev),
                    _ => None,
                };
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                let mut out = String::new();
                match step {
                    CombatStep::Miss => {
                        out.push_str(&format!("miss {npc_id}\n"));
                    }
                    CombatStep::Hit { dmg, hp, hp_max } => {
                        out.push_str(&format!("hit {npc_id} {dmg} {hp} {hp_max}\n"));
                    }
                    CombatStep::Kill { dmg, hp_max, ev } => {
                        out.push_str(&format!("hit {npc_id} {dmg} 0 {hp_max}\n"));
                        apply_npc_death_rewards(
                            world,
                            now,
                            role,
                            &ev,
                            party_exp,
                            death_msgs,
                            death_skills_changed,
                            &mut out,
                        );
                    }
                }
                let abrade_seed = now ^ ((npc_id as u64) << 12) ^ (role.x as u64) ^ 0x4142_5241;
                let (abraded, notices) = role.stats.abrade_equipped(AbradeKind::Attack, abrade_seed);
                if abraded {
                    role.inv_dirty = true;
                    role.pending_msgs.extend(notices);
                }
                role.stat_dirty = true;
                flush_pending(role, &world.player_tables, &mut out);
                out.push_str(&format!("ok attack {npc_id}\n"));
                out
            };
            if was_kill {
                save_account_snapshot(world, &name);
            }
            out
        }
        // npcs <x> <y> <rx> [ry]: NPCs in the player's world near (x, y).
        "npcs" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let v: Vec<i32> = parts.filter_map(|p| p.parse().ok()).collect();
            let (cx, cy, rx, ry) = match v[..] {
                [cx, cy, r] => (cx, cy, r.clamp(600, 4000), (r * 2).clamp(1200, 8000)),
                [cx, cy, rx, ry] => (cx, cy, rx.clamp(600, 4000), ry.clamp(1200, 8000)),
                _ => return "fail npcs <x> <y> <rx> [ry]\n".to_string(),
            };
            let now = world.frames.load(Ordering::Relaxed);
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            let mut out = String::new();
            flush_pending(role, &world.player_tables, &mut out);
            let role_world = role.world;
            let mut n = 0;
            {
                let npcs = world.npcs.lock().expect("npcs");
                for npc in npcs.iter() {
                    if npc.world == role_world
                        && npc.visible_at(now)
                        && (npc.x - cx).abs() <= rx
                        && (npc.y - cy).abs() <= ry
                    {
                        let mut status_flags: u8 = 0;
                        if npc.poison_ticks > 0 {
                            status_flags |= 1;
                        }
                        if now < npc.slow_until {
                            status_flags |= 2;
                        }
                        if now < npc.stun_until {
                            status_flags |= 4;
                        }
                        out.push_str(&format!(
                            "npc {} {} {} {} {} {} {} {} {} {} {} {}\n",
                            npc.id,
                            npc.x,
                            npc.y,
                            npc.template,
                            npc.cur_frame,
                            npc.kind,
                            npc.level,
                            npc.hp,
                            npc.hp_max,
                            npc.state.protocol_name(),
                            status_flags,
                            npc.name.replace(' ', "_")
                        ));
                        n += 1;
                    }
                }
            }
            {
                let ground = world.ground_items.lock().expect("ground_items");
                for g in ground.iter() {
                    if g.world == role_world && (g.x - cx).abs() <= rx && (g.y - cy).abs() <= ry {
                        out.push_str(&g.protocol_line());
                    }
                }
            }
            out.push_str("drops_end\n");
            for obj in &world.map_objs {
                if obj.world == role_world && (obj.x - cx).abs() <= rx && (obj.y - cy).abs() <= ry {
                    out.push_str(&format!(
                        "mapobj {} {} {} {} {} {}\n",
                        obj.id,
                        obj.x,
                        obj.y,
                        obj.data_id,
                        obj.dir,
                        obj.name.replace(' ', "_")
                    ));
                }
            }
            out.push_str("mapobjs_end\n");
            for (acct_name, acct) in accounts.iter() {
                if acct_name == &name {
                    continue;
                }
                let Some(other) = acct.role.as_ref() else {
                    continue;
                };
                if other.world != role_world
                    || (other.x - cx).abs() > rx
                    || (other.y - cy).abs() > ry
                {
                    continue;
                }
                let mut hash: u32 = 2166136261;
                for b in acct_name.as_bytes() {
                    hash ^= *b as u32;
                    hash = hash.wrapping_mul(16777619);
                }
                let mstate = match other.stats.move_state {
                    MoveState::Run => "run",
                    MoveState::Walk => "walk",
                    MoveState::Sit => "sit",
                    MoveState::Stand => "stand",
                };
                let (hp_p, hp_lv) = other.stats.equipped[0]
                    .as_ref()
                    .map(|i| (i.particular as i32, i.level))
                    .unwrap_or((-1, 0));
                let (ar_p, ar_lv) = other.stats.equipped[3]
                    .as_ref()
                    .map(|i| (i.particular as i32, i.level))
                    .unwrap_or((-1, 0));
                let (wp_d, wp_p, wp_lv) = other.stats.equipped[2]
                    .as_ref()
                    .map(|i| (i.detail as i32, i.particular as i32, i.level))
                    .unwrap_or((-1, -1, 0));
                let eff_rs = other.stats.run_speed + if other.stats.horse { 6 } else { 0 };
                let has_gold = other
                    .stats
                    .equipped
                    .iter()
                    .flatten()
                    .any(|i| i.quality >= 2 && i.detail != 10);
                let camp = if other.stats.cur_camp != 0 {
                    other.stats.cur_camp
                } else if other.stats.camp != 0 {
                    other.stats.camp
                } else {
                    crate::player::faction_camp(&other.stats.faction)
                };
                out.push_str(&format!(
                    "player {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}\n",
                    hash,
                    other.x,
                    other.y,
                    other.stats.life,
                    other.stats.life_max,
                    other.stats.level,
                    if other.stats.horse { 1 } else { 0 },
                    mstate,
                    eff_rs,
                    hp_p,
                    hp_lv,
                    ar_p,
                    ar_lv,
                    wp_d,
                    wp_p,
                    wp_lv,
                    other.name.replace(' ', "_"),
                    other.stats.sex,
                    if has_gold { 1 } else { 0 },
                    camp
                ));
            }
            out.push_str("players_end\n");
            out.push_str(&format!("ok npcs {n}\n"));
            out
        }
        "inv" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get(&name).and_then(|a| a.role.as_ref()) else {
                return "fail enter first\n".to_string();
            };
            format!("{}ok inv\n", role.stats.inv_lines())
        }
        "team_invite" | "team_reply" | "team_leave" | "team_dismiss" | "team_kick" | "team_captain"
        | "team_nearby" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            crate::team::command(world, &name, verb, &mut parts)
        }
        "trade" | "trade_accept" | "trade_decline" | "trade_offer" | "trade_remove" | "trade_cash" | "trade_lock" | "trade_cancel" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            crate::trade::command(world, &name, verb, &mut parts)
        }
        "pickup" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(drop_id) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail pickup <drop_id>\n".to_string();
            };
            enum PickupStep {
                Done(String),
                RunScript {
                    picked_meta: (u32, i32, i32, i32, u64),
                    item: crate::item::ItemInstance,
                    script: String,
                },
            }
            let step = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                let mut ground = world.ground_items.lock().expect("ground_items");
                let Some(pos) = ground.iter().position(|g| g.id == drop_id && g.world == role.world) else {
                    return "fail no_drop\n".to_string();
                };
                if scene_dist(ground[pos].x, ground[pos].y, role.x, role.y) > 170.0 {
                    return "fail too_far\n".to_string();
                }
                let picked = ground.remove(pos);
                let mut out = String::new();
                match picked.kind {
                    GroundKind::Money(amt) => {
                        role.stats.cash = role.stats.cash.saturating_add(amt);
                        out.push_str(&format!("msg Nhặt được {amt} lượng bạc!\n"));
                        out.push_str(&role.stats.stat_line(&world.player_tables));
                        role.stat_dirty = false;
                        out.push_str(&format!("ok pickup {drop_id}\n"));
                        PickupStep::Done(out)
                    }
                    GroundKind::Item(item) => {
                        if let Some(script_vpath) = world
                            .item_catalog
                            .item_script(item.genre, item.detail, item.particular)
                        {
                            PickupStep::RunScript {
                                picked_meta: (
                                    picked.id,
                                    picked.world,
                                    picked.x,
                                    picked.y,
                                    picked.spawned_tick,
                                ),
                                item,
                                script: script_vpath.to_string(),
                            }
                        } else {
                            let iname = item.name.clone();
                            match role.stats.add_to_bag(item) {
                                Ok(_) => {
                                    out.push_str(&format!("msg Nhặt được trang bị [{iname}]!\n"));
                                    out.push_str(&role.stats.inv_lines());
                                    out.push_str(&format!("ok pickup {drop_id}\n"));
                                    PickupStep::Done(out)
                                }
                                Err(item) => {
                                    ground.insert(
                                        pos,
                                        GroundItem {
                                            id: picked.id,
                                            world: picked.world,
                                            x: picked.x,
                                            y: picked.y,
                                            spawned_tick: picked.spawned_tick,
                                            kind: GroundKind::Item(item),
                                        },
                                    );
                                    return "msg Hành trang không đủ chỗ trống!\nfail bag_full\n".to_string();
                                }
                            }
                        }
                    }
                }
            };
            let out = match step {
                PickupStep::Done(out) => out,
                PickupStep::RunScript {
                    picked_meta: (gid, gworld, gx, gy, gtick),
                    item,
                    script,
                } => {
                    let script_res = run_role_script_arg(world, &name, &script, "PickUp", item.uid as i64);
                    let mut out = String::new();
                    let (consumed, updated_stats) = match script_res {
                        Ok((outcome, snap)) => {
                            for m in &outcome.messages {
                                out.push_str(&format!("msg {}\n", clean_line(m)));
                            }
                            (outcome.return_int == Some(0), Some(snap.stats))
                        }
                        Err(_) => (false, None),
                    };
                    let mut accounts = world.accounts.lock().expect("accounts");
                    let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                        return "fail enter first\n".to_string();
                    };
                    if let Some(new_stats) = updated_stats {
                        role.stats = new_stats;
                    }
                    if consumed {
                        out.push_str(&format!("msg Nhặt được [{}]!\n", item.name));
                        out.push_str(&role.stats.stat_line(&world.player_tables));
                        role.stat_dirty = false;
                        out.push_str(&world.quest_guide.protocol_lines(role.world, &role.stats));
                    } else {
                        let iname = item.name.clone();
                        match role.stats.add_to_bag(item) {
                            Ok(_) => {
                                out.push_str(&format!("msg Nhặt được [{iname}]!\n"));
                                out.push_str(&role.stats.inv_lines());
                            }
                            Err(item) => {
                                let mut ground = world.ground_items.lock().expect("ground_items");
                                ground.push(GroundItem {
                                    id: gid,
                                    world: gworld,
                                    x: gx,
                                    y: gy,
                                    spawned_tick: gtick,
                                    kind: GroundKind::Item(item),
                                });
                                return "msg Hành trang không đủ chỗ trống!\nfail bag_full\n".to_string();
                            }
                        }
                    }
                    out.push_str(&format!("ok pickup {drop_id}\n"));
                    out
                }
            };
            save_account_snapshot(world, &name);
            out
        }
        "equip" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail equip <uid> [slot]\n".to_string();
            };
            let target_slot = parts.next().and_then(|v| v.parse::<usize>().ok());
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                match role.stats.equip_from_bag_slot(uid, target_slot, &world.player_tables) {
                    Ok(iname) => {
                        role.stat_dirty = false;
                        format!(
                            "msg Đã trang bị [{iname}]!\n{}{}ok equip {uid}\n",
                            role.stats.stat_line(&world.player_tables),
                            role.stats.inv_lines()
                        )
                    }
                    Err(reason) => return format!("fail {reason}\n"),
                }
            };
            save_account_snapshot(world, &name);
            reply
        }
        "unequip" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(slot) = parts.next().and_then(|v| v.parse::<usize>().ok()) else {
                return "fail unequip <slot>\n".to_string();
            };
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                match role.stats.unequip_slot(slot, &world.player_tables) {
                    Ok(iname) => {
                        role.stat_dirty = false;
                        format!(
                            "msg Đã tháo [{iname}] về hành trang!\n{}{}ok unequip {slot}\n",
                            role.stats.stat_line(&world.player_tables),
                            role.stats.inv_lines()
                        )
                    }
                    Err(reason) => return format!("fail {reason}\n"),
                }
            };
            save_account_snapshot(world, &name);
            reply
        }
        "dropitem" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail dropitem <uid>\n".to_string();
            };
            let now = world.frames.load(Ordering::Relaxed);
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                let Some(item) = role.stats.remove_from_bag(uid) else {
                    return "fail no_item\n".to_string();
                };
                let iname = item.name.clone();
                let drop_id = world.next_uid.fetch_add(1, Ordering::Relaxed);
                {
                    let mut ground = world.ground_items.lock().expect("ground_items");
                    ground.push(GroundItem {
                        id: drop_id,
                        world: role.world,
                        x: role.x,
                        y: role.y,
                        spawned_tick: now,
                        kind: GroundKind::Item(item),
                    });
                }
                format!("msg Đã vứt bỏ [{iname}]!\n{}ok dropitem {uid}\n", role.stats.inv_lines())
            };
            save_account_snapshot(world, &name);
            reply
        }
        // revive: "Về thành dưỡng sức" (KPlayer::Revive(REMOTE_REVIVE_TYPE))
        "revive" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.stats.is_dead() {
                    return "fail not_dead\n".to_string();
                }
                let (rw, rx, ry) = world.resolve_revive_pos(role.stats.rev_pos.0, role.stats.rev_pos.1, role.world);
                role.world = rw;
                role.x = rx;
                role.y = ry;
                role.last_trap_id = 0;
                role.dialog = None;
                role.open_box_at = None;
                role.open_shop_at = None;
                role.open_shop_id = 0;
                role.open_ktc = false;
                role.stats.fight_state = 0;
                role.stats.move_state = MoveState::Stand;
                role.stats.clear_potion_states();
                role.stats.life = role.stats.life_max;
                role.stats.mana = role.stats.mana_max;
                role.stats.stamina = role.stats.stamina_max;
                role.stat_dirty = false;
                {
                    let mut npcs = world.npcs.lock().expect("npcs");
                    for npc in npcs.iter_mut() {
                        if npc.aggro.as_deref() == Some(name.as_str()) {
                            npc.aggro = None;
                        }
                    }
                }
                let mut out = String::new();
                out.push_str(&role.stats.stat_line(&world.player_tables));
                out.push_str(&format!("warp {rw} {rx} {ry}\n"));
                out.push_str("msg Bạn đã về thành dưỡng sức!\n");
                out.push_str(&format!("ok revive {rw} {rx} {ry}\n"));
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        "horse" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            if !role.stats.horse {
                if role.stats.equipped[10].is_none() {
                    return "msg Bạn không có ngựa!\nfail no_horse\n".to_string();
                }
                role.stats.horse = true;
            } else {
                role.stats.horse = false;
            }
            let on = if role.stats.horse { 1 } else { 0 };
            let msg = if role.stats.horse {
                "Đã lên ngựa! Tốc độ di chuyển tăng mạnh."
            } else {
                "Đã xuống ngựa."
            };
            format!("msg {msg}\n{}ok horse {on}\n", role.stats.stat_line(&world.player_tables))
        }
        "warp" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(wid) = parts.next().and_then(|v| v.parse::<i32>().ok()) else {
                return "fail warp <world_id>\n".to_string();
            };
            if !world.loaded_worlds.contains_key(&wid) {
                return "fail map_not_loaded\n".to_string();
            }
            let (rw, sx, sy) = if wid == 193 {
                let tx = 145 * 256 + 128;
                let ty = 183 * 512 + 256;
                find_nearest_open_walkable(&world.obstacles, wid, tx, ty, 1, 16)
                    .map(|(nx, ny)| (wid, nx, ny))
                    .unwrap_or_else(|| world.resolve_revive_pos(wid, -1, wid))
            } else if wid == 90 {
                let tx = 226 * 256 + 128;
                let ty = 205 * 512 + 256;
                find_nearest_open_walkable(&world.obstacles, wid, tx, ty, 1, 16)
                    .map(|(nx, ny)| (wid, nx, ny))
                    .unwrap_or_else(|| world.resolve_revive_pos(wid, -1, wid))
            } else {
                world.resolve_revive_pos(wid, -1, wid)
            };
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            let prev_world = role.world;
            let prev_fight = role.stats.fight_state;
            role.world = rw;
            role.x = sx;
            role.y = sy;
            role.last_trap_id = 0;
            role.open_box_at = None;
            role.open_shop_at = None;
                role.open_shop_id = 0;
            role.open_ktc = false;
            let _ = sync_world_transition_fight_state(&world.safe_zones, prev_world, prev_fight, role);
            role.stat_dirty = false;
            let mut out = format!(
                "warp {rw} {sx} {sy}\n{}",
                role.stats.stat_line(&world.player_tables)
            );
            datau_on_enter_world(role, &mut out);
            out.push_str(&format!("ok warp {rw}\n"));
            out
        }
        // StoreBox (Rương Chứa Đồ 6×10 = 60 ô + gửi/rút tiền) — bắt buộc gặp NPC/Rương trong thành
        "box_open" => {
            "msg Hãy đến gặp Rương Chứa Đồ trong thành để mở rương!\nfail need_npc\n".to_string()
        }
        "box_close" => {
            if let Some(name) = account.clone() {
                let mut accounts = world.accounts.lock().expect("accounts");
                if let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) {
                    role.open_box_at = None;
                }
            }
            "ok box_close\n".to_string()
        }
        "shop_close" => {
            if let Some(name) = account.clone() {
                let mut accounts = world.accounts.lock().expect("accounts");
                if let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) {
                    role.open_shop_at = None;
                    role.open_shop_id = 0;
                    role.open_ktc = false;
                }
            }
            "ok shop_close\n".to_string()
        }
        "dialog_close" => {
            if let Some(name) = account.clone() {
                let mut accounts = world.accounts.lock().expect("accounts");
                if let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) {
                    role.dialog = None;
                }
            }
            "ok dialog_close\n".to_string()
        }
        // Kỳ Trân Các: giữ nút mở nhanh nhưng chỉ cho mở trong khu vực phi chiến đấu (fight_state == 0)
        "ktc_open" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let mut accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                return "fail enter first\n".to_string();
            };
            if role.stats.fight_state != 0 {
                role.open_ktc = false;
                return "msg Chỉ có thể mở Kỳ Trân Các trong khu vực không chiến đấu (phi chiến đấu)!\nfail combat_zone\n".to_string();
            }
            role.open_ktc = true;
            "shop_open 0\nok ktc_open\n".to_string()
        }
        "bag_move" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail bag_move <uid> [tab] <gx> <gy>\n".to_string();
            };
            let p1 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let p2 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let p3 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let (tab, gx, gy) = match (p1, p2, p3) {
                (Some(t), Some(x), Some(y)) => (t, x, y),
                (Some(x), Some(y), None) => (0, x, y),
                _ => return "fail bag_move <uid> [tab] <gx> <gy>\n".to_string(),
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                match role.stats.move_in_bag(uid, tab, gx, gy) {
                    Ok(other) => format!("{}ok bag_move {uid}{}\n", role.stats.inv_lines(), exchanged(other)),
                    Err("no_space") => return "msg Không thể đặt vật phẩm vào vị trí này!\nfail no_space\n".to_string(),
                    Err(e) => return format!("fail {e}\n"),
                }
            };
            save_account_snapshot(world, &name);
            out
        }
        "box_put" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail box_put <uid> [[tab] gx gy]\n".to_string();
            };
            let p1 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let p2 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let p3 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let target = match (p1, p2, p3) {
                (Some(t), Some(x), Some(y)) => Some((t, x, y)),
                (Some(x), Some(y), None) => Some((0, x, y)),
                _ => None,
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.is_near_open_box() {
                    role.open_box_at = None;
                    return "msg Hãy đến gặp Rương Chứa Đồ trong thành để cất vật phẩm!\nfail need_npc\n".to_string();
                }
                match role.stats.put_in_store_box(uid, target) {
                    Ok((iname, other)) => {
                        let mut out = format!("msg Đã cất [{iname}] vào Rương chứa đồ.\n");
                        out.push_str(&role.stats.inv_lines());
                        out.push_str(&role.stats.stat_line(&world.player_tables));
                        emit_store_box_lines(role, &mut out);
                        out.push_str(&format!("ok box_put {uid}{}\n", exchanged(other)));
                        out
                    }
                    Err("box_full") => return "msg Rương chứa đồ không đủ chỗ trống!\nfail box_full\n".to_string(),
                    Err("box_no_space") => return "msg Vị trí trong Rương đã bị chiếm hoặc không đủ ô!\nfail box_no_space\n".to_string(),
                    Err(e) => return format!("fail {e}\n"),
                }
            };
            save_account_snapshot(world, &name);
            out
        }
        "box_take" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail box_take <uid> [[tab] gx gy]\n".to_string();
            };
            let p1 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let p2 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let p3 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let target = match (p1, p2, p3) {
                (Some(t), Some(x), Some(y)) => Some((t, x, y)),
                (Some(x), Some(y), None) => Some((0, x, y)),
                _ => None,
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.is_near_open_box() {
                    role.open_box_at = None;
                    return "msg Hãy đến gặp Rương Chứa Đồ trong thành để lấy vật phẩm!\nfail need_npc\n".to_string();
                }
                match role.stats.take_from_store_box(uid, target) {
                    Ok((iname, other)) => {
                        let mut out = format!("msg Đã lấy [{iname}] về Hành trang.\n");
                        out.push_str(&role.stats.inv_lines());
                        out.push_str(&role.stats.stat_line(&world.player_tables));
                        emit_store_box_lines(role, &mut out);
                        out.push_str(&format!("ok box_take {uid}{}\n", exchanged(other)));
                        out
                    }
                    Err("bag_full") => return "msg Hành trang không đủ chỗ trống!\nfail bag_full\n".to_string(),
                    Err("bag_no_space") => return "msg Vị trí trong Hành trang đã bị chiếm hoặc không đủ ô!\nfail bag_no_space\n".to_string(),
                    Err(e) => return format!("fail {e}\n"),
                }
            };
            save_account_snapshot(world, &name);
            out
        }
        "box_move" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail box_move <uid> [tab] <gx> <gy>\n".to_string();
            };
            let p1 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let p2 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let p3 = parts.next().and_then(|v| v.parse::<u8>().ok());
            let (tab, gx, gy) = match (p1, p2, p3) {
                (Some(t), Some(x), Some(y)) => (t, x, y),
                (Some(x), Some(y), None) => (0, x, y),
                _ => return "fail box_move <uid> [tab] <gx> <gy>\n".to_string(),
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.is_near_open_box() {
                    role.open_box_at = None;
                    return "msg Hãy đến gặp Rương Chứa Đồ trong thành!\nfail need_npc\n".to_string();
                }
                match role.stats.move_in_store_box(uid, tab, gx, gy) {
                    Ok(other) => {
                        let mut out = String::new();
                        emit_store_box_lines(role, &mut out);
                        out.push_str(&format!("ok box_move {uid}{}\n", exchanged(other)));
                        out
                    }
                    Err("box_no_space") => return "msg Vị trí trong Rương đã bị chiếm hoặc không đủ ô!\nfail box_no_space\n".to_string(),
                    Err(e) => return format!("fail {e}\n"),
                }
            };
            save_account_snapshot(world, &name);
            out
        }
        "bag_split" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail bag_split <uid> <qty>\n".to_string();
            };
            let Some(qty) = parts.next().and_then(|v| v.parse::<u16>().ok()) else {
                return "fail bag_split <uid> <qty>\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                match role.stats.split_in_bag(uid, qty, &mut || world.next_uid.fetch_add(1, Ordering::Relaxed)) {
                    Ok(new_uid) => format!(
                        "{}{}ok bag_split {new_uid}\n",
                        role.stats.inv_lines(),
                        role.stats.stat_line(&world.player_tables)
                    ),
                    Err("bag_full") => return "msg Hành trang không đủ chỗ trống để tách vật phẩm!\nfail bag_full\n".to_string(),
                    Err("not_stackable") => return "msg Vật phẩm này không thể tách!\nfail not_stackable\n".to_string(),
                    Err("bad_qty") => return "msg Số lượng tách không hợp lệ!\nfail bad_qty\n".to_string(),
                    Err(e) => return format!("fail {e}\n"),
                }
            };
            save_account_snapshot(world, &name);
            out
        }
        "box_split" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail box_split <uid> <qty>\n".to_string();
            };
            let Some(qty) = parts.next().and_then(|v| v.parse::<u16>().ok()) else {
                return "fail box_split <uid> <qty>\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.is_near_open_box() {
                    role.open_box_at = None;
                    return "msg Hãy đến gặp Rương Chứa Đồ trong thành!\nfail need_npc\n".to_string();
                }
                match role.stats.split_in_store_box(uid, qty, &mut || world.next_uid.fetch_add(1, Ordering::Relaxed)) {
                    Ok(new_uid) => {
                        let mut out = String::new();
                        emit_store_box_lines(role, &mut out);
                        out.push_str(&format!("ok box_split {new_uid}\n"));
                        out
                    }
                    Err("box_full") => return "msg Rương chứa đồ không đủ chỗ trống để tách vật phẩm!\nfail box_full\n".to_string(),
                    Err("not_stackable") => return "msg Vật phẩm này không thể tách!\nfail not_stackable\n".to_string(),
                    Err("bad_qty") => return "msg Số lượng tách không hợp lệ!\nfail bad_qty\n".to_string(),
                    Err(e) => return format!("fail {e}\n"),
                }
            };
            save_account_snapshot(world, &name);
            out
        }
        "box_equip" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail box_equip <uid> [slot]\n".to_string();
            };
            let target_slot = parts.next().and_then(|v| v.parse::<usize>().ok());
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                if !role.is_near_open_box() {
                    role.open_box_at = None;
                    return "msg Hãy đến gặp Rương Chứa Đồ trong thành!\nfail need_npc\n".to_string();
                }
                match role.stats.equip_from_store_box(uid, target_slot, &world.player_tables) {
                    Ok(iname) => {
                        role.stat_dirty = false;
                        let mut out = format!("msg Đã trang bị [{iname}] từ Rương!\n");
                        out.push_str(&role.stats.stat_line(&world.player_tables));
                        out.push_str(&role.stats.inv_lines());
                        emit_store_box_lines(role, &mut out);
                        out.push_str(&format!("ok box_equip {uid}\n"));
                        out
                    }
                    Err("box_full") => return "msg Rương chứa đồ không đủ chỗ trống để đổi trang bị!\nfail box_full\n".to_string(),
                    Err(e) => return format!("fail {e}\n"),
                }
            };
            save_account_snapshot(world, &name);
            out
        }
        "box_deposit" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(req) = parts.next().and_then(|v| v.parse::<i32>().ok()) else {
                return "fail box_deposit <amount>\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.is_near_open_box() {
                    role.open_box_at = None;
                    return "msg Hãy đến gặp Rương Chứa Đồ trong thành!\nfail need_npc\n".to_string();
                }
                let amt = req.max(0).min(role.stats.cash);
                if amt <= 0 {
                    return "msg Không đủ ngân lượng để gửi vào Rương.\nfail no_cash\n".to_string();
                }
                role.stats.cash -= amt;
                role.stats.store_cash = role.stats.store_cash.saturating_add(amt);
                let mut out = format!("msg Đã gửi {amt} lượng vào Rương chứa đồ.\n");
                out.push_str(&role.stats.stat_line(&world.player_tables));
                emit_store_box_lines(role, &mut out);
                out.push_str(&format!("ok box_deposit {amt}\n"));
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        "box_withdraw" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(req) = parts.next().and_then(|v| v.parse::<i32>().ok()) else {
                return "fail box_withdraw <amount>\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.is_near_open_box() {
                    role.open_box_at = None;
                    return "msg Hãy đến gặp Rương Chứa Đồ trong thành!\nfail need_npc\n".to_string();
                }
                let amt = req.max(0).min(role.stats.store_cash);
                if amt <= 0 {
                    return "msg Không đủ ngân lượng trong Rương để rút.\nfail no_cash\n".to_string();
                }
                role.stats.store_cash -= amt;
                role.stats.cash = role.stats.cash.saturating_add(amt);
                let mut out = format!("msg Đã rút {amt} lượng từ Rương chứa đồ.\n");
                out.push_str(&role.stats.stat_line(&world.player_tables));
                emit_store_box_lines(role, &mut out);
                out.push_str(&format!("ok box_withdraw {amt}\n"));
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        // Thổ Địa Phù (TownPortal)
        "use_portal" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                if role.stats.portals <= 0 {
                    if role.stats.cash >= 500 {
                        role.stats.cash -= 500;
                    } else {
                        return "msg Hết Thổ Địa Phù! Cần 500 lượng hoặc mua thêm.\nfail no_portal\n".to_string();
                    }
                } else {
                    role.stats.portals -= 1;
                }
                let target_town = if world.revive_positions.contains_key(&role.stats.rev_pos)
                    || world.default_revive.contains_key(&role.stats.rev_pos.0)
                {
                    role.stats.rev_pos.0
                } else {
                    53
                };
                let (rw, rx, ry) = world.resolve_revive_pos(target_town, role.stats.rev_pos.1, 53);
                role.world = rw;
                role.x = rx;
                role.y = ry;
                role.stats.fight_state = 0;
                role.last_trap_id = 0;
                role.open_box_at = None;
                role.open_shop_at = None;
                role.open_shop_id = 0;
                role.open_ktc = false;
                role.dialog = None;
                role.stat_dirty = false;
                {
                    let mut npcs = world.npcs.lock().expect("npcs");
                    for npc in npcs.iter_mut() {
                        if npc.aggro.as_deref() == Some(name.as_str()) {
                            npc.aggro = None;
                        }
                    }
                }
                let mut out = format!(
                    "warp {rw} {rx} {ry}\nmsg Sử dụng Thổ Địa Phù hồi thành an toàn! (Còn {} lá)\n",
                    role.stats.portals
                );
                out.push_str(&role.stats.stat_line(&world.player_tables));
                out.push_str(&format!("ok use_portal {rw}\n"));
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        "buy_portal" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.cash < 2000 {
                    return "msg Cần 2.000 lượng để mua 5 lá Thổ Địa Phù!\nfail no_cash\n".to_string();
                }
                role.stats.cash -= 2000;
                role.stats.portals = (role.stats.portals + 5).min(99);
                format!(
                    "msg Đã mua 5 lá Thổ Địa Phù (-2.000 lượng, hiện có {} lá).\n{}ok buy_portal\n",
                    role.stats.portals,
                    role.stats.stat_line(&world.player_tables)
                )
            };
            save_account_snapshot(world, &name);
            out
        }
        // Hệ thống Dã Tẩu (Nhiệm vụ chuỗi + 5 phần thưởng chuẩn VLTK 1)
        "datau_open" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let accounts = world.accounts.lock().expect("accounts");
            let Some(role) = accounts.get(&name).and_then(|a| a.role.as_ref()) else {
                return "fail enter first\n".to_string();
            };
            let mut out = String::new();
            emit_datau_lines(role, true, &mut out);
            out.push_str("ok datau_open\n");
            out
        }
        "datau_accept" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let now = world.frames.load(Ordering::Relaxed);
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                let cur_kind = role.stats.tasks.get(&DATAU_TASK_KIND).copied().unwrap_or(0);
                let ready = role.stats.tasks.get(&DATAU_TASK_REWARD_READY).copied().unwrap_or(0);
                if cur_kind != 0 || ready != 0 {
                    let mut out = "msg Bạn đang có nhiệm vụ Dã Tẩu chưa hoàn tất hoặc chưa nhận thưởng!\n".to_string();
                    emit_datau_lines(role, false, &mut out);
                    out.push_str("ok datau_accept\n");
                    return out;
                }
                let streak = role.stats.tasks.get(&DATAU_TASK_STREAK).copied().unwrap_or(0);
                let roll = (streak as u64 + now) % 3;
                let (kind, target, need, desc) = match roll {
                    0 => {
                        let count = (8 + (streak % 5) * 3).min(25);
                        (1, role.stats.level.max(1), count, format!("Tiêu diệt {count} quái vật luyện công bất kỳ"))
                    }
                    1 => {
                        let explore_candidates = [2, 7, 70, 74, 90, 92, 131, 176];
                        let pick = explore_candidates
                            .iter()
                            .copied()
                            .filter(|&w| w != role.world && world.loaded_worlds.contains_key(&w))
                            .nth((streak as usize) % explore_candidates.len().max(1))
                            .unwrap_or(2);
                        (3, pick, 1, format!("Đi Xa Phu thăm dò bản đồ số {pick}"))
                    }
                    _ => {
                        let silver = 3000 + (streak.min(20)) * 500;
                        (2, silver, silver, format!("Đóng góp {silver} lượng ngân lượng cho Dã Tẩu"))
                    }
                };
                role.stats.tasks.insert(DATAU_TASK_KIND, kind);
                role.stats.tasks.insert(DATAU_TASK_TARGET, target);
                role.stats.tasks.insert(DATAU_TASK_NEED, need);
                role.stats.tasks.insert(DATAU_TASK_DONE, 0);
                role.stats.tasks.insert(DATAU_TASK_REWARD_READY, 0);
                let mut out = format!("msg Dã Tẩu giao nhiệm vụ #{}: {desc}!\n", streak + 1);
                emit_datau_lines(role, false, &mut out);
                out.push_str("ok datau_accept\n");
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        "datau_complete" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                let kind = role.stats.tasks.get(&DATAU_TASK_KIND).copied().unwrap_or(0);
                let need = role.stats.tasks.get(&DATAU_TASK_NEED).copied().unwrap_or(0);
                let done = role.stats.tasks.get(&DATAU_TASK_DONE).copied().unwrap_or(0);
                if kind == 0 {
                    return "msg Bạn chưa nhận nhiệm vụ Dã Tẩu nào.\nfail no_quest\n".to_string();
                }
                if kind == 2 {
                    if role.stats.cash < need {
                        return format!("msg Không đủ {need} lượng để hoàn thành nhiệm vụ Dã Tẩu!\nfail no_cash\n");
                    }
                    role.stats.cash -= need;
                    role.stats.tasks.insert(DATAU_TASK_DONE, need);
                } else if done < need {
                    return format!("msg Nhiệm vụ Dã Tẩu chưa xong ({done}/{need})!\nfail incomplete\n");
                }
                role.stats.tasks.insert(DATAU_TASK_REWARD_READY, 1);
                let mut out = "msg Tuyệt vời! Hãy chọn 1 trong 5 phần thưởng Dã Tẩu bên dưới!\n".to_string();
                out.push_str(&role.stats.stat_line(&world.player_tables));
                emit_datau_lines(role, false, &mut out);
                out.push_str("ok datau_complete\n");
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        "datau_reward" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(choice) = parts.next().and_then(|v| v.parse::<u8>().ok()) else {
                return "fail datau_reward <0..4>\n".to_string();
            };
            let now = world.frames.load(Ordering::Relaxed);
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                let ready = role.stats.tasks.get(&DATAU_TASK_REWARD_READY).copied().unwrap_or(0);
                if ready == 0 {
                    return "msg Chưa hoàn thành nhiệm vụ Dã Tẩu để nhận thưởng!\nfail not_ready\n".to_string();
                }
                let streak = role.stats.tasks.get(&DATAU_TASK_STREAK).copied().unwrap_or(0) + 1;
                role.stats.tasks.insert(DATAU_TASK_STREAK, streak);
                role.stats.tasks.insert(DATAU_TASK_KIND, 0);
                role.stats.tasks.insert(DATAU_TASK_TARGET, 0);
                role.stats.tasks.insert(DATAU_TASK_NEED, 0);
                role.stats.tasks.insert(DATAU_TASK_DONE, 0);
                role.stats.tasks.insert(DATAU_TASK_REWARD_READY, 0);

                let effective = if choice >= 4 { ((now + streak as u64) % 4) as u8 } else { choice };
                let mut out = String::new();
                match effective {
                    0 => {
                        let exp = (role.stats.level * 4000 + streak * 2500).max(5000);
                        let lv_up = role.stats.add_exp(exp, &world.player_tables);
                        out.push_str(&format!("msg [Dã Tẩu #{streak}] Nhận được +{exp} điểm Kinh nghiệm!\n"));
                        if lv_up > 0 {
                            out.push_str(&format!("msg Chúc mừng bạn đã lên cấp {}!\n", role.stats.level));
                        }
                    }
                    1 => {
                        let silver = 15_000 + streak * 5_000;
                        role.stats.cash = role.stats.cash.saturating_add(silver);
                        out.push_str(&format!("msg [Dã Tẩu #{streak}] Nhận được +{silver} lượng bạc!\n"));
                    }
                    2 => {
                        let uid = world.next_uid.fetch_add(1, Ordering::Relaxed);
                        let seed = now ^ (streak as u64 * 0x9E37);
                        let item = world
                            .item_catalog
                            .roll_equip_drop(role.stats.level as i16, uid, seed)
                            .unwrap_or_else(|| {
                                world
                                    .item_catalog
                                    .make_lua_item(
                                        0,
                                        0,
                                        0,
                                        (role.stats.level as i32).clamp(1, 10),
                                        (uid % 5) as u8,
                                        uid,
                                    )
                                    .or_else(|| world.item_catalog.make_potion(uid, 0, 1, 1))
                                    .unwrap_or_else(|| {
                                        world.item_catalog.make_lua_item(0, 0, 0, 1, 0, uid).expect("fallback item")
                                    })
                            });
                        let iname = item.name.clone();
                        if role.stats.add_to_bag(item).is_ok() {
                            out.push_str(&format!("msg [Dã Tẩu #{streak}] Nhận được trang bị [{iname}]!\n"));
                            out.push_str(&role.stats.inv_lines());
                        } else {
                            role.stats.cash = role.stats.cash.saturating_add(25_000);
                            out.push_str("msg Hành trang đầy — Dã Tẩu đổi thưởng thành +25.000 lượng!\n");
                        }
                    }
                    _ => {
                        role.stats.attr_points = role.stats.attr_points.saturating_add(2);
                        role.stats.portals = (role.stats.portals + 3).min(99);
                        out.push_str(&format!("msg [Dã Tẩu #{streak}] Nhận được +2 điểm Tiềm năng và +3 lá Thổ Địa Phù!\n"));
                    }
                }
                out.push_str(&role.stats.stat_line(&world.player_tables));
                emit_datau_lines(role, false, &mut out);
                out.push_str(&format!("ok datau_reward {choice}\n"));
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        "datau_cancel" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let out = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                role.stats.tasks.insert(DATAU_TASK_KIND, 0);
                role.stats.tasks.insert(DATAU_TASK_TARGET, 0);
                role.stats.tasks.insert(DATAU_TASK_NEED, 0);
                role.stats.tasks.insert(DATAU_TASK_DONE, 0);
                role.stats.tasks.insert(DATAU_TASK_REWARD_READY, 0);
                let mut out = "msg Đã hủy nhiệm vụ Dã Tẩu hiện tại.\n".to_string();
                emit_datau_lines(role, false, &mut out);
                out.push_str("ok datau_cancel\n");
                out
            };
            save_account_snapshot(world, &name);
            out
        }
        "say" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let channel = match parts.next().unwrap_or("all") {
                c @ ("whisper" | "team" | "tong" | "faction") => c,
                _ => "all",
            };
            let text: String = parts.collect::<Vec<_>>().join(" ");
            if text.trim().is_empty() {
                return "ok say\n".to_string();
            }
            let clean = clean_line(&text);
            let mut accounts = world.accounts.lock().expect("accounts");
            let (role_name, faction) = accounts
                .get(&name)
                .and_then(|a| a.role.as_ref())
                .map(|r| (r.name.clone(), r.stats.faction.clone()))
                .unwrap_or_else(|| (name.clone(), String::new()));
            // Only the people of a channel may read it.
            let team = match channel {
                "team" => {
                    let teams = world.teams.lock().expect("teams");
                    let Some(team) = teams.team_of(&name) else {
                        return "msg Bạn chưa vào tổ đội!\nfail no_team\n".to_string();
                    };
                    team.people()
                }
                "faction" if faction.is_empty() => {
                    return "msg Bạn chưa gia nhập môn phái!\nfail no_faction\n".to_string();
                }
                "whisper" | "tong" => {
                    return "msg Kênh trò chuyện này chưa mở!\nfail channel_closed\n".to_string();
                }
                _ => Vec::new(),
            };
            let line = format!("chat {channel} {role_name} {clean}");
            for (acct_name, acct) in accounts.iter_mut() {
                let Some(other) = acct.role.as_mut().filter(|_| acct_name != &name) else { continue };
                let reads = match channel {
                    "team" => team.contains(acct_name),
                    "faction" => other.stats.faction == faction,
                    _ => true,
                };
                if reads {
                    other.pending_events.push(line.clone());
                }
            }
            format!("{line}\nok say\n")
        }
        "usepotion" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(slot) = parts.next().and_then(parse_quick_slot) else {
                return "fail usepotion <1-9>\n".to_string();
            };
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                let Some(q) = role.stats.quick_potions[slot - 1] else {
                    return format!(
                        "msg Ô phím tắt [{slot}] chưa gắn vật phẩm tiêu hao!\nok usepotion 0\n"
                    );
                };
                if q.genre == ITEM_GENRE_TOWNPORTAL {
                    if !role.stats.consume_bag_genre(ITEM_GENRE_TOWNPORTAL) {
                        return format!(
                            "msg Đã hết Thổ Địa Phù ở phím tắt [{slot}]! Hãy mua thêm ở Tiệm Tạp Hóa.\nok usepotion 0\n"
                        );
                    }
                    let target_town = if world.revive_positions.contains_key(&role.stats.rev_pos)
                        || world.default_revive.contains_key(&role.stats.rev_pos.0)
                    {
                        role.stats.rev_pos.0
                    } else {
                        53
                    };
                    let (rw, rx, ry) = world.resolve_revive_pos(target_town, role.stats.rev_pos.1, 53);
                    role.world = rw;
                    role.x = rx;
                    role.y = ry;
                    role.stats.fight_state = 0;
                    role.last_trap_id = 0;
                    role.open_box_at = None;
                    role.open_shop_at = None;
                    role.open_shop_id = 0;
                    role.open_ktc = false;
                    role.dialog = None;
                    role.stat_dirty = false;
                    {
                        let mut npcs = world.npcs.lock().expect("npcs");
                        for npc in npcs.iter_mut() {
                            if npc.aggro.as_deref() == Some(name.as_str()) {
                                npc.aggro = None;
                            }
                        }
                    }
                    let rem = role.stats.bag_genre_count(ITEM_GENRE_TOWNPORTAL);
                    format!(
                        "warp {rw} {rx} {ry}\nmsg Sử dụng Thổ Địa Phù hồi thành an toàn! (Còn {rem} lá)\n{}{}ok usepotion {slot}\n",
                        role.stats.stat_line(&world.player_tables),
                        role.stats.inv_lines()
                    )
                } else {
                    if role.stats.potion_count(q.detail, q.level) <= 0 {
                        return format!(
                            "msg Đã hết thuốc ở phím tắt [{slot}]! Hãy gặp Chủ Tiệm Thuốc trong thành hoặc mở Kỳ Trân Các ở khu phi chiến đấu.\nok usepotion 0\n"
                        );
                    }
                    let Some(tpl) = world.item_catalog.potion(q.detail, q.level) else {
                        return "fail no_potion\n".to_string();
                    };
                    if !role.stats.consume_potion(q.detail, q.level) {
                        return "ok usepotion 0\n".to_string();
                    }
                    if let Err(reason) = role.stats.apply_potion_template(tpl) {
                        return format!("fail {reason}\n");
                    }
                    role.stat_dirty = false;
                    let msg = format_potion_use_msg(tpl);
                    format!(
                        "msg {msg}\n{}{}ok usepotion {slot}\n",
                        role.stats.stat_line(&world.player_tables),
                        role.stats.inv_lines()
                    )
                }
            };
            save_account_snapshot(world, &name);
            reply
        }
        "useitem" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail useitem <uid>\n".to_string();
            };
            enum UseItemAction {
                Reply(String),
                MagicScript(String),
            }
            let action = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if role.stats.is_dead() {
                    return "fail player_dead\n".to_string();
                }
                let Some(idx) = role.stats.bag.iter().position(|i| i.uid == uid) else {
                    return "fail no_item\n".to_string();
                };
                let item_genre = role.stats.bag[idx].genre;
                if item_genre == ITEM_GENRE_TOWNPORTAL {
                    if role.stats.bag[idx].count <= 1 {
                        role.stats.bag.remove(idx);
                    } else {
                        role.stats.bag[idx].count -= 1;
                    }
                    let target_town = if world.revive_positions.contains_key(&role.stats.rev_pos)
                        || world.default_revive.contains_key(&role.stats.rev_pos.0)
                    {
                        role.stats.rev_pos.0
                    } else {
                        53
                    };
                    let (rw, rx, ry) = world.resolve_revive_pos(target_town, role.stats.rev_pos.1, 53);
                    role.world = rw;
                    role.x = rx;
                    role.y = ry;
                    role.stats.fight_state = 0;
                    role.last_trap_id = 0;
                    role.open_box_at = None;
                    role.open_shop_at = None;
                    role.open_shop_id = 0;
                    role.open_ktc = false;
                    role.dialog = None;
                    role.stat_dirty = false;
                    {
                        let mut npcs = world.npcs.lock().expect("npcs");
                        for npc in npcs.iter_mut() {
                            if npc.aggro.as_deref() == Some(name.as_str()) {
                                npc.aggro = None;
                            }
                        }
                    }
                    let rem = role.stats.bag_genre_count(ITEM_GENRE_TOWNPORTAL);
                    UseItemAction::Reply(format!(
                        "warp {rw} {rx} {ry}\nmsg Sử dụng Thổ Địa Phù hồi thành an toàn! (Còn {rem} lá)\n{}{}ok useitem {uid}\n",
                        role.stats.stat_line(&world.player_tables),
                        role.stats.inv_lines()
                    ))
                } else if item_genre == ITEM_GENRE_MEDICINE {
                    let detail = role.stats.bag[idx].detail as u8;
                    let level = role.stats.bag[idx].level;
                    let Some(tpl) = world.item_catalog.potion(detail, level) else {
                        return "fail no_potion\n".to_string();
                    };
                    if let Err(reason) = role.stats.apply_potion_template(tpl) {
                        return format!("fail {reason}\n");
                    }
                    if role.stats.bag[idx].count <= 1 {
                        role.stats.bag.remove(idx);
                    } else {
                        role.stats.bag[idx].count -= 1;
                    }
                    role.stat_dirty = false;
                    let msg = format_potion_use_msg(tpl);
                    UseItemAction::Reply(format!(
                        "msg {msg}\n{}{}ok useitem {uid}\n",
                        role.stats.stat_line(&world.player_tables),
                        role.stats.inv_lines()
                    ))
                } else if item_genre == ITEM_GENRE_MAGIC {
                    let detail = role.stats.bag[idx].detail;
                    let particular = role.stats.bag[idx].particular;
                    let Some(script) = world
                        .item_catalog
                        .item_script(item_genre, detail, particular)
                        .map(|s| s.to_string())
                    else {
                        return "fail not_consumable\n".to_string();
                    };
                    UseItemAction::MagicScript(script)
                } else {
                    return "fail not_consumable\n".to_string();
                }
            };
            let reply = match action {
                UseItemAction::Reply(r) => r,
                UseItemAction::MagicScript(script) => {
                    let (outcome, snap) = match run_role_script(world, &name, &script, "main") {
                        Ok(r) => r,
                        Err(e) => return format!("fail lua {}\n", clean_line(&e)),
                    };
                    let mut accounts = world.accounts.lock().expect("accounts");
                    let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                        return "fail enter first\n".to_string();
                    };
                    let prev_world = role.world;
                    let prev_fight = role.stats.fight_state;
                    role.world = snap.world;
                    role.x = snap.x;
                    role.y = snap.y;
                    role.stats = snap.stats;
                    let _ = sync_world_transition_fight_state(&world.safe_zones, prev_world, prev_fight, role);
                    // JX convention: item script returning `1` keeps the item; `0` or nil consumes 1 unit.
                    let mut consumed = false;
                    if outcome.return_int != Some(1) {
                        if let Some(pos) = role.stats.bag.iter().position(|i| i.uid == uid) {
                            if role.stats.bag[pos].count <= 1 {
                                role.stats.bag.remove(pos);
                            } else {
                                role.stats.bag[pos].count -= 1;
                            }
                            consumed = true;
                        }
                    }
                    let mut out = String::new();
                    emit_script_outcome(
                        script,
                        outcome,
                        role,
                        &world.player_tables,
                        &world.quest_guide,
                        &world.item_catalog,
                        &world.next_uid,
                        &mut out,
                    );
                    if consumed && !out.contains("inv_end\n") {
                        out.push_str(&role.stats.inv_lines());
                    }
                    out.push_str(&format!("ok useitem {uid}\n"));
                    out
                }
            };
            save_account_snapshot(world, &name);
            reply
        }
        "bindpotion" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(slot) = parts.next().and_then(parse_quick_slot) else {
                return "fail bindpotion <1-9> <detail> <level> [genre]\n".to_string();
            };
            let Some(detail) = parts.next().and_then(|v| v.parse::<u8>().ok()) else {
                return "fail bindpotion <1-9> <detail> <level> [genre]\n".to_string();
            };
            let Some(level) = parts.next().and_then(|v| v.parse::<i32>().ok()) else {
                return "fail bindpotion <1-9> <detail> <level> [genre]\n".to_string();
            };
            let genre = parts
                .next()
                .and_then(|v| v.parse::<u8>().ok())
                .unwrap_or(ITEM_GENRE_MEDICINE);
            let bind_name = if genre == ITEM_GENRE_TOWNPORTAL {
                world
                    .item_catalog
                    .find_simple_item(ITEM_GENRE_TOWNPORTAL, detail as u16, 0)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| "Thổ Địa Phù".to_string())
            } else if genre == ITEM_GENRE_MEDICINE {
                let Some(tpl) = world.item_catalog.potion(detail, level) else {
                    return "fail no_potion\n".to_string();
                };
                tpl.name.clone()
            } else {
                return "fail not_consumable\n".to_string();
            };
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                role.stats.quick_potions[slot - 1] = Some(QuickPotionRef {
                    genre,
                    detail,
                    level,
                });
                role.stat_dirty = false;
                format!(
                    "msg Đã gắn [{bind_name}] vào phím tắt [{slot}].\n{}ok bindpotion {slot}\n",
                    role.stats.stat_line(&world.player_tables)
                )
            };
            save_account_snapshot(world, &name);
            reply
        }
        "sell" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(uid) = parts.next().and_then(|v| v.parse::<u32>().ok()) else {
                return "fail sell <uid>\n".to_string();
            };
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.can_buy_shop() {
                    role.open_shop_at = None;
                    role.open_shop_id = 0;
                    if role.stats.fight_state != 0 {
                        role.open_ktc = false;
                    }
                    return "msg Hãy mở cửa hàng NPC trong thành để bán vật phẩm!\nfail need_npc\n".to_string();
                }
                let Some(idx) = role.stats.bag.iter().position(|i| i.uid == uid) else {
                    return "msg Vật phẩm không còn trong hành trang.\nok sell fail\n".to_string();
                };
                if !role.stats.bag[idx].is_sellable() {
                    return "msg Vật phẩm nhiệm vụ không thể bán!\nok sell fail\n".to_string();
                }
                let item = role.stats.bag.remove(idx);
                let gain = item.sell_price();
                let cnt = item.count;
                let iname = item.name;
                role.stats.cash = role.stats.cash.saturating_add(gain);
                role.stat_dirty = false;
                if cnt > 1 {
                    format!(
                        "msg Đã bán x{cnt} [{iname}] (+{gain} lượng).\n{}{}ok sell {uid}\n",
                        role.stats.stat_line(&world.player_tables),
                        role.stats.inv_lines()
                    )
                } else {
                    format!(
                        "msg Đã bán [{iname}] (+{gain} lượng).\n{}{}ok sell {uid}\n",
                        role.stats.stat_line(&world.player_tables),
                        role.stats.inv_lines()
                    )
                }
            };
            save_account_snapshot(world, &name);
            reply
        }
        "sell_white" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.can_buy_shop() {
                    role.open_shop_at = None;
                    role.open_shop_id = 0;
                    if role.stats.fight_state != 0 {
                        role.open_ktc = false;
                    }
                    return "msg Hãy mở cửa hàng NPC trong thành để bán vật phẩm!\nfail need_npc\n".to_string();
                }
                let mut sold_count = 0usize;
                let mut total_gain = 0i32;
                role.stats.bag.retain(|it| {
                    if it.genre == crate::item::ITEM_GENRE_EQUIP && it.quality == 0 && it.is_sellable() {
                        sold_count += 1;
                        total_gain = total_gain.saturating_add(it.sell_price());
                        false
                    } else {
                        true
                    }
                });
                if sold_count == 0 {
                    return "msg Không có trang bị trắng nào trong hành trang để bán.\nok sell_white 0\n".to_string();
                }
                role.stats.cash = role.stats.cash.saturating_add(total_gain);
                role.stat_dirty = false;
                format!(
                    "msg Đã bán {sold_count} trang bị trắng (+{total_gain} lượng).\n{}{}ok sell_white {sold_count}\n",
                    role.stats.stat_line(&world.player_tables),
                    role.stats.inv_lines()
                )
            };
            save_account_snapshot(world, &name);
            reply
        }
                "buy" => {
            let Some(name) = account.clone() else {
                return "fail login first\n".to_string();
            };
            let Some(item_key) = parts.next() else {
                return "fail buy <item>\n".to_string();
            };
            let req_qty = parts
                .next()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(1)
                .clamp(1, 20);
            let pot_spec: Option<(u8, i32, u16)> = match item_key {
                "hp_pot" => Some((0, 1, 5)),
                "mp_pot" => Some((1, 1, 5)),
                "full_pot" => Some((2, 1, 3)),
                _ => item_key.strip_prefix("pot_").and_then(|rest| {
                    let (d, l) = rest.split_once('_')?;
                    Some((d.parse::<u8>().ok()?, l.parse::<i32>().ok()?, req_qty))
                }),
            };
            let reply = {
                let mut accounts = world.accounts.lock().expect("accounts");
                let Some(role) = accounts.get_mut(&name).and_then(|a| a.role.as_mut()) else {
                    return "fail enter first\n".to_string();
                };
                if !role.can_buy_shop() {
                    role.open_shop_at = None;
                role.open_shop_id = 0;
                    if role.stats.fight_state != 0 {
                        role.open_ktc = false;
                    }
                    return "msg Hãy đến gặp NPC Tạp Hóa / Tiệm Thuốc / Thợ Rèn hoặc mở Kỳ Trân Các trong khu phi chiến đấu để mua hàng!\nfail need_npc\n".to_string();
                }
                if let Some(goods_id) = item_key.strip_prefix("good_").and_then(|s| s.parse::<usize>().ok()) {
                    let active_shop_id = if role.open_ktc && role.stats.fight_state == 0 {
                        0
                    } else if role.is_near_open_shop() {
                        role.open_shop_id
                    } else {
                        -1
                    };
                    if active_shop_id < 0 || !world.item_catalog.shop_contains(active_shop_id, goods_id) {
                        return "msg Cửa hàng này không bán vật phẩm này!
ok buy fail
".to_string();
                    }
                    let Some(spec) = world.item_catalog.good_spec(goods_id).copied() else {
                        return "msg Mặt hàng không tồn tại.
ok buy fail
".to_string();
                    };
                    if spec.genre == ITEM_GENRE_MEDICINE {
                        let Some(tpl) = world.item_catalog.potion(spec.detail as u8, spec.level) else {
                            return "msg Mặt hàng không tồn tại.
ok buy fail
".to_string();
                        };
                        let total_cost = tpl.price.saturating_mul(req_qty as i32);
                        if role.stats.cash < total_cost {
                            return format!(
                                "msg Không đủ {total_cost} lượng bạc để mua x{req_qty} [{}]!
ok buy fail
",
                                tpl.name
                            );
                        }
                        match role.stats.add_potion(
                            &world.item_catalog,
                            spec.detail as u8,
                            spec.level,
                            req_qty,
                            &mut || world.next_uid.fetch_add(1, Ordering::Relaxed),
                        ) {
                            Ok(t) => {
                                role.stats.cash -= total_cost;
                                role.stat_dirty = false;
                                format!(
                                    "msg Đã mua x{req_qty} [{}] (-{total_cost} lượng).
{}{}ok buy {item_key}
",
                                    t.name,
                                    role.stats.stat_line(&world.player_tables),
                                    role.stats.inv_lines()
                                )
                            }
                            Err("bag_full") => {
                                return "msg Hành trang đã đầy! Hãy dùng hoặc vứt bớt đồ trước khi mua.
ok buy fail
".to_string();
                            }
                            Err(_) => {
                                return "msg Mặt hàng không tồn tại.
ok buy fail
".to_string();
                            }
                        }
                    } else {
                        let buy_count: u16 = if spec.genre == crate::item::ITEM_GENRE_EQUIP {
                            1
                        } else {
                            req_qty
                        };
                        let probe_uid = world.next_uid.fetch_add(1, Ordering::Relaxed);
                        let Some((first_item, unit_price)) = world.item_catalog.make_good_instance(goods_id, probe_uid) else {
                            return "msg Mặt hàng không tồn tại.
ok buy fail
".to_string();
                        };
                        let iname = first_item.name.clone();
                        let total_cost = unit_price.saturating_mul(buy_count as i32);
                        if role.stats.cash < total_cost {
                            return format!(
                                "msg Không đủ {total_cost} lượng bạc để mua x{buy_count} [{iname}]!
ok buy fail
"
                            );
                        }
                        if role.stats.add_to_bag(first_item).is_err() {
                            return "msg Hành trang không đủ chỗ trống!
fail bag_full
".to_string();
                        }
                        let mut bought: u16 = 1;
                        while bought < buy_count {
                            let uid = world.next_uid.fetch_add(1, Ordering::Relaxed);
                            let Some((next_item, _)) = world.item_catalog.make_good_instance(goods_id, uid) else {
                                break;
                            };
                            if role.stats.add_to_bag(next_item).is_err() {
                                break;
                            }
                            bought += 1;
                        }
                        let spent = unit_price.saturating_mul(bought as i32);
                        role.stats.cash -= spent;
                        role.stat_dirty = false;
                        if bought > 1 {
                            format!(
                                "msg Đã mua x{bought} [{iname}] (-{spent} lượng).
{}{}ok buy {item_key}
",
                                role.stats.stat_line(&world.player_tables),
                                role.stats.inv_lines()
                            )
                        } else {
                            format!(
                                "msg Đã mua [{iname}] (-{spent} lượng).
{}{}ok buy {item_key}
",
                                role.stats.stat_line(&world.player_tables),
                                role.stats.inv_lines()
                            )
                        }
                    }
                } else if let Some((detail, level, pot_qty)) = pot_spec {
                    let Some(tpl) = world.item_catalog.potion(detail, level) else {
                        return "msg Mặt hàng không tồn tại.\nok buy fail\n".to_string();
                    };
                    let total_cost = tpl.price.saturating_mul(pot_qty as i32);
                    if role.stats.cash < total_cost {
                        return format!(
                            "msg Không đủ {total_cost} lượng bạc để mua x{pot_qty} [{}]!\nok buy fail\n",
                            tpl.name
                        );
                    }
                    let add_res = role.stats.add_potion(
                        &world.item_catalog,
                        detail,
                        level,
                        pot_qty,
                        &mut || world.next_uid.fetch_add(1, Ordering::Relaxed),
                    );
                    match add_res {
                        Ok(t) => {
                            role.stats.cash -= total_cost;
                            role.stat_dirty = false;
                            format!(
                                "msg Đã mua x{pot_qty} [{}] (-{total_cost} lượng).\n{}{}ok buy {item_key}\n",
                                t.name,
                                role.stats.stat_line(&world.player_tables),
                                role.stats.inv_lines()
                            )
                        }
                        Err("bag_full") => {
                            return "msg Hành trang đã đầy! Hãy dùng hoặc vứt bớt đồ trước khi mua.\nok buy fail\n".to_string();
                        }
                        Err(_) => {
                            return "msg Mặt hàng không tồn tại.\nok buy fail\n".to_string();
                        }
                    }
                } else {
                    match item_key {
                        "horse" => {
                            if role.stats.cash < 500 {
                                return "msg Không đủ 500 lượng bạc để mua Chiến Mã!\nok buy fail\n".to_string();
                            }
                            let uid = world.next_uid.fetch_add(1, Ordering::Relaxed);
                            let horse_item = crate::item::ItemCatalog::make_horse(
                                uid,
                                "赤兔",
                                60,
                                r"\spr\item\equip\horse\horse009.spr",
                            );
                            if role.stats.add_to_bag(horse_item).is_err() {
                                return "msg Hành trang không đủ chỗ trống (Chiến Mã cần 2×3 ô)!\nfail bag_full\n".to_string();
                            }
                            role.stats.cash -= 500;
                            role.stat_dirty = false;
                            format!(
                                "msg Đã mua [赤兔] (-500 lượng)! Mở Hành trang [F4] để trang bị.\n{}{}ok buy horse\n",
                                role.stats.stat_line(&world.player_tables),
                                role.stats.inv_lines()
                            )
                        }
                        "gold_set" => {
                            if role.stats.cash < 10_000 {
                                return "msg Không đủ 10.000 lượng bạc để mua Rương Hoàng Kim!\nok buy fail\n".to_string();
                            }
                            return "msg Tính năng Rương Hoàng Kim đã ngừng hỗ trợ.\nok buy fail\n".to_string();
                            }
                        "weapon" | "armor" | "boot" | "belt" | "ring" => {
                            let (cost, want_detail) = match item_key {
                                "weapon" => (100, 0u8),
                                "armor" => (120, 2u8),
                                "boot" => (80, 5u8),
                                "belt" => (80, 6u8),
                                _ => (150, 3u8),
                            };
                            if role.stats.cash < cost {
                                return format!("msg Không đủ {cost} lượng bạc!\nok buy fail\n");
                            }
                            let seed = world.frames.load(Ordering::Relaxed).wrapping_add(role.stats.cash as u64);
                            let mut rolled = None;
                            for attempt in 0..48u64 {
                                let uid = world.next_uid.fetch_add(1, Ordering::Relaxed);
                                if let Some(it) = world.item_catalog.roll_equip_drop(
                                    role.stats.level.max(1) as i16,
                                    uid,
                                    seed.wrapping_add(attempt * 97),
                                ) {
                                    if it.detail == want_detail as u16 || attempt == 47 {
                                        rolled = Some(it);
                                        break;
                                    }
                                }
                            }
                            let Some(it) = rolled else {
                                return "msg Cửa hàng tạm hết món này.\nok buy fail\n".to_string();
                            };
                            let iname = it.name.clone();
                            if role.stats.add_to_bag(it).is_err() {
                                return "msg Hành trang không đủ chỗ trống!\nfail bag_full\n".to_string();
                            }
                            role.stats.cash -= cost;
                            role.stat_dirty = false;
                            format!(
                                "msg Đã mua [{iname}] (-{cost} lượng)!\n{}{}ok buy {item_key}\n",
                                role.stats.stat_line(&world.player_tables),
                                role.stats.inv_lines()
                            )
                        }
                        _ => return "msg Mặt hàng không tồn tại.\nok buy fail\n".to_string(),
                    }
                }
            };
            save_account_snapshot(world, &name);
            reply
        }
        "quit" => "bye\n".to_string(),
        _ => "fail unknown\n".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn baling_safe_zone_is_watertight_at_all_gates() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let slots = crate::world::load_worlds(&root);
        let Some(slot) = slots.iter().find(|s| s.id == 53) else { return };
        let Some(map) = crate::region::load_map(&root, slot) else { return };
        let (reg, cell) = jx_data::locate(52100, 97700);
        assert_eq!(reg, (101, 95));
        let g = map.obstacles.get(&reg).expect("region (101, 95) obstacles");
        assert!(!jx_data::is_blocked(g, cell), "(52100, 97700) must be walkable");

        let scripts = index_trap_scripts(&root);
        let (safe_zones, _) = build_safe_zones(&root, &[map], &scripts);
        let safe = safe_zones.get(&53).expect("world 53 safe zone");

        // Spawn + Tangmen guard + all 4 gate IN points are inside safe zone
        assert!(safe.contains(&(50432 / 32, 100864 / 32)));
        assert!(safe.contains(&(51623 / 32, 101582 / 32)));
        for pt in [(1652, 3237), (1542, 3116), (1564, 3251), (1628, 3100)] {
            assert!(safe.contains(&pt), "missing gate IN {pt:?}");
        }

        // Half-diagonal obstacle cells along walkable street edges in Ba Lăng Huyện (197, 196)
        // must be included in safe_zones so brushing walls doesn't flip fight_state.
        for pt in [
            (1582, 3138), // LT1
            (1581, 3139), // LT1
            (1580, 3140), // LT1
            (1578, 3144), // LT1
            (1583, 3148), // RB1
            (1583, 3151), // RT1
        ] {
            assert!(safe.contains(&pt), "missing half-diagonal walkway cell {pt:?}");
        }

        // Gate OUT points + East Gate edge gap + wild deer + north wilds (521, 977) are outside safe zone
        for pt in [
            (1654, 3242),
            (1539, 3112),
            (1562, 3256),
            (1631, 3096),
            (1657, 3236),
            (54000 / 32, 100651 / 32),
            (48414 / 32, 99947 / 32),
            (52100 / 32, 97700 / 32),
        ] {
            assert!(!safe.contains(&pt), "leak at {pt:?}");
        }
    }

    #[test]
    fn half_diagonal_wall_keeps_safe_zone_watertight() {
        // Build a synthetic single-region map with a diagonal wall of LT cells
        // separating bottom-right (safe interior) from top-left (outside).
        // Wall cells: (x, y) where x + y == 6 for x in 0..=6, plus full walls
        // sealing the rest of the 16x32 region border.
        let mut grid = Box::new([0u8; 16 * 32]);
        let full = (jx_data::OBSTACLE_TYPE_FULL << 4) | jx_data::OBSTACLE_NORMAL;
        let lt = (jx_data::OBSTACLE_TYPE_LT << 4) | jx_data::OBSTACLE_NORMAL;
        for x in 0..16 {
            for y in 0..32 {
                if x == 0 || x == 15 || y == 0 || y == 31 {
                    grid[x * 32 + y] = full;
                }
            }
        }
        // Diagonal LT barrier from (1, 5) to (5, 1): open on (+x, +y), blocked on (-x, -y)
        for i in 1..=5 {
            grid[i * 32 + (6 - i)] = lt;
        }
        // Place a dummy toggle gate trap far inside the interior border so BFS runs
        let mut traps = HashMap::new();
        traps.insert((14, 30), 999_999u32);
        let mut trap_scripts = HashMap::new();
        // Use a real toggle-gate script from data/server if available; otherwise skip
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let real_scripts = index_trap_scripts(&root);
        let Some((_, toggle_vpath)) = real_scripts.iter().find(|(_, vp)| {
            root.read_text(vp).is_ok_and(|t| {
                let c: String = t.chars().filter(|ch| !ch.is_whitespace()).collect();
                c.contains("SetFightState(0)") && c.contains("SetFightState(1)")
            })
        }) else {
            return;
        };
        trap_scripts.insert(999_999u32, toggle_vpath.clone());

        let mut obstacles = HashMap::new();
        obstacles.insert((0, 0), grid);
        let map = crate::region::LoadedMap {
            id: 9999,
            folder: "diag_test".into(),
            indoor: false,
            cells: 512,
            spawn_x: 8 * 32 + 16,
            spawn_y: 8 * 32 + 16,
            obstacles,
            real_regions: [(0, 0)].into_iter().collect(),
            traps,
            npcs: Vec::new(),
            objs: Vec::new(),
        };
        let (safe_zones, _) = build_safe_zones(&root, &[map], &trap_scripts);
        let safe = safe_zones.get(&9999).expect("synthetic safe zone");

        // Interior and the open-facing LT diagonal wall cells must be safe
        assert!(safe.contains(&(8, 8)));
        for i in 1..=5 {
            assert!(safe.contains(&(i as i32, (6 - i) as i32)), "missing LT cell ({i}, {})", 6 - i);
        }
        // Top-left side behind the LT diagonal wall must NOT leak into safe_zones
        assert!(!safe.contains(&(1, 1)), "BFS leaked across LT diagonal wall to (1, 1)");
        assert!(!safe.contains(&(2, 2)), "BFS leaked across LT diagonal wall to (2, 2)");
        assert!(!safe.contains(&(2, 3)), "BFS leaked across LT diagonal wall to (2, 3)");
    }

    #[test]
    fn server_jump_raycast_leaps_jumpfly_and_stops_at_normal_wall() {
        let mut obs = HashMap::new();
        let mut g = Box::new([0u8; 16 * 32]);
        // Place low fence (OBSTACLE_JUMP_FLY) at gx=5, and solid wall (OBSTACLE_NORMAL) at gx=9 along gy=5
        g[5 * 32 + 5] = jx_data::OBSTACLE_JUMP_FLY;
        g[9 * 32 + 5] = jx_data::OBSTACLE_NORMAL;
        obs.insert((53, 0, 0), g);
        let traps = HashMap::new();
        let toggle = HashSet::new();

        // Jump east across gx=5 from gx=3 -> lands past gx=5 at gx=7..8, stopped before wall gx=9
        let land = compute_jump_pos(&obs, &traps, &toggle, 53, 3 * 32 + 16, 5 * 32 + 16, 12 * 32, 5 * 32 + 16)
            .expect("should jump across OBSTACLE_JUMP_FLY fence");
        let lx_cell = land.0.div_euclid(32);
        assert!(lx_cell > 5 && lx_cell < 9, "landed at cell {lx_cell}, pos {land:?}");

        // Right next to solid wall at gx=8 aiming into gx=9 -> rejected
        let blocked = compute_jump_pos(&obs, &traps, &toggle, 53, 8 * 32 + 24, 5 * 32 + 16, 10 * 32, 5 * 32 + 16);
        assert!(blocked.is_none(), "expected blocked against normal wall, got {blocked:?}");
    }

    #[test]
    fn role_data_roundtrip_preserves_buffed_max_without_double_count() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let tables = PlayerTables::load(&root);
        let catalog = ItemCatalog::load(&root);

        let mut role = Role {
            name: "Huy".into(),
            world: 53,
            x: 50432,
            y: 100864,
            stats: CharacterStats::new_wood(&tables),
            stat_dirty: false,
            inv_dirty: false,
            last_combat_tick: 0,
            last_trap_id: 0,
            dialog: None,
            pending_events: Vec::new(),
            pending_msgs: Vec::new(),
            pending_warp: None,
            open_box_at: None,
            open_shop_at: None,
            open_shop_id: 0,
            open_ktc: false,
            active_aura: None,
            last_move_at: None,
            last_attack_at: None,
            team_id: 0,
        };
        let base_hp = role.stats.life_max;
        role.stats.add_to_bag(ItemInstance {
            uid: 10,
            name: "测试衣".into(),
            genre: crate::item::ITEM_GENRE_EQUIP,
            count: 1,
            detail: 2,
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
            obj_idx: 22,
            min_dmg: 0,
            max_dmg: 0,
            defense: 30,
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
            magic: vec![MagicLine { attr_id: 85, val: 25, param3: 0 }],
            magic_times: Vec::new(),
        }).unwrap();
        role.stats.equip_from_bag(10, &tables).unwrap();
        assert_eq!(role.stats.life_max, base_hp + 25);
        role.stats.life = role.stats.life_max;

        let mut obs = HashMap::new();
        obs.insert((53, 50432 / 512, 100864 / 1024), Box::new([0u8; 16 * 32]));

        let data = role.to_role_data("huy");
        assert_eq!(data.life_max, base_hp);
        let restored = Role::from_role_data(&data, &tables, &catalog, &obs, (53, 50432, 100864));
        assert_eq!(restored.stats.life_max, base_hp + 25);
        assert_eq!(restored.stats.life, base_hp + 25);
        assert_eq!(restored.stats.defense(), role.stats.defense());
    }

    #[test]
    fn role_data_roundtrip_preserves_horse_slot_10() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let tables = PlayerTables::load(&root);
        let catalog = ItemCatalog::load(&root);

        let mut role = Role {
            name: "Huy".into(),
            world: 53,
            x: 50432,
            y: 100864,
            stats: CharacterStats::new_wood(&tables),
            stat_dirty: false,
            inv_dirty: false,
            last_combat_tick: 0,
            last_trap_id: 0,
            dialog: None,
            pending_events: Vec::new(),
            pending_msgs: Vec::new(),
            pending_warp: None,
            open_box_at: None,
            open_shop_at: None,
            open_shop_id: 0,
            open_ktc: false,
            active_aura: None,
            last_move_at: None,
            last_attack_at: None,
            team_id: 0,
        };
        role.stats.level = 36;
        let horse = ItemInstance {
            uid: 198,
            name: "Hồng Mã".into(),
            genre: crate::item::ITEM_GENRE_EQUIP,
            count: 1,
            detail: 10,
            particular: 4,
            series: 0,
            level: 3,
            req_level: 30,
            req_sex: None,
            req_str: 0,
            req_dex: 0,
            req_faction: None,
            quality: 0,
            price: 10000,
            icon: r"\spr\item\equip\horse\horse002.spr".into(),
            obj_idx: 40,
            min_dmg: 0,
            max_dmg: 0,
            defense: 0,
            attack_rating_pct: 0,
            durability: -1,
            max_durability: 0,
            width: 2,
            height: 3,
            grid_x: 0,
            grid_y: 0,
            grid_tab: 0,
            gold_id: 0,
            gold_set_id: 0,
            gold_set_total: 0,
            magic: vec![
                MagicLine { attr_id: 111, val: 20, param3: 0 },
                MagicLine { attr_id: 85, val: 20, param3: 0 },
            ],
            magic_times: Vec::new(),
        };
        role.stats.add_to_bag(horse).unwrap();
        role.stats.equip_from_bag(198, &tables).unwrap();
        assert!(role.stats.equipped[10].is_some());

        let data = role.to_role_data("huy");
        assert_eq!(data.equipped.len(), 11);
        assert_eq!(data.equipped[10].as_ref().map(|i| i.uid), Some(198));

        let json = serde_json::to_string(&data).unwrap();
        let parsed: RoleData = serde_json::from_str(&json).unwrap();
        let mut obs = HashMap::new();
        obs.insert((53, 50432 / 512, 100864 / 1024), Box::new([0u8; 16 * 32]));
        let restored = Role::from_role_data(&parsed, &tables, &catalog, &obs, (53, 50432, 100864));
        let worn_horse = restored.stats.equipped[10].as_ref().expect("horse preserved in slot 10");
        assert_eq!(worn_horse.uid, 198);
        assert_eq!(worn_horse.name, "Hồng Mã");
        assert_eq!(worn_horse.particular, 4);
        assert_eq!(worn_horse.level, 3);
    }

    #[test]
    fn starter_spawns_for_baling_and_jiangjin_are_walkable() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let slots = crate::world::load_worlds(&root);
        let mut loaded_worlds = HashMap::new();
        let mut obstacles = HashMap::new();
        for wid in [20i32, 53, 99, 100, 101] {
            let Some(slot) = slots.iter().find(|s| s.id == wid) else { return };
            let Some(map) = crate::region::load_map(&root, slot) else { return };
            loaded_worlds.insert(wid, (map.spawn_x, map.spawn_y));
            for (k, g) in map.obstacles {
                obstacles.insert((wid, k.0, k.1), g);
            }
        }
        let (revive_positions, default_revive) = load_revive_positions(&root);
        let fallback = (53, loaded_worlds[&53].0, loaded_worlds[&53].1);

        for wid in [53i32, 20, 99, 100, 101] {
            let sp = resolve_starter_spawn(
                &obstacles,
                &loaded_worlds,
                &revive_positions,
                &default_revive,
                fallback,
                wid,
            );
            assert_eq!(sp.0, wid);
            assert!(
                is_walkable_pos(&obstacles, wid, sp.1, sp.2),
                "world {wid} spawn {sp:?} not walkable"
            );
        }

        // Unknown / unloaded world ID safely falls back to Ba Lăng Huyện (53)
        let sp_unk = resolve_starter_spawn(
            &obstacles,
            &loaded_worlds,
            &revive_positions,
            &default_revive,
            fallback,
            999,
        );
        assert_eq!(sp_unk, fallback);
    }

    #[test]
    fn starter_villages_99_100_101_have_watertight_safe_zones() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let slots = crate::world::load_worlds(&root);
        let cases = [
            (20i32, (113472, 199232), (108000, 190000)),
            (99i32, (52160, 102368), (48000, 95000)),
            (100i32, (51616, 101920), (46000, 95000)),
            (101i32, (54048, 100896), (47000, 94000)),
        ];
        let mut maps = Vec::new();
        for &(wid, _, _) in &cases {
            let slot = slots.iter().find(|s| s.id == wid).expect("starter slot");
            maps.push(crate::region::load_map(&root, slot).expect("starter map"));
        }
        let scripts = index_trap_scripts(&root);
        let (safe_zones, _) = build_safe_zones(&root, &maps, &scripts);
        for (wid, in_pt, out_pt) in cases {
            let safe = safe_zones
                .get(&wid)
                .unwrap_or_else(|| panic!("world {wid} missing safe zone"));
            assert!(!safe.is_empty(), "world {wid} empty safe zone");
            assert!(
                safe.contains(&(in_pt.0 / 32, in_pt.1 / 32)),
                "world {wid} revive {in_pt:?} outside safe zone"
            );
            assert!(
                !safe.contains(&(out_pt.0 / 32, out_pt.1 / 32)),
                "world {wid} wilds {out_pt:?} leaked into safe zone"
            );
        }
    }

    #[test]
    fn all_ten_sect_hqs_and_five_starters_have_open_revive_positions() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let slots = crate::world::load_worlds(&root);
        let target_worlds: [i32; 24] = [
            20, 53, 99, 100, 101, 174, // starter villages + Long Tuyền Thôn
            13, 25, 49, 59, 81, 103, 115, 131, 154, 183, // 10 sect HQs
            1, 2, 11, 37, 121, 153, 162, 176, // 8 iconic cities/towns/maps
        ];
        let mut obstacles = HashMap::new();
        for wid in target_worlds {
            let slot = slots
                .iter()
                .find(|s| s.id == wid)
                .unwrap_or_else(|| panic!("missing world {wid} in WorldSet.ini"));
            let map = crate::region::load_map(&root, slot)
                .unwrap_or_else(|| panic!("failed to load world {wid}"));
            for (k, g) in map.obstacles {
                obstacles.insert((wid, k.0, k.1), g);
            }
        }
        let (revive_positions, default_revive) = load_revive_positions(&root);

        for wid in target_worlds {
            assert!(
                default_revive.contains_key(&wid),
                "world {wid} missing from RevivePos.ini"
            );
            let pts: Vec<(i32, i32, i32)> = revive_positions
                .iter()
                .filter_map(|(&(w, rid), &(x, y))| (w == wid).then_some((rid, x, y)))
                .collect();
            assert!(!pts.is_empty(), "world {wid} has no revive points");
            for (rid, rx, ry) in pts {
                assert!(
                    is_open_walkable_pos(&obstacles, wid, rx, ry, MIN_OUTDOOR_OPEN_CELLS),
                    "world {wid} revive id={rid} ({rx}, {ry}) is blocked or inside isolated pocket"
                );
            }
        }

        // Exact Ngũ Độc Giáo (world 183) revive entries + trapped pocket detection
        assert_eq!(revive_positions.get(&(183, 70)), Some(&(55872, 85536)));
        assert_eq!(revive_positions.get(&(183, 71)), Some(&(47712, 101664)));
        assert!(!is_walkable_pos(&obstacles, 183, 43264, 93696), "wor midpoint is blocked");
        assert!(is_walkable_pos(&obstacles, 183, 43184, 93744), "pocket cell itself is walkable");
        assert!(
            !is_open_walkable_pos(&obstacles, 183, 43184, 93744, MIN_OUTDOOR_OPEN_CELLS),
            "(43184, 93744) must be detected as a trapped isolated pocket"
        );
    }

    #[test]
    fn nhan_dang_son_loads_with_npcs_traps_and_open_entry() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let slots = crate::world::load_worlds(&root);
        let slot = slots
            .iter()
            .find(|s| s.id == 195)
            .expect("missing world 195 (Nhạn Đãng Sơn) in WorldSet.ini");
        let map = crate::region::load_map(&root, slot)
            .expect("failed to load world 195 (Nhạn Đãng Sơn)");
        assert!(!map.obstacles.is_empty(), "world 195 has no obstacle grids");
        assert!(!map.npcs.is_empty(), "world 195 has no baked NPCs");
        assert!(!map.traps.is_empty(), "world 195 has no traps");

        let mut obstacles = HashMap::new();
        for (k, g) in map.obstacles {
            obstacles.insert((195, k.0, k.1), g);
        }
        // Arrival point from Long Tuyền Thôn: NewWorld(195, 682, 2863) -> pixels (21824, 91616)
        assert!(
            is_open_walkable_pos(&obstacles, 195, 682 * 32, 2863 * 32, MIN_OUTDOOR_OPEN_CELLS),
            "world 195 entry (682, 2863) from Long Tuyền Thôn is blocked or trapped"
        );
    }

    /// A server with the real item tables, no maps, and one role in game.
    fn world_with_role(acct: &str) -> Option<World> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let root = DataRoot::open(path).ok()?;
        let player_tables = PlayerTables::load(&root);
        let item_catalog = ItemCatalog::load(&root);
        let data = jx_role::starter_role_data(acct, "Tester", 1, 0, 53);
        let role = Role::from_role_data(&data, &player_tables, &item_catalog, &HashMap::new(), (53, 1, 1));
        let account = Account { password: String::new(), role: Some(role), active_session: Some(1) };
        Some(World {
            accounts: Mutex::new(HashMap::from([(acct.to_string(), account)])),
            spawn_world: 53,
            spawn_x: 1,
            spawn_y: 1,
            frames: AtomicU64::new(0),
            projectiles: Mutex::new(Vec::new()),
            next_session: AtomicU64::new(2),
            goddess: None,
            save_tx: None,
            tickets: Default::default(),
            online_count: Default::default(),
            bishop_tx: None,
            gold_templates: NpcGoldTemplateTable::load(&root),
            quest_guide: QuestGuideIndex::build(&root, &[], &[], &HashMap::new()),
            root: Mutex::new(root),
            player_tables,
            loaded_worlds: HashMap::new(),
            indoor_worlds: HashSet::new(),
            revive_positions: HashMap::new(),
            default_revive: HashMap::new(),
            npcs: Mutex::new(Vec::new()),
            map_objs: Vec::new(),
            item_catalog,
            ground_items: Mutex::new(Vec::new()),
            next_uid: AtomicU32::new(1),
            obstacles: HashMap::new(),
            trades: Default::default(),
            teams: Default::default(),
            traps: HashMap::new(),
            trap_scripts: HashMap::new(),
            safe_zones: HashMap::new(),
            toggle_gate_tids: HashSet::new(),
        })
    }

    fn add_role(world: &World, acct: &str, faction: &str) {
        let data = jx_role::starter_role_data(acct, acct, 1, 0, 53);
        let mut role =
            Role::from_role_data(&data, &world.player_tables, &world.item_catalog, &HashMap::new(), (53, 1, 1));
        role.stats.faction = faction.into();
        let account = Account { password: String::new(), role: Some(role), active_session: Some(9) };
        world.accounts.lock().unwrap().insert(acct.into(), account);
    }

    #[test]
    fn only_the_people_of_a_channel_read_it() {
        let Some(world) = world_with_role("me") else { return };
        add_role(&world, "mate", "唐门");
        add_role(&world, "kin", "少林派");
        add_role(&world, "other", "唐门");
        let say = |line: &str| command(line, &mut Some("me".to_string()), 1, &world);
        let readers = || {
            let mut accounts = world.accounts.lock().unwrap();
            let mut out: Vec<String> = accounts
                .iter_mut()
                .filter_map(|(n, a)| {
                    let events = std::mem::take(&mut a.role.as_mut().unwrap().pending_events);
                    (!events.is_empty()).then(|| n.clone())
                })
                .collect();
            out.sort();
            out
        };
        assert!(say("say all xin chào").ends_with("ok say\n"));
        assert_eq!(readers(), ["kin", "mate", "other"]);
        for closed in ["whisper", "tong"] {
            assert!(say(&format!("say {closed} bí mật")).ends_with("fail channel_closed\n"));
            assert!(readers().is_empty(), "{closed}");
        }
        assert!(say("say team a").ends_with("fail no_team\n"));
        assert!(say("say faction a").ends_with("fail no_faction\n"));
        assert!(readers().is_empty());

        world.accounts.lock().unwrap().get_mut("me").unwrap().role.as_mut().unwrap().stats.faction = "少林派".into();
        assert!(say("say faction a").starts_with("chat faction Tester a\n"));
        assert_eq!(readers(), ["kin"]);
        world.teams.lock().unwrap().make_for_test("me", &["mate"]);
        assert!(say("say team a").ends_with("ok say\n"));
        assert_eq!(readers(), ["mate"]);
    }

    /// Puts plain items of the given `(uid, width, height, tab, x, y)` in a room.
    fn fill(world: &World, box_room: bool, items: &[(u32, u8, u8, u8, u8, u8)]) {
        let mut accounts = world.accounts.lock().unwrap();
        let role = accounts.get_mut("acc").unwrap().role.as_mut().unwrap();
        role.open_box_at = Some((role.world, role.x, role.y));
        let room = if box_room { &mut role.stats.store_box } else { &mut role.stats.bag };
        room.clear();
        for &(uid, width, height, grid_tab, grid_x, grid_y) in items {
            let mut it = ItemCatalog::make_horse(uid, "x", 1, "a.spr");
            (it.width, it.height, it.grid_tab, it.grid_x, it.grid_y) = (width, height, grid_tab, grid_x, grid_y);
            room.push(it);
        }
    }

    fn places(world: &World, box_room: bool) -> Vec<(u32, u8, u8, u8)> {
        let accounts = world.accounts.lock().unwrap();
        let stats = &accounts["acc"].role.as_ref().unwrap().stats;
        let room = if box_room { &stats.store_box } else { &stats.bag };
        let mut out: Vec<_> = room.iter().map(|i| (i.uid, i.grid_tab, i.grid_x, i.grid_y)).collect();
        out.sort();
        out
    }

    #[test]
    fn an_item_put_on_another_one_changes_places_with_it() {
        let Some(world) = world_with_role("acc") else { return };
        let run = |line: &str| command(line, &mut Some("acc".to_string()), 1, &world);

        // Same size: they change places. The reply names the item that made room.
        fill(&world, false, &[(101, 1, 1, 0, 0, 0), (102, 1, 1, 1, 5, 5)]);
        assert!(run("bag_move 101 1 5 5").ends_with("ok bag_move 101 102\n"));
        assert_eq!(places(&world, false), [(101, 1, 5, 5), (102, 0, 0, 0)]);

        // The old place of the small item is too small for the sword: first free place.
        fill(&world, false, &[(101, 1, 1, 0, 5, 9), (102, 2, 4, 0, 0, 0)]);
        assert!(run("bag_move 101 0 1 1").ends_with("ok bag_move 101 102\n"));
        assert_eq!(places(&world, false), [(101, 0, 1, 1), (102, 0, 2, 0)]);

        // The two overlap after the exchange unless the sword looks for another place.
        fill(&world, false, &[(101, 2, 2, 0, 0, 0), (102, 2, 2, 0, 2, 0)]);
        assert!(run("bag_move 101 0 1 0").ends_with("ok bag_move 101 102\n"));
        assert_eq!(places(&world, false), [(101, 0, 1, 0), (102, 0, 3, 0)]);

        // Two items in the way: refused, nothing moves.
        let two = [(101, 2, 1, 0, 0, 0), (102, 1, 1, 0, 2, 0), (103, 1, 1, 0, 3, 0)];
        fill(&world, false, &two);
        assert!(run("bag_move 101 0 2 0").ends_with("fail no_space\n"));
        assert_eq!(places(&world, false), [(101, 0, 0, 0), (102, 0, 2, 0), (103, 0, 3, 0)]);

        // Bag and chest, both ways.
        fill(&world, false, &[(101, 1, 2, 0, 0, 0)]);
        fill(&world, true, &[(201, 1, 1, 2, 3, 3)]);
        assert!(run("box_put 101 2 3 2").ends_with("ok box_put 101 201\n"));
        assert_eq!((places(&world, false), places(&world, true)), (vec![(201, 0, 0, 0)], vec![(101, 2, 3, 2)]));
        assert!(run("box_take 101 0 0 0").ends_with("ok box_take 101 201\n"));
        assert_eq!((places(&world, false), places(&world, true)), (vec![(101, 0, 0, 0)], vec![(201, 2, 3, 2)]));
        fill(&world, true, &[(201, 1, 1, 0, 0, 0), (202, 1, 1, 0, 1, 0)]);
        assert!(run("box_move 201 0 1 0").ends_with("ok box_move 201 202\n"));
        assert_eq!(places(&world, true), [(201, 0, 1, 0), (202, 0, 0, 0)]);

        // A full bag has no room for the larger item of the chest: refused, nothing is lost.
        let full: Vec<_> =
            (0..300u32).map(|i| (1000 + i, 1, 1, (i / 60) as u8, (i % 6) as u8, (i % 60 / 6) as u8)).collect();
        fill(&world, false, &full);
        fill(&world, true, &[(201, 1, 2, 0, 0, 0)]);
        let before = (places(&world, false), places(&world, true));
        assert!(run("box_put 1000 0 0 0").ends_with("fail box_no_space\n"));
        assert_eq!((places(&world, false), places(&world, true)), before);
    }

    #[test]
    fn the_same_medicine_still_stacks_instead_of_changing_places() {
        let Some(world) = world_with_role("acc") else { return };
        {
            let mut accounts = world.accounts.lock().unwrap();
            let bag = &mut accounts.get_mut("acc").unwrap().role.as_mut().unwrap().stats.bag;
            bag.clear();
            for (uid, x) in [(7, 0), (8, 1)] {
                let mut it = world.item_catalog.make_potion(uid, 0, 1, 3).unwrap();
                (it.grid_tab, it.grid_x, it.grid_y) = (0, x, 0);
                bag.push(it);
            }
        }
        let reply = command("bag_move 7 0 1 0", &mut Some("acc".to_string()), 1, &world);
        assert!(reply.ends_with("ok bag_move 7\n"), "{reply}");
        let accounts = world.accounts.lock().unwrap();
        let bag = &accounts["acc"].role.as_ref().unwrap().stats.bag;
        assert_eq!(bag.iter().map(|i| (i.uid, i.count)).collect::<Vec<_>>(), [(8, 6)]);
    }

    #[test]
    fn the_ninth_quick_slot_binds_is_used_and_is_saved() {
        let Some(world) = world_with_role("acc") else { return };
        let mut account = Some("acc".to_string());
        let mut run = |line: &str| command(line, &mut account, 1, &world);
        {
            let mut accounts = world.accounts.lock().unwrap();
            let stats = &mut accounts.get_mut("acc").unwrap().role.as_mut().unwrap().stats;
            stats.add_potion(&world.item_catalog, 0, 1, 2, &mut || 7).unwrap();
        }

        for slot in ["0", "10", "x"] {
            assert!(run(&format!("bindpotion {slot} 0 1")).starts_with("fail bindpotion <1-9>"));
            assert!(run(&format!("usepotion {slot}")).starts_with("fail usepotion <1-9>"));
        }
        assert!(run("usepotion 9").ends_with("ok usepotion 0\n"), "slot 9 starts empty");
        let bound = run("bindpotion 9 0 1");
        assert!(bound.ends_with("ok bindpotion 9\n"), "{bound}");
        assert!(bound.contains(" pot9=2 qpot9=0:1 ") && bound.contains(" qpot8=none "), "{bound}");
        let used = run("usepotion 9");
        assert!(used.ends_with("ok usepotion 9\n"), "{used}");
        assert!(used.contains(" pot9=1 "), "{used}");

        let accounts = world.accounts.lock().unwrap();
        let saved = accounts["acc"].role.as_ref().unwrap().to_role_data("acc");
        assert_eq!(saved.quick_potions[8], Some(QuickPotionRef { genre: 1, detail: 0, level: 1 }));
        let back = Role::from_role_data(&saved, &world.player_tables, &world.item_catalog, &HashMap::new(), (53, 1, 1));
        assert_eq!(back.stats.quick_potions, saved.quick_potions);
    }

    #[test]
    fn transitioning_from_safe_zone_to_map_without_safe_zones_enables_fight_state() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/server");
        let Ok(root) = DataRoot::open(path) else { return };
        let tables = PlayerTables::load(&root);
        let catalog = crate::item::ItemCatalog::load(&root);
        let obs = HashMap::new();
        let mut role = Role::from_role_data(
            &jx_role::starter_role_data("acc", "tester", 1, 0, 174),
            &tables,
            &catalog,
            &obs,
            (174, 100 * 32 + 16, 100 * 32 + 16),
        );
        role.stats.fight_state = 0;
        role.stat_dirty = false;

        let mut safe_zones: HashMap<i32, HashSet<(i32, i32)>> = HashMap::new();
        let mut town_safe = HashSet::new();
        town_safe.insert((100, 100));
        safe_zones.insert(174, town_safe);

        let prev_world = role.world;
        let prev_fight = role.stats.fight_state;
        role.world = 195;
        role.x = 682 * 32;
        role.y = 2863 * 32;
        let _ = sync_world_transition_fight_state(&safe_zones, prev_world, prev_fight, &mut role);
        assert_eq!(role.stats.fight_state, 1);
        assert!(role.stat_dirty);
    }
}
