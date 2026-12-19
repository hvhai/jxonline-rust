//! Screens that create a character (`bevy::ui`), and the character data the choice screen shares:
//! 1. `NativePlace` (`UiSelNativePlace`) — 5 starter villages with preview JPGs & lore
//! 2. `CharCreate` (`UiNewPlayer`) — Male/Female portraits, Five Elements selection + authentic gender locks, name & starter stats
//!
//! `CharSelect` itself is drawn by `pregame_ui`.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use jx_role::{normalize_series_sex, series_starter_stats, MAX_ROLES_PER_ACCOUNT};
use jx_spr::Spr;

use crate::bitmap_font::BitmapText;
use crate::audio::{Audio, UiSound};
use crate::files::{full_frame_image, rgba_image, Files};
use crate::{Form, Net};

const BG_BACKDROP: Color = Color::srgba(0.02, 0.02, 0.025, 0.72);
const BG_PANEL: Color = Color::srgba(0.065, 0.058, 0.050, 0.92);
const BG_HEADER: Color = Color::srgb_u8(34, 28, 22);
const BG_CARD: Color = Color::srgba(0.105, 0.092, 0.078, 0.90);
const BG_CARD_SEL: Color = Color::srgba(0.185, 0.148, 0.098, 0.96);
const BG_CARD_HOVER: Color = Color::srgba(0.145, 0.122, 0.090, 0.94);
const BG_CARD_DISABLED: Color = Color::srgba(0.07, 0.065, 0.06, 0.65);
const BG_BTN: Color = Color::srgb_u8(46, 39, 31);
const BG_BTN_HOVER: Color = Color::srgb_u8(76, 63, 45);
const BG_BTN_PRESS: Color = Color::srgb_u8(32, 26, 20);
const BG_BTN_PRIMARY: Color = Color::srgb_u8(54, 78, 46);
const BG_BTN_PRIMARY_HOVER: Color = Color::srgb_u8(72, 106, 60);
const BG_BTN_DISABLED: Color = Color::srgb_u8(34, 31, 28);
const BORDER_GOLD: Color = Color::srgb_u8(186, 149, 86);
const BORDER_GOLD_HI: Color = Color::srgb_u8(248, 214, 124);
const BORDER_DIM: Color = Color::srgb_u8(88, 74, 54);
const TEXT_MAIN: Color = Color::srgb_u8(244, 235, 218);
const TEXT_DIM: Color = Color::srgb_u8(168, 156, 136);
const TEXT_GOLD: Color = Color::srgb_u8(248, 216, 120);
const TEXT_JADE: Color = Color::srgb_u8(132, 230, 144);
const TEXT_WARN: Color = Color::srgb_u8(246, 186, 92);
const TEXT_ERR: Color = Color::srgb_u8(248, 126, 118);

const SERIES_CN: [&str; 5] = ["金", "木", "水", "火", "土"];
const SERIES_INI_KEYS: [&str; 5] = ["Gold", "Wood", "Water", "Fire", "Earth"];
const SERIES_SPR_SUFFIX: [&str; 5] = ["金", "木", "水", "火", "土"];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LoginPhase {
    #[default]
    Start,
    SelServer,
    Login,
    CharSelect,
    NativePlace,
    CharCreate,
    InGame,
}

#[derive(Clone, Debug)]
pub struct RoleEntry {
    pub name: String,
    pub series: u8,
    pub sex: i32,
    pub level: i32,
}

#[derive(Clone, Debug)]
pub struct NativePlaceEntry {
    pub id: i32,
    pub name_vi: String,
    pub desc_vi: String,
}

pub struct PortraitClip {
    pub frames: Vec<Handle<Image>>,
    pub frame_secs: f32,
    pub aspect: f32,
}

#[derive(Resource, Default)]
pub struct CharUiAssets {
    pub bg_login2: Option<Handle<Image>>,
    pub places: Vec<NativePlaceEntry>,
    pub place_images: HashMap<i32, Handle<Image>>,
    pub series_icons: [Option<(Handle<Image>, Handle<Image>)>; 5],
    pub voices: [[Option<String>; 2]; 5],
    pub portraits: HashMap<(u8, i32, u8), Option<PortraitClip>>,
}

