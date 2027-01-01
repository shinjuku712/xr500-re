//! Local room-cleaning scheduler persisted in `docs/schedules.json`.

use crate::web::{AppState, check_rooms_in_live_map, dispatch_clean_rooms, robot_idle_for_clean};
use anyhow::{Result, anyhow};
use chrono::{Datelike, Local};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RoomSchedule {
    pub id: String,
    pub name: String,
    pub room_ids: Vec<u8>,
    pub time: String,
    pub days: Vec<u8>,
    pub passes: u8,
    pub enabled: bool,
    pub last_run_date: Option<String>,
    pub last_run_at: Option<String>,
    pub last_result: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateScheduleReq {
    pub name: Option<String>,
    pub room_ids: Vec<u8>,
    pub time: String,
    pub days: Vec<u8>,
    pub passes: Option<u8>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateScheduleReq {
    pub name: Option<String>,
    pub room_ids: Option<Vec<u8>>,
    pub time: Option<String>,
    pub days: Option<Vec<u8>>,
    pub passes: Option<u8>,
    pub enabled: Option<bool>,
}

pub fn validate_hhmm(time: &str) -> Result<()> {
    let bytes = time.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return Err(anyhow!("Horário inválido: use o formato HH:MM."));
    }
    let hh = time[0..2]
        .parse::<u8>()
        .map_err(|_| anyhow!("Horário inválido: hora deve estar entre 00 e 23."))?;
    let mm = time[3..5]
        .parse::<u8>()
        .map_err(|_| anyhow!("Horário inválido: minuto deve estar entre 00 e 59."))?;
    if hh > 23 || mm > 59 {
        return Err(anyhow!("Horário inválido: use 00:00 até 23:59."));
    }
    Ok(())
}

pub fn validate_room_ids(room_ids: &[u8]) -> Result<Vec<u8>> {
    if room_ids.is_empty() || room_ids.len() > 32 {
        return Err(anyhow!("Escolha entre 1 e 32 cômodos."));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(room_ids.len());
    for &id in room_ids {
        if seen.insert(id) {
            out.push(id);
        }
    }
    Ok(out)
}

pub fn validate_days(days: &[u8]) -> Result<Vec<u8>> {
    if days.is_empty() || days.len() > 7 {
        return Err(anyhow!("Escolha entre 1 e 7 dias da semana."));
    }
    let mut set = BTreeSet::new();
    for &d in days {
        if d > 6 {
            return Err(anyhow!("Dia inválido: use 0 (Dom) até 6 (Sáb)."));
        }
        if !set.insert(d) {
            return Err(anyhow!("Dias da semana não podem ter duplicatas."));
        }
    }
    Ok(set.into_iter().collect())
}

pub fn validate_passes(passes: u8) -> Result<()> {
    if passes != 1 {
        return Err(anyhow!("Apenas 1 passada (passes = 1) é suportada por enquanto."));
    }
    Ok(())
}

pub fn should_trigger(sched: &RoomSchedule, today: &str, hhmm: &str, weekday: u8) -> bool {
    sched.enabled
        && sched.days.contains(&weekday)
        && sched.time == hhmm
        && sched.last_run_date.as_deref() != Some(today)
}

pub fn server_now() -> (String, String, u8, String, String) {
    let now = Local::now();
    let date = now.format("%Y-%m-%d").to_string();
    let hhmm = now.format("%H:%M").to_string();
    let weekday = now.weekday().num_days_from_sunday() as u8;
    let at = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let tz = now.format("%Z (%:z)").to_string();
    (date, hhmm, weekday, at, tz)
}

pub struct ScheduleStore {
    path: PathBuf,
    items: Mutex<Vec<RoomSchedule>>,
}

impl ScheduleStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let items = Self::load_from(&path).unwrap_or_default();
        Self {
            path,
            items: Mutex::new(items),
        }
    }

    fn load_from(path: &Path) -> Result<Vec<RoomSchedule>> {
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = std::fs::read_to_string(path)?;
        if raw.trim().is_empty() {
            return Ok(Vec::new());
        }
        Ok(serde_json::from_str(&raw)?)
    }

    fn save_locked(&self, items: &[RoomSchedule]) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let tmp = self.path.with_extension("json.tmp");
        let data = serde_json::to_string_pretty(items)?;
        std::fs::write(&tmp, format!("{data}\n"))?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn list(&self) -> Vec<RoomSchedule> {
        self.items.lock().unwrap().clone()
    }

    pub fn create(&self, req: CreateScheduleReq) -> Result<RoomSchedule> {
        validate_hhmm(&req.time)?;
        let room_ids = validate_room_ids(&req.room_ids)?;
        let days = validate_days(&req.days)?;
        let passes = req.passes.unwrap_or(1);
        validate_passes(passes)?;
        let id = Uuid::new_v4().simple().to_string()[..8].to_string();
        let sched = RoomSchedule {
            id,
            name: req.name.unwrap_or_default().trim().to_string(),
            room_ids,
            time: req.time,
            days,
            passes,
            enabled: req.enabled.unwrap_or(true),
            last_run_date: None,
            last_run_at: None,
            last_result: None,
        };
        let mut items = self.items.lock().unwrap();
        items.push(sched.clone());
        self.save_locked(&items)?;
        Ok(sched)
    }

    pub fn update(&self, id: &str, req: UpdateScheduleReq) -> Result<Option<RoomSchedule>> {
        let mut items = self.items.lock().unwrap();
        let Some(pos) = items.iter().position(|s| s.id == id) else {
            return Ok(None);
        };
        let mut updated = items[pos].clone();
        if let Some(name) = req.name {
            updated.name = name.trim().to_string();
        }
        if let Some(room_ids) = req.room_ids {
            updated.room_ids = validate_room_ids(&room_ids)?;
        }
        if let Some(time) = req.time {
            validate_hhmm(&time)?;
            updated.time = time;
        }
        if let Some(days) = req.days {
            updated.days = validate_days(&days)?;
        }
        if let Some(passes) = req.passes {
            validate_passes(passes)?;
            updated.passes = passes;
        }
        if let Some(enabled) = req.enabled {
            updated.enabled = enabled;
        }
        items[pos] = updated.clone();
        self.save_locked(&items)?;
        Ok(Some(updated))
    }

    pub fn delete(&self, id: &str) -> Result<bool> {
        let mut items = self.items.lock().unwrap();
        let before = items.len();
        items.retain(|s| s.id != id);
        if items.len() == before {
            return Ok(false);
        }
        self.save_locked(&items)?;
        Ok(true)
    }

    pub fn record_run(&self, id: &str, date: &str, at: &str, result: &str) -> Result<()> {
        let mut items = self.items.lock().unwrap();
        if let Some(s) = items.iter_mut().find(|s| s.id == id) {
            s.last_run_date = Some(date.to_string());
            s.last_run_at = Some(at.to_string());
            s.last_result = Some(result.to_string());
            self.save_locked(&items)?;
        }
        Ok(())
    }
}

