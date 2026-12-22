use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub permissions: BTreeMap<String, bool>,
    #[serde(default)]
    pub rate_per_bottle: f64,
    #[serde(default)]
    pub courier_id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub approved_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct District {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Pump {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub price: f64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub id: String,
    #[serde(default)]
    pub canonical: String,
    #[serde(default)]
    pub district_id: String,
    #[serde(default)]
    pub price_per_bottle: Option<f64>,
    #[serde(default)]
    pub is_org: bool,
    #[serde(default)]
    pub is_permanent: bool,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub balance: f64,
    #[serde(default)]
    pub phones: Vec<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Order {
    pub id: String,
    #[serde(default)]
    pub address_id: String,
    #[serde(default)]
    pub address_text: String,
    #[serde(default)]
    pub district: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub payment: String,
    #[serde(default)]
    pub payment_details: String,
    #[serde(default)]
    pub delivery_date: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub bottles: i32,
    #[serde(default)]
    pub pump_id: String,
    #[serde(default)]
    pub pump_qty: i32,
    #[serde(default)]
    pub price_total: f64,
    #[serde(default)]
    pub price_per_bottle: Option<f64>,
    #[serde(default)]
    pub is_org: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub deposit: f64,
    #[serde(default)]
    pub deposit_bottles: i32,
    #[serde(default)]
    pub courier_id: String,
    #[serde(default)]
    pub route_seq: i32,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub sent_at: i64,
    #[serde(default)]
    pub received_at: i64,
    #[serde(default)]
    pub viewed_at: i64,
    #[serde(default)]
    pub delivered_at: i64,
    #[serde(default)]
    pub created_by: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Expense {
    pub id: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub amount: f64,
    #[serde(default)]
    pub purpose: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Deduction {
    pub id: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub amount: f64,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Shift {
    pub user_id: String,
    pub date: String,
    #[serde(default)]
    pub loaded_at: i64,
    #[serde(default)]
    pub finished_at: i64,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(default)]
    pub rev: i64,
    #[serde(default)]
    pub server_time: i64,
    pub me: Option<User>,
    #[serde(default)]
    pub users: Vec<User>,
    #[serde(default)]
    pub districts: Vec<District>,
    #[serde(default)]
    pub pumps: Vec<Pump>,
    #[serde(default)]
    pub addresses: Vec<Address>,
    #[serde(default)]
    pub orders: Vec<Order>,
    #[serde(default)]
    pub expenses: Vec<Expense>,
    #[serde(default)]
    pub deductions: Vec<Deduction>,
    #[serde(default)]
    pub shifts: Vec<Shift>,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Mutation {
    pub entity: String,
    pub data: serde_json::Value,
}

fn is_zero(v: &i64) -> bool {
    *v == 0
}

fn is_false(v: &bool) -> bool {
    !*v
}