pub(crate) fn load_jpg_image(
    files: &Files,
    images: &mut Assets<Image>,
    vpath: &str,
) -> Option<Handle<Image>> {
    let bytes = files.read(vpath)?;
    let img = Image::from_buffer(
        &bytes,
        ImageType::Extension("jpg"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::default(),
    )
    .ok()?;
    Some(images.add(img))
}

fn translate_village(id: i32, fallback_name: &str) -> (String, String) {
    match id {
        53 => (
            "Ba Lăng Huyện".into(),
            "Thị trấn thanh bình bên bờ hồ Động Đình, dân phong thượng võ dưới sự bảo hộ của Thiên Vương Bang.".into(),
        ),
        20 => (
            "Giang Tân Thôn".into(),
            "Ngôi làng ven sông Trường Giang tấp nập bước chân giang hồ, khách điếm và bến thuyền luôn nhộn nhịp.".into(),
        ),
        99 => (
            "Vĩnh Lạc Trấn".into(),
            "Thị trấn nằm giữa thung lũng quanh năm nắng gió, nổi tiếng với nghề khai khoáng và rèn đúc.".into(),
        ),
        100 => (
            "Chu Tiên Trấn".into(),
            "Phong cảnh hữu tình với suối nguồn trong mát, tiếng tiêu sáo hòa cùng gió núi quanh năm.".into(),
        ),
        101 => (
            "Đạo Hương Thôn".into(),
            "Ngôi làng sông nước phương Nam cây cối xanh tươi, mùa gặt tỏa ngát hương lúa chín khắp vùng.".into(),
        ),
        _ => (
            format!("{fallback_name} ({id})"),
            "Tân Thủ Thôn khởi đầu hành trình giang hồ.".into(),
        ),
    }
}

fn decode_portrait_clip(spr: &Spr, images: &mut Assets<Image>) -> Option<PortraitClip> {
    if spr.frames.is_empty() {
        return None;
    }
    let cw = spr.width as i32;
    let ch = spr.height as i32;
    if cw <= 0 || ch <= 0 {
        return None;
    }

    let mut min_x = cw;
    let mut min_y = ch;
    let mut max_x = -1i32;
    let mut max_y = -1i32;

    for f in &spr.frames {
        let fw = f.width as i32;
        let fh = f.height as i32;
        let ox = f.offset_x as i32;
        let oy = f.offset_y as i32;
        for sy in 0..fh {
            let py = oy + sy;
            if py < 0 || py >= ch {
                continue;
            }
            for sx in 0..fw {
                let px = ox + sx;
                if px < 0 || px >= cw {
                    continue;
                }
                let a = f.rgba[(sy as usize * fw as usize + sx as usize) * 4 + 3];
                if a > 0 {
                    min_x = min_x.min(px);
                    min_y = min_y.min(py);
                    max_x = max_x.max(px);
                    max_y = max_y.max(py);
                }
            }
        }
    }

    if max_x < min_x || max_y < min_y {
        return None;
    }
    let x0 = (min_x - 8).max(0);
    let y0 = (min_y - 8).max(0);
    let x1 = (max_x + 9).min(cw);
    let y1 = (max_y + 9).min(ch);
    let box_w = (x1 - x0).max(1) as usize;
    let box_h = (y1 - y0).max(1) as usize;

    let mut handles = Vec::with_capacity(spr.frames.len());
    for f in &spr.frames {
        let mut buf = vec![0u8; box_w * box_h * 4];
        let fw = f.width as i32;
        let fh = f.height as i32;
        let ox = f.offset_x as i32;
        let oy = f.offset_y as i32;
        for sy in 0..fh {
            let py = oy + sy;
            if py < y0 || py >= y1 {
                continue;
            }
            let dy = (py - y0) as usize;
            for sx in 0..fw {
                let px = ox + sx;
                if px < x0 || px >= x1 {
                    continue;
                }
                let dx = (px - x0) as usize;
                let src = (sy as usize * fw as usize + sx as usize) * 4;
                let dst = (dy * box_w + dx) * 4;
                buf[dst..dst + 4].copy_from_slice(&f.rgba[src..src + 4]);
            }
        }
        handles.push(images.add(rgba_image(box_w as u32, box_h as u32, buf)));
    }

    let frame_secs = (spr.interval.clamp(60, 220) as f32) / 1000.0;
    Some(PortraitClip {
        frames: handles,
        frame_secs,
        aspect: box_w as f32 / box_h as f32,
    })
}

impl CharUiAssets {
    pub fn load(files: &Files, images: &mut Assets<Image>) -> Self {
        let mut out = Self::default();
        out.bg_login2 = load_jpg_image(files, images, r"\Spr\Ui3\登入界面\登入-底图2.jpg");

        if let Some(txt) = files.text("settings/NativePlaceList.ini") {
            let sections = crate::ui::parse_ini(&txt);
            let count = sections
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case("List"))
                .and_then(|s| s.num("Count"))
                .unwrap_or(5.0) as usize;
            for idx in 0..count {
                let sec_name = idx.to_string();
                let Some(sec) = sections.iter().find(|s| s.name == sec_name) else {
                    continue;
                };
                let Some(id) = sec.num("Id").map(|v| v as i32) else {
                    continue;
                };
                let raw_name = sec.str("Name").unwrap_or("").trim();
                let img_vpath = sec.str("Img").unwrap_or("").trim().to_string();
                let (name_vi, desc_vi) = translate_village(id, raw_name);
                if !img_vpath.is_empty() {
                    if let Some(h) = load_jpg_image(files, images, &img_vpath) {
                        out.place_images.insert(id, h);
                    }
                }
                out.places.push(NativePlaceEntry {
                    id,
                    name_vi,
                    desc_vi,
                });
            }
        }
        if out.places.is_empty() {
            for id in [53, 20, 99, 100, 101] {
                let (name_vi, desc_vi) = translate_village(id, "");
                out.places.push(NativePlaceEntry {
                    id,
                    name_vi,
                    desc_vi,
                });
            }
        }

        for (i, suffix) in SERIES_SPR_SUFFIX.iter().enumerate() {
            let vpath = format!(r"\Spr\Ui3\登入界面\新建角色按钮\登入-新建角色－{suffix}.spr");
            if let Some(spr) = files.spr(&vpath) {
                if let (Some(f0), Some(f1)) =
                    (full_frame_image(&spr, 0), full_frame_image(&spr, 1))
                {
                    out.series_icons[i] = Some((images.add(f0), images.add(f1)));
                }
            }
        }

        if let Some(txt) = files.text("Ui/五行.ini") {
            let sections = crate::ui::parse_ini(&txt);
            for (i, sec_key) in SERIES_INI_KEYS.iter().enumerate() {
                let Some(sec) = sections.iter().find(|s| s.name.eq_ignore_ascii_case(sec_key)) else {
                    continue;
                };
                if let Some(m) = sec.str("SelSound_m") {
                    let vp = m.trim().to_string();
                    if files.exists(&vp) {
                        out.voices[i][0] = Some(vp);
                    }
                }
                if let Some(f) = sec.str("SelSound_f") {
                    let vp = f.trim().to_string();
                    if files.exists(&vp) {
                        out.voices[i][1] = Some(vp);
                    }
                }
            }
        }

        out
    }

    pub fn get_portrait(
        &mut self,
        files: &Files,
        images: &mut Assets<Image>,
        series: u8,
        sex: i32,
        pose: u8,
    ) -> Option<&PortraitClip> {
        let (_, norm_sex) = normalize_series_sex(series, sex);
        let key = (series.min(4), norm_sex, pose.min(2));
        if !self.portraits.contains_key(&key) {
            let el = SERIES_CN[key.0 as usize];
            let g = if key.1 != 0 { "女" } else { "男" };
            let vpath = format!(r"\Spr\Ui3\登入界面\选存档人物\角色_{el}_{g}_{}.spr", key.2);
            let clip = files
                .spr(&vpath)
                .and_then(|spr| decode_portrait_clip(&spr, images));
            self.portraits.insert(key, clip);
        }
        self.portraits.get(&key).and_then(|o| o.as_ref())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CharBtnKind {
    NativeOk,
    NativeCancel,
    Village(usize),
    ConfirmCreate,
    CancelCreate,
    Series(u8),
    Sex(i32),
}

#[derive(Resource)]
pub struct CharSelectState {
    pub roles: Vec<RoleEntry>,
    pub selected: usize,
    pub selected_place_idx: usize,
    pub new_name: String,
    pub new_series: u8,
    pub new_sex: i32,
    pub status: String,
    pub is_error: bool,
    pub busy: bool,
    pub spawned: bool,
    pub input_cooldown: u8,
    pub anim_time: f32,
    pub slot_click_anim: [Option<f32>; MAX_ROLES_PER_ACCOUNT],
    pub create_click_anim: f32,
    pub last_voice_key: Option<(u8, i32)>,
    pub last_village_click: Option<(usize, f32)>,
    pub hover_btn: Option<CharBtnKind>,
}

impl Default for CharSelectState {
    fn default() -> Self {
        Self {
            roles: Vec::new(),
            selected: 0,
            selected_place_idx: 0,
            new_name: String::new(),
            new_series: 1, // Mộc default
            new_sex: 0,    // Nam default
            status: String::new(),
            is_error: false,
            busy: false,
            spawned: false,
            input_cooldown: 0,
            anim_time: 0.0,
            slot_click_anim: [None; MAX_ROLES_PER_ACCOUNT],
            create_click_anim: 0.0,
            last_voice_key: None,
            last_village_click: None,
            hover_btn: None,
        }
    }
}

impl CharSelectState {
    pub fn set_status(&mut self, msg: impl Into<String>, is_error: bool) {
        self.status = msg.into();
        self.is_error = is_error;
    }

    pub fn clamp_selected(&mut self) {
        if self.roles.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.roles.len() {
            self.selected = self.roles.len() - 1;
        }
    }

    pub fn selected_role(&self) -> Option<&RoleEntry> {
        self.roles.get(self.selected)
    }

    pub fn series_allows_sex(series: u8, sex: i32) -> bool {
        match series.min(4) {
            0 => sex == 0,
            2 => sex != 0,
            _ => true,
        }
    }

    pub fn apply_series(&mut self, series: u8) {
        let (norm_series, norm_sex) = normalize_series_sex(series, self.new_sex);
        self.new_series = norm_series;
        self.new_sex = norm_sex;
        self.create_click_anim = 2.0;
    }
}

#[derive(Component)]
pub struct CharSelectUi;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaneKind {
    NativePlace,
    Create,
}

#[derive(Component)]
pub struct CharPane(PaneKind);

#[derive(Component)]
pub struct CharActionBtn(pub CharBtnKind);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CharPortraitKind {
    PlacePreview,
    CreateGender(i32),
}

#[derive(Component, Clone, Copy)]
pub struct CoverBgImage {
    pub img_w: f32,
    pub img_h: f32,
}

pub fn cover_bg_node(win_w: f32, win_h: f32, img_w: f32, img_h: f32) -> Node {
    let w = win_w.max(1.0);
    let h = win_h.max(1.0);
    let scale = (w / img_w.max(1.0)).max(h / img_h.max(1.0));
    let target_w = img_w * scale;
    let target_h = img_h * scale;
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px((w - target_w) * 0.5),
        top: Val::Px((h - target_h) * 0.5),
        width: Val::Px(target_w),
        height: Val::Px(target_h),
        ..default()
    }
}

pub fn sync_cover_bg_images(
    win: Query<&Window>,
    mut q: Query<(&CoverBgImage, &mut Node)>,
) {
    let Some(w) = win.iter().next() else {
        return;
    };
    let win_w = w.width().max(1.0);
    let win_h = w.height().max(1.0);
    for (bg, mut node) in &mut q {
        let scale = (win_w / bg.img_w.max(1.0)).max(win_h / bg.img_h.max(1.0));
        let target_w = bg.img_w * scale;
        let target_h = bg.img_h * scale;
        node.width = Val::Px(target_w);
        node.height = Val::Px(target_h);
        node.left = Val::Px((win_w - target_w) * 0.5);
        node.top = Val::Px((win_h - target_h) * 0.5);
    }
}

#[derive(Component)]
pub struct CharPortraitTag(pub CharPortraitKind);

#[derive(Component)]
pub struct CharSeriesIcon(pub u8);

#[derive(Component)]
pub enum CharTextTag {
    HeaderTitle,
    AccountTitle,
    PlaceTitle,
    PlaceDesc,
    CreatePlaceLabel,
    GenderHint(i32),
    LoreAndStats,
    NameInput,
    Status,
    BtnLabel(CharBtnKind),
}

pub fn series_name(series: u8) -> &'static str {
    match series {
        0 => "Kim",
        1 => "Mộc",
        2 => "Thủy",
        3 => "Hỏa",
        4 => "Thổ",
        _ => "Mộc",
    }
}

