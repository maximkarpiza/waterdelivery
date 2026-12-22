use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::{Postgres, QueryBuilder};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(name = "wd-admin", about = "Администрирование БД WaterDelivery (Amvera PostgreSQL)")]
struct Cli {
    #[arg(long, env = "DATABASE_URL", hide_env_values = true)]
    database_url: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Применить SQL-миграции схемы и функций api.*
    Migrate,
    /// Создать/обновить пароль роли приложения wd_client
    SetupRoles {
        #[arg(long, env = "WD_CLIENT_PASSWORD", hide_env_values = true)]
        client_password: String,
    },
    /// Установить пароль администратора (логин admin)
    SetAdminPassword {
        #[arg(long, env = "WD_ADMIN_PASSWORD", hide_env_values = true)]
        password: String,
    },
    /// Перенести данные из текущей SQLite в PostgreSQL
    ImportSqlite {
        #[arg(long)]
        sqlite: PathBuf,
        /// Очистить целевые таблицы перед импортом
        #[arg(long)]
        fresh: bool,
    },
}

fn hash_token(token: &str) -> String {
    if token.is_empty() {
        return String::new();
    }
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn s(row: &rusqlite::Row, idx: usize) -> String {
    row.get::<_, Option<String>>(idx).ok().flatten().unwrap_or_default()
}

fn i64v(row: &rusqlite::Row, idx: usize) -> i64 {
    row.get::<_, Option<i64>>(idx).ok().flatten().unwrap_or(0)
}

fn roles(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .collect()
}

fn json_or(value: &str, fallback: Value) -> Value {
    serde_json::from_str(value).unwrap_or(fallback)
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(15))
        .connect(&cli.database_url)
        .await
        .context("подключение к PostgreSQL")?;

    match cli.command {
        Command::Migrate => {
            wd_db::MIGRATOR.run(&pool).await.context("миграции")?;
            println!("миграции применены");
        }
        Command::SetupRoles { client_password } => {
            if client_password.len() < 8 {
                bail!("пароль wd_client слишком короткий");
            }
            let escaped = client_password.replace('\'', "''");
            sqlx::query(&format!(
                "ALTER ROLE wd_client WITH LOGIN PASSWORD '{escaped}'"
            ))
            .execute(&pool)
            .await?;
            sqlx::query("GRANT CONNECT ON DATABASE waterdelivery TO wd_client")
                .execute(&pool)
                .await
                .ok();
            println!("роль wd_client настроена");
        }
        Command::SetAdminPassword { password } => {
            if password.len() < 6 {
                bail!("пароль администратора слишком короткий");
            }
            sqlx::query("SELECT app.set_admin_password($1)")
                .bind(&password)
                .execute(&pool)
                .await?;
            println!("пароль администратора обновлён");
        }
        Command::ImportSqlite { sqlite, fresh } => {
            import_sqlite(&pool, &sqlite, fresh).await?;
        }
    }
    Ok(())
}

struct Tables {
    meta: Vec<(String, String)>,
    users: Vec<UserRow>,
    districts: Vec<DistrictRow>,
    pumps: Vec<PumpRow>,
    addresses: Vec<AddressRow>,
    orders: Vec<OrderRow>,
    expenses: Vec<ExpenseRow>,
    deductions: Vec<DeductionRow>,
    shifts: Vec<ShiftRow>,
    settings: Vec<(String, String, i64)>,
    admin_auth: Vec<(String, String, i64)>,
    audit: Vec<AuditRow>,
    geocode: Vec<(String, f64, f64, String, i64)>,
    old_rev: i64,
}

struct UserRow {
    id: String,
    name: String,
    roles: Vec<String>,
    permissions: Value,
    rate: f64,
    courier_id: String,
    status: String,
    token_hash: String,
    poll_token_hash: String,
    device: String,
    platform: String,
    created_at: i64,
    approved_at: i64,
    updated_at: i64,
    deleted: bool,
}

struct DistrictRow {
    id: String,
    name: String,
    updated_at: i64,
    deleted: bool,
}

struct PumpRow {
    id: String,
    name: String,
    price: f64,
    updated_at: i64,
    deleted: bool,
}

struct AddressRow {
    id: String,
    canonical: String,
    district_id: String,
    price_per_bottle: Option<f64>,
    is_org: bool,
    is_permanent: bool,
    notes: String,
    balance: f64,
    phones: Value,
    aliases: Value,
    updated_at: i64,
    deleted: bool,
}

