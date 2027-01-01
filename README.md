<div align="center">

<img src="docs/assets/banner.png" alt="XR500 Local Rust + SLAM Studio" width="100%" />

<br />

<p>
  <strong>Local Rust + React controller for Liectroux XR500 (Xiamen Lilin T2/T3) robot vacuums.</strong><br />
  Connects directly over LAN using the onboard HoSLAM map stream (TCP 9999) and Tuya v3.3 local protocol (TCP 6668). No Tuya Cloud account or internet access is required at runtime.
</p>

<p>
  <img src="https://img.shields.io/badge/Rust-Single%20Binary-18181b?style=flat-square&logo=rust&logoColor=fb923c" alt="Rust Single Binary" />
  <img src="https://img.shields.io/badge/React-19%20%2B%20Tailwind-18181b?style=flat-square&logo=react&logoColor=38bdf8" alt="React 19" />
  <img src="https://img.shields.io/badge/HoSLAM-Port%209999%201Hz-18181b?style=flat-square" alt="HoSLAM Port 9999" />
  <img src="https://img.shields.io/badge/Tuya%20LAN-v3.3%20%2F%206668-18181b?style=flat-square" alt="Tuya Local v3.3" />
  <img src="https://img.shields.io/badge/License-MIT-18181b?style=flat-square" alt="MIT License" />
</p>

<p>
  <a href="#features">Features</a> &nbsp;·&nbsp;
  <a href="#quick-setup">Quick Setup</a> &nbsp;·&nbsp;
  <a href="#usage">Web Studio & CLI</a> &nbsp;·&nbsp;
  <a href="#verified-xr500t3-protocol">Protocol</a> &nbsp;·&nbsp;
  <a href="#run-on-boot-systemd">Systemd</a>
</p>

</div>

---

## Features

| Capability | What it does |
| :--- | :--- |
| **Single Native Binary** | Rust (`tokio` + `axum` + `rust-embed`) compiles the backend, CLI, LAN scanner, and embedded React UI into one standalone binary. |
| **Local SLAM Stream** | Reads the vacuum's live occupancy grid (`hoslmap\0`), cleaned area (`hoslcac\0`), and 1 Hz trajectory (`hosltraj`) directly from onboard TCP port `9999` without Tuya Cloud. |
| **Quick Map & Room Management** | Silent house-mapping mode (suction and water off) for unmapped robots, plus room auto-segmentation (`DP 101`) and map reset (`DP 13`). |
| **Room Editing & Cleaning (PRG)** | Split (`0x31`) and merge (`0x32`) rooms with adjacency checks, automatic exit from cut-line drawing mode, and room-targeted cleaning (`0x37`) via `DP 104/105/108/109`. |
| **Local Room Scheduler** | Schedule per-room cleaning on a local clock (`GET/POST /api/schedules`, `PATCH/DELETE /api/schedules/{id}`), persisted in private gitignored `docs/schedules.json` with warnings when room IDs change. |
| **Virtual Wall Editor** | Select, drag endpoints, and delete virtual walls directly on the map canvas. |
| **Permanent Custom Places** | Define clickable named areas anchored in Tuya coordinates with drag resizing (e.g., a corridor, under a dining table, or entryway) and clean them with one click. |
| **Multiple Cleaning Modes** | Select native rooms (`1`), saved places (`N`), rectangular zones (`2`), freehand brush spots (`3`), go-to/spot pins (`4`), or saved presets. |
| **XR500-PRG Profile** | Dedicated DP profile for XR500-PRG (`modelId: 000001y75v`) alongside existing T2/T3 support. |
| **Optional Cloud Map Sync** | `scripts/sync_map.py` (using `~/.config/xr500/cloud.env` mode `600`) refreshes `~/.config/xr500/lay.bin`, which the panel reloads automatically. |
| **Poop Guard** | Drop `DP 15 (0x1A)` No-Go exclusion bubbles (`5`/`P`), optional pre-flight floor confirmation, and optional webcam anomaly auto-halt. |
| **Hardware Controls** | Suction, mop water flow, Y-pattern mop (`DP 104` on T3 / `DP 113` on PRG), edge clean, speaker volume, DND, consumables, and manual RC drive. |

---

## Quick Setup

### 1. Build the Single Binary
The React frontend is pre-built in `static/` and automatically embedded into the Rust binary at compile time.

```bash
git clone https://github.com/shinjuku712/xr500-re.git
cd xr500-re
cargo build --release
```

Your binary is ready at `./target/release/xr500`.

### 2. Scan Your Wi-Fi Subnet
Make sure your machine is on the same Wi-Fi network as the vacuum:

```bash
./target/release/xr500 scan
```

