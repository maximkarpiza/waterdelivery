use std::collections::HashMap;

use serde::{Deserialize, Deserializer, Serialize};

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero_i32(v: &i32) -> bool {
    *v == 0
}

pub(crate) fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

// Row is one line of the pasted text.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Row {
    pub index: i32,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub position: i32,
    pub address: String,
    pub qty: i32,
    pub empty: bool,
}

// Point is a resolved coordinate.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
    pub label: String,
    pub city: String,
    pub country: String,
    pub country_code: String,
    #[serde(skip_serializing_if = "is_false")]
    pub confident: bool,
}

// LatLng is a map polyline vertex.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LatLng {
    pub lat: f64,
    pub lon: f64,
}

// PreviewResult describes the parsed pasted text before geocoding.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PreviewResult {
    pub rows: Vec<Row>,
    pub total_lines: i32,
    pub empty_count: i32,
    pub address_count: i32,
}

// SortRow is a row in the sorted result table.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SortRow {
    pub number: String,
    pub index: i32,
    pub extra: bool,
    pub address: String,
    pub query: String,
    pub qty: i32,
    pub lat: f64,
    pub lon: f64,
    pub label: String,
    pub status: String,
    pub note: String,
    pub leg_duration: f64,
    pub leg_distance: f64,
    #[serde(skip_serializing_if = "is_false")]
    pub same_visit: bool,
}

// Extra is an address the user adds after a source line.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Extra {
    pub anchor: i32,
    pub address: String,
}

// SortRequest is the input of Service.Sort.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SortRequest {
    #[serde(deserialize_with = "null_as_default")]
    pub text: String,
    #[serde(deserialize_with = "null_as_default")]
    pub depot: String,
    #[serde(deserialize_with = "null_as_default")]
    pub city: String,
    #[serde(deserialize_with = "null_as_default")]
    pub overrides: HashMap<String, String>,
    #[serde(deserialize_with = "null_as_default")]
    pub extras: Vec<Extra>,
    pub group_radius: Option<i32>,
    pub return_to_depot: Option<bool>,
}

// Settings are persisted next to the database and are not part of the repo.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub geoapify_key: String,
    pub group_radius: i32,
    pub return_to_depot: bool,
    pub places: Vec<String>,
}

// PlanOrder is one address to deliver in a run.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanOrder {
    pub address: String,
    pub qty: i32,
    pub number: String,
    pub index: i32,
    pub extra: bool,
    #[serde(skip_serializing_if = "is_zero_i32")]
    pub position: i32,
}

// PlanRequest describes one run.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanRequest {
    #[serde(deserialize_with = "null_as_default")]
    pub orders: Vec<PlanOrder>,
    #[serde(deserialize_with = "null_as_default")]
    pub start: String,
    #[serde(deserialize_with = "null_as_default")]
    pub end: String,
    #[serde(deserialize_with = "null_as_default")]
    pub load: i32,
    #[serde(deserialize_with = "null_as_default")]
    pub city: String,
    #[serde(deserialize_with = "null_as_default")]
    pub overrides: HashMap<String, String>,
    pub group_radius: Option<i32>,
}

// ReorderRequest is a run whose stop order was changed by hand.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ReorderRequest {
    #[serde(deserialize_with = "null_as_default")]
    pub rows: Vec<SortRow>,
    #[serde(deserialize_with = "null_as_default")]
    pub start: String,
    #[serde(deserialize_with = "null_as_default")]
    pub end: String,
    #[serde(deserialize_with = "null_as_default")]
    pub city: String,
    #[serde(deserialize_with = "null_as_default")]
    pub overrides: HashMap<String, String>,
    pub group_radius: Option<i32>,
}

// PlanResult is one planned run plus the orders that did not fit.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanResult {
    pub start: Option<Point>,
    pub end: Option<Point>,
    pub rows: Vec<SortRow>,
    pub remaining: Vec<PlanOrder>,
    pub total_time: f64,
    pub total_dist: f64,
    pub geometry: Vec<LatLng>,
    pub message: String,
}

// SortResult is the output of Service.Sort.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SortResult {
    pub numbers: Vec<i32>,
    pub extra_numbers: Vec<String>,
    pub rows: Vec<SortRow>,
    pub total_time: f64,
    pub total_dist: f64,
    pub geometry: Vec<LatLng>,
    pub depot: Option<Point>,
    pub circular: bool,
    pub roundtrip: bool,
    pub garbage: bool,
    pub message: String,
}

// Progress is emitted on the "sort-progress" event.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Progress {
    pub stage: String,
    pub done: i32,
    pub total: i32,
    pub message: String,
}

// Synonym is a remembered address clarification.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Synonym {
    pub original: String,
    pub display: String,
    pub corrected: String,
}

// NormalizeKey collapses an address to a stable lookup key.
pub fn normalize_key(s: &str) -> String {
    let joined = s
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    joined.strip_suffix('.').unwrap_or(&joined).to_string()
}