fn series_color(series: u8) -> Color {
    match series {
        0 => Color::srgb_u8(255, 236, 152), // Kim
        1 => Color::srgb_u8(98, 240, 138),  // Mộc
        2 => Color::srgb_u8(116, 186, 255), // Thủy
        3 => Color::srgb_u8(255, 118, 72),  // Hỏa
        4 => Color::srgb_u8(242, 200, 152), // Thổ
        _ => TEXT_GOLD,
    }
}

fn series_faction_lore(series: u8) -> &'static str {
    match series {
        0 => "Hệ Kim (Nam): Gia nhập Thiếu Lâm (Chính) hoặc Thiên Vương (Trung). Sở trường cận chiến & ngoại công.",
        1 => "Hệ Mộc (Nam/Nữ): Gia nhập Đường Môn (Trung) hoặc Ngũ Độc (Tà). Tinh thông ám khí, bẫy & độc công.",
        2 => "Hệ Thủy (Nữ): Gia nhập Nga My (Chính) hoặc Thúy Yên (Trung). Sở trường hỗ trợ hồi phục & băng công.",
        3 => "Hệ Hỏa (Nam/Nữ): Gia nhập Cái Bang (Chính) hoặc Thiên Nhẫn (Tà). Danh chấn Hàng Long Thập Bát Chưởng.",
        4 => "Hệ Thổ (Nam/Nữ): Gia nhập Võ Đang (Chính) hoặc Côn Lôn (Trung). Chuyên sâu nội công kiếm & đạo thuật.",
        _ => "",
    }
}

pub fn default_role_name(account: &str) -> String {
    let mut cleaned: String = account
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .take(20)
        .collect();
    if let Some(first) = cleaned.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    if cleaned.is_empty() {
        "HiepKhach".to_string()
    } else {
        cleaned
    }
}

pub fn play_role_voice(
    char_ui: &mut CharSelectState,
    assets: &CharUiAssets,
    audio: &Audio,
    series: u8,
    sex: i32,
) {
    let (s, sx) = normalize_series_sex(series, sex);
    if let Some(vp) = &assets.voices[s as usize][sx as usize] {
        audio.play_select_voice(vp);
    }
    char_ui.last_voice_key = Some((s, sx));
}

fn spawn_btn(
    parent: &mut ChildSpawnerCommands,
    kind: CharBtnKind,
    label: &str,
    w: Val,
    h: f32,
    font_px: f32,
    bg: Color,
) {
    parent
        .spawn((
            Node {
                width: w,
                height: Val::Px(h),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.5)),
                border_radius: BorderRadius::all(Val::Px(7.0)),
                ..default()
            },
            BackgroundColor(bg),
            BorderColor::all(BORDER_GOLD),
            CharActionBtn(kind),
        ))
        .with_children(|b| {
            b.spawn((
                BitmapText::label(label, font_px, TEXT_GOLD),
                CharTextTag::BtnLabel(kind),
            ));
        });
}

