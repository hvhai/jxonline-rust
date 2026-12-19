//! JX client (Bevy). Connects to Bishop (`127.0.0.1:5622`) by default, or directly to GameServer.
//! Usage: client [data/client] [host:port]
//! Env: JX_AUTOLOGIN=acct:pass, JX_SHOT=file.png (screenshot then exit),
//! JX_WINDOW=800x600 (window instead of full screen),
//! JX_PHASE=start|server|login|select (screen to photograph).

mod audio;
mod bag_layout;
mod bitmap_font;
mod char_ui;
mod chat_ui;
mod cursor;
mod dialog_ui;
mod esc_menu;
mod team_ui;
mod files;
mod hud_ui;
mod inv_ui;
mod item_hover;
mod jx_features;
mod minimap;
mod options;
mod options_ui;
mod npcres;
mod p0_ui;
mod pathfind;
mod pregame_ui;
mod quest_ui;
mod rich_text;
mod skill_tooltip;
mod status_ui;
mod ui;
mod ui_manager;
mod vi;
mod world;

use bitmap_font::{recolor, WorldText};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

use files::Files;
use npcres::{dir8_from_screen, NpcAction, PlayerAction, PlayerRes, PLAYER_PARTS};
use pregame_ui::Notice;
use ui::{H, W};

#[derive(Resource)]
pub(crate) struct Net {
    pub(crate) tx: Sender<String>,
    rx: Mutex<Receiver<String>>,
}

#[derive(Resource, Default)]
struct Form {
    account: String,
    password: String,
    bishop_addr: String,
    phase: char_ui::LoginPhase,
    /// Message plate shown instead of the current screen.
    notice: Option<Notice>,
    in_game: bool,
    started: bool,
    mouse_armed: bool,
    spawn: Option<(i32, i32, i32)>,
    role: String,
    auto: Option<(String, String)>,
    auto_enter: bool,
    handoff_in_flight: bool,
    reauth_after_handoff_fail: bool,
    incoming_roles: Vec<char_ui::RoleEntry>,
    shot_at: Option<u32>,
    shot_taken: bool,
    frame: u32,
    /// Drop replies until this many [`SKIP_ECHO`] marks have arrived.
    skip_echoes: u32,
}

/// Marker the net thread echoes back once every command queued before it has been sent.
const SKIP_ECHO: &str = "::echo skip";

/// Ignore the replies to every command sent so far, after the player gave up on them.
fn skip_pending_replies(f: &mut Form, net: &Net) {
    let _ = net.tx.send(SKIP_ECHO.into());
    f.skip_echoes += 1;
}

/// Gateway address from the command line or the environment, if there is one.
fn given_address() -> Option<String> {
    std::env::args().nth(2).or_else(|| std::env::var("JX_SERVER_ADDR").ok())
}

pub(crate) fn launch_address_given() -> bool {
    given_address().is_some()
}

/// Entities that existed before entering the game; `return_to_login` keeps these.
#[derive(Resource, Default)]
struct PreGameEntities(HashSet<Entity>);

#[derive(Resource)]
pub(crate) struct CjkFont(pub(crate) Handle<Font>);

#[derive(Clone, Debug)]
pub(crate) struct JumpMotion {
    start: Vec2,
    end: Vec2,
    elapsed: f32,
    duration: f32,
    peak_height: f32,
}

impl JumpMotion {
    fn height(&self) -> f32 {
        let u = (self.elapsed / self.duration.max(0.01)).clamp(0.0, 1.0);
        4.0 * self.peak_height * u * (1.0 - u)
    }
}

/// The local player, in scene coordinates (x, y); screen y = y / 2.
#[derive(Component)]
pub(crate) struct Player {
    pub(crate) pos: Vec2,
    pub(crate) target: Option<Vec2>,
    path: VecDeque<Vec2>,
    path_goal: Option<Vec2>,
    path_retries: u8,
    hold_replan_cd: f32,
    last_click_cell: Option<(i32, i32)>,
    pub(crate) jump: Option<JumpMotion>,
    jump_cd: f32,
    dir: usize,
    moving: bool,
    running: bool,
    pub(crate) sitting: bool,
    anim_t: f32,
    prev_action: Option<PlayerAction>,
    pub(crate) attack_target: Option<u32>,
    pub(crate) pvp_target: Option<(u32, Vec2)>,
    pub(crate) attack_skill: u16,
    last_attack_skill: u16,
    pub(crate) talk_target: Option<u32>,
    pub(crate) pickup_target: Option<u32>,
    pub(crate) obj_target: Option<u32>,
    attack_cd: f32,
    skill_cds: HashMap<u16, f32>,
    attack_anim_t: f32,
    attack_anim_dur: f32,
    attack_anim_init: bool,
    attack_anim_action: Option<PlayerAction>,
    attack_swing_seq: u32,
    melee_combo_left: u8,
    melee_combo_timer: f32,
    melee_combo_interval: f32,
    hurt_flash_t: f32,
    stealth_t: f32,
    pending_oneshot_sfx: Option<PlayerAction>,
    hovered_npc: Option<u32>,
}

#[derive(Component)]
struct PlayerShadow;

/// Authentic VLTK 1 foot-level golden halo sprite (La Hán Trận — Vòng sáng Hoàng Kim).
pub(crate) const GOLDEN_HALO_SPR: &str = r"\spr\skill\少林\sl_07_罗汉阵.spr";

#[derive(Component)]
struct PlayerHorse;

#[derive(Component)]
struct PlayerPart(u8);

#[derive(Component)]
struct PlayerHpBg;

#[derive(Component)]
struct PlayerHpFill {
    max_w: f32,
}

#[derive(Component)]
struct PlayerNameTag;

#[derive(Component)]
pub(crate) struct NpcMark {
    pub(crate) id: u32,
    template: usize,
    pub(crate) kind: i16,
    level: i16,
    pub(crate) elite: u8,
    pub(crate) hp: i32,
    pub(crate) hp_max: i32,
    pub(crate) action: NpcAction,
    x: i32,
    y: i32,
    pub(crate) render_pos: Vec2,
    name: String,
}

#[derive(Component)]
struct GroundDropRoot;

#[derive(Component)]
struct GroundDropLabel {
    id: u32,
    is_money: bool,
    quality: u8,
}

#[derive(Clone, Debug)]
struct NetDrop {
    id: u32,
    x: i32,
    y: i32,
    is_money: bool,
    obj_idx: i32,
    quality: u8,
    name: String,
}

#[derive(Clone, Debug)]
struct NetMapObj {
    id: u32,
    x: i32,
    y: i32,
    data_id: i32,
    dir: i16,
    name: String,
}

#[derive(Component)]
struct MapObjRoot;

#[derive(Component)]
struct MapObjLabel {
    id: u32,
}

#[derive(Resource, Default)]
struct MapObjs {
    incoming: Vec<NetMapObj>,
    fresh: Option<Vec<NetMapObj>>,
    active: HashMap<u32, Entity>,
    positions: HashMap<u32, Vec2>,
    cursors: HashMap<u32, cursor::CursorMode>,
    hovered_obj: Option<u32>,
}

#[derive(Resource, Default)]
struct ObjCatalog {
    images: HashMap<i32, String>,
    heights: HashMap<i32, f32>,
    cursors: HashMap<i32, cursor::CursorMode>,
}

impl ObjCatalog {
    fn load(files: &Files) -> Self {
        let mut images = HashMap::new();
        let mut heights = HashMap::new();
        let mut cursors = HashMap::new();
        if let Some(txt) = files.text("settings/obj/ObjData.txt") {
            let mut lines = txt.lines();
            if let Some(hdr_line) = lines.next() {
                let hdr: Vec<&str> = hdr_line.trim_end_matches('\r').split('\t').map(str::trim).collect();
                let col = |name: &str| hdr.iter().position(|h| h.eq_ignore_ascii_case(name));
                let c_height = col("Height");
                let c_kind = col("Kind");
                if let (Some(c_id), Some(c_img)) = (col("DataID"), col("ImageName")) {
                    for line in lines {
                        let cols: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
                        let Ok(id) = cols.get(c_id).map(|s| s.trim()).unwrap_or("").parse::<i32>() else {
                            continue;
                        };
                        let img = cols.get(c_img).map(|s| s.trim()).unwrap_or("");
                        if !img.is_empty() {
                            images.insert(id, img.to_string());
                        }
                        if let Some(mode) = c_kind
                            .and_then(|ci| cols.get(ci))
                            .and_then(|kind| cursor::CursorMode::for_object(kind.trim()))
                        {
                            cursors.insert(id, mode);
                        }
                        if let Some(h) = c_height
                            .and_then(|ci| cols.get(ci))
                            .and_then(|s| s.trim().parse::<f32>().ok())
                            .filter(|&v| v > 0.0)
                        {
                            heights.insert(id, h);
                        }
                    }
                }
            }
        }
        info!("loaded {} ground object definitions", images.len());
        Self { images, heights, cursors }
    }
}

#[derive(Resource, Default)]
pub(crate) struct GroundLoot {
    incoming: Vec<NetDrop>,
    fresh: Option<Vec<NetDrop>>,
    active: HashMap<u32, Entity>,
    pub(crate) positions: HashMap<u32, Vec2>,
    pub(crate) meta: HashMap<u32, (bool, u8)>,
    hovered_drop: Option<u32>,
}

#[derive(Component)]
struct NpcAnim {
    id: u32,
    template: usize,
    action: NpcAction,
    status_flags: u8,
    path: String,
    cur_frame: i16,
    facing_dir: Option<usize>,
    dirs: usize,
    frame_secs: f32,
    phase: f32,
    anim_t: f32,
}

#[derive(Component)]
struct NpcLabel {
    id: u32,
}

#[derive(Component)]
struct NpcHpBg(u32);

#[derive(Component)]
struct NpcHpFill {
    id: u32,
    max_w: f32,
}

#[derive(Component)]
struct FloatingText {
    ttl: f32,
    max_ttl: f32,
}

#[derive(Resource, Default)]
struct NpcRegistry {
    active: HashMap<u32, Entity>,
}

#[derive(Clone, Debug)]
struct NetRemotePlayer {
    id: u32,
    x: i32,
    y: i32,
    level: i32,
    horse: bool,
    mstate: String,
    run_speed: i32,
    helm: Option<(u8, i32)>,
    armor: Option<(u8, i32)>,
    weapon: Option<(u8, u8, i32)>,
    name: String,
    sex: i32,
    gold: bool,
    camp: i32,
}

#[derive(Resource, Default)]
pub(crate) struct RemotePlayers {
    incoming: Vec<NetRemotePlayer>,
    fresh: Option<Vec<NetRemotePlayer>>,
    active: HashMap<u32, Entity>,
    pub(crate) names: HashMap<u32, String>,
    pub(crate) positions: HashMap<u32, Vec2>,
    pub(crate) camps: HashMap<u32, i32>,
}

#[derive(Resource, Default)]
pub(crate) struct TradeUiState {
    pub(crate) active: bool,
    pub(crate) id: u32,
    pub(crate) other: String,
    pub(crate) my_items: Vec<(u32, String)>,
    pub(crate) their_items: Vec<(u32, String)>,
    pub(crate) my_cash: i32,
    pub(crate) their_cash: i32,
    pub(crate) my_locked: bool,
    pub(crate) their_locked: bool,
    pub(crate) pending_invite: Option<(u32, String)>,
}

#[derive(Component)]
struct RemotePlayerMark {
    id: u32,
    target_pos: Vec2,
    render_pos: Vec2,
    horse: bool,
    mstate: String,
    run_speed: i32,
    helm: Option<(u8, i32)>,
    armor: Option<(u8, i32)>,
    weapon: Option<(u8, u8, i32)>,
    sex: i32,
    gold: bool,
    dir: usize,
    anim_t: f32,
    move_grace: f32,
}

#[derive(Component)]
struct RemotePlayerShadow(u32);

#[derive(Component)]
struct RemotePlayerName(u32);

#[derive(Component)]
struct RemotePlayerPart(u32, u8);

#[derive(Component)]
struct RemotePlayerAura(u32);

#[derive(Clone, Debug)]
struct NetNpc {
    id: u32,
    x: i32,
    y: i32,
    template: usize,
    cur_frame: i16,
    kind: i16,
    level: i16,
    hp: i32,
    hp_max: i32,
    action: NpcAction,
    status_flags: u8,
    name: String,
}

#[derive(Clone, Debug)]
enum CombatEvent {
    Hit { id: u32, dmg: i32 },
    Miss { id: u32 },
    Kill { id: u32, exp: i32, levels: i32 },
    PlayerHit { npc_id: u32, dmg: i32 },
    PlayerMiss { npc_id: u32 },
}

#[derive(Resource, Default)]
pub(crate) struct AnimCache {
    /// Cached GPU image handles keyed by `(lowercase vpath, frame_idx)` to avoid per-frame allocations.
    images: HashMap<(String, usize), Handle<Image>>,
}

impl AnimCache {
    pub(crate) fn get_or_insert(
        &mut self,
        images: &mut Assets<Image>,
        path: &str,
        spr: &jx_spr::Spr,
        frame: usize,
    ) -> Option<Handle<Image>> {
        let key = (files::key(path), frame);
        if let Some(h) = self.images.get(&key) {
            return Some(h.clone());
        }
        let img = files::frame_image(spr, frame)?;
        let h = images.add(img);
        self.images.insert(key, h.clone());
        Some(h)
    }
}

#[derive(Resource, Default)]
struct Sync {
    since_report: f32,
    since_move: f32,
    last_sent_moving: bool,
    last_sent_running: bool,
    last_sent_sitting: bool,
    last_npcs_pos: Vec2,
    last_npcs_rx: i32,
    last_npcs_ry: i32,
    incoming: Vec<NetNpc>,
    fresh: Option<Vec<NetNpc>>,
    incoming_skills: Vec<hud_ui::SkillEntry>,
    incoming_dlg_text: Option<String>,
    incoming_dlg_opts: Vec<String>,
    combat_events: Vec<CombatEvent>,
    pending_warp: Option<(i32, i32, i32)>,
    pending_jump_land: Option<Vec2>,
    force_stand: bool,
    /// server rejected our position; go back here
    snap: Option<Vec2>,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(args.get(1).map(String::as_str).unwrap_or("data/client"));
    let addr = given_address().unwrap_or_else(|| "127.0.0.1:5622".into());

    let files = Files::scan(&root);
    vi::load_dict(&files);
    let (cmd_tx, cmd_rx) = channel::<String>();
    let (rep_tx, rep_rx) = channel::<String>();
    let thread_addr = addr.clone();
    std::thread::spawn(move || net_thread(thread_addr, cmd_rx, rep_tx));

    let mut form = Form {
        bishop_addr: addr,
        ..default()
    };
    if let Ok(v) = std::env::var("JX_AUTOLOGIN") {
        if let Some((a, p)) = v.split_once(':') {
            form.auto = Some((a.into(), p.into()));
            form.phase = char_ui::LoginPhase::Login;
        }
    }
    match std::env::var("JX_PHASE").as_deref() {
        Ok("server") => form.phase = char_ui::LoginPhase::SelServer,
        Ok("login") => form.phase = char_ui::LoginPhase::Login,
        _ => {}
    }

    let options = options::Options::load();
    let forced_size = std::env::var("JX_WINDOW").ok().and_then(|v| options::parse_size(&v));
    let (window_mode, window_size) = options.start_window(forced_size);

    App::new()
        .add_plugins(DefaultPlugins.set(bevy::log::LogPlugin {
            // the text shaper warns once per Chinese string; it is harmless
            filter: "info,wgpu=error,naga=warn,icu_provider=off,symphonia_core=error,symphonia_bundle_mp3=error".into(),
            ..default()
        }).set(WindowPlugin {
            primary_window: Some(Window {
                title: "JX Online".into(),
                resolution: window_size.into(),
                mode: window_mode,
                resizable: true,
                ..default()
            }),
            ..default()
        }))
        .insert_resource(ClearColor(Color::BLACK))
        .insert_resource(files)
        .insert_resource(form)
        .insert_resource(options)
        .init_resource::<options::PendingSize>()
        .init_resource::<options_ui::OptionsUi>()
        .insert_resource(char_ui::CharSelectState::default())
        .insert_resource(char_ui::CharUiAssets::default())
        .init_resource::<pregame_ui::PreGame>()
        .insert_resource(Sync::default())
        .insert_resource(AnimCache::default())
        .insert_resource(NpcRegistry::default())
        .insert_resource(RemotePlayers::default())
        .init_resource::<TradeUiState>()
        .insert_resource(npcres::NpcTables::default())
        .insert_resource(PlayerRes::default())
        .insert_resource(hud_ui::SkillCatalog::default())
        .insert_resource(hud_ui::PotionCatalog::default())
        .insert_resource(jx_features::ShopCatalog::default())
        .insert_resource(jx_features::MissleCatalog::default())
        .insert_resource(jx_features::StateGraphicCatalog::default())
        .insert_resource(skill_tooltip::SkillLevelCache::default())
        .insert_resource(hud_ui::PlayerStats::default())
        .insert_resource(hud_ui::InGameUiState::default())
        .insert_resource(hud_ui::HudActions::default())
        .insert_resource(minimap::MinimapState::default())
        .insert_resource(pathfind::PathGrid::default())
        .insert_resource(inv_ui::InventoryState::default())
        .insert_resource(ObjCatalog::default())
        .insert_resource(MapObjs::default())
        .insert_resource(GroundLoot::default())
        .insert_resource(dialog_ui::DialogState::default())
        .insert_resource(esc_menu::EscMenuState::default())
        .insert_resource(team_ui::TeamState::default())
        .insert_resource(PreGameEntities::default())
        .insert_resource(quest_ui::QuestJournalState::default())
        .insert_resource(jx_features::WorldMapState::default())
        .insert_resource(jx_features::ShopState::default())
        .insert_resource(chat_ui::ChatState::default())
        .insert_resource(p0_ui::P0State::default())
        .insert_resource(p0_ui::EliteAuraAssets::default())
        .insert_resource(ui_manager::UiPointerState::default())
        .insert_resource(ui_manager::UiLayoutMetrics::default())
        .insert_resource(world::MapView::default())
        .init_resource::<bitmap_font::FontSet>()
        .insert_resource(Net { tx: cmd_tx, rx: Mutex::new(rep_rx) })
        .add_systems(Startup, setup)
        .add_systems(Startup, cursor::load)
        .add_systems(
            Last,
            (cursor::apply, cursor::hide_behind_item).before(bevy::window::CursorSystems::Update),
        )
        .add_systems(Last, inv_ui::animate_item_border_glows)
        .init_resource::<bitmap_font::WorldTextImages>()
        .add_systems(PostUpdate, bitmap_font::sync_bitmap_texts.before(bevy::ui::UiSystems::Content))
        .add_systems(PostUpdate, bitmap_font::sync_world_texts.before(bevy::camera::visibility::VisibilitySystems::CalculateBounds))
        .add_systems(PreUpdate, esc_menu::block_keys_under_esc_menu.after(bevy::input::InputSystems))
        // First, so that no system has a command waiting for an entity that this removes.
        .add_systems(
            PostUpdate,
            return_to_login
                .before(options_ui::sync_options_window)
                .before(bitmap_font::sync_bitmap_texts)
                .before(bitmap_font::sync_world_texts),
        )
        .add_systems(
            PostUpdate,
            (options_ui::sync_options_window, options_ui::sync_options_parts)
                .chain()
                .before(bevy::ui::UiSystems::Prepare)
                .before(bitmap_font::sync_bitmap_texts),
        )
        .add_systems(
            Update,
            (
                (
                    char_ui::sync_cover_bg_images,
                    options_ui::update_options,
                    options::resize_window,
                    pregame_ui::update_input,
                    network,
                    char_ui::sync_char_screen_lifecycle,
                    char_ui::update_char_select_input,
                    char_ui::animate_char_portraits,
                    char_ui::sync_char_panes,
                    char_ui::sync_char_texts,
                    pregame_ui::sync_screen,
                    pregame_ui::sync_widgets,
                    pregame_ui::hide_menu_under_options,
                )
                    .chain(),
                enter_game,
                (
                    ui_manager::resolve_ui_pointer,
                    (
                        handle_warp,
                        minimap::sync_minimap_asset,
                        pathfind::sync_path_grid,
                        dialog_ui::update_dialog_ui.run_if(resource_exists::<dialog_ui::DialogLayout>),
                        jx_features::update_shop_ui,
                        jx_features::update_world_map,
                        p0_ui::handle_p0_buttons_and_keys,
                        quest_ui::update_quest_input,
                        inv_ui::update_inventory_ui,
                        hud_ui::sync_button_states,
                        hud_ui::update_ui_input,
                        minimap::update_minimap_input,
                        chat_ui::update_chat_ui.run_if(resource_exists::<chat_ui::ChatLayout>),
                        team_ui::update_team_ui,
                        team_ui::update_team_panel,
                        esc_menu::update_esc_menu,
                        ui_manager::handle_escape_key,
                    )
                        .chain(),
                    (
                        ui_manager::enforce_window_exclusivity,
                        item_hover::release_held_item,
                        p0_ui::tick_auto_play,
                        walk,
                        send_actions,
                        audio_hotkeys,
                    )
                        .chain(),
                    (
                        p0_ui::rebuild_p0_bar,
                        p0_ui::rebuild_p0_panels,
                        p0_ui::animate_elite_auras,
                    ),
                    ui_manager::sync_responsive_dock_layout,
                    (
                        hud_ui::sync_top_and_bars,
                        hud_ui::sync_buff_hud,
                        hud_ui::sync_skill_picker,
                        hud_ui::sync_status_panel,
                        status_ui::sync_status_window,
                        hud_ui::sync_skills_panel,
                        skill_tooltip::sync_skill_tooltip,
                        inv_ui::sync_inventory_ui,
                        p0_ui::sync_storebox_grid_preview,
                        item_hover::sync_carried_item,
                        item_hover::sync_item_hover,
                    )
                        .chain(),
                    (
                        minimap::sync_minimap_ui,
                        minimap::sync_minimap_coord_ui,
                        minimap::sync_minimap_path_dots,
                        dialog_ui::sync_dialog_ui.run_if(resource_exists::<dialog_ui::DialogLayout>),
                        chat_ui::sync_chat_ui.run_if(resource_exists::<chat_ui::ChatLayout>),
                        quest_ui::sync_quest_ui,
                        esc_menu::sync_esc_menu,
                        team_ui::sync_team_ui,
                        team_ui::sync_team_panel,
                        team_ui::sync_team_hp,
                    )
                        .chain(),
                )
                    .chain(),
                (
                    jx_features::handle_horse_and_potions,
                    jx_features::tick_skill_missiles,
                    jx_features::tick_player_buff_effects,
                )
                    .chain(),
                animate_player,
                sync_player_hp_bar,
                report,
                (show_npcs, interpolate_npcs, animate_npcs, sync_map_objs, sync_ground_drops, sync_remote_players, sync_remote_player_name_colors, animate_remote_players).chain(),
                animate_floating_text,
                world::stream,
                world::animate_world_sprites,
                (autologin, shot).chain(),
            ),
        )
        .run();
}

