//! In-game minimap (`*24.jpg` + `.wor` bounds), toggled between compact corner view
//! and expanded centered view with `Tab`.
//!
//! Original JX Online constants (`ScenePlaceMapC.h`):
//! - `MAP_SCALE_H = 16` scene units per minimap pixel horizontally
//! - `MAP_SCALE_V = 32` scene units per minimap pixel vertically
//! - Region dimensions: `512 x 1024` scene units (`32 x 32` minimap pixels per region)

use std::path::{Path, PathBuf};

use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;

use crate::bitmap_font::BitmapText;
use crate::audio::{Audio, UiSound};
use crate::dialog_ui::DialogState;
use crate::npcres::NpcAction;
use crate::ui_manager::{UiLayer, UiLayoutMetrics, UiPointerState, UiSurface, UiSurfaceKind};
use crate::world::MapView;
use crate::{Form, NpcMark, Player};

pub const MAP_SCALE_H: f32 = 16.0;
pub const MAP_SCALE_V: f32 = 32.0;
const REGION_SCENE_W: f32 = 512.0;
const REGION_SCENE_H: f32 = 1024.0;

const COMPACT_VP_W: f32 = 168.0;
const COMPACT_VP_H: f32 = 136.0;
const MAX_NPC_DOTS: usize = 64;
const MAX_PATH_DOTS: usize = 48;

const BG_PANEL: Color = Color::srgba(0.075, 0.068, 0.060, 0.94);
const BG_HEADER: Color = Color::srgb_u8(34, 28, 22);
const BG_VP: Color = Color::srgb_u8(16, 18, 16);
const BG_BTN: Color = Color::srgb_u8(48, 40, 31);
const BG_BTN_HOVER: Color = Color::srgb_u8(76, 62, 45);

const BORDER_GOLD: Color = Color::srgb_u8(186, 149, 86);
const BORDER_GOLD_HI: Color = Color::srgb_u8(244, 210, 126);
const BORDER_DIM: Color = Color::srgb_u8(88, 74, 54);

const TEXT_MAIN: Color = Color::srgb_u8(244, 235, 218);
const TEXT_MUTED: Color = Color::srgb_u8(182, 166, 140);
const TEXT_GOLD: Color = Color::srgb_u8(248, 216, 120);

const DOT_PLAYER: Color = Color::srgb_u8(255, 248, 120);
const DOT_TARGET: Color = Color::srgb_u8(86, 232, 186);
const DOT_NPC: Color = Color::srgb_u8(246, 214, 72);
const DOT_MONSTER: Color = Color::srgb_u8(236, 72, 64);

#[derive(Resource, Default)]
pub struct MinimapState {
    pub expanded: bool,
    pub loaded_dir: Option<PathBuf>,
    pub has_image: bool,
    pub image_handle: Handle<Image>,
    pub img_w: f32,
    pub img_h: f32,
    pub lt_scene_x: f32,
    pub lt_scene_y: f32,
    pub world_bounds: Option<(f32, f32, f32, f32)>,
    pub hover_coords: Option<(i32, i32)>,
    pub pending_move_target: Option<Vec2>,
    pub pending_move_coord: Option<(i32, i32)>,
    pub coord_input: String,
    pub coord_focused: bool,
    pub coord_consumed_key: bool,
    coord_box_hot: bool,
    go_was_hot: bool,
    /// Current viewport layout cached each frame for accurate mouse-to-scene mapping.
    vp_w: f32,
    vp_h: f32,
    scale: f32,
    offset_x: f32,
    offset_y: f32,
    toggle_was_hot: bool,
}

impl MinimapState {
    pub fn blocks_keyboard(&self) -> bool {
        self.coord_focused || self.coord_consumed_key
    }

    /// Convert scene coordinates `(sx, sy)` to minimap image pixel coordinates `(px, py)`.
    pub fn scene_to_map_px(&self, sx: f32, sy: f32) -> Vec2 {
        Vec2::new(
            (sx - self.lt_scene_x) / MAP_SCALE_H,
            (sy - self.lt_scene_y) / MAP_SCALE_V,
        )
    }

    /// Convert minimap image pixel coordinates `(px, py)` back to scene coordinates `(sx, sy)`.
    pub fn map_px_to_scene(&self, px: f32, py: f32) -> Vec2 {
        Vec2::new(
            self.lt_scene_x + px * MAP_SCALE_H,
            self.lt_scene_y + py * MAP_SCALE_V,
        )
    }

    /// Convert a local UI position inside the minimap viewport to scene coordinates.
    pub fn viewport_local_to_scene(&self, local: Vec2) -> Option<Vec2> {
        if !self.has_image || self.scale <= f32::EPSILON {
            return None;
        }
        let px = ((local.x - self.offset_x) / self.scale).clamp(0.0, self.img_w);
        let py = ((local.y - self.offset_y) / self.scale).clamp(0.0, self.img_h);
        Some(self.map_px_to_scene(px, py))
    }

    /// Compute `(vp_w, vp_h, scale, offset_x, offset_y)` for the current mode and player position.
    pub fn compute_layout(&self, win_w: f32, win_h: f32, player_pos: Vec2) -> (f32, f32, f32, f32, f32) {
        let img_w = self.img_w.max(1.0);
        let img_h = self.img_h.max(1.0);
        if self.expanded {
            let max_w = (win_w - 84.0).clamp(280.0, 760.0);
            let max_h = (win_h - 150.0).clamp(220.0, 540.0);
            let scale = (max_w / img_w).min(max_h / img_h).clamp(0.25, 1.5);
            let vp_w = (img_w * scale).round();
            let vp_h = (img_h * scale).round();
            (vp_w, vp_h, scale, 0.0, 0.0)
        } else {
            let vp_w = COMPACT_VP_W;
            let vp_h = COMPACT_VP_H;
            let scale = 1.0;
            let p_px = self.scene_to_map_px(player_pos.x, player_pos.y);
            let ox = if img_w <= vp_w {
                (vp_w - img_w) * 0.5
            } else {
                (vp_w * 0.5 - p_px.x).clamp(vp_w - img_w, 0.0)
            };
            let oy = if img_h <= vp_h {
                (vp_h - img_h) * 0.5
            } else {
                (vp_h * 0.5 - p_px.y).clamp(vp_h - img_h, 0.0)
            };
            (vp_w, vp_h, scale, ox, oy)
        }
    }
}

