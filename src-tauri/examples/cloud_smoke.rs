// Дымовой тест облачной БД (только чтение): health, вход администратора, sync_pull.
// Запуск: cargo run -p waterdelivery --example cloud_smoke
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cfg_path = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\Users\\Maxim".into())
        + "\\.config\\waterdelivery\\amvera-pg.json";
    let raw = std::fs::read_to_string(&cfg_path)?;
    let cfg: Value = serde_json::from_str(&raw)?;
    let host = cfg["host"].as_str().unwrap_or("");
    let pass = cfg["clientPassword"].as_str().unwrap_or("");
    let admin_pass = cfg["adminPassword"].as_str().unwrap_or("");
    let alt = host.replace(".amvera.dev", ".amvera.tech");
    let url = format!("postgresql://wd_client:{pass}@{host}:5432/waterdelivery?sslmode=prefer");
    let alt_url = format!("postgresql://wd_client:{pass}@{alt}:5432/waterdelivery?sslmode=prefer");
    println!("host: {host} (alt: {alt})");
    let pool = match PgPoolOptions::new().max_connections(2).connect(&url).await {
        Ok(p) => p,
        Err(e) => {
            println!("основной адрес недоступен ({e}), пробую зеркало .amvera.tech");
            PgPoolOptions::new().max_connections(2).connect(&alt_url).await?
        }
    };
    let health: Value = sqlx::query_scalar("SELECT api.health()").fetch_one(&pool).await?;
    println!("health: {health}");
    let login_res = sqlx::query_scalar::<_, Value>("SELECT api.auth_login($1, $2)")
        .bind("admin")
        .bind(admin_pass)
        .fetch_one(&pool)
        .await;
    match login_res {
        Ok(v) => {
            let token = v["token"].as_str().unwrap_or("").to_string();
            println!("login ok={} token_len={} user={}", v["ok"], token.len(), v["user"]["name"]);
            let me = &v["user"];
            println!("roles={} login={}", me["roles"], me["login"]);
            if !token.is_empty() {
                let pull: Value = sqlx::query_scalar("SELECT api.sync_pull($1, $2, $3, $4)")
                    .bind(&token)
                    .bind(0_i64)
                    .bind(false)
                    .bind(1_i32)
                    .fetch_one(&pool)
                    .await?;
                println!(
                    "pull ok={} seq={} ops={} users={} me={} snapshotSeq={}",
                    pull["ok"],
                    pull["seq"],
                    pull["ops"].as_array().map(|a| a.len()).unwrap_or(0),
                    pull["users"].as_array().map(|a| a.len()).unwrap_or(0),
                    pull["me"]["name"],
                    pull["snapshotSeq"]
                );
                let out: Value = sqlx::query_scalar("SELECT api.auth_logout($1)").bind(&token).fetch_one(&pool).await?;
                println!("logout: {out}");
            }
        }
        Err(e) => println!("login error: {e}"),
    }
    Ok(())
}