struct OrderRow {
    id: String,
    address_id: String,
    address_text: String,
    district: String,
    phone: String,
    payment: String,
    payment_details: String,
    delivery_date: String,
    kind: String,
    bottles: i32,
    pump_id: String,
    pump_qty: i32,
    price_total: f64,
    price_per_bottle: Option<f64>,
    is_org: bool,
    note: String,
    deposit: f64,
    deposit_bottles: i32,
    courier_id: String,
    route_seq: i32,
    status: String,
    sent_at: i64,
    received_at: i64,
    viewed_at: i64,
    delivered_at: i64,
    created_by: String,
    created_at: i64,
    updated_at: i64,
    deleted: bool,
}

struct ExpenseRow {
    id: String,
    user_id: String,
    amount: f64,
    purpose: String,
    date: String,
    created_at: i64,
    updated_at: i64,
    deleted: bool,
}

struct DeductionRow {
    id: String,
    user_id: String,
    amount: f64,
    comment: String,
    date: String,
    created_at: i64,
    updated_at: i64,
    deleted: bool,
}

struct ShiftRow {
    user_id: String,
    date: String,
    loaded_at: i64,
    finished_at: i64,
    updated_at: i64,
}

struct AuditRow {
    at: i64,
    user_id: String,
    user_name: String,
    entity: String,
    entity_id: String,
    action: String,
    details: String,
}