#[derive(Component)]
pub struct MinimapWrap;

#[derive(Component)]
pub struct MinimapRoot;

#[derive(Component)]
pub struct MinimapTitle;

#[derive(Component)]
pub struct MinimapToggleBtn;

#[derive(Component)]
pub struct MinimapWorldBtn;

#[derive(Component)]
pub struct MinimapToggleLabel;

#[derive(Component)]
pub struct MinimapViewport;

#[derive(Component)]
pub struct MinimapImage;

#[derive(Component)]
pub struct MinimapPlayerDot;

#[derive(Component)]
pub struct MinimapTargetDot;

#[derive(Component)]
pub struct MinimapNpcDot(pub usize);

#[derive(Component)]
pub struct MinimapPathDot(pub usize);

#[derive(Component)]
pub struct MinimapFooter;

#[derive(Component)]
pub struct MinimapCoordRow;

#[derive(Component)]
pub struct MinimapCoordBox;

#[derive(Component)]
pub struct MinimapCoordText;

#[derive(Component)]
pub struct MinimapGoBtn;

pub fn parse_coord_input(s: &str) -> Option<(i32, i32)> {
    let nums: Vec<i32> = s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<i32>().ok())
        .collect::<Option<Vec<_>>>()?;
    if nums.len() == 2 && nums[0] >= 0 && nums[1] >= 0 {
        Some((nums[0], nums[1]))
    } else {
        None
    }
}

fn parse_wor_bounds(wor_text: &str) -> Option<(f32, f32, f32, f32)> {
    let mut in_main = false;
    for raw in wor_text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_main = sec.eq_ignore_ascii_case("MAIN");
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if k.trim().eq_ignore_ascii_case("rect") {
            let nums: Vec<i32> = v
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter_map(|s| s.parse().ok())
                .collect();
            if nums.len() >= 4 {
                return Some((
                    nums[0] as f32 * REGION_SCENE_W,
                    nums[1] as f32 * REGION_SCENE_H,
                    (nums[2] + 1) as f32 * REGION_SCENE_W,
                    (nums[3] + 1) as f32 * REGION_SCENE_H,
                ));
            }
        }
    }
    None
}

fn parse_wor_lt_region(wor_text: &str) -> Option<(i32, i32)> {
    let mut in_main = false;
    let mut lt: Option<(i32, i32)> = None;
    let mut rect_lt: Option<(i32, i32)> = None;
    for raw in wor_text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_main = sec.eq_ignore_ascii_case("MAIN");
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        let nums: Vec<i32> = v
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter_map(|s| s.parse().ok())
            .collect();
        if k.eq_ignore_ascii_case("MapLTRegionIndex") && nums.len() >= 2 && nums[0] >= 0 {
            lt = Some((nums[0], nums[1]));
        } else if k.eq_ignore_ascii_case("rect") && nums.len() >= 4 {
            rect_lt = Some((nums[0], nums[1]));
        }
    }
    lt.or(rect_lt)
}

fn read_map_file(files: Option<&crate::files::Files>, path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok().or_else(|| {
        let f = files?;
        let rel = path.strip_prefix(&f.root).ok()?;
        f.read(&rel.to_string_lossy())
    })
}

