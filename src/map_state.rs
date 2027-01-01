//! Local Floorplan State, Optional Cached LZ4 Room Overlay, and Persistent Map Config
//! (Custom Places, No-Go Zones, Virtual Walls, Poop Hazards, Room Names/Colors).

use crate::hoslam::{HoSlamClient, RoomLayer};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const PALETTE: &[&str] = &[
    "#38bdf8", "#34d399", "#fbbf24", "#a78bfa", "#f472b6", "#2dd4bf", "#fb7185", "#60a5fa",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Room {
    pub id: u32,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub polygon: Vec<[f64; 2]>,
    #[serde(default)]
    pub label_pos: [f64; 2],
    #[serde(default)]
    pub area_m2: f64,
    #[serde(default = "default_suction")]
    pub suction: String,
    #[serde(default = "default_water")]
    pub water: String,
    #[serde(default)]
    pub bbox: Option<[f64; 4]>,
    #[serde(default)]
    pub bbox_overlap_ids: Vec<u32>,
}

fn default_suction() -> String {
    "normal".into()
}
fn default_water() -> String {
    "closed".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoGoZone {
    pub id: String,
    pub name: String,
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualWall {
    pub id: String,
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoopHazard {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub radius_px: f64,
    pub label: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomPlace {
    pub id: String,
    pub name: String,
    pub color: String,
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub area_m2: f64,
    pub passes: u8,
    // Real-world anchor (Tuya units), captured once at draw time. The grid's
    // pixel origin shifts as HoSLAM's bounding box grows with exploration, so
    // x1..y2 above are re-derived from this anchor on every read (see
    // `located_place`) instead of being trusted as-is; otherwise an old place
    // silently re-targets whatever room now sits at that stale pixel offset.
    #[serde(default)]
    pub tx1: i32,
    #[serde(default)]
    pub ty1: i32,
    #[serde(default)]
    pub tx2: i32,
    #[serde(default)]
    pub ty2: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedConfig {
    #[serde(default)]
    real_rooms: Vec<Room>,
    #[serde(default)]
    no_go_zones: Vec<NoGoZone>,
    #[serde(default)]
    virtual_walls: Vec<VirtualWall>,
    #[serde(default)]
    poop_hazards: Vec<PoopHazard>,
    #[serde(default)]
    custom_places: Vec<CustomPlace>,
}

struct CachedOverlay {
    width: usize,
    height: usize,
    origin_x: i32,
    origin_y: i32,
    dock_x: f64,
    dock_y: f64,
    min_x: usize,
    max_x: usize,
    min_y: usize,
    max_y: usize,
    grid: Vec<u8>,
    rooms: Vec<Room>,
}

type LayStamp = (PathBuf, std::time::SystemTime, u64);

/// A part of a split must be at least this many 5 cm cells (0.1 m²).
const MIN_PART_CELLS: usize = 40;

pub struct MapState {
    config_path: PathBuf,
    hoslam: Option<HoSlamClient>,
    /// Saved room map, reloaded when the file behind `lay.bin` changes.
    overlay: Mutex<(Option<LayStamp>, Option<Arc<CachedOverlay>>)>,
    lay_override: Option<PathBuf>,
    cfg: Mutex<PersistedConfig>,
}

impl MapState {
    pub fn new(robot_ip: Option<String>, simulation: bool) -> Arc<Self> {
        let config_path = PathBuf::from("docs/map_config.json");
        let persisted = load_persisted(&config_path);
        let hoslam = if !simulation {
            robot_ip.map(|ip| HoSlamClient::spawn(ip, 9999))
        } else {
            None
        };
        Arc::new(Self {
            config_path,
            hoslam,
            overlay: Mutex::new((None, None)),
            lay_override: None,
            cfg: Mutex::new(persisted),
        })
    }

    /// Offline state over one room map, for tests. Never use it to save config.
    #[cfg(test)]
    pub fn for_lay(lay: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            config_path: lay.with_extension("config.json"),
            hoslam: None,
            overlay: Mutex::new((None, None)),
            lay_override: Some(lay),
            cfg: Mutex::new(PersistedConfig::default()),
        })
    }

    fn overlay(&self) -> Option<Arc<CachedOverlay>> {
        let path = self.lay_override.clone().unwrap_or_else(lay_path);
        let stamp = fs::canonicalize(&path).ok().and_then(|real| {
            let meta = fs::metadata(&real).ok()?;
            Some((real, meta.modified().ok()?, meta.len()))
        });
        let mut cache = self.overlay.lock().unwrap();
        if stamp.is_some() && stamp != cache.0 {
            // Keep the previous map while a new file is incomplete or invalid.
            if let Some(fresh) = load_local_lay_bin(&path) {
                *cache = (stamp, Some(Arc::new(fresh)));
            }
        }
        cache.1.clone()
    }

    /// Checks a cut line (Tuya units) against the saved room map. Endpoints that
    /// stop inside the room are extended to just past its walls. Returns the
    /// line to send, or why it cannot divide the room.
    pub fn check_split(
        &self,
        room_id: u8,
        line: (i16, i16, i16, i16),
    ) -> Result<(i16, i16, i16, i16), String> {
        let ov = self.overlay().ok_or("Sem mapa salvo para conferir a linha.")?;
        let cells = room_cells(&ov, room_id)?;
        let (ox, oy) = (ov.origin_x as f64, ov.origin_y as f64);
        let cell = |x: i16, y: i16| [(x as f64 + ox) / 10.0, (oy - y as f64) / 10.0];
        let (mut a, mut b) = (cell(line.0, line.1), cell(line.2, line.3));
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if len < 1.0 {
            return Err("Linha de corte curta demais.".into());
        }
        let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        let (w, h) = (ov.width, ov.height);
        let inside = |p: [f64; 2]| {
            p[0] >= 0.0 && p[1] >= 0.0 && (p[0] as usize) < w && (p[1] as usize) < h
                && cells[p[1] as usize * w + p[0] as usize]
        };
        // Walk outwards to the last room cell on the ray. Gaps of up to 1 m
        // (furniture, inner walls, unmapped holes) are crossed; another room ends it.
        let extend = |p: [f64; 2], d: [f64; 2]| {
            let mut last = None;
            for i in 0..2000 {
                let s = i as f64 * 0.5;
                let q = [p[0] + d[0] * s, p[1] + d[1] * s];
                if q[0] < 0.0 || q[1] < 0.0 || q[0] as usize >= w || q[1] as usize >= h {
                    break;
                }
                if inside(q) {
                    last = Some(s);
                } else if ov.grid[q[1] as usize * w + q[0] as usize] < 240
                    || s - last.unwrap_or(0.0) > 20.0
                {
                    break;
                }
            }
            last.map(|s| [p[0] + d[0] * (s + 3.0), p[1] + d[1] * (s + 3.0)])
        };
        let (new_a, new_b) = (extend(a, [-u[0], -u[1]]), extend(b, u));
        let tuya = |p: [f64; 2]| {
            let clamp = |v: f64| v.round().clamp(-32768.0, 32767.0) as i16;
            (clamp(p[0] * 10.0 - ox), clamp(oy - p[1] * 10.0))
        };
        let (mut x1, mut y1, mut x2, mut y2) = line;
        if let Some(p) = new_a {
            a = p;
            (x1, y1) = tuya(p);
        }
        if let Some(p) = new_b {
            b = p;
            (x2, y2) = tuya(p);
        }
        let before = large_parts(&cells, w);
        let mut cut = cells.clone();
        let v = [b[0] - a[0], b[1] - a[1]];
        for (i, c) in cut.iter_mut().enumerate().filter(|(_, c)| **c) {
            let p = [(i % w) as f64 + 0.5 - a[0], (i / w) as f64 + 0.5 - a[1]];
            let t = ((p[0] * v[0] + p[1] * v[1]) / (v[0] * v[0] + v[1] * v[1])).clamp(0.0, 1.0);
            // 0.75 > half a cell diagonal, so the cut also blocks diagonal lines.
            if (p[0] - v[0] * t).hypot(p[1] - v[1] * t) <= 0.75 {
                *c = false;
            }
        }
        if large_parts(&cut, w) <= before {
            return Err("A linha não atravessa o cômodo de parede a parede: nada seria dividido.".into());
        }
        Ok((x1, y1, x2, y2))
    }

    /// Two rooms can merge only if their cells touch: the robot refuses (DP 109 = 2)
    /// when even a one-cell wall separates them.
    pub fn check_merge(&self, room_a: u8, room_b: u8) -> Result<(), String> {
        let ov = self.overlay().ok_or("Sem mapa salvo para conferir os cômodos.")?;
        let (a, b) = (room_cells(&ov, room_a)?, room_cells(&ov, room_b)?);
        let (w, h) = (ov.width as isize, ov.height as isize);
        let near = (0..w * h).filter(|&i| a[i as usize]).any(|i| {
            let (x, y) = (i % w, i / w);
            (-1..=1).any(|dy| (-1..=1).any(|dx| {
                let (nx, ny) = (x + dx, y + dy);
                nx >= 0 && ny >= 0 && nx < w && ny < h && b[(ny * w + nx) as usize]
            }))
        });
        if near { Ok(()) } else { Err("Os cômodos escolhidos não se encostam (há parede entre eles).".into()) }
    }

    fn save(&self, cfg: &PersistedConfig) {
        if let Some(parent) = self.config_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(cfg) {
            let _ = fs::write(&self.config_path, text);
        }
    }

    fn merged_rooms(&self, base_rooms: &[Room], cfg: &PersistedConfig) -> Vec<Room> {
        let saved: HashMap<u32, &Room> = cfg.real_rooms.iter().map(|r| (r.id, r)).collect();
        base_rooms
            .iter()
            .map(|r| {
                let mut out = r.clone();
                if let Some(s) = saved.get(&r.id) {
                    out.name = s.name.clone();
                    out.color = s.color.clone();
                    out.suction = s.suction.clone();
                    out.water = s.water.clone();
                }
                out
            })
            .collect()
    }

    fn current_origin(&self) -> (f64, f64) {
        if let Some(h) = &self.hoslam {
            if let Some((snap, _)) = h.snapshot(None) {
                return (snap.origin_x as f64, snap.origin_y as f64);
            }
        }
        if let Some(ov) = self.overlay() {
            return (ov.origin_x as f64, ov.origin_y as f64);
        }
        (450.0, 620.0)
    }

    pub fn pixel_to_tuya(&self, px: f64, py: f64) -> (i16, i16) {
        let (ox, oy) = self.current_origin();
        let tx = (px * 10.0 - ox).round().clamp(-32768.0, 32767.0) as i16;
        let ty = (oy - py * 10.0).round().clamp(-32768.0, 32767.0) as i16;
        (tx, ty)
    }

    /// Inverse of `pixel_to_tuya`, using today's live origin. Used to re-derive
    /// a saved place's on-screen/send-time pixel rect from its stable Tuya anchor.
    pub fn tuya_to_pixel(&self, tx: f64, ty: f64) -> (f64, f64) {
        let (ox, oy) = self.current_origin();
        let px = (tx + ox) / 10.0;
        let py = (oy - ty) / 10.0;
        (px, py)
    }

    /// Returns `p` with x1..y2 refreshed from its Tuya anchor against the
    /// current map origin, so it renders/sends at the right real-world spot
    /// even after the SLAM map's bounding box has shifted since it was drawn.
    fn located_place(&self, p: &CustomPlace) -> CustomPlace {
        let mut out = p.clone();
        if p.tx1 != 0 || p.ty1 != 0 || p.tx2 != 0 || p.ty2 != 0 {
            let (x1, y1) = self.tuya_to_pixel(p.tx1 as f64, p.ty1 as f64);
            let (x2, y2) = self.tuya_to_pixel(p.tx2 as f64, p.ty2 as f64);
            out.x1 = x1.min(x2);
            out.y1 = y1.min(y2);
            out.x2 = x1.max(x2);
            out.y2 = y1.max(y2);
        }
        out
    }

    pub fn to_api_json(&self, is_moving: bool) -> Value {
        let cfg = self.cfg.lock().unwrap();
        let overlay = self.overlay();
        let rooms_ts = self.overlay.lock().unwrap().0.as_ref()
            .and_then(|s| s.1.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        let lay = overlay.as_ref().map(|o| RoomLayer {
            grid: &o.grid,
            width: o.width,
            height: o.height,
            origin_x: o.origin_x,
            origin_y: o.origin_y,
        });
        let base_rooms = overlay
            .as_ref()
            .map(|o| o.rooms.as_slice())
            .unwrap_or(&[]);
        let rooms = self.merged_rooms(base_rooms, &cfg);

        if let Some(h) = &self.hoslam {
            if let Some((snap, grid_b64)) = h.snapshot(lay.as_ref()) {
                // Labels follow the live origin, like the cells do.
                let mut rooms = rooms.clone();
                if let Some(l) = &lay {
                    let (dx, dy) = l.offset_to(&snap);
                    for r in &mut rooms {
                        r.label_pos = [r.label_pos[0] + dx as f64, r.label_pos[1] + dy as f64];
                        if let Some(bb) = r.bbox {
                            r.bbox = Some([
                                bb[0] + dx as f64,
                                bb[1] + dy as f64,
                                bb[2] + dx as f64,
                                bb[3] + dy as f64,
                            ]);
                        }
                    }
                }
                return json!({
                    "floorplan": {
                        "is_real_slam": true,
                        "source": "local_hoslam_9999",
                        "width": snap.width,
                        "height": snap.height,
                        "origin_x": snap.origin_x,
                        "origin_y": snap.origin_y,
                        "resolution_cm": 5,
                        "dock": { "x": snap.dock_x, "y": snap.dock_y, "heading": 0 },
                        "bounds": {
                            "min_x": snap.min_x, "max_x": snap.max_x,
                            "min_y": snap.min_y, "max_y": snap.max_y
                        },
                        "grid_b64": grid_b64,
                        "rooms": rooms,
                        "rooms_snapshot_ts": rooms_ts,
                        "walls": [],
                        "obstacles": [],
                        "no_go_zones": cfg.no_go_zones,
                        "virtual_walls": cfg.virtual_walls,
                        "poop_hazards": cfg.poop_hazards,
                        "custom_places": cfg.custom_places.iter().map(|p| self.located_place(p)).collect::<Vec<_>>()
                    },
                    "robot": {
                        "x": snap.robot_x,
                        "y": snap.robot_y,
                        "heading": snap.robot_heading,
                        "speed_cm_s": 55.0,
                        "is_moving": is_moving,
                        "mission_type": if is_moving { "cleaning" } else { "idle" },
                        "active_rooms": [],
                        "active_zones": [],
                        "target_pin": null
                    },
                    "trajectory": snap.trajectory
                });
            }
        }

        if let Some(ov) = &overlay {
            return json!({
                "floorplan": {
                    "is_real_slam": true,
                    "source": "local_cache",
                    "width": ov.width,
                    "height": ov.height,
                    "origin_x": ov.origin_x,
                    "origin_y": ov.origin_y,
                    "resolution_cm": 5,
                    "dock": { "x": ov.dock_x, "y": ov.dock_y, "heading": 0 },
                    "bounds": {
                        "min_x": ov.min_x, "max_x": ov.max_x,
                        "min_y": ov.min_y, "max_y": ov.max_y
                    },
                    "grid_b64": B64.encode(&ov.grid),
                    "rooms": rooms,
                        "rooms_snapshot_ts": rooms_ts,
                    "walls": [],
                    "obstacles": [],
                    "no_go_zones": cfg.no_go_zones,
                    "virtual_walls": cfg.virtual_walls,
                    "poop_hazards": cfg.poop_hazards,
                    "custom_places": cfg.custom_places.iter().map(|p| self.located_place(p)).collect::<Vec<_>>()
                },
                "robot": {
                    "x": ov.dock_x, "y": ov.dock_y, "heading": 0.0,
                    "speed_cm_s": 55.0, "is_moving": is_moving,
                    "mission_type": "idle", "active_rooms": [],
                    "active_zones": [], "target_pin": null
                },
                "trajectory": [[ov.dock_x, ov.dock_y]]
            });
        }

        // Empty floorplan fallback when no robot is reachable yet
        json!({
            "floorplan": {
                "is_real_slam": false,
                "resolution_cm": 5,
                "dock": { "x": 0.0, "y": 0.0, "heading": 0 },
                "bounds": { "min_x": -200, "max_x": 200, "min_y": -200, "max_y": 200 },
                "rooms": [],
                "walls": [],
                "obstacles": [],
                "no_go_zones": cfg.no_go_zones,
                "virtual_walls": cfg.virtual_walls,
                "poop_hazards": cfg.poop_hazards,
                "custom_places": cfg.custom_places.iter().map(|p| self.located_place(p)).collect::<Vec<_>>()
            },
            "robot": {
                "x": 0.0, "y": 0.0, "heading": 0.0,
                "speed_cm_s": 55.0, "is_moving": false,
                "mission_type": "idle", "active_rooms": [],
                "active_zones": [], "target_pin": null
            },
            "trajectory": []
        })
    }

    pub fn update_room(
        &self,
        room_id: u32,
        name: Option<String>,
        color: Option<String>,
        suction: Option<String>,
        water: Option<String>,
    ) -> Option<Room> {
        let mut cfg = self.cfg.lock().unwrap();
        let overlay = self.overlay();
        let base_rooms = overlay
            .as_ref()
            .map(|o| o.rooms.as_slice())
            .unwrap_or(&[]);
        let mut merged = self.merged_rooms(base_rooms, &cfg);
        let target = merged.iter_mut().find(|r| r.id == room_id)?;
        if let Some(n) = name.filter(|s| !s.trim().is_empty()) {
            target.name = n.trim().to_string();
        }
        if let Some(c) = color.filter(|s| !s.trim().is_empty()) {
            target.color = c.trim().to_string();
        }
        if let Some(s) = suction {
            target.suction = s;
        }
        if let Some(w) = water {
            target.water = w;
        }
        let updated = target.clone();
        cfg.real_rooms = merged;
        self.save(&cfg);
        Some(updated)
    }

    pub fn add_nogo(&self, x1: f64, y1: f64, x2: f64, y2: f64, name: String) -> NoGoZone {
        let mut cfg = self.cfg.lock().unwrap();
        let z = NoGoZone {
            id: Uuid::new_v4().to_string()[..8].to_string(),
            name,
            x1: x1.min(x2),
            y1: y1.min(y2),
            x2: x1.max(x2),
            y2: y1.max(y2),
        };
        cfg.no_go_zones.push(z.clone());
        self.save(&cfg);
        z
    }

    pub fn update_nogo(&self, id: &str, x1: f64, y1: f64, x2: f64, y2: f64) -> Option<NoGoZone> {
        let mut cfg = self.cfg.lock().unwrap();
        let z = cfg.no_go_zones.iter_mut().find(|z| z.id == id)?;
        z.x1 = x1.min(x2);
        z.y1 = y1.min(y2);
        z.x2 = x1.max(x2);
        z.y2 = y1.max(y2);
        let cloned = z.clone();
        self.save(&cfg);
        Some(cloned)
    }

    pub fn delete_nogo(&self, id: &str) -> bool {
        let mut cfg = self.cfg.lock().unwrap();
        let before = cfg.no_go_zones.len();
        cfg.no_go_zones.retain(|z| z.id != id);
        if cfg.no_go_zones.len() != before {
            self.save(&cfg);
            true
        } else {
            false
        }
    }

    pub fn add_vwall(&self, x1: f64, y1: f64, x2: f64, y2: f64) -> VirtualWall {
        let mut cfg = self.cfg.lock().unwrap();
        let w = VirtualWall {
            id: Uuid::new_v4().to_string()[..8].to_string(),
            x1,
            y1,
            x2,
            y2,
        };
        cfg.virtual_walls.push(w.clone());
        self.save(&cfg);
        w
    }

    pub fn update_vwall(&self, id: &str, x1: f64, y1: f64, x2: f64, y2: f64) -> Option<VirtualWall> {
        let mut cfg = self.cfg.lock().unwrap();
        let w = cfg.virtual_walls.iter_mut().find(|w| w.id == id)?;
        w.x1 = x1;
        w.y1 = y1;
        w.x2 = x2;
        w.y2 = y2;
        let cloned = w.clone();
        self.save(&cfg);
        Some(cloned)
    }

    pub fn delete_vwall(&self, id: &str) -> bool {
        let mut cfg = self.cfg.lock().unwrap();
        let before = cfg.virtual_walls.len();
        cfg.virtual_walls.retain(|w| w.id != id);
        if cfg.virtual_walls.len() != before {
            self.save(&cfg);
            true
        } else {
            false
        }
    }

    pub fn add_poop(&self, x: f64, y: f64, radius_px: f64, label: String) -> PoopHazard {
        let mut cfg = self.cfg.lock().unwrap();
        let h = PoopHazard {
            id: Uuid::new_v4().to_string()[..8].to_string(),
            x,
            y,
            radius_px,
            label,
            created_at: Local::now().format("%H:%M").to_string(),
        };
        cfg.poop_hazards.push(h.clone());
        self.save(&cfg);
        h
    }

    pub fn delete_poop(&self, id: &str) -> bool {
        let mut cfg = self.cfg.lock().unwrap();
        let before = cfg.poop_hazards.len();
        cfg.poop_hazards.retain(|h| h.id != id);
        if cfg.poop_hazards.len() != before {
            self.save(&cfg);
            true
        } else {
            false
        }
    }

    pub fn add_place(
        &self,
        name: String,
        color: String,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        passes: u8,
    ) -> CustomPlace {
        let mut cfg = self.cfg.lock().unwrap();
        let (min_x, max_x) = (x1.min(x2), x1.max(x2));
        let (min_y, max_y) = (y1.min(y2), y1.max(y2));
        let area_m2 = (((max_x - min_x) * 0.05 * (max_y - min_y) * 0.05) * 10.0).round() / 10.0;
        let (tx1, ty1) = self.pixel_to_tuya(min_x, min_y);
        let (tx2, ty2) = self.pixel_to_tuya(max_x, max_y);
        let p = CustomPlace {
            id: Uuid::new_v4().to_string()[..8].to_string(),
            name: if name.trim().is_empty() {
                "Corridor".into()
            } else {
                name.trim().into()
            },
            color,
            x1: min_x,
            y1: min_y,
            x2: max_x,
            y2: max_y,
            area_m2,
            passes: passes.clamp(1, 2),
            tx1: tx1 as i32,
            ty1: ty1 as i32,
            tx2: tx2 as i32,
            ty2: ty2 as i32,
        };
        cfg.custom_places.push(p.clone());
        self.save(&cfg);
        p
    }

    /// Resizes an existing place to a new pixel rect, recomputing its Tuya
    /// anchor and area at the current origin. Used by the drag-resize UI.
    pub fn update_place_rect(
        &self,
        id: &str,
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    ) -> Option<CustomPlace> {
        let (min_x, max_x) = (x1.min(x2), x1.max(x2));
        let (min_y, max_y) = (y1.min(y2), y1.max(y2));
        let area_m2 = (((max_x - min_x) * 0.05 * (max_y - min_y) * 0.05) * 10.0).round() / 10.0;
        let (tx1, ty1) = self.pixel_to_tuya(min_x, min_y);
        let (tx2, ty2) = self.pixel_to_tuya(max_x, max_y);
        let mut cfg = self.cfg.lock().unwrap();
        let p = cfg.custom_places.iter_mut().find(|p| p.id == id)?;
        p.x1 = min_x;
        p.y1 = min_y;
        p.x2 = max_x;
        p.y2 = max_y;
        p.area_m2 = area_m2;
        p.tx1 = tx1 as i32;
        p.ty1 = ty1 as i32;
        p.tx2 = tx2 as i32;
        p.ty2 = ty2 as i32;
        let cloned = p.clone();
        self.save(&cfg);
        Some(cloned)
    }

    pub fn update_place(
        &self,
        id: &str,
        name: Option<String>,
        color: Option<String>,
        passes: Option<u8>,
    ) -> Option<CustomPlace> {
        let mut cfg = self.cfg.lock().unwrap();
        let p = cfg.custom_places.iter_mut().find(|p| p.id == id)?;
        if let Some(n) = name.filter(|s| !s.trim().is_empty()) {
            p.name = n.trim().into();
        }
        if let Some(c) = color.filter(|s| !s.trim().is_empty()) {
            p.color = c.trim().into();
        }
        if let Some(pass) = passes {
            p.passes = pass.clamp(1, 2);
        }
        let cloned = p.clone();
        self.save(&cfg);
        Some(cloned)
    }

    pub fn delete_place(&self, id: &str) -> bool {
        let mut cfg = self.cfg.lock().unwrap();
        let before = cfg.custom_places.len();
        cfg.custom_places.retain(|p| p.id != id);
        if cfg.custom_places.len() != before {
            self.save(&cfg);
            true
        } else {
            false
        }
    }

    pub fn all_nogo_tuya_boxes(&self) -> Vec<(i16, i16, i16, i16)> {
        let cfg = self.cfg.lock().unwrap();
        let mut boxes = Vec::new();
        for ng in &cfg.no_go_zones {
            let (tx1, ty1) = self.pixel_to_tuya(ng.x1, ng.y1);
            let (tx2, ty2) = self.pixel_to_tuya(ng.x2, ng.y2);
            boxes.push((tx1.min(tx2), ty1.min(ty2), tx1.max(tx2), ty1.max(ty2)));
        }
        // Virtual walls reach the robot as thin no-go boxes, because it only
        // accepts rectangles. One Tuya unit is 5 mm (1 map pixel = 5 cm = 10
        // units), so padding each side by 10 units makes a wall about 10 cm thick.
        const VWALL_HALF_THICKNESS: i16 = 10;
        for w in &cfg.virtual_walls {
            let (tx1, ty1) = self.pixel_to_tuya(w.x1, w.y1);
            let (tx2, ty2) = self.pixel_to_tuya(w.x2, w.y2);
            boxes.push((
                tx1.min(tx2).saturating_sub(VWALL_HALF_THICKNESS),
                ty1.min(ty2).saturating_sub(VWALL_HALF_THICKNESS),
                tx1.max(tx2).saturating_add(VWALL_HALF_THICKNESS),
                ty1.max(ty2).saturating_add(VWALL_HALF_THICKNESS),
            ));
        }
        for h in &cfg.poop_hazards {
            let r = h.radius_px;
            let (tx1, ty1) = self.pixel_to_tuya(h.x - r, h.y - r);
            let (tx2, ty2) = self.pixel_to_tuya(h.x + r, h.y + r);
            boxes.push((tx1.min(tx2), ty1.min(ty2), tx1.max(tx2), ty1.max(ty2)));
        }
        boxes
    }
}

fn load_persisted(path: &Path) -> PersistedConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Room-map snapshot: `$XR500_LAY_BIN`, else `~/.config/xr500/lay.bin` (a symlink
/// is fine), else the older `docs/real_lay.bin`. Reloaded when it changes.
fn lay_path() -> PathBuf {
    if let Some(p) = std::env::var_os("XR500_LAY_BIN") {
        return p.into();
    }
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".config/xr500/lay.bin"))
        .filter(|p| p.exists())
        .unwrap_or_else(|| "docs/real_lay.bin".into())
}

struct LayData {
    width: usize,
    height: usize,
    origin_x: i32,
    origin_y: i32,
    res_cm: f64,
    dock_x: f64,
    dock_y: f64,
    grid: Vec<u8>,
}

fn be16(raw: &[u8], at: usize) -> usize {
    u16::from_be_bytes([raw[at], raw[at + 1]]) as usize
}

fn unpack_grid(block: &[u8], w: usize, h: usize, max_len: usize) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || w * h > 1 << 22 {
        return None;
    }
    let mut payload = lz4_flex::block::decompress(block, max_len.max(w * h + 16384)).ok()?;
    if payload.len() < w * h {
        return None;
    }
    payload.truncate(w * h);
    Some(payload)
}

/// Two layouts share the big-endian fields at 4..12 (width, height, origin):
/// - 18-byte header: dock x/y (tenths) at 12..16, LZ4 length at 16..18, 5 cm cells;
/// - 24-byte header: resolution, dock x/y, u32 unpacked length, u16 LZ4 length.
fn parse_lay(raw: &[u8]) -> Option<LayData> {
    if raw.len() < 18 {
        return None;
    }
    let (width, height) = (be16(raw, 4), be16(raw, 6));
    let data = |res_cm: usize, dock_at: usize, grid: Vec<u8>| LayData {
        width,
        height,
        origin_x: be16(raw, 8) as i32,
        origin_y: be16(raw, 10) as i32,
        res_cm: res_cm as f64,
        dock_x: be16(raw, dock_at) as f64 / 10.0,
        dock_y: be16(raw, dock_at + 2) as f64 / 10.0,
        grid,
    };
    if be16(raw, 16) == raw.len() - 18 {
        if let Some(grid) = unpack_grid(&raw[18..], width, height, 0) {
            return Some(data(5, 12, grid));
        }
    }
    if raw.len() < 24 {
        return None;
    }
    let uncomp_len = u32::from_be_bytes(raw[18..22].try_into().ok()?) as usize;
    let block = raw.get(24..24 + be16(raw, 22))?;
    let grid = unpack_grid(block, width, height, uncomp_len.min(1 << 22))?;
    Some(data(be16(raw, 12), 14, grid))
}

/// Floor cells of one room, as a mask over the saved grid.
fn room_cells(ov: &CachedOverlay, room_id: u8) -> Result<Vec<bool>, String> {
    let cells: Vec<bool> = ov.grid.iter().map(|&v| v < 240 && v >> 2 == room_id).collect();
    if cells.contains(&true) {
        Ok(cells)
    } else {
        Err(format!("Cômodo {room_id} não existe no mapa salvo."))
    }
}

/// Number of 4-connected parts with at least `MIN_PART_CELLS` cells.
fn large_parts(cells: &[bool], w: usize) -> usize {
    let mut left = cells.to_vec();
    let mut parts = 0;
    for start in 0..left.len() {
        if !left[start] {
            continue;
        }
        left[start] = false;
        let (mut stack, mut size) = (vec![start], 0);
        while let Some(i) = stack.pop() {
            size += 1;
            for n in [
                (i % w > 0).then(|| i - 1),
                (i % w + 1 < w).then(|| i + 1),
                i.checked_sub(w),
                Some(i + w),
            ].into_iter().flatten() {
                if left.get(n) == Some(&true) {
                    left[n] = false;
                    stack.push(n);
                }
            }
        }
        parts += (size >= MIN_PART_CELLS) as usize;
    }
    parts
}

/// Optional local-only decoder for the cached room map (adds colored room partitions onto HoSLAM).
fn load_local_lay_bin(path: &Path) -> Option<CachedOverlay> {
    let LayData {
        width: w,
        height: h,
        origin_x: ox,
        origin_y: oy,
        res_cm,
        dock_x: cx,
        dock_y: cy,
        grid,
    } = parse_lay(&fs::read(path).ok()?)?;

    let (mut min_x, mut max_x, mut min_y, mut max_y) = (w, 0usize, h, 0usize);
    let mut stats: HashMap<u32, (f64, f64, f64, usize, usize, usize, usize)> = HashMap::new();
    for r in 0..h {
        let row = r * w;
        for c in 0..w {
            let v = grid[row + c];
            if v != 255 {
                min_x = min_x.min(c);
                max_x = max_x.max(c);
                min_y = min_y.min(r);
                max_y = max_y.max(r);
            }
            if v < 240 && (v & 3) == 0 {
                let rid = (v >> 2) as u32;
                let e = stats.entry(rid).or_insert((0.0, 0.0, 0.0, c, r, c, r));
                e.0 += c as f64;
                e.1 += r as f64;
                e.2 += 1.0;
                e.3 = e.3.min(c);
                e.4 = e.4.min(r);
                e.5 = e.5.max(c);
                e.6 = e.6.max(r);
            }
        }
    }
    if min_x >= max_x {
        min_x = 0;
        max_x = w;
        min_y = 0;
        max_y = h;
    }

    let mut rids: Vec<u32> = stats.keys().copied().collect();
    rids.sort_unstable();
    let rooms = rids
        .into_iter()
        .map(|rid| {
            let (sx, sy, cnt, bx1, by1, bx2, by2) = stats[&rid];
            let area = ((cnt * res_cm * res_cm / 10000.0) * 10.0).round() / 10.0;
            // Label on the room cell closest to the centroid, so that it never
            // lands in another room when the shape is concave.
            let (mx, my) = (sx / cnt, sy / cnt);
            let label = (0..w * h)
                .filter(|&i| grid[i] as u32 == rid << 2)
                .map(|i| [(i % w) as f64 + 0.5, (i / w) as f64 + 0.5])
                .min_by(|a, b| {
                    (a[0] - mx).hypot(a[1] - my).total_cmp(&(b[0] - mx).hypot(b[1] - my))
                })
                .unwrap_or([mx, my]);
            let mut overlap_ids: Vec<u32> = Vec::new();
            for r in by1..=by2 {
                let row = r * w;
                for c in bx1..=bx2 {
                    let v = grid[row + c];
                    if v < 240 && (v & 3) == 0 {
                        let other = (v >> 2) as u32;
                        if other != rid && !overlap_ids.contains(&other) {
                            overlap_ids.push(other);
                        }
                    }
                }
            }
            overlap_ids.sort_unstable();
            Room {
                id: rid,
                name: format!("Cômodo {rid}"),
                color: PALETTE[(rid as usize) % PALETTE.len()].to_string(),
                polygon: vec![],
                label_pos: label,
                area_m2: area,
                suction: "normal".into(),
                water: "closed".into(),
                bbox: Some([bx1 as f64, by1 as f64, (bx2 + 1) as f64, (by2 + 1) as f64]),
                bbox_overlap_ids: overlap_ids,
            }
        })
        .collect();

    Some(CachedOverlay {
        width: w,
        height: h,
        origin_x: ox,
        origin_y: oy,
        dock_x: cx,
        dock_y: cy,
        min_x,
        max_x,
        min_y,
        max_y,
        grid,
        rooms,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Synthetic 4x2 map: never put a real house map in the repository.
    const CELLS: [u8; 8] = [0, 0, 8, 12, 16, 249, 244, 255];

    fn header(fields: &[u16]) -> Vec<u8> {
        fields.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    fn check(raw: &[u8]) {
        let l = parse_lay(raw).expect("parse");
        assert_eq!((l.width, l.height, l.origin_x, l.origin_y), (4, 2, 890, 630));
        assert_eq!((l.res_cm, l.dock_x, l.dock_y), (5.0, 88.2, 53.1));
        assert_eq!(l.grid, CELLS);
    }

    #[test]
    fn reads_18_byte_header() {
        let block = lz4_flex::block::compress(&CELLS);
        let mut raw = header(&[0, 0, 4, 2, 890, 630, 882, 531, block.len() as u16]);
        raw.extend(&block);
        check(&raw);
        assert!(parse_lay(&raw[..raw.len() - 1]).is_none());
    }

    #[test]
    fn reads_previous_24_byte_header() {
        let block = lz4_flex::block::compress(&CELLS);
        let mut raw = header(&[0, 0, 4, 2, 890, 630, 5, 882, 531, 0, 8, block.len() as u16]);
        raw.extend(&block);
        check(&raw);
    }

    /// 40x20 synthetic map: rooms 0 and 1 side by side, room 2 far away.
    pub(crate) fn edit_lay(name: &str) -> PathBuf {
        let (w, h) = (40usize, 20usize);
        let mut grid = vec![255u8; w * h];
        for y in 2..18 {
            for x in 2..38 {
                grid[y * w + x] = match x { 2..=20 => 0, 21..=28 => 1 << 2, 34.. => 2 << 2, _ => 249 };
            }
        }
        let block = lz4_flex::block::compress(&grid);
        let mut raw = header(&[0, 0, 40, 20, 100, 100, 50, 50, block.len() as u16]);
        raw.extend(&block);
        let path = std::env::temp_dir().join(format!("xr500-{name}-{}.bin", std::process::id()));
        fs::write(&path, raw).unwrap();
        path
    }

    #[test]
    fn split_line_is_extended_to_the_walls_and_checked() {
        let map = MapState::for_lay(edit_lay("split"));
        // Room 0 is cells x 2..21 (touching room 1), y 2..18; origin 100 => tx = cx*10-100, ty = 100-cy*10.
        // Vertical line that stops well inside the room.
        let (x1, y1, x2, y2) = map.check_split(0, (0, 40, 0, -40)).unwrap();
        assert_eq!((x1, x2), (0, 0));
        assert!(y1 >= 80 && y2 <= -80, "{y1} {y2}");
        // Diagonal line also cuts.
        assert!(map.check_split(0, (-30, 30, 30, -30)).is_ok());
        // A line along the edge, outside the room, or in another room, does not.
        assert!(map.check_split(0, (-80, 90, -80, -90)).is_err());
        assert!(map.check_split(0, (150, 40, 150, -40)).is_err());
        assert!(map.check_split(7, (0, 40, 0, -40)).is_err());
    }

    #[test]
    fn split_line_crosses_furniture_inside_the_room() {
        let path = edit_lay("furniture");
        let raw = fs::read(&path).unwrap();
        let mut grid = parse_lay(&raw).unwrap().grid;
        for y in 5..11 {
            for x in 2..20 {
                grid[y * 40 + x] = if x < 11 { 249 } else { 255 };
            }
        }
        // Keep the upper and lower halves connected on one side of the block.
        for y in 5..11 {
            grid[y * 40 + 2] = 0;
        }
        let block = lz4_flex::block::compress(&grid);
        let mut raw = header(&[0, 0, 40, 20, 100, 100, 50, 50, block.len() as u16]);
        raw.extend(&block);
        fs::write(&path, raw).unwrap();
        // Short line below the block: it must reach the far wall above it.
        let (_, y1, _, y2) = MapState::for_lay(path).check_split(0, (0, -40, 0, -60)).unwrap();
        assert!(y1 >= 80 && y2 <= -80, "{y1} {y2}");
    }

    #[test]
    fn merge_needs_neighbors_and_lay_is_reloaded() {
        let path = edit_lay("merge");
        let map = MapState::for_lay(path.clone());
        assert!(map.check_merge(0, 1).is_ok());
        assert!(map.check_merge(0, 2).is_err());
        assert!(map.check_merge(0, 9).is_err());
        // A broken file keeps the old map; a valid new one replaces it.
        fs::write(&path, b"partial").unwrap();
        assert!(map.check_merge(0, 1).is_ok());
        let grid = vec![5u8 << 2; 800];
        let block = lz4_flex::block::compress(&grid);
        let mut raw = header(&[0, 0, 40, 20, 100, 100, 50, 50, block.len() as u16]);
        raw.extend(&block);
        fs::write(&path, raw).unwrap();
        assert!(map.check_merge(0, 1).is_err());
        assert!(map.check_split(5, (100, 200, 100, -200)).is_ok());
    }
}