fn setup(
    mut commands: Commands,
    f: Res<Form>,
    options: Res<options::Options>,
    mut images: ResMut<Assets<Image>>,
    mut fonts: ResMut<Assets<Font>>,
    files: Res<Files>,
) {
    commands.spawn(Camera2d);
    let (pak_n, pak_entries, pak_loose) = files.pak_summary();
    if pak_n > 0 || pak_loose > 0 {
        info!("JX_PAK_ROOT mounted: {pak_n} .pak archives ({pak_entries} unique entries) + {pak_loose} loose overlay files");
    }
    commands.insert_resource(bitmap_font::FontSet::load(&files));
    commands.insert_resource(npcres::NpcTables::load(&files));
    commands.insert_resource(PlayerRes::load(&files));
    let skill_catalog = hud_ui::SkillCatalog::load(&files);
    commands.insert_resource(skill_catalog);
    let potion_catalog = hud_ui::PotionCatalog::load(&files);
    let shop_catalog = jx_features::ShopCatalog::load(&files, &potion_catalog);
    commands.insert_resource(potion_catalog);
    commands.insert_resource(item_hover::ItemStories::load(&files));
    commands.insert_resource(shop_catalog);
    commands.insert_resource(jx_features::MissleCatalog::load(&files));
    commands.insert_resource(jx_features::StateGraphicCatalog::load(&files));
    commands.insert_resource(ObjCatalog::load(&files));
    commands.insert_resource(char_ui::CharUiAssets::load(&files, &mut images));
    let mut audio = audio::Audio::start(files.clone());
    audio.set_levels(options.music, options.sound);
    audio.play_title_music();
    audio.play_ui(audio::UiSound::PopupOutgameWnd);
    commands.insert_resource(audio);
    let cjk_font = match files.read("fonts/NotoSansSC-Regular.otf").map(Font::from_bytes) {
        Some(f) => fonts.add(f),
        None => {
            warn!("no CJK font in data/client/fonts; Vietnamese/CJK text may not render");
            Handle::default()
        }
    };
    commands.insert_resource(CjkFont(cjk_font));
    commands.insert_resource(pregame_ui::PreGame::load(&files, &f.bishop_addr));
}

fn open_connection(addr: &str) -> std::io::Result<(TcpStream, BufReader<TcpStream>)> {
    use std::net::ToSocketAddrs;
    // "localhost" may resolve to IPv6 first while the gateway listens on IPv4 only.
    let mut result = Err(std::io::ErrorKind::AddrNotAvailable.into());
    for target in addr.to_socket_addrs()? {
        result = TcpStream::connect_timeout(&target, std::time::Duration::from_secs(5));
        if result.is_ok() {
            break;
        }
    }
    let s = result?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
    let r = s.try_clone()?;
    Ok((s, BufReader::new(r)))
}

fn net_thread(addr: String, cmds: Receiver<String>, replies: Sender<String>) {
    let mut current_addr = addr;
    let mut conn: Option<(TcpStream, BufReader<TcpStream>)> = None;
    while let Ok(cmd) = cmds.recv() {
        if let Some(mark) = cmd.strip_prefix("::echo ") {
            let _ = replies.send(format!("::echo {mark}"));
            continue;
        }
        if let Some(new_addr) = cmd.strip_prefix("::connect ") {
            conn = None;
            current_addr = new_addr.trim().to_string();
            match open_connection(&current_addr) {
                Ok(c) => {
                    conn = Some(c);
                    let _ = replies.send("::connected".into());
                }
                Err(e) => {
                    let _ = replies.send(format!("fail connect {e}"));
                }
            }
            continue;
        }
        if conn.is_none() {
            match open_connection(&current_addr) {
                Ok(c) => conn = Some(c),
                Err(e) => {
                    let _ = replies.send(format!("fail connect {e}"));
                    continue;
                }
            }
        }
        let (s, r) = conn.as_mut().unwrap();
        if writeln!(s, "{cmd}").is_err() {
            conn = None;
            let _ = replies.send("fail connection lost".into());
            continue;
        }
        // skip the server banner until an ok/fail/bye line
        loop {
            let mut line = String::new();
            match r.read_line(&mut line) {
                Ok(0) | Err(_) => {
                    conn = None;
                    let _ = replies.send("fail no reply".into());
                    break;
                }
                Ok(_) => {
                    let l = line.trim();
                    let forward = l.starts_with("npc ")
                        || l.starts_with("drop ")
                        || l == "drops_end"
                        || l.starts_with("mapobj ")
                        || l == "mapobjs_end"
                        || l.starts_with("eq ")
                        || l.starts_with("bag ")
                        || l == "inv_end"
                        || l.starts_with("stat ")
                        || l.starts_with("skill ")
                        || l == "skills_end"
                        || l.starts_with("quest ")
                        || l.starts_with("note ")
                        || l == "quests_end"
                        || l.starts_with("hit ")
                        || l.starts_with("miss ")
                        || l.starts_with("kill ")
                        || l.starts_with("phit ")
                        || l.starts_with("pmiss ")
                        || l.starts_with("pdead ")
                        || l.starts_with("msg ")
                        || l.starts_with("dlg_text ")
                        || l.starts_with("dlg_opt ")
                        || l == "dlg_end"
                        || l == "dlg_close"
                        || l.starts_with("warp ")
                        || l.starts_with("shop_open ")
                        || l == "box_open"
                        || l.starts_with("box_cash ")
                        || l.starts_with("box_item ")
                        || l == "box_end"
                        || l == "datau_open"
                        || l.starts_with("datau ")
                        || l.starts_with("chat ")
                        || l.starts_with("player ")
                        || l == "players_end"
                        || l.starts_with("trade_")
                        || l.starts_with("team_")
                        || l.starts_with("lead ")
                        || l.starts_with("role ")
                        || l.starts_with("server ")
                        || l.starts_with("handoff ");
                    if forward {
                        let _ = replies.send(l.to_string());
                    } else if l == "bye" {
                        conn = None;
                        let _ = replies.send(l.to_string());
                        break;
                    } else if l.starts_with("ok") || l.starts_with("fail") {
                        let _ = replies.send(l.to_string());
                        break;
                    }
                }
            }
        }
    }
}


#[derive(bevy::ecs::system::SystemParam)]
struct NetExtras<'w> {
    remote_players: ResMut<'w, RemotePlayers>,
    trade_ui: ResMut<'w, TradeUiState>,
    audio: Res<'w, audio::Audio>,
    skill_catalog: Res<'w, hud_ui::SkillCatalog>,
    team: ResMut<'w, team_ui::TeamState>,
    pregame: ResMut<'w, pregame_ui::PreGame>,
}