fn load_map_jpg(
    dir: &Path,
    files: Option<&crate::files::Files>,
    images: &mut Assets<Image>,
) -> Option<(Handle<Image>, f32, f32, f32, f32)> {
    let name = dir.file_name()?.to_string_lossy();
    let parent = dir.parent()?;
    let jpg_path = parent.join(format!("{name}24.jpg"));
    let wor_path = parent.join(format!("{name}.wor"));

    let jpg_bytes = read_map_file(files, &jpg_path)?;
    let wor_bytes = read_map_file(files, &wor_path)?;
    let wor_text = jx_data::decode_text_utf8_first(&wor_bytes);
    let (lt_rx, lt_ry) = parse_wor_lt_region(&wor_text)?;

    let img = Image::from_buffer(
        &jpg_bytes,
        ImageType::Extension("jpg"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::default(),
    )
    .ok()?;
    let w = img.width() as f32;
    let h = img.height() as f32;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let handle = images.add(img);
    Some((handle, w, h, lt_rx as f32 * REGION_SCENE_W, lt_ry as f32 * REGION_SCENE_H))
}

pub fn display_map_name_str(raw: &str) -> String {
    match raw {
        "" => "Giang Hồ".to_string(),
        "巴陵县" => "Ba Lăng Huyện".to_string(),
        "南岳镇" => "Nam Nhạc Trấn".to_string(),
        "桃花源" => "Đào Hoa Nguyên".to_string(),
        "稻香村" => "Đạo Hương Thôn".to_string(),
        "江津村" => "Giang Tân Thôn".to_string(),
        "永乐镇" => "Vĩnh Lạc Trấn".to_string(),
        "朱仙镇" => "Chu Tiên Trấn".to_string(),
        "龙泉村" => "Long Tuyền Thôn".to_string(),
        "罗霄山" => "La Tiêu Sơn".to_string(),
        "雁荡山" => "Nhạn Đãng Sơn".to_string(),
        "武夷山" => "Vũ Di Sơn".to_string(),
        "扬州" => "Dương Châu".to_string(),
        "襄阳" => "Tương Dương".to_string(),
        // 10 sect outdoor maps
        "五毒" => "Ngũ Độc Giáo".to_string(),
        "少林派" => "Thiếu Lâm Tự".to_string(),
        "天王帮" => "Thiên Vương Đảo".to_string(),
        "唐门" => "Đường Môn".to_string(),
        "峨嵋派" => "Nga Mi Sơn".to_string(),
        "翠烟" => "Thúy Yên Môn".to_string(),
        "丐帮" => "Cái Bang".to_string(),
        "天忍教室外" => "Thiên Nhẫn Giáo".to_string(),
        "武当派" => "Võ Đang Sơn".to_string(),
        "昆仑派" => "Côn Lôn Sơn".to_string(),
        // Ngũ Độc sub-maps
        "墨蛛寨" => "Mặc Thù Trại".to_string(),
        "赤蝎寨" => "Xích Yết Trại".to_string(),
        "金蛇寨" => "Kim Xà Trại".to_string(),
        "青蜈寨" => "Thanh Ngô Trại".to_string(),
        "银蟾寨" => "Ngân Thiềm Trại".to_string(),
        "总寨" => "Tổng Trại".to_string(),
        "入门迷宫" => "Nhập Môn Mê Cung".to_string(),
        // Common sect indoor halls
        "方丈禅室" => "Phương Trượng Thiền Thất".to_string(),
        "达摩堂" => "Đạt Ma Đường".to_string(),
        "藏经阁" => "Tàng Kinh Các".to_string(),
        "罗汉堂" => "La Hán Đường".to_string(),
        "前殿" => "Tiền Điện".to_string(),
        "天王大殿" => "Thiên Vương Đại Điện".to_string(),
        "寝宫" => "Tẩm Cung".to_string(),
        "武功房" => "Võ Công Phòng".to_string(),
        "议事大厅" => "Nghị Sự Đại Sảnh".to_string(),
        "祭祖厅" => "Tế Tổ Sảnh".to_string(),
        "医药房" => "Y Dược Phòng".to_string(),
        "暗器房" => "Ám Khí Phòng".to_string(),
        "会客大厅" => "Hội Khách Đại Sảnh".to_string(),
        "讲经堂" => "Giảng Kinh Đường".to_string(),
        "正殿" => "Chính Điện".to_string(),
        "左偏殿" => "Tả Thiên Điện".to_string(),
        "百花厅" => "Bách Hoa Sảnh".to_string(),
        "天忍教室内1" => "Thiên Nhẫn (Tầng 1)".to_string(),
        "天忍教室内左2" => "Thiên Nhẫn (Tầng 2 Trái)".to_string(),
        "天忍教室内右2" => "Thiên Nhẫn (Tầng 2 Phải)".to_string(),
        "天忍教室内3" => "Thiên Nhẫn (Tầng 3)".to_string(),
        "紫霄大殿" => "Tử Tiêu Đại Điện".to_string(),
        "父母殿" => "Phụ Mẫu Điện".to_string(),
        "十方殿" => "Thập Phương Điện".to_string(),
        "龙虎殿" => "Long Hổ Điện".to_string(),
        "紫微殿" => "Tử Vi Điện".to_string(),
        "天微殿" => "Thiên Vi Điện".to_string(),
        other => crate::vi::map_name(other),
    }
}

fn display_map_name(dir: Option<&Path>) -> String {
    let raw = dir
        .and_then(|d| d.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    display_map_name_str(&raw)
}

pub fn spawn_minimap_ui(
    commands: &mut Commands,
    files: &crate::files::Files,
    images: &mut Assets<Image>,
) {
    let switch_icon = crate::ui::load_spr_frame(files, images, r"\Spr\Ui3\小地图\小地图－切换按钮0.spr", 0);
    let world_icon = crate::ui::load_spr_frame(files, images, r"\Spr\Ui3\小地图\小地图－世界大地图按钮.spr", 0);
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(4.0),
                top: Val::Px(4.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            GlobalZIndex(UiLayer::HUD_MINIMAP),
            MinimapWrap,
        ))
        .with_children(|wrap| {
            wrap.spawn((
                Node {
                    width: Val::Px(COMPACT_VP_W + 14.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(4.0),
                    padding: UiRect::all(Val::Px(6.0)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..default()
                },
                BackgroundColor(BG_PANEL),
                BorderColor::all(BORDER_GOLD),
                UiSurface::new(UiSurfaceKind::Minimap, UiLayer::HUD_MINIMAP),
                MinimapRoot,
            ))
            .with_children(|root| {
                // Header: Title + Expand/Collapse [Tab] button with original UI3 icon
                root.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(3.0)),
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(8.0),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(BG_HEADER),
                ))
                .with_children(|hdr| {
                    hdr.spawn((
                        BitmapText::label("Bản đồ", 12.5, TEXT_GOLD),
                        MinimapTitle,
                    ));
                    hdr.spawn((
                        Node {
                            padding: UiRect::axes(Val::Px(5.0), Val::Px(2.0)),
                            flex_direction: FlexDirection::Row,
                            column_gap: Val::Px(4.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(BG_BTN),
                        BorderColor::all(BORDER_DIM),
                        MinimapToggleBtn,
                    ))
                    .with_children(|btn| {
                        if let Some(h) = switch_icon {
                            btn.spawn((
                                ImageNode::new(h),
                                Node {
                                    width: Val::Px(14.0),
                                    height: Val::Px(14.0),
                                    ..default()
                                },
                            ));
                        }
                        btn.spawn((
                            BitmapText::label("", 11.0, TEXT_MAIN),
                            MinimapToggleLabel,
                        ));
                    });
                    if let Some(wh) = world_icon {
                        hdr.spawn((
                            Node {
                                width: Val::Px(18.0),
                                height: Val::Px(18.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(Val::Px(1.0)),
                                border_radius: BorderRadius::all(Val::Px(3.0)),
                                ..default()
                            },
                            BackgroundColor(BG_BTN),
                            BorderColor::all(BORDER_DIM),
                            MinimapWorldBtn,
                        ))
                        .with_children(|wb| {
                            wb.spawn((
                                ImageNode::new(wh),
                                Node {
                                    width: Val::Px(14.0),
                                    height: Val::Px(14.0),
                                    ..default()
                                },
                            ));
                        });
                    }
                });

                // Map viewport (clipped)
                root.spawn((
                    Node {
                        width: Val::Px(COMPACT_VP_W),
                        height: Val::Px(COMPACT_VP_H),
                        overflow: Overflow::clip(),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..default()
                    },
                    BackgroundColor(BG_VP),
                    BorderColor::all(BORDER_DIM),
                    MinimapViewport,
                ))
                .with_children(|vp| {
                    vp.spawn((
                        ImageNode::default(),
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            width: Val::Px(COMPACT_VP_W),
                            height: Val::Px(COMPACT_VP_H),
                            ..default()
                        },
                        Visibility::Hidden,
                        MinimapImage,
                    ));

                    for i in 0..MAX_NPC_DOTS {
                        vp.spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                left: Val::Px(0.0),
                                top: Val::Px(0.0),
                                width: Val::Px(5.0),
                                height: Val::Px(5.0),
                                border_radius: BorderRadius::all(Val::Px(3.0)),
                                ..default()
                            },
                            BackgroundColor(DOT_NPC),
                            Visibility::Hidden,
                            MinimapNpcDot(i),
                        ));
                    }

                    for i in 0..MAX_PATH_DOTS {
                        vp.spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                left: Val::Px(0.0),
                                top: Val::Px(0.0),
                                width: Val::Px(4.0),
                                height: Val::Px(4.0),
                                border_radius: BorderRadius::all(Val::Px(2.0)),
                                ..default()
                            },
                            BackgroundColor(DOT_TARGET),
                            Visibility::Hidden,
                            MinimapPathDot(i),
                        ));
                    }

                    vp.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            width: Val::Px(7.0),
                            height: Val::Px(7.0),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(DOT_TARGET),
                        BorderColor::all(Color::BLACK),
                        Visibility::Hidden,
                        MinimapTargetDot,
                    ));

                    vp.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            width: Val::Px(8.0),
                            height: Val::Px(8.0),
                            border: UiRect::all(Val::Px(1.5)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(DOT_PLAYER),
                        BorderColor::all(Color::BLACK),
                        Visibility::Inherited,
                        MinimapPlayerDot,
                    ));
                });

                // Coordinate go-to input row (visible in both compact & expanded modes)
                root.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        column_gap: Val::Px(4.0),
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    MinimapCoordRow,
                ))
                .with_children(|row| {
                    row.spawn((
                        Node {
                            flex_grow: 1.0,
                            height: Val::Px(22.0),
                            padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                            align_items: AlignItems::Center,
                            overflow: Overflow::clip(),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(5.0)),
                            ..default()
                        },
                        BackgroundColor(BG_VP),
                        BorderColor::all(BORDER_DIM),
                        MinimapCoordBox,
                    ))
                    .with_children(|b| {
                        b.spawn((
                            BitmapText::label("Tọa độ x, y", 11.5, TEXT_MUTED),
                            MinimapCoordText,
                        ));
                    });
                    row.spawn((
                        Node {
                            width: Val::Px(34.0),
                            height: Val::Px(22.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(5.0)),
                            ..default()
                        },
                        BackgroundColor(BG_BTN),
                        BorderColor::all(BORDER_DIM),
                        MinimapGoBtn,
                    ))
                    .with_children(|btn| {
                        btn.spawn((
                            BitmapText::label("Đi", 11.5, TEXT_MAIN),
                        ));
                    });
                });

                // Expanded-mode footer tip
                root.spawn((
                    BitmapText::label("Click lên bản đồ hoặc nhập tọa độ + Enter để tự chạy · Tab/Esc để thu nhỏ", 11.5, TEXT_MUTED),
                    Node {
                        display: Display::None,
                        ..default()
                    },
                    MinimapFooter,
                ));
            });
        });
}

