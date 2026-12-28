use crate::client::Client;
use crate::cloud;
use crate::store;
use crate::util::*;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct CallRecord {
    pub id: i64,
    pub phone: String,
    pub name: String,
    pub kind: String,
    pub incoming_at: i64,
    pub processed: bool,
    pub resolved_at: i64,
}

#[derive(Debug, Clone, Default)]
struct DraftRow {
    id: String,
    call_id: i64,
    data: Value,
    created_at: i64,
    updated_at: i64,
    edited: bool,
}

fn table_has_column(conn: &Connection, table: &str, col: &str) -> bool {
    let sql = format!("PRAGMA table_info({})", table);
    let Ok(mut stmt) = conn.prepare(&sql) else { return false };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) else { return false };
    let found = rows.flatten().any(|name| name == col);
    found
}

/// Kotlin-натив пишет журнал звонков в `files/call_records.db`, старые
/// тесты/сборки — в корень каталога данных. Поддерживаем оба пути.
fn calls_db_file(data_dir: &Path) -> Option<std::path::PathBuf> {
    let files_path = data_dir.join("files").join("call_records.db");
    if files_path.exists() {
        return Some(files_path);
    }
    let root_path = data_dir.join("call_records.db");
    if root_path.exists() {
        return Some(root_path);
    }
    None
}

pub fn read_call_records(data_dir: &Path) -> Vec<CallRecord> {
    let Some(path) = calls_db_file(data_dir) else {
        return Vec::new();
    };
    let Ok(conn) = Connection::open(&path) else { return Vec::new() };
    let _ = conn.busy_timeout(Duration::from_secs(2));
    let has_resolved = table_has_column(&conn, "call_records", "resolved_at");
    let sql = if has_resolved {
        "SELECT id, COALESCE(phone,''), COALESCE(name,''), COALESCE(type,''), COALESCE(incoming_at,0), COALESCE(processed,0), COALESCE(resolved_at,0) FROM call_records ORDER BY id"
    } else {
        "SELECT id, COALESCE(phone,''), COALESCE(name,''), COALESCE(type,''), COALESCE(incoming_at,0), COALESCE(processed,0), 0 FROM call_records ORDER BY id"
    };
    let Ok(mut stmt) = conn.prepare(sql) else { return Vec::new() };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok(CallRecord {
            id: r.get(0)?,
            phone: r.get(1)?,
            name: r.get(2)?,
            kind: r.get(3)?,
            incoming_at: r.get(4)?,
            processed: r.get::<_, i64>(5)? != 0,
            resolved_at: r.get(6)?,
        })
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

fn call_record_resolved(c: &CallRecord) -> bool {
    if c.kind.trim() == "missed" {
        c.processed || c.resolved_at > 0
    } else {
        !c.kind.trim().is_empty()
    }
}

pub fn phone_match_key(raw: &str) -> String {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() > 10 {
        digits[digits.len() - 10..].to_string()
    } else {
        digits
    }
}

pub fn read_calls_cache(db_path: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    let Ok(conn) = store::open(db_path) else { return out };
    let Ok(mut stmt) = conn.prepare(
        "SELECT id,user_id,user_name,phone,contact_name,call_type,incoming_at,duration_sec,processed,updated_at,deleted FROM calls_cache ORDER BY incoming_at DESC, id DESC",
    ) else {
        return out;
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok(json!({
            "id": r.get::<_, String>(0)?,
            "userId": r.get::<_, String>(1)?,
            "userName": r.get::<_, String>(2)?,
            "phone": r.get::<_, String>(3)?,
            "name": r.get::<_, String>(4)?,
            "type": r.get::<_, String>(5)?,
            "incomingAt": r.get::<_, i64>(6)?,
            "durationSec": r.get::<_, i64>(7)?,
            "processed": r.get::<_, i64>(8)? != 0,
            "updatedAt": r.get::<_, i64>(9)?,
            "deleted": r.get::<_, i64>(10)? != 0,
        }))
    }) else {
        return out;
    };
    rows.flatten().collect()
}

/// Входящие/исходящие события от Kotlin: таблица call_callbacks(phone, at) в call_records.db.
fn read_call_callbacks(data_dir: &Path) -> Vec<(String, i64)> {
    let Some(path) = calls_db_file(data_dir) else {
        return Vec::new();
    };
    let Ok(conn) = Connection::open(&path) else { return Vec::new() };
    let _ = conn.busy_timeout(Duration::from_secs(2));
    if !table_has_column(&conn, "call_callbacks", "at") {
        return Vec::new();
    }
    let Ok(mut stmt) = conn.prepare("SELECT phone, at FROM call_callbacks ORDER BY at DESC LIMIT 500") else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

fn tariff_order_price(state: &Value, bottles: i64) -> i64 {
    if bottles <= 0 {
        return 0;
    }
    let settings = field(state, "settings");
    let raw = field_text(settings, "tariffs");
    if let Ok(Value::Array(list)) = serde_json::from_str::<Value>(raw.trim()) {
        for t in list {
            let min = float_of(field(&t, "min"));
            let max = float_of(field(&t, "max"));
            let price = float_of(field(&t, "price"));
            if bottles as f64 >= min && (max == 0.0 || bottles as f64 <= max) {
                return (price as i64) * bottles;
            }
        }
    }
    match bottles {
        1 => 300,
        2 => 550,
        _ => 250 * bottles,
    }
}

fn setting_string_list(settings: &Value, key: &str) -> Vec<String> {
    let raw = field_text(settings, key);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Array(list)) => list.iter().map(text_of).collect(),
        _ => Vec::new(),
    }
}

