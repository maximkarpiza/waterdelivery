#![cfg(not(target_os = "android"))]
use crate::util::*;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const GITHUB_REPO: &str = "maximkarpiza/waterdelivery";
const YANDEX_PUBLIC_URL: &str = "https://yadi.sk/d/s8ZG5O-2b3ELjQ";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
struct Progress {
    status: String,
    version: String,
    path: String,
    downloaded: i64,
    total: i64,
    percent: i64,
    error: String,
    ready: bool,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            status: "idle".into(),
            version: String::new(),
            path: String::new(),
            downloaded: 0,
            total: 0,
            percent: 0,
            error: String::new(),
            ready: false,
        }
    }
}

static STATE: OnceLock<Mutex<Progress>> = OnceLock::new();

fn state() -> &'static Mutex<Progress> {
    STATE.get_or_init(|| Mutex::new(Progress::default()))
}

fn progress_json() -> Value {
    let st = state().lock().unwrap().clone();
    json!({
        "ok": true,
        "status": st.status,
        "version": st.version,
        "path": st.path,
        "downloaded": st.downloaded,
        "total": st.total,
        "percent": st.percent,
        "error": st.error,
        "ready": st.ready,
    })
}

fn parse_version(v: &str) -> Vec<i64> {
    let cleaned = v.trim().trim_start_matches(['v', 'V']);
    let cleaned = cleaned.split('-').next().unwrap_or("").split('+').next().unwrap_or("");
    if cleaned.is_empty() {
        return Vec::new();
    }
    cleaned.split('.').map(|p| p.parse::<i64>().unwrap_or(-1)).collect()
}

pub fn compare_versions(a: &str, b: &str) -> i32 {
    let pa = parse_version(a);
    let pb = parse_version(b);
    if pa.is_empty() || pb.is_empty() || pa.iter().any(|x| *x < 0) || pb.iter().any(|x| *x < 0) {
        return 0;
    }
    let n = pa.len().max(pb.len());
    for i in 0..n {
        let l = *pa.get(i).unwrap_or(&0);
        let r = *pb.get(i).unwrap_or(&0);
        if l != r {
            return if l < r { -1 } else { 1 };
        }
    }
    0
}

fn pick_windows_asset<'a>(tag: &str, assets: &'a [Value]) -> Option<&'a Value> {
    let want = format!("WaterDelivery-Setup-{}.exe", tag);
    if let Some(a) = assets.iter().find(|a| field_text(a, "name").eq_ignore_ascii_case(&want)) {
        return Some(a);
    }
    if let Some(a) = assets.iter().find(|a| {
        let n = field_text(a, "name").to_lowercase();
        n.ends_with(".exe") && n.contains("waterdelivery") && n.contains("setup")
    }) {
        return Some(a);
    }
    assets.iter().find(|a| {
        let n = field_text(a, "name").to_lowercase();
        n.ends_with(".exe") && n.contains("waterdelivery")
    })
}

fn pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

async fn resolve_yandex_file(client: &reqwest::Client, path: &str) -> Result<String, String> {
    let url = format!(
        "https://cloud-api.yandex.net/v1/disk/public/resources/download?public_key={}&path={}",
        pct_encode(YANDEX_PUBLIC_URL),
        pct_encode(path)
    );
    let resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Яндекс.Диск: HTTP {}", resp.status().as_u16()));
    }
    let v: Value = resp.json().await.map_err(|e| e.to_string())?;
    let href = field_text(&v, "href");
    if href.trim().is_empty() {
        return Err("Яндекс.Диск: нет ссылки на файл".into());
    }
    Ok(href)
}

