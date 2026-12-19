//! "Trang bị và Thuộc tính" window on `C` from the VLOFFLINE `Ui/Ui3/UiStatus.ini`: the stats
//! at the left, the 11 equipment slots of the server at the right.
//! Spec: `docs/spec/vlo-bag-status-window-spec.md` (R5, R6).

use bevy::prelude::*;
use bevy::ui::BorderGradient;

use crate::bitmap_font::BitmapText;
use crate::bag_layout::{btn_frame, BtnSpec, SCALE};
use crate::files::Files;
use crate::hud_ui::{HudBtn, HudBtnAction, PanelKind, StatusField, StatusPanel, StatusPortrait, StatusTextTag};
use crate::inv_ui::{InvEquipIcon, InvEquipSlotBtn};
use crate::ui_manager::{UiLayer, UiSurface, UiSurfaceKind, LEFT_DOCK_LEFT, LEFT_DOCK_TOP};

/// `[Male]` / `[Female]`: the window art (stats, slot boxes, "Vật phẩm" and "Đóng" drawn in).
pub const MALE_IMG: &str = r"\Spr\thuoctinh\f3nam.spr";
pub const FEMALE_IMG: &str = r"\Spr\thuoctinh\f3nu.spr";
pub const STATUS_W: f32 = 428.0;
pub const STATUS_H: f32 = 430.0;
/// `[Face]`: the portrait.
pub const FACE_RECT: (f32, f32, f32, f32) = (9.0, 133.0, 72.0, 72.0);

pub fn status_bg(female: bool) -> &'static str {
    if female { FEMALE_IMG } else { MALE_IMG }
}

/// The 27 stats of the client, in `StatusField` order.
pub const FIELDS: [StatusField; 27] = [
    StatusField::Name,
    StatusField::Title,
    StatusField::Lucky,
    StatusField::Repute,
    StatusField::Level,
    StatusField::Rank,
    StatusField::Life,
    StatusField::Mana,
    StatusField::Stamina,
    StatusField::Series,
    StatusField::Strength,
    StatusField::Vitality,
    StatusField::Dexterity,
    StatusField::Energy,
    StatusField::Exp,
    StatusField::LeftDmg,
    StatusField::RightDmg,
    StatusField::Accuracy,
    StatusField::Defense,
    StatusField::RunSpeed,
    StatusField::AtkSpeed,
    StatusField::AttrPts,
    StatusField::RPhy,
    StatusField::RCold,
    StatusField::RLight,
    StatusField::RFire,
    StatusField::RPois,
];

/// One text section: rect, `Font=` and `Color=`. All have `HAlign=1` (centred).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldSpec {
    pub rect: (f32, f32, f32, f32),
    pub font: f32,
    pub rgb: (u8, u8, u8),
}

const GREEN: (u8, u8, u8) = (0, 255, 0);
const GOLD: (u8, u8, u8) = (255, 217, 78);
const RED: (u8, u8, u8) = (255, 0, 0);