fn call_excluded_by_settings(state: &Value, phone: &str, call_at: i64) -> bool {
    let settings = field(state, "settings");
    if !settings.is_object() {
        return false;
    }
    let pk = phone_match_key(phone);
    if pk.is_empty() {
        return false;
    }
    for entry in setting_string_list(settings, "non_clients") {
        if phone_match_key(&entry) == pk {
            return true;
        }
    }
    let token = format!("{}:{}", pk, call_at);
    setting_string_list(settings, "non_clients_once").iter().any(|e| e.trim() == token)
}

fn active_order_for_phone_day(state: &Value, phone: &str, day: &str) -> bool {
    let pk = phone_match_key(phone);
    if pk.is_empty() {
        return false;
    }
    for o in state.get("orders").and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[]) {
        if bool_of(field(o, "deleted")) {
            continue;
        }
        match field_text(o, "status").as_str() {
            "delivered" | "cancelled" => continue,
            _ => {}
        }
        if field_text(o, "deliveryDate") == day && phone_match_key(&field_text(o, "phone")) == pk {
            return true;
        }
    }
    false
}

fn addr_tokens(s: &str) -> Vec<String> {
    norm_addr_text(s)
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    ',' | '.' | '/' | '\\' | '-' | '–' | '—' | '(' | ')' | ';' | ':' | '"' | '\'' | '«' | '»'
                )
        })
        .filter(|x| !x.is_empty())
        .map(|x| x.to_string())
        .collect()
}

fn token_similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.len() < 4 || bc.len() < 4 {
        return false;
    }
    ac.iter().zip(bc.iter()).take_while(|(x, y)| x == y).count() >= 4
}

/// Сравнение текста (контакта или адреса заказа) с карточкой адреса:
/// точное совпадение с canonical/алиасом, затем аккуратное нечёткое
/// («Куйбышево 43-70» ↔ «Куйбышева 43-70») с обязательным совпадением цифр.
fn text_matches_address_text(addr: &Value, text: &str) -> bool {
    let tnorm = norm_addr_text(text);
    if tnorm.is_empty() {
        return false;
    }
    let mut candidates: Vec<String> = vec![field_text(addr, "canonical")];
    if let Some(ar) = addr.get("aliases").and_then(Value::as_array) {
        for x in ar {
            candidates.push(text_of(x));
        }
    }
    for c in &candidates {
        if norm_addr_text(c) == tnorm {
            return true;
        }
    }
    let lt = addr_tokens(text);
    if lt.len() < 2 || !lt.iter().any(|t| t.chars().any(|c| c.is_ascii_digit())) {
        return false;
    }
    for c in &candidates {
        let ct = addr_tokens(c);
        if ct.is_empty() {
            continue;
        }
        let ok = lt.iter().all(|ltok| {
            let lnum = ltok.chars().any(|c| c.is_ascii_digit());
            ct.iter().any(|ctok| {
                let cnum = ctok.chars().any(|c| c.is_ascii_digit());
                if lnum || cnum {
                    ltok == ctok
                } else {
                    token_similar(ltok, ctok)
                }
            })
        });
        if ok {
            return true;
        }
    }
    false
}

fn find_address_by_label<'a>(state: &'a Value, label: &str) -> Option<&'a Value> {
    let label_norm = norm_addr_text(label);
    if label_norm.is_empty() {
        return None;
    }
    let addr_list = state.get("addresses").and_then(Value::as_array)?.as_slice();
    for a in addr_list {
        if bool_of(field(a, "deleted")) {
            continue;
        }
        if norm_addr_text(&field_text(a, "canonical")) == label_norm {
            return Some(a);
        }
        let aliases = a.get("aliases").and_then(Value::as_array).map(|x| x.as_slice()).unwrap_or(&[]);
        if aliases.iter().any(|al| norm_addr_text(&text_of(al)) == label_norm) {
            return Some(a);
        }
    }
    for a in addr_list {
        if bool_of(field(a, "deleted")) {
            continue;
        }
        if text_matches_address_text(a, label) {
            return Some(a);
        }
    }
    None
}

fn find_address_by_phone<'a>(state: &'a Value, phone: &str) -> Option<&'a Value> {
    let pk = phone_match_key(phone);
    if pk.is_empty() {
        return None;
    }
    let addr_list = state.get("addresses").and_then(Value::as_array)?.as_slice();
    for a in addr_list {
        if bool_of(field(a, "deleted")) {
            continue;
        }
        for p in a.get("phones").and_then(Value::as_array).map(|x| x.as_slice()).unwrap_or(&[]) {
            if phone_match_key(&text_of(p)) == pk {
                return Some(a);
            }
        }
    }
    None
}

fn order_matches_address(o: &Value, addr: &Value) -> bool {
    let aid = field_text(addr, "id");
    if !aid.is_empty() && field_text(o, "addressId") == aid {
        return true;
    }
    let at = field_text(o, "addressText");
    !at.trim().is_empty() && text_matches_address_text(addr, &at)
}

fn latest_order<'a>(orders: &'a [Value], pred: impl Fn(&Value) -> bool) -> Option<&'a Value> {
    let mut best: Option<&Value> = None;
    let mut best_t: i64 = -1;
    for o in orders {
        if bool_of(field(o, "deleted")) || !pred(o) {
            continue;
        }
        let mut t = field_int(o, "updatedAt");
        if t == 0 {
            t = field_int(o, "createdAt");
        }
        if t > best_t {
            best = Some(o);
            best_t = t;
        }
    }
    best
}

fn district_name_by_id(state: &Value, id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    for d in state.get("districts").and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[]) {
        if field_text(d, "id") == id {
            return field_text(d, "name");
        }
    }
    String::new()
}