fn network(
    net: Res<Net>,
    mut f: ResMut<Form>,
    mut char_ui: ResMut<char_ui::CharSelectState>,
    mut sync: ResMut<Sync>,
    mut stats: ResMut<hud_ui::PlayerStats>,
    mut inv: ResMut<inv_ui::InventoryState>,
    mut loot: ResMut<GroundLoot>,
    mut map_objs: ResMut<MapObjs>,
    mut dialog: ResMut<dialog_ui::DialogState>,
    mut quests: ResMut<quest_ui::QuestJournalState>,
    mut shop: ResMut<jx_features::ShopState>,
    mut chat: ResMut<chat_ui::ChatState>,
    mut p0: ResMut<p0_ui::P0State>,
    mut ui_state: ResMut<hud_ui::InGameUiState>,
    extras: NetExtras,
) {
    let NetExtras {
        mut remote_players,
        mut trade_ui,
        audio,
        skill_catalog,
        mut team,
        mut pregame,
    } = extras;
    let rx = net.rx.lock().unwrap();
    while let Ok(msg) = rx.try_recv() {
        if f.skip_echoes > 0 {
            if msg == SKIP_ECHO {
                f.skip_echoes -= 1;
            }
            continue;
        }
        if msg == "::connected" {
            // Other reconnects (entering a GameServer, logging out) do not wait for this.
            if f.phase == char_ui::LoginPhase::SelServer && f.notice.as_ref().is_some_and(Notice::is_connecting) {
                f.notice = None;
                f.phase = char_ui::LoginPhase::Login;
            }
            continue;
        }
        if team.handle_line(&msg) {
            if msg.starts_with("team_invited ") {
                audio.play_ui(audio::UiSound::PopupOutgameWnd);
            }
            continue;
        }
        if p0.handle_server_line(&msg) {
            if msg == "box_open" {
                ui_state.inventory_open = true;
                ui_state.skills_open = false;
            }
            continue;
        }
        if let Some(rest) = msg.strip_prefix("quest ") {
            quests.push_incoming_quest(rest);
            continue;
        }
        if let Some(rest) = msg.strip_prefix("note ") {
            quests.push_incoming_note(rest);
            continue;
        }
        if msg == "quests_end" {
            quests.commit_incoming();
            continue;
        }
        let parts: Vec<&str> = msg.split_whitespace().collect();
        if let Some(kind) = parts.first().copied().filter(|k| k.starts_with("trade_")) {
            match kind {
                "trade_request" if parts.len() >= 3 => {
                    let id = parts[1].parse::<u32>().unwrap_or(0);
                    let from = parts[2].replace('_', " ");
                    trade_ui.pending_invite = Some((id, from.clone()));
                    chat.push_sys(format!("[{from}] muốn giao dịch với bạn. Gõ /nhan để đồng ý hoặc /tu để từ chối."));
                }
                "trade_open" if parts.len() >= 3 => {
                    trade_ui.active = true;
                    trade_ui.id = parts[1].parse::<u32>().unwrap_or(0);
                    trade_ui.other = parts[2].replace('_', " ");
                    trade_ui.my_items.clear();
                    trade_ui.their_items.clear();
                    trade_ui.my_cash = 0;
                    trade_ui.their_cash = 0;
                    trade_ui.my_locked = false;
                    trade_ui.their_locked = false;
                    trade_ui.pending_invite = None;
                    chat.push_sys(format!("Mở giao dịch với [{}]. Gõ /dua [uid] [sl] để đưa đồ, /tien [số] để đưa tiền, /khoa để khóa và /huy để hủy.", trade_ui.other));
                }
                "trade_item" if parts.len() >= 6 => {
                    let side = parts[1];
                    let uid = parts[2].parse::<u32>().unwrap_or(0);
                    let count = parts[3];
                    let price = parts[4];
                    let name = parts[5..].join(" ").replace('_', " ");
                    let label = format!("{name} x{count} ({price} lượng)");
                    let list = if side == "me" { &mut trade_ui.my_items } else { &mut trade_ui.their_items };
                    if let Some(e) = list.iter_mut().find(|e| e.0 == uid) { e.1 = label; } else { list.push((uid, label)); }
                }
                "trade_item_remove" if parts.len() >= 3 => {
                    let side = parts[1];
                    let uid = parts[2].parse::<u32>().unwrap_or(0);
                    let list = if side == "me" { &mut trade_ui.my_items } else { &mut trade_ui.their_items };
                    list.retain(|e| e.0 != uid);
                }
                "trade_cash" if parts.len() >= 3 => {
                    let side = parts[1];
                    let amount = parts[2].parse::<i32>().unwrap_or(0);
                    if side == "me" { trade_ui.my_cash = amount; } else { trade_ui.their_cash = amount; }
                }
                "trade_locked" if parts.len() >= 3 => {
                    let side = parts[1];
                    let locked = parts[2] == "1";
                    if side == "me" { trade_ui.my_locked = locked; } else { trade_ui.their_locked = locked; }
                    if locked {
                        chat.push_sys(format!("[{}] đã khóa giao dịch.", if side == "me" { "Bạn" } else { &trade_ui.other }));
                    }
                }
                "trade_result" => {
                    let outcome = parts.get(1).copied().unwrap_or("");
                    let reason = parts.get(2).copied().unwrap_or("");
                    if outcome == "ok" {
                        chat.push_sys("Giao dịch thành công!");
                    } else {
                        chat.push_sys(format!("Giao dịch thất bại: {reason}"));
                    }
                }
                "trade_closed" => {
                    trade_ui.active = false;
                    trade_ui.pending_invite = None;
                    trade_ui.my_items.clear();
                    trade_ui.their_items.clear();
                    trade_ui.my_locked = false;
                    trade_ui.their_locked = false;
                }
                _ => {}
            }
            continue;
        }
        if parts.first() == Some(&"stat") {
            let first_sync = !stats.synced;
            let leveled = stats.apply_stat_line(&msg);
            if stats.hp <= 0 {
                dialog.dead = true;
                dialog.open = false;
            } else if dialog.dead {
                dialog.dead = false;
                dialog.pending_revive = false;
            }
            if first_sync || leveled {
                info!("server: {msg}");
            }
            if leveled {
                audio.play_game(audio::GameSound::LevelUp);
            }
            continue;
        }
        if parts.first() == Some(&"eq") && parts.len() >= 18 {
            if let Ok(slot) = parts[1].parse::<usize>() {
                if slot < inv_ui::EQUIP_SLOT_COUNT {
                    inv.incoming_eq[slot] = inv_ui::ClientItem::parse_fields(&parts[2..]);
                }
            }
            continue;
        }
        if parts.first() == Some(&"bag") && parts.len() >= 18 {
            if let Some(it) = inv_ui::ClientItem::parse_fields(&parts[2..]) {
                inv.incoming_bag.push(it);
            }
            continue;
        }
        if msg == "inv_end" {
            inv.equipped = std::mem::take(&mut inv.incoming_eq);
            inv.bag = std::mem::take(&mut inv.incoming_bag);
            let ranged = inv.equipped[2].as_ref().is_some_and(|it| it.detail == 1);
            let long_melee = inv.equipped[2]
                .as_ref()
                .is_some_and(|it| it.detail == 0 && matches!(it.particular, 2 | 3));
            stats.set_weapon_mode(ranged, long_melee);
            continue;
        }
        if parts.first() == Some(&"player") && parts.len() >= 18 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            let helm = (n(10) >= 0).then(|| (n(10) as u8, n(11)));
            let armor = (n(12) >= 0).then(|| (n(12) as u8, n(13)));
            let weapon = (n(14) >= 0 && n(15) >= 0).then(|| (n(14) as u8, n(15) as u8, n(16)));
            remote_players.incoming.push(NetRemotePlayer {
                id: parts[1].parse::<u32>().unwrap_or(0),
                x: n(2),
                y: n(3),
                level: n(6),
                horse: n(7) != 0,
                mstate: parts[8].to_string(),
                run_speed: n(9).max(5),
                helm,
                armor,
                weapon,
                name: parts[17].replace('_', " "),
                sex: if parts.len() >= 19 { n(18) } else { 0 },
                gold: if parts.len() >= 20 { n(19) != 0 } else { false },
                camp: if parts.len() >= 21 { n(20) } else { 0 },
            });
            continue;
        }
        if msg == "players_end" {
            let list = std::mem::take(&mut remote_players.incoming);
            remote_players.names = list.iter().map(|r| (r.id, r.name.clone())).collect();
            remote_players.camps = list.iter().map(|r| (r.id, r.camp)).collect();
            remote_players.fresh = Some(list);
            continue;
        }
        if parts.first() == Some(&"drop") && parts.len() >= 9 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            loot.incoming.push(NetDrop {
                id: n(1) as u32,
                x: n(2),
                y: n(3),
                is_money: parts[4] == "money",
                obj_idx: n(5),
                quality: n(6).clamp(0, 3) as u8,
                name: vi::item_name(&parts[8..].join(" ").replace('_', " ")),
            });
            continue;
        }
        if msg == "drops_end" {
            loot.fresh = Some(std::mem::take(&mut loot.incoming));
            continue;
        }
        if parts.first() == Some(&"mapobj") && parts.len() >= 7 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            map_objs.incoming.push(NetMapObj {
                id: n(1) as u32,
                x: n(2),
                y: n(3),
                data_id: n(4),
                dir: n(5) as i16,
                name: parts[6..].join(" ").replace('_', " "),
            });
            continue;
        }
        if msg == "mapobjs_end" {
            map_objs.fresh = Some(std::mem::take(&mut map_objs.incoming));
            continue;
        }
        if parts.first() == Some(&"skill") && parts.len() >= 5 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            let sid = n(1) as u16;
            let sstyle = skill_catalog
                .0
                .get(&sid)
                .map(|m| m.skill_style)
                .unwrap_or(0);
            sync.incoming_skills.push(hud_ui::SkillEntry {
                id: sid,
                level: n(2),
                max_level: n(3),
                req_level: n(4),
                skill_style: sstyle,
            });
            continue;
        }
        if msg == "skills_end" {
            stats.skills = std::mem::take(&mut sync.incoming_skills);
            stats.on_skills_synced();
            audio.play_game(audio::GameSound::LearnSkill);
            continue;
        }
        if let Some(rest) = msg.strip_prefix("msg ") {
            let vi_msg = vi::sys_msg(rest);
            chat.push_sys(&vi_msg);
            continue;
        }
        if let Some(rest) = msg.strip_prefix("shop_open ") {
            shop.shop_id = rest.trim().parse().unwrap_or(0);
            shop.loaded_shop_id = -1;
            if shop.qty == 0 {
                shop.qty = 1;
            }
            shop.open = true;
            dialog.open = false;
            continue;
        }
        if let Some(rest) = msg.strip_prefix("chat ") {
            let mut it = rest.splitn(3, ' ');
            let ch = it.next().unwrap_or("all");
            let sender = it.next().unwrap_or("Người chơi");
            let body = it.next().unwrap_or("");
            chat.push(ch, sender, body);
            audio.play_ui(audio::UiSound::ChatMsg);
            continue;
        }
        if let Some(rest) = msg.strip_prefix("dlg_text ") {
            sync.incoming_dlg_text = Some(vi::dialog_text(rest));
            sync.incoming_dlg_opts.clear();
            continue;
        }
        if let Some(rest) = msg.strip_prefix("dlg_opt ") {
            if let Some((_, label)) = rest.split_once(' ') {
                sync.incoming_dlg_opts.push(vi::dialog_option(label));
            }
            continue;
        }
        if msg == "dlg_end" {
            dialog.open = true;
            dialog.text = sync.incoming_dlg_text.take().unwrap_or_default();
            dialog.options = std::mem::take(&mut sync.incoming_dlg_opts);
            dialog.hovered = None;
            dialog.page_serial = dialog.page_serial.wrapping_add(1);
            continue;
        }
        if msg == "dlg_close" {
            dialog.open = false;
            dialog.options.clear();
            dialog.hovered = None;
            continue;
        }
        if parts.first() == Some(&"warp") && parts.len() >= 4 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            sync.pending_warp = Some((n(1), n(2), n(3)));
            p0.auto.anchor = Some(Vec2::new(n(2) as f32, n(3) as f32));
            p0.auto.blacklist.clear();
            p0.auto.stuck_target = None;
            continue;
        }
        if parts.first() == Some(&"hit") && parts.len() >= 3 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            sync.combat_events.push(CombatEvent::Hit {
                id: n(1) as u32,
                dmg: n(2),
            });
            continue;
        }
        if parts.first() == Some(&"miss") && parts.len() >= 2 {
            if let Ok(id) = parts[1].parse::<u32>() {
                sync.combat_events.push(CombatEvent::Miss { id });
            }
            continue;
        }
        if parts.first() == Some(&"kill") && parts.len() >= 4 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            sync.combat_events.push(CombatEvent::Kill {
                id: n(1) as u32,
                exp: n(2),
                levels: n(3),
            });
            continue;
        }
        if parts.first() == Some(&"phit") && parts.len() >= 3 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            sync.combat_events.push(CombatEvent::PlayerHit {
                npc_id: n(1) as u32,
                dmg: n(2),
            });
            continue;
        }
        if parts.first() == Some(&"pmiss") && parts.len() >= 2 {
            if let Ok(npc_id) = parts[1].parse::<u32>() {
                sync.combat_events.push(CombatEvent::PlayerMiss { npc_id });
            }
            continue;
        }
        if parts.first() == Some(&"pdead") && parts.len() >= 4 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            dialog.dead = true;
            dialog.open = false;
            dialog.pending_revive = false;
            dialog.death_lost_exp = n(1);
            dialog.death_lost_money = n(2);
            dialog.death_dropped_money = n(3);
            audio.play_player_oneshot(PlayerAction::Dead);
            continue;
        }
        if parts.first() == Some(&"role") && parts.len() >= 7 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            f.incoming_roles.push(char_ui::RoleEntry {
                name: parts[1].to_string(),
                series: n(2).clamp(0, 4) as u8,
                sex: n(3),
                level: n(4).max(1),
            });
            continue;
        }
        if parts.first() == Some(&"server") {
            continue;
        }
        if parts.first() == Some(&"handoff") && parts.len() >= 4 {
            let gs_addr = parts[1];
            let token = parts[2];
            let role_name = parts[3];
            f.handoff_in_flight = true;
            f.notice = Some(Notice::busy(format!("Đang vào trò chơi với nhân vật {role_name}...")));
            let _ = net.tx.send(format!("::connect {gs_addr}"));
            let _ = net.tx.send(format!("token {token}"));
            continue;
        }
        if msg == "bye" {
            continue;
        }
        if !msg.starts_with("ok move ")
            && !msg.starts_with("ok jump ")
            && !msg.starts_with("npc ")
            && !msg.starts_with("mapobj ")
            && msg != "mapobjs_end"
            && !msg.starts_with("ok npcs ")
            && !msg.starts_with("ok useobj")
            && !msg.starts_with("ok attack ")
            && !msg.starts_with("ok pickup ")
            && !msg.starts_with("ok equip ")
            && !msg.starts_with("ok unequip ")
            && !msg.starts_with("ok dropitem ")
            && !msg.starts_with("ok usepotion ")
            && !msg.starts_with("ok useitem ")
            && !msg.starts_with("ok bindpotion ")
            && !msg.starts_with("ok box_")
            && !msg.starts_with("ok datau_")
            && !msg.starts_with("ok use_portal")
            && !msg.starts_with("ok buy_portal")
            && !msg.starts_with("ok cast ")
            && msg != "ok inv"
            && msg != "ok quests"
        {
            info!("server: {msg}");
        }
        if parts.first() == Some(&"npc") && parts.len() >= 11 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            let (status_flags, name_start) = if parts.len() >= 12 {
                if let Ok(flags) = parts[11].parse::<u8>() {
                    (flags, 12)
                } else {
                    (0, 11)
                }
            } else {
                (0, 11)
            };
            sync.incoming.push(NetNpc {
                id: n(1) as u32,
                x: n(2),
                y: n(3),
                template: n(4) as usize,
                cur_frame: n(5) as i16,
                kind: n(6) as i16,
                level: n(7) as i16,
                hp: n(8),
                hp_max: n(9).max(1),
                action: NpcAction::parse(parts[10]),
                status_flags,
                name: vi::npc_name(&parts[name_start..].join(" ").replace('_', " ")),
            });
        } else if parts.len() == 3 && parts[..2] == ["ok", "npcs"] {
            sync.fresh = Some(std::mem::take(&mut sync.incoming));
        } else if parts.len() == 2 && parts[..2] == ["ok", "skills"] {
            stats.skills = std::mem::take(&mut sync.incoming_skills);
            stats.on_skills_synced();
        } else if parts.len() == 3 && parts[..2] == ["ok", "addskill"] {
            stats.skills = std::mem::take(&mut sync.incoming_skills);
            stats.on_skills_synced();
            audio.play_game(audio::GameSound::LearnSkill);
        } else if parts.len() >= 2 && parts[..2] == ["ok", "pickup"] {
            audio.play_ui(audio::UiSound::PickPutItem);
        } else if (parts.len() == 3 && parts[..2] == ["ok", "usepotion"] && parts[2] != "0")
            || (parts.len() == 3 && parts[..2] == ["ok", "useitem"])
        {
            audio.play_game(audio::GameSound::UseItem);
            sync.force_stand = true;
        } else if (parts.len() == 3 && parts[..2] == ["ok", "bindpotion"])
            || (parts.len() >= 3 && parts[..2] == ["ok", "buy"] && parts[2] != "fail")
        {
            audio.play_ui(audio::UiSound::PickPutItem);
        } else if parts.len() >= 2
            && matches!(
                parts[..2],
                ["ok", "addexp"]
                    | ["ok", "addstat"]
                    | ["ok", "stats"]
                    | ["ok", "talk"]
                    | ["ok", "choose"]
                    | ["ok", "attack"]
                    | ["ok", "inv"]
                    | ["ok", "quests"]
                    | ["ok", "equip"]
                    | ["ok", "unequip"]
                    | ["ok", "dropitem"]
                    | ["ok", "revive"]
                    | ["ok", "cast"]
                    | ["ok", "box_open"]
                    | ["ok", "box_close"]
                    | ["ok", "box_put"]
                    | ["ok", "box_take"]
                    | ["ok", "box_move"]
                    | ["ok", "box_equip"]
                    | ["ok", "bag_move"]
                    | ["ok", "bag_split"]
                    | ["ok", "sell"]
                    | ["ok", "sell_white"]
                    | ["ok", "box_split"]
                    | ["ok", "box_deposit"]
                    | ["ok", "box_withdraw"]
                    | ["ok", "shop_close"]
                    | ["ok", "dialog_close"]
                    | ["ok", "ktc_open"]
                    | ["ok", "use_portal"]
                    | ["ok", "buy_portal"]
                    | ["ok", "datau_open"]
                    | ["ok", "datau_accept"]
                    | ["ok", "datau_complete"]
                    | ["ok", "datau_reward"]
                    | ["ok", "datau_cancel"]
                    | ["ok", "say"]
            )
        {
            if parts[..2] == ["ok", "revive"] {
                dialog.dead = false;
                dialog.pending_revive = false;
            }
            // The item that made room goes to the mouse, as `KItemList::ExchangeItem` does.
            let room = match parts[1] {
                "bag_move" | "box_put" => Some(inv_ui::HeldOrigin::Bag),
                "box_move" | "box_take" => Some(inv_ui::HeldOrigin::StoreBox),
                _ => None,
            };
            let other = parts.get(3).and_then(|uid| uid.parse().ok());
            if let (Some(origin), Some(uid), None) = (room, other, inv.held) {
                inv.held = Some(inv_ui::HeldItem { origin, uid });
            }
            // already reflected in preceding lines
        } else if parts.len() == 4 && parts[..2] == ["fail", "blocked"] {
            sync.snap = Some(Vec2::new(parts[2].parse().unwrap_or(0.0), parts[3].parse().unwrap_or(0.0)));
        } else if parts.len() == 4 && parts[..2] == ["ok", "move"] {
            sync.snap = None;
        } else if parts.len() == 4 && parts[..2] == ["ok", "jump"] {
            sync.pending_jump_land = Some(Vec2::new(
                parts[2].parse().unwrap_or(0.0),
                parts[3].parse().unwrap_or(0.0),
            ));
            sync.snap = None;
        } else if parts.len() >= 4 && parts[..2] == ["ok", "login"] && !f.in_game {
            char_ui.roles = std::mem::take(&mut f.incoming_roles);
            char_ui.clamp_selected();
            char_ui.busy = false;
            char_ui.input_cooldown = 3;
            char_ui.slot_click_anim = [None; jx_role::MAX_ROLES_PER_ACCOUNT];
            char_ui.last_voice_key = None;
            let reauth = std::mem::take(&mut f.reauth_after_handoff_fail);
            if std::env::var_os("JX_AUTOLOGIN").is_none() {
                pregame.save_choice(&f.account);
            }
            if reauth {
                // The notice still says why the game could not be entered.
                f.phase = char_ui::LoginPhase::CharSelect;
            } else if f.auto_enter {
                if let Some(first) = char_ui.roles.first().cloned() {
                    f.notice = Some(Notice::busy(format!("Tự động vào nhân vật {}...", first.name)));
                    char_ui.busy = true;
                    let _ = net.tx.send(format!("select {}", first.name));
                } else {
                    let rname = char_ui::default_role_name(&f.account);
                    f.notice = Some(Notice::busy(format!("Tự động tạo nhân vật {rname}...")));
                    char_ui.busy = true;
                    let _ = net.tx.send(format!("create {rname} 1 0 53"));
                }
            } else {
                if char_ui.roles.is_empty() {
                    char_ui.set_status("Tài khoản chưa có nhân vật, hãy bấm \"Tạo nhân vật\"!", false);
                } else {
                    char_ui.status.clear();
                }
                f.notice = None;
                f.phase = char_ui::LoginPhase::CharSelect;
            }
        } else if parts.len() >= 3 && parts[..2] == ["ok", "roles"] && !f.in_game {
            char_ui.roles = std::mem::take(&mut f.incoming_roles);
            char_ui.clamp_selected();
            char_ui.busy = false;
        } else if parts.len() >= 3 && parts[..2] == ["ok", "create"] && !f.in_game {
            let created_name = parts[2].to_string();
            char_ui.roles = std::mem::take(&mut f.incoming_roles);
            if let Some(pos) = char_ui.roles.iter().position(|r| r.name == created_name) {
                char_ui.selected = pos;
            } else {
                char_ui.clamp_selected();
            }
            char_ui.new_name.clear();
            if f.auto_enter {
                char_ui.busy = true;
                let _ = net.tx.send(format!("select {created_name}"));
            } else {
                char_ui.busy = false;
                char_ui.input_cooldown = 3;
                char_ui.slot_click_anim = [None; jx_role::MAX_ROLES_PER_ACCOUNT];
                char_ui.set_status(format!("Đã tạo nhân vật {created_name}!"), false);
                f.notice = None;
                f.phase = char_ui::LoginPhase::CharSelect;
            }
        } else if parts.len() >= 3 && parts[..2] == ["ok", "delete"] && !f.in_game {
            let del_name = parts[2];
            char_ui.roles = std::mem::take(&mut f.incoming_roles);
            char_ui.clamp_selected();
            char_ui.busy = false;
            char_ui.set_status(format!("Đã xóa nhân vật {del_name}."), false);
            f.notice = None;
        } else if parts.len() >= 3 && parts[..2] == ["ok", "select"] && !f.in_game {
            // Handoff line already triggered ::connect + token
        } else if parts.first() == Some(&"ok") && parts.len() <= 2 && !f.in_game {
            // Direct GameServer login compatibility
            let mut role = f.account.clone();
            if let Some(c) = role.get_mut(0..1) {
                c.make_ascii_uppercase();
            }
            f.notice = Some(Notice::busy(format!("Đang vào trò chơi với nhân vật {role}...")));
            let _ = net.tx.send(format!("enter {role}"));
        } else if parts.first() == Some(&"ok") && parts.len() >= 5 {
            let n = |i: usize| parts[i].parse::<i32>().unwrap_or(0);
            f.handoff_in_flight = false;
            f.reauth_after_handoff_fail = false;
            f.role = parts[1].to_string();
            f.spawn = Some((n(2), n(3), n(4)));
            f.phase = char_ui::LoginPhase::InGame;
            f.in_game = true;
            char_ui.busy = false;
            let _ = net.tx.send("stats".into());
            let _ = net.tx.send("skills".into());
            let _ = net.tx.send("inv".into());
            let _ = net.tx.send("quests".into());
        } else if f.in_game {
            let hint = match msg.as_str() {
                "fail cannot_upgrade_basic" => "Đánh thường không thể cộng điểm nâng cấp!",
                "fail not_learned" => "Chưa học võ công này, đạt cấp 10 hãy tìm đệ tử môn phái để nhập phái học!",
                "fail req_level" => "Cấp độ nhân vật chưa đủ để sử dụng hoặc nâng cấp!",
                "fail req_sex" => "Giới tính nhân vật không phù hợp để mặc trang bị này!",
                "fail wrong_slot" => "Loại trang bị không khớp với ô đã chọn!",
                "fail is_medicine" => "Dược phẩm không thể mặc lên ô trang bị!",
                "fail not_equip" => "Vật phẩm này không thể trang bị!",
                "fail not_consumable" => "Vật phẩm này không thể sử dụng trực tiếp!",
                "fail box_full" => "Rương chứa đồ không đủ chỗ trống!",
                "fail no_skill_point" => "Không đủ điểm kỹ năng!",
                "fail max_level" => "Kỹ năng này đã đạt cấp tối đa!",
                "fail no_mana" => "Không đủ nội lực!",
                "fail too_far" => "Khoảng cách quá xa, hãy tiến lại gần hơn!",
                "fail safe_zone" => "Khu vực an toàn trong thành không thể chiến đấu!",
                "fail skill_not_learned" => "Chưa học võ công này!",
                // The server says why in a message of its own.
                "fail no_team" | "fail no_faction" | "fail channel_closed" | "fail no_space" | "fail bag_no_space"
                | "fail box_no_space" => "",
                "fail wrong_weapon" | "fail horse_limit" | "fail no_horse" | "fail aura_skill" => "",
                "fail not_attack_skill" => "Khinh công không dùng để tấn công — hãy nhấn Chuột phải hoặc Space để nhảy!",
                "fail bag_full" => "Hành trang đã đầy (30/30), hãy vứt bớt vật phẩm!",
                "fail no_drop" => "Vật phẩm trên đất không còn tồn tại!",
                "fail player_dead" => "Bạn đang trọng thương — hãy bấm Về thành dưỡng sức!",
                "fail role_locked" => "Nhân vật đang đăng nhập ở máy chủ khác hoặc chưa lưu xong!",
                "fail role_taken" => "Tên nhân vật đã thuộc tài khoản khác!",
                "fail role_limit" => "Tài khoản đã đạt tối đa 3 nhân vật!",
                _ => msg.as_str(),
            };
            if !hint.is_empty() {
                chat.push_sys(hint);
            }
        } else {
            f.incoming_roles.clear();
            f.auto_enter = false;
            let err_vi = match msg.as_str() {
                "fail password" => "Sai mật khẩu!".to_string(),
                "fail invalid_account" => "Tên tài khoản không hợp lệ!".to_string(),
                "fail invalid_role" => "Tên nhân vật không hợp lệ (1-20 ký tự, không khoảng trắng)!".to_string(),
                "fail invalid_series" => "Ngũ hành không hợp lệ!".to_string(),
                "fail invalid_sex" => "Giới tính không hợp lệ!".to_string(),
                "fail role_locked" => "Nhân vật đang đăng nhập ở máy chủ khác hoặc chưa mở khóa!".to_string(),
                "fail role_taken" => "Tên nhân vật đã thuộc tài khoản khác!".to_string(),
                "fail role_exists" => "Tên nhân vật đã tồn tại!".to_string(),
                "fail role_limit" => "Tài khoản đã đạt tối đa 3 nhân vật!".to_string(),
                "fail not_found" => "Không tìm thấy nhân vật!".to_string(),
                "fail no_gameserver" => "Chưa có GameServer nào kết nối với Bishop!".to_string(),
                "fail gs_full" => "Tất cả GameServer đã đầy!".to_string(),
                "fail gs_timeout" | "fail gs_disconnected" => "GameServer không phản hồi, vui lòng thử lại!".to_string(),
                "fail invalid_token" => "Vé đăng nhập không hợp lệ hoặc đã hết hạn!".to_string(),
                "fail goddess_offline" => "Dịch vụ lưu nhân vật (Goddess) đang ngoại tuyến!".to_string(),
                _ => vi::login_status(&msg),
            };
            char_ui.busy = false;
            if f.handoff_in_flight {
                // The gateway session ended with the handoff; open it again behind the notice.
                f.handoff_in_flight = false;
                f.reauth_after_handoff_fail = true;
                f.phase = char_ui::LoginPhase::CharSelect;
                f.notice = Some(Notice::back(err_vi, f.phase));
                skip_pending_replies(&mut f, &net);
                let _ = net.tx.send(format!("::connect {}", f.bishop_addr));
                let _ = net.tx.send(format!("login {} {}", f.account, f.password));
            } else if matches!(f.phase, char_ui::LoginPhase::NativePlace | char_ui::LoginPhase::CharCreate) {
                char_ui.set_status(err_vi, true);
            } else {
                f.notice = Some(Notice::back(err_vi, pregame_ui::screen_after_error(f.phase, &msg)));
            }
        }
    }
}

