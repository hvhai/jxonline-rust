//! The original chat frame (`KUiMsgCentrePad`): message list, system messages, and the input
//! row of the player bar.

use std::collections::VecDeque;

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;

use crate::audio::{Audio, UiSound};
use crate::bitmap_font::{text_columns, BitmapText};
use crate::dialog_ui::DialogState;
use crate::files::Files;
use crate::rich_text::{self, RichLine, Slider, SliderPart};
use crate::ui::{load_spr_frames, Ini, Rect4, H};
use crate::ui_manager::{UiLayer, UiLayoutMetrics, UiPointerState, UiSurface, UiSurfaceKind};
use crate::{Form, Net};

const FONT: u32 = 12;
const LINE_H: f32 = 13.0;
const CHAR_W: f32 = 6.0;
/// Rows that exist; the frame shows as many as its height allows.
const ROWS_MAX: usize = 24;
const HEIGHT_MIN: f32 = 98.0;
const HEIGHT_MAX: f32 = ROWS_MAX as f32 * LINE_H;
/// `MaxMsgCount`
const LINES_MAX: usize = 120;
/// `MaxLen` of `InputEdit`
const DRAFT_MAX: usize = 80;
const MENU_ROW: Vec2 = Vec2::new(110.0, 22.0);
const SHADE: Color = Color::srgba(0.0, 0.0, 0.0, 0.55);
const DIM: Color = Color::srgb(0.5, 0.5, 0.5);

pub struct Channel {
    /// Name in the `say` command.
    pub key: &'static str,
    label: &'static str,
    /// The label on the button, at most five characters.
    short: &'static str,
    /// Section of `消息集合面板_左.ini` with the colours.
    ini: &'static str,
    icon: &'static str,
    /// The server refuses the other ones.
    open: bool,
}

pub const CHANNELS: [Channel; 5] = [
    Channel { key: "all", label: "Thế giới", short: "Chung", ini: "世界", icon: "世界", open: true },
    Channel { key: "team", label: "Tổ đội", short: "Đội", ini: "队伍", icon: "队伍", open: true },
    Channel { key: "faction", label: "Phái", short: "Phái", ini: "同门", icon: "门派", open: true },
    Channel { key: "whisper", label: "Mật", short: "Mật", ini: "附近玩家", icon: "密人", open: false },
    Channel { key: "tong", label: "Bang", short: "Bang", ini: "同帮", icon: "城市", open: false },
];

/// Lines of one list, the newest last.
#[derive(Default)]
struct Log {
    lines: VecDeque<(usize, RichLine)>,
    /// Lines below the shown ones.
    back: usize,
}

impl Log {
    /// A reader who scrolled up keeps the lines they look at.
    fn push(&mut self, channel: usize, chars: &[(char, Color)], columns: usize) {
        for line in rich_text::wrap(chars, columns) {
            self.lines.push_back((channel, line));
            if self.back > 0 {
                self.back += 1;
            }
        }
        while self.lines.len() > LINES_MAX {
            self.lines.pop_front();
        }
        self.back = self.back.min(self.lines.len().saturating_sub(1));
    }

    fn max_top(&self, rows: usize) -> usize {
        self.lines.len().saturating_sub(rows)
    }

    fn top(&self, rows: usize) -> usize {
        self.max_top(rows).saturating_sub(self.back)
    }

    fn set_top(&mut self, top: usize, rows: usize) {
        self.back = self.max_top(rows).saturating_sub(top);
    }

    fn scroll(&mut self, up: i32, rows: usize) {
        self.back = self.back.saturating_add_signed(up as isize).min(self.max_top(rows));
    }