pub fn build_call_order_data(
    state: &Value,
    me: &Value,
    phone: &str,
    contact_name: &str,
    day: &str,
    call_at: i64,
    now: i64,
) -> Value {
    let phone = phone.trim().to_string();
    let label = contact_name.trim().to_string();
    let pk = phone_match_key(&phone);
    let orders = state.get("orders").and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[]);
    let addr_list = state.get("addresses").and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[]);

    // Приоритет: контакт, если он сам является адресом, важнее номера телефона:
    // один человек может заказывать на разные адреса с одного номера.
    let label_addr = find_address_by_label(state, &label);
    let mut addr: Option<&Value> = label_addr;
    let mut prev: Option<&Value> = None;
    if let Some(a) = label_addr {
        prev = latest_order(orders, |o| order_matches_address(o, a));
    } else {
        let by_phone = if !pk.is_empty() {
            latest_order(orders, |o| phone_match_key(&field_text(o, "phone")) == pk)
        } else {
            None
        };
        if let Some(p) = by_phone {
            prev = Some(p);
            let aid = field_text(p, "addressId");
            if !aid.is_empty() {
                addr = addr_list.iter().find(|a| !bool_of(field(a, "deleted")) && field_text(a, "id") == aid);
            }
            if addr.is_none() {
                addr = find_address_by_label(state, &field_text(p, "addressText"));
            }
            if addr.is_none() && field_text(p, "addressText").trim().is_empty() {
                addr = find_address_by_phone(state, &phone);
            }
        } else {
            addr = find_address_by_phone(state, &phone);
            if let Some(a) = addr {
                prev = latest_order(orders, |o| {
                    order_matches_address(o, a)
                        || (!pk.is_empty() && phone_match_key(&field_text(o, "phone")) == pk)
                });
            }
        }
    }
    let (addr_id, canon, card_district) = match addr {
        Some(a) => (
            field_text(a, "id"),
            field_text(a, "canonical"),
            district_name_by_id(state, &field_text(a, "districtId")),
        ),
        None => (String::new(), String::new(), String::new()),
    };

    let mut data = json!({
        "id": new_local_id("o"),
        "addressId": "",
        "addressText": "",
        "district": "",
        "phone": phone,
        "payment": "cash",
        "paymentDetails": "",
        "deliveryDate": day,
        "kind": "water",
        "bottles": 1,
        "pumpId": "",
        "pumpQty": 0,
        "priceTotal": tariff_order_price(state, 1),
        "pricePerBottle": null,
        "isOrg": false,
        "note": "",
        "deposit": 0.0,
        "depositBottles": 0,
        "courierId": "",
        "routeSeq": 0,
        "status": "new",
        "sentAt": 0,
        "receivedAt": 0,
        "viewedAt": 0,
        "deliveredAt": 0,
        "callAuto": true,
        "callAt": call_at,
        "createdBy": field_text(me, "id"),
        "createdAt": now,
        "updatedAt": now,
        "deleted": false
    });

    if let Some(p) = prev {
        for k in [
            "addressId", "addressText", "district", "payment", "paymentDetails", "kind", "bottles",
            "pumpId", "pumpQty", "priceTotal", "pricePerBottle", "isOrg", "note", "deposit", "depositBottles",
        ] {
            if let Some(v) = p.get(k) {
                set_field(&mut data, k, v.clone());
            }
        }
    } else if let Some(a) = addr {
        let defs = field(a, "defaults");
        if defs.is_object() {
            for k in [
                "payment", "paymentDetails", "kind", "bottles", "pumpId", "pumpQty", "pricePerBottle",
                "isOrg", "note", "depositBottles",
            ] {
                if let Some(v) = defs.get(k) {
                    if !v.is_null() {
                        set_field(&mut data, k, v.clone());
                    }
                }
            }
        } else {
            for k in ["payment", "bottles", "pumpQty", "pricePerBottle", "isOrg", "note", "depositBottles"] {
                if let Some(v) = a.get(k) {
                    if !v.is_null() {
                        set_field(&mut data, k, v.clone());
                    }
                }
            }
        }
    }

    if let Some(_a) = addr {
        set_field(&mut data, "addressId", json!(addr_id));
        set_field(&mut data, "addressText", json!(canon));
        if !card_district.trim().is_empty() {
            set_field(&mut data, "district", json!(card_district));
        } else if field_text(&data, "district").is_empty() {
            set_field(&mut data, "district", json!(card_district));
        }
        if field_text(&data, "addressText").is_empty() {
            set_field(&mut data, "addressText", json!(label));
        }
    } else if prev.is_some() {
        // адрес/район уже скопированы из прошлого заказа
    } else if !label.is_empty() {
        set_field(&mut data, "addressText", json!(label));
    } else {
        set_field(&mut data, "addressText", json!(phone));
    }

    let mut bottles = field_int(&data, "bottles");
    if bottles < 0 {
        bottles = 0;
    }
    set_field(&mut data, "bottles", json!(bottles));
    if prev.is_none() || data.get("priceTotal").map(|v| v.is_null()).unwrap_or(true) {
        set_field(&mut data, "priceTotal", json!(tariff_order_price(state, bottles)));
    }
    set_field(&mut data, "phone", json!(phone));
    set_field(&mut data, "courierId", json!(""));
    set_field(&mut data, "routeSeq", json!(0));
    set_field(&mut data, "status", json!("new"));
    set_field(&mut data, "deleted", json!(false));
    set_field(&mut data, "deliveryDate", json!(day));
    set_field(&mut data, "createdBy", json!(field_text(me, "id")));
    set_field(&mut data, "createdAt", json!(now));
    set_field(&mut data, "updatedAt", json!(now));
    data
}

