//! The original NPC dialog window (`KUiMsgSel`) and the death/revive overlay (`bevy::ui`).

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;

use crate::audio::{Audio, UiSound};
use crate::rich_text::{self, RichLine, Slider, SliderPart};
use crate::ui::{Ini, Rect4};
use crate::bitmap_font::BitmapText;
use crate::ui_manager::{HeldClickGuard, UiLayer, UiLayoutMetrics, UiPointerState, UiSurface, UiSurfaceKind};
use crate::Form;

/// Font size and line height of both lists.
const FONT: u32 = 14;
const LINE_H: f32 = 15.0;
/// The black of the art has an alpha of 98 of 255, which the original blends without
/// linear light. This makes the window as dark as there.
const ART_SHADE: Color = Color::srgba(0.0, 0.0, 0.0, 0.43);
/// The choice of a dialog without choices (`结束对话`).
const END_TALK: &str = "Kết thúc đối thoại";

const BG_PANEL: Color = Color::srgba(0.075, 0.068, 0.060, 0.95);
const BG_CARD: Color = Color::srgba(0.125, 0.110, 0.092, 0.96);
const BG_OPT_PRESS: Color = Color::srgb_u8(32, 26, 20);
const BG_CLOSE: Color = Color::srgb_u8(92, 36, 34);
const BG_CLOSE_HOVER: Color = Color::srgb_u8(136, 48, 44);
const BORDER_GOLD: Color = Color::srgb_u8(186, 149, 86);
const BORDER_GOLD_HI: Color = Color::srgb_u8(244, 210, 126);
const BORDER_DIM: Color = Color::srgb_u8(88, 74, 54);
const TEXT_MAIN: Color = Color::srgb_u8(244, 235, 218);
const TEXT_GOLD: Color = Color::srgb_u8(248, 216, 120);

#[derive(Resource, Default)]
pub struct DialogState {
    pub open: bool,
    pub text: String,
    pub options: Vec<String>,
    pub hovered: Option<usize>,
    pub pending_choose: Option<usize>,
    pub pending_close: bool,
    /// Bumped on every `dlg_end` so a follow-up page can ignore the click still held.
    pub page_serial: u64,
    pub held_click: HeldClickGuard,
    pub dead: bool,
    pub death_lost_exp: i32,
    pub death_lost_money: i32,
    pub death_dropped_money: i32,
    pub revive_hovered: bool,
    pub pending_revive: bool,
    page: Page,
}

/// The speech and the choices of one page, broken into lines.
#[derive(Default)]
struct Page {
    speech: Vec<RichLine>,
    /// Lines of the list with the choice they belong to. The end of a speech that is longer
    /// than its box stands before the choices.
    list: Vec<(Option<usize>, RichLine)>,
    choices: usize,
    top: usize,
    selected: usize,
    dragging: bool,
}

impl Page {
    fn new(text: &str, options: &[String], layout: &DialogLayout) -> Self {
        let columns = |r: Rect4| (r.w / (FONT as f32 / 2.0)) as usize;
        let mut speech = rich_text::wrap(&rich_text::parse(text.trim(), layout.speech_color), columns(layout.speech));
        let rest = speech.split_off(speech.len().min(rows_of(layout.speech)));
        let mut list: Vec<_> = rest.into_iter().map(|l| (None, l)).collect();
        let end = [END_TALK.to_string()];
        let options = if options.is_empty() { &end[..] } else { options };
        for (i, option) in options.iter().enumerate() {
            let chars = rich_text::parse(option.trim(), layout.choice_color);
            list.extend(rich_text::wrap(&chars, columns(layout.list)).into_iter().map(|l| (Some(i), l)));
        }
        Self { speech, list, choices: options.len(), ..default() }
    }

    fn max_top(&self, layout: &DialogLayout) -> usize {
        self.list.len().saturating_sub(rows_of(layout.list))
    }

    fn scroll(&mut self, lines: i32, layout: &DialogLayout) {
        self.top = self.top.saturating_add_signed(lines as isize).min(self.max_top(layout));
    }