/// Start streaming the spawn map.
fn enter_game(
    mut commands: Commands,
    mut f: ResMut<Form>,
    mut sync: ResMut<Sync>,
    mut cam: Query<&mut Transform, With<Camera2d>>,
    win: Query<&Window>,
    files: Res<Files>,
    mut view: ResMut<world::MapView>,
    mut images: ResMut<Assets<Image>>,
    mut audio: ResMut<audio::Audio>,
    mut ui_state: ResMut<hud_ui::InGameUiState>,
    mut wm: ResMut<jx_features::WorldMapState>,
    _potions: Res<hud_ui::PotionCatalog>,
    (all_entities, mut pregame): (Query<Entity>, ResMut<PreGameEntities>),
) {
    if !f.in_game || f.started {
        return;
    }
    f.started = true;
    pregame.0 = all_entities.iter().collect();
    sync.since_report = 10.0;
    sync.since_move = 0.25;
    let Some((wid, x, y)) = f.spawn else { return };
    audio.play_ui(audio::UiSound::WndOpenClose);
    audio.play_map_music(wid);
    let cam_x = x as f32;
    let cam_y = -(y as f32) / 2.0;
    if let Ok(mut t) = cam.single_mut() {
        t.translation = Vec3::new(cam_x, cam_y, 0.0);
    }
    view.dir = world::map_dir(&files, wid);
    if view.dir.is_none() {
        warn!("no map directory for world {wid}");
    }
    let (win_w, win_h) = win.iter().next().map(|w| (w.width(), w.height())).unwrap_or((W, H));
    world::prime_viewport(&mut commands, &files, &mut images, &mut view, cam_x, cam_y, win_w, win_h);
    ui_state.map_name = view
        .dir
        .as_ref()
        .and_then(|d| d.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    ui_state.player_coords = (x, y);
    let open_panels = std::env::var_os("JX_OPEN_PANELS").is_some();
    let open_inv = std::env::var_os("JX_OPEN_INV").is_some();
    let show_tip = std::env::var_os("JX_SHOW_TIP").is_some();
    hud_ui::spawn_in_game_ui(
        &mut commands,
        &files,
        &mut images,
        &f.role,
        open_panels,
        &mut ui_state,
    );
    if open_inv {
        ui_state.status_open = true;
        ui_state.inventory_open = true;
    } else if show_tip {
        ui_state.inventory_open = true;
    }
    inv_ui::spawn_inventory_panel(&mut commands, &files, &mut images, open_inv || show_tip);
    item_hover::spawn_item_hover(&mut commands);
    skill_tooltip::spawn_skill_tooltip(&mut commands);
    minimap::spawn_minimap_ui(&mut commands, &files, &mut images);
    dialog_ui::spawn_dialog_ui(&mut commands, &files, &mut images);
    quest_ui::spawn_quest_panel(&mut commands);
    jx_features::spawn_world_map_ui(&mut commands, &files, &mut images, &mut wm);
    jx_features::spawn_shop_ui(&mut commands, &files, &mut images);
    chat_ui::spawn_chat_ui(&mut commands, &files, &mut images);
    esc_menu::spawn_esc_menu(&mut commands, &files, &mut images);
    team_ui::spawn_team_ui(&mut commands);
    team_ui::spawn_team_panel(&mut commands, &files, &mut images);
    team_ui::spawn_team_hp(&mut commands);
    wm.current_world = wid;
    commands.spawn((
        Sprite::from_color(Color::srgba(0.98, 0.80, 0.25, 0.45), Vec2::new(42.0, 22.0)),
        Transform::from_xyz(x as f32, -(y as f32) / 2.0 - 6.0, world::depth(y as f32 / 2.0) - 0.0002),
        Visibility::Hidden,
        jx_features::HorseAura,
    ));
    commands
        .spawn((
            Transform::from_xyz(x as f32, -(y as f32) / 2.0, world::depth(y as f32 / 2.0) + 0.0001),
            Visibility::Visible,
            Player {
                pos: Vec2::new(x as f32, y as f32),
                target: std::env::var_os("JX_MOVE_TEST").map(|_| Vec2::new(x as f32 + 320.0, y as f32 + 240.0)),
                path: VecDeque::new(),
                path_goal: None,
                path_retries: 0,
                hold_replan_cd: 0.0,
                last_click_cell: None,
                jump: None,
                jump_cd: 0.0,
                dir: 0,
                moving: false,
                running: true,
                sitting: false,
                anim_t: 0.0,
                prev_action: None,
                attack_target: None,
                pvp_target: None,
                attack_skill: 53,
                last_attack_skill: 53,
                talk_target: None,
                pickup_target: None,
                obj_target: None,
                attack_cd: 0.0,
                skill_cds: HashMap::new(),
                attack_anim_t: 0.0,
                attack_anim_dur: 1.0,
                attack_anim_init: false,
                attack_anim_action: None,
                attack_swing_seq: 0,
                melee_combo_left: 0,
                melee_combo_timer: 0.0,
                melee_combo_interval: 0.2,
                hurt_flash_t: 0.0,
                stealth_t: 0.0,
                pending_oneshot_sfx: None,
                hovered_npc: None,
            },
        ))
        .with_children(|parent| {
            parent.spawn((
                Sprite::default(),
                bevy::sprite::Anchor::TOP_LEFT,
                Transform::default(),
                Visibility::Hidden,
                PlayerShadow,
            ));
            parent.spawn((
                Sprite::default(),
                bevy::sprite::Anchor::TOP_LEFT,
                Transform::default(),
                Visibility::Hidden,
                PlayerHorse,
            ));
            for part_id in PLAYER_PARTS {
                parent.spawn((
                    Sprite::default(),
                    bevy::sprite::Anchor::TOP_LEFT,
                    Transform::default(),
                    Visibility::Hidden,
                    PlayerPart(part_id),
                ));
            }
            parent.spawn((
                Sprite::from_color(Color::srgba(0.05, 0.05, 0.05, 0.85), Vec2::new(44.0, 5.0)),
                bevy::sprite::Anchor::CENTER,
                Transform::from_xyz(0.0, 71.0, 148.0),
                PlayerHpBg,
            ));
            parent.spawn((
                Sprite::from_color(Color::srgb(0.22, 0.84, 0.34), Vec2::new(42.0, 3.0)),
                bevy::sprite::Anchor::CENTER_LEFT,
                Transform::from_xyz(-21.0, 71.0, 149.0),
                PlayerHpFill { max_w: 42.0 },
            ));
            parent.spawn((
                WorldText::new(f.role.clone(), 12, hud_ui::camp_name_color(0)),
                bevy::sprite::Anchor::CENTER,
                Transform::from_xyz(0.0, 82.0, 150.0),
                PlayerNameTag,
            ));
        });
}

#[derive(bevy::ecs::system::SystemParam)]
struct WarpQueries<'w, 's> {
    win: Query<'w, 's, &'static Window>,
    npcs_q: Query<'w, 's, Entity, (With<NpcMark>, Without<GroundDropRoot>, Without<MapObjRoot>)>,
    drops_q: Query<'w, 's, Entity, (With<GroundDropRoot>, Without<NpcMark>, Without<MapObjRoot>)>,
    objs_q: Query<'w, 's, Entity, (With<MapObjRoot>, Without<NpcMark>, Without<GroundDropRoot>)>,
    player: Query<'w, 's, (&'static mut Player, &'static mut Transform), (Without<Camera2d>, Without<NpcMark>, Without<GroundDropRoot>, Without<MapObjRoot>)>,
    cam: Query<'w, 's, &'static mut Transform, (With<Camera2d>, Without<Player>, Without<NpcMark>, Without<GroundDropRoot>, Without<MapObjRoot>)>,
}

fn handle_warp(
    mut commands: Commands,
    net: Res<Net>,
    mut sync: ResMut<Sync>,
    mut f: ResMut<Form>,
    files: Res<Files>,
    mut view: ResMut<world::MapView>,
    mut images: ResMut<Assets<Image>>,
    mut audio: ResMut<audio::Audio>,
    mut registry: ResMut<NpcRegistry>,
    mut loot: ResMut<GroundLoot>,
    mut map_objs: ResMut<MapObjs>,
    mut minimap_state: ResMut<minimap::MinimapState>,
    mut q: WarpQueries,
) {
    let Some((wid, x, y)) = sync.pending_warp.take() else { return };
    if !f.in_game {
        return;
    }
    let world_changed = f.spawn.map(|s| s.0) != Some(wid);
    f.spawn = Some((wid, x, y));
    let new_pos = Vec2::new(x as f32, y as f32);
    let cam_x = x as f32;
    let cam_y = -(y as f32) / 2.0;
    if let Ok((mut p, mut pt)) = q.player.single_mut() {
        let prev_pos = p.pos;
        let old_goal = p.path_goal;
        p.pos = new_pos;
        p.target = None;
        p.path.clear();
        p.path_goal = None;
        p.last_click_cell = None;
        p.jump = None;
        p.attack_target = None;
        p.talk_target = None;
        p.pickup_target = None;
        p.obj_target = None;
        p.moving = false;
        p.sitting = false;
        if !world_changed && (new_pos - prev_pos).length() <= 512.0 {
            if let Some(goal) = old_goal {
                minimap_state.pending_move_target = Some(goal);
            }
        }
        pt.translation = Vec3::new(cam_x, cam_y, world::depth(-cam_y) + 0.0001);
    }
    if let Ok(mut ct) = q.cam.single_mut() {
        ct.translation.x = cam_x;
        ct.translation.y = cam_y;
    }
    if world_changed {
        for e in &q.npcs_q {
            commands.entity(e).despawn();
        }
        registry.active.clear();
        for e in &q.drops_q {
            commands.entity(e).despawn();
        }
        loot.active.clear();
        loot.positions.clear();
        loot.hovered_drop = None;
        loot.fresh = None;
        loot.incoming.clear();
        for e in &q.objs_q {
            commands.entity(e).despawn();
        }
        map_objs.active.clear();
        map_objs.positions.clear();
        map_objs.cursors.clear();
        map_objs.hovered_obj = None;
        map_objs.fresh = None;
        map_objs.incoming.clear();
        view.reset_for_warp(&mut commands);
        view.dir = world::map_dir(&files, wid);
        let (win_w, win_h) = q.win.iter().next().map(|w| (w.width(), w.height())).unwrap_or((W, H));
        world::prime_viewport(&mut commands, &files, &mut images, &mut view, cam_x, cam_y, win_w, win_h);
        audio.play_map_music(wid);
        let _ = net.tx.send("quests".into());
    }
    sync.last_npcs_rx = 0;
    sync.since_report = 10.0;
}

fn send_actions(
    f: Res<Form>,
    stats: Res<hud_ui::PlayerStats>,
    catalog: Res<hud_ui::SkillCatalog>,
    mut actions: ResMut<hud_ui::HudActions>,
    mut inv: ResMut<inv_ui::InventoryState>,
    mut dialog: ResMut<dialog_ui::DialogState>,
    net: Res<Net>,
    mut synced_aura: Local<Option<u16>>,
) {
    let _ = actions.pending_aura_skill.take();
    if !f.in_game {
        *synced_aura = None;
        return;
    }
    if stats.hp <= 0 {
        *synced_aura = None;
    } else {
        let want_aura = stats.right_skill.filter(|sid| {
            catalog.0.get(sid).is_some_and(|m| m.is_aura)
                && stats.skills.iter().any(|s| s.id == *sid && s.level >= 1)
        });
        if want_aura != *synced_aura {
            *synced_aura = want_aura;
            let _ = net.tx.send(format!("aura {}", want_aura.unwrap_or(0)));
        }
    }
    if let Some(stat) = actions.add_stat.take() {
        let _ = net.tx.send(format!("addstat {stat} 1"));
    }
    if let Some(sid) = actions.add_skill.take() {
        let _ = net.tx.send(format!("addskill {sid}"));
    }
    if let Some(amt) = actions.add_exp.take() {
        let _ = net.tx.send(format!("addexp {amt}"));
    }
    if let Some((uid, slot)) = inv.pending_equip.take() {
        match slot {
            Some(s) => {
                let _ = net.tx.send(format!("equip {uid} {s}"));
            }
            None => {
                let _ = net.tx.send(format!("equip {uid}"));
            }
        }
    }
    if let Some((uid, slot)) = inv.pending_box_equip.take() {
        match slot {
            Some(s) => {
                let _ = net.tx.send(format!("box_equip {uid} {s}"));
            }
            None => {
                let _ = net.tx.send(format!("box_equip {uid}"));
            }
        }
    }
    if let Some(slot) = inv.pending_unequip.take() {
        let _ = net.tx.send(format!("unequip {slot}"));
    }
    if let Some(uid) = inv.pending_drop.take() {
        let _ = net.tx.send(format!("dropitem {uid}"));
    }
    if let Some(uid) = inv.pending_sell.take() {
        let _ = net.tx.send(format!("sell {uid}"));
    }
    if let Some(uid) = inv.pending_use_item.take() {
        let _ = net.tx.send(format!("useitem {uid}"));
    }
    if let Some((uid, tab, gx, gy)) = inv.pending_bag_move.take() {
        let _ = net.tx.send(format!("bag_move {uid} {tab} {gx} {gy}"));
    }
    if let Some((uid, pos)) = inv.pending_box_put.take() {
        match pos {
            Some((tab, gx, gy)) => {
                let _ = net.tx.send(format!("box_put {uid} {tab} {gx} {gy}"));
            }
            None => {
                let _ = net.tx.send(format!("box_put {uid}"));
            }
        }
    }
    if let Some((uid, pos)) = inv.pending_box_take.take() {
        match pos {
            Some((tab, gx, gy)) => {
                let _ = net.tx.send(format!("box_take {uid} {tab} {gx} {gy}"));
            }
            None => {
                let _ = net.tx.send(format!("box_take {uid}"));
            }
        }
    }
    if let Some((slot, genre, detail, level)) = inv.pending_bind_potion.take() {
        let _ = net.tx.send(format!("bindpotion {slot} {detail} {level} {genre}"));
    }
    if let Some(idx) = dialog.pending_choose.take() {
        let _ = net.tx.send(format!("choose {idx}"));
    }
    if std::mem::take(&mut dialog.pending_close) {
        let _ = net.tx.send("dialog_close".into());
    }
    if std::mem::take(&mut dialog.pending_revive) {
        let _ = net.tx.send("revive".into());
    }
}

fn audio_hotkeys(
    f: Res<Form>,
    keys: Res<ButtonInput<KeyCode>>,
    minimap: Res<minimap::MinimapState>,
    chat: Res<chat_ui::ChatState>,
    p0: Res<p0_ui::P0State>,
    mut audio: ResMut<audio::Audio>,
) {
    if !f.in_game {
        return;
    }
    let allow_keys = !chat.typing && !minimap.blocks_keyboard() && !p0.blocks_keyboard();
    if allow_keys && keys.just_pressed(KeyCode::KeyM) {
        audio.toggle_mute();
    }
    if allow_keys && (keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract)) {
        audio.adjust_volume(-0.1);
    }
    if allow_keys && (keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd)) {
        audio.adjust_volume(0.1);
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct NavParams<'w> {
    minimap_state: ResMut<'w, minimap::MinimapState>,
    path_grid: ResMut<'w, pathfind::PathGrid>,
    dialog: Res<'w, dialog_ui::DialogState>,
    loot: ResMut<'w, GroundLoot>,
    map_objs: ResMut<'w, MapObjs>,
    chat: ResMut<'w, chat_ui::ChatState>,
    p0: Res<'w, p0_ui::P0State>,
    shop: Res<'w, jx_features::ShopState>,
    catalog: Res<'w, hud_ui::SkillCatalog>,
    inv: Res<'w, inv_ui::InventoryState>,
    remote: Res<'w, RemotePlayers>,
    team: ResMut<'w, team_ui::TeamState>,
    cursor: ResMut<'w, cursor::GameCursor>,
}

fn resolve_hud_coord_target(
    hx: i32,
    hy: i32,
    path_grid: &pathfind::PathGrid,
    view: &world::MapView,
) -> Vec2 {
    let center = Vec2::new(hx as f32 * 256.0 + 128.0, hy as f32 * 512.0 + 256.0);
    let min_gx = (hx * 256).div_euclid(32);
    let max_gx = (hx * 256 + 255).div_euclid(32);
    let min_gy = (hy * 512).div_euclid(32);
    let max_gy = (hy * 512 + 511).div_euclid(32);
    let mut best: Option<(f32, Vec2)> = None;
    for gx in min_gx..=max_gx {
        for gy in min_gy..=max_gy {
            if !path_grid.map.is_walkable_cell(gx, gy, Some(&view.obstacles)) {
                continue;
            }
            let pt = path_grid.map.cell_anchor((gx, gy), Some(&view.obstacles));
            if (pt.x.floor() as i32).div_euclid(256) != hx
                || (pt.y.floor() as i32).div_euclid(512) != hy
            {
                continue;
            }
            let dist2 = pt.distance_squared(center);
            if best.is_none_or(|(bd, _)| dist2 < bd) {
                best = Some((dist2, pt));
            }
        }
    }
    best.map(|(_, pt)| pt).unwrap_or(center)
}

fn plan_path_to(
    p: &mut Player,
    goal: Vec2,
    path_grid: &pathfind::PathGrid,
    view: &world::MapView,
    chat: &mut chat_ui::ChatState,
    notify_on_fail: bool,
) -> bool {
    let dist = p.pos.distance(goal);
    // Keep local main-map clicks/holds snappy (<1ms) even on disconnected/blocked cliffs;
    // allow larger A* budget for long-distance minimap clicks.
    let budget = if dist > 1200.0 { 35_000 } else { 4_000 };
    if let Some(pts) = path_grid
        .map
        .find_path_with_budget(p.pos, goal, Some(&view.obstacles), budget)
    {
        p.path = VecDeque::from(pts);
        p.path_goal = p.path.back().copied();
        p.target = p.path.pop_front();
        true
    } else {
        p.path.clear();
        p.path_goal = None;
        p.target = None;
        if notify_on_fail {
            chat.push_sys("Không tìm thấy đường đi tới vị trí này.");
        }
        false
    }
}

fn step_along_target(p: &mut Player, cur_speed: i32, dt: f32) -> Vec2 {
    let Some(t) = p.target else {
        return Vec2::ZERO;
    };
    let to_scene = t - p.pos;
    let max_step = cur_speed as f32 * hud_ui::GAME_FPS * dt;
    if to_scene.length() <= max_step {
        p.target = p.path.pop_front();
        if p.target.is_none() {
            p.path_goal = None;
        }
        to_scene
    } else {
        hud_ui::scene_step(to_scene, cur_speed, dt)
    }
}

fn scene_dir_from_dir8(dir8: usize) -> Vec2 {
    let angle = (dir8 % 8) as f32 * std::f32::consts::FRAC_PI_4;
    Vec2::new(-angle.sin(), angle.cos() * 2.0).normalize_or_zero()
}