/// Pure decision helper so tests can verify room-missing and busy-robot skips without touching Tuya.
pub fn decide_precheck(plan: &Value, status: &Value, room_ids: &[u8]) -> Result<(), &'static str> {
    if check_rooms_in_live_map(plan, room_ids).is_err() {
        return Err("erro: cômodo fora do mapa atual");
    }
    if !robot_idle_for_clean(status) {
        return Err("ignorado: robô ocupado");
    }
    Ok(())
}

pub async fn run_due_schedules(state: &AppState, today: &str, hhmm: &str, weekday: u8, at: &str) {
    let due: Vec<RoomSchedule> = state
        .schedules
        .list()
        .into_iter()
        .filter(|s| should_trigger(s, today, hhmm, weekday))
        .collect();
    for sched in due {
        let map = state.map.to_api_json(false);
        let plan = &map["floorplan"];
        let st = state.tuya.get_status_json().await;
        let result = match decide_precheck(plan, &st, &sched.room_ids) {
            Err(msg) => msg.to_string(),
            Ok(()) => match dispatch_clean_rooms(state, &sched.room_ids, sched.passes).await {
                Ok(_) => "iniciado".to_string(),
                Err((_, msg)) => format!("erro: {msg}"),
            },
        };
        if let Err(e) = state.schedules.record_run(&sched.id, today, at, &result) {
            eprintln!("schedule {}: falha ao salvar resultado: {e}", sched.id);
        } else {
            println!("schedule {} ({}): {}", sched.id, sched.time, result);
        }
    }
}

