use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::models::Settings;
use super::RouteSort;

const SETTINGS_FILE: &str = "geocoder.json";
const DEFAULT_GROUP_RADIUS: i32 = 100;

#[derive(Serialize, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct FileSettings {
    geoapify_key: Option<String>,
    group_radius: Option<i32>,
    return_to_depot: Option<bool>,
    places: Option<Vec<String>>,
}

pub(crate) fn settings_file_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join(SETTINGS_FILE)
}

// loadSettings reads local settings. The API key is never compiled into the binary.
pub(crate) fn load_settings(data_dir: &Path) -> Settings {
    let mut st = Settings {
        geoapify_key: std::env::var("GEOAPIFY_API_KEY")
            .unwrap_or_default()
            .trim()
            .to_string(),
        group_radius: DEFAULT_GROUP_RADIUS,
        return_to_depot: true,
        places: Vec::new(),
    };
    let b = match std::fs::read(settings_file_path(data_dir)) {
        Ok(b) => b,
        Err(_) => return st,
    };
    let f: FileSettings = match serde_json::from_slice(&b) {
        Ok(f) => f,
        Err(_) => return st,
    };
    if st.geoapify_key.is_empty() {
        st.geoapify_key = f.geoapify_key.unwrap_or_default().trim().to_string();
    }
    if let Some(r) = f.group_radius {
        st.group_radius = clamp_group_radius(r);
    }
    if let Some(b) = f.return_to_depot {
        st.return_to_depot = b;
    }
    st.places = clean_places(&f.places.unwrap_or_default());
    st
}

pub(crate) fn clean_places(input: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(input.len());
    let mut seen: HashSet<String> = HashSet::new();
    for p in input {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        let key = p.to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        out.push(p.to_string());
    }
    out
}

pub(crate) fn clamp_group_radius(m: i32) -> i32 {
    if m < 0 {
        return 0;
    }
    if m > 1000 {
        return 1000;
    }
    m
}

impl RouteSort {
    // GetSettings returns the current settings.
    pub fn get_settings(&self) -> serde_json::Value {
        let key = self.geo.key();
        let st = match self.state.lock() {
            Ok(s) => Settings {
                geoapify_key: key,
                group_radius: s.group_radius,
                return_to_depot: s.return_to_depot,
                places: clean_places(&s.places),
            },
            Err(_) => Settings {
                geoapify_key: key,
                ..Default::default()
            },
        };
        serde_json::to_value(st).unwrap_or(serde_json::Value::Null)
    }

    // SaveSettings persists the settings locally and applies them right away.
    pub fn save_settings(&self, settings: serde_json::Value) -> Result<(), String> {
        let st: Settings = serde_json::from_value(settings).map_err(|e| e.to_string())?;
        let key = st.geoapify_key.trim().to_string();
        let radius = clamp_group_radius(st.group_radius);
        let places = clean_places(&st.places);
        let file = FileSettings {
            geoapify_key: Some(key.clone()),
            group_radius: Some(radius),
            return_to_depot: Some(st.return_to_depot),
            places: Some(places.clone()),
        };
        let mut b = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        b.push('\n');
        {
            let mut guard = self.state.lock().map_err(|e| e.to_string())?;
            let path = guard.settings_path.clone();
            std::fs::write(&path, b.as_bytes()).map_err(|e| e.to_string())?;
            guard.group_radius = radius;
            guard.return_to_depot = st.return_to_depot;
            guard.places = places;
        }
        self.geo.set_key(&key);
        Ok(())
    }
}
