mod address;
mod geocode;
mod models;
mod nearby;
mod osrm;
mod parser;
mod positioned;
mod settings;
mod store;
mod tsp;

mod plan;
mod service;

pub use models::*;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub(crate) const USER_AGENT: &str = "RouteSort/0.1 (address route sorter)";

#[derive(Clone, Debug, Default)]
pub(crate) struct Resolved {
    pub query: String,
    pub point: Option<Point>,
    pub err: Option<geocode::GeocodeError>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Entry {
    pub row: Row,
    pub number: String,
    pub extra: bool,
    pub res: Resolved,
    pub status: String,
    pub note: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Stop {
    pub point: Point,
    pub entries: Vec<usize>,
}

pub(crate) struct ServiceState {
    pub group_radius: i32,
    pub return_to_depot: bool,
    pub places: Vec<String>,
    pub settings_path: PathBuf,
    pub bias: Option<Point>,
}

pub struct RouteSort {
    pub(crate) store: Arc<Mutex<store::Store>>,
    pub(crate) state: Arc<Mutex<ServiceState>>,
    pub(crate) geo: Arc<geocode::Client>,
    pub(crate) osrm: Arc<osrm::Client>,
    pub(crate) op: tokio::sync::Mutex<()>,
}

impl RouteSort {
    // data_dir is <app_data>/routesort: route-sort.db and geocoder.json live there.
    pub fn new(data_dir: &std::path::Path) -> Result<Self, String> {
        std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
        let store = store::Store::open(&data_dir.join("route-sort.db"))?;
        let cfg = settings::load_settings(data_dir);
        let geo = geocode::Client::new(USER_AGENT);
        geo.set_key(&cfg.geoapify_key);
        let state = ServiceState {
            group_radius: cfg.group_radius,
            return_to_depot: cfg.return_to_depot,
            places: cfg.places,
            settings_path: data_dir.join("geocoder.json"),
            bias: None,
        };
        Ok(RouteSort {
            store: Arc::new(Mutex::new(store)),
            state: Arc::new(Mutex::new(state)),
            geo: Arc::new(geo),
            osrm: Arc::new(osrm::Client::new(USER_AGENT)),
            op: tokio::sync::Mutex::new(()),
        })
    }

    // Preview parses pasted text without geocoding.
    pub fn preview(&self, text: &str) -> serde_json::Value {
        let rows = parser::parse(text);
        let mut res = PreviewResult {
            total_lines: rows.len() as i32,
            ..Default::default()
        };
        for r in &rows {
            if r.empty {
                res.empty_count += 1;
            } else {
                res.address_count += 1;
            }
        }
        res.rows = rows;
        serde_json::to_value(res).unwrap_or(serde_json::Value::Null)
    }

    pub fn list_synonyms(&self) -> Result<Vec<serde_json::Value>, String> {
        let list = {
            let s = self.store.lock().map_err(|e| e.to_string())?;
            s.list_synonyms()?
        };
        Ok(list
            .into_iter()
            .map(|v| serde_json::to_value(v).unwrap_or(serde_json::Value::Null))
            .collect())
    }

    pub fn save_synonym(&self, original: &str, corrected: &str) -> Result<(), String> {
        let s = self.store.lock().map_err(|e| e.to_string())?;
        s.save_synonym(original, corrected)
    }

    pub fn update_synonym(&self, original: &str, corrected: &str) -> Result<(), String> {
        let s = self.store.lock().map_err(|e| e.to_string())?;
        s.update_synonym(original, corrected)
    }

    pub fn delete_synonym(&self, original: &str) -> Result<(), String> {
        let s = self.store.lock().map_err(|e| e.to_string())?;
        s.delete_synonym(original)
    }
}
