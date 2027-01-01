//! Native Rust Tuya Local Protocol v3.3 (TCP port 6668) + UDP 6667 LAN Scanner
//! + Hardware-Verified Liectroux XR500T3 DP 15 (0xAA) Clockwise Polygon Commands.

use aes::Aes128;
use anyhow::{Context, Result, anyhow};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use ecb::cipher::{BlockDecryptMut, BlockEncryptMut, KeyInit, block_padding::Pkcs7};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::time::timeout;

type Aes128EcbEnc = ecb::Encryptor<Aes128>;
type Aes128EcbDec = ecb::Decryptor<Aes128>;

const PREFIX: u32 = 0x0000_55AA;
const SUFFIX: u32 = 0x0000_AA55;
const CMD_CONTROL: u32 = 0x07;
const CMD_STATUS: u32 = 0x08;
const CMD_DP_QUERY: u32 = 0x0A;
const V33_HEADER: [u8; 15] = [b'3', b'.', b'3', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub ip: String,
    pub device_id: String,
    pub version: String,
    pub product_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PacketSummary {
    pub dp: u32,
    pub base64: String,
    pub hex: String,
    pub bytes: usize,
}

#[derive(Debug, Clone)]
pub struct TuyaConfig {
    pub ip: String,
    pub device_id: String,
    pub local_key: String,
    pub port: u16,
    pub simulation: bool,
}

impl TuyaConfig {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();
        let ip = std::env::var("DEVICE_IP").unwrap_or_else(|_| "192.168.1.100".into());
        let device_id = std::env::var("DEVICE_ID").unwrap_or_default();
        let local_key = std::env::var("LOCAL_KEY").unwrap_or_default();
        let port = std::env::var("DEVICE_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(6668);
        let simulation = std::env::var("SIMULATION_MODE")
            .map(|v| matches!(v.to_lowercase().as_str(), "true" | "1" | "yes"))
            .unwrap_or(false);
        Self {
            ip,
            device_id,
            local_key,
            port,
            simulation,
        }
    }
}


pub struct TuyaClient {
    pub cfg: TuyaConfig,
    seq: Mutex<u32>,
    last_dps: Arc<Mutex<Map<String, Value>>>,
    io_lock: tokio::sync::Mutex<()>,
}

impl TuyaClient {
    pub fn new(cfg: TuyaConfig) -> Self {
        let mut init = Map::new();
        if cfg.simulation {
            init.insert("1".into(), json!(false));
            init.insert("2".into(), json!(false));
            init.insert("4".into(), json!("chargego"));
            init.insert("5".into(), json!("charging"));
            init.insert("6".into(), json!(32));
            init.insert("7".into(), json!(24));
            init.insert("8".into(), json!(85));
            init.insert("9".into(), json!("normal"));
            init.insert("10".into(), json!("closed"));
            init.insert("17".into(), json!(140));
            init.insert("19".into(), json!(210));
            init.insert("21".into(), json!(85));
            init.insert("23".into(), json!(95));
            init.insert("25".into(), json!(false));
            init.insert("26".into(), json!(80));
            init.insert("27".into(), json!(false));
            init.insert("28".into(), json!(0));
            init.insert("104".into(), json!(false));
            init.insert("105".into(), json!(true));
        }
        Self {
            cfg,
            seq: Mutex::new(1),
            last_dps: Arc::new(Mutex::new(init)),
            io_lock: tokio::sync::Mutex::new(()),
        }
    }

    fn next_seq(&self) -> u32 {
        let mut g = self.seq.lock().unwrap();
        let s = *g;
        *g = g.wrapping_add(1);
        s
    }

    fn key_bytes(&self) -> Result<[u8; 16]> {
        let b = self.cfg.local_key.as_bytes();
        if b.len() != 16 {
            return Err(anyhow!(
                "LOCAL_KEY must be 16 bytes (got {} bytes)",
                b.len()
            ));
        }
        let mut out = [0u8; 16];
        out.copy_from_slice(b);
        Ok(out)
    }

    pub(crate) fn encrypt_ecb(key: &[u8; 16], plain: &[u8]) -> Result<Vec<u8>> {
        let enc = Aes128EcbEnc::new(key.into());
        let mut buf = vec![0u8; plain.len() + 16];
        buf[..plain.len()].copy_from_slice(plain);
        let ct = enc
            .encrypt_padded_mut::<Pkcs7>(&mut buf, plain.len())
            .map_err(|_| anyhow!("AES-128-ECB encrypt failed"))?;
        Ok(ct.to_vec())
    }

    pub(crate) fn decrypt_ecb(key: &[u8; 16], cipher: &[u8]) -> Result<Vec<u8>> {
        if cipher.is_empty() || cipher.len() % 16 != 0 {
            return Err(anyhow!("Invalid ciphertext length {}", cipher.len()));
        }
        let dec = Aes128EcbDec::new(key.into());
        let mut buf = cipher.to_vec();
        let pt = dec
            .decrypt_padded_mut::<Pkcs7>(&mut buf)
            .map_err(|_| anyhow!("AES-128-ECB decrypt failed (wrong LOCAL_KEY?)"))?;
        Ok(pt.to_vec())
    }

    fn build_frame(&self, cmd: u32, payload: &[u8]) -> Vec<u8> {
        let seq = self.next_seq();
        let len_field = (payload.len() + 8) as u32; // payload + crc32(4) + suffix(4)
        let mut frame = Vec::with_capacity(16 + payload.len() + 8);
        frame.extend_from_slice(&PREFIX.to_be_bytes());
        frame.extend_from_slice(&seq.to_be_bytes());
        frame.extend_from_slice(&cmd.to_be_bytes());
        frame.extend_from_slice(&len_field.to_be_bytes());
        frame.extend_from_slice(payload);
        let crc = crc32fast::hash(&frame);
        frame.extend_from_slice(&crc.to_be_bytes());
        frame.extend_from_slice(&SUFFIX.to_be_bytes());
        frame
    }

    fn parse_response_dps(&self, key: &[u8; 16], buf: &[u8]) -> Option<Map<String, Value>> {
        let mut pos = 0;
        let mut merged = Map::new();
        while pos + 20 <= buf.len() {
            if u32::from_be_bytes(buf[pos..pos + 4].try_into().ok()?) != PREFIX {
                pos += 1;
                continue;
            }
            let cmd = u32::from_be_bytes(buf[pos + 8..pos + 12].try_into().ok()?);
            let len = u32::from_be_bytes(buf[pos + 12..pos + 16].try_into().ok()?) as usize;
            let end = pos + 16 + len;
            if end > buf.len() || len < 12 {
                break;
            }
            // Body after 4-byte return code, before 8-byte crc+suffix
            let mut body = &buf[pos + 20..end - 8];
            if (cmd == CMD_STATUS || body.starts_with(b"3.3")) && body.len() >= 15 {
                body = &body[15..];
            }
            if !body.is_empty() {
                if let Ok(plain) = Self::decrypt_ecb(key, body) {
                    if let Ok(val) = serde_json::from_slice::<Value>(&plain) {
                        if let Some(dps) = val.get("dps").and_then(|d| d.as_object()) {
                            for (k, v) in dps {
                                merged.insert(k.clone(), v.clone());
                            }
                        }
                    }
                }
            }
            pos = end;
        }
        if merged.is_empty() { None } else { Some(merged) }
    }

    async fn exchange(&self, cmd: u32, json_body: Value, add_v33_header: bool) -> Result<Option<Map<String, Value>>> {
        let _guard = self.io_lock.lock().await;
        let key = self.key_bytes()?;
        let plain = serde_json::to_vec(&json_body)?;
        let enc = Self::encrypt_ecb(&key, &plain)?;
        let mut payload = Vec::with_capacity(enc.len() + 15);
        if add_v33_header {
            payload.extend_from_slice(&V33_HEADER);
        }
        payload.extend_from_slice(&enc);
        let frame = self.build_frame(cmd, &payload);

        let addr = format!("{}:{}", self.cfg.ip, self.cfg.port);
        let mut stream = timeout(Duration::from_secs(3), TcpStream::connect(&addr))
            .await
            .context("TCP connect timeout on port 6668")?
            .context("TCP connect failed on port 6668")?;

        stream.write_all(&frame).await?;
        let mut resp = vec![0u8; 4096];
        let n = match timeout(Duration::from_millis(1800), stream.read(&mut resp)).await {
            Ok(Ok(n)) => n,
            _ => 0,
        };
        if n > 0 {
            if let Some(dps) = self.parse_response_dps(&key, &resp[..n]) {
                let mut cache = self.last_dps.lock().unwrap();
                let changed = ["2","3","5","101"].iter().any(|&k|
                    dps.get(k).is_some_and(|v| cache.get(k) != Some(v)));
                for (k, v) in &dps {
                    cache.insert(k.clone(), v.clone());
                }
                if changed {
                    eprintln!("XR500 telemetry mode={} status={} power={} running={}",
                        cache.get("3").unwrap_or(&Value::Null), cache.get("5").unwrap_or(&Value::Null),
                        cache.get("2").unwrap_or(&Value::Null), cache.get("101").unwrap_or(&Value::Null));
                }
                return Ok(Some(dps));
            }
        }
        Ok(None)
    }

    fn now_ts() -> String {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            .to_string()
    }

    pub fn cached_status_str(&self) -> String {
        self.last_dps
            .lock()
            .unwrap()
            .get("5")
            .and_then(|v| v.as_str())
            .unwrap_or("standby")
            .to_lowercase()
    }

    pub async fn get_raw_dps(&self) -> (Map<String, Value>, bool, Option<String>) {
        if self.cfg.simulation {
            return (self.last_dps.lock().unwrap().clone(), true, None);
        }
        let body = json!({
            "gwId": self.cfg.device_id,
            "devId": self.cfg.device_id,
            "uid": self.cfg.device_id,
            "t": Self::now_ts(),
        });
        match self.exchange(CMD_DP_QUERY, body, false).await {
            Ok(Some(data)) if data.contains_key("5") => {
                (self.last_dps.lock().unwrap().clone(), true, None)
            }
            Ok(_) => (self.last_dps.lock().unwrap().clone(), false,
                Some("Sem confirmação do estado atual do robô".into())),
            Err(e) => (self.last_dps.lock().unwrap().clone(), false, Some(e.to_string())),
        }
    }

    pub async fn get_status_json(&self) -> Value {
        let (dps, online, err) = self.get_raw_dps().await;
        let str_or = |k: &str, d: &str| {
            dps.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or(d)
                .to_string()
        };
        let int_or = |k: &str, d: i64| dps.get(k).and_then(|v| v.as_i64()).unwrap_or(d);
        let bool_or = |k: &str| dps.get(k).and_then(|v| v.as_bool()).unwrap_or(false);

        json!({
            "online": online,
            "simulation": self.cfg.simulation,
            "error": err,
            "profile": "XR500-PRG",
            "ip": self.cfg.ip,
            "power": bool_or("2"),
            "mode": str_or("3", "standby"),
            "status": str_or("5", "standby"),
            "suction": str_or("14", "normal"),
            "water_level": match str_or("102", "").as_str() { "0" => "closed", "1" => "low", "2" => "middle", "3" => "high", _ => "n/a" },
            "battery": int_or("6", 0),
            "clean_area_m2": int_or("16", 0),
            "clean_time_min": int_or("17", 0),
            "fault_code": if online {dps.get("18")} else {None},
            "fault_messages": [],
            "locate": false,
            "volume": int_or("112", 80),
            "dnd": dps.get("107").and_then(Value::as_bool).unwrap_or(false),
            "break_clean": dps.get("110").and_then(Value::as_bool).unwrap_or(false),
            "y_mop": dps.get("113").and_then(Value::as_bool).unwrap_or(false),
            "custom_mode": false,
            // XR500-PRG reports no consumable DPs; DP 17 is clean_time here, so
            // the old readings were wrong. Null hides the bars instead of showing 0%.
            "consumables": null,
            "raw_dps": dps
        })
    }

    pub async fn set_dps(&self, dps: Map<String, Value>) -> Result<()> {
        if self.cfg.simulation {
            let mut cache = self.last_dps.lock().unwrap();
            for (k, v) in dps {
                cache.insert(k, v);
            }
            return Ok(());
        }
        let body = json!({
            "devId": self.cfg.device_id,
            "uid": self.cfg.device_id,
            "t": Self::now_ts(),
            "dps": dps,
        });
        self.exchange(CMD_CONTROL, body, true).await?;
        Ok(())
    }

    pub async fn set_dp(&self, dp: u32, val: Value) -> Result<()> {
        let mut m = Map::new();
        m.insert(dp.to_string(), val);
        self.set_dps(m).await
    }

    fn summarize(dp: u32, frame: &[u8]) -> PacketSummary {
        PacketSummary {
            dp,
            base64: B64.encode(frame),
            hex: frame
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<Vec<_>>()
                .join(" "),
            bytes: frame.len(),
        }
    }

    /// Command 0x37: aa <len> 37 <passes> <count> <ids..> <chk>. Captured from the
    /// Tuya app: `aa 04 37 01 01 08 41` cleans room 8 once.
    pub fn clean_rooms_frame(room_ids: &[u8], passes: u8) -> Result<Vec<u8>> {
        if room_ids.is_empty() || room_ids.len() > 32 {
            return Err(anyhow!("Selecione de 1 a 32 cômodos."));
        }
        if passes != 1 {
            return Err(anyhow!("Por enquanto só uma passagem por cômodo."));
        }
        let mut data = vec![passes, room_ids.len() as u8];
        data.extend_from_slice(room_ids);
        Ok(Self::edit_frame(0x37, &data))
    }

    pub async fn clean_rooms(&self, room_ids: &[u8], passes: u8) -> Result<PacketSummary> {
        let packet = Self::summarize(105, &Self::clean_rooms_frame(room_ids, passes)?);
        let mut cmd = Map::new();
        cmd.insert("105".into(), json!(packet.base64));
        self.set_dps(cmd).await?;
        Ok(packet)
    }

    // XR500 PRG, one rectangle, one pass. Only the 0x20 section describes
    // the area. Do not replay unrelated (empty) settings from a status report.
    pub fn zone_frame(left:i16, bottom:i16, right:i16, top:i16) -> Result<Vec<u8>> {
        if left >= right || bottom >= top { return Err(anyhow!("Área inválida")); }
        let mut frame = vec![0xaa, 0x12, 0x10, 1];
        for v in [left,top,right,top,right,bottom,left,bottom] {
            frame.extend_from_slice(&v.to_be_bytes());
        }
        frame.push(frame[2..].iter().fold(0u8, |sum, b| sum.wrapping_add(*b)));
        Ok(frame)
    }

    pub fn zone_packet(rect: (i16,i16,i16,i16)) -> Result<PacketSummary> {
        let (l,b,r,t)=rect;
        Ok(Self::summarize(105,&Self::zone_frame(l,b,r,t)?))
    }

    pub async fn send_zone(&self, packet:&PacketSummary) -> Result<()> {
        // Command 0x10 sets the zone (the robot reports it back as 0x20). Captured from the Tuya app.
        let mut cmd = Map::new();
        cmd.insert("105".into(),json!(packet.base64));
        self.set_dps(cmd).await
    }

    /// Command 0x13 (the robot reports it back as 0x23). Captured from the Tuya app.
    pub fn goto_frame(x: i16, y: i16) -> Vec<u8> {
        let mut frame = vec![0xaa, 0x06, 0x13, 1];
        frame.extend_from_slice(&x.to_be_bytes());
        frame.extend_from_slice(&y.to_be_bytes());
        frame.push(frame[2..].iter().fold(0u8, |sum, b| sum.wrapping_add(*b)));
        frame
    }

    pub async fn goto_point(&self, x: i16, y: i16) -> Result<PacketSummary> {
        let packet = Self::summarize(105, &Self::goto_frame(x, y));
        let mut cmd = Map::new();
        cmd.insert("105".into(), json!(packet.base64));
        self.set_dps(cmd).await?;
        Ok(packet)
    }

    /// Command 0x14 (reported back as 0x24) replaces the whole forbidden zone list.
    /// Boxes are (left, bottom, right, top). An empty list clears all zones.
    /// Captured from the Tuya app.
    pub fn nogo_frame(boxes: &[(i16, i16, i16, i16)]) -> Result<Vec<u8>> {
        if boxes.len() > 15 { return Err(anyhow!("O robô aceita no máximo 15 zonas e paredes.")); }
        let mut frame = vec![0xaa, (2 + 16 * boxes.len()) as u8, 0x14, boxes.len() as u8];
        for &(l, b, r, t) in boxes {
            for v in [l, t, r, t, r, b, l, b] { frame.extend_from_slice(&v.to_be_bytes()); }
        }
        frame.push(frame[2..].iter().fold(0u8, |sum, b| sum.wrapping_add(*b)));
        Ok(frame)
    }

    pub async fn push_nogo_zones(&self, boxes: &[(i16, i16, i16, i16)]) -> Result<PacketSummary> {
        let packet = Self::summarize(105, &Self::nogo_frame(boxes)?);
        self.set_dp(105, json!(packet.base64)).await?;
        Ok(packet)
    }

    /// Frame `aa <len> <cmd> <data..> <chk>`, chk = sum(cmd and data) & 0xff.
    fn edit_frame(cmd: u8, data: &[u8]) -> Vec<u8> {
        let mut frame = vec![0xaa, data.len() as u8 + 1, cmd];
        frame.extend_from_slice(data);
        frame.push(frame[2..].iter().fold(0u8, |sum, b| sum.wrapping_add(*b)));
        frame
    }

    /// Command 0x30, sent by the Tuya app when it opens the room editor.
    pub fn edit_query_frame() -> Vec<u8> {
        Self::edit_frame(0x30, &[])
    }

    /// Command 0x31 (split): aa 0a 31 <room_id> <x1> <y1> <x2> <y2> <chk>, i16 BE.
    pub fn split_room_frame(room_id: u8, x1: i16, y1: i16, x2: i16, y2: i16) -> Result<Vec<u8>> {
        if x1 == x2 && y1 == y2 {
            return Err(anyhow!("Linha de corte inválida: os dois pontos são iguais."));
        }
        let mut data = vec![room_id];
        for v in [x1, y1, x2, y2] {
            data.extend_from_slice(&v.to_be_bytes());
        }
        Ok(Self::edit_frame(0x31, &data))
    }

    /// Command 0x32 (merge): aa 03 32 <room_a> <room_b> <chk>.
    pub fn merge_rooms_frame(room_a: u8, room_b: u8) -> Result<Vec<u8>> {
        if room_a == room_b {
            return Err(anyhow!("Escolha dois cômodos diferentes."));
        }
        Ok(Self::edit_frame(0x32, &[room_a, room_b]))
    }

    pub fn command_packet(frame: &[u8]) -> PacketSummary {
        Self::summarize(105, frame)
    }

    /// Removes the next complete Tuya frame from `buf`, if one has arrived.
    fn take_frame(buf: &mut Vec<u8>) -> Option<Vec<u8>> {
        let start = buf.windows(4).position(|w| w == PREFIX.to_be_bytes())?;
        buf.drain(..start);
        let len = u32::from_be_bytes(buf.get(12..16)?.try_into().ok()?) as usize;
        let end = 16usize.checked_add(len)?;
        (buf.len() >= end).then(|| buf.drain(..end).collect())
    }

    /// Reads every frame pushed by the robot during `window`, one DP map per frame.
    async fn listen(&self, stream: &mut TcpStream, key: &[u8; 16], buf: &mut Vec<u8>, window: Duration) -> Vec<Map<String, Value>> {
        let deadline = tokio::time::Instant::now() + window;
        let mut seen = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(Ok(n @ 1..)) = tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await {
            buf.extend_from_slice(&chunk[..n]);
            while let Some(frame) = Self::take_frame(buf) {
                if let Some(dps) = self.parse_response_dps(key, &frame) {
                    self.last_dps.lock().unwrap().extend(dps.clone());
                    seen.push(dps);
                }
            }
        }
        seen
    }

    fn control_dps_frame(&self, key: &[u8; 16], dps: Value) -> Result<Vec<u8>> {
        let body = json!({
            "devId": self.cfg.device_id,
            "uid": self.cfg.device_id,
            "t": Self::now_ts(),
            "dps": dps,
        });
        let mut payload = V33_HEADER.to_vec();
        payload.extend(Self::encrypt_ecb(key, &serde_json::to_vec(&body)?)?);
        Ok(self.build_frame(CMD_CONTROL, &payload))
    }

    /// Sends the app room-editor prelude (DP 104 `in_map`, DP 105 `0x30`,
    /// DP 108 `edit_rooms`, DP 104 `get_map`), waits briefly while listening,
    /// then sends `edit` on the same open connection so short pushes
    /// (DP 109 pulsing to 0 within a second) are not lost. Returns what the
    /// robot pushed after `edit`.
    pub async fn send_edit(&self, query: &PacketSummary, edit: &PacketSummary) -> Result<Vec<Map<String, Value>>> {
        if self.cfg.simulation {
            return Ok(Vec::new());
        }
        let _guard = self.io_lock.lock().await;
        let key = self.key_bytes()?;
        let addr = format!("{}:{}", self.cfg.ip, self.cfg.port);
        let mut stream = timeout(Duration::from_secs(3), TcpStream::connect(&addr))
            .await
            .context("TCP connect timeout on port 6668")?
            .context("TCP connect failed on port 6668")?;
        let mut buf = Vec::new();
        for dps in [
            json!({ "104": "in_map" }),
            json!({ "105": query.base64 }),
            json!({ "108": "edit_rooms" }),
            json!({ "104": "get_map" }),
        ] {
            stream.write_all(&self.control_dps_frame(&key, dps)?).await?;
        }
        self.listen(&mut stream, &key, &mut buf, Duration::from_millis(750)).await;
        stream.write_all(&self.control_dps_frame(&key, json!({ "105": edit.base64 }))?).await?;
        Ok(self.listen(&mut stream, &key, &mut buf, Duration::from_secs(5)).await)
    }

}

/// Listen on UDP port 6667 for Tuya v3.3 encrypted LAN broadcasts (zero cloud).
pub async fn scan_lan(duration_secs: u64) -> Result<Vec<DiscoveredDevice>> {
    let sock = UdpSocket::bind("0.0.0.0:6667").await?;
    sock.set_broadcast(true)?;
    let udp_key_arr = Md5::digest(b"yGAdlopoPVldABfn");
    let mut key = [0u8; 16];
    key.copy_from_slice(&udp_key_arr);

    let mut found: HashMap<String, DiscoveredDevice> = HashMap::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(duration_secs);
    let mut buf = [0u8; 2048];

    while tokio::time::Instant::now() < deadline {
        let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
        match timeout(rem, sock.recv_from(&mut buf)).await {
            Ok(Ok((n, src))) if n > 28 => {
                let cipher = &buf[20..n - 8];
                if let Ok(plain) = TuyaClient::decrypt_ecb(&key, cipher) {
                    if let Ok(v) = serde_json::from_slice::<Value>(&plain) {
                        let ip = v
                            .get("ip")
                            .and_then(|s| s.as_str())
                            .map(String::from)
                            .unwrap_or_else(|| match src {
                                SocketAddr::V4(a) => a.ip().to_string(),
                                SocketAddr::V6(a) => a.ip().to_string(),
                            });
                        let id = v
                            .get("gwId")
                            .or_else(|| v.get("id"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("unknown")
                            .to_string();
                        let version = v
                            .get("version")
                            .and_then(|s| s.as_str())
                            .unwrap_or("3.3")
                            .to_string();
                        let product_key = v
                            .get("productKey")
                            .and_then(|s| s.as_str())
                            .unwrap_or("")
                            .to_string();
                        found.insert(
                            ip.clone(),
                            DiscoveredDevice {
                                ip,
                                device_id: id,
                                version,
                                product_key,
                            },
                        );
                    }
                }
            }
            _ => break,
        }
    }

    Ok(found.into_values().collect())
}

#[cfg(test)]
mod connectivity_tests {
    use super::*;
    #[test]
    fn rectangle_matches_prg_report() {
        let data = B64.decode("qgIjAM+qEiABA8z/XwVf/18FX/3LA8z9y4+qAiQA0KoCIQDN").unwrap();
        let f = TuyaClient::zone_frame(972,-565,1375,-161).unwrap();
        assert_eq!(&f[3..20], &data[8..25]);
        let app = B64.decode("qhIQAQCSAYADngGAA57/dACS/3Rf").unwrap();
        assert_eq!(TuyaClient::zone_frame(146,-140,926,384).unwrap(), app);
        assert_eq!(f[20], f[2..20].iter().fold(0u8, |s, b| s.wrapping_add(*b)));
        assert!(TuyaClient::zone_frame(1,0,1,2).is_err());
    }
    #[test]
    fn goto_matches_app_capture() {
        assert_eq!(TuyaClient::goto_frame(743,-520), B64.decode("qgYTAQLn/fjy").unwrap());
    }
    #[test]
    fn room_edit_frames_match_app_captures() {
        // Accepted split of room 1, then two refused ones.
        for (frame, hex) in [
            (TuyaClient::split_room_frame(1, 1630, -741, 420, -781), "aa0a3101065efd1b01a4fcf342"),
            (TuyaClient::split_room_frame(3, 550, -611, 880, -511), "aa0a31030226fd9d0370fe0168"),
            (TuyaClient::split_room_frame(3, 340, -161, 1170, -161), "aa0a31030154ff5f0492ff5fdb"),
            (TuyaClient::merge_rooms_frame(4, 3), "aa0332040339"),
            (Ok(TuyaClient::edit_query_frame()), "aa013030"),
        ] {
            let got: String = frame.unwrap().iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(got, hex);
        }
        assert!(TuyaClient::split_room_frame(1, 10, 20, 10, 20).is_err());
        assert!(TuyaClient::merge_rooms_frame(2, 2).is_err());
    }
    #[test]
    fn nogo_matches_app_capture() {
        assert_eq!(TuyaClient::nogo_frame(&[(1197,-795,1397,-474)]).unwrap(),
            B64.decode("qhIUAQSt/iYFdf4mBXX85QSt/OV1").unwrap());
        assert_eq!(TuyaClient::nogo_frame(&[]).unwrap(), B64.decode("qgIUABQ=").unwrap());
    }
    #[test]
    fn prg_profile_separates_spot_and_zone_modes() {
        let schema: Value = serde_json::from_str(include_str!("../docs/prg_schema.json")).unwrap();
        let modes = schema["3"]["values"]["range"].as_array().unwrap();
        for mode in ["part", "zone", "selectroom"] {
            assert!(modes.contains(&json!(mode)));
        }
        assert_eq!(schema["5"]["code"], "status");
        assert_eq!(schema["105"]["code"],"command");
    }
    #[tokio::test]
    async fn cached_pause_does_not_imply_current_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = TuyaClient::new(TuyaConfig {
            ip: "127.0.0.1".into(), device_id: "test".into(),
            local_key: "0123456789abcdef".into(), port: listener.local_addr().unwrap().port(),
            simulation: false,
        });
        client.last_dps.lock().unwrap().insert("5".into(), json!("paused"));
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0; 512];
            let _ = stream.read(&mut buf).await;
        });
        let (data, online, error) = client.get_raw_dps().await;
        assert!(!online);
        assert!(error.is_some());
        assert_eq!(data["5"], "paused");
    }
}
