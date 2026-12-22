use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;
use wd_db::DbError;

mod water_native;

const DEFAULT_DB_URL: Option<&str> = option_env!("WD_CLIENT_DATABASE_URL");

#[derive(Clone)]
struct Config {
    db_url: String,
    token: String,
}

impl Default for Config {
    fn default() -> Self {
        Self { db_url: String::new(), token: String::new() }
    }
}

pub struct Client {
    db_path: PathBuf,
    cfg: Config,
    snapshot: Option<Value>,
    history: String,
    last_sync: i64,
    last_err: String,
    pool: Option<(String, sqlx::postgres::PgPool)>,
    app: Option<AppHandle>,
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

fn err_json(message: &str) -> String {
    json!({"ok": false, "error": message}).to_string()
}

impl Client {
    fn new(data_dir: &PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let db_path = data_dir.join("client_state.db");
        let conn = Self::open(&db_path)?;
        let _ = conn.execute_batch("PRAGMA journal_mode=WAL;");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS outbox(id INTEGER PRIMARY KEY AUTOINCREMENT, entity TEXT NOT NULL, data TEXT NOT NULL, created_at INTEGER NOT NULL);",
        )
        .map_err(|e| e.to_string())?;
        let mut client = Self {
            db_path,
            cfg: Config::default(),
            snapshot: None,
            history: String::new(),
            last_sync: 0,
            last_err: String::new(),
            pool: None,
            app: None,
        };
        if let Some(raw) = client.kv_get("config") {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                client.cfg.db_url = v.get("dbUrl").and_then(Value::as_str).unwrap_or("").to_string();
                client.cfg.token = v.get("token").and_then(Value::as_str).unwrap_or("").to_string();
            }
        }
        if let Some(raw) = client.kv_get("snapshot") {
            client.snapshot = serde_json::from_str(&raw).ok();
        }
        if let Some(raw) = client.kv_get("history") {
            client.history = raw;
        }
        if let Some(raw) = client.kv_get("lastSync") {
            client.last_sync = raw.parse().unwrap_or(0);
        }
        Ok(client)
    }

    fn open(path: &PathBuf) -> Result<Connection, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        let _ = conn.busy_timeout(Duration::from_secs(5));
        Ok(conn)
    }

    fn conn(&self) -> Result<Connection, String> {
        Self::open(&self.db_path)
    }

    fn kv_get(&self, key: &str) -> Option<String> {
        let conn = self.conn().ok()?;
        conn.query_row("SELECT value FROM kv WHERE key = ?1", params![key], |r| r.get(0)).ok()
    }

    fn kv_set(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn save_config(&self) -> Result<(), String> {
        let cfg = json!({"dbUrl": self.cfg.db_url, "token": self.cfg.token});
        self.kv_set("config", &cfg.to_string())
    }

    fn set_token(&mut self, token: String) {
        let token = token.trim().to_string();
        if self.cfg.token != token {
            // Снимок принадлежит прежнему пользователю — его нельзя переиспользовать
            // по rev, поэтому сбрасываем локальный кэш (очередь outbox сохраняется).
            self.snapshot = None;
            if let Ok(conn) = self.conn() {
                let _ = conn.execute("DELETE FROM kv WHERE key = 'snapshot'", []);
            }
        }
        self.cfg.token = token;
        let _ = self.save_config();
    }

    fn pending_count(&self) -> i64 {
        self.conn()
            .ok()
            .and_then(|c| c.query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get(0)).ok())
            .unwrap_or(0)
    }

    fn state_json(&self) -> String {
        let state = json!({
            "serverUrl": self.cfg.db_url,
            "hasToken": !self.cfg.token.is_empty(),
            "snapshot": self.snapshot,
            "pendingCount": self.pending_count(),
            "lastSyncAt": self.last_sync,
            "lastError": self.last_err,
        });
        state.to_string()
    }

    fn resolved_url(&self) -> String {
        let configured = self.cfg.db_url.trim();
        if configured.starts_with("postgres://") || configured.starts_with("postgresql://") {
            return configured.to_string();
        }
        if let Ok(env_url) = std::env::var("WD_DB_URL") {
            if !env_url.trim().is_empty() {
                return env_url;
            }
        }
        if let Some(build_url) = DEFAULT_DB_URL {
            if !build_url.trim().is_empty() {
                return build_url.to_string();
            }
        }
        if !configured.is_empty() {
            return configured.to_string();
        }
        String::new()
    }

    async fn ensure_pool(&mut self) -> Result<sqlx::postgres::PgPool, DbError> {
        let url = self.resolved_url();
        if url.is_empty() {
            return Err(DbError::Api("не настроено подключение к базе данных".into()));
        }
        if let Some((cached_url, pool)) = &self.pool {
            if cached_url == &url {
                return Ok(pool.clone());
            }
        }
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(15))
            .connect(&url)
            .await
            .map_err(DbError::from)?;
        let _ = self.kv_set("dbUrlResolved", &url);
        self.pool = Some((url, pool.clone()));
        Ok(pool)
    }

    async fn sync_inner(&mut self) -> bool {
        if self.cfg.token.is_empty() {
            self.last_err = "нет доступа".to_string();
            return false;
        }
        let rows: Vec<(i64, String, String)> = match self.conn().and_then(|c| {
            let mut stmt = c
                .prepare("SELECT id, entity, data FROM outbox ORDER BY id LIMIT 500")
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            for row in mapped {
                out.push(row.map_err(|e| e.to_string())?);
            }
            Ok(out)
        }) {
            Ok(rows) => rows,
            Err(e) => {
                self.last_err = e;
                return false;
            }
        };

        let mut mutations = Vec::new();
        for (_, entity, data) in &rows {
            if let Ok(value) = serde_json::from_str::<Value>(data) {
                mutations.push(json!({"entity": entity, "data": value}));
            }
        }

        let pool = match self.ensure_pool().await {
            Ok(p) => p,
            Err(e) => {
                self.last_err = e.message();
                return false;
            }
        };

        let known_rev = self
            .snapshot
            .as_ref()
            .and_then(|s| s.get("rev"))
            .and_then(Value::as_i64);
        match wd_db::sync(&pool, &self.cfg.token, &Value::Array(mutations), known_rev).await {
            Ok(resp) => {
                if resp.get("ok").and_then(Value::as_bool) != Some(true) {
                    self.last_err = resp.get("error").and_then(Value::as_str).unwrap_or("ошибка синхронизации").to_string();
                    return false;
                }
                let old_snapshot = self.snapshot.clone();
                if let Some(snapshot) = resp.get("snapshot") {
                    self.snapshot = Some(snapshot.clone());
                    let _ = self.kv_set("snapshot", &snapshot.to_string());
                    self.notify_snapshot_changes(old_snapshot.as_ref(), snapshot).await;
                }
                if let Ok(conn) = self.conn() {
                    for (id, _, _) in &rows {
                        let _ = conn.execute("DELETE FROM outbox WHERE id = ?1", params![id]);
                    }
                }
                self.last_sync = now_ms();
                let _ = self.kv_set("lastSync", &self.last_sync.to_string());
                self.last_err.clear();
                self.refresh_native_widgets().await;
                true
            }
            Err(e) => {
                let msg = e.message();
                self.last_err = if msg.contains("требуется авторизация") {
                    "сессия отозвана или устарела, войдите заново".to_string()
                } else {
                    format!("ошибка синхронизации: {msg}")
                };
                false
            }
        }
    }

    fn insert_outbox(&mut self, entity: &str, data: &str) -> Result<(), String> {
        serde_json::from_str::<Value>(data).map_err(|_| "некорректные данные мутации".to_string())?;
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO outbox(entity, data, created_at) VALUES (?1, ?2, ?3)",
            params![entity, data, now_ms()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn refresh_native_widgets(&self) {
        #[cfg(target_os = "android")]
        if let Some(app) = &self.app {
            if let Some(native) = app.try_state::<water_native::WaterNative<tauri::Wry>>() {
                if let Err(e) = native.refresh_widgets().await {
                    eprintln!("refresh_widgets: {e}");
                }
            }
        }
    }

    async fn notify_snapshot_changes(&self, old: Option<&Value>, new: &Value) {
        #[cfg(target_os = "android")]
        if let Some(app) = &self.app {
            use std::collections::HashSet;
            let mut old_status: std::collections::HashMap<String, String> = Default::default();
            let mut old_ids: HashSet<String> = HashSet::new();
            if let Some(prev) = old.and_then(|v| v.get("orders")).and_then(Value::as_array) {
                for o in prev {
                    if let Some(id) = o.get("id").and_then(Value::as_str) {
                        old_ids.insert(id.to_string());
                        old_status.insert(
                            id.to_string(),
                            o.get("status").and_then(Value::as_str).unwrap_or("").to_string(),
                        );
                    }
                }
            }
            let me = new.get("me").cloned().unwrap_or(Value::Null);
            let me_id = me.get("id").and_then(Value::as_str).unwrap_or("");
            let roles: Vec<&str> = me
                .get("roles")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let orders = new.get("orders").and_then(Value::as_array).cloned().unwrap_or_default();

            if roles.contains(&"courier") && !me_id.is_empty() {
                let mut sent = 0;
                for o in &orders {
                    if sent >= 3 {
                        break;
                    }
                    if o.get("deleted").and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    if o.get("courierId").and_then(Value::as_str) != Some(me_id) {
                        continue;
                    }
                    if o.get("status").and_then(Value::as_str) != Some("sent") {
                        continue;
                    }
                    let id = o.get("id").and_then(Value::as_str).unwrap_or("");
                    if old_status.get(id).map(String::as_str) == Some("sent") {
                        continue;
                    }
                    let _ = water_native::notify_order(
                        app.clone(),
                        o.get("addressText").and_then(Value::as_str).map(String::from),
                        o.get("bottles").and_then(Value::as_i64).map(|v| v as i32),
                        o.get("phone").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from),
                        o.get("note").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from),
                        None,
                    )
                    .await;
                    sent += 1;
                }
            }

            if roles.iter().any(|r| *r == "admin" || *r == "dispatcher") {
                let fresh = orders
                    .iter()
                    .filter(|o| {
                        if o.get("deleted").and_then(Value::as_bool) == Some(true) {
                            return false;
                        }
                        let id = o.get("id").and_then(Value::as_str).unwrap_or("");
                        !old_ids.contains(id)
                    })
                    .count();
                if fresh > 0 {
                    let _ = water_native::notify_summary(app.clone(), None).await;
                }
            }
        }
        #[cfg(not(target_os = "android"))]
        let _ = (old, new);
    }
}