/// Hold or click left mouse to walk (pathfinding around obstacles) or interact with NPCs/monsters; Right-click/Space leaps with Khinh Công; `R` toggles run/walk; `1/2/3` selects skills.
fn walk(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    win: Query<&Window>,
    time: Res<Time>,
    mut f: ResMut<Form>,
    mut sync: ResMut<Sync>,
    ui_pointer: Res<crate::ui_manager::UiPointerState>,
    mut player: Query<
        (&mut Player, &mut Transform),
        (Without<Camera2d>, Without<NpcMark>),
    >,
    mut cam: Query<
        &mut Transform,
        (With<Camera2d>, Without<Player>, Without<NpcMark>),
    >,
    view: Res<world::MapView>,
    mut stats: ResMut<hud_ui::PlayerStats>,
    mut ui_state: ResMut<hud_ui::InGameUiState>,
    mut actions: ResMut<hud_ui::HudActions>,
    mut nav: NavParams,
    npcs_q: Query<&NpcMark, (Without<Player>, Without<Camera2d>)>,
    net: Res<Net>,
) {
    nav.cursor.mode = cursor::CursorMode::Normal;
    if !f.in_game || nav.chat.typing {
        return;
    }
    if ui_pointer.pointer_over_ui && mouse.just_pressed(MouseButton::Left) {
        f.mouse_armed = false;
    } else if !f.mouse_armed && !mouse.pressed(MouseButton::Left) {
        f.mouse_armed = true;
    }

    let (Ok((mut p, mut pt)), Ok(mut ct)) = (player.single_mut(), cam.single_mut()) else { return };
    let dt = time.delta_secs().min(0.05);
    p.hold_replan_cd = (p.hold_replan_cd - dt).max(0.0);
    p.jump_cd = (p.jump_cd - dt).max(0.0);

    if nav.dialog.dead || stats.hp <= 0 || nav.p0.box_open || nav.shop.open || nav.dialog.open {
        p.moving = false;
        p.sitting = false;
        p.target = None;
        p.path.clear();
        p.path_goal = None;
        p.last_click_cell = None;
        p.jump = None;
        p.attack_target = None;
        p.pvp_target = None;
        p.talk_target = None;
        p.pickup_target = None;
        p.obj_target = None;
        p.attack_anim_t = 0.0;
        p.attack_anim_init = false;
        p.attack_anim_action = None;
        p.melee_combo_left = 0;
        p.hovered_npc = None;
        nav.loot.hovered_drop = None;
        p.anim_t += dt;
        return;
    }

    let allow_keys = !nav.minimap_state.blocks_keyboard() && !nav.p0.blocks_keyboard();

    if (allow_keys && keys.just_pressed(KeyCode::KeyR)) || std::mem::take(&mut actions.toggle_run) {
        if p.running {
            p.running = false;
        } else if stats.fight_state == 0 || (stats.sp > 0 && stats.sp_smooth >= 1.0) {
            p.running = true;
        }
    }
    if stats.fight_state != 0 && (stats.sp <= 0 || stats.sp_smooth <= 0.0) {
        p.running = false;
    }

    if std::mem::take(&mut sync.force_stand) && p.sitting {
        p.sitting = false;
        p.anim_t = 0.0;
    }

    if !nav.dialog.open
        && p.jump.is_none()
        && ((allow_keys && keys.just_pressed(KeyCode::KeyV)) || std::mem::take(&mut actions.toggle_sit))
    {
        if p.sitting {
            p.sitting = false;
            p.anim_t = 0.0;
        } else if p.attack_anim_t <= 0.0 {
            p.sitting = true;
            p.moving = false;
            p.target = None;
            p.path.clear();
            p.path_goal = None;
            p.last_click_cell = None;
            p.attack_target = None;
            p.talk_target = None;
            p.pickup_target = None;
            p.anim_t = 0.0;
        }
    }

    if let Some(land) = sync.pending_jump_land.take() {
        if let Some(ref mut jm) = p.jump {
            jm.end = land;
        } else {
            p.pos = land;
        }
    }

    if let Some(s) = sync.snap.take() {
        let rejected = p.pos;
        p.pos = s;
        p.jump = None;
        p.attack_target = None;
        p.talk_target = None;
        p.pickup_target = None;
        p.obj_target = None;
        p.last_click_cell = None;
        if let Some(goal) = p.path_goal {
            let rc = pathfind::scene_to_cell(rejected);
            if p.path_retries < 2 {
                p.path_retries += 1;
                if rc != pathfind::scene_to_cell(s) && (rejected - s).length() < 400.0 {
                    nav.path_grid.map.blocked_overrides.insert(rc);
                }
                plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, false);
            } else {
                p.target = None;
                p.path.clear();
                p.path_goal = None;
            }
        } else {
            p.target = None;
            p.path.clear();
            p.path_goal = None;
        }
    }

    if let Some((hx, hy)) = nav.minimap_state.pending_move_coord.take() {
        let mt = resolve_hud_coord_target(hx, hy, &nav.path_grid, &view);
        nav.minimap_state.pending_move_target = Some(mt);
    }

    if let Some(mt) = nav.minimap_state.pending_move_target.take() {
        p.sitting = false;
        p.attack_target = None;
        p.talk_target = None;
        p.pickup_target = None;
        p.obj_target = None;
        p.last_click_cell = None;
        p.path_retries = 0;
        plan_path_to(&mut p, mt, &nav.path_grid, &view, &mut nav.chat, true);
    }

    let cursor_screen = win
        .iter()
        .next()
        .and_then(|w| w.cursor_position().map(|c| {
            let sx = ct.translation.x + c.x - w.width() / 2.0;
            let sy = -(ct.translation.y) + c.y - w.height() / 2.0;
            Vec2::new(sx, sy)
        }));

    p.hovered_npc = if ui_pointer.pointer_over_ui {
        None
    } else {
        cursor_screen.and_then(|sc| {
            let mut best: Option<(u32, i32, f32)> = None;
            for n in &npcs_q {
                if n.action == NpcAction::Dead {
                    continue;
                }
                let nx = n.render_pos.x;
                let nsy = n.render_pos.y * 0.5;
                let ny = n.render_pos.y as i32;
                let dx = (sc.x - nx).abs();
                let dy = sc.y - nsy;
                if dx <= 40.0 && (-86.0..=20.0).contains(&dy) {
                    let dist2 = dx * dx + (dy + 28.0) * (dy + 28.0);
                    let replace = match best {
                        None => true,
                        Some((_, by, bdist)) => ny > by || (ny == by && dist2 < bdist),
                    };
                    if replace {
                        best = Some((n.id, ny, dist2));
                    }
                }
            }
            best.map(|(id, _, _)| id)
        })
    };

    let hovered_remote: Option<(u32, Vec2)> = if ui_pointer.pointer_over_ui || p.hovered_npc.is_some() {
        None
    } else {
        cursor_screen.and_then(|sc| {
            let mut best: Option<(u32, Vec2, i32, f32)> = None;
            for (&mid, &pos) in &nav.remote.positions {
                let dx = (sc.x - pos.x).abs();
                let dy = sc.y - pos.y * 0.5;
                if dx <= 42.0 && (-88.0..=22.0).contains(&dy) {
                    let dist2 = dx * dx + (dy + 30.0) * (dy + 30.0);
                    let ykey = pos.y as i32;
                    let replace = match best {
                        None => true,
                        Some((_, _, by, bd)) => ykey > by || (ykey == by && dist2 < bd),
                    };
                    if replace { best = Some((mid, pos, ykey, dist2)); }
                }
            }
            best.map(|(id, pos, _, _)| (id, pos))
        })
    };

    nav.map_objs.hovered_obj = if ui_pointer.pointer_over_ui || p.hovered_npc.is_some() {
        None
    } else {
        cursor_screen.and_then(|sc| {
            let mut best: Option<(u32, i32, f32)> = None;
            for (&id, &pos) in &nav.map_objs.positions {
                let oy = pos.y as i32;
                let dx = (sc.x - pos.x).abs();
                let dy = sc.y - pos.y * 0.5;
                if dx <= 44.0 && (-92.0..=24.0).contains(&dy) {
                    let dist2 = dx * dx + (dy + 24.0) * (dy + 24.0);
                    let replace = match best {
                        None => true,
                        Some((_, by, bdist)) => oy > by || (oy == by && dist2 < bdist),
                    };
                    if replace {
                        best = Some((id, oy, dist2));
                    }
                }
            }
            best.map(|(id, _, _)| id)
        })
    };

    nav.loot.hovered_drop =
        if ui_pointer.pointer_over_ui || p.hovered_npc.is_some() || nav.map_objs.hovered_obj.is_some() {
            None
        } else {
        cursor_screen.and_then(|sc| {
            let mut best: Option<(u32, f32)> = None;
            for (&id, &pos) in &nav.loot.positions {
                let dx = (sc.x - pos.x).abs();
                let dy = sc.y - pos.y * 0.5;
                if dx <= 28.0 && (-34.0..=18.0).contains(&dy) {
                    let dist2 = dx * dx + (dy + 8.0) * (dy + 8.0);
                    if best.is_none_or(|(_, bdist)| dist2 < bdist) {
                        best = Some((id, dist2));
                    }
                }
            }
            best.map(|(id, _)| id)
        })
    };

    if let Some(nid) = p.hovered_npc {
        nav.cursor.mode = match npcs_q.iter().find(|npc| npc.id == nid).map(|npc| npc.kind) {
            Some(0) => cursor::CursorMode::Attack,
            Some(3) => cursor::CursorMode::Talk,
            _ => cursor::CursorMode::Normal,
        };
    } else if let Some(id) = nav.map_objs.hovered_obj {
        nav.cursor.mode = nav.map_objs.cursors.get(&id).copied().unwrap_or_default();
    } else if nav.loot.hovered_drop.is_some() {
        nav.cursor.mode = cursor::CursorMode::PickUp;
    }

    if !nav.dialog.open && p.jump.is_none() {
        // With an item on the mouse the right button only lets go of it.
        let right_click = !ui_pointer.pointer_over_ui
            && nav.inv.held.is_none()
            && mouse.just_pressed(MouseButton::Right);
        // Ctrl+right-click on another player opens the player menu instead of casting.
        let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
        let people_click = right_click && ctrl && hovered_remote.is_some();
        if people_click && nav.team.can_invite(&f.role) {
            if let (Some((rid, _)), Some(pos)) = (hovered_remote, ui_pointer.cursor_logical) {
                nav.team.menu = Some(team_ui::PeopleMenu { target: rid, pos });
            }
        }
        let right_click = right_click && !people_click;
        let quick_cast = actions.cast_skill.take();
        let space_jump = (allow_keys && keys.just_pressed(KeyCode::Space))
            || std::mem::take(&mut actions.trigger_jump);

        // Resolve which skill (if any) is triggered by Right-click, F2..F8 quick-cast, or Space.
        let trigger_skill: Option<(u16, bool)> = if let Some(sid) = quick_cast {
            Some((sid, false))
        } else if right_click {
            stats.right_skill.map(|sid| (sid, true))
        } else if space_jump {
            Some((210, false))
        } else {
            None
        };

        if let Some((sid, from_right_click)) = trigger_skill {
            if sid == 210 || sid == 710 {
                let is_blink = sid == 710;
                let has_skill = stats.skills.iter().any(|s| s.id == sid && s.level >= 1);
                let mana_need = if is_blink { 18 } else { 1 };
                if !has_skill {
                    nav.chat.push_sys(if is_blink {
                        "Chưa học Mê Ảnh Tung!"
                    } else {
                        "Chưa học Khinh Công! Hãy gặp Võ Sư ở Đông Bắc cổng Bắc Ba Lăng Huyện (208, 186) để học."
                    });
                } else if p.jump_cd <= 0.0 {
                    if let Some(Err(horse_msg)) = nav
                        .catalog
                        .0
                        .get(&sid)
                        .map(|m| m.check_horse(stats.horse))
                    {
                        p.jump_cd = 0.6;
                        nav.chat.push_sys(horse_msg);
                    } else if stats.mp < mana_need {
                        nav.chat.push_sys(if is_blink {
                            "Không đủ nội lực để thi triển Mê Ảnh Tung!"
                        } else {
                            "Không đủ nội lực để thi triển Khinh Công!"
                        });
                    } else {
                        let fallback_dist = if is_blink { 360.0 } else { 320.0 };
                        let target_scene = if from_right_click
                            || keys.just_pressed(KeyCode::Space)
                            || quick_cast.is_some()
                        {
                            if let Some(sc) = cursor_screen
                            .filter(|_| !ui_pointer.pointer_over_ui)
                        {
                            Vec2::new(sc.x, sc.y * 2.0)
                        } else {
                            p.pos + scene_dir_from_dir8(p.dir) * fallback_dist
                        }
                        } else {
                            p.pos + scene_dir_from_dir8(p.dir) * fallback_dist
                        };
                        if let Some(end) = nav.path_grid.map.compute_jump_landing(
                            p.pos,
                            target_scene,
                            Some(&view.obstacles),
                        ) {
                            let dist = end.distance(p.pos);
                            let (duration, peak_height, cd) = if is_blink {
                                // Authentic Mê Ảnh Tung: instant flat shadow-blink!
                                ((dist / 2600.0).clamp(0.08, 0.14), 0.0, 0.75)
                            } else {
                                (
                                    (dist / (12.0 * hud_ui::GAME_FPS)).clamp(0.28, 0.72),
                                    (dist * 0.24).clamp(26.0, 92.0),
                                    0.35,
                                )
                            };
                            let start = p.pos;
                            p.sitting = false;
                            p.moving = false;
                            p.target = None;
                            p.path.clear();
                            p.path_goal = None;
                            p.last_click_cell = None;
                            p.talk_target = None;
                            p.attack_target = None;
                            p.pickup_target = None;
                            p.obj_target = None;
                            p.dir = dir8_from_screen(end.x - start.x, (end.y - start.y) * 0.5);
                            p.anim_t = 0.0;
                            p.jump_cd = cd;
                            p.jump = Some(JumpMotion {
                                start,
                                end,
                                elapsed: 0.0,
                                duration,
                                peak_height,
                            });
                            if is_blink {
                                actions.pending_missiles.push((710, start, end));
                                let _ = net.tx.send(format!(
                                    "jump {} {} 710",
                                    target_scene.x as i32, target_scene.y as i32
                                ));
                            } else {
                                let _ = net.tx.send(format!(
                                    "jump {} {}",
                                    target_scene.x as i32, target_scene.y as i32
                                ));
                            }
                        } else {
                            nav.chat.push_sys(if is_blink {
                                "Không thể dịch chuyển tới vị trí này!"
                            } else {
                                "Không thể nhảy tới vị trí này!"
                            });
                        }
                    }
                }
            } else if nav
                .catalog
                .0
                .get(&sid)
                .is_some_and(|m| m.is_self_cast())
            {
                let rem_cd = p.skill_cds.get(&sid).copied().unwrap_or(0.0);
                if rem_cd > 0.05 {
                    nav.chat.push_sys(format!("Kỹ năng đang hồi chiêu ({rem_cd:.1}s)."));
                } else if let Some(Err(horse_msg)) = nav
                    .catalog
                    .0
                    .get(&sid)
                    .map(|m| m.check_horse(stats.horse))
                {
                    nav.chat.push_sys(horse_msg);
                } else if let Some(Err(req_wp)) = nav
                    .catalog
                    .0
                    .get(&sid)
                    .map(|m| m.check_weapon(nav.inv.equipped_weapon_code()))
                {
                    nav.chat.push_sys(format!(
                        "Kỹ năng này yêu cầu vũ khí: {req_wp}! Hãy mở Hành trang [F4] để đổi vũ khí."
                    ));
                } else {
                    if sid == 713 {
                        p.stealth_t = 15.0;
                    }
                    let cd_s = nav
                        .catalog
                        .0
                        .get(&sid)
                        .map(|m| m.cooldown_secs(stats.horse))
                        .unwrap_or(0.0);
                    if cd_s > 0.0 {
                        p.skill_cds.insert(sid, cd_s);
                    }
                    actions.pending_buffs.push(sid);
                    actions.pending_missiles.push((sid, p.pos, p.pos));
                    let _ = net.tx.send(format!("cast {sid}"));
                    let act = nav
                        .catalog
                        .0
                        .get(&sid)
                        .map(|m| m.cast_action(stats.ranged_weapon, p.attack_swing_seq))
                        .unwrap_or(PlayerAction::Magic);
                    p.attack_anim_action = Some(act);
                    let cast_dur = stats.attack_cycle_secs(false);
                    p.attack_anim_t = cast_dur;
                    p.attack_anim_dur = cast_dur;
                    p.attack_anim_init = false;
                    p.anim_t = 0.0;
                }
            } else {
                // Combat skill triggered by Right-click or F2..F8:
                // 1) hovered monster, 2) current attack target, 3) nearest alive monster to cursor/player.
                let chosen_monster = p
                    .hovered_npc
                    .filter(|&nid| {
                        npcs_q
                            .iter()
                            .any(|n| n.id == nid && n.kind == 0 && n.action != NpcAction::Dead)
                    })
                    .or_else(|| {
                        p.attack_target.filter(|&aid| {
                            npcs_q
                                .iter()
                                .any(|n| n.id == aid && n.kind == 0 && n.action != NpcAction::Dead)
                        })
                    })
                    .or_else(|| {
                        let ref_scene = cursor_screen
                            .filter(|_| !ui_pointer.pointer_over_ui)
                            .map(|sc| Vec2::new(sc.x, sc.y * 2.0))
                            .unwrap_or(p.pos);
                        npcs_q
                            .iter()
                            .filter(|n| n.kind == 0 && n.action != NpcAction::Dead)
                            .filter_map(|n| {
                                let d = n.render_pos.distance(ref_scene);
                                (d <= 420.0).then_some((n.id, d))
                            })
                            .min_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|(id, _)| id)
                    });
                if let Some(nid) = chosen_monster {
                    p.sitting = false;
                    p.attack_target = Some(nid);
                    p.attack_skill = sid;
                    p.talk_target = None;
                    p.pickup_target = None;
                    p.obj_target = None;
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    p.hold_replan_cd = 0.0;
                }
            }
        }
    }

    if !ui_pointer.pointer_over_ui && f.mouse_armed && !nav.dialog.open && p.jump.is_none() {
        if mouse.just_pressed(MouseButton::Left) {
            ui_state.skill_picker = None;
            let mut picked_npc = false;
            if let Some(nid) = p.hovered_npc {
                if let Some(npc) = npcs_q.iter().find(|n| n.id == nid) {
                    if npc.kind == 3 {
                        p.sitting = false;
                        p.talk_target = Some(nid);
                        p.attack_target = None;
                        p.pickup_target = None;
                        p.obj_target = None;
                        p.target = None;
                        p.path.clear();
                        p.path_goal = None;
                        p.last_click_cell = None;
                        p.hold_replan_cd = 0.0;
                        f.mouse_armed = false;
                        picked_npc = true;
                    } else if npc.kind == 0 {
                        let left_is_aura = nav
                            .catalog
                            .0
                            .get(&stats.left_skill)
                            .is_some_and(|m| m.is_aura);
                        if !left_is_aura {
                            p.sitting = false;
                            p.attack_target = Some(nid);
                            p.attack_skill = if stats.left_skill == 210 {
                                stats.basic_skill_id()
                            } else {
                                stats.left_skill
                            };
                            p.talk_target = None;
                            p.pickup_target = None;
                            p.obj_target = None;
                            p.target = None;
                            p.path.clear();
                            p.path_goal = None;
                            p.last_click_cell = None;
                            p.hold_replan_cd = 0.0;
                            f.mouse_armed = false;
                            picked_npc = true;
                        }
                    }
                }
            }
            let mut picked_entity = picked_npc;
            if !picked_entity {
                if let Some(oid) = nav.map_objs.hovered_obj {
                    p.sitting = false;
                    p.obj_target = Some(oid);
                    p.talk_target = None;
                    p.attack_target = None;
                    p.pickup_target = None;
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    p.hold_replan_cd = 0.0;
                    f.mouse_armed = false;
                    picked_entity = true;
                }
            }
            if !picked_entity {
                if let Some(did) = nav.loot.hovered_drop {
                    p.sitting = false;
                    p.pickup_target = Some(did);
                    p.attack_target = None;
                    p.talk_target = None;
                    p.obj_target = None;
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    p.hold_replan_cd = 0.0;
                    f.mouse_armed = false;
                    picked_entity = true;
                }
            }
            if !picked_entity {
                if let Some((rid, rpos)) = hovered_remote {
                    p.sitting = false;
                    p.pvp_target = Some((rid, rpos));
                    p.attack_target = None;
                    p.talk_target = None;
                    p.pickup_target = None;
                    p.obj_target = None;
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    p.hold_replan_cd = 0.0;
                    f.mouse_armed = false;
                    picked_entity = true;
                }
            }
            if !picked_entity {
                if let Some(sc) = cursor_screen {
                    p.pickup_target = None;
                    p.attack_target = None;
                    p.pvp_target = None;
                    p.talk_target = None;
                    p.obj_target = None;
                    p.path_retries = 0;
                    let goal = Vec2::new(sc.x, sc.y * 2.0);
                    let goal_cell = pathfind::scene_to_cell(goal);
                    let screen_delta = Vec2::new(sc.x - p.pos.x, sc.y - p.pos.y * 0.5);
                    if screen_delta.length() < 6.0 {
                        p.target = None;
                        p.path.clear();
                        p.path_goal = None;
                        p.last_click_cell = None;
                    } else {
                        p.sitting = false;
                        p.last_click_cell = Some(goal_cell);
                        p.hold_replan_cd = 0.15;
                        if nav.path_grid.map.scene_line_clear(p.pos, goal, Some(&view.obstacles)) {
                            p.path.clear();
                            p.path_goal = Some(goal);
                            p.target = Some(goal);
                        } else {
                            plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, true);
                        }
                    }
                }
            }
        } else if mouse.pressed(MouseButton::Left) {
            if let Some(sc) = cursor_screen {
                let goal = Vec2::new(sc.x, sc.y * 2.0);
                let goal_cell = pathfind::scene_to_cell(goal);
                let screen_delta = Vec2::new(sc.x - p.pos.x, sc.y - p.pos.y * 0.5);
                if screen_delta.length() < 6.0 {
                    p.pickup_target = None;
                    p.attack_target = None;
                    p.talk_target = None;
                    p.obj_target = None;
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                } else if nav.path_grid.map.scene_line_clear(p.pos, goal, Some(&view.obstacles)) {
                    p.pickup_target = None;
                    p.attack_target = None;
                    p.talk_target = None;
                    p.obj_target = None;
                    p.sitting = false;
                    p.path.clear();
                    p.path_goal = Some(goal);
                    p.target = Some(goal);
                    p.last_click_cell = Some(goal_cell);
                } else if (p.last_click_cell != Some(goal_cell) || (p.target.is_none() && p.path.is_empty()))
                    && p.hold_replan_cd <= 0.0
                {
                    p.pickup_target = None;
                    p.attack_target = None;
                    p.talk_target = None;
                    p.obj_target = None;
                    p.sitting = false;
                    p.hold_replan_cd = 0.15;
                    p.last_click_cell = Some(goal_cell);
                    p.path_retries = 0;
                    plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, false);
                }
            }
        }
    }

    let mut d = Vec2::ZERO;
    if !nav.dialog.open && allow_keys {
        if keys.pressed(KeyCode::ArrowUp) { d.y -= 1.0 }
        if keys.pressed(KeyCode::ArrowDown) { d.y += 1.0 }
        if keys.pressed(KeyCode::ArrowLeft) { d.x -= 1.0 }
        if keys.pressed(KeyCode::ArrowRight) { d.x += 1.0 }
    }

    p.attack_cd = (p.attack_cd - dt).max(0.0);
    p.skill_cds.retain(|_, cd| {
        *cd -= dt;
        *cd > 0.0
    });
    if p.melee_combo_left > 0 {
        p.melee_combo_timer -= dt;
        if p.melee_combo_timer <= 0.0 {
            p.melee_combo_left -= 1;
            p.melee_combo_timer = p.melee_combo_interval;
            let next_act = match p.attack_anim_action {
                Some(PlayerAction::Attack) => PlayerAction::Attack2,
                _ => PlayerAction::Attack,
            };
            let swing_dur = (p.melee_combo_interval * 1.15).clamp(0.20, 0.42);
            p.attack_anim_action = Some(next_act);
            p.attack_anim_t = swing_dur;
            p.attack_anim_dur = swing_dur;
            p.attack_anim_init = false;
            p.pending_oneshot_sfx = Some(next_act);
            p.anim_t = 0.0;
        }
    }
    p.attack_anim_t = (p.attack_anim_t - dt).max(0.0);
    if p.attack_anim_t <= 0.0 && p.melee_combo_left == 0 {
        p.attack_anim_action = None;
    }

    if let Some(mut jm) = p.jump.take() {
        jm.elapsed += dt;
        let u = (jm.elapsed / jm.duration.max(0.01)).clamp(0.0, 1.0);
        p.pos = jm.start.lerp(jm.end, u);
        p.moving = false;
        if u < 1.0 {
            p.jump = Some(jm);
        } else {
            p.anim_t = 0.0;
            let _ = net.tx.send(format!("move {} {} stand", p.pos.x as i32, p.pos.y as i32));
        }
    } else {
        let cur_speed = if p.running { stats.run_speed } else { stats.walk_speed };
        let mut delta = Vec2::ZERO; // scene units
        if d != Vec2::ZERO {
            p.sitting = false;
            p.target = None;
            p.path.clear();
            p.path_goal = None;
            p.last_click_cell = None;
            p.attack_target = None;
            p.talk_target = None;
            p.pickup_target = None;
            p.obj_target = None;
            let scene_dir = Vec2::new(d.x, d.y * 2.0);
            delta = hud_ui::scene_step(scene_dir, cur_speed, dt);
        } else if let Some(oid) = p.obj_target {
            if let Some(goal) = nav.map_objs.positions.get(&oid).copied() {
                let to = goal - p.pos;
                if to.length() <= 220.0 {
                    p.obj_target = None;
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    if to.length_squared() > 1.0 {
                        p.dir = dir8_from_screen(to.x, to.y * 0.5);
                    }
                    let _ = net.tx.send(format!("useobj {oid}"));
                } else if nav.path_grid.map.scene_line_clear(p.pos, goal, Some(&view.obstacles)) {
                    p.path.clear();
                    p.path_goal = None;
                    p.target = None;
                    delta = hud_ui::scene_step(to, cur_speed, dt);
                } else {
                    let goal_cell = pathfind::scene_to_cell(goal);
                    let mut ok = true;
                    if (p.target.is_none() && p.path.is_empty())
                        || (p.last_click_cell != Some(goal_cell) && p.hold_replan_cd <= 0.0)
                    {
                        p.hold_replan_cd = 0.25;
                        p.last_click_cell = Some(goal_cell);
                        p.path_retries = 0;
                        ok = plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, false);
                        if !ok {
                            p.obj_target = None;
                            p.last_click_cell = None;
                            if to.length() <= 360.0 {
                                if to.length_squared() > 1.0 {
                                    p.dir = dir8_from_screen(to.x, to.y * 0.5);
                                }
                                let _ = net.tx.send(format!("useobj {oid}"));
                            } else {
                                nav.chat.push_sys("Không tìm thấy đường đi tới vật thể này.");
                            }
                        }
                    }
                    if ok {
                        delta = step_along_target(&mut p, cur_speed, dt);
                    }
                }
            } else {
                p.obj_target = None;
                p.path.clear();
                p.path_goal = None;
                p.target = None;
                p.last_click_cell = None;
            }
        } else if let Some(tid) = p.talk_target {
            if let Some(npc) = npcs_q.iter().find(|n| n.id == tid) {
                let goal = npc.render_pos;
                let to = goal - p.pos;
                if to.length() <= 220.0 {
                    p.talk_target = None;
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    p.dir = dir8_from_screen(to.x, to.y * 0.5);
                    let _ = net.tx.send(format!("talk {tid}"));
                } else if nav.path_grid.map.scene_line_clear(p.pos, goal, Some(&view.obstacles)) {
                    p.path.clear();
                    p.path_goal = None;
                    p.target = None;
                    delta = hud_ui::scene_step(to, cur_speed, dt);
                } else {
                    let goal_cell = pathfind::scene_to_cell(goal);
                    let mut ok = true;
                    if (p.target.is_none() && p.path.is_empty())
                        || (p.last_click_cell != Some(goal_cell) && p.hold_replan_cd <= 0.0)
                    {
                        p.hold_replan_cd = 0.25;
                        p.last_click_cell = Some(goal_cell);
                        p.path_retries = 0;
                        ok = plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, false);
                        if !ok {
                            p.talk_target = None;
                            p.last_click_cell = None;
                            if to.length() <= 360.0 {
                                p.dir = dir8_from_screen(to.x, to.y * 0.5);
                                let _ = net.tx.send(format!("talk {tid}"));
                            } else {
                                nav.chat.push_sys("Không tìm thấy đường đi tới mục tiêu này.");
                            }
                        }
                    }
                    if ok {
                        delta = step_along_target(&mut p, cur_speed, dt);
                    }
                }
            } else {
                p.talk_target = None;
                p.path.clear();
                p.path_goal = None;
                p.target = None;
                p.last_click_cell = None;
            }
        } else if let Some(aid) = p.attack_target {
            if let Some(npc) = npcs_q.iter().find(|n| n.id == aid && n.action != NpcAction::Dead) {
                let goal = npc.render_pos;
                let to = goal - p.pos;
                let basic = stats.basic_skill_id();
                let use_skill = if matches!(p.attack_skill, 1 | 2 | 53) {
                    basic
                } else if p.attack_skill != 210 && stats.mp >= 4 {
                    p.attack_skill
                } else {
                    basic
                };
                let range = nav
                    .catalog
                    .0
                    .get(&use_skill)
                    .map(|m| m.attack_radius.max(84) as f32)
                    .unwrap_or(88.0);
                if to.length() <= range {
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    if stats.fight_state == 0 {
                        if p.attack_cd <= 0.0 {
                            p.attack_cd = 1.0;
                            nav.chat.push_sys("Khu vực an toàn trong thành không thể chiến đấu!");
                        }
                        p.attack_target = None;
                    } else {
                        if to.length_squared() > 1.0 {
                            p.dir = dir8_from_screen(to.x, to.y * 0.5);
                        }
                        if p.attack_cd <= 0.0
                            && p.skill_cds.get(&use_skill).copied().unwrap_or(0.0) <= 0.0
                        {
                            if let Some(Err(horse_msg)) = nav
                                .catalog
                                .0
                                .get(&use_skill)
                                .map(|m| m.check_horse(stats.horse))
                            {
                                p.attack_cd = 0.9;
                                p.attack_target = None;
                                nav.chat.push_sys(horse_msg);
                            } else if let Some(Err(req_wp)) = nav
                                .catalog
                                .0
                                .get(&use_skill)
                                .map(|m| m.check_weapon(nav.inv.equipped_weapon_code()))
                            {
                                p.attack_cd = 0.9;
                                p.attack_target = None;
                                nav.chat.push_sys(format!(
                                    "Kỹ năng này yêu cầu vũ khí: {req_wp}! Hãy mở Hành trang [F4] để đổi vũ khí."
                                ));
                            } else {
                                p.stealth_t = 0.0;
                                let meta_opt = nav.catalog.0.get(&use_skill);
                                let skill_cd = meta_opt
                                    .map(|m| m.cooldown_secs(stats.horse))
                                    .unwrap_or(0.0);
                                if skill_cd > 0.0 {
                                    p.skill_cds.insert(use_skill, skill_cd);
                                }
                                let is_many = meta_opt.is_some_and(|m| m.is_melee_many_attack());
                                let combo_hits = if is_many {
                                    meta_opt.map(|m| m.child_skill_num.clamp(2, 6) as u8).unwrap_or(1)
                                } else {
                                    1
                                };
                                let is_phys = meta_opt.map(|m| m.is_physical).unwrap_or(true);
                                let cycle_secs = stats.attack_cycle_secs(is_phys);
                                let base_combo_step = meta_opt
                                    .map(|m| m.melee_combo_interval_secs())
                                    .unwrap_or(0.20);
                                let combo_step = (base_combo_step * 100.0
                                    / (100 + stats.attack_speed).max(10) as f32)
                                    .clamp(0.10, 0.45);
                                // Authentic JX1 cadence: nTotalFrame = base * 100 / (100 + speed) at 18 FPS;
                                // multi-hit melee finishes its combo before next cast.
                                p.attack_cd = if combo_hits > 1 {
                                    (combo_hits as f32 * combo_step + 0.16)
                                        .max(cycle_secs)
                                        .clamp(0.50, 1.80)
                                } else {
                                    cycle_secs
                                };
                                // Đoạn Hồn Thích (40, Melee_RunAndAttack): dash straight into melee range on strike!
                                if use_skill == 40 && to.length() > 75.0 && p.jump_cd <= 0.0 {
                                    let stop_at = goal - to.normalize() * 48.0;
                                    if let Some(end) = nav.path_grid.map.compute_jump_landing(
                                        p.pos,
                                        stop_at,
                                        Some(&view.obstacles),
                                    ) {
                                        let start = p.pos;
                                        p.jump_cd = 0.5;
                                        p.jump = Some(JumpMotion {
                                            start,
                                            end,
                                            elapsed: 0.0,
                                            duration: 0.16,
                                            peak_height: 0.0,
                                        });
                                        let _ = net.tx.send(format!(
                                            "jump {} {} 40",
                                            stop_at.x as i32, stop_at.y as i32
                                        ));
                                    }
                                }
                                let act = meta_opt
                                    .map(|m| m.cast_action(stats.ranged_weapon, p.attack_swing_seq))
                                    .unwrap_or(PlayerAction::Attack);
                                p.attack_swing_seq = p.attack_swing_seq.wrapping_add(1);
                                p.last_attack_skill = use_skill;
                                p.attack_anim_action = Some(act);
                                if combo_hits > 1 {
                                    let first_dur = (combo_step * 1.15).clamp(0.16, 0.42);
                                    p.attack_anim_t = first_dur;
                                    p.attack_anim_dur = first_dur;
                                    p.attack_anim_init = false;
                                    p.melee_combo_left = combo_hits - 1;
                                    p.melee_combo_interval = combo_step;
                                    p.melee_combo_timer = combo_step;
                                } else {
                                    p.attack_anim_t = cycle_secs;
                                    p.attack_anim_dur = cycle_secs;
                                    p.attack_anim_init = false;
                                    p.melee_combo_left = 0;
                                }
                                p.anim_t = 0.0;
                                let has_cast_snd = meta_opt
                                    .is_some_and(|m| !m.cast_snd(stats.sex).is_empty());
                                if matches!(act, PlayerAction::Attack | PlayerAction::Attack2) || !has_cast_snd {
                                    p.pending_oneshot_sfx = Some(act);
                                }
                                actions.pending_missiles.push((use_skill, p.pos, goal));
                                let _ = net.tx.send(format!("attack {aid} {use_skill}"));
                            }
                        }
                    }
                } else if nav.path_grid.map.scene_line_clear(p.pos, goal, Some(&view.obstacles)) {
                    p.path.clear();
                    p.path_goal = None;
                    p.target = None;
                    delta = hud_ui::scene_step(to, cur_speed, dt);
                } else {
                    let goal_cell = pathfind::scene_to_cell(goal);
                    let mut ok = true;
                    if (p.target.is_none() && p.path.is_empty())
                        || (p.last_click_cell != Some(goal_cell) && p.hold_replan_cd <= 0.0)
                    {
                        p.hold_replan_cd = 0.25;
                        p.last_click_cell = Some(goal_cell);
                        p.path_retries = 0;
                        ok = plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, false);
                        if !ok {
                            p.attack_target = None;
                            p.last_click_cell = None;
                            nav.chat.push_sys("Không tìm thấy đường đi tới mục tiêu này.");
                        }
                    }
                    if ok {
                        delta = step_along_target(&mut p, cur_speed, dt);
                    }
                }
            } else {
                p.attack_target = None;
                p.path.clear();
                p.path_goal = None;
                p.target = None;
                p.last_click_cell = None;
            }
        } else if let Some(did) = p.pickup_target {
            if let Some(goal) = nav.loot.positions.get(&did).copied() {
                let to = goal - p.pos;
                if to.length() <= 110.0 {
                    p.pickup_target = None;
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    if to.length_squared() > 1.0 {
                        p.dir = dir8_from_screen(to.x, to.y * 0.5);
                    }
                    let _ = net.tx.send(format!("pickup {did}"));
                } else if nav.path_grid.map.scene_line_clear(p.pos, goal, Some(&view.obstacles)) {
                    p.path.clear();
                    p.path_goal = None;
                    p.target = None;
                    delta = hud_ui::scene_step(to, cur_speed, dt);
                } else {
                    let goal_cell = pathfind::scene_to_cell(goal);
                    let mut ok = true;
                    if (p.target.is_none() && p.path.is_empty())
                        || (p.last_click_cell != Some(goal_cell) && p.hold_replan_cd <= 0.0)
                    {
                        p.hold_replan_cd = 0.25;
                        p.last_click_cell = Some(goal_cell);
                        p.path_retries = 0;
                        ok = plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, false);
                        if !ok {
                            p.pickup_target = None;
                            p.last_click_cell = None;
                            nav.chat.push_sys("Không tìm thấy đường đi tới vật phẩm này.");
                        }
                    }
                    if ok {
                        delta = step_along_target(&mut p, cur_speed, dt);
                    }
                }
            } else {
                p.pickup_target = None;
                p.path.clear();
                p.path_goal = None;
                p.target = None;
                p.last_click_cell = None;
            }
        } else if let Some((pid, cached_pos)) = p.pvp_target {
            let goal = nav.remote.positions.get(&pid).copied().unwrap_or(cached_pos);
            let to = goal - p.pos;
            if to.length() <= 100.0 {
                p.target = None;
                p.path.clear();
                p.path_goal = None;
                p.last_click_cell = None;
                if to.length_squared() > 1.0 {
                    p.dir = dir8_from_screen(to.x, to.y * 0.5);
                }
                if stats.fight_state == 0 {
                    if p.attack_cd <= 0.0 {
                        p.attack_cd = 1.0;
                        nav.chat.push_sys("Khu vực an toàn không thể tấn công người chơi khác!");
                    }
                    p.pvp_target = None;
                } else if p.attack_cd <= 0.0 {
                    let cycle_secs = stats.attack_cycle_secs(true);
                    p.attack_cd = cycle_secs;
                    p.attack_anim_action = Some(PlayerAction::Attack);
                    p.attack_anim_t = cycle_secs;
                    p.attack_anim_dur = cycle_secs;
                    p.attack_anim_init = false;
                    p.anim_t = 0.0;
                    p.pvp_target = Some((pid, goal));
                    let _ = net.tx.send(format!("attack {pid} 53"));
                }
            } else if nav.path_grid.map.scene_line_clear(p.pos, goal, Some(&view.obstacles)) {
                p.path.clear();
                p.path_goal = None;
                p.target = None;
                delta = hud_ui::scene_step(to, cur_speed, dt);
            } else {
                let goal_cell = pathfind::scene_to_cell(goal);
                let mut ok = true;
                if (p.target.is_none() && p.path.is_empty())
                    || (p.last_click_cell != Some(goal_cell) && p.hold_replan_cd <= 0.0)
                {
                    p.hold_replan_cd = 0.25;
                    p.last_click_cell = Some(goal_cell);
                    p.path_retries = 0;
                    ok = plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, false);
                    if !ok {
                        p.pvp_target = None;
                        p.last_click_cell = None;
                    }
                }
                if ok {
                    delta = step_along_target(&mut p, cur_speed, dt);
                }
            }
        } else if p.target.is_some() {
            delta = step_along_target(&mut p, cur_speed, dt);
        }

        let prev_pos = p.pos;
        if delta != Vec2::ZERO {
            let pos = p.pos;
            // try the full step, then slide along one axis, otherwise stop
            if view.walkable(pos.x + delta.x, pos.y + delta.y) {
                p.pos += delta;
            } else if view.walkable(pos.x + delta.x, pos.y) {
                p.pos.x += delta.x;
            } else if view.walkable(pos.x, pos.y + delta.y) {
                p.pos.y += delta.y;
            } else if let Some(goal) = p.path_goal {
                let rc = pathfind::scene_to_cell(pos + delta);
                if p.path_retries < 2 {
                    p.path_retries += 1;
                    if rc != pathfind::scene_to_cell(pos) {
                        nav.path_grid.map.blocked_overrides.insert(rc);
                    }
                    plan_path_to(&mut p, goal, &nav.path_grid, &view, &mut nav.chat, false);
                } else {
                    p.target = None;
                    p.path.clear();
                    p.path_goal = None;
                    p.last_click_cell = None;
                    p.talk_target = None;
                    p.attack_target = None;
                    p.pickup_target = None;
                }
            } else {
                p.target = None;
            }
            p.dir = dir8_from_screen(delta.x, delta.y * 0.5);
        }
        let now_moving = (p.pos - prev_pos).length_squared() > 0.01;
        if now_moving != p.moving {
            p.moving = now_moving;
            p.anim_t = 0.0;
        }
    }
    p.anim_t += dt;

    // Mirror server stamina rate (per 10/18s = 0.556s: run in-combat -3, run in-town/walk +1, stand/sit +2)
    let sp_rate = if p.moving && p.running && stats.fight_state != 0 {
        -5.4
    } else if p.moving {
        1.8
    } else {
        3.6
    };
    stats.sp_smooth = (stats.sp_smooth + sp_rate * dt).clamp(0.0, stats.sp_max as f32);
    if stats.fight_state != 0 && stats.sp_smooth <= 0.0 && p.running {
        p.running = false;
    }

    pt.translation = Vec3::new(p.pos.x, -p.pos.y / 2.0, world::depth(p.pos.y / 2.0) + 0.0001);
    ct.translation.x = p.pos.x;
    ct.translation.y = -p.pos.y / 2.0;

    ui_state.player_coords = (p.pos.x as i32, p.pos.y as i32);
    ui_state.map_name = view
        .dir
        .as_ref()
        .and_then(|d| d.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
}