/// The ini section of each stat (spec R5 table).
pub fn field_spec(f: StatusField) -> FieldSpec {
    let s = |l, t, w, h, font, rgb| FieldSpec { rect: (l, t, w, h), font, rgb };
    match f {
        StatusField::Name => s(52.0, 68.0, 155.0, 14.0, 14.0, GREEN),        // [Name] Tên
        StatusField::Title => s(56.0, 83.0, 155.0, 14.0, 14.0, GOLD),        // [Title] Xưng hiệu
        StatusField::Lucky => s(65.0, 99.0, 42.0, 14.0, 12.0, GREEN),        // [FuYuan] Phúc duyên
        StatusField::Repute => s(159.0, 99.0, 42.0, 14.0, 12.0, GREEN),      // [Prestige] Danh vọng
        StatusField::Level => s(10.0, 113.0, 155.0, 12.0, 14.0, GREEN),      // [Level] Đẳng cấp
        StatusField::Rank => s(159.0, 114.0, 42.0, 12.0, 12.0, GREEN),       // [WorldRank] Xếp hạng
        StatusField::Life => s(128.0, 140.0, 81.0, 14.0, 12.0, GREEN),       // [Life] Sinh lực
        StatusField::Mana => s(128.0, 155.0, 81.0, 14.0, 12.0, GREEN),       // [Mana] Nội lực
        StatusField::Stamina => s(128.0, 170.0, 81.0, 14.0, 12.0, GREEN),    // [Stamina] Thể lực
        StatusField::Series => s(139.0, 185.0, 60.0, 14.0, 14.0, GREEN),     // [Status] Thuộc tính
        StatusField::Exp => s(43.0, 209.0, 156.0, 14.0, 12.0, GOLD),         // [Exp] Kinh nghiệm
        StatusField::Strength => s(46.0, 224.0, 45.0, 14.0, 14.0, GOLD),     // [Strength] Sức mạnh
        StatusField::Dexterity => s(142.0, 224.0, 45.0, 14.0, 14.0, GOLD),   // [Dexterity] Thân pháp
        StatusField::Vitality => s(46.0, 239.0, 45.0, 14.0, 14.0, GOLD),     // [Vitality] Sinh khí
        StatusField::Energy => s(142.0, 239.0, 45.0, 14.0, 14.0, GOLD),      // [Energy] Nội công
        StatusField::LeftDmg => s(67.0, 254.0, 132.0, 14.0, 14.0, GOLD),     // [LeftDamage] Lực tay trái
        StatusField::RightDmg => s(67.0, 269.0, 132.0, 12.0, 14.0, GOLD),    // [RightDamage] Lực tay phải
        StatusField::Accuracy => s(20.0, 287.0, 112.0, 14.0, 14.0, GOLD),    // [Attack] Chính xác
        StatusField::Defense => s(45.0, 302.0, 56.0, 14.0, 14.0, GOLD),      // [Defense] Né tránh
        StatusField::RunSpeed => s(45.0, 317.0, 56.0, 14.0, 14.0, GOLD),     // [MoveSpeed] Chạy
        StatusField::AtkSpeed => s(45.0, 332.0, 56.0, 14.0, 14.0, GOLD),     // [AttackSpeed] Công kích
        StatusField::AttrPts => s(45.0, 347.0, 56.0, 14.0, 14.0, RED),       // [RemainPoint] Tiềm năng
        StatusField::RPhy => s(140.0, 287.0, 56.0, 14.0, 14.0, GOLD),        // [ResistPhy] Phòng thủ
        StatusField::RCold => s(140.0, 302.0, 56.0, 14.0, 14.0, GOLD),       // [ResistCold] Kháng băng
        StatusField::RLight => s(140.0, 317.0, 56.0, 14.0, 14.0, GOLD),      // [ResistLighting] Kháng lôi
        StatusField::RFire => s(140.0, 332.0, 56.0, 14.0, 14.0, GOLD),       // [ResistFire] Kháng hỏa
        StatusField::RPois => s(140.0, 347.0, 56.0, 14.0, 14.0, GOLD),       // [ResistPoison] Kháng độc
    }
}

/// The server has 11 equipment slots (`EQUIP_SLOT_NAMES`).
pub const SLOT_COUNT: usize = 11;

/// Rect of equipment slot `i` in the server order: Mũ, Dây chuyền, Vũ khí, Áo, Đai lưng,
/// Bao tay, Nhẫn 1, Nhẫn 2, Ngọc bội, Giày, Ngựa.
pub fn slot_rect(i: usize) -> (f32, f32, f32, f32) {
    const RECTS: [(f32, f32, f32, f32); SLOT_COUNT] = [
        (281.0, 77.0, 50.0, 50.0),   // [Cap]
        (363.0, 114.0, 50.0, 24.0),  // [Necklace]
        (363.0, 147.0, 50.0, 102.0), // [Weapon]
        (281.0, 138.0, 50.0, 76.0),  // [Cloth]
        (281.0, 225.0, 50.0, 24.0),  // [Sash]
        (226.0, 121.0, 24.0, 50.0),  // [Bangle]
        (226.0, 179.0, 24.0, 24.0),  // [Ring1]
        (226.0, 209.0, 24.0, 24.0),  // [Ring2]
        (226.0, 243.0, 24.0, 50.0),  // [Pendant]
        (363.0, 260.0, 50.0, 50.0),  // [Shoes]
        (281.0, 266.0, 50.0, 76.0),  // [Horse]
    ];
    RECTS[i]
}

/// Buttons of `UiStatus.ini`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusBtn {
    Item,
    Close,
    AddStrength,
    AddDexterity,
    AddVitality,
    AddEnergy,
}

