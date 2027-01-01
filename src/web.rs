//! Axum HTTP Server + Embedded React SPA (Single-Binary Deployment)

use crate::map_state::MapState;
use crate::schedule::{CreateScheduleReq, ScheduleStore, UpdateScheduleReq, server_now};
use crate::tuya::TuyaClient;
use axum::extract::{Path as AxumPath, State};
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tower_http::cors::CorsLayer;

#[derive(Embed)]
#[folder = "static/"]
struct StaticAssets;

#[derive(Clone)]
pub struct AppState {
    pub tuya: Arc<TuyaClient>,
    pub map: Arc<MapState>,
    pub schedules: Arc<ScheduleStore>,
}

#[derive(Deserialize)]
struct LevelReq {
    level: String,
}
#[derive(Deserialize)]
struct DirReq {
    direction: String,
}
#[derive(Deserialize)]
struct VolReq {
    volume: i64,
}
#[derive(Deserialize)]
struct ToggleReq {
    feature: String,
    enabled: bool,
}
#[derive(Deserialize)]
struct ResetReq {
    part: String,
}
#[derive(Deserialize)]
struct DpReq {
    value: Value,
}
#[derive(Deserialize)]
struct RoomsReq {
    room_ids: Vec<u8>,
    passes: Option<u8>,
}
#[derive(Deserialize)]
struct ZoneItem {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    passes: Option<u8>,
}
#[derive(Deserialize)]
struct ZonesReq {
    zones: Vec<ZoneItem>,
    #[serde(default)]
    preview: bool,
}
#[derive(Deserialize)]
struct GotoReq {
    x: f64,
    y: f64,
    spot_clean: Option<bool>,
}
#[derive(Deserialize)]
struct RoomPatchReq {
    name: Option<String>,
    color: Option<String>,
    suction: Option<String>,
    water: Option<String>,
}
fn default_true() -> bool { true }
#[derive(Deserialize)]
struct SplitRoomReq {
    room_id: Option<u8>,
    x1: Option<f64>,
    y1: Option<f64>,
    x2: Option<f64>,
    y2: Option<f64>,
    tx1: Option<i16>,
    ty1: Option<i16>,
    tx2: Option<i16>,
    ty2: Option<i16>,
    #[serde(default = "default_true")]
    dry_run: bool,
}
#[derive(Deserialize)]
struct MergeRoomsReq {
    room_a: Option<u8>,
    room_b: Option<u8>,
    #[serde(default = "default_true")]
    dry_run: bool,
}
#[derive(Deserialize)]
struct NoGoReq {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    name: Option<String>,
}
#[derive(Deserialize)]
struct NoGoPatchReq {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}
#[derive(Deserialize)]
struct VWallReq {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}
#[derive(Deserialize)]
struct VWallPatchReq {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}
#[derive(Deserialize)]
struct PoopReq {
    x: f64,
    y: f64,
    radius_px: Option<f64>,
    label: Option<String>,
}
#[derive(Deserialize)]
struct PlaceCreateReq {
    name: String,
    color: Option<String>,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    passes: Option<u8>,
}
#[derive(Deserialize)]
struct PlacePatchReq {
    name: Option<String>,
    color: Option<String>,
    passes: Option<u8>,
    x1: Option<f64>,
    y1: Option<f64>,
    x2: Option<f64>,
    y2: Option<f64>,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/status", get(get_status))
        .route("/api/dps/raw", get(get_raw_dps))
        .route("/api/command/{action}", post(post_command))
        .route("/api/suction", post(post_suction))
        .route("/api/water", post(post_water))
        .route("/api/direction", post(post_direction))
        .route("/api/volume", post(post_volume))
        .route("/api/toggle", post(post_toggle))
        .route("/api/consumable/reset", post(post_consumable_reset))
        .route("/api/dp/{dp_id}", post(post_dp))
        .route("/api/map", get(get_map))
        .route("/api/map/sync", post(post_map_sync))
        .route("/api/map/quick-map", post(post_quick_map))
        .route("/api/map/segment", post(post_segment_rooms))
        .route("/api/map/reset", post(post_reset_map))
        .route("/api/clean-rooms", post(post_clean_rooms))
        .route("/api/schedules", get(get_schedules).post(post_schedule))
        .route("/api/schedules/{id}", patch(patch_schedule).delete(delete_schedule))
        .route("/api/clean-zones", post(post_clean_zones))
        .route("/api/goto", post(post_goto))
        .route("/api/map/rooms/{room_id}", patch(patch_room))
        .route("/api/map/rooms/split", post(post_split_room))
        .route("/api/map/rooms/merge", post(post_merge_rooms))
        .route("/api/map/nogo", post(post_nogo))
        .route("/api/map/nogo/{zone_id}", patch(patch_nogo).delete(delete_nogo))
        .route("/api/map/vwall", post(post_vwall))
        .route("/api/map/vwall/{wall_id}", patch(patch_vwall).delete(delete_vwall))
        .route("/api/map/poop", post(post_poop))
        .route("/api/map/poop/{hazard_id}", delete(delete_poop))
        .route("/api/map/push-nogo", post(post_push_nogo))
        .route("/api/map/places", post(post_place))
        .route("/api/map/places/{place_id}", patch(patch_place).delete(delete_place))
        .route("/api/map/reset-trajectory", post(post_reset_traj))
        .fallback(serve_static)
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn get_status(State(s): State<AppState>) -> Json<Value> {
    Json(s.tuya.get_status_json().await)
}

async fn get_raw_dps(State(s): State<AppState>) -> Json<Value> {
    let (dps, online, error) = s.tuya.get_raw_dps().await;
    // Do not present the unrelated T3 zone schema as device capabilities.
    Json(json!({
        "dps": dps,
        "online": online,
        "error": error,
        "schema": serde_json::from_str::<Value>(include_str!("../docs/prg_schema.json")).unwrap_or_else(|_| json!({})),
        "profile": "XR500-PRG",
        "simulation": s.tuya.cfg.simulation
    }))
}

async fn post_command(
    State(s): State<AppState>,
    AxumPath(action): AxumPath<String>,
) -> impl IntoResponse {
    if matches!(action.to_lowercase().as_str(), "pause" | "dock" | "start" | "resume") {
        eprintln!("XR500 panel request: {}", action);
    }
    let res = match action.to_lowercase().as_str() {
        // XR500-PRG (cloud DP map): 2=power_go, 3=mode, 101=pause
        "start" => {
            let mut m = Map::new();
            m.insert("3".into(), json!("smart"));
            m.insert("2".into(), json!(true));
            s.tuya.set_dps(m).await
        }
        // DP 101 is true while cleaning and false while paused (verified 2026-12-18)
        "pause" => s.tuya.set_dp(101, json!(false)).await,
        "resume" => s.tuya.set_dp(101, json!(true)).await,
        "dock" => {
            let mut m = Map::new();
            m.insert("2".into(), json!(false));
            m.insert("3".into(), json!("chargego"));
            s.tuya.set_dps(m).await
        }
        // The mode must be in place before power_go, otherwise the robot ignores it.
        "wallfollow" => match s.tuya.set_dp(3, json!("wallfollow")).await {
            Ok(_) => {
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                s.tuya.set_dp(2, json!(true)).await
            }
            e => e,
        },
        // DP 13 = seek (beep). Cleared first so every press triggers again.
        "locate" => {
            let _ = s.tuya.set_dp(13, json!(false)).await;
            s.tuya.set_dp(13, json!(true)).await
        }
        _ => return (StatusCode::BAD_REQUEST, Json(json!({"error": "unknown action"}))),
    };
    (
        StatusCode::OK,
        Json(json!({"status": "ok", "action": action, "success": res.is_ok()})),
    )
}

async fn post_suction(State(s): State<AppState>, Json(req): Json<LevelReq>) -> impl IntoResponse {
    // The XR500 only accepts quiet, normal and strong on DP 14.
    let mapped = match req.level.to_lowercase().as_str() {
        "quiet" | "gentle" | "low" => "quiet",
        "normal" => "normal",
        "strong" | "high" | "max" => "strong",
        _ => return (StatusCode::BAD_REQUEST, Json(json!({"error": "Sucção: use Quiet, Std ou Max."}))),
    };
    let ok = s.tuya.set_dp(14, json!(mapped)).await.is_ok();
    (StatusCode::OK, Json(json!({"status": "ok", "suction": mapped, "success": ok})))
}

async fn post_water(State(s): State<AppState>, Json(req): Json<LevelReq>) -> impl IntoResponse {
    let value = match req.level.to_lowercase().as_str() {
        "off" | "closed" => "0",
        "low" => "1",
        "normal" | "med" | "medium" | "middle" => "2",
        "high" => "3",
        _ => return (StatusCode::BAD_REQUEST, Json(json!({"error": "Nível de água inválido."}))),
    };
    if s.tuya.set_dp(102, json!(value)).await.is_err() {
        return (StatusCode::CONFLICT, Json(json!({"error": "Falha de comunicação com o robô."})));
    }
    // The firmware may accept the write and then revert it.
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    let (dps, _, _) = s.tuya.get_raw_dps().await;
    if dps.get("102").and_then(|v| v.as_str()) != Some(value) {
        return (StatusCode::CONFLICT, Json(json!({"error": "O robô voltou ao nível anterior de água (confira o reservatório do mop)."})));
    }
    (StatusCode::OK, Json(json!({"status": "ok", "water_level": req.level, "success": true})))
}

async fn post_direction(State(s): State<AppState>, Json(req): Json<DirReq>) -> Json<Value> {
    let lower = req.direction.to_lowercase();
    let mapped = match lower.as_str() {
        "foward" => "forward",
        "left" => "turn_left",
        "right" => "turn_right",
        "back" => "backward",
        other => other,
    };
    let ok = s.tuya.set_dp(4, json!(mapped)).await.is_ok();
    Json(json!({"status": "ok", "direction": mapped, "success": ok}))
}

async fn post_volume(State(s): State<AppState>, Json(req): Json<VolReq>) -> Json<Value> {
    let v = req.volume.clamp(0, 100);
    // XR500-PRG cloud DP map: volume is DP 112 (DP 26 does not exist on this model)
    let ok = s.tuya.set_dp(112, json!(v)).await.is_ok();
    Json(json!({"status": "ok", "volume": v, "success": ok}))
}

async fn post_toggle(State(s): State<AppState>, Json(req): Json<ToggleReq>) -> impl IntoResponse {
    let dp = match req.feature.as_str() {
        "dnd" => 107,
        "break_clean" => 110,
        "y_mop" => 113,
        // DP105 is the raw command channel, never a boolean toggle.
        _ => return (StatusCode::BAD_REQUEST, Json(json!({"error": "unknown feature"}))),
    };
    let ok = s.tuya.set_dp(dp, json!(req.enabled)).await.is_ok();
    (
        StatusCode::OK,
        Json(json!({"status": "ok", "feature": req.feature, "enabled": req.enabled, "success": ok})),
    )
}

async fn post_consumable_reset(Json(req): Json<ResetReq>) -> impl IntoResponse {
    let _ = req.part;
    (StatusCode::NOT_IMPLEMENTED, Json(json!({"error": "Este robô não informa nem zera consumíveis."})))
}

async fn post_dp(
    State(s): State<AppState>,
    AxumPath(dp_id): AxumPath<u32>,
    Json(req): Json<DpReq>,
) -> Json<Value> {
    let ok = s.tuya.set_dp(dp_id, req.value.clone()).await.is_ok();
    Json(json!({"status": "ok", "dp_id": dp_id, "value": req.value, "success": ok}))
}

async fn get_map(State(s): State<AppState>) -> Json<Value> {
    let st = s.tuya.cached_status_str();
    let active = matches!(
        st.as_str(),
        "cleaning" | "smart" | "smart_clean" | "wall_clean" | "pick_zone_clean" | "zone_clean" | "part_clean" | "select_room" | "goto_pos" | "to_charge" | "goto_charge" | "wall_follow"
    );
    Json(s.map.to_api_json(active))
}

async fn post_map_sync(State(s): State<AppState>) -> Json<Value> {
    // The floorplan comes from the robot own SLAM service, so syncing means
    // re-reading the device state and the live snapshot, not asking over Tuya.
    // DP 16 is clean_area on the XR500-PRG (an integer), so the old T3-style
    // "get_both" write landed in a numeric DP and the firmware ignored it.
    let (dps, online, _err) = s.tuya.get_raw_dps().await;
    let cloud = sync_cloud_map().await;
    let map = s.map.to_api_json(false);
    let plan = &map["floorplan"];
    Json(json!({
        "status": "ok",
        "synced": true,
        "cloud_map": cloud,
        "online": online,
        "dps": dps.len(),
        "source": plan["source"],
        "is_real_slam": plan["is_real_slam"],
    }))
}

async fn post_quick_map(State(s): State<AppState>) -> Json<Value> {
    let mut m = Map::new();
    m.insert("14".into(), json!("quiet"));
    m.insert("3".into(), json!("smart"));
    m.insert("2".into(), json!(true));
    let ok = s.tuya.set_dps(m).await.is_ok();
    Json(json!({"status": "ok", "mode": "quick_map", "success": ok}))
}

async fn post_segment_rooms() -> impl IntoResponse {
    (StatusCode::NOT_IMPLEMENTED, Json(json!({"error": "Este robô não separa cômodos pelo painel. Use o app Tuya."})))
}

async fn post_reset_map(State(s): State<AppState>) -> Json<Value> {
    let ok = s.tuya.set_dp(103, json!(true)).await.is_ok();
    Json(json!({"status": "ok", "success": ok}))
}

pub(crate) fn check_rooms_in_live_map(plan: &Value, room_ids: &[u8]) -> Result<(), String> {
    let known = |id: u8| plan["rooms"].as_array().is_some_and(|r| r.iter().any(|x| x["id"] == id));
    if plan["source"] != "local_hoslam_9999" || !room_ids.iter().all(|&id| known(id)) {
        return Err("Cômodo fora do mapa atual. Sincronize o mapa e selecione de novo.".to_string());
    }
    Ok(())
}

pub(crate) fn robot_idle_for_clean(st: &Value) -> bool {
    st["online"] == true
        && st["fault_code"] == 0
        && st["power"] == false
        && matches!(st["status"].as_str(), Some("charging" | "charge_done" | "standby"))
}

pub(crate) async fn dispatch_clean_rooms(
    s: &AppState,
    room_ids: &[u8],
    passes: u8,
) -> Result<crate::tuya::PacketSummary, (StatusCode, String)> {
    static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let Ok(_guard) = BUSY.try_lock() else {
        return Err((StatusCode::CONFLICT, "Já existe um comando de cômodo em andamento.".to_string()));
    };
    if let Err(e) = TuyaClient::clean_rooms_frame(room_ids, passes) {
        return Err((StatusCode::BAD_REQUEST, e.to_string()));
    }
    let map = s.map.to_api_json(false);
    if let Err(msg) = check_rooms_in_live_map(&map["floorplan"], room_ids) {
        return Err((StatusCode::CONFLICT, msg));
    }
    let st = s.tuya.get_status_json().await;
    if !robot_idle_for_clean(&st) {
        return Err((
            StatusCode::CONFLICT,
            "Aguarde o robô ficar disponível na base, sem falha ou missão pausada.".to_string(),
        ));
    }
    let packet = s
        .tuya
        .clean_rooms(room_ids, passes)
        .await
        .map_err(|_| (StatusCode::CONFLICT, "Falha de comunicação. Confira o robô antes de tentar novamente.".to_string()))?;
    for _ in 0..5 {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let st = s.tuya.get_status_json().await;
        if st["status"] == "selectroom" && st["power"] == true {
            return Ok(packet);
        }
    }
    Err((
        StatusCode::CONFLICT,
        "O robô não confirmou a limpeza do cômodo. Confira o estado antes de repetir.".to_string(),
    ))
}

async fn post_clean_rooms(State(s): State<AppState>, Json(req): Json<RoomsReq>) -> ApiReply {
    let passes = req.passes.unwrap_or(1);
    match dispatch_clean_rooms(&s, &req.room_ids, passes).await {
        Ok(packet) => (
            StatusCode::OK,
            Json(json!({
                "status": "ok",
                "success": true,
                "started": true,
                "room_ids": req.room_ids,
                "passes": passes,
                "packet": packet,
            })),
        ),
        Err((code, msg)) => edit_fail(code, &msg),
    }
}

async fn get_schedules(State(s): State<AppState>) -> Json<Value> {
    let (_, _, _, at, tz) = server_now();
    Json(json!({
        "schedules": s.schedules.list(),
        "server_time": at,
        "timezone": tz,
    }))
}

async fn post_schedule(State(s): State<AppState>, Json(req): Json<CreateScheduleReq>) -> ApiReply {
    match s.schedules.create(req) {
        Ok(schedule) => (StatusCode::CREATED, Json(json!({ "schedule": schedule }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))),
    }
}

async fn patch_schedule(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateScheduleReq>,
) -> ApiReply {
    match s.schedules.update(&id, req) {
        Ok(Some(schedule)) => (StatusCode::OK, Json(json!({ "schedule": schedule }))),
        Ok(None) => (StatusCode::NOT_FOUND, Json(json!({ "error": "Agendamento não encontrado." }))),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))),
    }
}