fn spawn_char_screen(
    commands: &mut Commands,
    assets: &CharUiAssets,
    win_w: f32,
    win_h: f32,
) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                overflow: Overflow::clip(),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(BG_BACKDROP),
            GlobalZIndex(40),
            CharSelectUi,
        ))
        .with_children(|root| {
            if let Some(bg) = &assets.bg_login2 {
                root.spawn((
                    ImageNode::new(bg.clone()),
                    cover_bg_node(win_w, win_h, 800.0, 600.0),
                    CoverBgImage { img_w: 800.0, img_h: 600.0 },
                ));
            }

            root.spawn((
                Node {
                    width: Val::Px(766.0),
                    max_width: Val::Percent(96.0),
                    max_height: Val::Px(582.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    padding: UiRect::all(Val::Px(12.0)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(12.0)),
                    ..default()
                },
                BackgroundColor(BG_PANEL),
                BorderColor::all(BORDER_GOLD),
            ))
            .with_children(|panel| {
                // Header bar
                panel
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(36.0),
                            padding: UiRect::axes(Val::Px(12.0), Val::Px(4.0)),
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            border: UiRect::bottom(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(7.0)),
                            ..default()
                        },
                        BackgroundColor(BG_HEADER),
                        BorderColor::all(BORDER_DIM),
                    ))
                    .with_children(|hdr| {
                        hdr.spawn((
                            BitmapText::label("", 17.0, TEXT_GOLD),
                            CharTextTag::HeaderTitle,
                        ));
                        hdr.spawn((
                            BitmapText::label("", 13.0, TEXT_JADE),
                            CharTextTag::AccountTitle,
                        ));
                    });

                // ===========================================================
                // Pane 1: NativePlace (Chọn Thôn Sinh Ra)
                // ===========================================================
                panel
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(10.0),
                            display: Display::None,
                            ..default()
                        },
                        CharPane(PaneKind::NativePlace),
                    ))
                    .with_children(|np| {
                        np.spawn(Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(384.0),
                            column_gap: Val::Px(12.0),
                            ..default()
                        })
                        .with_children(|cols| {
                            // Left: Village preview + description
                            cols.spawn((
                                Node {
                                    width: Val::Px(464.0),
                                    height: Val::Percent(100.0),
                                    padding: UiRect::all(Val::Px(10.0)),
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(8.0),
                                    border: UiRect::all(Val::Px(1.5)),
                                    border_radius: BorderRadius::all(Val::Px(8.0)),
                                    ..default()
                                },
                                BackgroundColor(BG_CARD),
                                BorderColor::all(BORDER_DIM),
                            ))
                            .with_children(|left| {
                                left.spawn((
                                    Node {
                                        width: Val::Percent(100.0),
                                        height: Val::Px(246.0),
                                        justify_content: JustifyContent::Center,
                                        align_items: AlignItems::Center,
                                        border: UiRect::all(Val::Px(1.0)),
                                        border_radius: BorderRadius::all(Val::Px(6.0)),
                                        overflow: Overflow::clip(),
                                        ..default()
                                    },
                                    BackgroundColor(Color::BLACK),
                                    BorderColor::all(BORDER_GOLD),
                                ))
                                .with_children(|img_wrap| {
                                    img_wrap.spawn((
                                        ImageNode::default(),
                                        Node {
                                            width: Val::Px(440.0),
                                            height: Val::Px(242.0),
                                            ..default()
                                        },
                                        Visibility::Hidden,
                                        CharPortraitTag(CharPortraitKind::PlacePreview),
                                    ));
                                });

                                left.spawn(Node {
                                    width: Val::Percent(100.0),
                                    justify_content: JustifyContent::SpaceBetween,
                                    align_items: AlignItems::Center,
                                    ..default()
                                })
                                .with_children(|title_row| {
                                    title_row.spawn((
                                        BitmapText::label("", 16.0, TEXT_GOLD),
                                        CharTextTag::PlaceTitle,
                                    ));
                                });

                                left.spawn((
                                    BitmapText::label("", 13.0, TEXT_MAIN).wrapped(360.0),
                                    CharTextTag::PlaceDesc,
                                ));
                            });

                            // Right: 5 starter village buttons
                            cols.spawn((
                                Node {
                                    flex_grow: 1.0,
                                    height: Val::Percent(100.0),
                                    padding: UiRect::all(Val::Px(10.0)),
                                    flex_direction: FlexDirection::Column,
                                    row_gap: Val::Px(10.0),
                                    border: UiRect::all(Val::Px(1.5)),
                                    border_radius: BorderRadius::all(Val::Px(8.0)),
                                    ..default()
                                },
                                BackgroundColor(BG_CARD),
                                BorderColor::all(BORDER_DIM),
                            ))
                            .with_children(|right| {
                                right.spawn((
                                    BitmapText::label("Danh sách Tân Thủ Thôn:", 14.5, TEXT_GOLD),
                                ));

                                for (v_idx, place) in assets.places.iter().enumerate() {
                                    spawn_btn(
                                        right,
                                        CharBtnKind::Village(v_idx),
                                        &place.name_vi,
                                        Val::Percent(100.0),
                                        48.0,
                                        15.0,
                                        BG_BTN,
                                    );
                                }
                            });
                        });

                        np.spawn(Node {
                            width: Val::Percent(100.0),
                            justify_content: JustifyContent::SpaceBetween,
                            ..default()
                        })
                        .with_children(|row| {
                            spawn_btn(
                                row,
                                CharBtnKind::NativeCancel,
                                "Quay lại chọn nhân vật",
                                Val::Px(220.0),
                                40.0,
                                14.5,
                                BG_BTN,
                            );
                            spawn_btn(
                                row,
                                CharBtnKind::NativeOk,
                                "Tiếp tục tạo nhân vật >",
                                Val::Px(240.0),
                                40.0,
                                15.0,
                                BG_BTN_PRIMARY,
                            );
                        });
                    });

                // ===========================================================
                // Pane 2: CharCreate (Nam / Ngũ Hành / Nữ + Tên)
                // ===========================================================
                panel
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(7.0),
                            display: Display::None,
                            ..default()
                        },
                        CharPane(PaneKind::Create),
                    ))
                    .with_children(|cr| {
                        cr.spawn((
                            BitmapText::label("Thôn sinh ra: Ba Lăng Huyện", 13.5, TEXT_JADE),
                            CharTextTag::CreatePlaceLabel,
                        ));

                        // 3-column stage: Male | 5 Elements | Female
                        cr.spawn(Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(264.0),
                            column_gap: Val::Px(10.0),
                            align_items: AlignItems::Stretch,
                            ..default()
                        })
                        .with_children(|stage| {
                            // Male selector card (Sex 0)
                            stage
                                .spawn((
                                    Node {
                                        flex_grow: 1.0,
                                        flex_basis: Val::Px(0.0),
                                        height: Val::Percent(100.0),
                                        padding: UiRect::all(Val::Px(6.0)),
                                        flex_direction: FlexDirection::Column,
                                        justify_content: JustifyContent::SpaceBetween,
                                        align_items: AlignItems::Center,
                                        border: UiRect::all(Val::Px(2.0)),
                                        border_radius: BorderRadius::all(Val::Px(8.0)),
                                        ..default()
                                    },
                                    BackgroundColor(BG_CARD),
                                    BorderColor::all(BORDER_DIM),
                                    CharActionBtn(CharBtnKind::Sex(0)),
                                ))
                                .with_children(|m| {
                                    m.spawn((
                                        BitmapText::label("Nhân vật Nam", 14.5, TEXT_GOLD),
                                        CharTextTag::BtnLabel(CharBtnKind::Sex(0)),
                                    ));
                                    m.spawn(Node {
                                        width: Val::Percent(100.0),
                                        height: Val::Px(206.0),
                                        justify_content: JustifyContent::Center,
                                        align_items: AlignItems::Center,
                                        overflow: Overflow::clip(),
                                        ..default()
                                    })
                                    .with_children(|img_box| {
                                        img_box.spawn((
                                            ImageNode::default(),
                                            Node {
                                                width: Val::Px(150.0),
                                                height: Val::Px(200.0),
                                                ..default()
                                            },
                                            Visibility::Hidden,
                                            CharPortraitTag(CharPortraitKind::CreateGender(0)),
                                        ));
                                    });
                                    m.spawn((
                                        BitmapText::label("", 12.0, TEXT_WARN),
                                        CharTextTag::GenderHint(0),
                                    ));
                                });

                            // Center column: 5 Five Elements buttons
                            stage
                                .spawn(Node {
                                    width: Val::Px(168.0),
                                    height: Val::Percent(100.0),
                                    flex_direction: FlexDirection::Column,
                                    justify_content: JustifyContent::SpaceBetween,
                                    ..default()
                                })
                                .with_children(|els| {
                                    for s in 0..=4u8 {
                                        els.spawn((
                                            Node {
                                                width: Val::Percent(100.0),
                                                height: Val::Px(46.0),
                                                padding: UiRect::axes(Val::Px(10.0), Val::Px(2.0)),
                                                justify_content: JustifyContent::FlexStart,
                                                align_items: AlignItems::Center,
                                                column_gap: Val::Px(10.0),
                                                border: UiRect::all(Val::Px(1.5)),
                                                border_radius: BorderRadius::all(Val::Px(7.0)),
                                                ..default()
                                            },
                                            BackgroundColor(BG_BTN),
                                            BorderColor::all(BORDER_GOLD),
                                            CharActionBtn(CharBtnKind::Series(s)),
                                        ))
                                        .with_children(|b| {
                                            if let Some((ic, _)) = &assets.series_icons[s as usize] {
                                                b.spawn((
                                                    ImageNode::new(ic.clone()),
                                                    Node {
                                                        width: Val::Px(34.0),
                                                        height: Val::Px(34.0),
                                                        ..default()
                                                    },
                                                    CharSeriesIcon(s),
                                                ));
                                            }
                                            b.spawn((
                                                BitmapText::label(format!("Hệ {}", series_name(s)), 15.0, series_color(s)),
                                                CharTextTag::BtnLabel(CharBtnKind::Series(s)),
                                            ));
                                        });
                                    }
                                });

                            // Female selector card (Sex 1)
                            stage
                                .spawn((
                                    Node {
                                        flex_grow: 1.0,
                                        flex_basis: Val::Px(0.0),
                                        height: Val::Percent(100.0),
                                        padding: UiRect::all(Val::Px(6.0)),
                                        flex_direction: FlexDirection::Column,
                                        justify_content: JustifyContent::SpaceBetween,
                                        align_items: AlignItems::Center,
                                        border: UiRect::all(Val::Px(2.0)),
                                        border_radius: BorderRadius::all(Val::Px(8.0)),
                                        ..default()
                                    },
                                    BackgroundColor(BG_CARD),
                                    BorderColor::all(BORDER_DIM),
                                    CharActionBtn(CharBtnKind::Sex(1)),
                                ))
                                .with_children(|fem| {
                                    fem.spawn((
                                        BitmapText::label("Nhân vật Nữ", 14.5, TEXT_GOLD),
                                        CharTextTag::BtnLabel(CharBtnKind::Sex(1)),
                                    ));
                                    fem.spawn(Node {
                                        width: Val::Percent(100.0),
                                        height: Val::Px(206.0),
                                        justify_content: JustifyContent::Center,
                                        align_items: AlignItems::Center,
                                        overflow: Overflow::clip(),
                                        ..default()
                                    })
                                    .with_children(|img_box| {
                                        img_box.spawn((
                                            ImageNode::default(),
                                            Node {
                                                width: Val::Px(150.0),
                                                height: Val::Px(200.0),
                                                ..default()
                                            },
                                            Visibility::Hidden,
                                            CharPortraitTag(CharPortraitKind::CreateGender(1)),
                                        ));
                                    });
                                    fem.spawn((
                                        BitmapText::label("", 12.0, TEXT_WARN),
                                        CharTextTag::GenderHint(1),
                                    ));
                                });
                        });

                        // Lore + starter stats card
                        cr.spawn((
                            Node {
                                width: Val::Percent(100.0),
                                padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(7.0)),
                                ..default()
                            },
                            BackgroundColor(BG_CARD),
                            BorderColor::all(BORDER_DIM),
                        ))
                        .with_children(|prev| {
                            prev.spawn((
                                BitmapText::label("", 12.5, TEXT_MAIN).wrapped(520.0),
                                CharTextTag::LoreAndStats,
                            ));
                        });

                        // Name input + actions on compact footer rows
                        cr.spawn((
                            Node {
                                width: Val::Percent(100.0),
                                height: Val::Px(36.0),
                                padding: UiRect::axes(Val::Px(12.0), Val::Px(4.0)),
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(10.0),
                                border: UiRect::all(Val::Px(1.5)),
                                border_radius: BorderRadius::all(Val::Px(7.0)),
                                ..default()
                            },
                            BackgroundColor(BG_CARD),
                            BorderColor::all(BORDER_GOLD),
                        ))
                        .with_children(|box_n| {
                            box_n.spawn((
                                BitmapText::label("Tên nhân vật:", 14.0, TEXT_DIM),
                            ));
                            box_n.spawn((
                                BitmapText::label("_", 16.5, TEXT_GOLD),
                                CharTextTag::NameInput,
                            ));
                        });

                        cr.spawn(Node {
                            width: Val::Percent(100.0),
                            justify_content: JustifyContent::SpaceBetween,
                            ..default()
                        })
                        .with_children(|row| {
                            spawn_btn(
                                row,
                                CharBtnKind::CancelCreate,
                                "< Đổi thôn sinh ra",
                                Val::Px(210.0),
                                38.0,
                                14.5,
                                BG_BTN,
                            );
                            spawn_btn(
                                row,
                                CharBtnKind::ConfirmCreate,
                                "Xác nhận tạo nhân vật",
                                Val::Px(230.0),
                                38.0,
                                15.0,
                                BG_BTN_PRIMARY,
                            );
                        });
                    });

                // Status footer
                panel
                    .spawn(Node {
                        width: Val::Percent(100.0),
                        min_height: Val::Px(22.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|st| {
                        st.spawn((
                            BitmapText::label("", 13.0, TEXT_JADE).wrapped(700.0),
                            CharTextTag::Status,
                        ));
                    });
            });
        });
}

