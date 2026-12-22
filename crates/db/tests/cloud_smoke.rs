use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

fn client_url() -> String {
    let host = std::env::var("WD_DB_HOST").expect("WD_DB_HOST");
    let password = std::env::var("WD_CLIENT_PASSWORD").expect("WD_CLIENT_PASSWORD");
    format!("postgresql://wd_client:{password}@{host}:5432/waterdelivery?sslmode=prefer")
}

fn admin_password() -> String {
    std::env::var("WD_ADMIN_PASSWORD").expect("WD_ADMIN_PASSWORD")
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

#[tokio::test]
#[ignore]
async fn cloud_rpc_smoke() {
    let pool = wd_db::connect(&client_url()).await.expect("connect");

    let health = wd_db::health(&pool).await.expect("health");
    assert_eq!(health["ok"], true);
    assert_eq!(health["service"], "waterdelivery");

    let login = wd_db::login_admin(&pool, "admin", &admin_password()).await.expect("login");
    let admin_token = login["token"].as_str().expect("token").to_string();
    assert_eq!(login["me"]["roles"][0], "admin");

    let snap = wd_db::snapshot(&pool, &admin_token).await.expect("snapshot");
    assert!(snap["rev"].as_i64().unwrap_or(0) > 0);
    assert!(snap["orders"].as_array().unwrap().len() > 0);
    assert!(snap["addresses"].as_array().unwrap().len() > 0);
    assert_eq!(snap["me"]["id"], "u-admin");

    let stamp = now_ms();
    let courier_name = format!("Тест Курьер {stamp}");
    let order_id = format!("test-order-{stamp}");

    let res = wd_db::sync(
        &pool,
        &admin_token,
        &json!([
            {"entity":"user_create","data":{"id":format!("test-courier-{stamp}"),"name":courier_name,"roles":["courier"],"ratePerBottle":50}},
            {"entity":"order","data":{
                "id":order_id,"addressText":"Тестовая 1","district":"Тест","phone":"+79990000000",
                "payment":"cash","deliveryDate":"2026-12-21","kind":"water","bottles":2,
                "priceTotal":550,"status":"assigned","courierId":format!("test-courier-{stamp}"),
                "updatedAt":stamp
            }}
        ]),
    )
    .await
    .expect("admin sync");
    assert_eq!(res["ok"], true, "{res}");

    let req = wd_db::request_access(&pool, &courier_name, "test-device", "desktop").await.expect("request");
    let user_id = req["userId"].as_str().unwrap().to_string();
    let poll_token = req["pollToken"].as_str().unwrap().to_string();

    let approve = wd_db::admin_approve(&pool, &admin_token, &json!({"userId": user_id, "roles":["courier"]}))
        .await
        .expect("approve");
    assert_eq!(approve["ok"], true);

    let poll = wd_db::poll_access(&pool, &user_id, &poll_token).await.expect("poll");
    assert_eq!(poll["status"], "approved", "{poll}");
    let courier_token = poll["token"].as_str().unwrap().to_string();

    let res = wd_db::sync(
        &pool,
        &courier_token,
        &json!([{"entity":"order","data":{
            "id":order_id,"status":"delivered","payment":"cash","note":"доставлено",
            "viewedAt":stamp,"deliveredAt":stamp,"updatedAt":stamp + 10
        }}]),
    )
    .await
    .expect("courier sync");
    assert_eq!(res["ok"], true, "{res}");
    let delivered = res["snapshot"]["orders"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == order_id.as_str())
        .expect("order in snapshot");
    assert_eq!(delivered["status"], "delivered");
    assert_eq!(delivered["note"], "доставлено");

    let res = wd_db::sync(
        &pool,
        &courier_token,
        &json!([{"entity":"setting","data":{"key":"deposit","value":"1"}}]),
    )
    .await
    .expect("courier forbidden");
    assert_eq!(res["ok"], false);
    assert!(res["error"].as_str().unwrap().contains("нет прав"), "{res}");

    let res = wd_db::sync(
        &pool,
        &admin_token,
        &json!([
            {"entity":"order","data":{"id":order_id,"status":"delivered","deleted":true,"updatedAt":stamp + 20}},
            {"entity":"user","data":{"id":user_id,"deleted":true}}
        ]),
    )
    .await
    .expect("cleanup");
    assert_eq!(res["ok"], true, "{res}");

    let history = wd_db::orders_history(&pool, &admin_token).await.expect("history");
    assert_eq!(history["ok"], true);
    let audit = wd_db::audit(&pool, &admin_token).await.expect("audit");
    assert_eq!(audit["ok"], true);
    let _: Value = snap;
}