impl Client {
    pub fn call_drafts_rev(&self) -> i64 {
        self.kv_int("callDraftsRev")
    }

    fn bump_drafts_rev(&self) {
        let rev = self.call_drafts_rev() + 1;
        self.kv_set_int("callDraftsRev", rev);
    }

    fn load_draft_rows(&self) -> Vec<DraftRow> {
        let mut out = Vec::new();
        let Ok(conn) = self.conn() else { return out };
        let Ok(mut stmt) = conn.prepare("SELECT id, call_id, data, created_at, updated_at, edited FROM call_drafts ORDER BY created_at DESC, id DESC") else {
            return out;
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
            ))
        }) else {
            return out;
        };
        for row in rows.flatten() {
            if let Ok(data) = serde_json::from_str::<Value>(&row.2) {
                if data.is_object() {
                    out.push(DraftRow {
                        id: row.0,
                        call_id: row.1,
                        data,
                        created_at: row.3,
                        updated_at: row.4,
                        edited: row.5 != 0,
                    });
                }
            }
        }
        out
    }

    fn insert_call_draft(&mut self, mut data: Value, call_id: i64) -> bool {
        let id = field_text(&data, "id").trim().to_string();
        if id.is_empty() {
            return false;
        }
        let now = now_ms();
        set_field(&mut data, "createdAt", json!(now));
        set_field(&mut data, "updatedAt", json!(now));
        let Ok(conn) = self.conn() else { return false };
        let res = conn.execute(
            "INSERT OR IGNORE INTO call_drafts(id, call_id, phone, day, data, created_at, updated_at, edited) VALUES (?1,?2,?3,?4,?5,?6,?6,0)",
            params![id, call_id, field_text(&data, "phone").trim(), field_text(&data, "deliveryDate").trim(), data.to_string(), now],
        );
        let changed = res.map(|n| n > 0).unwrap_or(false);
        if changed {
            self.bump_drafts_rev();
        }
        changed
    }

    fn save_call_draft_data(&self, id: &str, data: &Value, edited: bool) -> bool {
        let Ok(conn) = self.conn() else { return false };
        let res = conn.execute(
            "UPDATE call_drafts SET data = ?1, updated_at = ?2, edited = ?3 WHERE id = ?4",
            params![data.to_string(), now_ms(), if edited { 1 } else { 0 }, id],
        );
        if res.is_ok() {
            self.bump_drafts_rev();
            true
        } else {
            false
        }
    }

    fn call_draft_exists(&self, phone: &str, day: &str) -> bool {
        let Ok(conn) = self.conn() else { return false };
        conn.query_row("SELECT 1 FROM call_drafts WHERE phone = ?1 AND day = ?2 LIMIT 1", params![phone, day], |_| Ok(()))
            .is_ok()
    }

    fn call_done(&self, call_id: i64) -> bool {
        let Ok(conn) = self.conn() else { return false };
        conn.query_row("SELECT 1 FROM auto_call_done WHERE call_id = ?1", params![call_id], |_| Ok(())).is_ok()
    }

    /// Создаёт черновики заказов из новых входящих звонков Android (call_records.db).
    pub fn auto_orders_from_calls(&mut self) {
        if self.cfg.token.is_empty() || self.snapshot.is_none() {
            return;
        }
        let calls = read_call_records(&self.data_dir);
        if calls.is_empty() {
            return;
        }
        let max_id = calls.last().map(|c| c.id).unwrap_or(0);
        let raw_last = self.kv_get("autoCallLastID").unwrap_or_default();
        if raw_last.trim().is_empty() {
            self.kv_set_int("autoCallLastID", max_id);
            return;
        }
        let last_id: i64 = raw_last.trim().parse().unwrap_or(0);
        let mut state = self.current_state();
        let me = state.get("me").cloned().unwrap_or(json!({}));
        if !me.is_object() || !is_dispatcher_user(&me) {
            if last_id < max_id {
                self.kv_set_int("autoCallLastID", max_id);
            }
            return;
        }
        self.refresh_draft_labels(&mut state, &me, &calls);
        if last_id >= max_id {
            return;
        }
        let oldest = now_ms() - 7 * 24 * 60 * 60 * 1000;
        for c in &calls {
            if c.id <= last_id || self.call_done(c.id) {
                continue;
            }
            if !call_record_resolved(c) {
                continue;
            }
            let inserted = {
                let Ok(conn) = self.conn() else { continue };
                conn.execute("INSERT OR IGNORE INTO auto_call_done(call_id) VALUES (?1)", params![c.id]).map(|n| n > 0).unwrap_or(false)
            };
            if !inserted {
                continue;
            }
            let phone = c.phone.trim().to_string();
            if phone.is_empty() || c.incoming_at < oldest {
                continue;
            }
            let call_at = if c.incoming_at > 0 { c.incoming_at } else { now_ms() };
            let call_day = ms_to_moscow_date(call_at);
            if call_excluded_by_settings(&state, &phone, call_at) {
                continue;
            }
            let day = normalize_delivery_date(&call_day, &state);
            if self.call_draft_exists(&phone, &day) || active_order_for_phone_day(&state, &phone, &day) {
                continue;
            }
            let data = build_call_order_data(&state, &me, &phone, &c.name, &day, call_at, now_ms());
            if self.insert_call_draft(data, c.id) {
                state = self.current_state();
            }
        }
    }

    fn refresh_draft_labels(&mut self, state: &mut Value, me: &Value, calls: &[CallRecord]) {
        let drafts = self.load_draft_rows();
        let call_by_id: HashMap<i64, &CallRecord> = calls.iter().map(|c| (c.id, c)).collect();
        for d in drafts {
            if d.call_id <= 0 || d.edited {
                continue;
            }
            let Some(c) = call_by_id.get(&d.call_id) else { continue };
            if c.name.trim().is_empty() {
                continue;
            }
            let day = field_text(&d.data, "deliveryDate");
            let mut prepared = build_call_order_data(state, me, c.phone.trim(), &c.name, &day, c.incoming_at, d.created_at);
            set_field(&mut prepared, "id", json!(d.id));
            set_field(&mut prepared, "createdAt", json!(d.created_at));
            set_field(&mut prepared, "updatedAt", json!(d.created_at));
            set_field(&mut prepared, "deliveryDate", json!(day));
            let mut changed = false;
            if let Some(obj) = prepared.as_object() {
                for (k, v) in obj {
                    if k == "id" || k == "createdAt" || k == "updatedAt" {
                        continue;
                    }
                    let old = d.data.get(k).unwrap_or(&Value::Null);
                    if !json_eq(old, v) {
                        changed = true;
                        break;
                    }
                }
            }
            if !changed {
                continue;
            }
            if self.save_call_draft_data(&d.id, &prepared, false) {
                // пересчитываем состояние с учётом изменений (на черновики оно не влияет напрямую)
                let _ = state;
            }
        }
    }

    fn draft_data(&self, id: &str) -> Result<Value, String> {
        let conn = self.conn()?;
        let raw: String = conn
            .query_row("SELECT data FROM call_drafts WHERE id = ?1", params![id], |r| r.get(0))
            .map_err(|_| "черновик не найден".to_string())?;
        let data: Value = serde_json::from_str(&raw).map_err(|_| "черновик не найден".to_string())?;
        if !data.is_object() {
            return Err("черновик не найден".into());
        }
        Ok(data)
    }

    fn send_call_draft_inner(&mut self, id: &str) -> Result<(), String> {
        let id = id.trim();
        let mut data = self.draft_data(id)?;
        let state = self.current_state();
        let me = state.get("me").cloned().unwrap_or(json!({}));
        let now = now_ms();
        let today = normalize_delivery_date(&business_today(), &state);
        let d = field_text(&data, "deliveryDate").trim().to_string();
        if d.is_empty() || d.as_str() < today.as_str() {
            set_field(&mut data, "deliveryDate", json!(today));
        }
        if field_text(&data, "addressText").trim().is_empty() {
            return Err("укажите адрес".into());
        }
        let status = if field_text(&data, "courierId").trim().is_empty() { "new" } else { "assigned" };
        set_field(&mut data, "status", json!(status));
        set_field(&mut data, "routeSeq", json!(0));
        set_field(&mut data, "deleted", json!(false));
        set_field(&mut data, "createdBy", json!(field_text(&me, "id")));
        set_field(&mut data, "createdAt", json!(now));
        set_field(&mut data, "updatedAt", json!(now));
        remove_field(&mut data, "copyOf");
        self.enqueue_mutation("order", &data)?;
        if let Ok(conn) = self.conn() {
            if conn.execute("DELETE FROM call_drafts WHERE id = ?1", params![id]).is_ok() {
                self.bump_drafts_rev();
            }
        }
        Ok(())
    }

    fn call_draft_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        let Ok(conn) = self.conn() else { return ids };
        if let Ok(mut stmt) = conn.prepare("SELECT id FROM call_drafts ORDER BY created_at ASC, id ASC") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                ids = rows.flatten().collect();
            }
        }
        ids
    }

    pub async fn send_call_draft(&mut self, id: &str) -> Value {
        if let Err(e) = self.send_call_draft_inner(id) {
            self.last_err = format!("черновик: {}", e);
        }
        if !self.cfg.token.is_empty() {
            self.sync_journal().await;
        }
        self.state()
    }

    pub async fn send_all_call_drafts(&mut self) -> Value {
        let mut last_err: Option<String> = None;
        for id in self.call_draft_ids() {
            if let Err(e) = self.send_call_draft_inner(&id) {
                last_err = Some(e);
            }
        }
        if let Some(e) = last_err {
            self.last_err = format!("черновик: {}", e);
        }
        if !self.cfg.token.is_empty() {
            self.sync_journal().await;
        }
        self.state()
    }

    pub fn update_call_draft(&mut self, data: &Value) -> Value {
        if !data.is_object() {
            self.last_err = "некорректные данные черновика".into();
            return self.state();
        }
        let id = field_text(data, "id").trim().to_string();
        let cur = match self.draft_data(&id) {
            Ok(d) => d,
            Err(e) => {
                self.last_err = format!("черновик: {}", e);
                return self.state();
            }
        };
        let mut merged = cur.clone();
        if let Some(obj) = data.as_object() {
            for (k, v) in obj {
                set_field(&mut merged, k, v.clone());
            }
        }
        set_field(&mut merged, "id", json!(id));
        set_field(&mut merged, "status", json!("new"));
        set_field(&mut merged, "deleted", json!(false));
        let created_at = cur.get("createdAt").cloned().unwrap_or(json!(0));
        set_field(&mut merged, "createdAt", created_at);
        set_field(&mut merged, "updatedAt", json!(now_ms()));
        if !self.save_call_draft_data(&id, &merged, true) {
            self.last_err = "черновик: не удалось сохранить".into();
        }
        self.state()
    }

    pub fn copy_call_draft(&mut self, id: &str) -> Value {
        let src_id = id.trim();
        let src = match self.draft_data(src_id) {
            Ok(d) => d,
            Err(e) => {
                self.last_err = format!("черновик: {}", e);
                return self.state();
            }
        };
        let now = now_ms();
        let mut dst = src.clone();
        set_field(&mut dst, "id", json!(new_local_id("o")));
        set_field(&mut dst, "createdAt", json!(now));
        set_field(&mut dst, "updatedAt", json!(now));
        set_field(&mut dst, "copyOf", json!(src_id));
        set_field(&mut dst, "status", json!("new"));
        set_field(&mut dst, "deleted", json!(false));
        set_field(&mut dst, "courierId", json!(""));
        set_field(&mut dst, "routeSeq", json!(0));
        let inserted = self.conn().ok().and_then(|conn| {
            conn.execute(
                "INSERT INTO call_drafts(id, call_id, phone, day, data, created_at, updated_at, edited) VALUES (?1, 0, ?2, ?3, ?4, ?5, ?5, 0)",
                params![field_text(&dst, "id"), field_text(&src, "phone").trim(), field_text(&src, "deliveryDate").trim(), dst.to_string(), now],
            ).ok()
        });
        if inserted.is_some() {
            self.bump_drafts_rev();
        } else {
            self.last_err = "черновик: не удалось скопировать".into();
        }
        self.state()
    }

    pub fn delete_call_draft(&mut self, id: &str) -> Value {
        if let Ok(conn) = self.conn() {
            if let Ok(n) = conn.execute("DELETE FROM call_drafts WHERE id = ?1", params![id.trim()]) {
                if n > 0 {
                    self.bump_drafts_rev();
                }
            }
        }
        self.state()
    }
}