async fn fetch_yandex_release() -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let href = resolve_yandex_file(&client, "/latest.json").await?;
    let resp = client
        .get(href)
        .header("User-Agent", format!("WaterDelivery (windows) {}", APP_VERSION))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Яндекс.Диск: HTTP {}", resp.status().as_u16()));
    }
    let m: Value = resp.json().await.map_err(|e| e.to_string())?;
    let version = field_text(&m, "version").trim().trim_start_matches(['v', 'V']).to_string();
    if version.is_empty() {
        return Err("Яндекс.Диск: нет версии в latest.json".into());
    }
    let w = m.get("windows").cloned().unwrap_or(Value::Null);
    let name = field_text(&w, "name").trim().to_string();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("Яндекс.Диск: нет установщика Windows в latest.json".into());
    }
    let size = field_int(&w, "size");
    let notes = field_text(&m, "body").trim().to_string();
    Ok(json!({
        "tag_name": format!("v{}", version),
        "body": notes,
        "assets": [{
            "name": name,
            "size": size,
            "browser_download_url": format!("yandex://{}", name),
        }]
    }))
}

async fn fetch_latest_release() -> Result<Value, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(format!("https://api.github.com/repos/{}/releases/latest", GITHUB_REPO))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", format!("WaterDelivery (windows) {}", APP_VERSION))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("GitHub API: HTTP {}", resp.status().as_u16()));
    }
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

fn safe_asset_url(raw: &str) -> Result<(), String> {
    if let Some(name) = raw.strip_prefix("yandex://") {
        if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
            return Err("небезопасное имя файла".into());
        }
        return Ok(());
    }
    let u = url::Url::parse(raw).map_err(|e| e.to_string())?;
    if u.scheme() != "https" {
        return Err("небезопасная ссылка".into());
    }
    let host = u.host_str().unwrap_or("").to_lowercase();
    match host.as_str() {
        "github.com" | "objects.githubusercontent.com" | "github-releases.githubusercontent.com" | "release-assets.githubusercontent.com" => Ok(()),
        _ => Err(format!("чужой домен загрузки: {}", host)),
    }
}

pub async fn check_update() -> Value {
    let current = APP_VERSION;
    let release = match fetch_yandex_release().await {
        Ok(r) => r,
        Err(_) => match fetch_latest_release().await {
            Ok(r) => r,
            Err(e) => return json!({"available": false, "status": "error", "error": e}),
        },
    };
    let tag = field_text(&release, "tag_name").trim().trim_start_matches(['v', 'V']).to_string();
    if tag.is_empty() || compare_versions(&tag, current) <= 0 {
        return json!({"available": false, "status": "up_to_date", "currentVersionName": current});
    }
    let assets = release.get("assets").and_then(Value::as_array).cloned().unwrap_or_default();
    let Some(asset) = pick_windows_asset(&tag, &assets) else {
        return json!({"available": false, "status": "error", "error": "В релизе нет установщика Windows"});
    };
    let notes = field_text(&release, "body").trim().to_string();
    json!({
        "available": true,
        "status": "available",
        "versionName": tag,
        "notes": notes,
        "info": {
            "versionName": tag,
            "notes": notes,
            "assetName": field_text(asset, "name"),
            "assetUrl": field_text(asset, "browser_download_url"),
            "sizeBytes": field_int(asset, "size"),
        }
    })
}

fn safe_version(v: &str) -> String {
    let s: String = v.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).collect();
    if s.is_empty() { "latest".into() } else { s }
}

fn starts_with_mz(path: &PathBuf) -> bool {
    let Ok(mut f) = fs::File::open(path) else { return false };
    let mut magic = [0u8; 2];
    matches!(f.read_exact(&mut magic), Ok(())) && magic == *b"MZ"
}

fn set_progress(status: &str, downloaded: i64, total: i64, err: &str) {
    let mut st = state().lock().unwrap();
    st.status = status.into();
    st.downloaded = downloaded;
    if total > 0 {
        st.total = total;
    }
    st.percent = if st.total > 0 { ((downloaded * 100) / st.total).clamp(0, 100) } else { 0 };
    st.error = err.into();
}