    /// Selects a choice and scrolls until all its lines are in the list.
    fn select(&mut self, choice: usize, layout: &DialogLayout) {
        self.selected = choice.min(self.choices.saturating_sub(1));
        let is_it = |l: &(Option<usize>, RichLine)| l.0 == Some(self.selected);
        let first = self.list.iter().position(is_it).unwrap_or(0);
        let last = self.list.iter().rposition(is_it).unwrap_or(0);
        self.top = self.top.max((last + 1).saturating_sub(rows_of(layout.list))).min(first);
    }

    fn choice_at(&self, p: Vec2, layout: &DialogLayout) -> Option<usize> {
        let row = ((p.y - layout.list.y) / LINE_H) as usize;
        let inside = layout.list.contains(p) && row < rows_of(layout.list);
        inside.then(|| self.list.get(self.top + row)?.0).flatten()
    }
}

fn rows_of(r: Rect4) -> usize {
    (r.h / LINE_H) as usize
}

/// `滚动选择界面.ini`
#[derive(Resource, Clone)]
pub struct DialogLayout {
    panel: Rect4,
    speech: Rect4,
    list: Rect4,
    slider: Slider,
    speech_color: Color,
    choice_color: Color,
    selected: (Color, Color, Color),
}

impl DialogLayout {
    fn load(files: &crate::files::Files) -> Self {
        let ini = Ini::load(files, "滚动选择界面");
        let thumb = ini.rect("Select_Scroll_Btn");
        Self {
            panel: ini.rect("Main"),
            speech: ini.rect("InfoText"),
            list: ini.rect("Select_List"),
            slider: Slider {
                bar: ini.rect("Select_Scroll"),
                begin: ini.num("Select_Scroll", "SlideBegin"),
                end: ini.num("Select_Scroll", "SlideEnd"),
                thumb: Vec2::new(thumb.w, thumb.h),
            },
            speech_color: ini.color("InfoText", "Color"),
            choice_color: ini.color("Select_List", "MsgColor"),
            selected: (
                ini.color("Select_List", "SelColor"),
                ini.color("Select_List", "SelBorderColor"),
                ini.color("Select_List", "SelBgColor"),
            ),
        }
    }

    /// Top left of the window. The ini is for 800×600; a larger screen keeps it in the middle.
    fn origin(&self, win: Vec2) -> Vec2 {
        let spare = ((win - Vec2::new(crate::ui::W, crate::ui::H)) / 2.0).max(Vec2::ZERO);
        (Vec2::new(self.panel.x, self.panel.y) + spare).floor()
    }
}

#[derive(Component)]
pub struct DialogOverlay;

#[derive(Component)]
pub struct DialogPanel;

#[derive(Component)]
pub struct DialogSpeech(usize);

#[derive(Component)]
pub struct DialogRow(usize);

#[derive(Component)]
pub struct DialogThumb;

#[derive(Component)]
pub struct DeathOverlay;

#[derive(Component)]
pub struct DeathBodyText;

#[derive(Component)]
pub struct DeathReviveBtn;

/// The plain text of a script message.
pub fn strip_jx_tags(s: &str) -> String {
    rich_text::parse(s, Color::WHITE).into_iter().map(|c| c.0).collect()
}