#[derive(Debug, Clone, Default)]
struct CallSyncState {
    db_at: i64,
    hist_at: i64,
    name: String,
    db_sig: String,
    hist_sig: String,
}

#[derive(Debug, Clone, Default)]
struct LocalCall {
    local_id: i64,
    id: String,
    phone: String,
    name: String,
    kind: String,
    incoming_at: i64,
    duration_sec: i64,
    processed: bool,
}

fn call_sync_sig(c: &LocalCall) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        c.kind.trim(),
        c.duration_sec,
        c.processed,
        c.name.trim(),
        c.phone.trim()
    )
}

/// Через сколько миллисекунд необработанный пропущенный звонок становится
/// виден всем диспетчерам (настройка `missed_callback_min`, по умолчанию 10 мин).
fn missed_share_delay_ms(state: &Value) -> i64 {
    let raw = field_text(field(state, "settings"), "missed_callback_min");
    let mins = raw.trim().replace(',', ".").parse::<f64>().unwrap_or(10.0);
    (mins.clamp(0.0, 48.0 * 60.0) * 60_000.0) as i64
}

fn call_shareable(c: &LocalCall, delay_ms: i64, now: i64) -> bool {
    if c.kind.trim() != "missed" || c.processed {
        return true;
    }
    now.saturating_sub(c.incoming_at) >= delay_ms
}