/// Reload `.wor` bounds & `*24.jpg` whenever the active map directory changes (initial spawn or warp).
pub fn sync_minimap_asset(
    f: Res<Form>,
    view: Res<MapView>,
    files: Res<crate::files::Files>,
    mut images: ResMut<Assets<Image>>,
    mut state: ResMut<MinimapState>,
) {
    if !f.in_game {
        return;
    }
    if state.loaded_dir == view.dir {
        return;
    }
    state.loaded_dir = view.dir.clone();
    state.has_image = false;
    state.world_bounds = None;
    state.coord_focused = false;
    state.coord_input.clear();
    if let Some(ref dir) = view.dir {
        if let (Some(name), Some(parent)) = (dir.file_name().map(|n| n.to_string_lossy()), dir.parent()) {
            let wor_path = parent.join(format!("{name}.wor"));
            if let Some(wor_bytes) = read_map_file(Some(&files), &wor_path) {
                let wor_text = jx_data::decode_text_utf8_first(&wor_bytes);
                state.world_bounds = parse_wor_bounds(&wor_text);
            }
        }
        if let Some((handle, w, h, lt_x, lt_y)) = load_map_jpg(dir, Some(&files), &mut images) {
            state.image_handle = handle;
            state.img_w = w;
            state.img_h = h;
            state.lt_scene_x = lt_x;
            state.lt_scene_y = lt_y;
            state.has_image = true;
            if state.world_bounds.is_none() {
                state.world_bounds = Some((
                    lt_x,
                    lt_y,
                    lt_x + w * MAP_SCALE_H,
                    lt_y + h * MAP_SCALE_V,
                ));
            }
            info!(
                "minimap loaded for {}: {}x{}, lt=({}, {})",
                dir.display(),
                w as i32,
                h as i32,
                lt_x as i32,
                lt_y as i32
            );
        } else {
            warn!("no minimap *24.jpg for {}", dir.display());
        }
    }
}

fn try_submit_coord(state: &mut MinimapState, chat: &mut crate::chat_ui::ChatState, audio: &Audio) {
    let Some((hx, hy)) = parse_coord_input(&state.coord_input) else {
        chat.push_sys("Nhập 2 số tọa độ hợp lệ, ví dụ: 186 195 hoặc 186, 195");
        return;
    };
    let sx = hx as f32 * 256.0 + 128.0;
    let sy = hy as f32 * 512.0 + 256.0;
    if let Some((min_x, min_y, max_x, max_y)) = state.world_bounds {
        if sx < min_x - 256.0 || sx > max_x + 256.0 || sy < min_y - 512.0 || sy > max_y + 512.0 {
            chat.push_sys(format!("Tọa độ ({hx}, {hy}) nằm ngoài bản đồ hiện tại."));
            return;
        }
    }
    state.pending_move_coord = Some((hx, hy));
    state.coord_input.clear();
    state.coord_focused = false;
    audio.play_ui(UiSound::WndOpenClose);
    chat.push_sys(format!("Đang tự động tìm đường tới ({hx}, {hy})..."));
}