pub fn spawn_dialog_ui(
    commands: &mut Commands,
    files: &crate::files::Files,
    images: &mut Assets<Image>,
) {
    let layout = DialogLayout::load(files);
    let art = crate::ui::load_spr_frame(files, images, r"\Spr\Ui3\NPC对话条\滚动选择对话条-小2.spr", 0);
    let thumb = crate::ui::load_spr_frame(files, images, r"\Spr\Ui3\好友qq\通用拖动条.spr", 0);
    let at = |r: Rect4| Node {
        position_type: PositionType::Absolute,
        left: Val::Px(r.x),
        top: Val::Px(r.y),
        width: Val::Px(r.w),
        height: Val::Px(r.h),
        ..default()
    };
    let line = |r: Rect4, i: usize| Rect4 { y: r.y + i as f32 * LINE_H, h: LINE_H, ..r };
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                display: Display::None,
                ..default()
            },
            GlobalZIndex(UiLayer::MODAL_DIALOG),
            UiSurface::new(UiSurfaceKind::DialogModal, UiLayer::MODAL_DIALOG),
            DialogOverlay,
        ))
        .with_children(|root| {
            let mut panel = root.spawn((at(layout.panel), DialogPanel));
            match art {
                Some(art) => panel.insert((ImageNode::new(art), BackgroundColor(ART_SHADE))),
                None => panel.insert(BackgroundColor(BG_PANEL)),
            };
            panel.with_children(|panel| {
                for i in 0..rows_of(layout.speech) {
                    panel.spawn((at(line(layout.speech, i)), BitmapText::default(), DialogSpeech(i)));
                }
                for i in 0..rows_of(layout.list) {
                    panel.spawn((
                        at(line(layout.list, i)),
                        BackgroundColor(Color::NONE),
                        BitmapText::default(),
                        DialogRow(i),
                    ));
                }
                let bar = layout.slider;
                let mut slider = panel.spawn((
                    at(Rect4 { x: bar.bar.x, y: bar.thumb_y(0, 0), w: bar.thumb.x, h: bar.thumb.y }),
                    DialogThumb,
                ));
                match thumb {
                    Some(thumb) => slider.insert(ImageNode::new(thumb)),
                    None => slider.insert(BackgroundColor(BORDER_GOLD)),
                };
            });
        });
    commands.insert_resource(layout);

    // Centered Death / Revive modal ("Về thành dưỡng sức")
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::srgba(0.03, 0.01, 0.01, 0.55)),
            GlobalZIndex(UiLayer::MODAL_DEATH),
            UiSurface::new(UiSurfaceKind::DeathModal, UiLayer::MODAL_DEATH),
            DeathOverlay,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    width: Val::Px(420.0),
                    max_width: Val::Percent(90.0),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(12.0),
                    padding: UiRect::all(Val::Px(16.0)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(12.0)),
                    ..default()
                },
                BackgroundColor(BG_PANEL),
                BorderColor::all(Color::srgb_u8(205, 76, 68)),
            ))
            .with_children(|panel| {
                panel
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            padding: UiRect::axes(Val::Px(10.0), Val::Px(7.0)),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border: UiRect::bottom(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(8.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgb_u8(54, 22, 20)),
                        BorderColor::all(BORDER_DIM),
                    ))
                    .with_children(|hdr| {
                        hdr.spawn((
                            BitmapText::label("Bạn đã trọng thương", 18.0, Color::srgb_u8(255, 198, 128)),
                        ));
                    });

                panel
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            padding: UiRect::all(Val::Px(12.0)),
                            justify_content: JustifyContent::Center,
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(8.0)),
                            ..default()
                        },
                        BackgroundColor(BG_CARD),
                        BorderColor::all(BORDER_DIM),
                    ))
                    .with_children(|body| {
                        body.spawn((
                            BitmapText::label("Nhân vật đã kiệt sức.\nHãy bấm nút bên dưới để về thành dưỡng sức.", 14.0, TEXT_MAIN).wrapped(350.0),
                            DeathBodyText,
                        ));
                    });

                panel
                    .spawn((
                        Node {
                            width: Val::Px(240.0),
                            height: Val::Px(42.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border: UiRect::all(Val::Px(2.0)),
                            border_radius: BorderRadius::all(Val::Px(8.0)),
                            ..default()
                        },
                        BackgroundColor(BG_CLOSE),
                        BorderColor::all(BORDER_GOLD),
                        DeathReviveBtn,
                    ))
                    .with_children(|btn| {
                        btn.spawn((
                            BitmapText::label("Về thành dưỡng sức", 16.0, TEXT_GOLD),
                        ));
                    });
            });
        });
}