pub fn sync_char_screen_lifecycle(
    mut commands: Commands,
    win: Query<&Window>,
    f: Res<Form>,
    mut char_ui: ResMut<CharSelectState>,
    assets: Res<CharUiAssets>,
    char_q: Query<Entity, With<CharSelectUi>>,
) {
    let wanted = matches!(f.phase, LoginPhase::NativePlace | LoginPhase::CharCreate);
    if wanted && (!char_ui.spawned || char_q.is_empty()) {
        let (win_w, win_h) =
            win.iter().next().map(|w| (w.width(), w.height())).unwrap_or((1920.0, 1080.0));
        spawn_char_screen(&mut commands, &assets, win_w, win_h);
        char_ui.spawned = true;
    } else if !wanted && (char_ui.spawned || !char_q.is_empty()) {
        for e in &char_q {
            commands.entity(e).despawn();
        }
        char_ui.spawned = false;
    }
}

fn btn_active_in_phase(kind: CharBtnKind, phase: LoginPhase) -> bool {
    match phase {
        LoginPhase::NativePlace => matches!(
            kind,
            CharBtnKind::NativeOk | CharBtnKind::NativeCancel | CharBtnKind::Village(_)
        ),
        LoginPhase::CharCreate => matches!(
            kind,
            CharBtnKind::ConfirmCreate
                | CharBtnKind::CancelCreate
                | CharBtnKind::Series(_)
                | CharBtnKind::Sex(_)
        ),
        _ => false,
    }
}