fn finish_download(info: &Value, part: &PathBuf, final_path: &PathBuf) {
    let ver = field_text(info, "versionName");
    let size = field_int(info, "sizeBytes");
    let meta = fs::metadata(part).ok();
    let Some(meta) = meta else {
        set_progress("error", 0, size, "Файл обновления пустой или не найден");
        return;
    };
    let len = meta.len() as i64;
    if len < 1024 {
        set_progress("error", len, size, "Файл обновления пустой или не найден");
        return;
    }
    if size > 0 && len != size {
        set_progress("error", len, size, "Размер файла не совпадает с релизом");
        return;
    }
    if !starts_with_mz(part) {
        let _ = fs::remove_file(part);
        set_progress("error", 0, size, "Скачан не установщик Windows");
        return;
    }
    let _ = fs::remove_file(final_path);
    if let Err(e) = fs::rename(part, final_path) {
        set_progress("error", len, len, &format!("Не удалось сохранить установщик: {}", e));
        return;
    }
    let mut st = state().lock().unwrap();
    *st = Progress {
        status: "done".into(),
        version: ver,
        path: final_path.to_string_lossy().to_string(),
        downloaded: len,
        total: len,
        percent: 100,
        error: String::new(),
        ready: true,
    };
}

async fn download_loop(info: Value, part: PathBuf, final_path: PathBuf) {
    let raw_url = field_text(&info, "assetUrl");
    let size = field_int(&info, "sizeBytes");
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(25))
        .build()
        .unwrap_or_default();
    let mut failures = 0i32;
    loop {
        let existing = fs::metadata(&part).map(|m| m.len() as i64).unwrap_or(0);
        if size > 0 && existing >= size {
            finish_download(&info, &part, &final_path);
            return;
        }
        let url = if let Some(name) = raw_url.strip_prefix("yandex://") {
            match resolve_yandex_file(&client, &format!("/{}", name)).await {
                Ok(h) => h,
                Err(e) => {
                    failures += 1;
                    if failures >= 5 {
                        set_progress("error", existing, size, &e);
                        return;
                    }
                    tokio::time::sleep(Duration::from_secs((failures + 1) as u64)).await;
                    continue;
                }
            }
        } else {
            raw_url.clone()
        };
        let mut req = client.get(&url).header("User-Agent", "WaterDelivery update");
        if existing > 0 {
            req = req.header("Range", format!("bytes={}-", existing));
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                failures += 1;
                if failures >= 5 {
                    set_progress("error", existing, size, &format!("Загрузка прервана: {}", e));
                    return;
                }
                tokio::time::sleep(Duration::from_secs((failures + 1) as u64)).await;
                continue;
            }
        };
        let status = resp.status().as_u16();
        let mut append = false;
        match status {
            206 => append = true,
            200 => {
                if existing > 0 {
                    let _ = fs::remove_file(&part);
                }
            }
            416 => {
                let existing_now = fs::metadata(&part).map(|m| m.len() as i64).unwrap_or(0);
                if size > 0 && existing_now >= size {
                    finish_download(&info, &part, &final_path);
                    return;
                }
                let _ = fs::remove_file(&part);
                failures += 1;
                if failures >= 5 {
                    set_progress("error", 0, size, "Сервер отклонил докачку");
                    return;
                }
                continue;
            }
            other => {
                set_progress("error", existing, size, &format!("Сервер вернул HTTP {}", other));
                return;
            }
        }
        let content_len = resp.content_length().map(|v| v as i64).unwrap_or(0);
        let total = if size > 0 {
            size
        } else if status == 206 {
            existing + content_len
        } else {
            content_len
        };
        let mut downloaded = if append { existing } else { 0 };
        let mut file = match OpenOptions::new().create(true).write(true).open(&part) {
            Ok(f) => f,
            Err(e) => {
                set_progress("error", downloaded, total, &format!("Файл: {}", e));
                return;
            }
        };
        if append {
            let _ = file.seek(SeekFrom::Start(downloaded as u64));
        } else {
            let _ = file.set_len(0);
        }
        set_progress("downloading", downloaded, total, "");
        let mut resp = resp;
        let mut read_error: Option<String> = None;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = file.write_all(&chunk) {
                        read_error = Some(e.to_string());
                        break;
                    }
                    downloaded += chunk.len() as i64;
                    set_progress("downloading", downloaded, total, "");
                }
                Ok(None) => break,
                Err(e) => {
                    read_error = Some(e.to_string());
                    break;
                }
            }
        }
        let _ = file.flush();
        drop(file);
        if total > 0 && downloaded >= total {
            finish_download(&info, &part, &final_path);
            return;
        }
        if read_error.is_none() && (total <= 0 || downloaded == total) {
            finish_download(&info, &part, &final_path);
            return;
        }
        if downloaded > existing {
            failures = 0;
        } else {
            failures += 1;
        }
        if failures >= 5 {
            set_progress("error", downloaded, total, "Загрузка прервана. Нажмите «Продолжить загрузку».");
            return;
        }
        tokio::time::sleep(Duration::from_secs((failures + 1) as u64)).await;
    }
}