fn call_history_comment(c: &LocalCall) -> String {
    let mut kind = match c.kind.as_str() {
        "answered" => "Звонок: отвечен".to_string(),
        "missed" => "Звонок: пропущен".to_string(),
        other => {
            if other.trim().is_empty() {
                "Звонок".to_string()
            } else {
                format!("Звонок: {}", other)
            }
        }
    };
    if c.duration_sec > 0 {
        kind.push_str(&format!(" · {} с", c.duration_sec));
    }
    if c.processed {
        if c.kind.trim() == "missed" {
            kind.push_str(" · заказ принят");
        } else {
            kind.push_str(" · обработан");
        }
    }
    kind
}

fn read_local_calls(data_dir: &Path) -> Vec<LocalCall> {
    let Some(path) = calls_db_file(data_dir) else {
        return Vec::new();
    };
    let Ok(conn) = Connection::open(&path) else { return Vec::new() };
    let _ = conn.busy_timeout(Duration::from_secs(2));
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, COALESCE(phone,''), COALESCE(name,''), COALESCE(type,''), incoming_at, COALESCE(duration_sec,0), COALESCE(processed,0) FROM call_records ORDER BY incoming_at DESC, id DESC LIMIT 2000",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok(LocalCall {
            local_id: r.get(0)?,
            phone: r.get(1)?,
            name: r.get(2)?,
            kind: r.get(3)?,
            incoming_at: r.get(4)?,
            duration_sec: r.get(5)?,
            processed: r.get::<_, i64>(6)? != 0,
            id: String::new(),
        })
    }) else {
        return Vec::new();
    };
    rows.flatten().collect()
}

impl Client {
    // ---------- Google-мост: история звонков ----------
    async fn bridge_calls_history(&self, url: &str, operator: &str, items: &[Value]) -> HashSet<String> {
        let mut accepted = HashSet::new();
        if url.is_empty() || items.is_empty() {
            return accepted;
        }
        let client = match reqwest::Client::builder().timeout(Duration::from_secs(12)).build() {
            Ok(c) => c,
            Err(_) => return accepted,
        };
        let body = json!({"action": "sync", "operator": operator, "push": items});
        match client.post(url).json(&body).send().await {
            Ok(resp) => {
                let status = resp.status();
                match resp.json::<Value>().await {
                    Ok(result) => {
                        if result.get("ok").and_then(Value::as_bool) == Some(true) {
                            if let Some(list) = result.get("accepted").and_then(Value::as_array) {
                                for id in list {
                                    let s = text_of(id);
                                    if !s.is_empty() {
                                        accepted.insert(s);
                                    }
                                }
                            }
                        } else {
                            log::warn!("call sheet bridge: {}", field_text(&result, "error"));
                        }
                    }
                    Err(_) => log::warn!("call sheet bridge: HTTP {}", status),
                }
            }
            Err(e) => log::warn!("call sheet bridge: {}", e),
        }
        accepted
    }