fn enter_phase(f: &mut Form, char_ui: &mut CharSelectState, phase: LoginPhase) {
    f.phase = phase;
    char_ui.input_cooldown = 2;
    char_ui.hover_btn = None;
}

pub fn open_create_flow(f: &mut Form, char_ui: &mut CharSelectState) {
    if char_ui.busy {
        return;
    }
    if char_ui.roles.len() >= MAX_ROLES_PER_ACCOUNT {
        char_ui.set_status("Tài khoản đã đạt tối đa 3 nhân vật!", true);
        return;
    }
    if char_ui.new_name.is_empty() && char_ui.roles.is_empty() {
        char_ui.new_name = default_role_name(&f.account);
    } else if char_ui.roles.iter().any(|r| r.name == char_ui.new_name) {
        char_ui.new_name.clear();
    }
    char_ui.status.clear();
    enter_phase(f, char_ui, LoginPhase::NativePlace);
}

fn trigger_confirm_create(char_ui: &mut CharSelectState, assets: &CharUiAssets, net: &Net) {
    if char_ui.busy {
        return;
    }
    let trimmed = char_ui.new_name.trim().to_string();
    let count = trimmed.chars().count();
    if count == 0 || count > 20 || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        char_ui.set_status("Tên nhân vật phải dài 1..20 ký tự và không chứa dấu cách!", true);
        return;
    }
    let world_id = assets
        .places
        .get(char_ui.selected_place_idx)
        .map(|p| p.id)
        .unwrap_or(53);
    let (series, sex) = normalize_series_sex(char_ui.new_series, char_ui.new_sex);
    char_ui.busy = true;
    char_ui.set_status(format!("Đang tạo nhân vật {trimmed}..."), false);
    let _ = net.tx.send(format!("create {trimmed} {series} {sex} {world_id}"));
}

