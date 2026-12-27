use chrono::{Datelike, FixedOffset, NaiveDate, TimeZone, Utc, Weekday};
use rand::RngCore;
use serde_json::{json, Map, Value};

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn moscow_now() -> chrono::DateTime<FixedOffset> {
    let tz = FixedOffset::east_opt(3 * 3600).unwrap();
    Utc::now().with_timezone(&tz)
}

pub fn business_today() -> String {
    moscow_now().format("%Y-%m-%d").to_string()
}

pub fn ms_to_moscow_date(ms: i64) -> String {
    let tz = FixedOffset::east_opt(3 * 3600).unwrap();
    match tz.timestamp_millis_opt(ms) {
        chrono::LocalResult::Single(dt) => dt.format("%Y-%m-%d").to_string(),
        _ => business_today(),
    }
}

pub fn text_of(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => {
            if *b {
                "true".into()
            } else {
                "false".into()
            }
        }
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                if f.fract() == 0.0 && f.abs() < 9e15 {
                    format!("{}", f as i64)
                } else {
                    format!("{}", f)
                }
            } else {
                n.to_string()
            }
        }
        other => other.to_string(),
    }
}

pub fn int_of(v: &Value) -> i64 {
    match v {
        Value::Null => 0,
        Value::Bool(b) => {
            if *b {
                1
            } else {
                0
            }
        }
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                u as i64
            } else if let Some(f) = n.as_f64() {
                f as i64
            } else {
                0
            }
        }
        Value::String(s) => s
            .trim()
            .parse::<i64>()
            .unwrap_or_else(|_| s.trim().parse::<f64>().map(|f| f as i64).unwrap_or(0)),
        _ => 0,
    }
}

pub fn float_of(v: &Value) -> f64 {
    match v {
        Value::Null => 0.0,
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

pub fn bool_of(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => {
            let t = s.trim().to_lowercase();
            t == "1" || t == "true"
        }
        _ => false,
    }
}

pub fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(_), Value::Number(_)) => {
            let fa = a.as_f64().unwrap_or(0.0);
            let fb = b.as_f64().unwrap_or(0.0);
            fa == fb
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| json_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).map(|w| json_eq(v, w)).unwrap_or(false))
        }
        _ => false,
    }
}

pub fn map_clone(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

pub fn obj(v: Value) -> Value {
    Value::Object(map_clone(&v))
}

pub fn as_map(v: &Value) -> Option<&Map<String, Value>> {
    v.as_object()
}

pub fn as_slice(v: &Value) -> &[Value] {
    match v.as_array() {
        Some(a) => a.as_slice(),
        None => &[],
    }
}

pub fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    v.get(key).unwrap_or(&NULL)
}

pub fn field_text(v: &Value, key: &str) -> String {
    text_of(field(v, key))
}

pub fn field_int(v: &Value, key: &str) -> i64 {
    int_of(field(v, key))
}

pub fn field_bool(v: &Value, key: &str) -> bool {
    bool_of(field(v, key))
}

pub fn field_str<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn new_local_id(prefix: &str) -> String {
    let mut b = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut b);
    let hex: String = b.iter().map(|x| format!("{:02x}", x)).collect();
    format!("{}-{}", prefix, hex)
}

pub fn err_json(message: &str) -> Value {
    json!({"ok": false, "error": message})
}

pub fn find_entity_index(list: &[Value], id: &str) -> Option<usize> {
    list.iter()
        .position(|item| item.is_object() && field_text(item, "id") == id)
}

pub fn find_shift_index(list: &[Value], user_id: &str, date: &str) -> Option<usize> {
    list.iter().position(|item| {
        item.is_object()
            && field_text(item, "userId") == user_id
            && field_text(item, "date") == date
    })
}

pub fn normalize_space(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Нормализация текста адреса: нижний регистр, ё→е, схлопнутые пробелы.
pub fn norm_addr_text(s: &str) -> String {
    let replaced = s.trim().replace('ё', "е").replace('Ё', "Е");
    normalize_space(&replaced.to_lowercase())
}

pub fn holidays_set(state: &Value) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let raw = field_text(field(state, "settings"), "holidays");
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return out;
    }
    if let Ok(Value::Array(list)) = serde_json::from_str::<Value>(trimmed) {
        for item in list {
            let h = text_of(&item);
            let h = h.trim().to_string();
            if !h.is_empty() {
                out.insert(h);
            }
        }
    }
    out
}

/// Переносит дату доставки на ближайший рабочий день (вс нерабочий + праздники).
pub fn normalize_delivery_date(date: &str, state: &Value) -> String {
    let date = date.trim();
    if date.is_empty() {
        return business_today();
    }
    let parsed = match NaiveDate::parse_from_str(date, "%Y-%m-%d") {
        Ok(d) => d,
        Err(_) => return date.to_string(),
    };
    let holidays = holidays_set(state);
    let mut d = parsed;
    for _ in 0..366 {
        let ok =
            d.weekday() != Weekday::Sun && !holidays.contains(&d.format("%Y-%m-%d").to_string());
        if ok {
            break;
        }
        d += chrono::Duration::days(1);
    }
    d.format("%Y-%m-%d").to_string()
}

pub fn is_dispatcher_user(me: &Value) -> bool {
    as_slice(field(me, "roles"))
        .iter()
        .any(|r| matches!(text_of(r).as_str(), "admin" | "dispatcher"))
}

pub fn has_role(me: &Value, role: &str) -> bool {
    as_slice(field(me, "roles"))
        .iter()
        .any(|r| text_of(r) == role)
}

pub fn set_field(v: &mut Value, key: &str, value: Value) {
    if let Value::Object(m) = v {
        m.insert(key.to_string(), value);
    }
}

pub fn remove_field(v: &mut Value, key: &str) {
    if let Value::Object(m) = v {
        m.remove(key);
    }
}

pub fn ensure_array_key(v: &mut Value, key: &str) -> Vec<Value> {
    if !v.get(key).map(|x| x.is_array()).unwrap_or(false) {
        set_field(v, key, json!([]));
    }
    v.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub fn set_array_key(v: &mut Value, key: &str, list: Vec<Value>) {
    set_field(v, key, Value::Array(list));
}
