# jxonline-rust

A Rust reimplementation of **JX Online (Sword Heroes Fate / Võ Lâm Truyền Kỳ)** — including archive/asset decoders, a standalone RoleDB service (`goddess`), a login gateway & router (`bishop`), a TCP game server with embedded Lua scripting, and a Bevy-based client.

## Workspace Layout

### Libraries (`crates/`)
- **`jx-pak`** — Reads Kingsoft XPack (`.pak`) archives, virtual path ID hashing, and UCL decompression.
- **`jx-data`** — Loads loose-disk JX data trees (INI, TAB tables, GBK / UTF-8 BOM text decoding, region obstacles, and VFS lookups).
- **`jx-spr`** — Decodes Kingsoft `.spr` sprite files into RGBA frames.
- **`jx-role`** — Shared account/character schema (`TRoleData`-equivalent, Five-Elements starter builder), IEEE 802.3 CRC32 integrity verification, Goddess RPC protocol, and Bishop↔GameServer control protocol.

### Binaries (`bins/`)
- **`goddess`** — Standalone RoleDB server (default TCP port `5001`) storing accounts and characters as atomic JSON files under `data/roledb/` (max 3 roles/account, CRC32 check, TTL session locking, periodic snapshots).
- **`bishop`** — Standalone Login Gateway & GameServer router (default TCP port `5622` for clients, `5632` for GameServer links). Authenticates accounts and manages up to 3 characters per account (create/select/delete) via `goddess`, routes players by map ID and load to a registered `gameserver`, and issues single-use login handoff tokens.
- **`gameserver`** — 18 Hz tick TCP game server loading world/region data, obstacle grids, town safe zones, player tables, NPC patrol & combat, death/revive, ground loot drops with Five-Elements visible/hidden affixes, NPC dialog/quest/formula scripts via Lua 5.4 (with a Lua 4 compatibility prelude), `bishop` registration + token handoff, and `goddess` persistence (autosave + save-on-disconnect, falling back gracefully to RAM if offline).
- **`client`** — Bevy 0.20 client connecting through `bishop` by default with the original INI-driven screens (start, server list, login, character select), character create / delete, seamless handoff to `gameserver`, multithreaded region streaming, click/hold movement with A* pathfinding on main map and minimap, Khinh Công leap, interpolated monsters, ground loot pickup, layered Male (`MA_*`) & Female (`FM_*`) player & 3-layer mounted horse sprite animations, animated **Vòng sáng Hoàng Kim** foot halo, authentic Vietnamese VLTK 1 UI3 panels (`[C]` Status & Silhouette Equipment, `[I]` Bag with Five-Elements & Hoàng Kim styling, `[S]` Skills, `[G]` 29-node World Map, Kỳ Trân Các button for its shop, `[H]` Mount/Dismount, `[1..9]` Quick items, `[Tab]` Minimap, `[Enter]` Chat, `[F2..F8]` Skill hotkeys, `[M]` Mute), and BGM/SFX audio playback (CoreAudio on macOS, PulseAudio/ALSA on Linux).
- **`pak-unpack`** — Extracts a single virtual path from JX `.pak` archives.
- **`pak-export`** — Bulk-exports required server/client tables, maps, sprites, ground tiles, NPC/player assets, and audio into `data/`.

## Key Features