fn apply_spr_frame(
    spr: &jx_spr::Spr,
    path: &str,
    frame_idx: usize,
    local_z: f32,
    cache: &mut AnimCache,
    images: &mut Assets<Image>,
    sprite: &mut Sprite,
    tf: &mut Transform,
    vis: &mut Visibility,
) {
    let (Some(f), Some(img)) = (spr.frame(frame_idx), cache.get_or_insert(images, path, spr, frame_idx)) else {
        *vis = Visibility::Hidden;
        return;
    };
    if sprite.image != img {
        sprite.image = img;
    }
    let (cx, cy) = spr.ref_spot();
    tf.translation = Vec3::new(
        (f.offset_x as i32 - cx) as f32,
        -((f.offset_y as i32 - cy) as f32),
        local_z,
    );
    *vis = Visibility::Inherited;
}

fn animate_player(
    time: Res<Time>,
    f: Res<Form>,
    files: Res<Files>,
    player_res: Res<PlayerRes>,
    stats: Res<hud_ui::PlayerStats>,
    inv: Res<inv_ui::InventoryState>,
    dialog: Res<dialog_ui::DialogState>,
    audio: Res<audio::Audio>,
    mut cache: ResMut<AnimCache>,
    mut images: ResMut<Assets<Image>>,
    mut player: Query<&mut Player>,
    mut shadow_q: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<PlayerShadow>, Without<PlayerPart>, Without<PlayerHorse>)>,
    mut horse_q: Query<(&mut Sprite, &mut Transform, &mut Visibility), (With<PlayerHorse>, Without<PlayerPart>, Without<PlayerShadow>)>,
    mut part_q: Query<(&PlayerPart, &mut Sprite, &mut Transform, &mut Visibility), (Without<PlayerShadow>, Without<PlayerHorse>)>,
) {
    if !f.in_game {
        return;
    }
    let Ok(mut p) = player.single_mut() else { return };
    p.hurt_flash_t = (p.hurt_flash_t - time.delta_secs()).max(0.0);
    p.stealth_t = (p.stealth_t - time.delta_secs()).max(0.0);
    if let Some(sfx) = p.pending_oneshot_sfx.take() {
        audio.play_player_oneshot_for(sfx, stats.sex, stats.horse);
    }
    let hurt_tint = if p.hurt_flash_t > 0.0 {
        Color::srgb(1.0, 0.42, 0.42)
    } else if p.stealth_t > 0.0 {
        Color::srgba(0.84, 0.94, 1.0, 0.38)
    } else {
        Color::WHITE
    };
    let jump_h = p.jump.as_ref().map(JumpMotion::height).unwrap_or(0.0);
    let action = if dialog.dead || stats.hp <= 0 {
        PlayerAction::Dead
    } else if let Some(ref jm) = p.jump {
        if jm.peak_height > 1.0 {
            PlayerAction::Jump
        } else {
            PlayerAction::Run
        }
    } else if p.attack_anim_t > 0.0 {
        p.attack_anim_action.unwrap_or(PlayerAction::Attack)
    } else if p.moving {
        if p.running {
            PlayerAction::Run
        } else {
            PlayerAction::Walk
        }
    } else if p.sitting {
        PlayerAction::Sit
    } else {
        PlayerAction::Stand
    };
    if p.prev_action != Some(action) {
        audio.stop_player_action();
        if action == PlayerAction::Dead {
            p.anim_t = 0.0;
        }
        p.prev_action = Some(action);
    }
    let horse_idx = if stats.horse {
        inv.equipped[10]
            .as_ref()
            .map(|i| player_res.horse_res_from_item(i.particular as u8, i.level, &i.icon, &i.name))
    } else {
        None
    };
    let appearance = player_res.appearance_from_equipped(
        inv.equipped[0].as_ref().map(|i| (i.particular as u8, i.level)),
        inv.equipped[3].as_ref().map(|i| (i.particular as u8, i.level)),
        inv.equipped[2].as_ref().map(|i| (i.detail as u8, i.particular as u8, i.level)),
        horse_idx,
        stats.sex,
    );
    if p.attack_anim_init && p.attack_anim_t > 0.0 {
        p.attack_anim_init = false;
        let spr_dur = player_res.action_cycle_secs(action, appearance, &files);
        p.attack_anim_dur = spr_dur;
        p.attack_anim_t = spr_dur;
    }

    let (base_speed, cur_speed) = match action {
        PlayerAction::Walk => (5.0, stats.walk_speed.max(1) as f32),
        PlayerAction::Run => (10.0, stats.run_speed.max(1) as f32),
        PlayerAction::Stand
        | PlayerAction::Sit
        | PlayerAction::Jump
        | PlayerAction::Attack
        | PlayerAction::Attack2
        | PlayerAction::Magic
        | PlayerAction::Hurt
        | PlayerAction::Dead => (1.0, 1.0),
    };
    let cycle = (player_res.cycle_secs(action) * base_speed / cur_speed).max(0.1);
    let frac = if action == PlayerAction::Dead {
        // KNpc::OnDeath holds the final frame once fallen
        (p.anim_t / cycle).clamp(0.0, 0.999)
    } else if let Some(ref jm) = p.jump {
        (jm.elapsed / jm.duration.max(0.01)).clamp(0.0, 0.999)
    } else if p.attack_anim_t > 0.0 {
        (1.0 - p.attack_anim_t / p.attack_anim_dur.max(0.1)).clamp(0.0, 0.999)
    } else if action == PlayerAction::Sit {
        // KNpc::OnSit holds the final frame once seated
        (p.anim_t / cycle).clamp(0.0, 0.999)
    } else {
        (p.anim_t / cycle).rem_euclid(1.0)
    };
    if p.jump.is_none() && p.moving && matches!(action, PlayerAction::Walk | PlayerAction::Run) && frac < 0.25 {
        if stats.horse {
            audio.play_horse_action(action == PlayerAction::Run, stats.sex);
        } else {
            audio.play_player_action(action);
        }
    }
    let dir = p.dir;

    let set_part = |path: Option<&str>,
                    local_z: f32,
                    lift_y: f32,
                    cache: &mut AnimCache,
                    images: &mut Assets<Image>,
                    sprite: &mut Sprite,
                    tf: &mut Transform,
                    vis: &mut Visibility| {
        let Some(path) = path else {
            *vis = Visibility::Hidden;
            return;
        };
        let Some(spr) = files.spr(path) else {
            *vis = Visibility::Hidden;
            return;
        };
        let dirs = (spr.directions as usize).max(1);
        let fpd = (spr.frames.len() / dirs).max(1);
        let frame_idx = (dir % dirs) * fpd + (((frac * fpd as f32) as usize) % fpd);
        apply_spr_frame(&spr, path, frame_idx, local_z, cache, images, sprite, tf, vis);
        tf.translation.y += lift_y;
    };

    for (mut sp, mut tf, mut vis) in &mut shadow_q {
        set_part(
            player_res.shadow_path(action, appearance.weapon, stats.horse, stats.sex),
            -0.00004,
            0.0,
            &mut cache,
            &mut images,
            &mut sp,
            &mut tf,
            &mut vis,
        );
    }
    // Render animated Vòng sáng Hoàng Kim beneath the player when wearing Hoàng Kim gear
    let has_gold = inv
        .equipped
        .iter()
        .flatten()
        .any(|i| i.quality >= 2 && i.detail != 10);
    for (mut sp, mut tf, mut vis) in &mut horse_q {
        if has_gold {
            if let Some(spr) = files.spr(GOLDEN_HALO_SPR) {
                let n = spr.frames.len().max(1);
                let fi = ((time.elapsed_secs() * 10.0) as usize) % n;
                sp.color = Color::srgba(1.35, 1.15, 0.42, 0.92);
                apply_spr_frame(
                    &spr,
                    GOLDEN_HALO_SPR,
                    fi,
                    -0.000038,
                    &mut cache,
                    &mut images,
                    &mut sp,
                    &mut tf,
                    &mut vis,
                );
                continue;
            }
        }
        *vis = Visibility::Hidden;
    }
    for (part, mut sp, mut tf, mut vis) in &mut part_q {
        sp.color = hurt_tint;
        let rank = player_res.layer_rank_for(stats.sex, dir, part.0);
        let z = -0.00003 + rank as f32 * 0.000005;
        set_part(
            player_res.part_path(action, part.0, appearance),
            z,
            jump_h,
            &mut cache,
            &mut images,
            &mut sp,
            &mut tf,
            &mut vis,
        );
    }
}

/// Tell the server where we are, our movement state (for stamina), and ask nearby NPCs across the full viewport.
fn report(
    time: Res<Time>,
    win: Query<&Window>,
    f: Res<Form>,
    stats: Res<hud_ui::PlayerStats>,
    dialog: Res<dialog_ui::DialogState>,
    net: Res<Net>,
    mut sync: ResMut<Sync>,
    player: Query<&Player>,
) {
    if !f.in_game {
        return;
    }
    let Ok(p) = player.single() else { return };
    let dt = time.delta_secs();
    sync.since_move += dt;
    sync.since_report += dt;

    let state_changed = p.moving != sync.last_sent_moving
        || p.running != sync.last_sent_running
        || p.sitting != sync.last_sent_sitting;
    let move_interval = if p.moving { 0.08 } else { 0.25 };
    if !dialog.dead && stats.hp > 0 && p.jump.is_none() && (state_changed || sync.since_move >= move_interval) {
        sync.since_move = 0.0;
        sync.last_sent_moving = p.moving;
        sync.last_sent_running = p.running;
        sync.last_sent_sitting = p.sitting;
        let state_str = if p.moving {
            if p.running { "run" } else { "walk" }
        } else if p.sitting {
            "sit"
        } else {
            "stand"
        };
        let _ = net.tx.send(format!("move {} {} {state_str}", p.pos.x as i32, p.pos.y as i32));
    }

    let (win_w, win_h) = win.iter().next().map(|w| (w.width(), w.height())).unwrap_or((W, H));
    let rx = ((win_w * 0.5) as i32 + 320).clamp(800, 4000);
    let ry = (((win_h * 0.5) as i32 + 320) * 2).clamp(1600, 8000);
    let need_npcs = sync.last_npcs_rx != rx
        || sync.last_npcs_ry != ry
        || (p.pos - sync.last_npcs_pos).length() >= 96.0
        || sync.since_report >= 0.10;

    if need_npcs {
        sync.since_report = 0.0;
        sync.last_npcs_rx = rx;
        sync.last_npcs_ry = ry;
        sync.last_npcs_pos = p.pos;
        let _ = net.tx.send(format!("npcs {} {} {rx} {ry}", p.pos.x as i32, p.pos.y as i32));
    }
}

fn npc_anim_for(files: &Files, tables: &npcres::NpcTables, template: usize, action: NpcAction) -> Option<npcres::NpcStandAnim> {
    tables
        .action_anim(template, action)
        .filter(|a| files.spr(&a.path).is_some())
        .or_else(|| tables.stand_anim(template).filter(|a| files.spr(&a.path).is_some()))
}