/// Handles coordinate input focus/typing, `Tab` toggle, `Esc` collapse, toggle button click, and click-to-move on the minimap.
pub fn update_minimap_input(
    keys: Res<ButtonInput<KeyCode>>,
    mut key_ev: MessageReader<KeyboardInput>,
    mouse: Res<ButtonInput<MouseButton>>,
    f: Res<Form>,
    dialog: Res<DialogState>,
    mut chat: ResMut<crate::chat_ui::ChatState>,
    audio: Res<Audio>,
    mut state: ResMut<MinimapState>,
    mut wm: ResMut<crate::jx_features::WorldMapState>,
    mut ui_pointer: ResMut<UiPointerState>,
    mut toggle_q: Query<
        (&ComputedNode, &UiGlobalTransform, &mut BackgroundColor, &mut BorderColor),
        (
            With<MinimapToggleBtn>,
            Without<MinimapViewport>,
            Without<MinimapCoordBox>,
            Without<MinimapGoBtn>,
            Without<MinimapWorldBtn>,
        ),
    >,
    mut world_btn_q: Query<
        (&ComputedNode, &UiGlobalTransform, &mut BackgroundColor),
        (
            With<MinimapWorldBtn>,
            Without<MinimapViewport>,
            Without<MinimapToggleBtn>,
            Without<MinimapCoordBox>,
            Without<MinimapGoBtn>,
        ),
    >,
    vp_q: Query<
        (&ComputedNode, &UiGlobalTransform),
        (
            With<MinimapViewport>,
            Without<MinimapToggleBtn>,
            Without<MinimapWorldBtn>,
            Without<MinimapCoordBox>,
            Without<MinimapGoBtn>,
        ),
    >,
    coord_box_q: Query<
        (&ComputedNode, &UiGlobalTransform),
        (
            With<MinimapCoordBox>,
            Without<MinimapToggleBtn>,
            Without<MinimapWorldBtn>,
            Without<MinimapViewport>,
            Without<MinimapGoBtn>,
        ),
    >,
    go_btn_q: Query<
        (&ComputedNode, &UiGlobalTransform),
        (
            With<MinimapGoBtn>,
            Without<MinimapToggleBtn>,
            Without<MinimapWorldBtn>,
            Without<MinimapViewport>,
            Without<MinimapCoordBox>,
        ),
    >,
) {
    state.coord_consumed_key = false;
    if !f.in_game || dialog.open || dialog.dead {
        state.hover_coords = None;
        state.coord_focused = false;
        state.coord_box_hot = false;
        state.go_was_hot = false;
        state.toggle_was_hot = false;
        for _ in key_ev.read() {}
        return;
    }

    // Only treat cursor as hovering/clicking minimap when Minimap is the top-most UiSurface.
    let allow_ptr = ui_pointer.allows(UiSurfaceKind::Minimap);
    let phys_cursor = if allow_ptr { ui_pointer.cursor_phys } else { None };
    let pressed = mouse.just_pressed(MouseButton::Left);
    let released = mouse.just_released(MouseButton::Left) && ui_pointer.allows_left(UiSurfaceKind::Minimap);

    let box_hot = coord_box_q
        .single()
        .ok()
        .is_some_and(|(cn, tf)| cn.size.x > 0.0 && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt)));
    state.coord_box_hot = box_hot;

    let go_hot = go_btn_q
        .single()
        .ok()
        .is_some_and(|(cn, tf)| cn.size.x > 0.0 && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt)));
    if go_hot && !state.go_was_hot {
        audio.play_ui(UiSound::OverOutgameBtn);
    }
    state.go_was_hot = go_hot;

    if pressed {
        if box_hot {
            chat.typing = false;
            state.coord_focused = true;
        } else if !go_hot {
            state.coord_focused = false;
        }
    }

    if chat.typing {
        state.hover_coords = None;
        state.coord_focused = false;
        for _ in key_ev.read() {}
        return;
    }

    if go_hot && released {
        try_submit_coord(&mut state, &mut chat, &audio);
        state.coord_consumed_key = true;
        ui_pointer.consume_left();
    }

    if state.coord_focused {
        state.coord_consumed_key = true;
        for e in key_ev.read() {
            if !e.state.is_pressed() {
                continue;
            }
            match &e.logical_key {
                Key::Escape => {
                    state.coord_focused = false;
                }
                Key::Enter => {
                    try_submit_coord(&mut state, &mut chat, &audio);
                }
                Key::Backspace => {
                    state.coord_input.pop();
                }
                _ => {
                    if let Some(t) = &e.text {
                        for ch in t
                            .chars()
                            .filter(|c| c.is_ascii_digit() || matches!(c, ' ' | ',' | '/' | '-' | '(' | ')'))
                        {
                            if state.coord_input.len() < 24 {
                                state.coord_input.push(ch);
                            }
                        }
                    }
                }
            }
        }
    } else {
        for _ in key_ev.read() {}
        if keys.just_pressed(KeyCode::Tab)
            && matches!(ui_pointer.active_modal, None | Some(UiSurfaceKind::Minimap))
        {
            state.expanded = !state.expanded;
            audio.play_ui(UiSound::WndOpenClose);
        }
    }

    for (cn, tf, mut bg) in &mut world_btn_q {
        let hot = cn.size.x > 0.0 && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt));
        bg.0 = if hot { BG_BTN_HOVER } else { BG_BTN };
        if hot && released {
            wm.open = !wm.open;
            ui_pointer.consume_left();
            audio.play_ui(UiSound::WndOpenClose);
            return;
        }
    }

    for (cn, tf, mut bg, mut border) in &mut toggle_q {
        let hot = cn.size.x > 0.0 && phys_cursor.is_some_and(|pt| cn.contains_point(*tf, pt));
        if hot && !state.toggle_was_hot {
            audio.play_ui(UiSound::OverOutgameBtn);
        }
        state.toggle_was_hot = hot;
        bg.0 = if hot { BG_BTN_HOVER } else { BG_BTN };
        *border = BorderColor::all(if hot || state.expanded { BORDER_GOLD_HI } else { BORDER_DIM });
        if hot && released {
            state.expanded = !state.expanded;
            ui_pointer.consume_left();
            audio.play_ui(UiSound::WndOpenClose);
        }
    }

    state.hover_coords = None;
    if let (Some(pt), Ok((cn, tf))) = (phys_cursor, vp_q.single()) {
        if cn.size.x > 0.0 && cn.size.y > 0.0 && cn.contains_point(*tf, pt) {
            let top_left = tf.translation - cn.size * 0.5;
            let frac = ((pt - top_left) / cn.size).clamp(Vec2::ZERO, Vec2::ONE);
            let local = Vec2::new(frac.x * state.vp_w, frac.y * state.vp_h);
            if let Some(scene_pos) = state.viewport_local_to_scene(local) {
                state.hover_coords = Some((scene_pos.x as i32, scene_pos.y as i32));
                if released && ui_pointer.allows_left(UiSurfaceKind::Minimap) {
                    state.pending_move_target = Some(scene_pos);
                    ui_pointer.consume_left();
                }
            }
        }
    }
}