pub fn update_dialog_ui(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    f: Res<Form>,
    audio: Res<Audio>,
    mut dialog: ResMut<DialogState>,
    mut ui_pointer: ResMut<UiPointerState>,
    mut last_page: Local<u64>,
    mut wheel: MessageReader<MouseWheel>,
    layout: Res<DialogLayout>,
    metrics: Res<UiLayoutMetrics>,
    revive_q: Query<(&ComputedNode, &UiGlobalTransform), With<DeathReviveBtn>>,
) {
    let notches: f32 = wheel
        .read()
        .map(|w| if w.unit == MouseScrollUnit::Line { w.y } else { w.y / 20.0 })
        .sum();
    if !f.in_game {
        dialog.hovered = None;
        dialog.revive_hovered = false;
        return;
    }

    let phys_cursor = ui_pointer.cursor_phys;

    if dialog.dead {
        dialog.open = false;
        dialog.hovered = None;
        let rev_hot = ui_pointer.allows(UiSurfaceKind::DeathModal)
            && phys_cursor.is_some_and(|pt| {
                revive_q
                    .iter()
                    .any(|(cn, tf)| cn.size.x > 0.0 && cn.contains_point(*tf, pt))
            });
        if rev_hot && !dialog.revive_hovered {
            audio.play_ui(UiSound::OverOutgameBtn);
        }
        dialog.revive_hovered = rev_hot;
        if (rev_hot && mouse.just_released(MouseButton::Left) && ui_pointer.allows_left(UiSurfaceKind::DeathModal))
            || keys.just_pressed(KeyCode::Enter)
        {
            audio.play_ui(UiSound::WndOpenClose);
            ui_pointer.consume_left();
            dialog.pending_revive = true;
        }
        return;
    }
    dialog.revive_hovered = false;

    if !dialog.open {
        dialog.hovered = None;
        dialog.held_click.on_close();
        *last_page = 0;
        return;
    }

    if dialog.page_serial != *last_page {
        dialog.held_click.on_open(mouse.pressed(MouseButton::Left));
        *last_page = dialog.page_serial;
        dialog.page = Page::new(&dialog.text, &dialog.options, &layout);
        dialog.page.select(0, &layout);
    }

    let allow_ptr = ui_pointer.allows(UiSurfaceKind::DialogModal);
    let left_held = mouse.pressed(MouseButton::Left);
    let left_just_released = mouse.just_released(MouseButton::Left);
    let click_ready = dialog.held_click.allow_click(left_held, left_just_released);
    if !click_ready && left_just_released {
        ui_pointer.consume_left();
    }
    let left_down = click_ready
        && mouse.just_pressed(MouseButton::Left)
        && ui_pointer.allows_left(UiSurfaceKind::DialogModal);
    let dialog = &mut *dialog;
    let page = &mut dialog.page;
    let cursor = ui_pointer
        .cursor_logical
        .filter(|_| allow_ptr)
        .map(|p| p - layout.origin(Vec2::new(metrics.win_w, metrics.win_h)));
    if notches != 0.0 {
        page.scroll(if notches > 0.0 { -1 } else { 1 }, &layout);
    }

    page.dragging &= left_held;
    if let Some(part) = cursor.and_then(|p| layout.slider.part_at(p)).filter(|_| left_down) {
        match part {
            SliderPart::Up => page.scroll(-1, &layout),
            SliderPart::Down => page.scroll(1, &layout),
            SliderPart::Track => page.dragging = true,
        }
        ui_pointer.consume_left();
    }
    if let Some(p) = cursor.filter(|_| page.dragging) {
        page.top = layout.slider.top_at(p.y, page.max_top(&layout));
    }

    let hovered = cursor.filter(|_| !page.dragging).and_then(|p| page.choice_at(p, &layout));
    if hovered.is_some() && hovered != dialog.hovered {
        audio.play_ui(UiSound::OverOutgameBtn);
        page.selected = hovered.unwrap_or(0);
    }
    dialog.hovered = hovered;

    let mut chosen: Option<usize> = None;
    // Original `KWndMessageListBox::OnLButtonDown` activates the row on mouse down.
    if left_down && hovered.is_some() {
        chosen = hovered;
        ui_pointer.consume_left();
    }
    if keys.just_pressed(KeyCode::ArrowUp) {
        page.select(page.selected.saturating_sub(1), &layout);
    }
    if keys.just_pressed(KeyCode::ArrowDown) {
        page.select(page.selected + 1, &layout);
    }
    const DIGITS: [KeyCode; 9] = [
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
    if let Some(i) = DIGITS.iter().position(|k| keys.just_pressed(*k)).filter(|i| *i < page.choices) {
        chosen = Some(i);
    }
    if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::Space) && page.choices == 1 {
        chosen = Some(page.selected);
    }

    if let Some(idx) = chosen {
        audio.play_ui(UiSound::WndOpenClose);
        if dialog.options.is_empty() {
            dialog.open = false;
            dialog.pending_close = true;
        } else {
            dialog.pending_choose = Some(idx);
        }
    }
}

