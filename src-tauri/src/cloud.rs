use serde_json::Value;
use sqlx::postgres::{PgPool, PgPoolOptions};
use std::time::Duration;
use url::Url;

mod local {
    include!("db_url_local.rs");
}

pub const DEFAULT_DB_URL: &str = local::DEFAULT_DB_URL;

#[derive(Debug, Clone)]
pub struct CloudError {
    pub message: String,
    /// true — ошибка вернула сама СУБД (например, «требуется авторизация»), пул сбрасывать не нужно
    pub server: bool,
}

impl CloudError {
    pub fn network(e: impl std::fmt::Display) -> Self {
        Self { message: e.to_string(), server: false }
    }
}

pub fn db_err_message(e: &sqlx::Error) -> String {
    if let sqlx::Error::Database(db) = e {
        db.message().to_string()
    } else {
        e.to_string()
    }
}

fn is_pg_server_error(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(_))
}

pub fn err_from_sqlx(e: sqlx::Error) -> CloudError {
    let server = is_pg_server_error(&e);
    CloudError { message: db_err_message(&e), server }
}

pub fn resolve_configured_url(configured: &str) -> String {
    let base = configured.trim();
    if base.starts_with("postgres://") || base.starts_with("postgresql://") {
        return base.to_string();
    }
    if let Ok(env_url) = std::env::var("WD_DB_URL") {
        if !env_url.trim().is_empty() {
            return env_url.trim().to_string();
        }
    }
    DEFAULT_DB_URL.trim().to_string()
}

pub fn alternate_amvera_url(raw: &str) -> String {
    let Ok(mut u) = Url::parse(raw) else { return String::new() };
    let Some(host) = u.host_str().map(|h| h.to_string()) else { return String::new() };
    let alt_host = if let Some(stem) = host.strip_suffix(".amvera.dev") {
        format!("{}.amvera.tech", stem)
    } else if let Some(stem) = host.strip_suffix(".amvera.tech") {
        format!("{}.amvera.dev", stem)
    } else {
        return String::new();
    };
    if u.set_host(Some(&alt_host)).is_err() {
        return String::new();
    }
    u.to_string()
}

pub fn candidate_urls(configured: &str) -> Vec<String> {
    let base = resolve_configured_url(configured);
    if base.is_empty() {
        return Vec::new();
    }
    let mut urls = vec![base.clone()];
    let alt = alternate_amvera_url(&base);
    if !alt.is_empty() && alt != base {
        urls.push(alt);
    }
    urls
}

async fn probe(url: &str) -> bool {
    let res = tokio::time::timeout(
        Duration::from_secs(4),
        PgPoolOptions::new().max_connections(1).acquire_timeout(Duration::from_secs(4)).connect(url),
    )
    .await;
    match res {
        Ok(Ok(pool)) => {
            pool.close().await;
            true
        }
        _ => false,
    }
}

pub async fn pick_working_url(urls: &[String]) -> Result<String, CloudError> {
    if urls.is_empty() {
        return Err(CloudError::network("не настроено подключение к базе данных"));
    }
    if urls.len() == 1 {
        return Ok(urls[0].clone());
    }
    let (a, b) = tokio::join!(probe(&urls[0]), probe(&urls[1]));
    if a {
        Ok(urls[0].clone())
    } else if b {
        Ok(urls[1].clone())
    } else {
        Err(CloudError::network("не удалось подключиться к базе данных (оба адреса недоступны)"))
    }
}

pub async fn connect_pool(url: &str) -> Result<PgPool, CloudError> {
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(15))
        .connect(url)
        .await
        .map_err(err_from_sqlx)?;
    Ok(pool)
}

pub async fn call_json(pool: &PgPool, sql: &str) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>(sql)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_login(pool: &PgPool, login: &str, password: &str) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_login($1, $2)")
        .bind(login)
        .bind(password)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_logout(pool: &PgPool, token: &str) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_logout($1)")
        .bind(token)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_me(pool: &PgPool, token: &str) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_me($1)")
        .bind(token)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_users(pool: &PgPool, token: &str) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_users($1)")
        .bind(token)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_create_user(pool: &PgPool, token: &str, data: &Value) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_create_user($1, $2::jsonb)")
        .bind(token)
        .bind(data)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_update_user(
    pool: &PgPool,
    token: &str,
    id: &str,
    data: &Value,
) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_update_user($1, $2, $3::jsonb)")
        .bind(token)
        .bind(id)
        .bind(data)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_reset_access(pool: &PgPool, token: &str, user_id: &str) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_reset_access($1, $2)")
        .bind(token)
        .bind(user_id)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn sync_push(pool: &PgPool, token: &str, ops: &Value) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.sync_push($1, $2::jsonb)")
        .bind(token)
        .bind(ops)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn sync_pull(
    pool: &PgPool,
    token: &str,
    since: i64,
    bootstrap: bool,
    limit: i32,
) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.sync_pull($1, $2, $3, $4)")
        .bind(token)
        .bind(since)
        .bind(bootstrap)
        .bind(limit)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn sync_snapshot_put(
    pool: &PgPool,
    token: &str,
    seq: i64,
    data: &Value,
) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.sync_snapshot_put($1, $2, $3::jsonb)")
        .bind(token)
        .bind(seq)
        .bind(data)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn sync_calls(pool: &PgPool, token: &str, calls: &Value) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.sync_calls($1, $2::jsonb)")
        .bind(token)
        .bind(calls)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn calls_since(pool: &PgPool, token: &str, since: i64) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.calls_since($1, $2)")
        .bind(token)
        .bind(since)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn calls_ack(
    pool: &PgPool,
    token: &str,
    id: &str,
    action: &str,
) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.calls_ack($1, $2, $3)")
        .bind(token)
        .bind(id)
        .bind(action)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_passwords(pool: &PgPool, token: &str) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_passwords($1)")
        .bind(token)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}

pub async fn auth_vault(pool: &PgPool, token: &str) -> Result<Value, CloudError> {
    sqlx::query_scalar::<_, Value>("SELECT api.auth_vault($1)")
        .bind(token)
        .fetch_one(pool)
        .await
        .map_err(err_from_sqlx)
}