impl StatusBtn {
    pub const ALL: [StatusBtn; 6] = [
        StatusBtn::Item,
        StatusBtn::Close,
        StatusBtn::AddStrength,
        StatusBtn::AddDexterity,
        StatusBtn::AddVitality,
        StatusBtn::AddEnergy,
    ];

    /// The ini section. "Vật phẩm" lives in `vltk_vi`, because Chinese art with the same
    /// name exists in `Spr/Ui3/状态与装备/`.
    pub fn spec(self) -> BtnSpec {
        const PLUS: &str = r"\Spr\Ui3\状态与装备\状态加点按钮改.spr";
        // `Up=1 Down=0 DisableFrame=2`: red plus, empty box, grey plus.
        let plus = |left, top| BtnSpec { path: PLUS, left, top, w: 14.0, h: 14.0, up: 1, down: 0, over: None, disable: Some(2) };
        let wide = |path, left| BtnSpec { path, left, top: 369.0, w: 207.0, h: 29.0, up: 0, down: 1, over: Some(2), disable: None };
        match self {
            StatusBtn::Item => wide(r"\Spr\Ui3\vltk_vi\status_item.spr", 7.0),
            StatusBtn::Close => wide(r"\spr\Ui3\状态与装备\装备和属性－关闭.spr", 214.0),
            StatusBtn::AddStrength => plus(89.0, 224.0),
            StatusBtn::AddDexterity => plus(185.0, 224.0),
            StatusBtn::AddVitality => plus(89.0, 239.0),
            StatusBtn::AddEnergy => plus(185.0, 239.0),
        }
    }
}

/// Original pixels to screen pixels.
pub fn scaled((l, t, w, h): (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    (l * SCALE, t * SCALE, w * SCALE, h * SCALE)
}

/// The window art for each sex; `sync_status_window` swaps it.
#[derive(Component)]
pub struct StatusBg {
    male: Handle<Image>,
    female: Handle<Image>,
}

/// An ini button drawn with its sprite frames (`btn_frame`).
#[derive(Component)]
pub struct IniBtnArt {
    pub spec: BtnSpec,
    pub frames: Vec<Handle<Image>>,
}

fn abs_node(r: (f32, f32, f32, f32)) -> Node {
    let (l, t, w, h) = scaled(r);
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(l),
        top: Val::Px(t),
        width: Val::Px(w),
        height: Val::Px(h),
        ..default()
    }
}

/// Spawns the window in the Left Dock (hidden unless `open`).
pub fn spawn_status_window(
    commands: &mut Commands,
    files: &Files,
    images: &mut Assets<Image>,
    role_name: &str,
    open: bool,
) {
    let load = |images: &mut Assets<Image>, path| crate::ui::load_spr_frame(files, images, path, 0);
    let male = load(images, status_bg(false));
    let female = load(images, status_bg(true));
    let face_male = load(images, r"\Spr\Ui3\vltk_vi\face_male.spr");
    let face_female = load(images, r"\Spr\Ui3\vltk_vi\face_female.spr");

    let mut root = commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(LEFT_DOCK_LEFT),
            top: Val::Px(LEFT_DOCK_TOP),
            width: Val::Px(STATUS_W * SCALE),
            height: Val::Px(STATUS_H * SCALE),
            display: if open { Display::Flex } else { Display::None },
            ..default()
        },
        GlobalZIndex(UiLayer::DOCK_LEFT),
        UiSurface::new(UiSurfaceKind::StatusPanel, UiLayer::DOCK_LEFT),
        StatusPanel,
    ));
    if let Some(m) = male {
        root.insert((ImageNode::new(m.clone()), StatusBg { female: female.unwrap_or_else(|| m.clone()), male: m }));
    } else {
        root.insert(BackgroundColor(Color::srgba(0.08, 0.08, 0.07, 0.96)));
    }
    root.with_children(|w| {
        if let Some(fm) = face_male {
            let ff = face_female.unwrap_or_else(|| fm.clone());
            w.spawn((ImageNode::new(fm.clone()), abs_node(FACE_RECT), StatusPortrait { male: fm, female: ff }));
        }
        for f in FIELDS {
            let spec = field_spec(f);
            let (r, g, b) = spec.rgb;
            let text = if f == StatusField::Name { role_name } else { "" };
            w.spawn(Node { justify_content: JustifyContent::Center, align_items: AlignItems::Center, overflow: Overflow::clip(), ..abs_node(spec.rect) })
                .with_children(|c| {
                    c.spawn((
                        BitmapText::label(text, spec.font * SCALE, Color::srgb_u8(r, g, b)),
                        StatusTextTag(f),
                    ));
                });
        }
        for slot in 0..SLOT_COUNT {
            let r = slot_rect(slot);
            w.spawn((
                Node {
                    border: UiRect::all(Val::Px(1.0)),
                    overflow: Overflow::clip(),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..abs_node(r)
                },
                BackgroundColor(Color::NONE),
                BorderColor::all(Color::NONE),
                BorderGradient::default(),
                InvEquipSlotBtn(slot),
            ))
            .with_children(|cell| {
                cell.spawn((
                    ImageNode::default(),
                    Node::default(),
                    Visibility::Hidden,
                    InvEquipIcon(slot),
                ));
            });
        }
        for b in StatusBtn::ALL {
            let spec = b.spec();
            let frames = crate::ui::load_spr_frames(files, images, spec.path);
            let action = match b {
                StatusBtn::Item => HudBtnAction::OpenInventory,
                StatusBtn::Close => HudBtnAction::CloseStatus,
                StatusBtn::AddStrength => HudBtnAction::AddStat("str"),
                StatusBtn::AddDexterity => HudBtnAction::AddStat("dex"),
                StatusBtn::AddVitality => HudBtnAction::AddStat("vit"),
                StatusBtn::AddEnergy => HudBtnAction::AddStat("eng"),
            };
            let mut e = w.spawn((
                abs_node((spec.left, spec.top, spec.w, spec.h)),
                BackgroundColor(Color::NONE),
                BorderColor::all(Color::NONE),
                HudBtn::new(PanelKind::Status, action),
            ));
            if let Some(up) = frames.get(spec.up) {
                e.insert(ImageNode::new(up.clone()));
            }
            e.insert(IniBtnArt { spec, frames });
        }
    });
}