fn show_npcs(
    mut commands: Commands,
    mut sync: ResMut<Sync>,
    mut registry: ResMut<NpcRegistry>,
    files: Res<Files>,
    tables: Res<npcres::NpcTables>,
    audio: Res<audio::Audio>,
    mut ui_state: ResMut<hud_ui::InGameUiState>,
    mut actions: ResMut<hud_ui::HudActions>,
    mut player_q: Query<&mut Player>,
    mut root_q: Query<
        (&mut NpcMark, &mut Transform),
        (Without<NpcAnim>, Without<NpcLabel>, Without<NpcHpBg>, Without<NpcHpFill>, Without<Player>),
    >,
    mut anim_q: Query<
        &mut NpcAnim,
        (Without<NpcMark>, Without<NpcLabel>, Without<NpcHpBg>, Without<NpcHpFill>, Without<Player>),
    >,
    mut label_q: Query<
        (&NpcLabel, &mut WorldText),
        (Without<NpcMark>, Without<NpcAnim>, Without<NpcHpBg>, Without<NpcHpFill>, Without<Player>),
    >,
    mut hp_bg_q: Query<
        (&NpcHpBg, &mut Visibility),
        (Without<NpcMark>, Without<NpcAnim>, Without<NpcLabel>, Without<NpcHpFill>, Without<Player>),
    >,
    mut hp_fill_q: Query<
        (&NpcHpFill, &mut Sprite, &mut Visibility),
        (Without<NpcMark>, Without<NpcAnim>, Without<NpcLabel>, Without<NpcHpBg>, Without<Player>),
    >,
) {
    let (hovered_id, targeted_id, player_pos, last_attack_skill) = match player_q.single() {
        Ok(p) => (p.hovered_npc, p.attack_target.or(p.talk_target), p.pos, p.last_attack_skill),
        Err(_) => (None, None, Vec2::ZERO, 53),
    };

    if let Some(list) = sync.fresh.take() {
        let by_id: HashMap<u32, &NetNpc> = list.iter().map(|n| (n.id, n)).collect();
        let mut mutated_ids: HashSet<u32> = HashSet::new();
        for (mark, _) in &root_q {
            if let Some(n) = by_id.get(&mark.id) {
                if mark.name != n.name || mark.elite != p0_ui::elite_rank_of(&n.name) {
                    mutated_ids.insert(mark.id);
                }
            }
        }
        registry.active.retain(|id, e| {
            if by_id.contains_key(id) && !mutated_ids.contains(id) {
                true
            } else {
                commands.entity(*e).despawn();
                false
            }
        });

        let mut moved_dir: HashMap<u32, usize> = HashMap::new();

        for (mut mark, mut tf) in &mut root_q {
            if let Some(n) = by_id.get(&mark.id) {
                let dx = n.x - mark.x;
                let dy = n.y - mark.y;
                if dx != 0 || dy != 0 {
                    moved_dir.insert(n.id, dir8_from_screen(dx as f32, dy as f32 * 0.5));
                }
                mark.x = n.x;
                mark.y = n.y;
                let target = Vec2::new(n.x as f32, n.y as f32);
                if (target - mark.render_pos).length() > 384.0 {
                    mark.render_pos = target;
                    tf.translation = Vec3::new(target.x, -target.y * 0.5, world::depth(target.y * 0.5));
                }
                mark.level = n.level;
                mark.hp = n.hp;
                mark.hp_max = n.hp_max;
                mark.action = n.action;
            }
        }
        for mut anim in &mut anim_q {
            if let Some(n) = by_id.get(&anim.id) {
                anim.cur_frame = n.cur_frame;
                anim.status_flags = n.status_flags;
                if n.action == NpcAction::Attack {
                    let dx = player_pos.x - n.x as f32;
                    let dy = (player_pos.y - n.y as f32) * 0.5;
                    if dx * dx + dy * dy > 1.0 {
                        anim.facing_dir = Some(dir8_from_screen(dx, dy));
                    }
                } else if let Some(&d) = moved_dir.get(&n.id) {
                    anim.facing_dir = Some(d);
                }
                if anim.action != n.action {
                    anim.action = n.action;
                    anim.anim_t = 0.0;
                    if n.action == NpcAction::Attack {
                        if let Some(res) = tables.res_type(anim.template) {
                            audio.play_npc_action(res, NpcAction::Attack);
                        }
                    }
                    if let Some(a) = npc_anim_for(&files, &tables, anim.template, n.action) {
                        anim.path = a.path;
                        anim.dirs = a.dirs;
                        anim.frame_secs = a.frame_secs;
                    }
                }
            }
        }

        for n in &list {
            if registry.active.contains_key(&n.id) {
                continue;
            }
            let anim = npc_anim_for(&files, &tables, n.template, n.action);
            let label_y = anim
                .as_ref()
                .and_then(|a| {
                    let spr = files.spr(&a.path)?;
                    let (_, cy) = spr.ref_spot();
                    let f0 = spr.frame((n.cur_frame.max(0) as usize) % spr.frames.len().max(1))?;
                    Some(((cy - f0.offset_y as i32) as f32 + 12.0).clamp(55.0, 95.0))
                })
                .unwrap_or(75.0);
            let phase = ((n.x.wrapping_mul(31) ^ n.y.wrapping_mul(17)) as u32 % 100) as f32 * 0.02;
            let elite = p0_ui::elite_rank_of(&n.name);
            let label_str = if n.kind == 0 {
                format!("{} Lv.{}", n.name, n.level)
            } else {
                n.name.clone()
            };
            let base_color = if n.kind == 0 {
                if elite > 0 {
                    Color::srgb(1.0, 0.86, 0.22)
                } else {
                    Color::srgb(1.0, 0.72, 0.72)
                }
            } else {
                Color::srgb(1.0, 1.0, 0.6)
            };

            let e = commands
                .spawn((
                    Transform::from_xyz(n.x as f32, -(n.y as f32) / 2.0, world::depth(n.y as f32 / 2.0)),
                    Visibility::Visible,
                    NpcMark {
                        id: n.id,
                        template: n.template,
                        kind: n.kind,
                        level: n.level,
                        elite,
                        hp: n.hp,
                        hp_max: n.hp_max,
                        action: n.action,
                        x: n.x,
                        y: n.y,
                        render_pos: Vec2::new(n.x as f32, n.y as f32),
                        name: n.name.clone(),
                    },
                ))
                .with_children(|parent| {
                    if n.kind == 0 && elite > 0 {
                        parent.spawn((
                            Sprite::default(),
                            bevy::sprite::Anchor::CENTER,
                            Transform::from_xyz(0.0, -4.0, -0.000038),
                            Visibility::Hidden,
                            p0_ui::NpcEliteAura {
                                npc_id: n.id,
                                elite,
                                t: phase,
                            },
                        ));
                    }
                    if let Some(a) = anim {
                        parent.spawn((
                            Sprite::default(),
                            bevy::sprite::Anchor::TOP_LEFT,
                            Transform::default(),
                            Visibility::Hidden,
                            NpcAnim {
                                id: n.id,
                                template: n.template,
                                action: n.action,
                                status_flags: n.status_flags,
                                path: a.path,
                                cur_frame: n.cur_frame,
                                facing_dir: None,
                                dirs: a.dirs,
                                frame_secs: a.frame_secs,
                                phase,
                                anim_t: 0.0,
                            },
                        ));
                    } else {
                        parent.spawn((
                            Sprite::from_color(Color::srgb(0.95, 0.8, 0.2), Vec2::new(10.0, 20.0)),
                            bevy::sprite::Anchor::BOTTOM_CENTER,
                        ));
                    }
                    if n.kind == 0 {
                        let hp_vis = if n.action != NpcAction::Dead {
                            Visibility::Inherited
                        } else {
                            Visibility::Hidden
                        };
                        let (bar_w, bar_color) = if elite > 0 {
                            (62.0, Color::srgb(1.0, 0.74, 0.12))
                        } else {
                            (42.0, Color::srgb(0.88, 0.16, 0.16))
                        };
                        let init_ratio = (n.hp as f32 / n.hp_max.max(1) as f32).clamp(0.0, 1.0);
                        parent.spawn((
                            Sprite::from_color(Color::srgba(0.05, 0.05, 0.05, 0.85), Vec2::new(bar_w + 2.0, 5.0)),
                            bevy::sprite::Anchor::CENTER,
                            Transform::from_xyz(0.0, label_y - 11.0, 148.0),
                            hp_vis,
                            NpcHpBg(n.id),
                        ));
                        parent.spawn((
                            Sprite::from_color(
                                bar_color,
                                Vec2::new((bar_w * init_ratio).max(1.0), 3.0),
                            ),
                            bevy::sprite::Anchor::CENTER_LEFT,
                            Transform::from_xyz(-bar_w * 0.5, label_y - 11.0, 149.0),
                            if n.action != NpcAction::Dead && n.hp > 0 {
                                Visibility::Inherited
                            } else {
                                Visibility::Hidden
                            },
                            NpcHpFill { id: n.id, max_w: bar_w },
                        ));
                    }
                    parent.spawn((
                        WorldText::new(label_str, 12, base_color),
                        Transform::from_xyz(0.0, label_y, 150.0),
                        NpcLabel { id: n.id },
                    ));
                })
                .id();
            registry.active.insert(n.id, e);
        }
    }

    let state_by_id: HashMap<u32, (i32, i32, NpcAction, i16, i32, i32, usize, u8)> = root_q
        .iter()
        .map(|(m, _)| (m.id, (m.hp, m.hp_max, m.action, m.kind, m.render_pos.x as i32, m.render_pos.y as i32, m.template, m.elite)))
        .collect();

    ui_state.target = targeted_id.or(hovered_id).and_then(|tid| {
        root_q
            .iter()
            .find(|(m, _)| m.id == tid && m.kind == 0 && m.action != NpcAction::Dead)
            .map(|(m, _)| hud_ui::TargetInfo {
                name: m.name.clone(),
                level: m.level,
                hp: m.hp,
                hp_max: m.hp_max,
            })
    });

    for (lbl, mut label) in &mut label_q {
        let Some(&(_, _, action, kind, _, _, _, elite)) = state_by_id.get(&lbl.id) else { continue };
        let color = if action == NpcAction::Dead {
            Color::srgba(0.65, 0.65, 0.65, 0.7)
        } else if targeted_id == Some(lbl.id) || hovered_id == Some(lbl.id) {
            if kind == 0 {
                Color::srgb(1.0, 0.35, 0.25)
            } else {
                Color::srgb(0.55, 1.0, 0.55)
            }
        } else if kind == 0 {
            if elite > 0 {
                Color::srgb(1.0, 0.86, 0.22)
            } else {
                Color::srgb(1.0, 0.72, 0.72)
            }
        } else {
            Color::srgb(1.0, 1.0, 0.6)
        };
        recolor(&mut label, color);
    }

    for (bg, mut vis) in &mut hp_bg_q {
        if let Some(&(_, _, action, _, _, _, _, _)) = state_by_id.get(&bg.0) {
            let show = action != NpcAction::Dead;
            *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
        }
    }
    for (fill, mut sp, mut vis) in &mut hp_fill_q {
        if let Some(&(hp, hp_max, action, _, _, _, _, _)) = state_by_id.get(&fill.id) {
            let show = action != NpcAction::Dead;
            *vis = if show && hp > 0 { Visibility::Inherited } else { Visibility::Hidden };
            let ratio = (hp as f32 / hp_max.max(1) as f32).clamp(0.0, 1.0);
            sp.custom_size = Some(Vec2::new((fill.max_w * ratio).max(1.0), 3.0));
        }
    }

    // Authentic `vt_blood.ini` floating damage/Miss popups (outlined text, rises ~80px over 1.6s).
    let mut spawn_float = |wx: f32, wy: f32, msg: String, color: Color, px: u32| {
        commands.spawn((
            WorldText::new(msg, px, color),
            bevy::sprite::Anchor::CENTER,
            Transform::from_xyz(wx, wy, 210.0),
            FloatingText { ttl: 1.6, max_ttl: 1.6 },
        ));
    };

    for ev in sync.combat_events.drain(..) {
        match ev {
            CombatEvent::Hit { id, dmg } => {
                if let Some(&(_, _, _, _, nx, ny, tpl, _)) = state_by_id.get(&id) {
                    if let Some(res) = tables.res_type(tpl) {
                        audio.play_npc_action(res, NpcAction::Hurt);
                    }
                    actions
                        .pending_hit_impacts
                        .push((last_attack_skill, Vec2::new(nx as f32, ny as f32)));
                    let (col, px) = if dmg >= 400 {
                        (Color::srgb(1.0, 0.42, 0.12), 21)
                    } else {
                        (Color::srgb(1.0, 0.92, 0.25), 18)
                    };
                    spawn_float(nx as f32, -(ny as f32) * 0.5 + 68.0, format!("-{dmg}"), col, px);
                }
            }
            CombatEvent::Miss { id } => {
                if let Some(&(_, _, _, _, nx, ny, _, _)) = state_by_id.get(&id) {
                    spawn_float(nx as f32, -(ny as f32) * 0.5 + 68.0, "Miss".into(), Color::srgb(0.92, 0.92, 0.92), 16);
                }
            }
            CombatEvent::Kill { id, exp, levels } => {
                let npc = state_by_id.get(&id).copied();
                if let Some((_, _, _, _, _, _, tpl, _)) = npc {
                    if let Some(res) = tables.res_type(tpl) {
                        audio.play_npc_action(res, NpcAction::Dead);
                    }
                }
                // Same column, stacked: level-up sits above EXP so the two lines stay centered.
                let player_wy = -player_pos.y * 0.5;
                if exp > 0 {
                    let (fx, fy) = if levels > 0 {
                        (player_pos.x, player_wy)
                    } else if let Some((_, _, _, _, nx, ny, _, _)) = npc {
                        (nx as f32, -(ny as f32) * 0.5)
                    } else {
                        (player_pos.x, player_wy)
                    };
                    spawn_float(fx, fy + 88.0, format!("+{exp} EXP"), Color::srgb(0.45, 1.0, 0.45), 16);
                }
                if levels > 0 {
                    spawn_float(player_pos.x, player_wy + 108.0, "THĂNG CẤP!".into(), Color::srgb(1.0, 0.88, 0.2), 16);
                }
            }
            CombatEvent::PlayerHit { npc_id, dmg } => {
                if let Ok(mut p) = player_q.single_mut() {
                    p.hurt_flash_t = 0.22;
                    p.sitting = false;
                }
                audio.play_player_oneshot(PlayerAction::Hurt);
                if let Some(&(_, _, _, _, _, _, tpl, _)) = state_by_id.get(&npc_id) {
                    if let Some(res) = tables.res_type(tpl) {
                        audio.play_npc_action(res, NpcAction::Attack);
                    }
                }
                spawn_float(player_pos.x, -player_pos.y * 0.5 + 84.0, format!("-{dmg}"), Color::srgb(1.0, 0.22, 0.22), 18);
            }
            CombatEvent::PlayerMiss { npc_id } => {
                if let Some(&(_, _, _, _, _, _, tpl, _)) = state_by_id.get(&npc_id) {
                    if let Some(res) = tables.res_type(tpl) {
                        audio.play_npc_action(res, NpcAction::Attack);
                    }
                }
                spawn_float(player_pos.x, -player_pos.y * 0.5 + 84.0, "Miss".into(), Color::srgb(0.80, 0.90, 1.0), 16);
            }
        }
    }
}

fn interpolate_npcs(time: Res<Time>, mut q: Query<(&mut NpcMark, &mut Transform)>) {
    let dt = time.delta_secs().min(0.05);
    let alpha = 1.0 - (-14.0 * dt).exp();
    for (mut mark, mut tf) in &mut q {
        let target = Vec2::new(mark.x as f32, mark.y as f32);
        let delta = target - mark.render_pos;
        if delta.length_squared() < 0.25 {
            mark.render_pos = target;
        } else {
            mark.render_pos += delta * alpha;
        }
        tf.translation = Vec3::new(
            mark.render_pos.x,
            -mark.render_pos.y * 0.5,
            world::depth(mark.render_pos.y * 0.5),
        );
    }
}

fn map_obj_label_color(hovered: bool) -> Color {
    if hovered {
        Color::srgb(0.55, 1.0, 0.55)
    } else {
        Color::srgb(1.0, 0.94, 0.55)
    }
}

fn sync_map_objs(
    mut commands: Commands,
    mut map_objs: ResMut<MapObjs>,
    obj_cat: Res<ObjCatalog>,
    files: Res<Files>,
    mut cache: ResMut<AnimCache>,
    mut images: ResMut<Assets<Image>>,
    mut label_q: Query<(&MapObjLabel, &mut WorldText)>,
) {
    if let Some(list) = map_objs.fresh.take() {
        let wanted: HashSet<u32> = list.iter().map(|o| o.id).collect();
        map_objs.active.retain(|id, e| {
            if wanted.contains(id) {
                true
            } else {
                commands.entity(*e).despawn();
                false
            }
        });
        map_objs.positions.clear();
        map_objs.cursors.clear();
        for o in &list {
            map_objs.positions.insert(o.id, Vec2::new(o.x as f32, o.y as f32));
            if let Some(&mode) = obj_cat.cursors.get(&o.data_id) {
                map_objs.cursors.insert(o.id, mode);
            }
        }

        for o in &list {
            if map_objs.active.contains_key(&o.id) {
                continue;
            }
            let base_color = map_obj_label_color(map_objs.hovered_obj == Some(o.id));
            let spr_info = obj_cat
                .images
                .get(&o.data_id)
                .and_then(|p| files.spr(p).map(|spr| (p.clone(), spr)));
            let label_y = spr_info
                .as_ref()
                .and_then(|(_, spr)| {
                    let dirs = (spr.directions as usize).max(1);
                    let fpd = (spr.frames.len() / dirs).max(1);
                    let dir_idx = (o.dir.max(0) as usize) % dirs;
                    let frame_idx = (dir_idx * fpd).min(spr.frames.len().saturating_sub(1));
                    let (_, cy) = spr.ref_spot();
                    let f = spr.frame(frame_idx)?;
                    Some(((cy - f.offset_y as i32) as f32 + 12.0).clamp(55.0, 120.0))
                })
                .or_else(|| obj_cat.heights.get(&o.data_id).copied())
                .unwrap_or(75.0);
            let e = commands
                .spawn((
                    Transform::from_xyz(
                        o.x as f32,
                        -(o.y as f32) * 0.5,
                        world::depth(o.y as f32 * 0.5) - 0.0001,
                    ),
                    Visibility::Visible,
                    MapObjRoot,
                ))
                .with_children(|parent| {
                    if let Some((ref path, spr)) = spr_info {
                        let dirs = (spr.directions as usize).max(1);
                        let fpd = (spr.frames.len() / dirs).max(1);
                        let dir_idx = (o.dir.max(0) as usize) % dirs;
                        let frame_idx = (dir_idx * fpd).min(spr.frames.len().saturating_sub(1));
                        let mut sp = Sprite::default();
                        let mut tf = Transform::default();
                        let mut vis = Visibility::Hidden;
                        apply_spr_frame(
                            &spr,
                            path,
                            frame_idx,
                            0.0,
                            &mut cache,
                            &mut images,
                            &mut sp,
                            &mut tf,
                            &mut vis,
                        );
                        parent.spawn((sp, bevy::sprite::Anchor::TOP_LEFT, tf, vis));
                    } else {
                        parent.spawn((
                            Sprite::from_color(base_color, Vec2::new(16.0, 16.0)),
                            bevy::sprite::Anchor::CENTER,
                            Transform::from_xyz(0.0, 8.0, 0.0),
                        ));
                    }
                    parent.spawn((
                        WorldText::new(o.name.clone(), 12, base_color),
                        Transform::from_xyz(0.0, label_y, 148.0),
                        MapObjLabel { id: o.id },
                    ));
                })
                .id();
            map_objs.active.insert(o.id, e);
        }
    }

    for (lbl, mut label) in &mut label_q {
        recolor(&mut label, map_obj_label_color(map_objs.hovered_obj == Some(lbl.id)));
    }
}

fn drop_label_color(hovered: bool, is_money: bool, quality: u8) -> Color {
    if hovered {
        Color::srgb(1.0, 1.0, 0.35)
    } else if is_money || quality >= 2 {
        Color::srgb(1.0, 0.86, 0.22)
    } else if quality > 0 {
        Color::srgb(0.45, 0.82, 1.0)
    } else {
        Color::WHITE
    }
}