#[allow(clippy::type_complexity)]
pub fn sync_dialog_ui(
    f: Res<Form>,
    mouse: Res<ButtonInput<MouseButton>>,
    dialog: Res<DialogState>,
    layout: Res<DialogLayout>,
    metrics: Res<UiLayoutMetrics>,
    mut nodes: ParamSet<(
        Query<&mut Node, With<DialogOverlay>>,
        Query<&mut Node, With<DeathOverlay>>,
        Query<&mut Node, With<DialogPanel>>,
        Query<&mut Node, With<DialogThumb>>,
    )>,
    mut death_body_q: Query<&mut BitmapText, (With<DeathBodyText>, Without<DialogSpeech>, Without<DialogRow>)>,
    mut death_btn_q: Query<(&mut BackgroundColor, &mut BorderColor), (With<DeathReviveBtn>, Without<DialogRow>)>,
    mut speech_q: Query<(&DialogSpeech, &mut BitmapText), Without<DialogRow>>,
    mut rows_q: Query<(&DialogRow, &mut BitmapText, &mut BackgroundColor)>,
) {
    if !f.in_game {
        return;
    }
    let pressed = mouse.pressed(MouseButton::Left);

    for mut n in &mut nodes.p1() {
        n.display = if dialog.dead { Display::Flex } else { Display::None };
    }
    if dialog.dead {
        let mut lines = vec!["Nhân vật đã trọng thương trên chiến trường.".to_string()];
        if dialog.death_lost_exp > 0 {
            lines.push(format!("• Tổn thất kinh nghiệm: -{} EXP", dialog.death_lost_exp));
        }
        if dialog.death_lost_money > 0 {
            if dialog.death_dropped_money > 0 {
                lines.push(format!(
                    "• Tổn thất ngân lượng: -{} lượng (rơi {} lượng tại chỗ)",
                    dialog.death_lost_money, dialog.death_dropped_money
                ));
            } else {
                lines.push(format!("• Tổn thất ngân lượng: -{} lượng", dialog.death_lost_money));
            }
        }
        let body_str = lines.join("\n");
        for mut t in &mut death_body_q {
            if t.text != body_str {
                t.text = body_str.clone();
            }
        }
        for (mut bg, mut border) in &mut death_btn_q {
            bg.0 = if dialog.revive_hovered && pressed {
                BG_OPT_PRESS
            } else if dialog.revive_hovered {
                BG_CLOSE_HOVER
            } else {
                BG_CLOSE
            };
            *border = BorderColor::all(if dialog.revive_hovered { BORDER_GOLD_HI } else { BORDER_GOLD });
        }
    }

    let shown = dialog.open && !dialog.dead;
    for mut n in &mut nodes.p0() {
        n.display = if shown { Display::Flex } else { Display::None };
    }
    if !shown {
        return;
    }
    let page = &dialog.page;
    let origin = layout.origin(Vec2::new(metrics.win_w, metrics.win_h));
    for mut n in &mut nodes.p2() {
        (n.left, n.top) = (Val::Px(origin.x), Val::Px(origin.y));
    }
    for mut n in &mut nodes.p3() {
        n.top = Val::Px(layout.slider.thumb_y(page.top, page.max_top(&layout)));
    }
    for (row, mut label) in &mut speech_q {
        // `VAlign=1`: a short speech is in the middle of its box.
        let above = rows_of(layout.speech).saturating_sub(page.speech.len()) / 2;
        let line = row.0.checked_sub(above).and_then(|i| page.speech.get(i));
        label.set_if_neq(line.map(|l| l.label(FONT, None)).unwrap_or_default());
    }
    for (row, mut label, mut bg) in &mut rows_q {
        let line = page.list.get(page.top + row.0);
        let selected = line.is_some_and(|l| l.0 == Some(page.selected));
        let (body, border, back) = layout.selected;
        label.set_if_neq(line.map(|l| l.1.label(FONT, selected.then_some((body, border)))).unwrap_or_default());
        bg.0 = if selected { back } else { Color::NONE };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> DialogLayout {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        DialogLayout::load(&crate::files::Files::scan_with_pak(&root, None))
    }

    #[test]
    fn the_window_is_where_the_ini_puts_it() {
        let l = layout();
        assert_eq!(l.origin(Vec2::new(800.0, 600.0)), Vec2::new(182.0, 130.0));
        assert_eq!(l.origin(Vec2::new(1920.0, 1080.0)), Vec2::new(742.0, 370.0));
        assert_eq!((l.panel.w, l.panel.h, l.list.y, l.slider.end), (433.0, 240.0, 136.0, 188.0));
        assert_eq!(l.speech_color, Color::srgb_u8(202, 230, 171));
        assert_eq!((rows_of(l.speech), rows_of(l.list)), (6, 6));
    }

    #[test]
    fn every_choice_of_a_long_list_can_be_chosen() {
        let l = layout();
        let options: Vec<String> = (1..=12).map(|i| format!("Lựa chọn {i}")).collect();
        let mut page = Page::new("Xin chào", &options, &l);
        assert_eq!(page.choice_at(Vec2::new(40.0, 137.0), &l), Some(0));
        assert_eq!(page.choice_at(Vec2::new(40.0, 227.5), &l), None, "below the last whole row");
        page.scroll(99, &l);
        assert_eq!(page.choice_at(Vec2::new(40.0, 136.0 + 5.5 * LINE_H), &l), Some(11));
        page.scroll(-99, &l);
        for _ in 0..20 {
            page.select(page.selected + 1, &l);
        }
        assert_eq!((page.selected, page.top), (11, 6));
        page.select(0, &l);
        assert_eq!(page.top, 0);
    }

    #[test]
    fn the_end_of_a_long_speech_stands_before_the_choices() {
        let l = layout();
        let page = Page::new(&"a<enter>".repeat(8), &["Được".into()], &l);
        assert_eq!(page.speech.len(), 6);
        let choices: Vec<_> = page.list.iter().map(|l| l.0).collect();
        assert_eq!((choices[0], *choices.last().unwrap()), (None, Some(0)));
        assert_eq!(page.choice_at(Vec2::new(40.0, 137.0), &l), None);
        assert_eq!(Page::new("a", &[], &l).list[0].1.text(), END_TALK);
    }

    #[test]
    fn opening_click_does_not_choose_the_first_dialog_row() {
        let mut dialog = DialogState {
            open: true,
            options: vec!["Giao dịch".into(), "Không giao dịch".into()],
            page_serial: 1,
            ..Default::default()
        };
        dialog.held_click.on_open(true);
        assert!(!dialog.held_click.allow_click(true, false));
        assert!(!dialog.held_click.allow_click(false, true));
        assert!(dialog.held_click.allow_click(true, false));
    }
}