async fn delete_schedule(State(s): State<AppState>, AxumPath(id): AxumPath<String>) -> ApiReply {
    match s.schedules.delete(&id) {
        Ok(true) => (StatusCode::OK, Json(json!({ "deleted": true, "id": id }))),
        Ok(false) => (StatusCode::NOT_FOUND, Json(json!({ "error": "Agendamento não encontrado." }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}

type Rect = (i16,i16,i16,i16);
fn avoid_exclusions(mut area:Rect, exclusions:&[Rect]) -> Option<Rect> {
    // Leave a 25 cm margin. Never grow or relocate the requested rectangle.
    for &(x,y,u,v) in exclusions {
        let (l,b,r,t)=area;
        let (x,y,u,v)=(x.saturating_sub(50),y.saturating_sub(50),u.saturating_add(50),v.saturating_add(50));
        if r<=x || l>=u || t<=y || b>=v {continue;}
        area=[(l,b,x,t),(u,b,r,t),(l,b,r,y),(l,v,r,t)].into_iter()
            .filter(|&(a,b,c,d)| c as i32-a as i32>=100 && d as i32-b as i32>=100)
            .max_by_key(|&(a,b,c,d)| (c as i64-a as i64)*(d as i64-b as i64))?;
    }
    Some(area)
}

fn zone_running(st:&Value)->bool {
    st["online"]==true && st["mode"]=="zone" && st["status"]=="zone_clean" && st["power"]==true && st["fault_code"]==0
}

async fn post_clean_zones(State(s): State<AppState>,Json(req):Json<ZonesReq>)->impl IntoResponse {
    static BUSY:tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let fail=|msg:&str| (StatusCode::CONFLICT,Json(json!({"success":false,"started":false,"error":msg})));
    let Ok(_guard)=BUSY.try_lock() else {return fail("Já existe um comando de área em andamento.");};
    let [z]=req.zones.as_slice() else {return fail("Selecione apenas uma área por vez.");};
    if z.passes.unwrap_or(1)!=1 {return fail("Use uma passagem por área.");}
    let map=s.map.to_api_json(false);
    let f=&map["floorplan"];
    // The saved room snapshot is for display only: never move on it.
    if f["source"]!="local_hoslam_9999" {return fail("Mapa real indisponível.");}
    let w=f["width"].as_f64().unwrap_or_default();
    let h=f["height"].as_f64().unwrap_or_default();
    if [z.x1,z.x2].iter().any(|&x| x<0. || x>w) || [z.y1,z.y2].iter().any(|&y| y<0. || y>h) {
        return fail("Área fora do mapa.");
    }
    let (x,y)=s.map.pixel_to_tuya(z.x1,z.y1);
    let (u,v)=s.map.pixel_to_tuya(z.x2,z.y2);
    let original=(x.min(u),y.min(v),x.max(u),y.max(v));
    let Some(area)=avoid_exclusions(original,&s.map.all_nogo_tuya_boxes()) else {
        return fail("Área bloqueada pelas restrições do mapa.");
    };
    if area.2 as i32-(area.0 as i32)<100 || area.3 as i32-(area.1 as i32)<100 {
        return fail("Área muito pequena.");
    }
    let Ok(packet)=TuyaClient::zone_packet(area) else {return fail("Retângulo inválido.");};
    let clipped=area!=original;
    if req.preview {
        return (StatusCode::OK,Json(json!({"preview":true,"started":false,"area":area,"clipped":clipped,"packet":packet})));
    }
    let st=s.tuya.get_status_json().await;
    if st["online"]!=true || st["fault_code"]!=0 || st["power"]!=false ||
       !matches!(st["status"].as_str(),Some("charging"|"charge_done"|"standby")) {
        return fail("Aguarde o robô ficar disponível na base, sem falha ou missão pausada.");
    }
    if s.tuya.send_zone(&packet).await.is_err(){return fail("Falha de comunicação. Confira o robô antes de tentar novamente.");}
    for _ in 0..5 {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        let st=s.tuya.get_status_json().await;
        if zone_running(&st) {
            return (StatusCode::OK,Json(json!({"success":true,"started":true,"clipped":clipped,"packet":packet})));
        }
        if matches!(st["status"].as_str(),Some("paused"|"fault"|"to_charge")) {break;}
    }
    fail("O XR500 não confirmou a limpeza por área. Confira o estado antes de repetir.")
}

async fn post_goto(State(s): State<AppState>, Json(req): Json<GotoReq>) -> impl IntoResponse {
    let (tx, ty) = s.map.pixel_to_tuya(req.x, req.y);
    let fail = |msg: &str| (StatusCode::CONFLICT, Json(json!({"error": msg})));
    if s.map.all_nogo_tuya_boxes().iter().any(|&(l, b, r, t)| tx >= l && tx <= r && ty >= b && ty <= t) {
        return fail("O ponto está dentro de uma zona proibida.");
    }
    let st = s.tuya.get_status_json().await;
    if st["online"] != true || st["fault_code"] != 0 {
        return fail("Robô indisponível ou com falha.");
    }
    let pkt = match s.tuya.goto_point(tx, ty).await {
        Ok(pkt) => pkt,
        Err(_) => return fail("Falha de comunicação com o robô."),
    };
    for _ in 0..5 {
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        if s.tuya.get_status_json().await["status"] == "goto_pos" {
            return (StatusCode::OK, Json(json!({"status": "ok", "x": tx, "y": ty, "packet": pkt})));
        }
    }
    fail("O robô não confirmou o deslocamento até o ponto.")
}


type ApiReply = (StatusCode, Json<Value>);

fn edit_fail(code: StatusCode, msg: &str) -> ApiReply {
    (code, Json(json!({"sent": false, "success": false, "dp109_error": false, "error": msg})))
}

/// DP 109 bits that report success: 128 = split done, 256 = merge done (seen in
/// the Tuya logs for edits made in the app). 1, 2 and 4 are failures.
const DP109_DONE: i64 = 128 | 256;

/// DP 109 as a number; 0 means nothing to report.
fn dp109(dps: Option<&Map<String, Value>>) -> Option<i64> {
    let v = dps?.get("109")?;
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}

const DP109_LABELS: &[(i64, &str)] = &[
    (1 << 0, "erro de divisão (split)"),
    (1 << 1, "erro de união (merger)"),
    (1 << 2, "erro de mapa (map)"),
    (1 << 3, "robô em limpeza (robot_cleaning)"),
    (1 << 4, "divisão ativa (active_split)"),
    (1 << 5, "não permitido manualmente (not_by_human)"),
    (1 << 6, "falha ao salvar (save_fail)"),
    (1 << 7, "divisão concluída (split_success)"),
    (1 << 8, "união concluída (merger_success)"),
    (1 << 9, "cômodo não encontrado (choice_no_found)"),
    (1 << 10, "quantidade de cômodos inválida (count_error)"),
    (1 << 11, "seleção confirmada (choice_set_ok)"),
];

fn dp109_text(code: i64) -> String {
    let mut parts = Vec::new();
    let mut known_mask = 0i64;
    for &(bit, label) in DP109_LABELS {
        known_mask |= bit;
        if code & bit != 0 {
            parts.push(label.to_string());
        }
    }
    let unknown = code & !known_mask;
    if unknown != 0 {
        parts.push(format!("bit desconhecido (0x{unknown:x})"));
    }
    if parts.is_empty() {
        "sem detalhes".to_string()
    } else {
        parts.join(", ")
    }
}

/// Runs scripts/sync_map.py (cloud map download). "updated", "unchanged" or why not.
async fn sync_cloud_map() -> String {
    if cfg!(test) {
        return "not configured".into();
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/sync_map.py");
    let run = tokio::process::Command::new("python3").arg(script).kill_on_drop(true).output();
    match tokio::time::timeout(std::time::Duration::from_secs(50), run).await {
        Ok(Ok(out)) => {
            let text = if out.stdout.is_empty() { out.stderr } else { out.stdout };
            String::from_utf8_lossy(&text).trim().to_string()
        }
        _ => "falha ao executar sync_map.py".into(),
    }
}

/// The cloud gets the new map some seconds after the robot accepts an edit.
fn sync_after_edit() {
    tokio::spawn(async {
        for wait in [20, 30, 60, 120] {
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            let result = sync_cloud_map().await;
            println!("map sync after edit: {result}");
            if result != "unchanged" {
                break;
            }
        }
    });
}

/// Real send of a split or merge: only with the robot idle, one at a time,
/// after the app editor prelude (DP 104 `in_map`, DP 105 `0x30`, DP 108
/// `edit_rooms`, DP 104 `get_map`), then watches DP 109.
async fn send_room_edit(s: &AppState, frame: Vec<u8>, mut out: Value) -> ApiReply {
    static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let Ok(_guard) = BUSY.try_lock() else {
        return edit_fail(StatusCode::CONFLICT, "Já existe uma edição de cômodos em andamento.");
    };
    let st = s.tuya.get_status_json().await;
    if st["online"] != true
        || st["fault_code"] != 0
        || st["power"] != false
        || !matches!(st["status"].as_str(), Some("charging" | "charge_done" | "standby"))
    {
        return edit_fail(
            StatusCode::CONFLICT,
            "A edição só pode ser enviada com o robô ocioso (charging/charge_done/standby), sem power e sem fault_code.",
        );
    }
    let before = dp109(st["raw_dps"].as_object()).unwrap_or(0);
    let query = TuyaClient::command_packet(&TuyaClient::edit_query_frame());
    let pushes = match s.tuya.send_edit(&query, &TuyaClient::command_packet(&frame)).await {
        Ok(pushes) => pushes,
        Err(e) => return edit_fail(StatusCode::CONFLICT, &format!("Falha ao enviar DP 105: {e}")),
    };

    let mut seen: Vec<i64> = Vec::new();
    let mut error = None;
    let mut done_code = None;
    for v in pushes.iter().filter_map(|dps| dp109(Some(dps))) {
        if seen.last() != Some(&v) {
            seen.push(v);
        }
        // A value left over from an earlier edit is not an answer to this one.
        if v != 0 && (v != before || seen.len() > 1) {
            if v & DP109_DONE != 0 {
                done_code.get_or_insert(v);
            } else {
                error.get_or_insert(v);
            }
        }
    }
    // `ab 70 00 00 00 1a`: the reply seen when a split made in the app worked.
    let accepted = error.is_none()
        && (done_code.is_some()
            || pushes.iter().any(|dps| dps.get("105").and_then(Value::as_str) == Some("q3AAAAAa")));
    let stale = error.is_none() && !accepted && before != 0 && !seen.is_empty() && seen.iter().all(|&v| v == before);
    let message = match error {
        Some(code) => format!("DP 109 = {code} ({}). O robô recusou a edição.", dp109_text(code)),
        None if accepted => match done_code {
            Some(code) => format!("O robô confirmou a edição: DP 109 = {code} ({}). Baixe o mapa novo para vê-la no painel.", dp109_text(code)),
            None => "O robô confirmou a edição. Baixe o mapa novo para vê-la no painel.".to_string(),
        },
        None if stale => format!("Pacote enviado, sem confirmação: o DP 109 já estava em {before} ({}) antes do envio. Confira no app Tuya.", dp109_text(before)),
        None => "Pacote enviado, sem confirmação do robô. Confira no app Tuya.".to_string(),
    };
    if accepted {
        sync_after_edit();
    }
    let fields = out.as_object_mut().unwrap();
    for (key, value) in [
        ("dry_run", json!(false)),
        ("sent", json!(true)),
        ("success", json!(accepted)),
        ("dp109_error", json!(error.is_some())),
        ("dp109_code", json!(error)),
        ("dp109_stale", json!(stale)),
        ("dp109_values", json!(seen)),
        ("message", json!(message)),
    ] {
        fields.insert(key.into(), value);
    }
    (StatusCode::OK, Json(out))
}

async fn post_split_room(State(s): State<AppState>, Json(req): Json<SplitRoomReq>) -> ApiReply {
    let Some(room_id) = req.room_id else {
        return edit_fail(StatusCode::BAD_REQUEST, "Selecione o cômodo a dividir (room_id).");
    };
    let (line, coord_source) = match (req.tx1, req.ty1, req.tx2, req.ty2) {
        (Some(a), Some(b), Some(c), Some(d)) => ((a, b, c, d), "tuya"),
        _ => match (req.x1, req.y1, req.x2, req.y2) {
            (Some(x1), Some(y1), Some(x2), Some(y2)) => {
                let (a, b) = s.map.pixel_to_tuya(x1, y1);
                let (c, d) = s.map.pixel_to_tuya(x2, y2);
                ((a, b, c, d), "pixel")
            }
            _ => return edit_fail(StatusCode::BAD_REQUEST, "Informe (x1, y1, x2, y2) ou (tx1, ty1, tx2, ty2)."),
        },
    };
    let checked = s.map.check_split(room_id, line);
    let (tx1, ty1, tx2, ty2) = *checked.as_ref().unwrap_or(&line);
    let frame = match TuyaClient::split_room_frame(room_id, tx1, ty1, tx2, ty2) {
        Ok(frame) => frame,
        Err(e) => return edit_fail(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    let (px1, py1) = s.map.tuya_to_pixel(tx1 as f64, ty1 as f64);
    let (px2, py2) = s.map.tuya_to_pixel(tx2 as f64, ty2 as f64);
    let out = json!({
        "dry_run": true, "sent": false, "success": false, "dp109_error": false,
        "coord_source": coord_source, "room_id": room_id,
        "tx1": tx1, "ty1": ty1, "tx2": tx2, "ty2": ty2,
        "line_px": {"x1": px1, "y1": py1, "x2": px2, "y2": py2},
        "extended": (tx1, ty1, tx2, ty2) != line,
        "line_ok": checked.is_ok(), "line_error": checked.as_ref().err(),
        "packet": TuyaClient::command_packet(&frame),
        "message": "Prévia gerada (dry_run). Nenhum comando enviado ao robô."
    });
    if req.dry_run {
        return (StatusCode::OK, Json(out));
    }
    if let Err(e) = checked {
        return edit_fail(StatusCode::CONFLICT, &e);
    }
    send_room_edit(&s, frame, out).await
}

async fn post_merge_rooms(State(s): State<AppState>, Json(req): Json<MergeRoomsReq>) -> ApiReply {
    let (Some(room_a), Some(room_b)) = (req.room_a, req.room_b) else {
        return edit_fail(StatusCode::BAD_REQUEST, "Informe room_a e room_b.");
    };
    let frame = match TuyaClient::merge_rooms_frame(room_a, room_b) {
        Ok(frame) => frame,
        Err(e) => return edit_fail(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    if let Err(e) = s.map.check_merge(room_a, room_b) {
        return edit_fail(StatusCode::CONFLICT, &e);
    }
    let out = json!({
        "dry_run": true, "sent": false, "success": false, "dp109_error": false,
        "room_a": room_a, "room_b": room_b,
        "packet": TuyaClient::command_packet(&frame),
        "message": "Prévia gerada (dry_run). Nenhum comando enviado ao robô."
    });
    if req.dry_run {
        return (StatusCode::OK, Json(out));
    }
    send_room_edit(&s, frame, out).await
}

async fn patch_room(
    State(s): State<AppState>,
    AxumPath(room_id): AxumPath<u32>,
    Json(req): Json<RoomPatchReq>,
) -> impl IntoResponse {
    match s.map.update_room(room_id, req.name, req.color, req.suction, req.water) {
        Some(room) => (StatusCode::OK, Json(json!({"status": "ok", "room": room}))),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "room not found"}))),
    }
}

async fn post_nogo(State(s): State<AppState>, Json(req): Json<NoGoReq>) -> Json<Value> {
    let z = s.map.add_nogo(req.x1, req.y1, req.x2, req.y2, req.name.unwrap_or_else(|| "No-Go Zone".into()));
    Json(json!({"status": "ok", "zone": z}))
}

async fn patch_nogo(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<NoGoPatchReq>,
) -> impl IntoResponse {
    match s.map.update_nogo(&id, req.x1, req.y1, req.x2, req.y2) {
        Some(z) => (StatusCode::OK, Json(json!({"status": "ok", "zone": z}))),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))),
    }
}

async fn delete_nogo(State(s): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if s.map.delete_nogo(&id) {
        (StatusCode::OK, Json(json!({"status": "ok", "deleted": id})))
    } else {
        (StatusCode::NOT_FOUND, Json(json!({"error": "not found"})))
    }
}

async fn post_vwall(State(s): State<AppState>, Json(req): Json<VWallReq>) -> Json<Value> {
    let w = s.map.add_vwall(req.x1, req.y1, req.x2, req.y2);
    let boxes = s.map.all_nogo_tuya_boxes();
    let pkt = s.tuya.push_nogo_zones(&boxes).await.ok();
    Json(json!({"status": "ok", "wall": w, "packet": pkt}))
}

async fn delete_vwall(State(s): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if s.map.delete_vwall(&id) {
        let boxes = s.map.all_nogo_tuya_boxes();
        let pkt = s.tuya.push_nogo_zones(&boxes).await.ok();
        (
            StatusCode::OK,
            Json(json!({"status": "ok", "deleted": id, "packet": pkt})),
        )
    } else {
        (StatusCode::NOT_FOUND, Json(json!({"error": "not found"})))
    }
}

async fn patch_vwall(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<VWallPatchReq>,
) -> impl IntoResponse {
    match s.map.update_vwall(&id, req.x1, req.y1, req.x2, req.y2) {
        Some(w) => {
            let boxes = s.map.all_nogo_tuya_boxes();
            let pkt = s.tuya.push_nogo_zones(&boxes).await.ok();
            (
                StatusCode::OK,
                Json(json!({"status": "ok", "wall": w, "packet": pkt})),
            )
        }
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))),
    }
}