fn load_sqlite(path: &PathBuf) -> Result<Tables> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("открытие {}", path.display()))?;
    let mut meta = Vec::new();
    let mut old_rev = 0i64;
    {
        let mut stmt = conn.prepare("SELECT key, value FROM meta")?;
        let rows = stmt.query_map([], |r| Ok((s(r, 0), s(r, 1))))?;
        for row in rows {
            let (k, v) = row?;
            if k == "rev" {
                old_rev = v.trim().parse().unwrap_or(0);
            } else {
                meta.push((k, v));
            }
        }
    }

    let mut users = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id,name,roles,permissions,rate_per_bottle,courier_id,status,token,poll_token,device,platform,created_at,approved_at,updated_at,deleted FROM users",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(UserRow {
                id: s(r, 0),
                name: s(r, 1),
                roles: roles(&s(r, 2)),
                permissions: json_or(&s(r, 3), json!({})),
                rate: r.get::<_, Option<f64>>(4).ok().flatten().unwrap_or(0.0),
                courier_id: s(r, 5),
                status: s(r, 6),
                token_hash: hash_token(&s(r, 7)),
                poll_token_hash: hash_token(&s(r, 8)),
                device: s(r, 9),
                platform: s(r, 10),
                created_at: i64v(r, 11),
                approved_at: i64v(r, 12),
                updated_at: i64v(r, 13),
                deleted: i64v(r, 14) != 0,
            })
        })?;
        for row in rows {
            users.push(row?);
        }
    }

    let mut districts = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id,name,updated_at,deleted FROM districts")?;
        let rows = stmt.query_map([], |r| {
            Ok(DistrictRow { id: s(r, 0), name: s(r, 1), updated_at: i64v(r, 2), deleted: i64v(r, 3) != 0 })
        })?;
        for row in rows {
            districts.push(row?);
        }
    }

    let mut pumps = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id,name,price,updated_at,deleted FROM pumps")?;
        let rows = stmt.query_map([], |r| {
            Ok(PumpRow {
                id: s(r, 0),
                name: s(r, 1),
                price: r.get::<_, Option<f64>>(2).ok().flatten().unwrap_or(0.0),
                updated_at: i64v(r, 3),
                deleted: i64v(r, 4) != 0,
            })
        })?;
        for row in rows {
            pumps.push(row?);
        }
    }

    let mut addresses = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id,canonical,district_id,price_per_bottle,is_org,is_permanent,notes,balance,phones,aliases,updated_at,deleted FROM addresses",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AddressRow {
                id: s(r, 0),
                canonical: s(r, 1),
                district_id: s(r, 2),
                price_per_bottle: r.get::<_, Option<f64>>(3).ok().flatten(),
                is_org: i64v(r, 4) != 0,
                is_permanent: i64v(r, 5) != 0,
                notes: s(r, 6),
                balance: r.get::<_, Option<f64>>(7).ok().flatten().unwrap_or(0.0),
                phones: json_or(&s(r, 8), json!([])),
                aliases: json_or(&s(r, 9), json!([])),
                updated_at: i64v(r, 10),
                deleted: i64v(r, 11) != 0,
            })
        })?;
        for row in rows {
            addresses.push(row?);
        }
    }

    let mut orders = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id,address_id,address_text,district,phone,payment,payment_details,delivery_date,kind,bottles,pump_id,pump_qty,price_total,price_per_bottle,is_org,note,deposit,deposit_bottles,courier_id,route_seq,status,sent_at,received_at,viewed_at,delivered_at,created_by,created_at,updated_at,deleted FROM orders",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(OrderRow {
                id: s(r, 0),
                address_id: s(r, 1),
                address_text: s(r, 2),
                district: s(r, 3),
                phone: s(r, 4),
                payment: s(r, 5),
                payment_details: s(r, 6),
                delivery_date: s(r, 7),
                kind: s(r, 8),
                bottles: i64v(r, 9) as i32,
                pump_id: s(r, 10),
                pump_qty: i64v(r, 11) as i32,
                price_total: r.get::<_, Option<f64>>(12).ok().flatten().unwrap_or(0.0),
                price_per_bottle: r.get::<_, Option<f64>>(13).ok().flatten(),
                is_org: i64v(r, 14) != 0,
                note: s(r, 15),
                deposit: r.get::<_, Option<f64>>(16).ok().flatten().unwrap_or(0.0),
                deposit_bottles: i64v(r, 17) as i32,
                courier_id: s(r, 18),
                route_seq: i64v(r, 19) as i32,
                status: s(r, 20),
                sent_at: i64v(r, 21),
                received_at: i64v(r, 22),
                viewed_at: i64v(r, 23),
                delivered_at: i64v(r, 24),
                created_by: s(r, 25),
                created_at: i64v(r, 26),
                updated_at: i64v(r, 27),
                deleted: i64v(r, 28) != 0,
            })
        })?;
        for row in rows {
            orders.push(row?);
        }
    }

    let mut expenses = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id,user_id,amount,purpose,date,created_at,updated_at,deleted FROM expenses")?;
        let rows = stmt.query_map([], |r| {
            Ok(ExpenseRow {
                id: s(r, 0),
                user_id: s(r, 1),
                amount: r.get::<_, Option<f64>>(2).ok().flatten().unwrap_or(0.0),
                purpose: s(r, 3),
                date: s(r, 4),
                created_at: i64v(r, 5),
                updated_at: i64v(r, 6),
                deleted: i64v(r, 7) != 0,
            })
        })?;
        for row in rows {
            expenses.push(row?);
        }
    }

    let mut deductions = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT id,user_id,amount,comment,date,created_at,updated_at,deleted FROM deductions")?;
        let rows = stmt.query_map([], |r| {
            Ok(DeductionRow {
                id: s(r, 0),
                user_id: s(r, 1),
                amount: r.get::<_, Option<f64>>(2).ok().flatten().unwrap_or(0.0),
                comment: s(r, 3),
                date: s(r, 4),
                created_at: i64v(r, 5),
                updated_at: i64v(r, 6),
                deleted: i64v(r, 7) != 0,
            })
        })?;
        for row in rows {
            deductions.push(row?);
        }
    }

    let mut shifts = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT user_id,date,loaded_at,finished_at,updated_at FROM shifts")?;
        let rows = stmt.query_map([], |r| {
            Ok(ShiftRow {
                user_id: s(r, 0),
                date: s(r, 1),
                loaded_at: i64v(r, 2),
                finished_at: i64v(r, 3),
                updated_at: i64v(r, 4),
            })
        })?;
        for row in rows {
            shifts.push(row?);
        }
    }

    let mut settings = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT key,value,updated_at FROM settings")?;
        let rows = stmt.query_map([], |r| Ok((s(r, 0), s(r, 1), i64v(r, 2))))?;
        for row in rows {
            settings.push(row?);
        }
    }

    let mut admin_auth = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT login,password_hash,updated_at FROM admin_auth")?;
        let rows = stmt.query_map([], |r| Ok((s(r, 0), s(r, 1), i64v(r, 2))))?;
        for row in rows {
            admin_auth.push(row?);
        }
    }

    let mut audit = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT at,user_id,user_name,entity,entity_id,action,details FROM audit ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok(AuditRow {
                at: i64v(r, 0),
                user_id: s(r, 1),
                user_name: s(r, 2),
                entity: s(r, 3),
                entity_id: s(r, 4),
                action: s(r, 5),
                details: s(r, 6),
            })
        })?;
        for row in rows {
            audit.push(row?);
        }
    }

    let mut geocode = Vec::new();
    if let Ok(mut stmt) = conn.prepare("SELECT query,lat,lon,label,updated_at FROM geocode_cache") {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                s(r, 0),
                r.get::<_, Option<f64>>(1).ok().flatten().unwrap_or(0.0),
                r.get::<_, Option<f64>>(2).ok().flatten().unwrap_or(0.0),
                s(r, 3),
                i64v(r, 4),
            ))
        }) {
            for row in rows {
                if let Ok(row) = row {
                    geocode.push(row);
                }
            }
        }
    }

    Ok(Tables {
        meta,
        users,
        districts,
        pumps,
        addresses,
        orders,
        expenses,
        deductions,
        shifts,
        settings,
        admin_auth,
        audit,
        geocode,
        old_rev,
    })
}