Note your **IP Address** (e.g. `192.168.x.x`) and **Device ID (`gwId`)**.

### 3. Configure `.env`
- **Live SLAM Maps & Tracking (`Port 9999`):** Unencrypted TCP — only requires the robot's LAN IP.
- **Sending Commands (`Port 6668`):** The stock firmware encrypts local TCP commands with a device-specific 16-character AES-128 `LOCAL_KEY`. You only need to obtain this key once (either offline from flash via internal Micro-USB / 3.3V UART — see [`docs/hardware_notes.md`](docs/hardware_notes.md) — or via a one-time export from an existing Smart Life / Tuya Smart pairing). After that, Tuya Cloud is not used.

```bash
cp .env.example .env
```

Edit `.env` (wrap `LOCAL_KEY` in single quotes if it contains special characters):

```ini
DEVICE_IP=192.168.1.100
DEVICE_ID=your_device_id_here
LOCAL_KEY='your_16_char_local_key'
DEVICE_PORT=6668
SIMULATION_MODE=false
```

> [!IMPORTANT]
> **Force-close the Tuya / Smart Life mobile app** before connecting — Tuya vacuums only accept **one active local TCP socket** on port `6668` at a time.

---

## Usage

### Launch the Local Web Studio
```bash
./target/release/xr500 web --host 127.0.0.1 --port 4185
```
Open **`http://127.0.0.1:4185`** in your browser.

| Shortcut | Action |
| :---: | :--- |
| `1` | **Select** rooms or permanent Custom Places (double-click to rename/edit) |
| `N` | **`+ Place`** — drag a box over any multi-room area (e.g. Corridor) to save permanently |
| `2` | **Zone** — draw one-off rectangular cleaning zones |
| `3` | **Brush** — freehand paint spots to deep-clean |
| `4` | **Pin** — drop a Go-To or Spot Clean target pin |
| `5` / `P` | **💩 Poop Pin** — drop a No-Go exclusion bubble (pushed via `DP 15 0x1A`) |
| `6` / `7` | **No-Go Zone** / **Virtual Wall** |
| `8` / `H` | **Pan** map (or middle-click / `Alt+Drag` in any mode) |
| `R` | Reset zoom & fit entire house to screen |
| `Esc` | Clear current selection |

### Native CLI
```bash
xr500 scan                         # UDP 6667 LAN discovery
xr500 status                       # Live JSON telemetry from port 6668
xr500 locate                       # Trigger audible "I am here" chime
xr500 start | pause | dock         # Mission controls
xr500 suction strong               # turnoff | gentle | normal | strong
xr500 water high                   # closed | low | middle | high
xr500 clean-rooms 0 2 --passes 2   # Clean specific room IDs via DP 15 (0x14)
xr500 raw-set 26 80                # Set any raw DP directly
```

### Frontend Development (Optional)
```bash
cd web-ui
npm install
npm run dev       # Vite dev server on :5173 (proxies /api -> :8000)
npm run build     # Rebuilds production bundle into static/ (re-run cargo build to embed)
```

---

## Verified XR500T3 Protocol

Reverse-engineered and hardware-verified on live **Liectroux XR500T3** (`Lilin T3`):

- **Onboard HoSLAM Live Stream (Local TCP Port `9999`, Unencrypted):**
  - `b'hoslmap\0'` + `u32_le len` + `6 × u32_le (dock_x, dock_y, origin_x, origin_y, width, height)` + raw probabilistic occupancy grid (`128`=unknown, `<112`=wall, `>136`=free floor).
  - `b'hoslcac\0'` + `u32_le len` + `f32_le area_m2` + `u32_le duration_s`.
  - `b'hosltraj'` + `u32_le len` + `N × (f32_le x, f32_le y)` where pixel coordinates are `px = origin_x - y`, `py = origin_y - x`.
- **Tuya Local v3.3 (`Port 6668`, AES-128-ECB + CRC32):**
  - Core DPs: `1` (`switch_go`), `2` (`pause`), `3` (`switch_charge`), `4` (`mode`), `5` (`status`), `6` (`clean_time`), `7` (`clean_area`), `8` (`battery`), `9` (`suction`), `10` (`cistern`), `11` (`seek`), `12` (`direction_control`), `15` (`command_trans`), `17/19/21/23` (consumables), `25` (`dnd`), `26` (`volume`), `27` (`break_clean`), `28` (`fault`), `104` (`y_mop`).
  - `DP 15` (`command_trans`) binary frame: `[0xAA][len_hi][len_lo][cmd][...data][sum(cmd+data) & 0xFF]`
    - `0x14` → **Select Rooms:** `[passes][room_count][...room_ids]`
    - `0x28` → **Zone Clean:** `[1][zone_count] + N × [4][4 × (x, y) i16_be]`
    - `0x16` → **Go-To Point:** `[x i16_be][y i16_be]`
    - `0x1A` → **No-Go / Poop Zones:** `[zone_count] + N × [0][4][4 × (x, y) i16_be]`
  - **Clockwise Polygon Requirement:** XR500T3 SLAM polygons **must use Clockwise (`CW`) vertex winding** (`top-left → top-right → bottom-right → bottom-left`). Counter-clockwise boxes cause the robot to abort at the zone boundary and return to dock.