    fn load_synced_calls(&self) -> HashMap<String, CallSyncState> {
        let mut out = HashMap::new();
        let Ok(conn) = self.conn() else { return out };
        let Ok(mut stmt) = conn.prepare("SELECT id, db_synced_at, history_synced_at, name, db_sig, hist_sig FROM synced_calls") else {
            return out;
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                CallSyncState {
                    db_at: r.get(1)?,
                    hist_at: r.get(2)?,
                    name: r.get(3)?,
                    db_sig: r.get(4)?,
                    hist_sig: r.get(5)?,
                },
            ))
        }) else {
            return out;
        };
        for (id, st) in rows.flatten() {
            out.insert(id, st);
        }
        out
    }

    fn save_call_states(&self, changed: &HashMap<String, CallSyncState>) {
        let Ok(conn) = self.conn() else { return };
        for (id, st) in changed {
            let _ = conn.execute(
                "INSERT INTO synced_calls(id, db_synced_at, history_synced_at, name, db_sig, hist_sig) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(id) DO UPDATE SET db_synced_at = excluded.db_synced_at, history_synced_at = excluded.history_synced_at, name = excluded.name, db_sig = excluded.db_sig, hist_sig = excluded.hist_sig",
                params![id, st.db_at, st.hist_at, st.name, st.db_sig, st.hist_sig],
            );
        }
    }

    /// Отправляет новые/изменённые звонки в облачную БД и Google Таблицу.
    pub async fn sync_calls(&mut self) {
        let mut calls = read_local_calls(&self.data_dir);
        if calls.is_empty() {
            return;
        }
        let me = self.snapshot.as_ref().map(|s| s.get("me").cloned().unwrap_or(json!({}))).unwrap_or(json!({}));
        let mut operator_id = field_text(&me, "id");
        let mut operator_name = field_text(&me, "name");
        if operator_id.is_empty() {
            operator_id = "device".into();
        }
        if operator_name.is_empty() {
            operator_name = operator_id.clone();
        }
        for c in calls.iter_mut() {
            c.id = format!("{}:{}:{}", operator_id, c.local_id, c.incoming_at);
        }
        let states = self.load_synced_calls();
        let mut changed: HashMap<String, CallSyncState> = HashMap::new();
        let mut pending_db: Vec<LocalCall> = Vec::new();
        let mut pending_hist: Vec<LocalCall> = Vec::new();
        let now = now_ms();
        let share_delay = missed_share_delay_ms(&self.current_state());
        for c in &calls {
            if !call_shareable(c, share_delay, now) {
                continue;
            }
            let st = changed.get(&c.id).or_else(|| states.get(&c.id)).cloned().unwrap_or_default();
            let sig = call_sync_sig(c);
            if st.db_at == 0 || st.db_sig != sig {
                pending_db.push(c.clone());
            }
            if !c.phone.trim().is_empty() && (st.hist_at == 0 || st.hist_sig != sig) {
                pending_hist.push(c.clone());
            }
        }
        pending_db.truncate(100);
        pending_hist.truncate(100);
        if !pending_db.is_empty() {
            let payload: Vec<Value> = pending_db
                .iter()
                .map(|c| {
                    json!({
                        "id": c.id,
                        "phone": c.phone,
                        "name": c.name,
                        "type": c.kind,
                        "incomingAt": c.incoming_at,
                        "durationSec": c.duration_sec,
                        "processed": c.processed,
                    })
                })
                .collect();
            if let Ok(pool) = self.ensure_pool().await {
                if let Ok(res) = cloud::sync_calls(&pool, &self.cfg.token, &Value::Array(payload)).await {
                    if res.get("ok").and_then(Value::as_bool) == Some(true) {
                        for c in &pending_db {
                            let mut st = changed.get(&c.id).cloned().unwrap_or_else(|| states.get(&c.id).cloned().unwrap_or_default());
                            st.db_at = now;
                            st.name = c.name.trim().to_string();
                            st.db_sig = call_sync_sig(c);
                            changed.insert(c.id.clone(), st);
                        }
                    }
                }
            }
        }
        if !pending_hist.is_empty() {
            let url = self
                .snapshot
                .as_ref()
                .map(|s| field_text(field(s, "settings"), "bridge_url").trim().to_string())
                .unwrap_or_default();
            if !url.is_empty() {
                let items: Vec<Value> = pending_hist
                    .iter()
                    .map(|c| {
                        json!({
                            "id": c.id,
                            "phone": c.phone.trim(),
                            "address": c.name.trim(),
                            "district": "",
                            "bottles": "",
                            "comment": call_history_comment(c),
                            "processedAt": c.incoming_at,
                        })
                    })
                    .collect();
                let accepted = self.bridge_calls_history(&url, &operator_name, &items).await;
                for c in &pending_hist {
                    if !accepted.contains(&c.id) {
                        continue;
                    }
                    let mut st = changed.get(&c.id).cloned().unwrap_or_else(|| states.get(&c.id).cloned().unwrap_or_default());
                    st.hist_at = now;
                    st.name = c.name.trim().to_string();
                    st.hist_sig = call_sync_sig(c);
                    changed.insert(c.id.clone(), st);
                }
            }
        }
        if !changed.is_empty() {
            self.save_call_states(&changed);
        }
    }

    /// Догружает в calls_cache новые/изменённые звонки других устройств (api.calls_since).
    pub async fn sync_shared_calls(&mut self, force: bool) {
        if self.cfg.token.is_empty() {
            return;
        }
        let me_id = self.snapshot.as_ref().map(|s| field_text(field(s, "me"), "id")).unwrap_or_default();
        if me_id.is_empty() {
            return;
        }
        let fetch_now = now_ms();
        let force_fetch = force || fetch_now - self.kv_int("calls_shared_fetch_at") >= 20 * 1000;
        if !force_fetch {
            if !read_call_callbacks(&self.data_dir).is_empty() {
                if let Ok(pool) = self.ensure_pool().await {
                    self.resolve_shared_by_callbacks(&pool).await;
                }
            }
            return;
        }
        self.kv_set_int("calls_shared_fetch_at", fetch_now);
        let last = self.kv_int("calls_shared_since");
        let pool = match self.ensure_pool().await {
            Ok(p) => p,
            Err(_) => return,
        };
        let res = match cloud::calls_since(&pool, &self.cfg.token, last).await {
            Ok(v) => v,
            Err(_) => return,
        };
        if res.get("ok").and_then(Value::as_bool) != Some(true) {
            return;
        }
        let calls = res.get("calls").and_then(Value::as_array).cloned().unwrap_or_default();
        if calls.is_empty() {
            return;
        }
        let mut max_updated = last;
        if let Ok(conn) = self.conn() {
            for c in &calls {
                let processed = if field_bool(c, "processed") { 1 } else { 0 };
                let deleted = if field_bool(c, "deleted") { 1 } else { 0 };
                let _ = conn.execute(
                    "INSERT INTO calls_cache(id,user_id,user_name,phone,contact_name,call_type,incoming_at,duration_sec,processed,updated_at,deleted) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(id) DO UPDATE SET user_id=excluded.user_id, user_name=excluded.user_name, phone=excluded.phone, contact_name=excluded.contact_name, call_type=excluded.call_type, incoming_at=excluded.incoming_at, duration_sec=excluded.duration_sec, processed=excluded.processed, updated_at=excluded.updated_at, deleted=excluded.deleted",
                    params![
                        field_text(c, "id"),
                        field_text(c, "userId"),
                        field_text(c, "userName"),
                        field_text(c, "phone"),
                        field_text(c, "name"),
                        field_text(c, "type"),
                        field_int(c, "incomingAt"),
                        field_int(c, "durationSec"),
                        processed,
                        field_int(c, "updatedAt"),
                        deleted,
                    ],
                );
                let u = field_int(c, "updatedAt");
                if u > max_updated {
                    max_updated = u;
                }
            }
        }
        if max_updated > last {
            self.kv_set_int("calls_shared_since", max_updated);
        }
        self.resolve_shared_by_callbacks(&pool).await;
    }

    /// Если на этом телефоне был исходящий звонок (перезвон) на номер
    /// «висящего» общего пропущенного — закрываем его в облаке, чтобы он
    /// исчез у всех диспетчеров.
    async fn resolve_shared_by_callbacks(&mut self, pool: &sqlx::postgres::PgPool) {
        if self.cfg.token.is_empty() {
            return;
        }
        let callbacks = read_call_callbacks(&self.data_dir);
        if callbacks.is_empty() {
            return;
        }
        let pending: Vec<(String, String, i64)> = {
            let Ok(conn) = self.conn() else { return };
            let Ok(mut stmt) = conn.prepare(
                "SELECT id, phone, incoming_at FROM calls_cache WHERE call_type = 'missed' AND processed = 0 AND deleted = 0",
            ) else {
                return;
            };
            let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            }) else {
                return;
            };
            rows.flatten().collect()
        };
        if pending.is_empty() {
            return;
        }
        let token = self.cfg.token.clone();
        for (id, phone, incoming_at) in pending {
            let pk = phone_match_key(&phone);
            if pk.is_empty() {
                continue;
            }
            let called_back = callbacks
                .iter()
                .any(|(cb_phone, at)| phone_match_key(cb_phone) == pk && *at >= incoming_at);
            if !called_back {
                continue;
            }
            match cloud::calls_ack(pool, &token, &id, "resolved").await {
                Ok(res) if res.get("ok").and_then(Value::as_bool) == Some(true) => {
                    let now = now_ms();
                    if let Ok(conn) = self.conn() {
                        let _ = conn.execute(
                            "UPDATE calls_cache SET processed = 1, updated_at = ?1 WHERE id = ?2",
                            params![now, id],
                        );
                    }
                }
                _ => continue,
            }
        }
    }

    /// Ручное «Перезвонил» / «Удалить» для общего (облачного) звонка.
    pub async fn ack_shared_call(&mut self, id: &str, action: &str) -> Value {
        let id = id.trim();
        let action = action.trim().to_lowercase();
        if id.is_empty() {
            return err_json("не указан звонок");
        }
        if action != "resolved" && action != "delete" {
            return err_json("неизвестное действие");
        }
        if self.cfg.token.is_empty() {
            return err_json("нет доступа");
        }
        let token = self.cfg.token.clone();
        let pool = match self.ensure_pool().await {
            Ok(p) => p,
            Err(e) => return err_json(&e.message),
        };
        let res = match cloud::calls_ack(&pool, &token, id, &action).await {
            Ok(v) => v,
            Err(e) => return err_json(&e.message),
        };
        if res.get("ok").and_then(Value::as_bool) != Some(true) {
            let msg = field_text(&res, "error");
            return err_json(if msg.is_empty() { "не удалось обновить звонок" } else { &msg });
        }
        let now = now_ms();
        if let Ok(conn) = self.conn() {
            if action == "delete" {
                let _ = conn.execute(
                    "UPDATE calls_cache SET deleted = 1, updated_at = ?1 WHERE id = ?2",
                    params![now, id],
                );
            } else {
                let _ = conn.execute(
                    "UPDATE calls_cache SET processed = 1, updated_at = ?1 WHERE id = ?2",
                    params![now, id],
                );
            }
        }
        json!({"ok": true, "state": self.state()})
    }
}