pub fn sync_minimap_coord_ui(
    f: Res<Form>,
    state: Res<MinimapState>,
    mut box_q: Query<&mut BorderColor, (With<MinimapCoordBox>, Without<MinimapGoBtn>)>,
    mut txt_q: Query<&mut BitmapText, With<MinimapCoordText>>,
    mut go_q: Query<(&mut BackgroundColor, &mut BorderColor), (With<MinimapGoBtn>, Without<MinimapCoordBox>)>,
) {
    if !f.in_game {
        return;
    }
    let box_border = if state.coord_focused || state.coord_box_hot {
        BORDER_GOLD_HI
    } else {
        BORDER_DIM
    };
    for mut border in &mut box_q {
        *border = BorderColor::all(box_border);
    }
    let (display_txt, txt_col) = if state.coord_focused {
        (format!("{}_", state.coord_input), TEXT_MAIN)
    } else if !state.coord_input.is_empty() {
        (state.coord_input.clone(), TEXT_MAIN)
    } else {
        ("Tọa độ x, y".into(), TEXT_MUTED)
    };
    for mut txt in &mut txt_q {
        txt.text = display_txt.clone();
        txt.color = txt_col;
    }
    for (mut bg, mut border) in &mut go_q {
        bg.0 = if state.go_was_hot { BG_BTN_HOVER } else { BG_BTN };
        *border = BorderColor::all(if state.go_was_hot { BORDER_GOLD_HI } else { BORDER_DIM });
    }
}