type Shared = Arc<Mutex<Client>>;

static CLIENT: OnceLock<Shared> = OnceLock::new();
static CLIENT_INIT: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Ленивая инициализация состояния клиента по AppHandle.
/// Не зависит от порядка вызова setup/WebView (важно для Android):
/// первая же команда создаёт клиент и состояние доступно всем последующим.
fn ensure_client(app: &AppHandle) -> Result<Shared, String> {
    if let Some(shared) = CLIENT.get() {
        return Ok(shared.clone());
    }
    let _guard = CLIENT_INIT.lock().map_err(|_| "не удалось инициализировать состояние".to_string())?;
    if let Some(shared) = CLIENT.get() {
        return Ok(shared.clone());
    }
    let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let mut client = Client::new(&data_dir)?;
    client.app = Some(app.clone());
    let shared: Shared = Arc::new(Mutex::new(client));
    let _ = CLIENT.set(shared.clone());
    Ok(shared)
}



#[tauri::command]
async fn get_state(app: AppHandle) -> Result<String, String> {
    let state = ensure_client(&app)?;
    Ok(state.lock().await.state_json())
}

#[tauri::command]
async fn set_server(app: AppHandle, server_url: String) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    c.cfg.db_url = server_url.trim().trim_end_matches('/').to_string();
    c.pool = None;
    let _ = c.save_config();
    Ok(c.state_json())
}

