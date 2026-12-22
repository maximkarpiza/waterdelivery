use serde_json::Value;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgPool, PgPoolOptions};
use std::time::Duration;

pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("{0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("{0}")]
    Api(String),
}

impl DbError {
    pub fn message(&self) -> String {
        match self {
            DbError::Api(m) => m.clone(),
            DbError::Sqlx(e) => match e {
                sqlx::Error::Database(db) => db.message().to_string(),
                other => other.to_string(),
            },
        }
    }
}

pub type Result<T> = std::result::Result<T, DbError>;

pub async fn connect(url: &str) -> Result<PgPool> {
    Ok(PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(15))
        .connect(url)
        .await?)
}

async fn call(pool: &PgPool, sql: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>(sql).fetch_one(pool).await?)
}

pub async fn health(pool: &PgPool) -> Result<Value> {
    call(pool, "SELECT api.health()").await
}

pub async fn login_admin(pool: &PgPool, login: &str, password: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.login_admin($1, $2)")
        .bind(login)
        .bind(password)
        .fetch_one(pool)
        .await?)
}

pub async fn request_access(pool: &PgPool, name: &str, device: &str, platform: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.request_access($1, $2, $3)")
        .bind(name)
        .bind(device)
        .bind(platform)
        .fetch_one(pool)
        .await?)
}

pub async fn poll_access(pool: &PgPool, user_id: &str, poll_token: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.poll_access($1, $2)")
        .bind(user_id)
        .bind(poll_token)
        .fetch_one(pool)
        .await?)
}

pub async fn snapshot(pool: &PgPool, token: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.snapshot($1)")
        .bind(token)
        .fetch_one(pool)
        .await?)
}

pub async fn sync(
    pool: &PgPool,
    token: &str,
    mutations: &Value,
    known_rev: Option<i64>,
) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.sync($1, $2, $3)")
        .bind(token)
        .bind(mutations)
        .bind(known_rev)
        .fetch_one(pool)
        .await?)
}

pub async fn orders_history(pool: &PgPool, token: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.orders_history($1)")
        .bind(token)
        .fetch_one(pool)
        .await?)
}

pub async fn admin_requests(pool: &PgPool, token: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.admin_requests($1)")
        .bind(token)
        .fetch_one(pool)
        .await?)
}

pub async fn admin_approve(pool: &PgPool, token: &str, payload: &Value) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.admin_approve($1, $2)")
        .bind(token)
        .bind(payload)
        .fetch_one(pool)
        .await?)
}

pub async fn admin_reject(pool: &PgPool, token: &str, user_id: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.admin_reject($1, $2)")
        .bind(token)
        .bind(user_id)
        .fetch_one(pool)
        .await?)
}

pub async fn audit(pool: &PgPool, token: &str) -> Result<Value> {
    Ok(sqlx::query_scalar::<_, Value>("SELECT api.audit($1)")
        .bind(token)
        .fetch_one(pool)
        .await?)
}