#[allow(clippy::too_many_arguments)]
pub fn update_char_select_input(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut key_ev: MessageReader<KeyboardInput>,
    mouse: Res<ButtonInput<MouseButton>>,
    win: Query<&Window>,
    mut f: ResMut<Form>,
    mut char_ui: ResMut<CharSelectState>,
    assets: Res<CharUiAssets>,
    net: Res<Net>,
    audio: Res<Audio>,
    btns_q: Query<(&CharActionBtn, &ComputedNode, &UiGlobalTransform)>,
) {
    if !matches!(
        f.phase,
        LoginPhase::NativePlace | LoginPhase::CharCreate
    ) {
        char_ui.hover_btn = None;
        return;
    }

    if char_ui.input_cooldown > 0 {
        char_ui.input_cooldown -= 1;
        key_ev.clear();
        return;
    }

    let now_s = time.elapsed_secs();
    let phys_cursor = win.iter().next().and_then(|w| w.physical_cursor_position());
    let prev_btn = char_ui.hover_btn;

    char_ui.hover_btn = phys_cursor.and_then(|pt| {
        btns_q.iter().find_map(|(btn, cn, tf)| {
            (btn_active_in_phase(btn.0, f.phase) && cn.size.x > 0.0 && cn.contains_point(*tf, pt))
                .then_some(btn.0)
        })
    });

    if char_ui.hover_btn.is_some() && char_ui.hover_btn != prev_btn {
        audio.play_ui(UiSound::OverOutgameBtn);
    }

    match f.phase {
        LoginPhase::NativePlace if !char_ui.busy => {
            let count = assets.places.len();
            if count > 0 {
                if keys.just_pressed(KeyCode::ArrowUp) {
                    char_ui.selected_place_idx = if char_ui.selected_place_idx == 0 {
                        count - 1
                    } else {
                        char_ui.selected_place_idx - 1
                    };
                    audio.play_ui(UiSound::OverOutgameBtn);
                } else if keys.just_pressed(KeyCode::ArrowDown) {
                    char_ui.selected_place_idx = (char_ui.selected_place_idx + 1) % count;
                    audio.play_ui(UiSound::OverOutgameBtn);
                }
            }
            if keys.just_pressed(KeyCode::Escape) {
                char_ui.status.clear();
                enter_phase(&mut f, &mut char_ui, LoginPhase::CharSelect);
                return;
            }
            if keys.just_pressed(KeyCode::Enter) {
                char_ui.status.clear();
                let s = char_ui.new_series;
                let sx = char_ui.new_sex;
                char_ui.create_click_anim = 2.0;
                enter_phase(&mut f, &mut char_ui, LoginPhase::CharCreate);
                play_role_voice(&mut char_ui, &assets, &audio, s, sx);
                return;
            }
        }
        LoginPhase::CharCreate if !char_ui.busy => {
            for e in key_ev.read() {
                if !e.state.is_pressed() {
                    continue;
                }
                match &e.logical_key {
                    Key::Backspace => {
                        char_ui.new_name.pop();
                    }
                    Key::Escape => {
                        char_ui.status.clear();
                        enter_phase(&mut f, &mut char_ui, LoginPhase::NativePlace);
                        return;
                    }
                    Key::Enter => {
                        trigger_confirm_create(&mut char_ui, &assets, &net);
                        return;
                    }
                    _ => {
                        if let Some(t) = &e.text {
                            for ch in t.chars().filter(|c| !c.is_control() && !c.is_whitespace()) {
                                if char_ui.new_name.chars().count() < 20 {
                                    char_ui.new_name.push(ch);
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }

    if !mouse.just_released(MouseButton::Left) {
        return;
    }

    let Some(clicked_btn) = char_ui.hover_btn else {
        return;
    };

    match clicked_btn {
        CharBtnKind::Village(v_idx) => {
            audio.play_ui(UiSound::WndOpenClose);
            if v_idx < assets.places.len() {
                let is_double = char_ui
                    .last_village_click
                    .is_some_and(|(prev, t)| prev == v_idx && (now_s - t) < 0.40);
                char_ui.last_village_click = Some((v_idx, now_s));
                char_ui.selected_place_idx = v_idx;
                if is_double {
                    char_ui.status.clear();
                    let s = char_ui.new_series;
                    let sx = char_ui.new_sex;
                    char_ui.create_click_anim = 2.0;
                    enter_phase(&mut f, &mut char_ui, LoginPhase::CharCreate);
                    play_role_voice(&mut char_ui, &assets, &audio, s, sx);
                }
            }
        }
        CharBtnKind::NativeOk => {
            audio.play_ui(UiSound::WndOpenClose);
            char_ui.status.clear();
            let s = char_ui.new_series;
            let sx = char_ui.new_sex;
            char_ui.create_click_anim = 2.0;
            enter_phase(&mut f, &mut char_ui, LoginPhase::CharCreate);
            play_role_voice(&mut char_ui, &assets, &audio, s, sx);
        }
        CharBtnKind::NativeCancel => {
            audio.play_ui(UiSound::WndOpenClose);
            char_ui.status.clear();
            enter_phase(&mut f, &mut char_ui, LoginPhase::CharSelect);
        }
        CharBtnKind::Series(s) => {
            if !char_ui.busy {
                char_ui.apply_series(s);
                let ns = char_ui.new_series;
                let nsx = char_ui.new_sex;
                play_role_voice(&mut char_ui, &assets, &audio, ns, nsx);
            }
        }
        CharBtnKind::Sex(sx) => {
            if !char_ui.busy && CharSelectState::series_allows_sex(char_ui.new_series, sx) {
                char_ui.new_sex = if sx != 0 { 1 } else { 0 };
                char_ui.create_click_anim = 2.0;
                let ns = char_ui.new_series;
                let nsx = char_ui.new_sex;
                play_role_voice(&mut char_ui, &assets, &audio, ns, nsx);
            }
        }
        CharBtnKind::ConfirmCreate => {
            audio.play_ui(UiSound::WndOpenClose);
            trigger_confirm_create(&mut char_ui, &assets, &net);
        }
        CharBtnKind::CancelCreate => {
            audio.play_ui(UiSound::WndOpenClose);
            if !char_ui.busy {
                char_ui.status.clear();
                enter_phase(&mut f, &mut char_ui, LoginPhase::NativePlace);
            }
        }
    }
}

fn fit_box(aspect: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    let asp = aspect.max(0.2);
    let mut w = max_h * asp;
    let mut h = max_h;
    if w > max_w {
        w = max_w;
        h = max_w / asp;
    }
    (w.max(20.0), h.max(20.0))
}

pub fn animate_char_portraits(
    time: Res<Time>,
    f: Res<Form>,
    files: Res<Files>,
    mut images: ResMut<Assets<Image>>,
    mut assets: ResMut<CharUiAssets>,
    mut char_ui: ResMut<CharSelectState>,
    mut imgs_q: Query<
        (&CharPortraitTag, &mut ImageNode, &mut Visibility, &mut Node),
        Without<CharPane>,
    >,
) {
    if !matches!(
        f.phase,
        LoginPhase::NativePlace | LoginPhase::CharCreate
    ) {
        return;
    }

    let dt = time.delta_secs();
    char_ui.anim_time += dt;
    if char_ui.create_click_anim > 0.0 {
        char_ui.create_click_anim = (char_ui.create_click_anim - dt).max(0.0);
    }

    let anim_t = char_ui.anim_time;
    let selected_series = char_ui.new_series;
    let selected_sex = char_ui.new_sex;
    let create_anim_active = char_ui.create_click_anim > 0.0;

    for (tag, mut img_node, mut vis, mut node) in &mut imgs_q {
        match tag.0 {
            CharPortraitKind::PlacePreview => {
                if f.phase != LoginPhase::NativePlace {
                    continue;
                }
                let place_id = assets
                    .places
                    .get(char_ui.selected_place_idx)
                    .map(|p| p.id)
                    .unwrap_or(53);
                if let Some(handle) = assets.place_images.get(&place_id) {
                    if img_node.image != *handle {
                        img_node.image = handle.clone();
                    }
                    node.width = Val::Px(440.0);
                    node.height = Val::Px(242.0);
                    *vis = Visibility::Inherited;
                } else {
                    *vis = Visibility::Hidden;
                }
            }
            CharPortraitKind::CreateGender(gx) => {
                if f.phase != LoginPhase::CharCreate {
                    continue;
                }
                if !CharSelectState::series_allows_sex(selected_series, gx) {
                    *vis = Visibility::Hidden;
                    continue;
                }
                let pose = if gx == selected_sex {
                    if create_anim_active {
                        1u8
                    } else {
                        0u8
                    }
                } else {
                    2u8
                };
                let Some(clip) =
                    assets.get_portrait(&files, &mut images, selected_series, gx, pose)
                else {
                    *vis = Visibility::Hidden;
                    continue;
                };
                let frame_idx =
                    ((anim_t / clip.frame_secs.max(0.04)) as usize) % clip.frames.len().max(1);
                if let Some(handle) = clip.frames.get(frame_idx) {
                    if img_node.image != *handle {
                        img_node.image = handle.clone();
                    }
                    let (w, h) = fit_box(clip.aspect, 240.0, 200.0);
                    node.width = Val::Px(w);
                    node.height = Val::Px(h);
                    *vis = Visibility::Inherited;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn sync_char_panes(
    f: Res<Form>,
    mouse: Res<ButtonInput<MouseButton>>,
    char_ui: Res<CharSelectState>,
    assets: Res<CharUiAssets>,
    mut panes_q: Query<(&CharPane, &mut Node), Without<CharPortraitTag>>,
    mut btns_q: Query<(&CharActionBtn, &mut BackgroundColor, &mut BorderColor)>,
    mut icons_q: Query<(&CharSeriesIcon, &mut ImageNode), Without<CharPortraitTag>>,
) {
    if !matches!(
        f.phase,
        LoginPhase::NativePlace | LoginPhase::CharCreate
    ) {
        return;
    }

    for (pane, mut node) in &mut panes_q {
        let show = matches!(
            (pane.0, f.phase),
            (PaneKind::NativePlace, LoginPhase::NativePlace)
                | (PaneKind::Create, LoginPhase::CharCreate)
        );
        node.display = if show { Display::Flex } else { Display::None };
    }

    let pressed = mouse.pressed(MouseButton::Left);

    for (btn, mut bg, mut border) in &mut btns_q {
        let hot = char_ui.hover_btn == Some(btn.0);
        let disabled = char_ui.busy
            || match btn.0 {
                CharBtnKind::Sex(sx) => !CharSelectState::series_allows_sex(char_ui.new_series, sx),
                _ => false,
            };

        let is_selected_choice = match btn.0 {
            CharBtnKind::Series(s) => char_ui.new_series == s,
            CharBtnKind::Sex(sx) => {
                char_ui.new_sex == sx && CharSelectState::series_allows_sex(char_ui.new_series, sx)
            }
            CharBtnKind::Village(idx) => char_ui.selected_place_idx == idx,
            _ => false,
        };

        bg.0 = if disabled {
            if matches!(btn.0, CharBtnKind::Sex(_)) {
                BG_CARD_DISABLED
            } else {
                BG_BTN_DISABLED
            }
        } else if hot && pressed {
            BG_BTN_PRESS
        } else {
            match btn.0 {
                CharBtnKind::ConfirmCreate | CharBtnKind::NativeOk => {
                    if hot { BG_BTN_PRIMARY_HOVER } else { BG_BTN_PRIMARY }
                }
                CharBtnKind::Sex(_) => {
                    if is_selected_choice {
                        BG_CARD_SEL
                    } else if hot {
                        BG_CARD_HOVER
                    } else {
                        BG_CARD
                    }
                }
                _ if is_selected_choice => BG_BTN_HOVER,
                _ => {
                    if hot { BG_BTN_HOVER } else { BG_BTN }
                }
            }
        };

        *border = BorderColor::all(if disabled {
            BORDER_DIM
        } else if is_selected_choice || hot {
            BORDER_GOLD_HI
        } else {
            BORDER_GOLD
        });
    }

    for (icon, mut img_node) in &mut icons_q {
        if let Some((f0, f1)) = &assets.series_icons[icon.0 as usize] {
            let want = if char_ui.new_series == icon.0 { f1 } else { f0 };
            if img_node.image != *want {
                img_node.image = want.clone();
            }
        }
    }
}

pub fn sync_char_texts(
    f: Res<Form>,
    char_ui: Res<CharSelectState>,
    assets: Res<CharUiAssets>,
    mut texts_q: Query<(&CharTextTag, &mut BitmapText)>,
) {
    if !matches!(
        f.phase,
        LoginPhase::NativePlace | LoginPhase::CharCreate
    ) {
        return;
    }

    let cur_place = assets.places.get(char_ui.selected_place_idx);

    for (tag, mut text) in &mut texts_q {
        match tag {
            CharTextTag::HeaderTitle => {
                let s = match f.phase {
                    LoginPhase::NativePlace => "Chọn Thôn Sinh Ra — Tân Thủ Thôn",
                    LoginPhase::CharCreate => "Tạo Nhân Vật Mới — Chọn Ngũ Hành",
                    _ => "",
                };
                if text.text != s {
                    text.text = s.to_string();
                }
            }
            CharTextTag::AccountTitle => {
                let s = format!(
                    "Tài khoản: {} ({}/{})",
                    f.account,
                    char_ui.roles.len(),
                    MAX_ROLES_PER_ACCOUNT
                );
                if text.text != s {
                    text.text = s;
                }
            }
            CharTextTag::PlaceTitle => {
                let s = cur_place
                    .map(|p| format!("{} (ID {})", p.name_vi, p.id))
                    .unwrap_or_default();
                if text.text != s {
                    text.text = s;
                }
            }
            CharTextTag::PlaceDesc => {
                let s = cur_place.map(|p| p.desc_vi.as_str()).unwrap_or("");
                if text.text != s {
                    text.text = s.to_string();
                }
            }
            CharTextTag::CreatePlaceLabel => {
                let place_name = cur_place
                    .map(|p| format!("{} (ID {})", p.name_vi, p.id))
                    .unwrap_or_else(|| "Ba Lăng Huyện (53)".to_string());
                let s = format!("Thôn sinh ra: {place_name}");
                if text.text != s {
                    text.text = s;
                }
            }
            CharTextTag::GenderHint(sx) => {
                let allowed = CharSelectState::series_allows_sex(char_ui.new_series, *sx);
                let s = if !allowed {
                    if *sx == 0 {
                        "Hệ Thủy chỉ có Nữ"
                    } else {
                        "Hệ Kim chỉ có Nam"
                    }
                } else if char_ui.new_sex == *sx {
                    "Đang chọn"
                } else {
                    "Bấm để chọn"
                };
                if text.text != s {
                    text.text = s.to_string();
                }
                text.color = if !allowed {
                    TEXT_ERR
                } else if char_ui.new_sex == *sx {
                    TEXT_JADE
                } else {
                    TEXT_DIM
                };
            }
            CharTextTag::LoreAndStats => {
                let (st, dx, vt, en, hp, mp) = series_starter_stats(char_ui.new_series);
                let s = format!(
                    "{}\nChỉ số gốc: SL {} · NL {} · TL 100 · SM {} · TP {} · SK {} · NC {}",
                    series_faction_lore(char_ui.new_series),
                    hp,
                    mp,
                    st,
                    dx,
                    vt,
                    en
                );
                if text.text != s {
                    text.text = s;
                }
            }
            CharTextTag::NameInput => {
                let s = format!("{}_", char_ui.new_name);
                if text.text != s {
                    text.text = s;
                }
            }
            CharTextTag::Status => {
                if text.text != char_ui.status {
                    text.text = char_ui.status.clone();
                }
                text.color = if char_ui.is_error { TEXT_ERR } else { TEXT_JADE };
            }
            CharTextTag::BtnLabel(kind) => {
                let dim = match kind {
                    CharBtnKind::Sex(sx) => {
                        !CharSelectState::series_allows_sex(char_ui.new_series, *sx)
                    }
                    _ => false,
                };
                text.color = if let CharBtnKind::Series(s) = kind {
                    if char_ui.busy {
                        TEXT_DIM
                    } else {
                        series_color(*s)
                    }
                } else if dim || char_ui.busy {
                    TEXT_DIM
                } else {
                    TEXT_GOLD
                };
            }
        }
    }
}