async fn post_poop(State(s): State<AppState>, Json(req): Json<PoopReq>) -> Json<Value> {
    let h = s.map.add_poop(
        req.x,
        req.y,
        req.radius_px.unwrap_or(10.0),
        req.label.unwrap_or_else(|| "Pet Hazard".into()),
    );
    let boxes = s.map.all_nogo_tuya_boxes();
    let pkt = s.tuya.push_nogo_zones(&boxes).await.ok();
    Json(json!({"status": "ok", "hazard": h, "packet": pkt}))
}

async fn delete_poop(State(s): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if s.map.delete_poop(&id) {
        let boxes = s.map.all_nogo_tuya_boxes();
        let pkt = s.tuya.push_nogo_zones(&boxes).await.ok();
        (StatusCode::OK, Json(json!({"status": "ok", "deleted": id, "packet": pkt})))
    } else {
        (StatusCode::NOT_FOUND, Json(json!({"error": "not found"})))
    }
}

async fn post_push_nogo(State(s): State<AppState>) -> impl IntoResponse {
    let boxes = s.map.all_nogo_tuya_boxes();
    match s.tuya.push_nogo_zones(&boxes).await {
        Ok(pkt) => (StatusCode::OK, Json(json!({"status": "ok", "packet": pkt}))),
        Err(e) => (StatusCode::CONFLICT, Json(json!({"error": e.to_string()}))),
    }
}

