use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::Manager;
use tokio::sync::Mutex;
use wd_db::DbError;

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
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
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
        Connection::open(path).map_err(|e| e.to_string())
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

        match wd_db::sync(&pool, &self.cfg.token, &Value::Array(mutations)).await {
            Ok(resp) => {
                if resp.get("ok").and_then(Value::as_bool) != Some(true) {
                    self.last_err = resp.get("error").and_then(Value::as_str).unwrap_or("ошибка синхронизации").to_string();
                    return false;
                }
                if let Some(snapshot) = resp.get("snapshot") {
                    self.snapshot = Some(snapshot.clone());
                    let _ = self.kv_set("snapshot", &snapshot.to_string());
                }
                if let Ok(conn) = self.conn() {
                    for (id, _, _) in &rows {
                        let _ = conn.execute("DELETE FROM outbox WHERE id = ?1", params![id]);
                    }
                }
                self.last_sync = now_ms();
                let _ = self.kv_set("lastSync", &self.last_sync.to_string());
                self.last_err.clear();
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
}

type Shared = Arc<Mutex<Client>>;

#[tauri::command]
async fn get_state(state: tauri::State<'_, Shared>) -> Result<String, String> {
    Ok(state.lock().await.state_json())
}

#[tauri::command]
async fn set_server(state: tauri::State<'_, Shared>, server_url: String) -> Result<String, String> {
    let mut c = state.lock().await;
    c.cfg.db_url = server_url.trim().trim_end_matches('/').to_string();
    c.pool = None;
    let _ = c.save_config();
    Ok(c.state_json())
}

#[tauri::command]
async fn request_access(
    state: tauri::State<'_, Shared>,
    name: String,
    device: String,
    platform: String,
) -> Result<String, String> {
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
    state: tauri::State<'_, Shared>,
    user_id: String,
    poll_token: String,
) -> Result<String, String> {
    let mut c = state.lock().await;
    let pool = match c.ensure_pool().await {
        Ok(p) => p,
        Err(e) => return Ok(err_json(&e.message())),
    };
    match wd_db::poll_access(&pool, &user_id, &poll_token).await {
        Ok(v) => {
            if v.get("status").and_then(Value::as_str) == Some("approved") {
                if let Some(token) = v.get("token").and_then(Value::as_str) {
                    c.cfg.token = token.to_string();
                    let _ = c.save_config();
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
    state: tauri::State<'_, Shared>,
    login: String,
    password: String,
) -> Result<String, String> {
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
            c.cfg.token = token;
            let _ = c.save_config();
            c.last_err.clear();
            c.sync_inner().await;
            Ok(json!({"ok": true, "state": serde_json::from_str::<Value>(&c.state_json()).unwrap_or(Value::Null)}).to_string())
        }
        Err(e) => Ok(err_json(&e.message())),
    }
}

#[tauri::command]
async fn admin_login(state: tauri::State<'_, Shared>, token: String) -> Result<String, String> {
    let mut c = state.lock().await;
    c.cfg.token = token.trim().to_string();
    let _ = c.save_config();
    if c.cfg.token.is_empty() {
        c.last_err = "токен пуст".to_string();
        return Ok(c.state_json());
    }
    c.sync_inner().await;
    Ok(c.state_json())
}

#[tauri::command]
async fn logout(state: tauri::State<'_, Shared>) -> Result<String, String> {
    let mut c = state.lock().await;
    c.cfg.token.clear();
    c.last_err.clear();
    let _ = c.save_config();
    Ok(c.state_json())
}

#[tauri::command]
async fn sync(state: tauri::State<'_, Shared>) -> Result<String, String> {
    let mut c = state.lock().await;
    c.sync_inner().await;
    Ok(c.state_json())
}

#[tauri::command]
async fn mutate(
    state: tauri::State<'_, Shared>,
    entity: String,
    data: String,
) -> Result<String, String> {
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
    state: tauri::State<'_, Shared>,
    mutations_json: String,
) -> Result<String, String> {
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
async fn history(state: tauri::State<'_, Shared>) -> Result<String, String> {
    let c = state.lock().await;
    if c.history.is_empty() {
        Ok(r#"{"ok":true,"orders":[]}"#.to_string())
    } else {
        Ok(c.history.clone())
    }
}

#[tauri::command]
async fn refresh_history(state: tauri::State<'_, Shared>) -> Result<String, String> {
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
async fn admin_requests(state: tauri::State<'_, Shared>) -> Result<String, String> {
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
async fn admin_approve(state: tauri::State<'_, Shared>, data: String) -> Result<String, String> {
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
async fn admin_reject(state: tauri::State<'_, Shared>, user_id: String) -> Result<String, String> {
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
async fn route_plan(state: tauri::State<'_, Shared>, body: String) -> Result<String, String> {
    let _ = state;
    let _ = body;
    Ok(err_json("построение маршрута ещё не перенесено в новый клиент"))
}

#[tauri::command]
async fn audit_log(state: tauri::State<'_, Shared>) -> Result<String, String> {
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
        client.cfg.token = login["token"].as_str().unwrap().to_string();
        client.save_config().expect("save token");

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
        let res = wd_db::sync(&pool, &client.cfg.token, &cleanup).await.expect("cleanup");
        assert_eq!(res["ok"], true, "{res}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let client = Client::new(&data_dir).map_err(std::io::Error::other)?;
            let shared: Shared = Arc::new(Mutex::new(client));
            app.manage(shared.clone());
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running WaterDelivery");
}
