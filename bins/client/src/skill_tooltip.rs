//! Skill hover tooltip (`KSkill::GetDesc` + Lua `LvlSetScript` evaluation),
//! modeled after original Minh Phụng `KSkill::GetDesc` / `KMagicDesc::GetDesc`.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};
use std::ptr;
use std::sync::OnceLock;

use bevy::prelude::*;
use libloading::{Library, Symbol};

use crate::bitmap_font::BitmapText;
use crate::dialog_ui::DialogState;
use crate::files::Files;
use crate::hud_ui::{
    InGameUiState, PlayerStats, SkillCatalog, SkillMeta, SkillRow, BORDER_DIM, BORDER_GOLD,
    BORDER_GOLD_HI, TEXT_GOLD, TEXT_JADE, TEXT_MAIN, TEXT_MUTED,
};
use crate::ui_manager::{
    place_tooltip_near_cursor, UiLayer, UiLayoutMetrics, UiPointerState, UiSurfaceKind,
};
use crate::Form;

const LUA_TNUMBER: c_int = 3;
const LUA_TSTRING: c_int = 4;
const LUA_TFUNCTION: c_int = 6;

const MAX_SKILL_TIP_LINES: usize = 28;
const BG_SKILL_TOOLTIP: Color = Color::srgba(0.055, 0.050, 0.044, 0.97);
const TEXT_NEXT_HEADER: Color = Color::srgb_u8(248, 128, 112);
const TEXT_WARN: Color = Color::srgb_u8(246, 186, 92);
const TEXT_CUR_STAT: Color = Color::srgb_u8(168, 214, 255);
const TEXT_NEXT_STAT: Color = Color::srgb_u8(245, 198, 168);

const LUA_SKILL_PRELUDE: &str = r#"
strfind = string.find
strsub = string.sub
strlen = string.len
strlower = string.lower
strupper = string.upper
gsub = string.gsub
format = string.format
floor = math.floor
ceil = math.ceil
abs = math.abs
log10 = function(x) return math.log(x, 10) end
mod = math.fmod
random = math.random
Random = function(n)
    if not n or n <= 0 then return 0 end
    return math.random(0, math.floor(n) - 1)
end
getn = function(t) return t and #t or 0 end
tinsert = table.insert
tremove = table.remove
"#;

type FnNewState = unsafe extern "C" fn() -> *mut c_void;
type FnClose = unsafe extern "C" fn(*mut c_void);
type FnOpenLibs = unsafe extern "C" fn(*mut c_void);
type FnLoadBufferX =
    unsafe extern "C" fn(*mut c_void, *const c_char, usize, *const c_char, *const c_char) -> c_int;
type FnPCallK =
    unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, isize, *const c_void) -> c_int;
type FnGetGlobal = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type FnPushLString = unsafe extern "C" fn(*mut c_void, *const c_char, usize) -> *const c_char;
type FnPushInteger = unsafe extern "C" fn(*mut c_void, i64);
type FnType = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnToLString = unsafe extern "C" fn(*mut c_void, c_int, *mut usize) -> *const c_char;
type FnToNumberX = unsafe extern "C" fn(*mut c_void, c_int, *mut c_int) -> f64;
type FnSetTop = unsafe extern "C" fn(*mut c_void, c_int);

struct SkillLuaLib {
    _lib: &'static Library,
    newstate: FnNewState,
    close: FnClose,
    openlibs: FnOpenLibs,
    loadbufferx: FnLoadBufferX,
    pcallk: FnPCallK,
    getglobal: FnGetGlobal,
    pushlstring: FnPushLString,
    pushinteger: FnPushInteger,
    lua_type: FnType,
    tolstring: FnToLString,
    tonumberx: FnToNumberX,
    settop: FnSetTop,
}

unsafe impl Send for SkillLuaLib {}
unsafe impl Sync for SkillLuaLib {}

static SKILL_LUA_LIB: OnceLock<Result<SkillLuaLib, String>> = OnceLock::new();