### Verified XR500-PRG Protocol

Verified against the official Thing Model (`modelId: 000001y75v`) and live device logs (see [`docs/prg_schema.json`](docs/prg_schema.json)):

- **Core DPs:** `2` (`power_go`), `3` (`mode`), `5` (`status`), `6` (`electricity_left`), `14` (`suction`), `16` (`clean_area`), `17` (`clean_time`), `101` (`pause`), `102` (`water_mode`), `103` (`reset_map`), `104` (`request`), `105` (`command`), `106` (`path_data`), `107` (`switch_disturb`), `108` (`smart_rooms`), `109` (`rooms_msg`), `110` (`break_clean`), `111` (`voice_language`), `112` (`volume_set`), `113` (`y_mop`).
- **Required Room Editing Sequence:**
  1. `DP 104 = "in_map"`
  2. `DP 105 = 0x30` (query rooms)
  3. `DP 108 = "edit_rooms"`
  4. `DP 104 = "get_map"`
  5. Brief wait while listening for frames (~500 ms–1 s)
  6. `DP 105 = 0x31` (split) or `0x32` (merge), monitoring `DP 109` for result bits.
- **Note:** The panel checks room adjacency before sending a merge request, and exits cut-line drawing mode automatically after a split line is drawn.

**`DP 109` (`rooms_msg`) Bitmap Bits:**

| Bit | Value | Label |
| ---: | ---: | :--- |
| 0 | 1 | `split` |
| 1 | 2 | `merger` |
| 2 | 4 | `map` |
| 3 | 8 | `robot_cleaning` |
| 4 | 16 | `active_split` |
| 5 | 32 | `not_by_human` |
| 6 | 64 | `save_fail` |
| 7 | 128 | `split_success` |
| 8 | 256 | `merger_success` |
| 9 | 512 | `choice_no_found` |
| 10 | 1024 | `count_error` |
| 11 | 2048 | `choice_set_ok` |

### Local Room Scheduler

The backend runs a background check every ~30 s in local server time (`GET/POST /api/schedules`, `PATCH/DELETE /api/schedules/{id}`). Schedules are stored in private, gitignored `docs/schedules.json` (empty by default). The UI warns when a saved `room_id` no longer exists in the current map (for example, after a `split` or `merge`).

Deep-dive docs:
- [`docs/dp_schema.json`](docs/dp_schema.json) — Complete DP definitions for T2 & T3 revisions
- [`docs/prg_schema.json`](docs/prg_schema.json) — Complete DP definitions for XR500-PRG (`000001y75v`)
- [`docs/raw_payloads.md`](docs/raw_payloads.md) — Binary struct layouts
- [`docs/hardware_notes.md`](docs/hardware_notes.md) — SoC, UART 3.3V, Micro-USB, and `code.pack` firmware notes

---

## Run on Boot (`systemd --user`)

Create `~/.config/systemd/user/xr500-web.service`:

```ini
[Unit]
Description=Liectroux XR500 Local Web Controller
After=network-online.target

[Service]
Type=simple
WorkingDirectory=/path/to/xr500-re
ExecStart=/path/to/xr500-re/target/release/xr500 web --host 127.0.0.1 --port 4185
Restart=always
RestartSec=5
EnvironmentFile=/path/to/xr500-re/.env

[Install]
WantedBy=default.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now xr500-web.service
```

---

## License

Released under the [MIT License](LICENSE).

## Room colors from a map snapshot

The panel reads `~/.config/xr500/lay.bin` (override: `XR500_LAY_BIN`) and reloads it when it changes. It is used for display and to check split and merge requests. It is private: keep it out of the repository. To replace it:

```bash
cp NEW-lay.bin ~/.config/xr500/ && chmod 600 ~/.config/xr500/NEW-lay.bin
ln -sfn NEW-lay.bin ~/.config/xr500/lay.bin
```

### Cloud Map Sync (Optional)

To refresh `~/.config/xr500/lay.bin` from the cloud snapshot, configure credentials in `~/.config/xr500/cloud.env` (`chmod 600`) and run `scripts/sync_map.py`. The panel reloads `~/.config/xr500/lay.bin` automatically when it changes.