async fn post_place(State(s): State<AppState>, Json(req): Json<PlaceCreateReq>) -> Json<Value> {
    let p = s.map.add_place(
        req.name,
        req.color.unwrap_or_else(|| "#38bdf8".into()),
        req.x1,
        req.y1,
        req.x2,
        req.y2,
        req.passes.unwrap_or(1),
    );
    Json(json!({"status": "ok", "place": p}))
}

async fn patch_place(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<PlacePatchReq>,
) -> impl IntoResponse {
    if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (req.x1, req.y1, req.x2, req.y2) {
        match s.map.update_place_rect(&id, x1, y1, x2, y2) {
            Some(p) => return (StatusCode::OK, Json(json!({"status": "ok", "place": p}))),
            None => return (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))),
        }
    }
    match s.map.update_place(&id, req.name, req.color, req.passes) {
        Some(p) => (StatusCode::OK, Json(json!({"status": "ok", "place": p}))),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "not found"}))),
    }
}

async fn delete_place(State(s): State<AppState>, AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if s.map.delete_place(&id) {
        (StatusCode::OK, Json(json!({"status": "ok", "deleted": id})))
    } else {
        (StatusCode::NOT_FOUND, Json(json!({"error": "not found"})))
    }
}

async fn post_reset_traj() -> Json<Value> {
    Json(json!({"status": "ok"}))
}