#[tauri::command]
async fn request_access(
    app: AppHandle,
    name: String,
    device: String,
    platform: String,
) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::request_access(&pool, &name, &device, &platform).await {
        Ok(v) => Ok(v.to_string()),
        Err(e) => Ok(err_json(&e.message())),
    }
}

#[tauri::command]
async fn poll_access(
    app: AppHandle,
    user_id: String,
    poll_token: String,
) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::poll_access(&pool, &user_id, &poll_token).await {
        Ok(v) => {
            if v.get("status").and_then(Value::as_str) == Some("approved") {
                if let Some(token) = v.get("token").and_then(Value::as_str) {
                    c.set_token(token.to_string());
                    c.last_err.clear();
                    c.sync_inner().await;
                    return Ok(json!({"ok": true, "status": "approved", "state": serde_json::from_str::<Value>(&c.state_json()).unwrap_or(Value::Null)}).to_string());
                }
            }
            Ok(v.to_string())
        }
        Err(e) => Ok(err_json(&e.message())),
    }
}

#[tauri::command]
async fn admin_login_password(
    app: AppHandle,
    login: String,
    password: String,
) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::login_admin(&pool, &login, &password).await {
        Ok(v) => {
            let token = v.get("token").and_then(Value::as_str).unwrap_or("").to_string();
            if token.is_empty() {
                return Ok(err_json("не удалось войти"));
            }
            c.set_token(token);
            c.last_err.clear();
            c.sync_inner().await;
            Ok(json!({"ok": true, "state": serde_json::from_str::<Value>(&c.state_json()).unwrap_or(Value::Null)}).to_string())
        }
        Err(e) => Ok(err_json(&e.message())),
    }
}