/// Sync minimap container layout (compact corner vs expanded center), image crop/scale, and markers.
pub fn sync_minimap_ui(
    f: Res<Form>,
    layout: Res<UiLayoutMetrics>,
    view: Res<MapView>,
    mut state: ResMut<MinimapState>,
    player_q: Query<&Player>,
    npcs_q: Query<&NpcMark>,
    mut wrap_q: Query<
        (&mut Node, &mut GlobalZIndex),
        (
            With<MinimapWrap>,
            Without<MinimapViewport>,
            Without<MinimapImage>,
            Without<MinimapPlayerDot>,
            Without<MinimapTargetDot>,
            Without<MinimapNpcDot>,
            Without<MinimapPathDot>,
            Without<MinimapFooter>,
            Without<MinimapCoordRow>,
        ),
    >,
    mut root_q: Query<
        &mut Node,
        (
            With<MinimapRoot>,
            Without<MinimapWrap>,
            Without<MinimapViewport>,
            Without<MinimapImage>,
            Without<MinimapPlayerDot>,
            Without<MinimapTargetDot>,
            Without<MinimapNpcDot>,
            Without<MinimapPathDot>,
            Without<MinimapFooter>,
            Without<MinimapCoordRow>,
        ),
    >,
    mut vp_q: Query<
        &mut Node,
        (
            With<MinimapViewport>,
            Without<MinimapWrap>,
            Without<MinimapRoot>,
            Without<MinimapImage>,
            Without<MinimapPlayerDot>,
            Without<MinimapTargetDot>,
            Without<MinimapNpcDot>,
            Without<MinimapPathDot>,
            Without<MinimapFooter>,
            Without<MinimapCoordRow>,
        ),
    >,
    mut img_q: Query<
        (&mut ImageNode, &mut Node, &mut Visibility),
        (
            With<MinimapImage>,
            Without<MinimapWrap>,
            Without<MinimapViewport>,
            Without<MinimapPlayerDot>,
            Without<MinimapTargetDot>,
            Without<MinimapNpcDot>,
            Without<MinimapPathDot>,
            Without<MinimapFooter>,
            Without<MinimapCoordRow>,
        ),
    >,
    mut player_dot_q: Query<
        (&mut Node, &mut Visibility),
        (
            With<MinimapPlayerDot>,
            Without<MinimapWrap>,
            Without<MinimapViewport>,
            Without<MinimapImage>,
            Without<MinimapTargetDot>,
            Without<MinimapNpcDot>,
            Without<MinimapPathDot>,
            Without<MinimapFooter>,
            Without<MinimapCoordRow>,
        ),
    >,
    mut target_dot_q: Query<
        (&mut Node, &mut Visibility),
        (
            With<MinimapTargetDot>,
            Without<MinimapWrap>,
            Without<MinimapViewport>,
            Without<MinimapImage>,
            Without<MinimapPlayerDot>,
            Without<MinimapNpcDot>,
            Without<MinimapPathDot>,
            Without<MinimapFooter>,
            Without<MinimapCoordRow>,
        ),
    >,
    mut npc_dots_q: Query<
        (&MinimapNpcDot, &mut Node, &mut BackgroundColor, &mut Visibility),
        (
            Without<MinimapWrap>,
            Without<MinimapViewport>,
            Without<MinimapImage>,
            Without<MinimapPlayerDot>,
            Without<MinimapTargetDot>,
            Without<MinimapPathDot>,
            Without<MinimapFooter>,
            Without<MinimapCoordRow>,
        ),
    >,
    mut title_q: Query<&mut BitmapText, (With<MinimapTitle>, Without<MinimapToggleLabel>)>,
    mut toggle_lbl_q: Query<&mut BitmapText, (With<MinimapToggleLabel>, Without<MinimapTitle>)>,
    mut aux_q: Query<
        (&mut Node, Option<&MinimapFooter>, Option<&MinimapCoordRow>),
        (
            Or<(With<MinimapFooter>, With<MinimapCoordRow>)>,
            Without<MinimapWrap>,
            Without<MinimapRoot>,
            Without<MinimapViewport>,
            Without<MinimapImage>,
            Without<MinimapPlayerDot>,
            Without<MinimapTargetDot>,
            Without<MinimapNpcDot>,
            Without<MinimapPathDot>,
        ),
    >,
) {
    if !f.in_game {
        return;
    }
    let Ok(player) = player_q.single() else { return };
    let (win_w, win_h) = (layout.win_w, layout.win_h);
    let collapsed = !state.expanded && layout.minimap_auto_collapsed;

    let (vp_w, vp_h, scale, ox, oy) = state.compute_layout(win_w, win_h, player.pos);
    state.vp_w = vp_w;
    state.vp_h = vp_h;
    state.scale = scale;
    state.offset_x = ox;
    state.offset_y = oy;

    for (mut node, mut z) in &mut wrap_q {
        if state.expanded {
            node.left = Val::Px(0.0);
            node.right = Val::Px(0.0);
            node.top = Val::Px(0.0);
            node.bottom = Val::Px(0.0);
            node.width = Val::Percent(100.0);
            node.height = Val::Percent(100.0);
            z.0 = UiLayer::MODAL_MAP;
        } else {
            node.left = Val::Auto;
            node.right = Val::Px(4.0);
            node.top = Val::Px(4.0);
            node.bottom = Val::Auto;
            node.width = Val::Auto;
            node.height = Val::Auto;
            z.0 = UiLayer::HUD_MINIMAP;
        }
    }

    for mut node in &mut root_q {
        node.width = Val::Px(vp_w + 14.0);
    }

    for mut node in &mut vp_q {
        node.width = Val::Px(vp_w);
        node.height = Val::Px(vp_h);
        node.display = if collapsed { Display::None } else { Display::Flex };
    }

    for (mut img, mut node, mut vis) in &mut img_q {
        if state.has_image {
            if img.image != state.image_handle {
                img.image = state.image_handle.clone();
            }
            node.left = Val::Px(ox);
            node.top = Val::Px(oy);
            node.width = Val::Px(state.img_w * scale);
            node.height = Val::Px(state.img_h * scale);
            *vis = Visibility::Inherited;
        } else {
            *vis = Visibility::Hidden;
        }
    }

    let to_vp = |sx: f32, sy: f32| -> Vec2 {
        let p = state.scene_to_map_px(sx, sy);
        Vec2::new(ox + p.x * scale, oy + p.y * scale)
    };

    if let Ok((mut node, mut vis)) = player_dot_q.single_mut() {
        if state.has_image {
            let p = to_vp(player.pos.x, player.pos.y);
            node.left = Val::Px(p.x - 4.0);
            node.top = Val::Px(p.y - 4.0);
            *vis = Visibility::Inherited;
        } else {
            *vis = Visibility::Hidden;
        }
    }

    if let Ok((mut node, mut vis)) = target_dot_q.single_mut() {
        if let (true, Some(t)) = (state.has_image, player.path_goal.or(player.target)) {
            let p = to_vp(t.x, t.y);
            if p.x >= -4.0 && p.x <= vp_w + 4.0 && p.y >= -4.0 && p.y <= vp_h + 4.0 {
                node.left = Val::Px(p.x - 3.5);
                node.top = Val::Px(p.y - 3.5);
                *vis = Visibility::Inherited;
            } else {
                *vis = Visibility::Hidden;
            }
        } else {
            *vis = Visibility::Hidden;
        }
    }

    let mut visible_npcs: Vec<(Vec2, Color)> = Vec::new();
    if state.has_image {
        for n in &npcs_q {
            if n.action == NpcAction::Dead {
                continue;
            }
            let p = to_vp(n.x as f32, n.y as f32);
            if p.x >= -3.0 && p.x <= vp_w + 3.0 && p.y >= -3.0 && p.y <= vp_h + 3.0 {
                let col = if n.kind == 0 { DOT_MONSTER } else { DOT_NPC };
                visible_npcs.push((p, col));
                if visible_npcs.len() >= MAX_NPC_DOTS {
                    break;
                }
            }
        }
    }
    for (dot, mut node, mut bg, mut vis) in &mut npc_dots_q {
        if let Some(&(p, col)) = visible_npcs.get(dot.0) {
            node.left = Val::Px(p.x - 2.5);
            node.top = Val::Px(p.y - 2.5);
            bg.0 = col;
            *vis = Visibility::Inherited;
        } else {
            *vis = Visibility::Hidden;
        }
    }

    let map_name = display_map_name(view.dir.as_deref());
    let title_str = if state.expanded {
        if let Some((hx, hy)) = state.hover_coords {
            format!("Bản đồ · {map_name}  ({}, {})", hx / 256, hy / 512)
        } else {
            format!(
                "Bản đồ · {map_name}  ({}, {})",
                player.pos.x as i32 / 256,
                player.pos.y as i32 / 512
            )
        }
    } else {
        map_name
    };
    for mut t in &mut title_q {
        t.text = title_str.clone();
    }
    for mut t in &mut toggle_lbl_q {
        t.text = if state.expanded {
            "Thu nhỏ".into()
        } else {
            String::new()
        };
    }
    for (mut node, is_footer, is_coord) in &mut aux_q {
        if is_footer.is_some() {
            node.display = if state.expanded { Display::Flex } else { Display::None };
        } else if is_coord.is_some() {
            node.display = if collapsed { Display::None } else { Display::Flex };
        }
    }
}