async fn serve_static(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let target = if path.is_empty() { "index.html" } else { path };

    if let Some(file) = StaticAssets::get(target) {
        let mime = mime_guess::from_path(target).first_or_octet_stream();
        return ([(header::CONTENT_TYPE, mime.as_ref())], file.data).into_response();
    }
    if let Some(index) = StaticAssets::get("index.html") {
        return ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], index.data).into_response();
    }
    (StatusCode::NOT_FOUND, "React bundle missing (run cd web-ui && npm run build)").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tuya::TuyaConfig;

    #[test]
    fn sala_excludes_corner() {
        assert_eq!(avoid_exclusions((850,-740,1370,-160),&[(1310,-730,1420,-480)]),Some((850,-740,1260,-160)));
        assert_eq!(avoid_exclusions((1310,-730,1370,-480),&[(1310,-730,1420,-480)]),None);
    }
    #[test]
    fn spot_cleaning_is_not_zone_success() {
        let mut st=json!({"online":true,"mode":"zone","power":true,"status":"zone_clean","fault_code":0});
        assert!(zone_running(&st));
        for val in ["part_clean","paused","charging"] {
            st["status"]=json!(val);
            assert!(!zone_running(&st));
        }
    }
    fn test_state(port: u16, lay: &str) -> AppState {
        AppState {
            tuya: Arc::new(TuyaClient::new(TuyaConfig {
                ip: "127.0.0.1".into(),
                device_id: "test".into(),
                local_key: "0123456789abcdef".into(),
                port,
                simulation: false,
            })),
            map: MapState::for_lay(crate::map_state::tests::edit_lay(lay)),
            schedules: Arc::new(ScheduleStore::new(std::env::temp_dir().join(format!("xr500-test-sched-{lay}.json")))),
        }
    }

    async fn call(state: AppState, path: &str, body: &str) -> (u16, Value) {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(server, build_router(state)).await.unwrap() });
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        c.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        c.read_to_string(&mut reply).await.unwrap();
        let code = reply[9..12].parse().unwrap();
        (code, serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap()).unwrap())
    }

    /// Local stand-in robot: logs DP 105 frames and, like the real one, pushes
    /// on the same connection. After a split or merge it pulses DP 109 to
    /// `refusal` and back to 0, or sends the acceptance frame when it is 0.
    async fn fake_robot(status: &'static str, stale: i64, refusal: i64) -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
        use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = log.clone();
        tokio::spawn(async move {
            let key = *b"0123456789abcdef";
            let frame_of = |dps: Value| {
                let enc = TuyaClient::encrypt_ecb(&key, &serde_json::to_vec(&json!({"dps": dps})).unwrap()).unwrap();
                let mut out = Vec::new();
                for v in [0x55AAu32, 1, 0x0a, enc.len() as u32 + 12, 0] {
                    out.extend(v.to_be_bytes());
                }
                out.extend(&enc);
                out.extend([0, 0, 0, 0, 0, 0, 0xaa, 0x55]);
                out
            };
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let mut acc: Vec<u8> = Vec::new();
                while let Ok(n @ 1..) = stream.read(&mut buf).await {
                    acc.extend_from_slice(&buf[..n]);
                    while let Some(start) = acc.windows(4).position(|w| w == [0, 0, 0x55, 0xaa]) {
                        acc.drain(..start);
                        if acc.len() < 16 {
                            break;
                        }
                        let len = u32::from_be_bytes(acc[12..16].try_into().unwrap()) as usize;
                        let end = 16 + len;
                        if acc.len() < end {
                            break;
                        }
                        let raw: Vec<u8> = acc.drain(..end).collect();
                        let mut body = &raw[16..raw.len() - 8];
                        if body.starts_with(b"3.3") {
                            body = &body[15..];
                        }
                        let req: Value = serde_json::from_slice(&TuyaClient::decrypt_ecb(&key, body).unwrap()).unwrap();
                        let mut edit = false;
                        if let Some(dps) = req["dps"].as_object() {
                            for dp in ["104", "108"] {
                                if let Some(v) = dps.get(dp).and_then(Value::as_str) {
                                    seen.lock().unwrap().push(format!("{dp}:{v}"));
                                }
                            }
                            if let Some(b64) = dps.get("105").and_then(Value::as_str) {
                                let frame = B64.decode(b64).unwrap();
                                edit = frame[2] != 0x30;
                                let hex = frame.iter().map(|b| format!("{b:02x}")).collect::<String>();
                                seen.lock().unwrap().push(format!("105:{hex}"));
                            }
                        }
                        let mut out = frame_of(json!({"2": false, "5": status, "18": 0, "109": stale}));
                        if edit && refusal != 0 {
                            out.extend(frame_of(json!({"109": refusal})));
                            out.extend(frame_of(json!({"109": 0})));
                        } else if edit {
                            out.extend(frame_of(json!({"105": "q3AAAAAa"})));
                        }
                        // Split mid-frame to exercise reassembly.
                        // Status queries are read in one go; only DP 105 traffic is split.
                        let cut = if req["dps"].is_object() { out.len() / 2 + 3 } else { out.len() };
                        let (a, b) = out.split_at(cut);
                        let _ = stream.write_all(a).await;
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                        let _ = stream.write_all(b).await;
                    }
                }
            }
        });
        (port, log)
    }

    #[test]
    fn room_clean_frame_matches_the_app_capture() {
        assert_eq!(TuyaClient::clean_rooms_frame(&[8], 1).unwrap(), [0xaa, 0x04, 0x37, 0x01, 0x01, 0x08, 0x41]);
        assert!(TuyaClient::clean_rooms_frame(&[], 1).is_err());
        assert!(TuyaClient::clean_rooms_frame(&[8], 2).is_err());
    }

    #[tokio::test]
    async fn dry_run_is_default_and_never_contacts_robot() {
        let robot = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        robot.set_nonblocking(true).unwrap();
        let port = robot.local_addr().unwrap().port();
        let (code, json) = call(test_state(port, "dry-s"), "/api/map/rooms/split",
            r#"{"room_id":0,"tx1":0,"ty1":40,"tx2":0,"ty2":-40}"#).await;
        assert_eq!((code, &json["dry_run"], &json["sent"]), (200, &json!(true), &json!(false)));
        assert_eq!((&json["line_ok"], &json["extended"]), (&json!(true), &json!(true)));
        assert!(json["packet"]["hex"].as_str().unwrap().starts_with("aa 0a 31 00 "));
        let (code, json) = call(test_state(port, "dry-m"), "/api/map/rooms/merge", r#"{"room_a":1,"room_b":0}"#).await;
        assert_eq!((code, &json["sent"]), (200, &json!(false)));
        assert_eq!(json["packet"]["hex"], "aa 03 32 01 00 33");
        assert!(robot.accept().is_err(), "dry_run must not contact the robot");
    }

    #[tokio::test]
    async fn bad_edits_are_blocked_before_contacting_robot() {
        let robot = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        robot.set_nonblocking(true).unwrap();
        let port = robot.local_addr().unwrap().port();
        for (path, body, want) in [
            ("/api/map/rooms/split", r#"{"tx1":0,"ty1":40,"tx2":0,"ty2":-40,"dry_run":false}"#, 400),
            ("/api/map/rooms/split", r#"{"room_id":0,"tx1":-80,"ty1":90,"tx2":-80,"ty2":-90,"dry_run":false}"#, 409),
            ("/api/map/rooms/merge", r#"{"room_a":0,"room_b":2,"dry_run":false}"#, 409),
            ("/api/map/rooms/merge", r#"{"room_a":0,"room_b":0,"dry_run":false}"#, 400),
        ] {
            let (code, json) = call(test_state(port, "bad"), path, body).await;
            assert_eq!((code, &json["sent"]), (want, &json!(false)), "{json}");
        }
        assert!(robot.accept().is_err());
    }

    #[tokio::test]
    async fn real_edit_queries_first_and_reports_dp109() {
        const MERGE: &str = r#"{"room_a":0,"room_b":1,"dry_run":false}"#;
        // Busy robot: nothing is sent on DP 105.
        let (port, log) = fake_robot("smart_clean", 0, 2).await;
        let (code, _) = call(test_state(port, "busy"), "/api/map/rooms/merge", MERGE).await;
        assert_eq!(code, 409);
        assert!(log.lock().unwrap().is_empty());

        let (port, log) = fake_robot("charge_done", 0, 2).await;
        let (code, json) = call(test_state(port, "refused"), "/api/map/rooms/merge", MERGE).await;
        assert_eq!((code, &json["sent"], &json["dp109_code"]), (200, &json!(true), &json!(2)), "{json}");
        assert_eq!(
            *log.lock().unwrap(),
            ["104:in_map", "105:aa013030", "108:edit_rooms", "104:get_map", "105:aa0332000133"]
        );
        assert!(json["message"].as_str().unwrap().contains("merger"), "{json}");

        assert_eq!(json["dp109_values"], json!([0, 2, 0]), "{json}");

        let (port, _) = fake_robot("standby", 0, 0).await;
        let (_, json) = call(test_state(port, "accepted"), "/api/map/rooms/merge", MERGE).await;
        assert_eq!((&json["success"], &json["dp109_error"]), (&json!(true), &json!(false)), "{json}");
        let (port, _) = fake_robot("charging", 0, 256).await;
        let (_, json) = call(test_state(port, "done"), "/api/map/rooms/merge", MERGE).await;
        assert_eq!((&json["success"], &json["dp109_error"]), (&json!(true), &json!(false)), "{json}");
        assert!(json["message"].as_str().unwrap().contains("merger_success"), "{json}");
    }

    #[test]
    fn dp109_labels_match_thing_model() {
        for (bit, label) in [
            (1, "split"),
            (2, "merger"),
            (4, "map"),
            (8, "robot_cleaning"),
            (16, "active_split"),
            (32, "not_by_human"),
            (64, "save_fail"),
            (128, "split_success"),
            (256, "merger_success"),
            (512, "choice_no_found"),
            (1024, "count_error"),
            (2048, "choice_set_ok"),
        ] {
            let text = dp109_text(bit);
            assert!(text.contains(label), "bit {bit}: {text}");
        }
        let combo = dp109_text(8 | 64);
        assert!(combo.contains("robot_cleaning") && combo.contains("save_fail"), "{combo}");
        let unk = dp109_text(1 << 12);
        assert!(unk.contains("0x1000"), "{unk}");
    }
    #[tokio::test]
    async fn no_map_no_motion() {
        // Stand-in robot on localhost: any connection attempt would be queued here.
        let robot = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        robot.set_nonblocking(true).unwrap();
        let state = AppState {
            tuya: Arc::new(TuyaClient::new(TuyaConfig {
                ip: "127.0.0.1".into(),
                device_id: "test".into(),
                local_key: "0123456789abcdef".into(),
                port: robot.local_addr().unwrap().port(),
                simulation: false,
            })),
            map: MapState::new(None, true),
            schedules: Arc::new(ScheduleStore::new(std::env::temp_dir().join("xr500-test-nomap-sched.json"))),
        };
        let app = build_router(state);
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(server, app).await.unwrap() });

        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let body = r#"{"zones":[{"x1":174,"y1":79,"x2":218,"y2":137,"passes":1}]}"#;
        let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
        let request = format!(
            "POST /api/clean-zones HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        c.write_all(request.as_bytes()).await.unwrap();
        let mut reply = String::new();
        c.read_to_string(&mut reply).await.unwrap();

        assert!(reply.starts_with("HTTP/1.1 409"), "{reply}");
        let json: Value = serde_json::from_str(reply.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(json["success"], false);
        assert_eq!(json["started"], false);
        assert!(robot.accept().is_err(), "the robot must not be contacted");
    }
}