- **Discord Community**: [https://discord.gg/ycahSAPd66](https://discord.gg/ycahSAPd66)
- **100% Vietnamese Localization**: Authentic VLTK 1 Vietnamese UI3 art (`data/client/Spr/Ui3/vltk_vi/`) and official dictionary (`data/client/settings/vi_dict.tsv`: 1,973 translated skills, NPCs, items, and maps).
- **56 Loaded World Maps**: Iconic cities, sects, and legendary zones (Ba Lăng Huyện, Biện Kinh, Lâm An, Thành Đô, Phượng Tường, Đại Lý, Thiếu Lâm, Nga Mi, Cái Bang, Côn Lôn, Thúy Yên, Hoa Sơn, Tần Lăng, Vĩnh Lạc, Long Môn, Thạch Cổ, etc.) with interactive 29-node World Map (`[G]`).
- **Male & Female Characters (`MA_*` & `FM_*`)**: Full multi-part layered animations, gender-specific equipment silhouettes, and gender/mounted combat & hoofbeat SFX.
- **3-Layer Horse Riding**: Authentic `MA_HH/HB/HT` horse sprites with per-direction Z-ordering and speed boost (`[H]`).
- **Trang bị Hoàng Kim + Vòng sáng Hoàng Kim**: Iconic An Bang / Định Quốc / Hoàng Kim weapons (`quality = 2`) with golden inventory borders, Kỳ Trân Các (bottom bar button) Hoàng Kim chest (`10,000 lượng`), and animated foot-level golden halo (`sl_07_罗汉阵.spr`) synced across multiplayer.
- **Persistent Accounts & Multiplayer**: Full `goddess` RoleDB + `bishop` Gateway + `gameserver` cluster with live multiplayer rendering, equipment/gender/halo sync, and chat (`[Enter]`).

## Prerequisites

- Rust toolchain (edition 2021)
- Extracted game data under `data/server` and `data/client`
- **Runtime shared libraries (loaded via `dlopen` — no dev headers / `pkg-config` needed):**
  - **Linux**:
    - `gameserver`: `liblua5.4.so.0`
    - `client`: `libwayland-client` and `libpulse-simple.so.0` (falls back to `libasound.so.2`)
  - **macOS**:
    - `gameserver`: `lua@5.4` (`brew install lua@5.4`; loads `liblua.5.4.dylib` from Homebrew or `JX_LUA_LIB`)
    - `client`: native AppKit/Metal windowing and CoreAudio (`AudioToolbox.framework`) — no extra libraries required

> Note: The root `Cargo.toml` sets `[profile.dev.package."*"] opt-level = 2` so Bevy dependencies run at playable speeds during development while keeping workspace crates debuggable.

## Quick Start

### One-Command Launch (`./start.sh`)

Start the full server cluster (`goddess` → `bishop` → `gameserver`) in a single command:

```bash
./start.sh            # Foreground server cluster (Ctrl+C to stop cleanly)
./start.sh --client   # Start all servers and launch the Bevy client (-c)
./start.sh -d         # Start all servers in the background (logs in logs/, PIDs in .run/)
./start.sh status     # Check daemon status and listening ports
./start.sh stop       # Stop background servers in reverse order
```

Optional environment variables: `JX_RELEASE=1` (release build), `JX_PUBLIC_HOST=127.0.0.1`, `JX_GODDESS_PORT=5001`, `JX_BISHOP_CLIENT_PORT=5622`, `JX_BISHOP_GS_PORT=5632`, `JX_GS_PORT=6666`.
Works out-of-the-box on both Linux and macOS (Bash 3.2+ compatible).

### VIP Test Accounts (Lv.150 + Hoàng Kim)

Log in with any password (e.g. `1234`) on these accounts to auto-provision a **Lv.150** character equipped with the full **Trang bị Hoàng Kim** set, **Vòng sáng Hoàng Kim**, **Chiếu Dạ Ngọc Sư Tử**, 99× potions, and **100,000,000 lượng**:
- **Male**: `gm`, `vip`
- **Female**: `nu`, `ngami`, `thuyyen`, `gm_nu`, `vip_nu`

Any other account name (e.g. `test`) starts as a standard Lv.1 character with 500 lượng.

### From Start to the Game

The client opens on the start screen: **Bắt đầu trò chơi** → pick a server → log in → pick or create a character. Every step works with the mouse or with the arrow keys, `Tab`, `Enter` and `Esc`.

- The server list is `data/client/settings/ServerList.ini`. The client sends passwords as plain text, so keep only servers you trust in it; the bundled list has `127.0.0.1` only.
- **Ghi nhớ** saves the account name in `login.ini` under `$XDG_CONFIG_HOME/jxonline` (default `~/.config/jxonline`), next to the last server. The password is never saved.
- If the window never appears on Linux X11, the input method service (for example `ibus`) may not be answering. Start with `XMODIFIERS=@im=none ./start.sh --client`.

### In-Game Controls & Hotkeys

| Key | Action |
|---|---|
| `C` | Character Attributes (Thuộc tính nhân vật) |
| `I` | Inventory (Hành trang) |
| `S` | Martial Arts & Skills (Võ công kỹ năng) |
| `G` | World Map & Fast Travel (Bản đồ thế giới) |
| `P` | Party (Tổ đội) |
| `F12` | Quests (Nhiệm vụ) |
| Kỳ Trân Các button (bottom bar) | Kỳ Trân Các Shop (Thuốc, Chiến Mã, Rương Hoàng Kim) |
| `H` | Mount / Dismount Horse (Lên / Xuống ngựa) |
| `1`–`9` | Use the item in quick slot 1–9. Drop a bag item on a slot to bind it; right-click a slot to use it |
| Left-click with an item on the mouse | Put it down. An item in the way changes places with it |
| `Shift` + left-click | Split a stack in the bag or chest |
| Arrow keys | Move (or use the left mouse button) |
| `Space` | Khinh Công leap towards the cursor, once learned |
| `R` / `V` | Toggle Run/Walk · Meditate (Thiền) |
| `Z` | Toggle Auto |
| Right-click | Use the skill in the right slot |
| `Ctrl` + right-click | Open the menu of another player, when you can invite them to your party |
| `Tab` | Toggle Minimap |
| `Enter` | Open / Send Chat. The button at the left of the input selects the channel: everyone, party or faction |
| `↑` / `↓`, `Enter`, `1`–`9` | Choose an answer in an NPC dialog |
| `F2`–`F8` | Select the bound skill. Press the key while hovering a skill to bind it |
| `M` | Mute / Unmute Audio |
| `-` / `=` | Volume down / up |
| `Esc` | Close the open panel, or open the system menu |

### System Options (Tùy chọn)

Open **Tùy chọn hệ thống** on the start screen, or press `Esc` in the game and choose **Tùy chọn**. You can choose full screen or a window, the window size (800×600 to 2560×1440, up to the size of your monitor), and the music and sound volume. Full screen always uses the size of the monitor.

The choices are saved in `options.ini` in `$XDG_CONFIG_HOME/jxonline`, `%APPDATA%\jxonline` or `~/.config/jxonline`. Delete the file to go back to the defaults.

### Manual Launch (Per Service)

#### 1. Start Goddess (RoleDB Server)

```bash
cargo run -p goddess -- [data/roledb] [port]
```

Defaults to `data/roledb` on port `5001` (env: `JX_GODDESS_DIR`, `JX_GODDESS_PORT`).

#### 2. Start Bishop (Login Gateway & Router)

```bash
cargo run -p bishop -- [client_port] [gs_port] [goddess_addr]
```

Defaults to client port `5622`, GameServer link port `5632`, connecting to `127.0.0.1:5001` (env: `JX_BISHOP_CLIENT_PORT`, `JX_BISHOP_GS_PORT`, `JX_GODDESS_ADDR`).

#### 3. Start the Game Server

```bash
cargo run -p gameserver -- [data/server] [port] [goddess_addr] [bishop_addr]
```

Defaults to `data/server` on port `6666`, connecting to Goddess at `127.0.0.1:5001` and Bishop at `127.0.0.1:5632` (env: `JX_GODDESS_ADDR`, `JX_BISHOP_ADDR`, `JX_PUBLIC_HOST`; pass `none` or `off` to disable either dependency).

#### 4. Start the Client

```bash
cargo run -p client -- [data/client] [host:port]
```

Connects to Bishop at `127.0.0.1:5622` by default (env: `JX_SERVER_ADDR`). Optional environment variables:
- `JX_AUTOLOGIN=acct:pass` — Automatically log in, pick/create a starter role, and enter game.
- `JX_MOUNT=1` — Automatically mount horse after entering game.
- `JX_OPEN_PANELS=1` / `JX_OPEN_INV=1` / `JX_SHOW_TIP=1` — Auto-open HUD/Inventory/Tooltip panels on enter.
- `JX_SHOT=file.png` — Capture a screenshot and exit.
- `JX_PHASE=start|server|login|select` — Screen to open or capture instead of entering the game (`select` needs `JX_AUTOLOGIN`).
- `JX_WINDOW=800x600` — Run in a window of this size for this run. It does not change the saved options.

## Asset Tooling

Extract a single file from `.pak` archives:

```bash
cargo run -p pak-unpack -- --root /path/to/jx/Client [--list package.ini] [--out file] '\settings\...'
```

Export asset sets into `data/`:

```bash
cargo run -p pak-export -- [client|spr|ground|npc|player|audio|ui]
```

Running `pak-export` without a subcommand performs the default server/client export.

- `ui` exports the start, login, character select and HUD layouts with their sprites and bitmap fonts. It reads the installed client in `JX_GAME_ROOT` (loose files first, then `.pak`) and never overwrites: files that differ are listed and kept.
- `JX_OUT_ROOT=/some/dir` writes to another directory instead of `data/`, so you can compare before copying.

## Testing

```bash
cargo test
```

## License

MIT