    /// `TextBottom=1`: a short list is at the bottom.
    fn row(&self, row: usize, rows: usize) -> Option<&(usize, RichLine)> {
        let empty = rows.saturating_sub(self.lines.len());
        self.lines.get(self.top(rows) + row.checked_sub(empty)?)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Drag {
    /// Distance from the cursor to the top left of the frame.
    Move(Vec2),
    /// Distance from the cursor to the top of the frame.
    Size(f32),
    Scroll,
}

#[derive(Resource)]
pub struct ChatState {
    pub typing: bool,
    pub draft: String,
    channel: usize,
    menu: bool,
    chat: Log,
    system: Log,
    system_open: bool,
    shade: bool,
    height: f32,
    /// How far the frame was moved from its place in the ini.
    moved: Vec2,
    drag: Option<Drag>,
}

impl Default for ChatState {
    fn default() -> Self {
        let mut state = Self {
            typing: false,
            draft: String::new(),
            channel: 0,
            menu: false,
            chat: Log::default(),
            system: Log::default(),
            system_open: true,
            shade: false,
            height: 140.0,
            moved: Vec2::ZERO,
            drag: None,
        };
        state.push_sys("Chào mừng đến với Võ Lâm Truyền Kỳ!");
        state.push_sys("Enter: Chat, H: Lên ngựa, G: Bản đồ, I: Hành trang, 1-9: Uống thuốc");
        state
    }
}

/// `MsgColor` of both lists.
const SYSTEM_COLOR: Color = Color::srgb(1.0, 249.0 / 255.0, 148.0 / 255.0);
const LIST_COLUMNS: usize = (280.0 / CHAR_W) as usize;

impl ChatState {
    /// What a player said. Their text is shown as it is: tags in it do nothing.
    pub fn push(&mut self, key: &str, sender: &str, body: &str) {
        let channel = CHANNELS.iter().position(|c| c.key == key).unwrap_or(0);
        let tag = if channel == 0 { String::new() } else { format!("[{}] ", CHANNELS[channel].label) };
        let chars: Vec<_> = format!("{tag}{sender}: {body}").chars().map(|c| (c, Color::WHITE)).collect();
        self.chat.push(channel, &chars, LIST_COLUMNS);
    }

    pub fn push_sys(&mut self, msg: impl AsRef<str>) {
        let chars = rich_text::parse(msg.as_ref().trim(), SYSTEM_COLOR);
        if !chars.iter().all(|c| c.0.is_whitespace()) {
            self.system.push(0, &chars, LIST_COLUMNS);
        }
    }

    fn rows(&self) -> usize {
        ((self.height / LINE_H) as usize).min(ROWS_MAX)
    }

    /// The end of the draft that fits in the input box.
    fn draft_tail(&self, columns: usize) -> String {
        let mut tail: Vec<char> = Vec::new();
        for c in self.draft.chars().rev() {
            tail.push(c);
            if text_columns(&tail.iter().rev().collect::<String>()) > columns {
                tail.pop();
                break;
            }
        }
        tail.into_iter().rev().collect()
    }
}

/// `消息集合面板_左.ini` and the input row of `UiPlayerBar.ini`, for a window of 800×600.
#[derive(Resource, Clone)]
pub struct ChatLayout {
    main: Rect4,
    list: Rect4,
    scroll: Rect4,
    scroll_begin: f32,
    /// From `SlideEnd` to the end of the bar, kept when the frame grows.
    scroll_below: f32,
    thumb: Rect4,
    size_btn: Rect4,
    shade_btn: Rect4,
    move_btn: Rect4,
    system: Rect4,
    system_list: Rect4,
    system_up: Rect4,
    system_down: Rect4,
    system_open: Rect4,
    channel_btn: Rect4,
    input: Rect4,
    send: Rect4,
    input_color: Color,
    focus_color: Color,
    channel_colors: Vec<(Color, Color)>,
}

impl ChatLayout {
    fn load(files: &Files) -> Self {
        let pad = Ini::load(files, "消息集合面板_左");
        let bar = Ini::load(files, "UiPlayerBar");
        let mut main = pad.rect("Main");
        let mut system = pad.rect("SysRoom");
        let input = bar.rect("InputEdit");
        // The ini puts the system messages over the input row. Both lists go up to clear it.
        let up = (system.y + system.h - (input.y - 3.0)).max(0.0);
        main.y -= up;
        system.y -= up;
        let scroll = pad.rect("ChatRoom_Scroll");
        let room = pad.rect("ChatRoom");
        Self {
            main,
            list: Rect4 { x: room.x, ..pad.rect("ChatRoom_List") },
            scroll: Rect4 { x: room.x + scroll.x, ..scroll },
            scroll_begin: pad.num("ChatRoom_Scroll", "SlideBegin"),
            scroll_below: scroll.h - pad.num("ChatRoom_Scroll", "SlideEnd"),
            thumb: pad.rect("ChatRoom_Scroll_Btn"),
            size_btn: pad.rect("SizeBtn"),
            shade_btn: pad.rect("ShadowBtn"),
            move_btn: pad.rect("MoveImg"),
            system,
            system_list: pad.rect("SysRoom_List"),
            system_up: pad.rect("SysRoom_Up"),
            system_down: pad.rect("SysRoom_Down"),
            system_open: pad.rect("SysRoom_Open"),
            channel_btn: bar.rect("ChannelBtn"),
            input,
            send: bar.rect("SendBtn"),
            input_color: bar.color("InputEdit", "Color"),
            focus_color: bar.color("InputEdit", "FocusBKColor").with_alpha(0.7),
            channel_colors: CHANNELS
                .iter()
                .map(|c| (pad.color(c.ini, "TextColor"), pad.color(c.ini, "TextBorderColor")))
                .collect(),
        }
    }

    /// Where the 800×600 ini frame is in the window: at the left, on the bottom.
    fn origin(win: Vec2) -> Vec2 {
        Vec2::new(0.0, (win.y - H).max(0.0).floor())
    }

    /// The parts for the place and height of the frame, in window pixels.
    fn parts(&self, state: &ChatState, win: Vec2) -> Parts {
        let origin = Self::origin(win);
        let grown = state.height - self.list.h;
        // The bottom of the frame stays when the height changes.
        let top = origin + Vec2::new(self.main.x, self.main.y) + state.moved - Vec2::new(0.0, grown);
        let at = |r: Rect4, by: Vec2| Rect4 { x: r.x + by.x, y: r.y + by.y, ..r };
        let low = top + Vec2::new(0.0, grown);
        let scroll = Rect4 { h: self.scroll.h + grown, ..at(self.scroll, top) };
        let sys = origin + Vec2::new(self.system.x, self.system.y);
        let channel = at(self.channel_btn, origin);
        Parts {
            list: Rect4 { h: state.height, ..at(self.list, top) },
            size_btn: at(self.size_btn, top),
            shade_btn: at(self.shade_btn, low),
            move_btn: at(self.move_btn, low),
            slider: Slider {
                bar: scroll,
                begin: self.scroll_begin,
                end: scroll.h - self.scroll_below,
                thumb: Vec2::new(self.thumb.w, self.thumb.h),
            },
            system_list: at(self.system_list, sys),
            system_up: at(self.system_up, sys),
            system_down: at(self.system_down, sys),
            system_open: at(self.system_open, sys),
            input: at(self.input, origin),
            send: at(self.send, origin),
            menu: Rect4 {
                x: channel.x,
                y: channel.y - CHANNELS.len() as f32 * MENU_ROW.y,
                w: MENU_ROW.x,
                h: CHANNELS.len() as f32 * MENU_ROW.y,
            },
            channel,
            top,
        }
    }

    /// Keeps the whole frame in the window.
    fn clamp(&self, state: &mut ChatState, win: Vec2) {
        let base = Self::origin(win) + Vec2::new(self.main.x, self.main.y);
        let bottom = base.y + self.list.h;
        state.height = state.height.clamp(HEIGHT_MIN, HEIGHT_MAX.min(win.y).max(HEIGHT_MIN));
        let room = (win.x - self.list.x - self.list.w).max(0.0);
        state.moved.x = state.moved.x.clamp(-base.x, room - base.x);
        state.moved.y = state.moved.y.clamp((state.height - bottom).min(0.0), 0.0);
    }
}

/// Rectangles in window pixels.
#[derive(Clone, Copy)]
struct Parts {
    top: Vec2,
    list: Rect4,
    size_btn: Rect4,
    shade_btn: Rect4,
    move_btn: Rect4,
    slider: Slider,
    system_list: Rect4,
    system_up: Rect4,
    system_down: Rect4,
    system_open: Rect4,
    channel: Rect4,
    input: Rect4,
    send: Rect4,
    menu: Rect4,
}

impl Parts {
    fn menu_row(&self, i: usize) -> Rect4 {
        Rect4 { y: self.menu.y + i as f32 * MENU_ROW.y, h: MENU_ROW.y, ..self.menu }
    }
}

/// A node of the frame; `sync_chat_ui` places all of them.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub enum ChatPart {
    /// Takes the clicks on the buttons at the left of the list.
    Handles,
    List,
    Line(usize),
    Size,
    Bar,
    Thumb,
    Shade,
    Move,
    /// Takes the clicks on the buttons of the system messages.
    SystemHandles,
    SystemList,
    SystemLine(usize),
    SystemUp,
    SystemDown,
    SystemOpen,
    /// The dark bar behind the input row, which has no art.
    InputRow,
    Channel,
    Input,
    Send,
    Menu,
    MenuRow(usize),
    MenuIcon(usize),
    MenuLabel(usize),
}

/// Frames of a button: normal, pressed or on, under the cursor.
#[derive(Component)]
pub struct ChatFrames(Vec<Handle<Image>>);

pub fn spawn_chat_ui(commands: &mut Commands, files: &Files, images: &mut Assets<Image>) {
    let layout = ChatLayout::load(files);
    let node = || Node { position_type: PositionType::Absolute, ..default() };
    let z = |by: i32| GlobalZIndex(UiLayer::HUD_CHAT + by);
    for part in [ChatPart::List, ChatPart::SystemList] {
        commands.spawn((node(), BackgroundColor(Color::NONE), z(0), part));
    }
    for part in [ChatPart::Handles, ChatPart::SystemHandles, ChatPart::InputRow, ChatPart::Menu] {
        // Only these take the pointer: a click on a message goes to the game world.
        let above = if part == ChatPart::Menu { 30 } else { 0 };
        let back = match part {
            ChatPart::InputRow => Color::srgba(0.0, 0.0, 0.0, 0.45),
            // `MenuBkColor`
            ChatPart::Menu => Color::srgb_u8(32, 32, 32),
            _ => Color::NONE,
        };
        commands.spawn((
            node(),
            BackgroundColor(back),
            z(above),
            UiSurface::new(UiSurfaceKind::Chat, UiLayer::HUD_CHAT + above),
            part,
        ));
    }
    let lines = (0..ROWS_MAX).map(ChatPart::Line);
    let system = (0..(layout.system_list.h / LINE_H) as usize).map(ChatPart::SystemLine);
    for part in lines.chain(system).chain([ChatPart::Input, ChatPart::Channel]) {
        commands.spawn((node(), BitmapText::default(), BackgroundColor(Color::NONE), z(1), part));
    }
    let mut art = |part: ChatPart, path: String, above: i32| {
        let frames = load_spr_frames(files, images, &path);
        let image = frames.first().cloned().unwrap_or_default();
        let mode = if part == ChatPart::Bar {
            NodeImageMode::Tiled { tile_x: false, tile_y: true, stretch_value: 1.0 }
        } else {
            NodeImageMode::Auto
        };
        commands.spawn((
            node(),
            ImageNode { image, image_mode: mode, ..default() },
            ChatFrames(frames),
            z(above),
            part,
        ));
    };
    for (part, name) in [
        (ChatPart::Bar, "聊天条中部改"),
        (ChatPart::Size, "聊天条底部改"),
        (ChatPart::Shade, "聊天条阴影按钮"),
        (ChatPart::Move, "聊天条顶部改"),
        (ChatPart::SystemUp, "提示信息窗－上"),
        (ChatPart::SystemDown, "提示信息窗－下"),
        (ChatPart::SystemOpen, "提示信息窗－开关"),
    ] {
        art(part, format!(r"\Spr\Ui3\聊天条\{name}.spr"), if part == ChatPart::Bar { 1 } else { 2 });
    }
    art(ChatPart::Thumb, r"\Spr\Ui3\好友qq\通用拖动条.spr".into(), 3);
    art(ChatPart::Send, r"\Spr\Ui3\主界面\主界面按钮-聊天发送.spr".into(), 1);
    for (i, channel) in CHANNELS.iter().enumerate() {
        let path = format!(r"\Spr\Ui3\主界面\主界面按钮-{}频道选择.spr", channel.icon);
        art(ChatPart::MenuIcon(i), path, 32);
    }
    for i in 0..CHANNELS.len() {
        commands.spawn((node(), BackgroundColor(Color::NONE), z(31), ChatPart::MenuRow(i)));
        commands.spawn((node(), BitmapText::default(), z(32), ChatPart::MenuLabel(i)));
    }
    commands.insert_resource(layout);
}

/// Sends the draft, or runs it when it starts with `/`.
fn submit(
    chat: &mut ChatState,
    net: &Net,
    remote: &crate::RemotePlayers,
    inv: &crate::inv_ui::InventoryState,
) {
    let msg = std::mem::take(&mut chat.draft).trim().to_string();
    chat.typing = false;
    chat.chat.back = 0;
    if msg.is_empty() {
        return;
    }
    let Some(rest) = msg.strip_prefix('/') else {
        let _ = net.tx.send(format!("say {} {msg}", CHANNELS[chat.channel].key));
        return;
    };
    let mut it = rest.split_whitespace();
    let cmd = it.next().unwrap_or("").to_ascii_lowercase();
    let target_name = rest.split_once(' ').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    match cmd.as_str() {
        "giup" | "help" => {
            chat.push_sys("Lệnh: /gd [tên] mở giao dịch · /tui xem túi đồ · /dua [uid] [sl] đưa đồ · /lay [uid] lấy lại · /tien [số] đưa tiền · /khoa khóa · /nhan đồng ý · /tu từ chối · /huy hủy");
        }
        "tui" => {
            if inv.bag.is_empty() {
                chat.push_sys("Hành trang trống.");
            } else {
                for it in inv.bag.iter().take(20) {
                    chat.push_sys(format!("[{}] {} x{}", it.uid, it.name, it.count));
                }
            }
        }
        "gd" => {
            let found = if let Ok(id) = target_name.parse::<u32>() {
                Some((id, target_name.clone()))
            } else {
                remote.names.iter()
                    .find(|(_, n)| n.eq_ignore_ascii_case(&target_name))
                    .map(|(id, n)| (*id, n.clone()))
            };
            match found {
                Some((id, name)) => {
                    let _ = net.tx.send(format!("trade {id}"));
                    chat.push_sys(format!("Đã gửi lời mời giao dịch tới [{name}]."));
                }
                None => chat.push_sys("Không thấy người chơi đó quanh đây. Hãy lại gần và thử lại."),
            }
        }
        "nhan" => { let _ = net.tx.send("trade_accept".into()); }
        "tu" => { let _ = net.tx.send("trade_decline".into()); }
        "huy" => { let _ = net.tx.send("trade_cancel".into()); }
        "khoa" => { let _ = net.tx.send("trade_lock".into()); }
        "tien" => {
            match it.next().and_then(|v| v.parse::<i32>().ok()) {
                Some(n) if n >= 0 => { let _ = net.tx.send(format!("trade_cash {n}")); }
                _ => chat.push_sys("Dùng: /tien [số lượng]"),
            }
        }
        "dua" => {
            match it.next().and_then(|v| v.parse::<u32>().ok()) {
                Some(uid) => {
                    let qty = it.next().and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).max(1);
                    let _ = net.tx.send(format!("trade_offer {uid} {qty}"));
                }
                None => chat.push_sys("Dùng: /dua [uid] [số lượng]"),
            }
        }
        "lay" => {
            match it.next().and_then(|v| v.parse::<u32>().ok()) {
                Some(uid) => { let _ = net.tx.send(format!("trade_remove {uid}")); }
                None => chat.push_sys("Dùng: /lay [uid]"),
            }
        }
        _ => chat.push_sys("Lệnh không hợp lệ. Gõ /giup để xem hướng dẫn."),
    }
}