pub fn spawn_scheduler(state: AppState) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(30));
        // Skip immediate startup tick; evaluate every 30 s.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let (today, hhmm, weekday, at, _) = server_now();
            run_due_schedules(&state, &today, &hhmm, weekday, &at).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_store(name: &str) -> ScheduleStore {
        let p = std::env::temp_dir().join(format!("xr500-sched-{name}-{}.json", Uuid::new_v4().simple()));
        let _ = std::fs::remove_file(&p);
        ScheduleStore::new(p)
    }

    #[test]
    fn validates_fields() {
        assert!(validate_hhmm("00:00").is_ok());
        assert!(validate_hhmm("23:59").is_ok());
        assert!(validate_hhmm("24:00").is_err());
        assert!(validate_hhmm("09:60").is_err());
        assert!(validate_hhmm("9:00").is_err());

        assert_eq!(validate_days(&[6, 0, 3]).unwrap(), vec![0, 3, 6]);
        assert!(validate_days(&[]).is_err());
        assert!(validate_days(&[1, 1]).is_err());
        assert!(validate_days(&[7]).is_err());

        assert_eq!(validate_room_ids(&[4, 8, 4]).unwrap(), vec![4, 8]);
        assert!(validate_room_ids(&[]).is_err());
        assert!(validate_room_ids(&(0u8..33).collect::<Vec<_>>()).is_err());

        assert!(validate_passes(1).is_ok());
        assert!(validate_passes(2).is_err());
    }

    #[test]
    fn persists_crud_and_run_metadata() {
        let store = temp_store("crud");
        let path = store.path.clone();
        let created = store
            .create(CreateScheduleReq {
                name: Some("  Sala noite  ".into()),
                room_ids: vec![4],
                time: "22:30".into(),
                days: vec![1, 3, 5],
                passes: Some(1),
                enabled: Some(true),
            })
            .unwrap();
        assert_eq!(created.name, "Sala noite");
        assert_eq!(created.days, vec![1, 3, 5]);

        let reloaded = ScheduleStore::new(&path);
        assert_eq!(reloaded.list().len(), 1);
        assert_eq!(reloaded.list()[0].id, created.id);

        reloaded
            .update(
                &created.id,
                UpdateScheduleReq {
                    name: None,
                    room_ids: None,
                    time: Some("23:00".into()),
                    days: None,
                    passes: None,
                    enabled: Some(false),
                },
            )
            .unwrap()
            .unwrap();
        reloaded
            .record_run(&created.id, "2026-12-31", "2026-12-31 23:00:05", "ignorado: robô ocupado")
            .unwrap();
        let after = ScheduleStore::new(&path).list();
        assert_eq!(after[0].time, "23:00");
        assert!(!after[0].enabled);
        assert_eq!(after[0].last_run_date.as_deref(), Some("2026-12-31"));
        assert_eq!(after[0].last_result.as_deref(), Some("ignorado: robô ocupado"));

        assert!(reloaded.delete(&created.id).unwrap());
        assert!(ScheduleStore::new(&path).list().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn trigger_and_precheck_decisions() {
        let mut s = RoomSchedule {
            id: "abcd1234".into(),
            name: "Teste".into(),
            room_ids: vec![4],
            time: "21:15".into(),
            days: vec![4],
            passes: 1,
            enabled: true,
            last_run_date: None,
            last_run_at: None,
            last_result: None,
        };
        assert!(should_trigger(&s, "2026-12-31", "21:15", 4));
        assert!(!should_trigger(&s, "2026-12-31", "21:14", 4));
        assert!(!should_trigger(&s, "2026-12-31", "21:15", 5));
        s.last_run_date = Some("2026-12-31".into());
        assert!(!should_trigger(&s, "2026-12-31", "21:15", 4));
        s.last_run_date = Some("2026-12-30".into());
        s.enabled = false;
        assert!(!should_trigger(&s, "2026-12-31", "21:15", 4));

        let live_plan = json!({"source": "local_hoslam_9999", "rooms": [{"id": 4}]});
        let idle = json!({"online": true, "fault_code": 0, "power": false, "status": "charging"});
        let busy = json!({"online": true, "fault_code": 0, "power": true, "status": "smart_clean"});
        assert!(decide_precheck(&live_plan, &idle, &[4]).is_ok());
        assert_eq!(decide_precheck(&live_plan, &idle, &[9]), Err("erro: cômodo fora do mapa atual"));
        assert_eq!(decide_precheck(&live_plan, &busy, &[4]), Err("ignorado: robô ocupado"));
    }
}
