use crate::cloud::{self, CloudError};
use crate::ops::{self, empty_state, SyncOp};
use crate::store;
use crate::util::*;
use fnv::FnvHasher;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use sqlx::postgres::PgPool;
use std::hash::Hasher;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::AppHandle;

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub db_url: String,
    pub token: String,
    /// Локальная сессия суперадмина без сети (токена нет, работаем по кэшу).
    pub offline_admin: bool,
}

#[derive(Debug, Clone)]
pub struct OutboxOp {
    pub local_id: i64,
    pub op_id: String,
    pub entity: String,
    pub entity_id: String,
    pub data: String,
    pub hlc: i64,
    pub created_at: i64,
}

pub struct Client {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub cfg: Config,
    pub snapshot: Option<Value>,
    pub last_sync: i64,
    pub last_err: String,
    pub pool: Option<(String, PgPool)>,
    pub app: Option<AppHandle>,
    pub routesort: Option<crate::routesort::RouteSort>,
    pub org_key: Option<[u8; 32]>,
    pub worker_sync_seen: String,
}

impl Client {
    pub fn new(data_dir: &Path, app: Option<AppHandle>) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let db_path = data_dir.join("client_state.db");
        store::init_db(&db_path)?;
        let conn = store::open(&db_path)?;
        let mut cfg = Config::default();
        if let Some(raw) = store::kv_get(&conn, "config") {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                cfg.db_url = field_text(&v, "dbUrl");
                cfg.token = field_text(&v, "token");
                cfg.offline_admin = field_bool(&v, "offlineAdmin");
            }
        }
        let snapshot = store::kv_get(&conn, "snapshot")
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .filter(|v| v.is_object());
        let last_sync = store::kv_get(&conn, "lastSync")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let routesort = crate::routesort::RouteSort::new(&data_dir.join("routesort")).ok();
        Ok(Self {
            data_dir: data_dir.to_path_buf(),
            db_path,
            cfg,
            snapshot,
            last_sync,
            last_err: store::kv_get(&conn, "lastError").unwrap_or_default(),
            pool: None,
            app,
            routesort,
            org_key: None,
            worker_sync_seen: store::kv_get(&conn, "workerSyncAt").unwrap_or_default(),
        })
    }

    /// Подхватить результаты фоновой синхронизации, выполненной отдельным клиентом.
    pub fn refresh_from_db(&mut self) {
        let marker = self.kv_get("workerSyncAt").unwrap_or_default();
        if marker.is_empty() || marker == self.worker_sync_seen {
            return;
        }
        self.worker_sync_seen = marker;
        let mut cfg_changed = false;
        if let Some(raw) = self.kv_get("config") {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                let url = field_text(&v, "dbUrl");
                let token = field_text(&v, "token");
                let offline = field_bool(&v, "offlineAdmin");
                if url != self.cfg.db_url {
                    self.cfg.db_url = url;
                    cfg_changed = true;
                }
                self.cfg.token = token;
                self.cfg.offline_admin = offline;
            }
        }
        if cfg_changed {
            self.reset_pool();
        }
        if let Some(raw) = self.kv_get("snapshot") {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if v.is_object() {
                    self.snapshot = Some(v);
                }
            }
        }
        self.last_sync = self
            .kv_get("lastSync")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0);
        self.last_err = self.kv_get("lastError").unwrap_or_default();
    }

    pub fn conn(&self) -> Result<Connection, String> {
        store::open(&self.db_path)
    }

    pub fn kv_get(&self, key: &str) -> Option<String> {
        self.conn().ok().and_then(|c| store::kv_get(&c, key))
    }

    pub fn kv_set(&self, key: &str, value: &str) {
        let _ = store::kv_set_str(&self.db_path, key, value);
    }

    pub fn kv_int(&self, key: &str) -> i64 {
        self.kv_get(key)
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(0)
    }

    pub fn kv_set_int(&self, key: &str, value: i64) {
        self.kv_set(key, &value.to_string());
    }

    pub fn save_config(&self) {
        let cfg = json!({
            "dbUrl": self.cfg.db_url,
            "token": self.cfg.token,
            "offlineAdmin": self.cfg.offline_admin,
        });
        self.kv_set("config", &cfg.to_string());
    }

    pub fn reset_local_business(&mut self) {
        self.snapshot = None;
        store::kv_delete(&self.db_path, &["snapshot", "history", "appliedSeq", "rev"]);
        store::exec(&self.db_path, "DELETE FROM outbox_ops; DELETE FROM local_audit; DELETE FROM call_drafts;");
        let rev = self.call_drafts_rev() + 1;
        self.kv_set_int("callDraftsRev", rev);
    }

    /// Смена токена: при смене пользователя очищаем локальные рабочие данные и очередь.
    pub fn set_token(&mut self, token: &str) {
        let token = token.trim().to_string();
        if self.cfg.token != token {
            self.reset_local_business();
        }
        self.cfg.token = token;
        self.save_config();
    }

    pub fn pending_count(&self) -> i64 {
        self.conn()
            .ok()
            .and_then(|c| c.query_row("SELECT COUNT(*) FROM outbox_ops", [], |r| r.get(0)).ok())
            .unwrap_or(0)
    }

    pub fn load_outbox_ops(&self) -> Result<Vec<OutboxOp>, String> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare("SELECT local_id, op_id, entity, entity_id, data, hlc, created_at FROM outbox_ops ORDER BY local_id LIMIT 500")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(OutboxOp {
                    local_id: r.get(0)?,
                    op_id: r.get(1)?,
                    entity: r.get(2)?,
                    entity_id: r.get(3)?,
                    data: r.get(4)?,
                    hlc: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    /// Материализованный снимок с наложенными несинхронизированными операциями очереди.
    pub fn current_state(&self) -> Value {
        let mut state = match &self.snapshot {
            Some(s) => self.snapshot_with_calls().unwrap_or_else(|| s.clone()),
            None => empty_state(),
        };
        if state.get("me").map(|v| v.is_object()).unwrap_or(false) == false {
            let _ = &mut state;
        }
        let me = state.get("me").cloned().unwrap_or(json!({}));
        let author_id = field_text(&me, "id");
        let author_name = field_text(&me, "name");
        if let Ok(ops) = self.load_outbox_ops() {
            for r in ops {
                if let Ok(data) = serde_json::from_str::<Value>(&r.data) {
                    let op = SyncOp {
                        seq: 0,
                        op_id: r.op_id,
                        entity: r.entity,
                        data,
                        author_id: author_id.clone(),
                        author_name: author_name.clone(),
                        at: r.created_at,
                        hlc: r.hlc,
                    };
                    let _ = ops::apply_op_to_state(&mut state, &op, None);
                }
            }
        }
        state
    }

    pub fn snapshot_with_calls(&self) -> Option<Value> {
        let mut snap = self.snapshot.clone()?;
        let calls = crate::calls::read_calls_cache(&self.db_path);
        if !calls.is_empty() {
            set_field(&mut snap, "calls", Value::Array(calls));
        }
        Some(snap)
    }

    pub fn call_drafts(&self) -> Vec<Value> {
        let mut out = Vec::new();
        let Ok(conn) = self.conn() else { return out };
        let Ok(mut stmt) = conn.prepare("SELECT data FROM call_drafts ORDER BY created_at DESC, id DESC") else { return out };
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
            for raw in rows.flatten() {
                if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                    if v.is_object() {
                        out.push(v);
                    }
                }
            }
        }
        out
    }

    pub fn state(&self) -> Value {
        let snap = match &self.snapshot {
            Some(base) => {
                if self.pending_count() > 0 {
                    Some(self.current_state())
                } else {
                    self.snapshot_with_calls().or_else(|| Some(base.clone()))
                }
            }
            None => None,
        };
        json!({
            "serverUrl": self.cfg.db_url,
            "hasToken": !self.cfg.token.is_empty() || self.cfg.offline_admin,
            "offlineAdmin": self.cfg.offline_admin,
            "snapshot": snap,
            "pendingCount": self.pending_count(),
            "lastSyncAt": self.last_sync,
            "lastError": self.last_err,
            "callDrafts": self.call_drafts(),
            "draftsRev": self.call_drafts_rev(),
        })
    }

    pub fn state_stamp(&self) -> Value {
        let mut h = FnvHasher::default();
        let bytes = self.snapshot.as_ref().map(|s| serde_json::to_vec(s).unwrap_or_default()).unwrap_or_default();
        h.write(&bytes);
        json!({
            "hasToken": !self.cfg.token.is_empty() || self.cfg.offline_admin,
            "pendingCount": self.pending_count(),
            "lastSyncAt": self.last_sync,
            "lastError": self.last_err,
            "snapLen": bytes.len(),
            "snapHash": h.finish(),
            "draftsRev": self.call_drafts_rev(),
        })
    }

    pub fn resolved_url(&self) -> String {
        cloud::resolve_configured_url(&self.cfg.db_url)
    }

    pub fn reset_pool(&mut self) {
        self.pool = None;
    }

    pub async fn ensure_pool(&mut self) -> Result<PgPool, CloudError> {
        let urls = cloud::candidate_urls(&self.cfg.db_url);
        if urls.is_empty() {
            return Err(CloudError::network("не настроено подключение к базе данных"));
        }
        if let Some((_, pool)) = &self.pool {
            return Ok(pool.clone());
        }
        let url = cloud::pick_working_url(&urls).await?;
        let pool = cloud::connect_pool(&url).await?;
        self.kv_set("dbUrlResolved", &url);
        self.pool = Some((url, pool.clone()));
        Ok(pool)
    }

    pub fn handle_sync_error(&mut self, err: &CloudError) -> CloudError {
        let msg = err.message.clone();
        self.last_err = format!("ошибка синхронизации: {}", msg);
        if msg.contains("требуется авторизация") {
            self.cfg.token.clear();
            self.save_config();
            self.org_key = None;
            store::kv_delete(&self.db_path, &["authKey"]);
            self.last_err = "доступ отозван или устарел, войдите заново".into();
        }
        err.clone()
    }

    fn outbox_overlay_me(&self, state: &Value) -> (String, String) {
        let me = state.get("me").cloned().unwrap_or(json!({}));
        (field_text(&me, "id"), field_text(&me, "name"))
    }

    /// Добавляет мутацию в outbox (патч изменённых полей).
    pub fn enqueue_mutation(&mut self, entity: &str, data: &Value) -> Result<(), String> {
        let mut state = self.current_state();
        let conn = self.conn()?;
        self.enqueue_mutation_with(entity, data, &mut state, &conn, now_ms())
    }

    /// Пакетная постановка мутаций: один снимок состояния, одна транзакция SQLite.
    pub fn enqueue_mutations_batch(&mut self, items: &[(String, Value)]) -> Result<(), String> {
        if items.is_empty() {
            return Ok(());
        }
        let mut state = self.current_state();
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let now = now_ms();
        for (entity, data) in items {
            self.enqueue_mutation_with(entity, data, &mut state, &tx, now)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.last_err.clear();
        Ok(())
    }

    fn enqueue_mutation_with(
        &mut self,
        entity: &str,
        data: &Value,
        state: &mut Value,
        conn: &Connection,
        now: i64,
    ) -> Result<(), String> {
        if !data.is_object() {
            return Err("некорректные данные мутации".into());
        }
        let me = state.get("me").cloned().unwrap_or(json!({}));
        let entity_id: String;
        let patch: Value;

        match entity {
            "order" => {
                let id = field_text(data, "id").trim().to_string();
                if id.is_empty() {
                    return Err("нет id заказа".into());
                }
                let orders = state.get("orders").and_then(Value::as_array).cloned().unwrap_or_default();
                let existing_idx = find_entity_index(&orders, &id);
                let existing = existing_idx.map(|i| orders[i].clone());
                if !is_dispatcher_user(&me) && has_role(&me, "courier") {
                    let ok = existing.as_ref().map(|e| field_text(e, "courierId") == field_text(&me, "id")).unwrap_or(false);
                    if !ok {
                        return Err("нет прав на этот заказ".into());
                    }
                }
                let normalized = ops::normalize_order_input(data, &state, &me, existing.as_ref())?;
                let mut p = ops::build_patch(&normalized, existing.as_ref(), &[]);
                // Полный снимок заказа в операции: курьер мог не иметь заказа в своём
                // отфильтрованном снимке и получил бы только частичный патч без адреса.
                if let Some(obj) = p.as_object_mut() {
                    obj.insert("_full".into(), normalized);
                }
                patch = p;
                entity_id = id;
            }
            "address" => {
                let mut out = data.clone();
                remove_field(&mut out, "history");
                let mut id = field_text(&out, "id").trim().to_string();
                if id.is_empty() {
                    id = new_local_id("a");
                    set_field(&mut out, "id", json!(id));
                }
                if field_int(&out, "updatedAt") == 0 {
                    set_field(&mut out, "updatedAt", json!(now));
                }
                for key in ["phones", "aliases"] {
                    if let Some(arr) = out.get(key).and_then(Value::as_array) {
                        let items: Vec<Value> = arr.iter().map(|v| json!(text_of(v))).collect();
                        set_field(&mut out, key, Value::Array(items));
                    }
                }
                let list = state.get("addresses").and_then(Value::as_array).cloned().unwrap_or_default();
                let existing = find_entity_index(&list, &id).map(|i| list[i].clone());
                patch = ops::build_patch(&out, existing.as_ref(), &[]);
                entity_id = id;
            }
            "address_merge" => {
                let from_id = field_text(data, "fromId");
                let to_id = field_text(data, "toId");
                if from_id.is_empty() || to_id.is_empty() || from_id == to_id {
                    return Err("нужны два разных адреса".into());
                }
                let mut out = data.clone();
                if field_int(&out, "updatedAt") == 0 {
                    set_field(&mut out, "updatedAt", json!(now));
                }
                patch = out;
                entity_id = format!("{}->{}", from_id, to_id);
            }
            "district" | "pump" => {
                let (prefix, collection) = if entity == "pump" { ("p", "pumps") } else { ("d", "districts") };
                let mut out = data.clone();
                remove_field(&mut out, "history");
                let mut id = field_text(&out, "id").trim().to_string();
                if id.is_empty() {
                    id = new_local_id(prefix);
                    set_field(&mut out, "id", json!(id));
                }
                if out.get("name").is_some() {
                    let name = field_text(&out, "name").trim().to_string();
                    set_field(&mut out, "name", json!(name));
                }
                if field_int(&out, "updatedAt") == 0 {
                    set_field(&mut out, "updatedAt", json!(now));
                }
                let list = state.get(collection).and_then(Value::as_array).cloned().unwrap_or_default();
                let existing = find_entity_index(&list, &id).map(|i| list[i].clone());
                if field_text(&out, "name").trim().is_empty() && existing.is_none() {
                    return Err("пустое название".into());
                }
                patch = ops::build_patch(&out, existing.as_ref(), &[]);
                entity_id = id;
            }
            "setting" => {
                let key = field_text(data, "key").trim().to_string();
                if key.is_empty() {
                    return Err("пустой ключ".into());
                }
                if (key == "deposit" || key == "pump_price") && !has_role(&me, "admin") {
                    return Err("только администратор".into());
                }
                let value = text_of(field(data, "value"));
                patch = json!({"key": key, "value": value});
                entity_id = key;
            }
            "expense" => {
                let mut out = data.clone();
                let mut id = field_text(&out, "id").trim().to_string();
                if id.is_empty() {
                    id = new_local_id("e");
                    set_field(&mut out, "id", json!(id));
                }
                let list = state.get("expenses").and_then(Value::as_array).cloned().unwrap_or_default();
                let existing = find_entity_index(&list, &id).map(|i| list[i].clone());
                if field_text(&out, "userId").trim().is_empty() {
                    let uid = match &existing {
                        Some(e) => field_text(e, "userId"),
                        None => field_text(&me, "id"),
                    };
                    set_field(&mut out, "userId", json!(uid));
                }
                if field_text(&out, "date").trim().is_empty() && existing.is_none() {
                    set_field(&mut out, "date", json!(business_today()));
                }
                if field_int(&out, "createdAt") == 0 && existing.is_none() {
                    set_field(&mut out, "createdAt", json!(now));
                }
                if field_int(&out, "updatedAt") == 0 {
                    set_field(&mut out, "updatedAt", json!(now));
                }
                patch = ops::build_patch(&out, existing.as_ref(), &["userId"]);
                entity_id = id;
            }
            "deduction" => {
                let mut out = data.clone();
                let mut id = field_text(&out, "id").trim().to_string();
                if id.is_empty() {
                    id = new_local_id("ded");
                    set_field(&mut out, "id", json!(id));
                }
                let list = state.get("deductions").and_then(Value::as_array).cloned().unwrap_or_default();
                let existing = find_entity_index(&list, &id).map(|i| list[i].clone());
                if field_text(&out, "userId").trim().is_empty() {
                    if let Some(e) = &existing {
                        let uid = field_text(e, "userId");
                        set_field(&mut out, "userId", json!(uid));
                    }
                }
                if field_text(&out, "date").trim().is_empty() && existing.is_none() {
                    set_field(&mut out, "date", json!(business_today()));
                }
                if field_int(&out, "createdAt") == 0 && existing.is_none() {
                    set_field(&mut out, "createdAt", json!(now));
                }
                if field_int(&out, "updatedAt") == 0 {
                    set_field(&mut out, "updatedAt", json!(now));
                }
                patch = ops::build_patch(&out, existing.as_ref(), &["userId"]);
                entity_id = id;
            }
            "shift" => {
                let mut out = data.clone();
                let mut user_id = field_text(&out, "userId").trim().to_string();
                if user_id.is_empty() {
                    user_id = field_text(&me, "id");
                    set_field(&mut out, "userId", json!(user_id));
                }
                let mut date = field_text(&out, "date").trim().to_string();
                if date.is_empty() {
                    date = business_today();
                    set_field(&mut out, "date", json!(date));
                }
                if field_int(&out, "updatedAt") == 0 {
                    set_field(&mut out, "updatedAt", json!(now));
                }
                let list = state.get("shifts").and_then(Value::as_array).cloned().unwrap_or_default();
                let existing = find_shift_index(&list, &user_id, &date).map(|i| list[i].clone());
                patch = ops::build_patch(&out, existing.as_ref(), &["userId", "date"]);
                entity_id = format!("{}|{}", user_id, date);
            }
            other => return Err(format!("неизвестная сущность: {}", other)),
        }

        let op_id = new_local_id("op");
        conn.execute(
            "INSERT INTO outbox_ops(op_id, entity, entity_id, data, hlc, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![op_id, entity, entity_id, patch.to_string(), now, now],
        )
        .map_err(|e| e.to_string())?;
        let op = SyncOp {
            seq: 0,
            op_id,
            entity: entity.to_string(),
            data: patch,
            author_id: field_text(&me, "id"),
            author_name: field_text(&me, "name"),
            at: now,
            hlc: now,
        };
        let _ = ops::apply_op_to_state(state, &op, None);
        self.last_err.clear();
        Ok(())
    }

    pub async fn mutate_user(&mut self, entity: &str, data: &Value) {
        if self.cfg.token.is_empty() {
            self.last_err = "нет доступа".into();
            return;
        }
        let is_create = entity == "user_create";
        let orig_password = field_text(data, "password");
        let orig_has_login = data.get("login").is_some();
        let mut data = data.clone();
        let token = self.cfg.token.clone();
        let pool = match self.ensure_pool().await {
            Ok(p) => p,
            Err(e) => {
                self.last_err = e.message;
                return;
            }
        };
        let id = field_text(&data, "id");
        if !is_create {
            if id.is_empty() {
                self.last_err = "не указан сотрудник".into();
                return;
            }
            if bool_of(field(&data, "resetSession")) {
                match cloud::auth_reset_access(&pool, &token, &id).await {
                    Ok(res) => {
                        if res.get("ok").and_then(Value::as_bool) == Some(true) {
                            self.last_err.clear();
                        } else {
                            self.last_err = field_text(&res, "error");
                        }
                    }
                    Err(e) => self.last_err = e.message,
                }
                return;
            }
        }
        // Перед сменой пароля/логина обновляем список сотрудников, чтобы ключ
        // считался от актуального логина (он мог измениться на другом устройстве).
        if !is_create && (!orig_password.is_empty() || orig_has_login) {
            let _ = self.sync_journal().await;
            if self.cfg.token.is_empty() {
                self.last_err = "нет доступа".into();
                return;
            }
        }
        // Подготовка ключа входа (PBKDF2 на клиенте) и шифрованного пароля для vault.
        let old_user = if is_create {
            None
        } else {
            self.snapshot
                .as_ref()
                .and_then(|s| s.get("users"))
                .and_then(Value::as_array)
                .and_then(|arr| arr.iter().find(|u| field_text(u, "id") == id).cloned())
        };
        let old_login = old_user.as_ref().map(|u| field_text(u, "login")).unwrap_or_default();
        let new_login = if orig_has_login {
            field_text(&data, "login").trim().to_lowercase()
        } else {
            old_login.trim().to_lowercase()
        };
        let login_for_key = if new_login.is_empty() { old_login.trim().to_lowercase() } else { new_login.clone() };
        let target_is_admin = if let Some(roles) = data.get("roles").and_then(Value::as_array) {
            roles.iter().any(|r| r.as_str() == Some("admin"))
        } else {
            old_user
                .as_ref()
                .map(|u| {
                    u.get("roles")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().any(|r| r.as_str() == Some("admin")))
                        .unwrap_or(false)
                })
                .unwrap_or(false)
        };
        if !login_for_key.is_empty() {
            let mut plain_for_key = String::new();
            if !orig_password.is_empty() {
                plain_for_key = orig_password.clone();
            } else if !is_create
                && orig_has_login
                && login_for_key != old_login.trim().to_lowercase()
            {
                match self.known_password_for(&id).await {
                    Ok(pw) if !pw.is_empty() => plain_for_key = pw,
                    _ => {
                        self.last_err =
                            "не удалось пересчитать ключ — задайте новый пароль".into();
                        return;
                    }
                }
            }
            if !plain_for_key.is_empty() {
                let key_hex = crate::crypto::key_hex(&login_for_key, &plain_for_key);
                set_field(&mut data, "password", json!(key_hex));
                let vault = match self.fetch_vault().await {
                    Ok(v) => v,
                    Err(e) => {
                        self.last_err = e;
                        return;
                    }
                };
                let org = match self.org_key_from_vault(&vault).await {
                    Ok(k) => k,
                    Err(e) => {
                        self.last_err = e;
                        return;
                    }
                };
                let enc = crate::crypto::encrypt(&org, &plain_for_key);
                set_field(&mut data, "passwordEnc", json!(enc));
                if target_is_admin {
                    let kb = crate::crypto::key_bytes(&login_for_key, &plain_for_key);
                    let wrap = crate::crypto::encrypt(&kb, &crate::crypto::to_hex(&org));
                    set_field(&mut data, "keyWrap", json!(wrap));
                }
                let me_id = self
                    .snapshot
                    .as_ref()
                    .map(|s| field_text(field(s, "me"), "id"))
                    .unwrap_or_default();
                if !is_create && id == me_id {
                    self.kv_set("authKey", &key_hex);
                }
            } else if !is_create && !id.is_empty() && target_is_admin {
                let was_admin = old_user
                    .as_ref()
                    .map(|u| {
                        u.get("roles")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().any(|r| r.as_str() == Some("admin")))
                            .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if !was_admin {
                    if let Ok(pw) = self.known_password_for(&id).await {
                        if !pw.is_empty() {
                            if let Ok(vault) = self.fetch_vault().await {
                                if let Ok(org) = self.org_key_from_vault(&vault).await {
                                    let kb = crate::crypto::key_bytes(&login_for_key, &pw);
                                    let wrap =
                                        crate::crypto::encrypt(&kb, &crate::crypto::to_hex(&org));
                                    set_field(&mut data, "keyWrap", json!(wrap));
                                }
                            }
                        }
                    }
                }
            }
        }
        let raw = if is_create {
            cloud::auth_create_user(&pool, &token, &data).await
        } else {
            cloud::auth_update_user(&pool, &token, &id, &data).await
        };
        let raw = match raw {
            Ok(v) => v,
            Err(e) => {
                self.last_err = e.message;
                return;
            }
        };
        if raw.get("ok").and_then(Value::as_bool) != Some(true) {
            let msg = field_text(&raw, "error");
            self.last_err = if msg.is_empty() { "не удалось сохранить сотрудника".into() } else { msg };
            return;
        }
        self.last_err.clear();
        let Some(user) = raw.get("user").cloned() else { return };
        let uid = field_text(&user, "id");
        if uid == "u-admin" {
            let l = field_text(&user, "login");
            if !orig_password.is_empty() && !l.trim().is_empty() {
                save_admin_verifier(&self.db_path, &l, &orig_password);
            } else if orig_has_login && !l.trim().is_empty() {
                update_admin_verifier_login(&self.db_path, &l);
            }
        }
        let Some(mut state) = self.snapshot.clone() else { return };
        let mut users = state.get("users").and_then(Value::as_array).cloned().unwrap_or_default();
        let idx = find_entity_index(&users, &uid);
        if bool_of(field(&user, "deleted")) {
            if let Some(i) = idx {
                let mut merged = users[i].clone();
                if let Some(obj) = user.as_object() {
                    for (k, v) in obj {
                        set_field(&mut merged, k, v.clone());
                    }
                }
                users[i] = merged;
            }
        } else if let Some(i) = idx {
            users[i] = user.clone();
        } else {
            users.push(user.clone());
        }
        set_field(&mut state, "users", Value::Array(users));
        if field_text(field(&state, "me"), "id") == uid {
            set_field(&mut state, "me", user);
        }
        self.snapshot = Some(state.clone());
        self.kv_set("snapshot", &state.to_string());
    }

    pub fn refresh_history_local(&mut self) -> Value {
        if self.cfg.token.is_empty() {
            return err_json("нет доступа");
        }
        let mut orders: Vec<Value> = self
            .snapshot
            .as_ref()
            .map(|s| {
                s.get("orders")
                    .and_then(Value::as_array)
                    .map(|list| {
                        list.iter()
                            .filter(|o| !bool_of(field(o, "deleted")) && field_text(o, "status") == "delivered")
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        orders.sort_by(|a, b| {
            let da = field_text(a, "deliveryDate");
            let db = field_text(b, "deliveryDate");
            da.cmp(&db).then(field_int(a, "createdAt").cmp(&field_int(b, "createdAt")))
        });
        let res = json!({"ok": true, "orders": orders});
        self.kv_set("history", &res.to_string());
        res
    }

    pub fn history(&self) -> Value {
        self.kv_get("history")
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .unwrap_or_else(|| json!({"ok": true, "orders": []}))
    }

    pub fn audit_log(&self) -> Value {
        let mut list = Vec::new();
        if let Ok(conn) = self.conn() {
            if let Ok(mut stmt) = conn.prepare("SELECT at, user_name, entity, entity_id, action, details FROM local_audit ORDER BY id DESC LIMIT 300") {
                if let Ok(rows) = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                }) {
                    for row in rows.flatten() {
                        list.push(json!({
                            "at": row.0,
                            "userName": row.1,
                            "entity": row.2,
                            "entityId": row.3,
                            "action": row.4,
                            "details": row.5,
                        }));
                    }
                }
            }
        }
        json!({"ok": true, "audit": list})
    }

    pub async fn login(&mut self, login: &str, password: &str) -> Value {
        let key_hex = crate::crypto::key_hex(login, password);
        let pool_res = self.ensure_pool().await;
        let cloud_res: Result<Value, CloudError> = match pool_res {
            Ok(pool) => match cloud::auth_login(&pool, login, &key_hex).await {
                Ok(v) => Ok(v),
                Err(e) if !e.server => Err(e),
                Err(e) => return err_json(&e.message),
            },
            Err(e) => Err(e),
        };
        let res = match cloud_res {
            Ok(v) => v,
            Err(_) => {
                return match self.try_offline_admin_login(login, password) {
                    Ok(()) => {
                        self.last_err =
                            "вход без сети: синхронизация появится после подключения".into();
                        json!({"ok": true, "state": self.state(), "offline": true})
                    }
                    Err(msg) => err_json(&msg),
                };
            }
        };
        let token = field_text(&res, "token");
        if res.get("ok").and_then(Value::as_bool) != Some(true) || token.is_empty() {
            let msg = field_text(&res, "error");
            return err_json(if msg.is_empty() { "не удалось войти" } else { &msg });
        }
        let user = res.get("user").cloned().unwrap_or(json!({}));
        self.kv_set("authKey", &key_hex);
        self.org_key = None;
        let is_super = field_text(&user, "id") == "u-admin";
        if is_super && !password.is_empty() {
            let ver_login = {
                let l = field_text(&user, "login");
                if l.trim().is_empty() { login.trim().to_string() } else { l }
            };
            save_admin_verifier(&self.db_path, &ver_login, password);
        }
        if self.cfg.offline_admin && is_super {
            self.cfg.offline_admin = false;
            self.cfg.token = token.trim().to_string();
            self.save_config();
        } else {
            self.cfg.offline_admin = false;
            self.set_token(&token);
        }
        self.last_err.clear();
        self.sync_journal().await;
        json!({"ok": true, "state": self.state()})
    }

    fn try_offline_admin_login(&mut self, login: &str, password: &str) -> Result<(), String> {
        let offline_err = "нет связи с сервером".to_string();
        let Some(verifier) = read_admin_verifier(&self.db_path) else {
            return Err(offline_err);
        };
        if verifier.login.trim().to_lowercase() != login.trim().to_lowercase() {
            return Err(offline_err);
        }
        if !verify_password(password, &verifier.salt, &verifier.hash, verifier.rounds) {
            return Err("неверный логин или пароль".into());
        }
        let Some(mut snap) = self.snapshot.clone() else {
            return Err(
                "нет сохранённых данных для входа без сети — войдите онлайн хотя бы раз".into(),
            );
        };
        let admin_user = snap
            .get("users")
            .and_then(Value::as_array)
            .and_then(|list| {
                list.iter()
                    .find(|u| field_text(u, "id") == "u-admin" && !bool_of(field(u, "deleted")))
                    .cloned()
            });
        let me = match admin_user {
            Some(u) => u,
            None => {
                let cur = snap.get("me").cloned().unwrap_or(json!({}));
                if field_text(&cur, "id") == "u-admin" {
                    cur
                } else {
                    return Err("нет сохранённых данных администратора".into());
                }
            }
        };
        set_field(&mut snap, "me", me);
        self.snapshot = Some(snap.clone());
        self.kv_set("snapshot", &snap.to_string());
        self.cfg.token.clear();
        self.cfg.offline_admin = true;
        self.save_config();
        Ok(())
    }

    pub async fn logout(&mut self) -> Value {
        let token = self.cfg.token.clone();
        // Снимок и верификатор суперадмина сохраняем: это нужно для входа без сети.
        self.cfg.token.clear();
        self.cfg.offline_admin = false;
        self.save_config();
        self.org_key = None;
        store::kv_delete(&self.db_path, &["authKey"]);
        self.last_err.clear();
        if !token.is_empty() {
            if let Ok(pool) = self.ensure_pool().await {
                let _ = tokio::time::timeout(Duration::from_secs(3), cloud::auth_logout(&pool, &token)).await;
            }
        }
        self.state()
    }

    pub async fn get_user_passwords(&mut self) -> Value {
        let vault = match self.fetch_vault().await {
            Ok(v) => v,
            Err(e) => return err_json(&e),
        };
        let org = match self.org_key_from_vault(&vault).await {
            Ok(k) => k,
            Err(e) => return err_json(&e),
        };
        let mut out = serde_json::Map::new();
        if let Some(pws) = vault.get("passwords").and_then(Value::as_object) {
            for (id, enc) in pws {
                if let Some(blob) = enc.as_str() {
                    if let Some(pt) = crate::crypto::decrypt(&org, blob) {
                        out.insert(id.clone(), json!(pt));
                    }
                }
            }
        }
        json!({"ok": true, "passwords": Value::Object(out)})
    }

    async fn fetch_vault(&mut self) -> Result<Value, String> {
        if self.cfg.token.is_empty() {
            return Err("нет доступа".into());
        }
        let token = self.cfg.token.clone();
        let pool = self.ensure_pool().await.map_err(|e| e.message)?;
        cloud::auth_vault(&pool, &token).await.map_err(|e| e.message)
    }

    fn own_auth_key(&self) -> Result<[u8; 32], String> {
        let hex = self.kv_get("authKey").unwrap_or_default();
        crate::crypto::key_bytes_from_hex(&hex)
            .ok_or_else(|| "войдите в систему заново, чтобы обновить ключ".to_string())
    }

    async fn org_key_from_vault(&mut self, vault: &Value) -> Result<[u8; 32], String> {
        if let Some(k) = self.org_key {
            return Ok(k);
        }
        let me_id = self
            .snapshot
            .as_ref()
            .map(|s| field_text(field(s, "me"), "id"))
            .unwrap_or_default();
        let wrap = vault
            .get("wraps")
            .and_then(|w| w.get(&me_id))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let auth_key = self.own_auth_key()?;
        if wrap.is_empty() {
            let has_passwords = vault
                .get("passwords")
                .and_then(Value::as_object)
                .map(|m| !m.is_empty())
                .unwrap_or(false);
            if has_passwords {
                return Err("ключ администратора не найден — попросите другого администратора задать вам новый пароль".into());
            }
            let org = crate::crypto::gen_key();
            let wrapped = crate::crypto::encrypt(&auth_key, &crate::crypto::to_hex(&org));
            self.save_key_wrap(&me_id, &wrapped).await?;
            self.org_key = Some(org);
            return Ok(org);
        }
        let blob = crate::crypto::decrypt(&auth_key, &wrap)
            .ok_or_else(|| "не удалось расшифровать ключ администратора — войдите заново".to_string())?;
        let org = crate::crypto::key_bytes_from_hex(&blob)
            .ok_or_else(|| "некорректный ключ организации".to_string())?;
        self.org_key = Some(org);
        Ok(org)
    }

    async fn save_key_wrap(&mut self, user_id: &str, wrapped: &str) -> Result<(), String> {
        let token = self.cfg.token.clone();
        if token.is_empty() {
            return Err("нет доступа".into());
        }
        let pool = self.ensure_pool().await.map_err(|e| e.message)?;
        let data = json!({"keyWrap": wrapped});
        let res = cloud::auth_update_user(&pool, &token, user_id, &data)
            .await
            .map_err(|e| e.message)?;
        if res.get("ok").and_then(Value::as_bool) != Some(true) {
            let msg = field_text(&res, "error");
            return Err(if msg.is_empty() { "не удалось сохранить ключ".into() } else { msg });
        }
        Ok(())
    }

    async fn known_password_for(&mut self, id: &str) -> Result<String, String> {
        let vault = self.fetch_vault().await?;
        let org = self.org_key_from_vault(&vault).await?;
        let enc = vault
            .get("passwords")
            .and_then(|p| p.get(id))
            .and_then(Value::as_str)
            .unwrap_or("");
        if enc.is_empty() {
            return Err("пароль не найден".into());
        }
        crate::crypto::decrypt(&org, enc).ok_or_else(|| "не удалось расшифровать пароль".to_string())
    }

    /// Синхронизация журнала операций: push очереди, pull новых операций, снимок.
    pub async fn sync_journal(&mut self) -> bool {
        if self.cfg.token.is_empty() {
            self.last_err = if self.cfg.offline_admin {
                "вход без сети: для синхронизации войдите с интернетом".into()
            } else {
                "нет доступа".into()
            };
            return false;
        }
        self.auto_orders_from_calls();
        let token = self.cfg.token.clone();

        let pending = match self.load_outbox_ops() {
            Ok(p) => p,
            Err(e) => {
                self.last_err = e;
                return false;
            }
        };
        let mut bridge_rows: Vec<(String, String)> = Vec::new();
        let mut rejected_msg = String::new();
        let mut done_op_ids: Vec<String> = Vec::new();
        if !pending.is_empty() {
            let payload: Vec<Value> = pending
                .iter()
                .map(|r| {
                    let data: Value = serde_json::from_str(&r.data).unwrap_or(Value::Null);
                    json!({"opId": r.op_id, "entity": r.entity, "data": data, "hlc": r.hlc, "at": r.created_at})
                })
                .collect();
            let pool = match self.ensure_pool().await {
                Ok(p) => p,
                Err(e) => {
                    self.handle_sync_error(&e);
                    return false;
                }
            };
            let res = match cloud::sync_push(&pool, &token, &Value::Array(payload)).await {
                Ok(v) => v,
                Err(e) => {
                    if !e.server {
                        self.reset_pool();
                    }
                    self.handle_sync_error(&e);
                    return false;
                }
            };
            if res.get("ok").and_then(Value::as_bool) != Some(true) {
                self.last_err = format!("ошибка синхронизации: {}", field_text(&res, "error"));
                return false;
            }
            let mut accepted = std::collections::HashSet::new();
            if let Some(list) = res.get("results").and_then(Value::as_array) {
                for r in list {
                    accepted.insert(field_text(r, "opId"));
                }
            }
            let mut rejected = std::collections::HashSet::new();
            if let Some(list) = res.get("rejected").and_then(Value::as_array) {
                for r in list {
                    let op_id = field_text(r, "opId");
                    if rejected_msg.is_empty() {
                        rejected_msg = format!("{}: {}", op_id, field_text(r, "error"));
                    }
                    rejected.insert(op_id);
                }
            }
            for r in &pending {
                if accepted.contains(&r.op_id) || rejected.contains(&r.op_id) {
                    done_op_ids.push(r.op_id.clone());
                }
            }
            for r in &pending {
                if accepted.contains(&r.op_id) {
                    bridge_rows.push((r.entity.clone(), r.data.clone()));
                }
            }
            if !rejected_msg.is_empty() && !self.cfg.token.is_empty() {
                self.last_err = format!("операция отклонена сервером: {}", rejected_msg);
            }
        }

        // 2. Забираем операции журнала
        let mut applied = self.kv_int("appliedSeq");
        let mut state = self.snapshot.clone().unwrap_or_else(empty_state);
        let mut bootstrap = self.snapshot.is_none();
        if !bootstrap {
            // Старые операции приходили патчами: у курьера могли остаться заказы
            // без адреса. Перечитываем отфильтрованный снимок с полными заказами.
            let corrupt = state
                .get("orders")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter().any(|o| {
                        !bool_of(field(o, "deleted"))
                            && field_text(o, "addressText").trim().is_empty()
                    })
                })
                .unwrap_or(false);
            if corrupt {
                bootstrap = true;
            }
        }
        let mut last_me: Option<Value> = None;
        let mut last_users: Option<Value> = None;
        let mut last_server: i64 = 0;
        let mut last_seq: i64 = 0;
        let mut snapshot_at: i64 = 0;

        loop {
            let pool = match self.ensure_pool().await {
                Ok(p) => p,
                Err(e) => {
                    self.handle_sync_error(&e);
                    return false;
                }
            };
            let res = match cloud::sync_pull(&pool, &token, applied, bootstrap, 500).await {
                Ok(v) => v,
                Err(e) => {
                    if !e.server {
                        self.reset_pool();
                    }
                    self.handle_sync_error(&e);
                    return false;
                }
            };
            if res.get("ok").and_then(Value::as_bool) != Some(true) {
                self.last_err = format!("ошибка синхронизации: {}", field_text(&res, "error"));
                return false;
            }
            if let Some(me) = res.get("me") {
                if !me.is_null() {
                    last_me = Some(me.clone());
                }
            }
            if let Some(users) = res.get("users") {
                if !users.is_null() {
                    last_users = Some(users.clone());
                }
            }
            last_server = field_int(&res, "serverTime");
            last_seq = field_int(&res, "seq");
            snapshot_at = field_int(&res, "snapshotAt");

            if let Some(snap) = res.get("snapshot") {
                if !snap.is_null() {
                    let data = snap.get("data").cloned().unwrap_or(Value::Null);
                    if data.is_object() {
                        state = data;
                        applied = field_int(snap, "seq");
                        bootstrap = false;
                    }
                }
            } else if bootstrap {
                bootstrap = false;
            }
            let ops = res.get("ops").and_then(Value::as_array).cloned().unwrap_or_default();
            if let Ok(conn) = self.conn() {
                for raw in &ops {
                    let op = SyncOp::from_value(raw);
                    match ops::apply_op_to_state(&mut state, &op, Some(&conn)) {
                        Ok(()) => applied = op.seq,
                        Err(e) => self.last_err = format!("ошибка операции {}: {}", op.op_id, e),
                    }
                }
            }
            if ops.len() < 500 {
                break;
            }
            bootstrap = false;
        }

        // 3. Актуальные пользователи и «я»
        if let Some(me) = last_me {
            if me.is_object() {
                set_field(&mut state, "me", me);
            }
        }
        if let Some(users) = last_users {
            if users.is_array() {
                set_field(&mut state, "users", users);
            }
        }
        if last_server > 0 {
            set_field(&mut state, "serverTime", json!(last_server));
        }
        set_field(&mut state, "rev", json!(applied));

        let old_snapshot = self.snapshot.clone();
        self.snapshot = Some(state.clone());
        self.kv_set("snapshot", &state.to_string());
        self.kv_set_int("appliedSeq", applied);
        {
            let me = state.get("me").cloned().unwrap_or(json!({}));
            if is_dispatcher_user(&me) && !bridge_rows.is_empty() {
                crate::bridge::enqueue_bridge_orders(&self.db_path, &bridge_rows);
            }
        }
        // Удаляем отправленные операции только после сохранения нового снимка,
        // чтобы UI между делом не увидел снимок без ещё не применённой правки.
        if !done_op_ids.is_empty() {
            if let Ok(mut conn) = self.conn() {
                if let Ok(tx) = conn.transaction() {
                    for op_id in &done_op_ids {
                        let _ = tx.execute("DELETE FROM outbox_ops WHERE op_id = ?1", params![op_id]);
                    }
                    let _ = tx.commit();
                }
            }
        }
        if self.kv_get("autoCallLastID").map(|s| s.trim().is_empty()).unwrap_or(true) {
            self.auto_orders_from_calls();
        }
        self.kv_set_int("lastSync", last_seq);
        self.last_sync = now_ms();
        self.kv_set("lastSync", &self.last_sync.to_string());

        // 4. Суточный снимок (только полное устройство admin/dispatcher, не Android)
        let me = self.snapshot.as_ref().map(|s| s.get("me").cloned().unwrap_or(json!({}))).unwrap_or(json!({}));
        if is_dispatcher_user(&me) && !cfg!(target_os = "android") {
            let put_at = self.kv_int("snapshotPutAt");
            let effective = snapshot_at.max(put_at);
            if effective == 0 || now_ms() - effective >= 24 * 60 * 60 * 1000 {
                if let Ok(pool) = self.ensure_pool().await {
                    if cloud::sync_snapshot_put(&pool, &token, applied, &state).await.is_ok() {
                        self.kv_set_int("snapshotPutAt", now_ms());
                    }
                }
            }
        }

        if rejected_msg.is_empty() {
            self.last_err.clear();
        } else {
            self.last_err = format!("операция отклонена сервером: {}", rejected_msg);
        }

        crate::native::notify_snapshot_changes(self.app.clone(), old_snapshot.as_ref(), &state).await;
        self.sync_calls().await;
        self.sync_shared_calls(false).await;
        crate::native::refresh_widgets(self.app.clone()).await;
        true
    }

    pub async fn sync(&mut self) -> Value {
        self.sync_journal().await;
        self.state()
    }
}