/// Swaps the status art for the character sex, and draws the frame of each ini button
/// of the status and bag windows.
pub fn sync_status_window(
    stats: Res<crate::hud_ui::PlayerStats>,
    ui_state: Res<crate::hud_ui::InGameUiState>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut bgs: Query<(&StatusBg, &mut ImageNode), Without<IniBtnArt>>,
    mut btns: Query<(&HudBtn, &IniBtnArt, &mut ImageNode), Without<StatusBg>>,
) {
    for (bg, mut img) in &mut bgs {
        if !ui_state.status_open {
            break;
        }
        let want = if stats.sex == 1 { &bg.female } else { &bg.male };
        if img.image != *want {
            img.image = want.clone();
        }
    }
    for (btn, art, mut img) in &mut btns {
        let f = btn_frame(&art.spec, !btn.disabled, btn.was_hot, mouse.pressed(MouseButton::Left));
        if let Some(h) = art.frames.get(f) {
            if img.image != *h {
                img.image = h.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inside_window((l, t, w, h): (f32, f32, f32, f32)) -> bool {
        l >= 0.0 && t >= 0.0 && l + w <= STATUS_W && t + h <= STATUS_H
    }

    fn overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    #[test]
    fn ini_pixels_scale_like_the_party_panel() {
        assert_eq!(scaled((281.0, 77.0, 50.0, 50.0)), (281.0 * 1.24, 77.0 * 1.24, 62.0, 62.0));
    }

    #[test]
    fn every_stat_field_has_one_place_inside_the_window() {
        assert_eq!(FIELDS.len(), 27);
        for (i, f) in FIELDS.iter().enumerate() {
            assert!(inside_window(field_spec(*f).rect), "field {i}");
            assert!(!FIELDS[..i].contains(f), "field {i} is listed twice");
        }
    }

    #[test]
    fn equipment_slots_follow_the_server_slot_order() {
        assert_eq!(slot_rect(0), (281.0, 77.0, 50.0, 50.0)); // Mũ [Cap]
        assert_eq!(slot_rect(2), (363.0, 147.0, 50.0, 102.0)); // Vũ khí [Weapon]
        assert_eq!(slot_rect(10), (281.0, 266.0, 50.0, 76.0)); // Ngựa [Horse]
    }

    #[test]
    fn equipment_slots_are_inside_the_window_and_do_not_overlap() {
        for i in 0..SLOT_COUNT {
            assert!(inside_window(slot_rect(i)), "slot {i}");
            for j in 0..i {
                assert!(!overlap(slot_rect(i), slot_rect(j)), "slots {j} and {i} overlap");
            }
        }
    }

    #[test]
    fn background_follows_the_character_sex() {
        assert_eq!(status_bg(false), MALE_IMG);
        assert_eq!(status_bg(true), FEMALE_IMG);
    }

    #[test]
    fn plus_buttons_use_their_disable_frame() {
        use crate::bag_layout::btn_frame;
        let s = StatusBtn::AddStrength.spec();
        assert_eq!(btn_frame(&s, true, false, false), 1);
        assert_eq!(btn_frame(&s, false, false, false), 2);
    }

    fn art() -> Option<std::sync::Arc<jx_spr::Spr>> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        if !root.is_dir() {
            return None;
        }
        crate::files::Files::scan(&root).spr(MALE_IMG)
    }

    fn files() -> crate::files::Files {
        crate::files::Files::scan(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client"))
    }

    fn mean(bg: &jx_spr::SprFrame, (l, t, w, h): (f32, f32, f32, f32)) -> u32 {
        let (mut s, mut n) = (0u32, 0u32);
        for y in t as usize..(t + h) as usize {
            for x in l as usize..(l + w) as usize {
                let o = (y * bg.width as usize + x) * 4;
                s += (bg.rgba[o] as u32 + bg.rgba[o + 1] as u32 + bg.rgba[o + 2] as u32) / 3;
                n += 1;
            }
        }
        s / n.max(1)
    }

    /// "Vật phẩm", "Đóng" and the plus boxes are drawn in the art at their ini places.
    #[test]
    fn buttons_sit_on_their_place_in_the_status_art() {
        let Some(spr) = art() else { return };
        let bg = spr.frame(0).unwrap();
        assert_eq!((bg.width, bg.height), (STATUS_W as u16, STATUS_H as u16));
        let files = files();
        for b in StatusBtn::ALL {
            let s = b.spec();
            // The art shows frame 0 of each: `Up` of the wide buttons, the empty box (`Down`)
            // of the plus buttons.
            let f = files.spr(s.path).unwrap();
            let f = f.frame(0).unwrap();
            let (mut diff, mut n) = (0u64, 0u64);
            for y in 0..f.height as usize {
                for x in 0..f.width as usize {
                    let o = (y * f.width as usize + x) * 4;
                    if f.rgba[o + 3] == 0 {
                        continue;
                    }
                    let q = ((s.top as usize + y) * bg.width as usize + s.left as usize + x) * 4;
                    diff += (0..3).map(|c| (f.rgba[o + c] as i64 - bg.rgba[q + c] as i64).unsigned_abs()).sum::<u64>();
                    n += 1;
                }
            }
            let m = diff / n.max(1);
            assert!(m < 25, "{b:?}: mean colour difference {m} to the art under it");
        }
    }

    /// Each slot rect sits on a lighter box with a dark outline.
    #[test]
    fn slots_sit_on_their_boxes_in_the_status_art() {
        let Some(spr) = art() else { return };
        let bg = spr.frame(0).unwrap();
        for i in 0..SLOT_COUNT {
            let (l, t, w, h) = slot_rect(i);
            let inside = mean(bg, (l + 2.0, t + 2.0, w - 4.0, h - 4.0));
            let parts = [(l, t - 2.0, w, 1.0), (l, t + h + 1.0, w, 1.0), (l - 2.0, t, 1.0, h), (l + w + 1.0, t, 1.0, h)];
            let ring = parts.iter().map(|r| mean(bg, *r)).sum::<u32>() / 4;
            assert!(ring < 20 && inside > ring, "slot {i}: inside {inside}, ring {ring}");
        }
    }

    /// The text is centred (`HAlign=1`); the centre of each field rect is a dark value box.
    #[test]
    fn field_text_lands_in_a_value_box_of_the_status_art() {
        let Some(spr) = art() else { return };
        let bg = spr.frame(0).unwrap();
        for (i, f) in FIELDS.iter().enumerate() {
            let (l, t, w, h) = field_spec(*f).rect;
            let m = mean(bg, (l + w / 2.0 - 8.0, t + 3.0, 16.0, h - 6.0));
            assert!(m < 25, "field {i}: grey {m} at the centre, want a dark value box");
        }
    }
}