fn select_channel(chat: &mut ChatState, i: usize) {
    if CHANNELS[i].open {
        chat.channel = i;
    } else {
        chat.push_sys(format!("Kênh {} chưa mở!", CHANNELS[i].label));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_chat_ui(
    f: Res<Form>,
    mut kb: MessageReader<KeyboardInput>,
    mut wheel: MessageReader<MouseWheel>,
    mouse: Res<ButtonInput<MouseButton>>,
    dialog: Res<DialogState>,
    minimap: Res<crate::minimap::MinimapState>,
    p0: Res<crate::p0_ui::P0State>,
    net: Res<Net>,
    audio: Res<Audio>,
    layout: Res<ChatLayout>,
    metrics: Res<UiLayoutMetrics>,
    mut chat: ResMut<ChatState>,
    mut ui_pointer: ResMut<UiPointerState>,
    remote: Res<crate::RemotePlayers>,
    inv: Res<crate::inv_ui::InventoryState>,
) {
    let notches: f32 =
        wheel.read().map(|w| if w.unit == MouseScrollUnit::Line { w.y } else { w.y / 20.0 }).sum();
    if !f.in_game {
        kb.clear();
        chat.drag = None;
        chat.menu = false;
        return;
    }
    let chat = &mut *chat;
    let win = Vec2::new(metrics.win_w, metrics.win_h);
    layout.clamp(chat, win);
    let parts = layout.parts(chat, win);
    let rows = chat.rows();
    let system_rows = (parts.system_list.h / LINE_H) as usize;
    let cursor = ui_pointer.cursor_logical.filter(|_| ui_pointer.active_modal.is_none());

    // The wheel works over the messages, where the clicks go to the game world.
    if let Some(p) = cursor.filter(|_| notches != 0.0 && !ui_pointer.covers_chat()) {
        let up = if notches > 0.0 { 1 } else { -1 };
        if parts.list.contains(p) || parts.slider.bar.contains(p) {
            chat.chat.scroll(up, rows);
        } else if chat.system_open && parts.system_list.contains(p) {
            chat.system.scroll(up, system_rows);
        }
    }

    let pressed = mouse.just_pressed(MouseButton::Left);
    if !mouse.pressed(MouseButton::Left) {
        chat.drag = None;
    }
    if let Some(p) = cursor.filter(|_| pressed && ui_pointer.allows_left(UiSurfaceKind::Chat)) {
        let menu_row = (0..CHANNELS.len()).find(|&i| chat.menu && parts.menu_row(i).contains(p));
        let was_open = std::mem::take(&mut chat.menu);
        if let Some(i) = menu_row {
            select_channel(chat, i);
        } else if parts.channel.contains(p) {
            chat.menu = !was_open;
        } else if parts.send.contains(p) {
            submit(chat, &net, &remote, &inv);
        } else if parts.input.contains(p) {
            chat.typing = true;
        } else if parts.size_btn.contains(p) {
            chat.drag = Some(Drag::Size(p.y - parts.top.y));
        } else if parts.move_btn.contains(p) {
            chat.drag = Some(Drag::Move(p - chat.moved));
        } else if parts.shade_btn.contains(p) {
            chat.shade = !chat.shade;
        } else if parts.system_open.contains(p) {
            chat.system_open = !chat.system_open;
        } else if parts.system_up.contains(p) {
            chat.system.scroll(1, system_rows);
        } else if parts.system_down.contains(p) {
            chat.system.scroll(-1, system_rows);
        } else {
            match parts.slider.part_at(p) {
                Some(SliderPart::Up) => chat.chat.scroll(1, rows),
                Some(SliderPart::Down) => chat.chat.scroll(-1, rows),
                Some(SliderPart::Track) => chat.drag = Some(Drag::Scroll),
                None => {}
            }
        }
        audio.play_ui(UiSound::OverOutgameBtn);
    } else if pressed {
        chat.menu = false;
    }
    if ui_pointer.allows(UiSurfaceKind::Chat) || chat.drag.is_some() {
        ui_pointer.consume_left();
    }
    if let (Some(p), Some(drag)) = (ui_pointer.cursor_logical, chat.drag) {
        match drag {
            Drag::Move(grab) => chat.moved = (p - grab).round(),
            Drag::Size(grab) => chat.height = (chat.height + parts.top.y - (p.y - grab)).round(),
            Drag::Scroll => chat.chat.set_top(parts.slider.top_at(p.y, chat.chat.max_top(rows)), rows),
        }
        layout.clamp(chat, win);
    }

    // Enter opens the input; skip while another window takes the keyboard.
    if dialog.open || minimap.blocks_keyboard() || p0.blocks_keyboard() || ui_pointer.active_modal.is_some() {
        kb.clear();
        return;
    }
    for ev in kb.read().filter(|ev| ev.state.is_pressed()) {
        match &ev.logical_key {
            Key::Enter if chat.typing => submit(chat, &net, &remote, &inv),
            Key::Enter => chat.typing = true,
            Key::Backspace if chat.typing => {
                chat.draft.pop();
            }
            _ if chat.typing => {
                for ch in ev.text.iter().flat_map(|t| t.chars()).filter(|c| !c.is_control()) {
                    if chat.draft.chars().count() < DRAFT_MAX {
                        chat.draft.push(ch);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The parts exist only while the game world is shown, as the rest of the HUD.
#[allow(clippy::type_complexity)]
pub fn sync_chat_ui(
    f: Res<Form>,
    mouse: Res<ButtonInput<MouseButton>>,
    pointer: Res<UiPointerState>,
    layout: Res<ChatLayout>,
    metrics: Res<UiLayoutMetrics>,
    chat: Res<ChatState>,
    mut q: Query<(
        &ChatPart,
        &mut Node,
        Option<&mut BitmapText>,
        Option<&mut BackgroundColor>,
        Option<(&mut ImageNode, &ChatFrames)>,
    )>,
) {
    let parts = layout.parts(&chat, Vec2::new(metrics.win_w, metrics.win_h));
    let rows = chat.rows();
    let cursor = pointer.cursor_logical.filter(|_| pointer.allows(UiSurfaceKind::Chat));
    let row_of = |r: Rect4, i: usize| Rect4 { y: r.y + i as f32 * LINE_H, h: LINE_H, ..r };
    let shade = if chat.shade { SHADE } else { Color::NONE };
    for (part, mut node, label, back, art) in &mut q {
        let mut on = false;
        let mut text = None;
        let mut fill = None;
        let rect = match *part {
            ChatPart::Handles => {
                let top = parts.size_btn.y;
                Some(Rect4 { h: parts.move_btn.y + parts.move_btn.h - top, ..parts.size_btn })
            }
            ChatPart::List => {
                fill = Some(shade);
                Some(parts.list)
            }
            ChatPart::Line(i) => {
                let line = chat.chat.row(i, rows).filter(|_| i < rows);
                text = line.map(|(channel, l)| l.label(FONT, layout.channel_colors.get(*channel).copied()));
                line.map(|_| row_of(parts.list, i))
            }
            ChatPart::Size => Some(parts.size_btn),
            ChatPart::Bar => {
                let top = parts.size_btn.y + parts.size_btn.h - 1.0;
                Some(Rect4 { x: parts.size_btn.x, y: top, w: parts.size_btn.w, h: parts.shade_btn.y - top })
            }
            ChatPart::Thumb => Some(Rect4 {
                x: parts.slider.bar.x + layout.thumb.x,
                y: parts.slider.thumb_y(chat.chat.top(rows), chat.chat.max_top(rows)),
                ..layout.thumb
            }),
            ChatPart::Shade => Some(parts.shade_btn),
            ChatPart::Move => Some(parts.move_btn),
            ChatPart::SystemHandles => {
                let h = parts.system_open.y + parts.system_open.h - parts.system_up.y;
                Some(Rect4 { h, ..parts.system_up })
            }
            ChatPart::SystemList => {
                fill = Some(shade);
                chat.system_open.then_some(parts.system_list)
            }
            ChatPart::SystemLine(i) => {
                let rows = (parts.system_list.h / LINE_H) as usize;
                let line = chat.system.row(i, rows).filter(|_| chat.system_open);
                text = line.map(|(_, l)| l.label(FONT, None));
                line.map(|_| row_of(parts.system_list, i))
            }
            ChatPart::SystemUp => Some(parts.system_up),
            ChatPart::SystemDown => Some(parts.system_down),
            ChatPart::SystemOpen => {
                on = !chat.system_open;
                Some(parts.system_open)
            }
            ChatPart::InputRow => {
                let left = parts.channel.x - 4.0;
                let right = parts.send.x + parts.send.w + 2.0;
                Some(Rect4 { x: left, y: parts.send.y, w: right - left, h: parts.send.h })
            }
            ChatPart::Channel => {
                let color = layout.channel_colors.get(chat.channel).map_or(Color::WHITE, |c| c.0);
                let label = CHANNELS[chat.channel].short;
                text = Some(BitmapText { text: label.into(), size: FONT, color, ..default() });
                Some(Rect4 { x: parts.channel.x - 3.0, y: parts.input.y + 1.0, h: LINE_H, ..parts.channel })
            }
            ChatPart::Input => {
                fill = Some(if chat.typing { layout.focus_color } else { Color::NONE });
                let columns = (parts.input.w / CHAR_W) as usize - 1;
                let (line, color) = if chat.typing {
                    (format!("{}_", chat.draft_tail(columns)), layout.input_color)
                } else if chat.draft.is_empty() {
                    ("Nhấn Enter để trò chuyện".into(), DIM)
                } else {
                    (chat.draft_tail(columns), DIM)
                };
                text = Some(BitmapText { text: line, size: FONT, color, ..default() });
                Some(parts.input)
            }
            ChatPart::Send => Some(parts.send),
            ChatPart::Menu => chat.menu.then_some(parts.menu),
            ChatPart::MenuRow(i) => {
                let row = parts.menu_row(i);
                let hot = CHANNELS[i].open && cursor.is_some_and(|p| row.contains(p));
                fill = Some(if hot { Color::srgba(1.0, 1.0, 1.0, 0.15) } else { Color::NONE });
                chat.menu.then_some(row)
            }
            ChatPart::MenuIcon(i) => {
                let row = parts.menu_row(i);
                chat.menu.then_some(Rect4 { x: row.x + 1.0, y: row.y + 1.0, w: 20.0, h: 20.0 })
            }
            ChatPart::MenuLabel(i) => {
                let color = if !CHANNELS[i].open {
                    DIM
                } else {
                    layout.channel_colors.get(i).map_or(Color::WHITE, |c| c.0)
                };
                text = Some(BitmapText { text: CHANNELS[i].label.into(), size: FONT, color, ..default() });
                let row = parts.menu_row(i);
                chat.menu.then_some(Rect4 { x: row.x + 26.0, y: row.y + 5.0, w: row.w - 26.0, h: LINE_H })
            }
        };
        let Some(r) = rect.filter(|_| f.in_game) else {
            if node.display != Display::None {
                node.display = Display::None;
            }
            continue;
        };
        let want = Node {
            position_type: PositionType::Absolute,
            display: Display::Flex,
            left: Val::Px(r.x),
            top: Val::Px(r.y),
            width: Val::Px(r.w),
            height: Val::Px(r.h),
            // `sync_bitmap_texts` owns it.
            justify_content: node.justify_content,
            ..default()
        };
        node.set_if_neq(want);
        if let Some((mut label, text)) = label.zip(text) {
            label.set_if_neq(text);
        }
        if let Some((mut back, fill)) = back.zip(fill) {
            back.set_if_neq(BackgroundColor(fill));
        }
        if let Some((mut image, frames)) = art {
            let hot = cursor.is_some_and(|p| r.contains(p));
            let frame = match (on || hot && mouse.pressed(MouseButton::Left), hot) {
                (true, _) => 1,
                (_, true) => 2,
                _ => 0,
            };
            let shown = frames.0.get(frame).or(frames.0.first());
            if let Some(shown) = shown.filter(|h| **h != image.image) {
                image.image = shown.clone();
            }
            let dim = matches!(part, ChatPart::MenuIcon(i) if !CHANNELS[*i].open);
            let tint = if dim { DIM } else { Color::WHITE };
            if image.color != tint {
                image.color = tint;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> ChatLayout {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/client");
        ChatLayout::load(&Files::scan_with_pak(&root, None))
    }

    const SMALL: Vec2 = Vec2::new(800.0, 600.0);

    #[test]
    fn the_parts_do_not_cover_each_other_at_800x600() {
        let (l, state) = (layout(), ChatState::default());
        let p = l.parts(&state, SMALL);
        assert_eq!((p.list.x, p.list.w, p.list.h), (15.0, 280.0, 140.0));
        assert!(p.list.y + p.list.h <= p.system_list.y + 2.0, "the ini lets them touch by 2 px");
        assert!(p.system_list.y + p.system_list.h <= p.send.y);
        // The quick slots of the bar start at 545.
        assert!(p.send.y + p.send.h <= 545.0 && p.input.x + p.input.w < p.send.x);
        assert_eq!(l.channel_colors[1].0, Color::srgb_u8(64, 190, 255));
        // The same distance from the bottom in a larger window.
        assert_eq!(l.parts(&state, Vec2::new(1920.0, 1080.0)).input.y, p.input.y + 480.0);
    }

    #[test]
    fn the_frame_grows_upwards_and_stays_in_the_window() {
        let (l, mut state) = (layout(), ChatState::default());
        let before = l.parts(&state, SMALL);
        state.height = 200.0;
        let after = l.parts(&state, SMALL);
        assert_eq!(after.list.y + after.list.h, before.list.y + before.list.h);
        assert_eq!(after.move_btn.y, before.move_btn.y);
        assert!(after.slider.bar.h == before.slider.bar.h + 60.0);
        for (moved, height) in [(Vec2::splat(-5000.0), 5000.0), (Vec2::splat(5000.0), 0.0)] {
            (state.moved, state.height) = (moved, height);
            l.clamp(&mut state, SMALL);
            let p = l.parts(&state, SMALL);
            assert!(p.size_btn.x >= 0.0 && p.top.y >= 0.0 && p.list.x + p.list.w <= 800.0, "{moved}");
            // The ini lets the last handle go 4 px over the system messages.
            assert!(p.move_btn.y + p.move_btn.h <= p.system_up.y + 4.0, "{moved}");
        }
    }

    #[test]
    fn a_reader_who_scrolled_up_keeps_the_lines() {
        let mut log = Log::default();
        let say = |log: &mut Log, n: usize| log.push(0, &rich_text::parse(&format!("dòng {n}"), Color::WHITE), 40);
        (0..3).for_each(|n| say(&mut log, n));
        assert!(log.row(0, 5).is_none() && log.row(4, 5).unwrap().1.text() == "dòng 2", "at the bottom");
        (3..20).for_each(|n| say(&mut log, n));
        assert_eq!(log.row(4, 5).unwrap().1.text(), "dòng 19");
        log.scroll(3, 5);
        assert_eq!(log.row(4, 5).unwrap().1.text(), "dòng 16");
        say(&mut log, 20);
        assert_eq!(log.row(4, 5).unwrap().1.text(), "dòng 16");
        log.set_top(0, 5);
        assert_eq!(log.row(0, 5).unwrap().1.text(), "dòng 0");
        (0..500).for_each(|n| say(&mut log, n));
        assert_eq!(log.lines.len(), LINES_MAX);
        assert!(log.row(0, 5).is_some());
    }

    #[test]
    fn players_cannot_colour_their_text_and_closed_channels_cannot_be_selected() {
        let mut state = ChatState::default();
        state.push("team", "A", "<color=red>x");
        let (channel, line) = state.chat.lines.back().unwrap();
        assert_eq!((*channel, line.text().as_str()), (1, "[Tổ đội] A: <color=red>x"));
        for (i, channel) in CHANNELS.iter().enumerate() {
            state.channel = 0;
            select_channel(&mut state, i);
            assert_eq!(state.channel, if channel.open { i } else { 0 });
        }
    }

    #[test]
    fn the_input_shows_the_end_of_a_long_draft() {
        let state = ChatState { draft: "một hai ba".into(), ..default() };
        assert_eq!(state.draft_tail(6), "hai ba");
        assert_eq!(state.draft_tail(50), "một hai ba");
    }
}