/// Render breadcrumb trail dots for the active A* path across the minimap viewport.
pub fn sync_minimap_path_dots(
    f: Res<Form>,
    state: Res<MinimapState>,
    player_q: Query<&Player>,
    mut dots_q: Query<(&MinimapPathDot, &mut Node, &mut Visibility)>,
) {
    if !f.in_game {
        return;
    }
    let Ok(player) = player_q.single() else { return };

    let mut samples: Vec<Vec2> = Vec::new();
    if state.has_image && player.path_goal.is_some() {
        let mut poly = Vec::with_capacity(2 + player.path.len());
        poly.push(player.pos);
        if let Some(t) = player.target {
            poly.push(t);
        }
        poly.extend(player.path.iter().copied());

        let to_vp = |sx: f32, sy: f32| -> Vec2 {
            let p = state.scene_to_map_px(sx, sy);
            Vec2::new(state.offset_x + p.x * state.scale, state.offset_y + p.y * state.scale)
        };
        let vp_pts: Vec<Vec2> = poly.into_iter().map(|pt| to_vp(pt.x, pt.y)).collect();
        let total_vp_len: f32 = vp_pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        if total_vp_len > 6.0 {
            let step = (total_vp_len / (MAX_PATH_DOTS as f32 + 1.0)).max(6.0);
            let mut next_d = step;
            let mut acc = 0.0f32;
            for seg in vp_pts.windows(2) {
                let len = seg[0].distance(seg[1]);
                if len <= f32::EPSILON {
                    continue;
                }
                while acc + len >= next_d && samples.len() < MAX_PATH_DOTS {
                    let frac = (next_d - acc) / len;
                    let pt = seg[0].lerp(seg[1], frac);
                    if pt.x >= -2.0
                        && pt.x <= state.vp_w + 2.0
                        && pt.y >= -2.0
                        && pt.y <= state.vp_h + 2.0
                    {
                        samples.push(pt);
                    }
                    next_d += step;
                }
                acc += len;
            }
        }
    }

    for (dot, mut node, mut vis) in &mut dots_q {
        if let Some(&p) = samples.get(dot.0) {
            node.left = Val::Px(p.x - 2.0);
            node.top = Val::Px(p.y - 2.0);
            *vis = Visibility::Inherited;
        } else {
            *vis = Visibility::Hidden;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wor_parser_and_minimap_coordinate_roundtrip() {
        let wor = "[MAIN]\r\nHaveMap=1\r\nrect=82,89,114,108\r\n";
        assert_eq!(parse_wor_lt_region(wor), Some((82, 89)));

        let st = MinimapState {
            expanded: false,
            has_image: true,
            img_w: 1056.0,
            img_h: 704.0,
            lt_scene_x: 82.0 * 512.0,
            lt_scene_y: 89.0 * 1024.0,
            ..default()
        };
        let sx = 50_000.0;
        let sy = 100_000.0;
        let px = st.scene_to_map_px(sx, sy);
        let back = st.map_px_to_scene(px.x, px.y);
        assert!((back.x - sx).abs() < 0.01);
        assert!((back.y - sy).abs() < 0.01);

        let (vp_w, vp_h, scale, ox, oy) = st.compute_layout(1280.0, 720.0, Vec2::new(sx, sy));
        assert_eq!((vp_w, vp_h, scale), (COMPACT_VP_W, COMPACT_VP_H, 1.0));
        assert!(ox <= 0.0 && oy <= 0.0);

        let mut expanded = st;
        expanded.expanded = true;
        let (evw, evh, esc, eox, eoy) = expanded.compute_layout(1280.0, 720.0, Vec2::new(sx, sy));
        assert!(evw > COMPACT_VP_W && evh > COMPACT_VP_H);
        assert!(esc > 0.25 && esc <= 1.5);
        assert_eq!((eox, eoy), (0.0, 0.0));
    }

    #[test]
    fn loads_baling_minimap_jpg_from_client_tree() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client/maps/两湖区/巴陵县");
        if !dir.is_dir() {
            return;
        }
        let mut images = Assets::<Image>::default();
        let (_, w, h, lt_x, lt_y) = load_map_jpg(&dir, None, &mut images).expect("baling 24.jpg");
        assert_eq!((w as i32, h as i32), (1056, 704));
        assert_eq!((lt_x as i32, lt_y as i32), (82 * 512, 89 * 1024));
    }

    #[test]
    fn parses_various_coordinate_input_formats() {
        assert_eq!(parse_coord_input("478 999"), Some((478, 999)));
        assert_eq!(parse_coord_input("478, 999"), Some((478, 999)));
        assert_eq!(parse_coord_input("478/999"), Some((478, 999)));
        assert_eq!(parse_coord_input("(478, 999)"), Some((478, 999)));
        assert_eq!(parse_coord_input("478-999"), Some((478, 999)));

        assert_eq!(parse_coord_input(""), None);
        assert_eq!(parse_coord_input("478"), None);
        assert_eq!(parse_coord_input("478 999 1"), None);
        assert_eq!(parse_coord_input("abc"), None);
    }

    #[test]
    fn wudu_map_names_match_official_vltk_minimap() {
        assert_eq!(display_map_name_str("墨蛛寨"), "Mặc Thù Trại");
        assert_eq!(display_map_name_str("赤蝎寨"), "Xích Yết Trại");
        assert_eq!(display_map_name_str("武夷山"), "Vũ Di Sơn");
    }

    #[test]
    fn loads_vu_di_son_minimap_jpg_from_client_tree() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client/maps/江南区/武夷山/武夷山");
        if !dir.is_dir() {
            return;
        }
        let mut images = Assets::<Image>::default();
        let (_, w, h, lt_x, lt_y) = load_map_jpg(&dir, None, &mut images).expect("vu di son 24.jpg");
        assert!(w > 0.0 && h > 0.0);
        assert_eq!((lt_x as i32, lt_y as i32), (52 * 512, 72 * 1024));
    }
}