async fn flush_users(tx: &mut sqlx::Transaction<'_, Postgres>, rows: &[UserRow]) -> Result<()> {
    for chunk in rows.chunks(300) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
            "INSERT INTO app.users (id,name,roles,permissions,rate_per_bottle,courier_id,status,token_hash,poll_token_hash,device,platform,created_at,approved_at,updated_at,deleted) ",
        );
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(&r.id)
                .push_bind(&r.name)
                .push_bind(&r.roles)
                .push_bind(&r.permissions)
                .push_bind(r.rate)
                .push_bind(&r.courier_id)
                .push_bind(&r.status)
                .push_bind(&r.token_hash)
                .push_bind(&r.poll_token_hash)
                .push_bind(&r.device)
                .push_bind(&r.platform)
                .push_bind(r.created_at)
                .push_bind(r.approved_at)
                .push_bind(r.updated_at)
                .push_bind(r.deleted);
        });
        qb.push(" ON CONFLICT (id) DO UPDATE SET name=EXCLUDED.name, roles=EXCLUDED.roles, permissions=EXCLUDED.permissions, rate_per_bottle=EXCLUDED.rate_per_bottle, courier_id=EXCLUDED.courier_id, status=EXCLUDED.status, token_hash=EXCLUDED.token_hash, poll_token_hash=EXCLUDED.poll_token_hash, device=EXCLUDED.device, platform=EXCLUDED.platform, created_at=EXCLUDED.created_at, approved_at=EXCLUDED.approved_at, updated_at=EXCLUDED.updated_at, deleted=EXCLUDED.deleted");
        qb.build().execute(&mut **tx).await?;
    }
    Ok(())
}