fn sync_ground_drops(
    mut commands: Commands,
    mut loot: ResMut<GroundLoot>,
    obj_cat: Res<ObjCatalog>,
    files: Res<Files>,
    mut cache: ResMut<AnimCache>,
    mut images: ResMut<Assets<Image>>,
    mut label_q: Query<(&GroundDropLabel, &mut WorldText)>,
) {
    if let Some(list) = loot.fresh.take() {
        let wanted: HashSet<u32> = list.iter().map(|d| d.id).collect();
        loot.active.retain(|id, e| {
            if wanted.contains(id) {
                true
            } else {
                commands.entity(*e).despawn();
                false
            }
        });
        loot.positions.clear();
        loot.meta.clear();
        for d in &list {
            loot.positions.insert(d.id, Vec2::new(d.x as f32, d.y as f32));
            loot.meta.insert(d.id, (d.is_money, d.quality));
        }

        for d in &list {
            if loot.active.contains_key(&d.id) {
                continue;
            }
            let img_opt = obj_cat
                .images
                .get(&d.obj_idx)
                .and_then(|p| files.spr(p).and_then(|spr| cache.get_or_insert(&mut images, p, &spr, 0)));
            let base_color = drop_label_color(loot.hovered_drop == Some(d.id), d.is_money, d.quality);
            let e = commands
                .spawn((
                    Transform::from_xyz(
                        d.x as f32,
                        -(d.y as f32) * 0.5,
                        world::depth(d.y as f32 * 0.5) - 0.0002,
                    ),
                    Visibility::Visible,
                    GroundDropRoot,
                ))
                .with_children(|parent| {
                    if let Some(img) = img_opt {
                        parent.spawn((
                            Sprite::from_image(img),
                            bevy::sprite::Anchor::CENTER,
                            Transform::from_xyz(0.0, 6.0, 0.0),
                        ));
                    } else {
                        parent.spawn((
                            Sprite::from_color(base_color, Vec2::new(12.0, 12.0)),
                            bevy::sprite::Anchor::CENTER,
                            Transform::from_xyz(0.0, 6.0, 0.0)
                                .with_rotation(Quat::from_rotation_z(std::f32::consts::FRAC_PI_4)),
                        ));
                    }
                    parent.spawn((
                        WorldText::new(d.name.clone(), 12, base_color),
                        Transform::from_xyz(0.0, 24.0, 145.0),
                        GroundDropLabel {
                            id: d.id,
                            is_money: d.is_money,
                            quality: d.quality,
                        },
                    ));
                })
                .id();
            loot.active.insert(d.id, e);
        }
    }

    for (lbl, mut label) in &mut label_q {
        recolor(&mut label, drop_label_color(loot.hovered_drop == Some(lbl.id), lbl.is_money, lbl.quality));
    }
}

fn sync_player_hp_bar(
    f: Res<Form>,
    stats: Res<hud_ui::PlayerStats>,
    player_res: Res<PlayerRes>,
    player_q: Query<&Player>,
    mut bg_q: Query<&mut Transform, (With<PlayerHpBg>, Without<PlayerHpFill>, Without<PlayerNameTag>)>,
    mut fill_q: Query<(&PlayerHpFill, &mut Sprite, &mut Transform, &mut Visibility), (Without<PlayerHpBg>, Without<PlayerNameTag>)>,
    mut name_q: Query<(&mut Transform, &mut WorldText), (With<PlayerNameTag>, Without<PlayerHpBg>, Without<PlayerHpFill>)>,
) {
    if !f.in_game {
        return;
    }
    let (sit_drop, jump_h) = player_q
        .single()
        .map(|p| {
            let sit = if p.sitting && !p.moving && p.attack_anim_t <= 0.0 && p.jump.is_none() {
                let frac = (p.anim_t / player_res.cycle_secs(PlayerAction::Sit).max(0.1)).clamp(0.0, 1.0);
                if frac >= 0.8 { 26.0 } else { 0.0 }
            } else {
                0.0
            };
            let jh = p.jump.as_ref().map(JumpMotion::height).unwrap_or(0.0);
            (sit, jh)
        })
        .unwrap_or((0.0, 0.0));
    let hp_y = 71.0 - sit_drop + jump_h;
    let name_y = 82.0 - sit_drop + jump_h;
    for mut tf in &mut bg_q {
        tf.translation.y = hp_y;
    }
    let name_color = hud_ui::camp_name_color(stats.cur_camp);
    for (mut tf, mut tc) in &mut name_q {
        tf.translation.y = name_y;
        recolor(&mut tc, name_color);
    }
    let ratio = (stats.hp as f32 / stats.hp_max.max(1) as f32).clamp(0.0, 1.0);
    let color = if ratio > 0.5 {
        Color::srgb(0.22, 0.84, 0.34)
    } else if ratio > 0.25 {
        Color::srgb(0.92, 0.68, 0.18)
    } else {
        Color::srgb(0.90, 0.20, 0.20)
    };
    for (fill, mut sp, mut tf, mut vis) in &mut fill_q {
        tf.translation.y = hp_y;
        *vis = if stats.hp > 0 { Visibility::Inherited } else { Visibility::Hidden };
        sp.custom_size = Some(Vec2::new((fill.max_w * ratio).max(1.0), 3.0));
        sp.color = color;
    }
}

fn animate_npcs(
    time: Res<Time>,
    files: Res<Files>,
    mut cache: ResMut<AnimCache>,
    mut images: ResMut<Assets<Image>>,
    mut q: Query<(&mut NpcAnim, &mut Sprite, &mut Transform, &mut Visibility)>,
) {
    let dt = time.delta_secs();
    for (mut anim, mut sp, mut tf, mut vis) in &mut q {
        anim.anim_t += dt;
        let Some(spr) = files.spr(&anim.path) else { continue };
        let dirs = anim.dirs.max(spr.directions as usize).max(1);
        let fpd = (spr.frames.len() / dirs).max(1);
        let dir = if let Some(d) = anim.facing_dir {
            d % dirs
        } else if anim.cur_frame >= 0 {
            (anim.cur_frame as usize / fpd) % dirs
        } else {
            0
        };
        let local_frame = if anim.action == NpcAction::Dead {
            ((anim.anim_t / anim.frame_secs) as usize).min(fpd - 1)
        } else {
            (((anim.anim_t + anim.phase) / anim.frame_secs) as usize) % fpd
        };
        let frame_idx = dir * fpd + local_frame;
        apply_spr_frame(&spr, &anim.path, frame_idx, 0.0, &mut cache, &mut images, &mut sp, &mut tf, &mut vis);
        // Apply elemental status tint (bit 0 = Poison dark tint, bit 1 = Cold blue tint)
        if (anim.status_flags & 1) != 0 {
            sp.color = Color::srgb(0.18, 0.24, 0.18);
        } else if (anim.status_flags & 2) != 0 {
            sp.color = Color::srgb(0.65, 0.85, 1.0);
        } else {
            sp.color = Color::WHITE;
        }
    }
}

fn animate_floating_text(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut FloatingText, &mut Transform, &mut WorldText)>,
) {
    let dt = time.delta_secs();
    for (e, mut ft, mut tf, mut label) in &mut q {
        ft.ttl -= dt;
        if ft.ttl <= 0.0 {
            commands.entity(e).despawn();
        } else {
            tf.translation.y += 50.0 * dt;
            let u = (ft.ttl / ft.max_ttl).clamp(0.0, 1.0);
            let a = (u * 2.2).min(1.0);
            label.color = label.color.with_alpha(a);
        }
    }
}

/// "Thoát game" in the Esc menu: leave the GameServer and go back to the login screen,
/// like the original `KUiESCDlg` exit button (`GOI_EXIT_GAME` + `KUiInit::OpenWindow`).
/// Runs in `PostUpdate`, after every `Update` command has been applied.
fn return_to_login(world: &mut World) {
    if !world.resource::<esc_menu::EscMenuState>().exit_requested {
        return;
    }

    // The GameServer saves and unlocks the role when it gets "quit".
    let bishop_addr = world.resource::<Form>().bishop_addr.clone();
    {
        let net = world.resource::<Net>();
        let _ = net.tx.send("quit".into());
        let _ = net.tx.send(format!("::connect {bishop_addr}"));
        let _ = net.tx.send(SKIP_ECHO.into());
    }

    // Despawn everything spawned since entering the game (map, NPCs, player, in-game UI).
    let keep = std::mem::take(&mut world.resource_mut::<PreGameEntities>().0);
    let mut roots = world.query_filtered::<Entity, (
        Without<ChildOf>,
        Without<Window>,
        Without<bevy::window::Monitor>,
        Without<Camera>,
        Without<bevy::ecs::observer::Observer>,
        // Bevy keeps each resource on an entity of its own.
        Without<bevy::ecs::resource::IsResource>,
    )>();
    let doomed: Vec<Entity> = roots.iter(world).filter(|e| !keep.contains(e)).collect();
    for e in doomed {
        if let Ok(em) = world.get_entity_mut(e) {
            em.despawn();
        }
    }
    let mut cams = world.query_filtered::<&mut Transform, With<Camera2d>>();
    for mut t in cams.iter_mut(world) {
        t.translation = Vec3::ZERO;
    }

    // Per-session state back to its startup value. Static catalogs and caches stay loaded.
    world.insert_resource(Sync::default());
    world.insert_resource(NpcRegistry::default());
    world.insert_resource(RemotePlayers::default());
    world.insert_resource(TradeUiState::default());
    world.insert_resource(hud_ui::PlayerStats::default());
    world.insert_resource(hud_ui::InGameUiState::default());
    world.insert_resource(hud_ui::HudActions::default());
    world.insert_resource(minimap::MinimapState::default());
    world.insert_resource(pathfind::PathGrid::default());
    world.insert_resource(inv_ui::InventoryState::default());
    world.insert_resource(MapObjs::default());
    world.insert_resource(GroundLoot::default());
    world.insert_resource(dialog_ui::DialogState::default());
    world.insert_resource(quest_ui::QuestJournalState::default());
    world.insert_resource(jx_features::WorldMapState::default());
    world.insert_resource(jx_features::ShopState::default());
    world.insert_resource(chat_ui::ChatState::default());
    world.insert_resource(p0_ui::P0State::default());
    world.insert_resource(ui_manager::UiPointerState::default());
    world.insert_resource(world::MapView::default());
    world.insert_resource(esc_menu::EscMenuState::default());
    world.insert_resource(team_ui::TeamState::default());
    world.insert_resource(char_ui::CharSelectState::default());

    {
        let mut f = world.resource_mut::<Form>();
        f.in_game = false;
        f.started = false;
        f.spawn = None;
        f.role.clear();
        f.account.clear();
        f.password.clear();
        f.incoming_roles.clear();
        f.auto_enter = false;
        f.handoff_in_flight = false;
        f.reauth_after_handoff_fail = false;
        f.skip_echoes += 1;
        f.notice = None;
        f.phase = char_ui::LoginPhase::Login;
    }

    let mut audio = world.resource_mut::<audio::Audio>();
    audio.play_ui(audio::UiSound::WndOpenClose);
    audio.play_title_music();
}

fn autologin(mut f: ResMut<Form>, net: Res<Net>) {
    f.frame += 1;
    if f.frame == 30 {
        if let Some((a, p)) = f.auto.take() {
            f.account = a;
            f.password = p;
            f.auto_enter = std::env::var("JX_PHASE").as_deref() != Ok("select")
                && (std::env::var_os("JX_SHOT").is_some() || std::env::var_os("JX_AUTOENTER").is_some());
            pregame_ui::submit(&mut f, &net);
        }
    }
}

fn shot(
    mut commands: Commands,
    mut f: ResMut<Form>,
    view: Res<world::MapView>,
    registry: Res<NpcRegistry>,
    stats: Res<hud_ui::PlayerStats>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok(path) = std::env::var("JX_SHOT") else { return };
    let ready = if std::env::var("JX_PHASE").as_deref() == Ok("select") {
        f.phase == char_ui::LoginPhase::CharSelect || (f.frame > 200 && f.notice.is_some())
    } else if std::env::var("JX_AUTOLOGIN").is_ok() {
        f.in_game && view.loaded.len() >= 9 && !registry.active.is_empty() && stats.synced && !stats.skills.is_empty()
    } else {
        f.frame > 60
    };
    if f.shot_at.is_none() && ready {
        f.shot_at = Some(f.frame + 20);
    }
    if !f.shot_taken && f.shot_at.is_some_and(|s| f.frame >= s) {
        f.shot_taken = true;
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    }
    if f.shot_at.is_some_and(|s| f.frame > s + 30) {
        exit.write(AppExit::Success);
    }
    if f.frame > 1500 {
        exit.write(AppExit::Success);
    }
}

fn sync_remote_players(
    mut commands: Commands,
    f: Res<Form>,
    mut remote: ResMut<RemotePlayers>,
    mut marks: Query<&mut RemotePlayerMark>,
) {
    if !f.in_game {
        return;
    }
    let Some(list) = remote.fresh.take() else {
        return;
    };
    let mut seen: HashSet<u32> = HashSet::with_capacity(list.len());
    for rp in list {
        seen.insert(rp.id);
        let pos = Vec2::new(rp.x as f32, rp.y as f32);
        remote.positions.insert(rp.id, pos);
        if let Some(&ent) = remote.active.get(&rp.id) {
            if let Ok(mut m) = marks.get_mut(ent) {
                let delta = pos - m.target_pos;
                if delta.length() > 2.0 {
                    m.dir = dir8_from_screen(delta.x, -delta.y / 2.0);
                    m.move_grace = 0.22;
                }
                m.target_pos = pos;
                m.horse = rp.horse;
                m.mstate = rp.mstate;
                m.run_speed = rp.run_speed;
                m.helm = rp.helm;
                m.armor = rp.armor;
                m.weapon = rp.weapon;
                m.sex = rp.sex;
                m.gold = rp.gold;
            }
            continue;
        }
        let ent = commands
            .spawn((
                Transform::from_xyz(pos.x, -pos.y / 2.0, world::depth(pos.y / 2.0) + 0.0001),
                Visibility::Visible,
                RemotePlayerMark {
                    id: rp.id,
                    target_pos: pos,
                    render_pos: pos,
                    horse: rp.horse,
                    mstate: rp.mstate,
                    run_speed: rp.run_speed,
                    helm: rp.helm,
                    armor: rp.armor,
                    weapon: rp.weapon,
                    sex: rp.sex,
                    gold: rp.gold,
                    dir: 0,
                    anim_t: 0.0,
                    move_grace: 0.0,
                },
            ))
            .with_children(|parent| {
                parent.spawn((
                    Sprite::default(),
                    bevy::sprite::Anchor::TOP_LEFT,
                    Transform::default(),
                    Visibility::Hidden,
                    RemotePlayerAura(rp.id),
                ));
                parent.spawn((
                    Sprite::default(),
                    bevy::sprite::Anchor::TOP_LEFT,
                    Transform::default(),
                    Visibility::Hidden,
                    RemotePlayerShadow(rp.id),
                ));
                for part_id in PLAYER_PARTS {
                    parent.spawn((
                        Sprite::default(),
                        bevy::sprite::Anchor::TOP_LEFT,
                        Transform::default(),
                        Visibility::Hidden,
                        RemotePlayerPart(rp.id, part_id),
                    ));
                }
                parent.spawn((
                    WorldText::new(format!("{} (Lv.{})", rp.name, rp.level), 12, hud_ui::camp_name_color(rp.camp)),
                    bevy::sprite::Anchor::BOTTOM_CENTER,
                    Transform::from_xyz(0.0, 76.0, 150.0),
                    RemotePlayerName(rp.id),
                ));
            })
            .id();
        remote.active.insert(rp.id, ent);
    }

    let gone: Vec<u32> = remote
        .active
        .keys()
        .copied()
        .filter(|id| !seen.contains(id))
        .collect();
    for id in gone {
        remote.positions.remove(&id);
        remote.camps.remove(&id);
        if let Some(ent) = remote.active.remove(&id) {
            commands.entity(ent).despawn();
        }
    }
}

fn sync_remote_player_name_colors(
    remote: Res<RemotePlayers>,
    mut labels: Query<(&RemotePlayerName, &mut WorldText)>,
) {
    for (name, mut label) in &mut labels {
        let camp = remote.camps.get(&name.0).copied().unwrap_or(0);
        recolor(&mut label, hud_ui::camp_name_color(camp));
    }
}

fn animate_remote_players(
    time: Res<Time>,
    f: Res<Form>,
    files: Res<Files>,
    player_res: Res<PlayerRes>,
    mut cache: ResMut<AnimCache>,
    mut images: ResMut<Assets<Image>>,
    mut marks: Query<
        (&mut RemotePlayerMark, &mut Transform),
        (Without<RemotePlayerPart>, Without<RemotePlayerAura>, Without<RemotePlayerShadow>),
    >,
    mut shadows: Query<
        (&RemotePlayerShadow, &mut Sprite, &mut Transform, &mut Visibility),
        (Without<RemotePlayerPart>, Without<RemotePlayerAura>),
    >,
    mut parts: Query<
        (&RemotePlayerPart, &mut Sprite, &mut Transform, &mut Visibility),
        (Without<RemotePlayerAura>, Without<RemotePlayerShadow>),
    >,
    mut auras: Query<
        (&RemotePlayerAura, &mut Sprite, &mut Transform, &mut Visibility),
        (Without<RemotePlayerPart>, Without<RemotePlayerShadow>),
    >,
) {
    if !f.in_game {
        return;
    }
    let dt = time.delta_secs().min(0.05);
    let mut state_map: HashMap<u32, (PlayerAction, usize, f32, bool, bool, npcres::PlayerAppearance)> =
        HashMap::new();

    for (mut m, mut tf) in &mut marks {
        m.anim_t += dt;
        m.move_grace = (m.move_grace - dt).max(0.0);
        let diff = m.target_pos - m.render_pos;
        let dist = diff.length();
        let is_walk = m.mstate == "walk";
        let cur_speed = if is_walk { 5 } else { m.run_speed.max(10) };

        if dist > 600.0 {
            m.render_pos = m.target_pos;
        } else if dist > 1.5 {
            m.dir = dir8_from_screen(diff.x, -diff.y / 2.0);
            // Match authentic game step speed, gently accelerating only if lagging behind
            let catchup = if dist > 90.0 { (dist / 90.0).min(1.6) } else { 1.0 };
            let step_vec = hud_ui::scene_step(diff, cur_speed, dt * catchup);
            if step_vec.length() >= dist {
                m.render_pos = m.target_pos;
            } else {
                m.render_pos += step_vec;
            }
        } else {
            m.render_pos = m.target_pos;
        }

        tf.translation = Vec3::new(
            m.render_pos.x,
            -m.render_pos.y / 2.0,
            world::depth(m.render_pos.y / 2.0) + 0.0001,
        );

        let moving_anim = dist > 1.5 || m.move_grace > 0.0 || m.mstate == "run" || m.mstate == "walk";
        let action = if moving_anim {
            if is_walk { PlayerAction::Walk } else { PlayerAction::Run }
        } else if m.mstate == "sit" {
            PlayerAction::Sit
        } else {
            PlayerAction::Stand
        };

        let (base_speed, anim_speed) = match action {
            PlayerAction::Walk => (5.0, 5.0),
            PlayerAction::Run => (10.0, cur_speed as f32),
            _ => (1.0, 1.0),
        };
        let cycle = (player_res.cycle_secs(action) * base_speed / anim_speed).max(0.1);
        let frac = if action == PlayerAction::Sit {
            (m.anim_t / cycle).clamp(0.0, 0.999)
        } else {
            (m.anim_t / cycle).rem_euclid(1.0)
        };
        let horse_idx = if m.horse { Some(1) } else { None };
        let appearance = player_res.appearance_from_equipped(m.helm, m.armor, m.weapon, horse_idx, m.sex);
        state_map.insert(m.id, (action, m.dir, frac, m.horse, m.gold, appearance));
    }

    for (aura, mut sp, mut tf, mut vis) in &mut auras {
        let has_gold = state_map.get(&aura.0).is_some_and(|s| s.4);
        if has_gold {
            if let Some(spr) = files.spr(GOLDEN_HALO_SPR) {
                let n = spr.frames.len().max(1);
                let fi = ((time.elapsed_secs() * 10.0) as usize) % n;
                sp.color = Color::srgba(1.35, 1.15, 0.42, 0.92);
                apply_spr_frame(
                    &spr,
                    GOLDEN_HALO_SPR,
                    fi,
                    -0.000038,
                    &mut cache,
                    &mut images,
                    &mut sp,
                    &mut tf,
                    &mut vis,
                );
                continue;
            }
        }
        *vis = Visibility::Hidden;
    }

    for (sh, mut sp, mut tf, mut vis) in &mut shadows {
        let Some(&(action, dir, frac, horse, _gold, appearance)) = state_map.get(&sh.0) else {
            continue;
        };
        let Some(path) = player_res.shadow_path(action, appearance.weapon, horse, appearance.sex) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let Some(spr) = files.spr(path) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let dirs = (spr.directions as usize).max(1);
        let fpd = (spr.frames.len() / dirs).max(1);
        let frame_idx = (dir % dirs) * fpd + (((frac * fpd as f32) as usize) % fpd);
        apply_spr_frame(&spr, path, frame_idx, -0.00004, &mut cache, &mut images, &mut sp, &mut tf, &mut vis);
    }

    for (part, mut sp, mut tf, mut vis) in &mut parts {
        let Some(&(action, dir, frac, _horse, _gold, appearance)) = state_map.get(&part.0) else {
            continue;
        };
        let rank = player_res.layer_rank_for(appearance.sex, dir, part.1);
        let z = -0.00003 + rank as f32 * 0.000005;
        let Some(path) = player_res.part_path(action, part.1, appearance) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let Some(spr) = files.spr(path) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let dirs = (spr.directions as usize).max(1);
        let fpd = (spr.frames.len() / dirs).max(1);
        let frame_idx = (dir % dirs) * fpd + (((frac * f32::from(fpd as u16)) as usize) % fpd);
        apply_spr_frame(&spr, path, frame_idx, z, &mut cache, &mut images, &mut sp, &mut tf, &mut vis);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_the_game_removes_the_scene_but_no_resource() {
        #[derive(Resource)]
        struct MadeInGame;

        let mut world = World::new();
        let (tx, _cmds) = std::sync::mpsc::channel();
        let (_replies, rx) = std::sync::mpsc::channel();
        world.insert_resource(Net { tx, rx: Mutex::new(rx) });
        world.insert_resource(Form { in_game: true, ..Default::default() });
        world.insert_resource(audio::Audio::silent());
        world.init_resource::<esc_menu::EscMenuState>();
        world.resource_mut::<esc_menu::EscMenuState>().exit_requested = true;
        let before = world.spawn_empty().id();
        world.insert_resource(PreGameEntities([before].into_iter().collect()));
        let scene = world.spawn_empty().id();
        world.insert_resource(MadeInGame);

        return_to_login(&mut world);
        assert!(world.get_entity(before).is_ok());
        assert!(world.get_entity(scene).is_err());
        assert!(world.contains_resource::<MadeInGame>());
        assert!(!world.resource::<Form>().in_game);
    }
}