#[tauri::command]
async fn admin_login(app: AppHandle, token: String) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    if token.trim().is_empty() {
        c.cfg.token.clear();
        let _ = c.save_config();
        c.last_err = "токен пуст".to_string();
        return Ok(c.state_json());
    }
    c.set_token(token);
    c.sync_inner().await;
    Ok(c.state_json())
}

#[tauri::command]
async fn logout(app: AppHandle) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    c.cfg.token.clear();
    c.last_err.clear();
    let _ = c.save_config();
    Ok(c.state_json())
}

#[tauri::command]
async fn sync(app: AppHandle) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    c.sync_inner().await;
    Ok(c.state_json())
}

#[tauri::command]
async fn mutate(
    app: AppHandle,
    entity: String,
    data: String,
) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    if let Err(e) = c.insert_outbox(&entity, &data) {
        c.last_err = e;
        return Ok(c.state_json());
    }
    if !c.cfg.token.is_empty() {
        c.sync_inner().await;
    }
    Ok(c.state_json())
}

#[tauri::command]
async fn mutate_batch(
    app: AppHandle,
    mutations_json: String,
) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    let list: Vec<Value> = match serde_json::from_str(&mutations_json) {
        Ok(v) => v,
        Err(_) => {
            c.last_err = "некорректные данные мутаций".to_string();
            return Ok(c.state_json());
        }
    };
    for item in &list {
        let entity = item.get("entity").and_then(Value::as_str).unwrap_or("");
        let data = item.get("data").cloned().unwrap_or(Value::Null);
        if entity.is_empty() || data.is_null() {
            continue;
        }
        if let Err(e) = c.insert_outbox(entity, &data.to_string()) {
            c.last_err = e;
            return Ok(c.state_json());
        }
    }
    if !c.cfg.token.is_empty() {
        c.sync_inner().await;
    }
    Ok(c.state_json())
}

#[tauri::command]
async fn history(app: AppHandle) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let c = state.lock().await;
    if c.history.is_empty() {
        Ok(r#"{"ok":true,"orders":[]}"#.to_string())
    } else {
        Ok(c.history.clone())
    }
}

#[tauri::command]
async fn refresh_history(app: AppHandle) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    if c.cfg.token.is_empty() {
        return Ok(err_json("нет доступа"));
    }
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::orders_history(&pool, &c.cfg.token).await {
        Ok(v) => {
            if v.get("ok").and_then(Value::as_bool) != Some(true) {
                return Ok(err_json("некорректный ответ сервера"));
            }
            let orders = v.get("orders").cloned().unwrap_or(json!([]));
            let hist = json!({"ok": true, "orders": orders}).to_string();
            c.history = hist.clone();
            let _ = c.kv_set("history", &hist);
            Ok(hist)
        }
        Err(e) => Ok(err_json(&e.message())),
    }
}

#[tauri::command]
async fn admin_requests(app: AppHandle) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::admin_requests(&pool, &c.cfg.token).await {
        Ok(v) => Ok(v.to_string()),
        Err(e) => Ok(err_json(&e.message())),
    }
}

#[tauri::command]
async fn admin_approve(app: AppHandle, data: String) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    let payload: Value = match serde_json::from_str(&data) {
        Ok(v) => v,
        Err(_) => return Ok(err_json("некорректный json")),
    };
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::admin_approve(&pool, &c.cfg.token, &payload).await {
        Ok(_) => {
            c.sync_inner().await;
            Ok(json!({"ok": true, "state": serde_json::from_str::<Value>(&c.state_json()).unwrap_or(Value::Null)}).to_string())
        }
        Err(e) => Ok(err_json(&e.message())),
    }
}