pub fn start_update_download(info: &Value) -> Value {
    let url = field_text(info, "assetUrl");
    if url.is_empty() {
        return json!({"ok": false, "error": "Некорректные данные обновления"});
    }
    if let Err(e) = safe_asset_url(&url) {
        return json!({"ok": false, "error": e});
    }
    let version = field_text(info, "versionName");
    let size = field_int(info, "sizeBytes");
    let ver = safe_version(&version);
    let tmp = std::env::temp_dir();
    let final_path = tmp.join(format!("WaterDelivery-Setup-{}.exe", ver));
    let part = PathBuf::from(format!("{}.part", final_path.to_string_lossy()));

    {
        let mut st = state().lock().unwrap();
        if st.status == "downloading" {
            drop(st);
            return progress_json();
        }
        if let Ok(meta) = fs::metadata(&final_path) {
            let len = meta.len() as i64;
            if len >= 1024 && (size <= 0 || len == size) && starts_with_mz(&final_path) {
                *st = Progress {
                    status: "done".into(),
                    version: version.clone(),
                    path: final_path.to_string_lossy().to_string(),
                    downloaded: len,
                    total: len,
                    percent: 100,
                    error: String::new(),
                    ready: true,
                };
                drop(st);
                return progress_json();
            }
        }
        let mut existing = fs::metadata(&part).map(|m| m.len() as i64).unwrap_or(0);
        if size > 0 && existing > size {
            let _ = fs::remove_file(&part);
            existing = 0;
        }
        let mut percent = if size > 0 { (existing * 100 / size) as i64 } else { 0 };
        if percent > 99 && existing < size {
            percent = 99;
        }
        *st = Progress {
            status: "downloading".into(),
            version: version.clone(),
            path: final_path.to_string_lossy().to_string(),
            downloaded: existing,
            total: size.max(0),
            percent,
            error: String::new(),
            ready: false,
        };
    }
    let info_clone = info.clone();
    tauri::async_runtime::spawn(async move {
        download_loop(info_clone, part, final_path).await;
    });
    progress_json()
}

pub fn update_progress() -> Value {
    progress_json()
}

pub fn install_downloaded_update(app: &tauri::AppHandle) -> Value {
    use tauri::Manager;
    let (ready, path) = {
        let st = state().lock().unwrap();
        (st.ready && st.status == "done", st.path.clone())
    };
    if !ready || path.is_empty() {
        return json!({"ok": false, "error": "Обновление ещё не скачано"});
    }
    let p = PathBuf::from(&path);
    if !p.exists() || !starts_with_mz(&p) {
        let mut st = state().lock().unwrap();
        st.status = "error".into();
        st.ready = false;
        st.error = "Скачанный установщик не найден, скачайте заново".into();
        return json!({"ok": false, "error": "Скачанный установщик не найден, скачайте заново"});
    }
    {
        let mut st = state().lock().unwrap();
        st.status = "installing".into();
    }
    let app_handle = app.clone();
    let path_for_cmd = path.clone();
    tauri::async_runtime::spawn(async move {
        // Установщик NSIS: запуск через cmd с задержкой, чтобы приложение успело закрыться.
        let cmdline = format!("timeout /t 2 /nobreak >nul & start \"\" \"{}\" /S", path_for_cmd);
        let spawn = std::process::Command::new("cmd").args(["/C", &cmdline]).spawn();
        match spawn {
            Ok(mut child) => {
                let _ = child.wait();
                app_handle.exit(0);
            }
            Err(e) => {
                let mut st = state().lock().unwrap();
                st.status = "error".into();
                st.ready = false;
                st.error = format!("Не удалось запустить установщик: {}", e);
            }
        }
    });
    json!({"ok": true, "status": "installing"})
}