pub fn field_or_null<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(&Value::Null)
}

#[allow(dead_code)]
pub fn query_one<T: rusqlite::types::FromSql>(conn: &Connection, sql: &str, key: &str) -> Option<T> {
    conn.query_row(sql, params![key], |r| r.get(0)).optional().ok().flatten()
}

// ---------- Вход суперадмина без сети: локальный верификатор пароля ----------

const ADMIN_VERIFIER_KEY: &str = "adminVerifier";

struct AdminVerifier {
    login: String,
    salt: Vec<u8>,
    hash: String,
    rounds: u32,
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    let clean = s.trim();
    if clean.is_empty() || clean.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    for pair in bytes.chunks(2) {
        let part = std::str::from_utf8(pair).ok()?;
        out.push(u8::from_str_radix(part, 16).ok()?);
    }
    Some(out)
}

fn hash_password(password: &str, salt: &[u8], rounds: u32) -> String {
    use sha2::{Digest, Sha256};
    let pw = password.as_bytes();
    let mut h = Sha256::new();
    h.update(salt);
    h.update(pw);
    let mut digest = h.finalize();
    for _ in 1..rounds.max(1) {
        let mut d = Sha256::new();
        d.update(digest);
        d.update(pw);
        d.update(salt);
        digest = d.finalize();
    }
    to_hex(&digest)
}