#[tauri::command]
async fn admin_reject(app: AppHandle, user_id: String) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::admin_reject(&pool, &c.cfg.token, &user_id).await {
        Ok(_) => {
            c.sync_inner().await;
            Ok(json!({"ok": true, "state": serde_json::from_str::<Value>(&c.state_json()).unwrap_or(Value::Null)}).to_string())
        }
        Err(e) => Ok(err_json(&e.message())),
    }
}

#[tauri::command]
async fn route_plan(app: AppHandle, body: String) -> Result<String, String> {
    let state = ensure_client(&app)?;
    use std::sync::Arc;
    use wd_routing::{
        clamp_radius, parse_plan_request, serialize_plan_result, GeoCache, GeoClient, MemoryGeoCache,
        OsrmClient, PlanResult, RoutePlanner, SqliteGeoCache,
    };

    let req = match parse_plan_request(&body) {
        Ok(r) => r,
        Err(_) => return Ok(err_json("некорректный json запроса")),
    };

    let (snapshot, db_path) = {
        let c = state.lock().await;
        (c.snapshot.clone(), c.db_path.clone())
    };
    let Some(snap) = snapshot else {
        return Ok(err_json("нет данных для маршрута — сначала синхронизируйтесь"));
    };
    let roles: Vec<String> = snap
        .get("me")
        .and_then(|m| m.get("roles"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if !roles.iter().any(|r| r == "admin" || r == "dispatcher") {
        return Ok(err_json("нет доступа"));
    }

    let loaded = load_plan_orders(&snap, &req);
    let has_source = !req.remaining.is_empty() || !req.order_ids.is_empty() || !req.date.trim().is_empty();
    if !has_source {
        return Ok(err_json("укажи дату"));
    }
    if loaded.is_empty() && req.remaining.is_empty() {
        let msg = if req.date.trim().is_empty() {
            "Список адресов пуст".to_string()
        } else {
            format!("Нет заказов на {}", req.date.trim())
        };
        let empty = PlanResult {
            ok: true,
            message: msg,
            ..Default::default()
        };
        return Ok(serialize_plan_result(&empty).unwrap_or_else(|e| err_json(&e.to_string())));
    }

    let settings = snap.get("settings").cloned().unwrap_or(Value::Null);
    let setting = |key: &str| -> String {
        settings
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let city = setting("city");
    let service_min = setting("service_min")
        .parse::<i32>()
        .ok()
        .filter(|v| (0..=240).contains(v))
        .unwrap_or(10);
    let group_radius = setting("group_radius")
        .parse::<f64>()
        .map(clamp_radius)
        .unwrap_or(100.0);
    let geo_key = setting("geoapify_key");

    let cache: Arc<dyn GeoCache> = match SqliteGeoCache::open(&db_path) {
        Ok(c) => Arc::new(c),
        Err(_) => Arc::new(MemoryGeoCache::default()),
    };
    let geo = GeoClient::new(Some(cache), &geo_key);
    let router = OsrmClient::new();
    let planner = RoutePlanner::new(Some(geo), Some(router))
        .with_service_min(service_min)
        .with_group_radius(group_radius);

    let mut req = req;
    if req.city.trim().is_empty() {
        req.city = city;
    }
    let input = req.into_plan_input(loaded);
    let result = planner.plan(input).await;
    match serialize_plan_result(&result) {
        Ok(s) => Ok(s),
        Err(e) => Ok(err_json(&e.to_string())),
    }
}

fn load_plan_orders(snapshot: &Value, req: &wd_routing::PlanRequest) -> Vec<wd_routing::PlanOrder> {
    let empty = Vec::new();
    let orders = snapshot.get("orders").and_then(Value::as_array).unwrap_or(&empty);
    let addresses = snapshot.get("addresses").and_then(Value::as_array).unwrap_or(&empty);

    let mut selected: Vec<&Value> = orders
        .iter()
        .filter(|o| {
            if o.get("deleted").and_then(Value::as_bool) == Some(true) {
                return false;
            }
            let status = o.get("status").and_then(Value::as_str).unwrap_or("");
            if status == "cancelled" || status == "canceled" {
                return false;
            }
            if !req.order_ids.is_empty() {
                let id = o.get("id").and_then(Value::as_str).unwrap_or("");
                return req.order_ids.iter().any(|x| x == id);
            }
            let date = o.get("deliveryDate").and_then(Value::as_str).unwrap_or("");
            if date != req.date.trim() {
                return false;
            }
            if status != "new" && status != "assigned" {
                return false;
            }
            let courier = req.courier_id.trim();
            if !courier.is_empty() {
                let oc = o.get("courierId").and_then(Value::as_str).unwrap_or("");
                if !oc.is_empty() && oc != courier {
                    return false;
                }
            }
            true
        })
        .collect();
    selected.sort_by_key(|o| o.get("createdAt").and_then(Value::as_i64).unwrap_or(0));

    selected
        .into_iter()
        .enumerate()
        .map(|(i, o)| {
            let address_id = o.get("addressId").and_then(Value::as_str).unwrap_or("");
            let addr = addresses
                .iter()
                .find(|a| a.get("id").and_then(Value::as_str) == Some(address_id));
            let mut address = o.get("addressText").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if address.is_empty() {
                if let Some(a) = addr {
                    address = a.get("canonical").and_then(Value::as_str).unwrap_or("").trim().to_string();
                }
            }
            let is_org = o.get("isOrg").and_then(Value::as_bool).unwrap_or(false)
                || addr
                    .and_then(|a| a.get("isOrg"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            wd_routing::PlanOrder {
                id: o.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                address,
                qty: o.get("bottles").and_then(Value::as_i64).unwrap_or(0) as i32,
                number: (i + 1).to_string(),
                is_org,
                ..Default::default()
            }
        })
        .collect()
}

#[tauri::command]
async fn audit_log(app: AppHandle) -> Result<String, String> {
    let state = ensure_client(&app)?;
    let mut c = state.lock().await;
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::audit(&pool, &c.cfg.token).await {
        Ok(v) => Ok(v.to_string()),
        Err(_) => Ok(r#"{"ok":false,"audit":[]}"#.to_string()),
    }
}

#[tauri::command]
async fn notify(
    app: AppHandle,
    title: String,
    body: String,
    id: Option<i32>,
) -> Result<Value, String> {
    water_native::notify(app, title, body, id).await
}

#[tauri::command]
async fn notify_order(
    app: AppHandle,
    address: Option<String>,
    bottles: Option<i32>,
    phone: Option<String>,
    note: Option<String>,
    id: Option<i32>,
) -> Result<Value, String> {
    water_native::notify_order(app, address, bottles, phone, note, id).await
}

#[tauri::command]
async fn notify_summary(app: AppHandle, id: Option<i32>) -> Result<Value, String> {
    water_native::notify_summary(app, id).await
}

#[tauri::command]
async fn refresh_widgets(app: AppHandle) -> Result<Value, String> {
    water_native::refresh_widgets(app).await
}

#[tauri::command]
async fn get_widget_summary(app: AppHandle) -> Result<Value, String> {
    water_native::get_widget_summary(app).await
}

#[tauri::command]
async fn get_order_summary(app: AppHandle) -> Result<Value, String> {
    water_native::get_order_summary(app).await
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Value, String> {
    water_native::check_update(app).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn download_install_update(
    app: AppHandle,
    version_name: Option<String>,
    version_code: Option<i32>,
    notes: Option<String>,
    apk_name: Option<String>,
    apk_url: Option<String>,
    size_bytes: Option<i64>,
) -> Result<Value, String> {
    water_native::download_install_update(
        app,
        version_name,
        version_code,
        notes,
        apk_name,
        apk_url,
        size_bytes,
    )
    .await
}

#[tauri::command]
async fn open_install_permission(app: AppHandle) -> Result<Value, String> {
    water_native::open_install_permission(app).await
}

#[tauri::command]
async fn can_install(app: AppHandle) -> Result<Value, String> {
    water_native::can_install(app).await
}

#[tauri::command]
async fn request_native_permissions(app: AppHandle) -> Result<Value, String> {
    water_native::request_native_permissions(app).await
}

#[tauri::command]
async fn get_native_permissions(app: AppHandle) -> Result<Value, String> {
    water_native::get_native_permissions(app).await
}

#[tauri::command]
async fn sync_calls(app: AppHandle, hours: Option<i32>) -> Result<Value, String> {
    water_native::sync_calls(app, hours).await
}

#[tauri::command]
async fn list_calls(app: AppHandle, limit: Option<i32>) -> Result<Value, String> {
    water_native::list_calls(app, limit).await
}

#[tauri::command]
async fn mark_call_processed(app: AppHandle, id: i64) -> Result<Value, String> {
    water_native::mark_call_processed(app, id).await
}

/// Фоновая синхронизация из WorkManager через JNI (без JDBC и дублирования логики).
/// Возвращает: 1 — синхронизировано, 0 — нечего/нет доступа, -1 — ошибка сети/БД.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    data_dir: jni::objects::JString,
) -> jni::sys::jint {
    let dir: String = match env.get_string(&data_dir) {
        Ok(s) => s.into(),
        Err(_) => return -1,
    };
    let path = PathBuf::from(dir);
    let mut client = match Client::new(&path) {
        Ok(c) => c,
        Err(_) => return -1,
    };
    if client.cfg.token.is_empty() || client.resolved_url().is_empty() {
        return 0;
    }
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => return -1,
    };
    if runtime.block_on(client.sync_inner()) {
        1
    } else {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore]
    async fn client_offline_queue_and_sync() {
        let host = std::env::var("WD_DB_HOST").unwrap();
        let password = std::env::var("WD_CLIENT_PASSWORD").unwrap();
        let admin_password = std::env::var("WD_ADMIN_PASSWORD").unwrap();
        let url = format!("postgresql://wd_client:{password}@{host}:5432/waterdelivery?sslmode=prefer");

        let dir = std::env::temp_dir().join(format!("wd-client-test-{}", now_ms()));
        let mut client = Client::new(&dir).expect("client");
        client.cfg.db_url = url.clone();
        client.save_config().expect("save config");

        let pool = client.ensure_pool().await.expect("pool");
        let login = wd_db::login_admin(&pool, "admin", &admin_password).await.expect("login");
        client.set_token(login["token"].as_str().unwrap().to_string());

        let order_id = format!("test-client-order-{}", now_ms());
        let mutation = json!({
            "id": order_id, "addressText": "Тест клиента 1", "district": "Тест",
            "payment": "cash", "deliveryDate": "2026-12-21", "kind": "water",
            "bottles": 1, "priceTotal": 300, "status": "new", "updatedAt": now_ms()
        });
        client.insert_outbox("order", &mutation.to_string()).expect("outbox");
        assert_eq!(client.pending_count(), 1);
        assert!(client.sync_inner().await);
        assert_eq!(client.pending_count(), 0);
        let snap = client.snapshot.as_ref().expect("snapshot");
        assert!(snap["orders"].as_array().unwrap().iter().any(|o| o["id"] == order_id.as_str()));

        // повторное открытие: состояние восстанавливается из локальной SQLite
        let reopened = Client::new(&dir).expect("reopen");
        assert_eq!(reopened.cfg.token, client.cfg.token);
        assert!(reopened.snapshot.is_some());

        let cleanup = json!([{"entity":"order","data":{
            "id": order_id, "status":"new", "deleted": true, "updatedAt": now_ms()
        }}]);
        let res = wd_db::sync(&pool, &client.cfg.token, &cleanup, None).await.expect("cleanup");
        assert_eq!(res["ok"], true, "{res}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(water_native::init());
    #[cfg(not(target_os = "android"))]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());
    builder
        .setup(|app| {
            let shared = ensure_client(app.handle()).map_err(std::io::Error::other)?;
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(500)).await;
                loop {
                    {
                        let mut c = shared.lock().await;
                        if !c.cfg.token.is_empty() {
                            c.sync_inner().await;
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_server,
            request_access,
            poll_access,
            admin_login_password,
            admin_login,
            logout,
            sync,
            mutate,
            mutate_batch,
            history,
            refresh_history,
            admin_requests,
            admin_approve,
            admin_reject,
            route_plan,
            audit_log,
            notify,
            notify_order,
            notify_summary,
            refresh_widgets,
            get_widget_summary,
            get_order_summary,
            check_update,
            download_install_update,
            open_install_permission,
            can_install,
            request_native_permissions,
            get_native_permissions,
            sync_calls,
            list_calls,
            mark_call_processed,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WaterDelivery");
}