fn skill_lua_lib() -> Result<&'static SkillLuaLib, String> {
    SKILL_LUA_LIB
        .get_or_init(|| unsafe {
            let mut candidates: Vec<String> = Vec::new();
            if let Ok(custom) = std::env::var("JX_LUA_LIB") {
                if !custom.is_empty() {
                    candidates.push(custom);
                }
            }
            #[cfg(target_os = "macos")]
            candidates.extend(
                [
                    "liblua.5.4.dylib",
                    "liblua5.4.dylib",
                    "/opt/homebrew/opt/lua@5.4/lib/liblua.5.4.dylib",
                    "/opt/homebrew/lib/liblua.5.4.dylib",
                    "/usr/local/opt/lua@5.4/lib/liblua.5.4.dylib",
                    "/usr/local/lib/liblua.5.4.dylib",
                ]
                .into_iter()
                .map(String::from),
            );
            #[cfg(not(target_os = "macos"))]
            candidates.extend(
                ["liblua5.4.so.0", "liblua5.4.so", "liblua.so.5.4"]
                    .into_iter()
                    .map(String::from),
            );
            let mut opened = None;
            let mut last_err = String::new();
            for name in &candidates {
                match Library::new(name) {
                    Ok(lib) => {
                        opened = Some(lib);
                        break;
                    }
                    Err(e) => last_err = format!("{name}: {e}"),
                }
            }
            let lib = opened
                .ok_or_else(|| format!("cannot load Lua 5.4 shared library ({last_err})"))?;
            let lib_ref: &'static Library = Box::leak(Box::new(lib));
            macro_rules! sym {
                ($name:literal) => {{
                    let s: Symbol<_> = lib_ref.get($name).map_err(|e| {
                        format!(
                            "missing symbol {}: {e}",
                            std::str::from_utf8($name).unwrap_or("?")
                        )
                    })?;
                    *s
                }};
            }
            Ok(SkillLuaLib {
                _lib: lib_ref,
                newstate: sym!(b"luaL_newstate\0"),
                close: sym!(b"lua_close\0"),
                openlibs: sym!(b"luaL_openlibs\0"),
                loadbufferx: sym!(b"luaL_loadbufferx\0"),
                pcallk: sym!(b"lua_pcallk\0"),
                getglobal: sym!(b"lua_getglobal\0"),
                pushlstring: sym!(b"lua_pushlstring\0"),
                pushinteger: sym!(b"lua_pushinteger\0"),
                lua_type: sym!(b"lua_type\0"),
                tolstring: sym!(b"lua_tolstring\0"),
                tonumberx: sym!(b"lua_tonumberx\0"),
                settop: sym!(b"lua_settop\0"),
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

struct SkillLuaState {
    lib: &'static SkillLuaLib,
    ptr: *mut c_void,
}

impl SkillLuaState {
    fn new() -> Result<Self, String> {
        let lib = skill_lua_lib()?;
        let ptr = unsafe { (lib.newstate)() };
        if ptr.is_null() {
            return Err("luaL_newstate returned null".into());
        }
        unsafe { (lib.openlibs)(ptr) };
        let st = Self { lib, ptr };
        st.exec_chunk("jx_skill_prelude", LUA_SKILL_PRELUDE)?;
        Ok(st)
    }

    fn exec_chunk(&self, name: &str, code: &str) -> Result<(), String> {
        let cname = CString::new(name.replace('\0', "_"))
            .unwrap_or_else(|_| CString::new("skill").unwrap());
        let bytes = code.as_bytes();
        unsafe {
            let rc = (self.lib.loadbufferx)(
                self.ptr,
                bytes.as_ptr() as *const c_char,
                bytes.len(),
                cname.as_ptr(),
                ptr::null(),
            );
            if rc != 0 {
                return Err(self.pop_err());
            }
            let rc = (self.lib.pcallk)(self.ptr, 0, 0, 0, 0, ptr::null());
            if rc != 0 {
                return Err(self.pop_err());
            }
        }
        Ok(())
    }

    unsafe fn pop_err(&self) -> String {
        let mut len: usize = 0;
        let p = (self.lib.tolstring)(self.ptr, -1, &mut len);
        let msg = if p.is_null() {
            "lua error".to_string()
        } else {
            String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len)).into_owned()
        };
        (self.lib.settop)(self.ptr, -2);
        msg
    }

    fn call_level_data(&self, setting: &str, data: &str, level: i32) -> Option<(i32, i32, i32)> {
        let cfn = CString::new("GetSkillLevelData").unwrap();
        unsafe {
            let ty = (self.lib.getglobal)(self.ptr, cfn.as_ptr());
            if ty != LUA_TFUNCTION {
                (self.lib.settop)(self.ptr, -2);
                return None;
            }
            let sb = setting.as_bytes();
            let db = data.as_bytes();
            (self.lib.pushlstring)(self.ptr, sb.as_ptr() as *const c_char, sb.len());
            (self.lib.pushlstring)(self.ptr, db.as_ptr() as *const c_char, db.len());
            (self.lib.pushinteger)(self.ptr, level as i64);
            if (self.lib.pcallk)(self.ptr, 3, 1, 0, 0, ptr::null()) != 0 {
                let _ = self.pop_err();
                return None;
            }
            let rty = (self.lib.lua_type)(self.ptr, -1);
            let out = if rty == LUA_TNUMBER {
                let v = (self.lib.tonumberx)(self.ptr, -1, ptr::null_mut()) as i32;
                Some((v, 0, 0))
            } else if rty == LUA_TSTRING {
                let mut len = 0usize;
                let p = (self.lib.tolstring)(self.ptr, -1, &mut len);
                if p.is_null() || len == 0 {
                    None
                } else {
                    let s =
                        String::from_utf8_lossy(std::slice::from_raw_parts(p as *const u8, len));
                    parse_param_triple(s.trim())
                }
            } else {
                None
            };
            (self.lib.settop)(self.ptr, -2);
            out
        }
    }
}

impl Drop for SkillLuaState {
    fn drop(&mut self) {
        unsafe { (self.lib.close)(self.ptr) };
    }
}

fn parse_lua_int(s: &str) -> i32 {
    let t = s.trim();
    if t.is_empty() {
        return 0;
    }
    if let Ok(v) = t.parse::<i32>() {
        return v;
    }
    t.parse::<f64>().map(|v| v as i32).unwrap_or(0)
}

fn parse_param_triple(s: &str) -> Option<(i32, i32, i32)> {
    if s.is_empty() {
        return None;
    }
    let mut parts = s.split(',');
    let v1 = parts.next().map(parse_lua_int).unwrap_or(0);
    let v2 = parts.next().map(parse_lua_int).unwrap_or(0);
    let v3 = parts.next().map(parse_lua_int).unwrap_or(0);
    Some((v1, v2, v3))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillAttrib {
    pub name: String,
    pub v1: i32,
    pub v2: i32,
    pub v3: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EvaluatedSkillLevel {
    pub cost: i32,
    pub cost_type: i32,
    pub min_time_per_cast: i32,
    pub child_skill_num: i32,
    pub attack_radius: i32,
    pub immediate_attribs: Vec<SkillAttrib>,
    pub damage_attribs: [Option<SkillAttrib>; 8],
    pub state_attribs: Vec<SkillAttrib>,
}

fn damage_slot_index(attrib_name: &str) -> Option<usize> {
    match attrib_name {
        "attackrating_v" | "attackrating_p" => Some(0),
        "ignoredefense_p" => Some(1),
        "physicsdamage_v" | "physicsenhance_p" => Some(2),
        "colddamage_v" => Some(3),
        "firedamage_v" => Some(4),
        "lightingdamage_v" => Some(5),
        "poisondamage_v" => Some(6),
        "magicdamage_v" => Some(7),
        _ => None,
    }
}

fn apply_evaluated_attrib(ev: &mut EvaluatedSkillLevel, name: &str, v1: i32, v2: i32, v3: i32) {
    match name {
        "skill_cost_v" => {
            ev.cost = v1;
            return;
        }
        "magic_skill_cost_v" => {
            if ev.cost == 0 {
                ev.cost = v1;
            }
            return;
        }
        "skill_costtype_v" => {
            ev.cost_type = v1;
            return;
        }
        "skill_mintimepercast_v" => {
            ev.min_time_per_cast = v1;
            return;
        }
        "skill_misslenum_v" => {
            ev.child_skill_num = v1;
            return;
        }
        "skill_misslesform_v"
        | "skill_param1_v"
        | "skill_param2_v"
        | "skill_eventskilllevel"
        | "summondata_v"
        | "summonnpctime_v" => return,
        _ if name.starts_with("missle_") || name.starts_with("skill_reserve") => return,
        _ => {}
    }

    let attr = SkillAttrib {
        name: name.to_string(),
        v1,
        v2,
        v3,
    };
    if let Some(slot) = damage_slot_index(name) {
        ev.damage_attribs[slot] = Some(attr);
    } else if v2 == 0 {
        ev.immediate_attribs.push(attr);
    } else {
        ev.state_attribs.push(attr);
    }
}

#[derive(Resource, Default)]
pub struct SkillLevelCache {
    entries: HashMap<(u16, i32), EvaluatedSkillLevel>,
}

impl SkillLevelCache {
    pub fn eval(&mut self, files: &Files, meta: &SkillMeta, level: i32) -> EvaluatedSkillLevel {
        if let Some(cached) = self.entries.get(&(meta.id, level)) {
            return cached.clone();
        }
        let ev = compute_skill_level(files, meta, level);
        self.entries.insert((meta.id, level), ev.clone());
        ev
    }
}

fn compute_skill_level(files: &Files, meta: &SkillMeta, level: i32) -> EvaluatedSkillLevel {
    let mut ev = EvaluatedSkillLevel {
        cost: meta.base_cost,
        cost_type: meta.cost_type,
        min_time_per_cast: meta.time_per_cast,
        child_skill_num: meta.child_skill_num,
        attack_radius: meta.attack_radius,
        ..default()
    };
    if level <= 0 || meta.lvl_set_script.is_empty() || meta.lvl_settings.is_empty() {
        return ev;
    }
    let rel = meta
        .lvl_set_script
        .trim()
        .trim_start_matches(['\\', '/'])
        .replace('\\', "/");
    let Some(code) = files.text(&rel) else {
        return ev;
    };
    let Ok(st) = SkillLuaState::new() else {
        return ev;
    };
    if st.exec_chunk(&rel, &code).is_err() {
        return ev;
    }
    for (setting, data) in &meta.lvl_settings {
        if let Some((v1, v2, v3)) = st.call_level_data(setting, data, level) {
            apply_evaluated_attrib(&mut ev, setting, v1, v2, v3);
        }
    }
    ev
}

fn signed(v: i32) -> String {
    if v >= 0 {
        format!("+{v}")
    } else {
        v.to_string()
    }
}

fn format_range(label: &str, v1: i32, v3: i32) -> String {
    if v3 > v1 {
        format!("{label}: {v1}–{v3} điểm")
    } else {
        format!("{label}: {v1} điểm")
    }
}

/// Active attack skills using weapon-scaled physical damage (`physicsenhance_p`)
/// or marked `IsPhysical=1` belong to the Outer (Ngoại công) system in `KNpc::AppendSkillEffect`.
pub fn is_outer_skill(meta: &SkillMeta, ev: Option<&EvaluatedSkillLevel>) -> bool {
    meta.is_physical
        || ev.is_some_and(|e| {
            e.damage_attribs[2]
                .as_ref()
                .is_some_and(|a| a.name == "physicsenhance_p")
        })
}

pub fn format_skill_attrib(attr: &SkillAttrib, is_outer: bool) -> Option<String> {
    let (v1, v2, v3) = (attr.v1, attr.v2, attr.v3);
    let tag = if is_outer { "ngoại công" } else { "nội công" };
    let line = match attr.name.as_str() {
        "physicsdamage_v" => format_range(&format!("Sát thương vật lý ({tag})"), v1, v3),
        "colddamage_v" => format_range(&format!("Băng sát ({tag})"), v1, v3),
        "firedamage_v" => format_range(&format!("Hỏa sát ({tag})"), v1, v3),
        "lightingdamage_v" => format_range(&format!("Lôi sát ({tag})"), v1, v3),
        "magicdamage_v" => format_range("Sát thương ngũ hành (nội công)", v1, v3),
        "poisondamage_v" => {
            if v2 > 0 {
                format!(
                    "Độc sát ({tag}): {v1} điểm/lần (duy trì {:.1} giây)",
                    v2 as f32 / 18.0
                )
            } else {
                format!("Độc sát ({tag}): {v1} điểm/lần")
            }
        }
        "physicsenhance_p" => format!("Sát thương vật lý (ngoại công): {}%", signed(v1)),
        "attackrating_v" => format!("Độ chính xác: {} điểm", signed(v1)),
        "attackrating_p" => format!("Độ chính xác: {}%", signed(v1)),
        "ignoredefense_p" => format!("Bỏ qua né tránh: {v1}%"),
        "steallife_p" => format!("Hút sinh lực: {v1}%"),
        "stealmana_p" => format!("Hút nội lực: {v1}%"),
        "stealstamina_p" => format!("Hút thể lực: {v1}%"),
        "knockback_p" => format!("Đẩy lùi đối phương: {v1}%"),
        "deadlystrike_p" => format!("Tỉ lệ chí mạng: {v1}%"),
        "fatallystrike_p" => format!("Tỉ lệ chí tử: {v1}%"),
        "stun_p" | "stun_v" => {
            if v1 != 0 && v2 > 0 {
                format!("Làm choáng: {v1}% ({:.1} giây)", v2 as f32 / 18.0)
            } else if v1 != 0 {
                format!("Làm choáng: {v1}%")
            } else if v2 > 0 {
                format!("Thời gian choáng: {:.1} giây", v2 as f32 / 18.0)
            } else {
                return None;
            }
        }
        "stuntime_v" | "freeze_v" => {
            let secs = if v2 > 0 { v2 } else { v1 } as f32 / 18.0;
            if secs > 0.0 {
                let lbl = if attr.name == "freeze_v" {
                    "Thời gian đóng băng"
                } else {
                    "Thời gian choáng"
                };
                format!("{lbl}: {secs:.1} giây")
            } else {
                return None;
            }
        }
        "confuse_p" => format!("Làm rối loạn đối phương: {v1}%"),
        "addphysicsdamage_v" => format!("Sát thương vật lý (ngoại công): {} điểm", signed(v1)),
        "addphysicsdamage_p" => format!("Sát thương vật lý (ngoại công): {}%", signed(v1)),
        "addcolddamage_v" => format!("Băng sát (ngoại công): {} điểm", signed(v1)),
        "addfiredamage_v" => format!("Hỏa sát (ngoại công): {} điểm", signed(v1)),
        "addlightingdamage_v" => format!("Lôi sát (ngoại công): {} điểm", signed(v1)),
        "addpoisondamage_v" => format!("Độc sát (ngoại công): {} điểm/lần", signed(v1)),
        "addphysicsmagic_v" => format!("Sát thương vật lý (nội công): {} điểm", signed(v1)),
        "addcoldmagic_v" => format!("Băng sát (nội công): {} điểm", signed(v1)),
        "addfiremagic_v" => format!("Hỏa sát (nội công): {} điểm", signed(v1)),
        "addlightingmagic_v" => format!("Lôi sát (nội công): {} điểm", signed(v1)),
        "addpoisonmagic_v" => format!("Độc sát (nội công): {} điểm/lần", signed(v1)),
        "magicdamage_p" => format!("Sát thương vật lý (nội công): {}%", signed(v1)),
        "adddefense_v" => format!("Né tránh: {} điểm", signed(v1)),
        "attackratingenhance_p" => format!("Tỉ lệ công kích chính xác: {}%", signed(v1)),
        "deadlystrikeenhance_p" => format!("Tăng tấn công chí mạng: {}%", signed(v1)),
        "attackspeed_v" | "attackspeed_p" => format!("Tốc độ đánh (ngoại công): {}%", signed(v1)),
        "castspeed_v" | "castspeed_p" => format!("Tốc độ xuất chiêu (nội công): {}%", signed(v1)),
        "fastwalkrun_p" => format!("Tốc độ di chuyển: {}%", signed(v1)),
        "lifemax_p" => format!("Sinh lực tối đa: {}%", signed(v1)),
        "lifereplenish_v" => format!("Hồi sinh lực mỗi 0.5 giây: {} điểm", signed(v1)),
        "manamax_p" => format!("Nội lực tối đa: {}%", signed(v1)),
        "manareplenish_v" => format!("Hồi nội lực mỗi 0.5 giây: {} điểm", signed(v1)),
        "staminamax_p" => format!("Thể lực tối đa: {}%", signed(v1)),
        "staminareplenish_v" => format!("Hồi thể lực mỗi 0.5 giây: {} điểm", signed(v1)),
        "allres_p" => format!("Kháng tất cả: {}%", signed(v1)),
        "physicsres_p" => format!("Kháng vật lý: {}%", signed(v1)),
        "coldres_p" => format!("Kháng băng: {}%", signed(v1)),
        "fireres_p" => format!("Kháng hỏa: {}%", signed(v1)),
        "lightingres_p" => format!("Kháng lôi: {}%", signed(v1)),
        "poisonres_p" => format!("Kháng độc: {}%", signed(v1)),
        "physicsarmor_v" => format!("Hộ giáp vật lý: {} điểm", signed(v1)),
        "coldarmor_v" => format!("Hộ giáp băng: {} điểm", signed(v1)),
        "firearmor_v" => format!("Hộ giáp hỏa: {} điểm", signed(v1)),
        "lightingarmor_v" => format!("Hộ giáp lôi: {} điểm", signed(v1)),
        "poisonarmor_v" => format!("Hộ giáp độc: {} điểm", signed(v1)),
        "meleedamagereturn_v" => format!("Phản đòn cận chiến: {} điểm", signed(v1)),
        "meleedamagereturn_p" => format!("Phản đòn cận chiến: {}%", signed(v1)),
        "rangedamagereturn_v" => format!("Phản đòn tầm xa: {} điểm", signed(v1)),
        "rangedamagereturn_p" => format!("Phản đòn tầm xa: {}%", signed(v1)),
        "manashield_p" => format!("Nội lực hộ thân (hấp thu sát thương): {v1}%"),
        "badstatustimereduce_v" => format!("Giảm thời gian bất lợi: {v1} giây"),
        "slowmissle_b" => "Giảm tốc độ xuất chiêu khí công".to_string(),
        "coldenhance_p" => format!("Thời gian đóng băng: {}%", signed(v1)),
        "fireenhance_p" => format!("Hỏa sát tối đa: {}%", signed(v1)),
        "lightingenhance_p" => format!("Lôi sát tối thiểu: {}%", signed(v1)),
        "poisonenhance_p" => format!("Rút ngắn thời gian độc phát: {}%", v1),
        "magicenhance_p" => format!("Tăng sát thương phép: {}%", signed(v1)),
        "statuslasttime_v" => {
            if v1 > 0 {
                format!("Thời gian duy trì: {:.1} giây", v1 as f32 / 18.0)
            } else {
                return None;
            }
        }
        "magic_summonnpclife_v" => format!("Sinh lực triệu hồi: {v1} điểm"),
        "magic_summonnpctime_v" => {
            if v1 > 0 {
                format!("Thời gian tồn tại: {:.1} giây", v1 as f32 / 18.0)
            } else {
                return None;
            }
        }
        _ => return None,
    };
    Some(line)
}

pub fn format_level_stats(meta: &SkillMeta, ev: &EvaluatedSkillLevel) -> Vec<String> {
    let mut lines = Vec::new();
    let outer = is_outer_skill(meta, Some(ev));
    if ev.cost > 0 {
        let cost_lbl = match ev.cost_type {
            1 => "Tiêu hao thể lực",
            2 => "Tiêu hao sinh lực",
            _ => "Tiêu hao nội lực",
        };
        lines.push(format!("{cost_lbl}: {} điểm", ev.cost));
    }
    if ev.attack_radius > 0 {
        lines.push(format!("Phạm vi hiệu quả: {}", ev.attack_radius));
    }
    if ev.min_time_per_cast > 0 {
        lines.push(format!(
            "Thời gian giãn cách: {:.1} giây",
            ev.min_time_per_cast as f32 / 18.0
        ));
    }
    if meta.skill_style == 0 && ev.child_skill_num > 1 {
        lines.push(format!("Số chiêu thức: {}", ev.child_skill_num));
    }
    for attr in &ev.immediate_attribs {
        if let Some(s) = format_skill_attrib(attr, outer) {
            lines.push(s);
        }
    }
    for attr in ev.damage_attribs.iter().flatten() {
        if let Some(s) = format_skill_attrib(attr, outer) {
            lines.push(s);
        }
    }
    let mut state_duration: Option<i32> = None;
    for attr in &ev.state_attribs {
        if state_duration.is_none() && attr.v2 > 0 {
            state_duration = Some(attr.v2);
        }
        if let Some(s) = format_skill_attrib(attr, outer) {
            lines.push(s);
        }
    }
    if let Some(frames) = state_duration {
        lines.push(format!("Thời gian duy trì: {:.1} giây", frames as f32 / 18.0));
    }
    lines
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SkillTipTone {
    Title,
    Meta,
    Desc,
    Warn,
    CurHeader,
    CurStat,
    NextHeader,
    NextStat,
    Maxed,
}

impl SkillTipTone {
    fn color(self) -> Color {
        match self {
            Self::Title => TEXT_GOLD,
            Self::Meta => TEXT_MUTED,
            Self::Desc => TEXT_MAIN,
            Self::Warn => TEXT_WARN,
            Self::CurHeader => TEXT_JADE,
            Self::CurStat => TEXT_CUR_STAT,
            Self::NextHeader => TEXT_NEXT_HEADER,
            Self::NextStat => TEXT_NEXT_STAT,
            Self::Maxed => TEXT_JADE,
        }
    }

    fn font_size(self) -> f32 {
        match self {
            Self::Title => 14.0,
            Self::CurHeader | Self::NextHeader => 12.5,
            _ => 12.0,
        }
    }
}

fn style_label(meta: &SkillMeta, outer: bool) -> &'static str {
    if matches!(meta.id, 1 | 2 | 53) {
        return "Chiêu cơ bản";
    }
    if meta.id == 210 {
        return "Khinh công";
    }
    if meta.id == 710 {
        return "Thân pháp / Dịch chuyển";
    }
    if meta.is_aura {
        return "Vòng sáng hỗ trợ";
    }
    match meta.skill_style {
        0 | 1 if outer => "Chủ động tấn công (Ngoại công)",
        0 | 1 => "Chủ động tấn công (Nội công)",
        2 => "Chủ động hỗ trợ",
        3 => "Bị động hỗ trợ",
        _ => "Võ công môn phái",
    }
}

pub fn build_skill_tooltip_lines(
    cache: &mut SkillLevelCache,
    files: &Files,
    meta: &SkillMeta,
    cur_level: i32,
    max_level: i32,
    req_level: i32,
    hotkey: Option<&str>,
) -> Vec<(String, SkillTipTone)> {
    build_skill_tooltip_lines_with_state(cache, files, meta, cur_level, max_level, req_level, hotkey, None, None)
}

#[allow(clippy::too_many_arguments)]
pub fn build_skill_tooltip_lines_with_state(
    cache: &mut SkillLevelCache,
    files: &Files,
    meta: &SkillMeta,
    cur_level: i32,
    max_level: i32,
    req_level: i32,
    hotkey: Option<&str>,
    equipped_weapon: Option<i32>,
    on_horse: Option<bool>,
) -> Vec<(String, SkillTipTone)> {
    let mut out = Vec::new();
    let title = match hotkey {
        Some(hk) => format!("{}  [{hk}]", meta.name),
        None => meta.name.clone(),
    };
    out.push((title, SkillTipTone::Title));

    let is_basic = matches!(meta.id, 1 | 2 | 53);
    let eff_max = max_level.max(meta.max_level).max(1);
    let cur_ev = (!is_basic && cur_level > 0).then(|| cache.eval(files, meta, cur_level));
    let next_lv = (cur_level + 1).max(1);
    let next_ev = (!is_basic && cur_level < eff_max).then(|| cache.eval(files, meta, next_lv));
    let outer = is_outer_skill(meta, cur_ev.as_ref().or(next_ev.as_ref()));

    let eff_req = req_level.max(meta.req_level);
    let mut meta_parts = vec![style_label(meta, outer).to_string()];
    if eff_req > 0 {
        meta_parts.push(format!("Yêu cầu cấp {eff_req}"));
    }
    out.push((meta_parts.join(" · "), SkillTipTone::Meta));

    if !meta.desc.is_empty() {
        out.push((meta.desc.clone(), SkillTipTone::Desc));
    }

    if let Some(wp_name) = crate::hud_ui::weapon_limit_name(meta.eqt_limit) {
        let matched = equipped_weapon.map(|w| meta.check_weapon(w).is_ok());
        match matched {
            Some(true) => out.push((format!("Yêu cầu vũ khí: {wp_name} ✓"), SkillTipTone::Maxed)),
            Some(false) => out.push((
                format!("Yêu cầu vũ khí: {wp_name} (chưa trang bị)"),
                SkillTipTone::Warn,
            )),
            None => out.push((format!("Yêu cầu vũ khí: {wp_name}"), SkillTipTone::Warn)),
        }
    }

    match meta.horse_limit {
        1 => match on_horse {
            Some(true) => out.push((
                "Không thể thi triển khi đang cưỡi ngựa (bấm [M] xuống ngựa)".into(),
                SkillTipTone::Warn,
            )),
            Some(false) => out.push(("Không thể thi triển khi cưỡi ngựa ✓".into(), SkillTipTone::Maxed)),
            None => out.push(("Không thể thi triển khi đang cưỡi ngựa".into(), SkillTipTone::Warn)),
        },
        2 => match on_horse {
            Some(false) => out.push((
                "Phải cưỡi ngựa mới thi triển được (bấm [M] lên ngựa)".into(),
                SkillTipTone::Warn,
            )),
            Some(true) => out.push(("Phải cưỡi ngựa mới thi triển được ✓".into(), SkillTipTone::Maxed)),
            None => out.push(("Phải cưỡi ngựa mới thi triển được".into(), SkillTipTone::Warn)),
        },
        _ => {}
    }

    if is_basic {
        if meta.attack_radius > 0 {
            out.push((
                format!("Phạm vi hiệu quả: {}", meta.attack_radius),
                SkillTipTone::CurStat,
            ));
        }
        out.push(("Không tiêu hao nội lực".into(), SkillTipTone::CurStat));
        out.push((
            "Sát thương theo vũ khí & thuộc tính nhân vật.".into(),
            SkillTipTone::CurStat,
        ));
        return out;
    }

    if let Some(cur_ev) = &cur_ev {
        out.push((
            format!("Cấp hiện tại: {cur_level}/{eff_max}"),
            SkillTipTone::CurHeader,
        ));
        for line in format_level_stats(meta, cur_ev) {
            out.push((format!("  {line}"), SkillTipTone::CurStat));
        }
    } else {
        out.push((
            format!("Cấp hiện tại: 0/{eff_max} (Chưa cộng điểm)"),
            SkillTipTone::CurHeader,
        ));
    }

    if let Some(next_ev) = &next_ev {
        out.push((
            format!("Cấp tiếp theo (Cấp {next_lv}):"),
            SkillTipTone::NextHeader,
        ));
        for line in format_level_stats(meta, next_ev) {
            out.push((format!("  {line}"), SkillTipTone::NextStat));
        }
    } else {
        out.push((
            format!("Đã đạt cấp tối đa ({eff_max}/{eff_max})."),
            SkillTipTone::Maxed,
        ));
    }

    out
}

#[derive(Component)]
pub struct SkillTooltipPanel;

#[derive(Component)]
pub struct SkillTipLine(pub usize);

pub fn spawn_skill_tooltip(commands: &mut Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(396.0),
                top: Val::Px(54.0),
                width: Val::Px(324.0),
                max_height: Val::Px(560.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(3.0),
                padding: UiRect::all(Val::Px(10.0)),
                border: UiRect::all(Val::Px(1.5)),
                border_radius: BorderRadius::all(Val::Px(9.0)),
                overflow: Overflow::clip_y(),
                display: Display::None,
                ..default()
            },
            BackgroundColor(BG_SKILL_TOOLTIP),
            BorderColor::all(BORDER_GOLD),
            GlobalZIndex(UiLayer::TOOLTIP),
            SkillTooltipPanel,
        ))
        .with_children(|tip| {
            for i in 0..MAX_SKILL_TIP_LINES {
                tip.spawn((
                    BitmapText::label("", 12.0, TEXT_MAIN),
                    Node {
                        display: Display::None,
                        ..default()
                    },
                    SkillTipLine(i),
                ));
            }
        });
}

#[allow(clippy::too_many_arguments)]
pub fn sync_skill_tooltip(
    f: Res<Form>,
    ui_state: Res<InGameUiState>,
    dialog: Res<DialogState>,
    stats: Res<PlayerStats>,
    inv: Res<crate::inv_ui::InventoryState>,
    catalog: Res<SkillCatalog>,
    files: Res<Files>,
    ui_pointer: Res<UiPointerState>,
    layout: Res<UiLayoutMetrics>,
    mut cache: ResMut<SkillLevelCache>,
    mut last_key: Local<Option<(u16, i32, i32, i32, Option<String>, i32, bool)>>,
    mut rows: Query<(&SkillRow, &ComputedNode, &UiGlobalTransform, &mut BorderColor), Without<SkillTooltipPanel>>,
    mut tip_panel_q: Query<&mut Node, With<SkillTooltipPanel>>,
    mut lines_q: Query<
        (&SkillTipLine, &mut Node, &mut BitmapText),
        (Without<SkillTooltipPanel>, Without<SkillRow>),
    >,
) {
    let active = f.in_game
        && ui_state.skills_open
        && !dialog.open
        && !dialog.dead
        && ui_pointer.allows(UiSurfaceKind::SkillsPanel);
    let visible = stats.visible_skills();
    let phys_cursor = if active { ui_pointer.cursor_phys } else { None };

    let mut hovered_row: Option<usize> = None;
    for (row, cn, tf, mut border) in &mut rows {
        let hot = active
            && row.0 < visible.len()
            && cn.size.x > 0.0
            && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt));
        if hot {
            hovered_row = Some(row.0);
        }
        let want_border = if hot { BORDER_GOLD_HI } else { BORDER_DIM };
        if *border != BorderColor::all(want_border) {
            *border = BorderColor::all(want_border);
        }
    }

    let hovered_entry = hovered_row.and_then(|idx| visible.get(idx));
    let show_panel = hovered_entry.is_some();
    for mut node in &mut tip_panel_q {
        let want = if show_panel {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != want {
            node.display = want;
        }
        if show_panel {
            if let Some(cur) = ui_pointer.cursor_logical {
                let pos = place_tooltip_near_cursor(
                    cur,
                    Vec2::new(324.0, 260.0),
                    Vec2::new(layout.win_w, layout.win_h),
                );
                node.left = Val::Px(pos.x);
                node.top = Val::Px(pos.y);
                node.right = Val::Auto;
            }
        }
    }

    let Some(entry) = hovered_entry else {
        *last_key = None;
        return;
    };
    let Some(meta) = catalog.0.get(&entry.id) else {
        *last_key = None;
        return;
    };

    let hk = stats.hotkey_label(entry.id).map(str::to_string);
    let wp_code = inv.equipped_weapon_code();
    let key = (entry.id, entry.level, entry.max_level, entry.req_level, hk.clone(), wp_code, stats.horse);
    if last_key.as_ref() == Some(&key) {
        return;
    }
    *last_key = Some(key);

    let lines = build_skill_tooltip_lines_with_state(
        &mut cache,
        &files,
        meta,
        entry.level,
        entry.max_level,
        entry.req_level,
        hk.as_deref(),
        Some(wp_code),
        Some(stats.horse),
    );

    for (line_tag, mut node, mut text) in &mut lines_q {
        if let Some((txt, tone)) = lines.get(line_tag.0) {
            node.display = Display::Flex;
            *text = BitmapText::label(txt.clone(), tone.font_size(), tone.color()).wrapped(304.0);
        } else {
            node.display = Display::None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn client_files() -> Option<Files> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        root.is_dir().then(|| Files::scan(&root))
    }

    #[test]
    fn evaluates_all_246_client_skill_scripts_cleanly() {
        let Some(files) = client_files() else { return };
        let cat = SkillCatalog::load(&files);
        let mut cache = SkillLevelCache::default();

        let mut script_count = 0usize;
        for meta in cat.0.values() {
            if meta.lvl_set_script.is_empty() {
                continue;
            }
            script_count += 1;
            let _ = cache.eval(&files, meta, 1);
            let _ = cache.eval(&files, meta, 2);
        }
        assert!(
            script_count >= 246,
            "expected at least 246 Skills.txt scripts evaluated, got {script_count}"
        );

        for sid in [45u16, 60, 62, 63, 65, 67, 210] {
            let meta = cat.0.get(&sid).unwrap_or_else(|| panic!("missing skill {sid}"));
            let ev1 = cache.eval(&files, meta, 1);
            let lines = format_level_stats(meta, &ev1);
            assert!(!lines.is_empty(), "skill {sid} ({}) produced empty stats", meta.name);
        }
    }

    #[test]
    fn wudu_skill_tooltips_show_current_and_next_level_stats() {
        let Some(files) = client_files() else { return };
        let cat = SkillCatalog::load(&files);
        let mut cache = SkillLevelCache::default();

        // 63: Độc Sa chưởng (IsPhysical=0 in SHXT 2006 -> Nội công!) Lv.1/20 -> Lv.2
        let m63 = cat.0.get(&63).expect("skill 63");
        let lines63: Vec<String> = build_skill_tooltip_lines(&mut cache, &files, m63, 1, 20, 10, Some("F2"))
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        let joined63 = lines63.join("\n");
        assert!(joined63.contains("Độc Sa chưởng  [F2]"), "{joined63}");
        assert!(joined63.contains("Chủ động tấn công (Nội công)"), "{joined63}");
        assert!(joined63.contains("Cấp hiện tại: 1/20"), "{joined63}");
        assert!(joined63.contains("Độc sát (nội công): 2 điểm/lần"), "{joined63}");
        assert!(joined63.contains("Cấp tiếp theo (Cấp 2):"), "{joined63}");
        assert!(joined63.contains("Độc sát (nội công): 3 điểm/lần"), "{joined63}");

        // 65: Huyết Đao Độc Sát (IsPhysical=1, EqtLimit=1 Đao in SHXT 2006 -> Ngoại công!)
        let m65 = cat.0.get(&65).expect("skill 65");
        let joined65 = build_skill_tooltip_lines(&mut cache, &files, m65, 1, 20, 10, None)
            .into_iter()
            .map(|(s, _)| s)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined65.contains("Chủ động tấn công (Ngoại công)"), "{joined65}");
        assert!(joined65.contains("Sát thương vật lý (ngoại công):"), "{joined65}");
        assert!(joined65.contains("Độc sát (ngoại công):"), "{joined65}");

        // 60: Ngũ Độc đao pháp Lv.0/20 (unleveled) -> shows Lv.1 preview from SHXT 2006 wudu.lua
        let m60 = cat.0.get(&60).expect("skill 60");
        let joined60 = build_skill_tooltip_lines(&mut cache, &files, m60, 0, 20, 10, None)
            .into_iter()
            .map(|(s, _)| s)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined60.contains("Ngũ Độc đao pháp"), "{joined60}");
        assert!(joined60.contains("Cấp hiện tại: 0/20 (Chưa cộng điểm)"), "{joined60}");
        assert!(joined60.contains("Cấp tiếp theo (Cấp 1):"), "{joined60}");
        assert!(joined60.contains("+20%"), "{joined60}");
        assert!(joined60.contains("+6%"), "{joined60}");

        // 62: Ngũ Độc chưởng pháp Lv.1/20 -> shows addpoisonmagic_v (+15 điểm) from wudu_zhangfa in SHXT 2006
        let m62 = cat.0.get(&62).expect("skill 62");
        let joined62 = build_skill_tooltip_lines(&mut cache, &files, m62, 1, 20, 10, None)
            .into_iter()
            .map(|(s, _)| s)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined62.contains("Ngũ Độc chưởng pháp"), "{joined62}");
        assert!(joined62.contains("Độc sát (nội công): +15 điểm/lần"), "{joined62}");

        // 67: Cửu Thiên Cuồng Lôi uses log10(): Lv.1=-9%, Lv.2=-12% in SHXT 2006 wudu.lua
        let m67 = cat.0.get(&67).expect("skill 67");
        let joined67 = build_skill_tooltip_lines(&mut cache, &files, m67, 1, 20, 20, None)
            .into_iter()
            .map(|(s, _)| s)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined67.contains("Cửu Thiên Cuồng Lôi"), "{joined67}");
        assert!(joined67.contains("Kháng lôi: -9%"), "{joined67}");
        assert!(joined67.contains("Kháng lôi: -12%"), "{joined67}");
        assert!(joined67.contains("Thời gian duy trì:"), "{joined67}");

        // 210: Khinh Công Lv.1/1 -> maxed message + stamina cost 50 points (SHXT 2006)
        let m210 = cat.0.get(&210).expect("skill 210");
        let joined210 = build_skill_tooltip_lines(&mut cache, &files, m210, 1, 1, 1, None)
            .into_iter()
            .map(|(s, _)| s)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(joined210.contains("Khinh Công"), "{joined210}");
        assert!(joined210.contains("Tiêu hao thể lực: 50 điểm"), "{joined210}");
        assert!(joined210.contains("Đã đạt cấp tối đa (1/1)."), "{joined210}");
    }
}