fn save_admin_verifier(db_path: &Path, login: &str, password: &str) {
    use rand::RngCore;
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    let rounds: u32 = 20_000;
    let hash = hash_password(password, &salt, rounds);
    let v = json!({
        "login": login.trim().to_lowercase(),
        "salt": to_hex(&salt),
        "hash": hash,
        "rounds": rounds,
    });
    let _ = store::kv_set_str(db_path, ADMIN_VERIFIER_KEY, &v.to_string());
}

fn read_admin_verifier(db_path: &Path) -> Option<AdminVerifier> {
    let raw = store::kv_get_str(db_path, ADMIN_VERIFIER_KEY)?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let login = field_text(&v, "login");
    let salt = from_hex(&field_text(&v, "salt"))?;
    let hash = field_text(&v, "hash");
    if login.trim().is_empty() || hash.is_empty() {
        return None;
    }
    let rounds = field_int(&v, "rounds").clamp(1, 2_000_000) as u32;
    Some(AdminVerifier { login, salt, hash, rounds })
}

fn verify_password(password: &str, salt: &[u8], expected: &str, rounds: u32) -> bool {
    let actual = hash_password(password, salt, rounds);
    if actual.len() != expected.len() {
        return false;
    }
    actual
        .bytes()
        .zip(expected.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0
}

fn update_admin_verifier_login(db_path: &Path, login: &str) {
    let Some(mut v) = store::kv_get_str(db_path, ADMIN_VERIFIER_KEY)
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
    else {
        return;
    };
    if let Some(obj) = v.as_object_mut() {
        obj.insert("login".into(), json!(login.trim().to_lowercase()));
        let _ = store::kv_set_str(db_path, ADMIN_VERIFIER_KEY, &v.to_string());
    }
}