async fn import_sqlite(pool: &PgPool, sqlite: &PathBuf, fresh: bool) -> Result<()> {
    let data = load_sqlite(sqlite)?;
    let mut tx = pool.begin().await?;

    if fresh {
        for table in [
            "audit", "orders", "expenses", "deductions", "shifts", "addresses", "districts", "pumps", "users",
            "settings", "admin_auth", "geocode_cache",
        ] {
            sqlx::query(&format!("DELETE FROM app.{table}")).execute(&mut *tx).await?;
        }
        sqlx::query("DELETE FROM app.meta WHERE key <> 'rev'").execute(&mut *tx).await?;
    }

    for (k, v) in &data.meta {
        sqlx::query("INSERT INTO app.meta (key,value) VALUES ($1,$2) ON CONFLICT (key) DO UPDATE SET value=EXCLUDED.value")
            .bind(k)
            .bind(v)
            .execute(&mut *tx)
            .await?;
    }

    flush_users(&mut tx, &data.users).await?;

    for chunk in data.districts.chunks(300) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("INSERT INTO app.districts (id,name,updated_at,deleted) ");
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(&r.id).push_bind(&r.name).push_bind(r.updated_at).push_bind(r.deleted);
        });
        qb.push(" ON CONFLICT (id) DO UPDATE SET name=EXCLUDED.name, updated_at=EXCLUDED.updated_at, deleted=EXCLUDED.deleted");
        qb.build().execute(&mut *tx).await?;
    }

    for chunk in data.pumps.chunks(300) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("INSERT INTO app.pumps (id,name,price,updated_at,deleted) ");
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(&r.id).push_bind(&r.name).push_bind(r.price).push_bind(r.updated_at).push_bind(r.deleted);
        });
        qb.push(" ON CONFLICT (id) DO UPDATE SET name=EXCLUDED.name, price=EXCLUDED.price, updated_at=EXCLUDED.updated_at, deleted=EXCLUDED.deleted");
        qb.build().execute(&mut *tx).await?;
    }

    for chunk in data.addresses.chunks(250) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("INSERT INTO app.addresses (id,canonical,district_id,price_per_bottle,is_org,is_permanent,notes,balance,phones,aliases,updated_at,deleted) ");
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(&r.id)
                .push_bind(&r.canonical)
                .push_bind(&r.district_id)
                .push_bind(r.price_per_bottle)
                .push_bind(r.is_org)
                .push_bind(r.is_permanent)
                .push_bind(&r.notes)
                .push_bind(r.balance)
                .push_bind(&r.phones)
                .push_bind(&r.aliases)
                .push_bind(r.updated_at)
                .push_bind(r.deleted);
        });
        qb.push(" ON CONFLICT (id) DO UPDATE SET canonical=EXCLUDED.canonical, district_id=EXCLUDED.district_id, price_per_bottle=EXCLUDED.price_per_bottle, is_org=EXCLUDED.is_org, is_permanent=EXCLUDED.is_permanent, notes=EXCLUDED.notes, balance=EXCLUDED.balance, phones=EXCLUDED.phones, aliases=EXCLUDED.aliases, updated_at=EXCLUDED.updated_at, deleted=EXCLUDED.deleted");
        qb.build().execute(&mut *tx).await?;
    }

    for chunk in data.orders.chunks(200) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
            "INSERT INTO app.orders (id,address_id,address_text,district,phone,payment,payment_details,delivery_date,kind,bottles,pump_id,pump_qty,price_total,price_per_bottle,is_org,note,deposit,deposit_bottles,courier_id,route_seq,status,sent_at,received_at,viewed_at,delivered_at,created_by,created_at,updated_at,deleted) ",
        );
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(&r.id)
                .push_bind(&r.address_id)
                .push_bind(&r.address_text)
                .push_bind(&r.district)
                .push_bind(&r.phone)
                .push_bind(&r.payment)
                .push_bind(&r.payment_details)
                .push_bind(&r.delivery_date)
                .push_bind(&r.kind)
                .push_bind(r.bottles)
                .push_bind(&r.pump_id)
                .push_bind(r.pump_qty)
                .push_bind(r.price_total)
                .push_bind(r.price_per_bottle)
                .push_bind(r.is_org)
                .push_bind(&r.note)
                .push_bind(r.deposit)
                .push_bind(r.deposit_bottles)
                .push_bind(&r.courier_id)
                .push_bind(r.route_seq)
                .push_bind(&r.status)
                .push_bind(r.sent_at)
                .push_bind(r.received_at)
                .push_bind(r.viewed_at)
                .push_bind(r.delivered_at)
                .push_bind(&r.created_by)
                .push_bind(r.created_at)
                .push_bind(r.updated_at)
                .push_bind(r.deleted);
        });
        qb.push(" ON CONFLICT (id) DO UPDATE SET address_id=EXCLUDED.address_id, address_text=EXCLUDED.address_text, district=EXCLUDED.district, phone=EXCLUDED.phone, payment=EXCLUDED.payment, payment_details=EXCLUDED.payment_details, delivery_date=EXCLUDED.delivery_date, kind=EXCLUDED.kind, bottles=EXCLUDED.bottles, pump_id=EXCLUDED.pump_id, pump_qty=EXCLUDED.pump_qty, price_total=EXCLUDED.price_total, price_per_bottle=EXCLUDED.price_per_bottle, is_org=EXCLUDED.is_org, note=EXCLUDED.note, deposit=EXCLUDED.deposit, deposit_bottles=EXCLUDED.deposit_bottles, courier_id=EXCLUDED.courier_id, route_seq=EXCLUDED.route_seq, status=EXCLUDED.status, sent_at=EXCLUDED.sent_at, received_at=EXCLUDED.received_at, viewed_at=EXCLUDED.viewed_at, delivered_at=EXCLUDED.delivered_at, created_by=EXCLUDED.created_by, created_at=EXCLUDED.created_at, updated_at=EXCLUDED.updated_at, deleted=EXCLUDED.deleted");
        qb.build().execute(&mut *tx).await?;
    }

    for chunk in data.expenses.chunks(300) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("INSERT INTO app.expenses (id,user_id,amount,purpose,date,created_at,updated_at,deleted) ");
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(&r.id)
                .push_bind(&r.user_id)
                .push_bind(r.amount)
                .push_bind(&r.purpose)
                .push_bind(&r.date)
                .push_bind(r.created_at)
                .push_bind(r.updated_at)
                .push_bind(r.deleted);
        });
        qb.push(" ON CONFLICT (id) DO UPDATE SET user_id=EXCLUDED.user_id, amount=EXCLUDED.amount, purpose=EXCLUDED.purpose, date=EXCLUDED.date, created_at=EXCLUDED.created_at, updated_at=EXCLUDED.updated_at, deleted=EXCLUDED.deleted");
        qb.build().execute(&mut *tx).await?;
    }

    for chunk in data.deductions.chunks(300) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("INSERT INTO app.deductions (id,user_id,amount,comment,date,created_at,updated_at,deleted) ");
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(&r.id)
                .push_bind(&r.user_id)
                .push_bind(r.amount)
                .push_bind(&r.comment)
                .push_bind(&r.date)
                .push_bind(r.created_at)
                .push_bind(r.updated_at)
                .push_bind(r.deleted);
        });
        qb.push(" ON CONFLICT (id) DO UPDATE SET user_id=EXCLUDED.user_id, amount=EXCLUDED.amount, comment=EXCLUDED.comment, date=EXCLUDED.date, created_at=EXCLUDED.created_at, updated_at=EXCLUDED.updated_at, deleted=EXCLUDED.deleted");
        qb.build().execute(&mut *tx).await?;
    }

    for chunk in data.shifts.chunks(300) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("INSERT INTO app.shifts (user_id,date,loaded_at,finished_at,updated_at) ");
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(&r.user_id)
                .push_bind(&r.date)
                .push_bind(r.loaded_at)
                .push_bind(r.finished_at)
                .push_bind(r.updated_at);
        });
        qb.push(" ON CONFLICT (user_id,date) DO UPDATE SET loaded_at=EXCLUDED.loaded_at, finished_at=EXCLUDED.finished_at, updated_at=EXCLUDED.updated_at");
        qb.build().execute(&mut *tx).await?;
    }

    for (key, value, updated_at) in &data.settings {
        sqlx::query("INSERT INTO app.settings (key,value,updated_at) VALUES ($1,$2,$3) ON CONFLICT (key) DO UPDATE SET value=EXCLUDED.value, updated_at=EXCLUDED.updated_at")
            .bind(key)
            .bind(value)
            .bind(updated_at)
            .execute(&mut *tx)
            .await?;
    }

    for (login, hash, updated_at) in &data.admin_auth {
        sqlx::query("INSERT INTO app.admin_auth (login,password_hash,updated_at) VALUES ($1,$2,$3) ON CONFLICT (login) DO UPDATE SET password_hash=EXCLUDED.password_hash, updated_at=EXCLUDED.updated_at")
            .bind(login)
            .bind(hash)
            .bind(updated_at)
            .execute(&mut *tx)
            .await?;
    }

    for (query, lat, lon, label, updated_at) in &data.geocode {
        sqlx::query("INSERT INTO app.geocode_cache (query,lat,lon,label,updated_at) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (query) DO UPDATE SET lat=EXCLUDED.lat, lon=EXCLUDED.lon, label=EXCLUDED.label, updated_at=EXCLUDED.updated_at")
            .bind(query)
            .bind(lat)
            .bind(lon)
            .bind(label)
            .bind(updated_at)
            .execute(&mut *tx)
            .await?;
    }

    for chunk in data.audit.chunks(300) {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("INSERT INTO app.audit (at,user_id,user_name,entity,entity_id,action,details) ");
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(r.at)
                .push_bind(&r.user_id)
                .push_bind(&r.user_name)
                .push_bind(&r.entity)
                .push_bind(&r.entity_id)
                .push_bind(&r.action)
                .push_bind(&r.details);
        });
        qb.build().execute(&mut *tx).await?;
    }

    sqlx::query(
        "UPDATE app.meta SET value = GREATEST(COALESCE(NULLIF(value,''),'0')::bigint, $1)::text WHERE key = 'rev'",
    )
    .bind(data.old_rev)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    let counts: HashMap<&str, i64> = {
        let mut map = HashMap::new();
        for table in ["users", "districts", "pumps", "addresses", "orders", "expenses", "deductions", "shifts", "settings", "audit"] {
            let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM app.{table}"))
                .fetch_one(pool)
                .await?;
            map.insert(table, n);
        }
        map
    };
    println!(
        "импортировано: users={}, districts={}, pumps={}, addresses={}, orders={}, expenses={}, deductions={}, shifts={}, settings={}, audit={}",
        counts["users"], counts["districts"], counts["pumps"], counts["addresses"], counts["orders"],
        counts["expenses"], counts["deductions"], counts["shifts"], counts["settings"], counts["audit"]
    );
    Ok(())
}
