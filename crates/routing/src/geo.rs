use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::Mutex;

use crate::cache::GeoCache;
use crate::models::Point;

const DEFAULT_GEOAPIFY_URL: &str = "https://api.geoapify.com/v1/geocode/search";
const DEFAULT_NOMINATIM_URL: &str = "https://nominatim.openstreetmap.org/search";
pub const GEOCODER_USER_AGENT: &str = "WaterDelivery/0.1 (route planner)";
const NOMINATIM_INTERVAL: Duration = Duration::from_millis(1100);
const GEOAPIFY_INTERVAL: Duration = Duration::from_millis(250);
const GEO_HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const NOMINATIM_LIMIT: usize = 5;
const GEOAPIFY_LIMIT: usize = 5;
const GEO_BODY_LIMIT: usize = 4 << 20;

/// Ошибка геокодера.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeoError {
    NotFound,
    Http(u16),
    Other(String),
}

impl fmt::Display for GeoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GeoError::NotFound => write!(f, "адрес не найден"),
            GeoError::Http(code) => write!(f, "geocoder: http {}", code),
            GeoError::Other(msg) => write!(f, "{}", msg),
        }
    }
}

impl std::error::Error for GeoError {}

/// Ищет координаты по одному варианту запроса. Возвращает точку с
/// `confident=false`, если найдено неточно, и `GeoError::NotFound`, если не найдено.
pub trait GeoResolver: Send + Sync {
    fn resolve(
        &self,
        query: &str,
        city: &str,
    ) -> impl Future<Output = Result<Point, GeoError>> + Send;
}

pub fn normalize_geo_key(s: &str) -> String {
    let s = s.trim().to_lowercase().replace('ё', "е");
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn city_key(s: &str) -> String {
    let s = s.trim().to_lowercase().replace('ё', "е");
    let mapped: String = s
        .chars()
        .map(|c| match c {
            '.' | ',' | '-' | '(' | ')' | '"' | '\'' => ' ',
            _ => c,
        })
        .collect();
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

const STREET_TYPE_WORDS: &[&str] = &[
    "улица",
    "проспект",
    "переулок",
    "бульвар",
    "площадь",
    "шоссе",
    "проезд",
    "набережная",
    "микрорайон",
    "квартал",
    "район",
    "поселок",
    "город",
    "село",
    "деревня",
    "станция",
    "корпус",
    "квартира",
    "строение",
    "владение",
];

fn meaningful_words(s: &str) -> Vec<String> {
    city_key(s)
        .split_whitespace()
        .filter(|w| {
            w.chars().count() >= 4
                && !STREET_TYPE_WORDS.contains(w)
                && !w.chars().any(|c| c.is_numeric())
        })
        .map(|w| w.to_string())
        .collect()
}

/// Совпадение города по целым словам (пустое значение подходит).
pub fn city_matches(resolved: &str, expected: &str) -> bool {
    if expected.is_empty() || resolved.is_empty() {
        return true;
    }
    let a: Vec<String> = city_key(resolved)
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let b: Vec<String> = city_key(expected)
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    if a.is_empty() || b.is_empty() {
        return true;
    }
    if a.join(" ") == b.join(" ") {
        return true;
    }
    a.iter().any(|x| b.iter().any(|y| x == y))
}

fn field_matches(field: &str, expected: &str) -> bool {
    if field.is_empty() {
        return false;
    }
    city_matches(field, expected)
}

fn street_relevant(query: &str, street: &str, name: &str) -> bool {
    let part = match query.rfind(',') {
        Some(i) => &query[..i],
        None => query,
    };
    let tokens = meaningful_words(part);
    if tokens.is_empty() {
        return true;
    }
    let hay = city_key(&format!("{} {}", street, name));
    tokens.iter().any(|t| hay.contains(t.as_str()))
}

fn query_has_house_number(query: &str) -> bool {
    query.chars().any(|c| c.is_numeric())
}

fn first_non_empty(values: &[&str]) -> String {
    for v in values {
        if !v.is_empty() {
            return v.to_string();
        }
    }
    String::new()
}

#[derive(Debug, Clone, Deserialize, Default)]
struct GeoapifyItem {
    #[serde(default)]
    lat: f64,
    #[serde(default)]
    lon: f64,
    #[serde(default)]
    formatted: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    result_type: String,
    #[serde(default)]
    street: String,
    #[serde(default)]
    housenumber: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    town: String,
    #[serde(default)]
    village: String,
    #[serde(default)]
    municipality: String,
    #[serde(default)]
    district: String,
    #[serde(default)]
    suburb: String,
    #[serde(default)]
    county: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    country_code: String,
}

impl GeoapifyItem {
    fn address_level(&self) -> bool {
        if !self.street.is_empty() || !self.housenumber.is_empty() {
            return true;
        }
        match self.result_type.as_str() {
            "city" | "county" | "state" | "country" | "region" | "locality" => false,
            _ => !self.result_type.is_empty() || !self.name.is_empty(),
        }
    }

    fn in_city(&self, city: &str) -> bool {
        field_matches(&self.city, city)
            || field_matches(&self.town, city)
            || field_matches(&self.village, city)
            || field_matches(&self.municipality, city)
            || field_matches(&self.suburb, city)
            || field_matches(&self.district, city)
            || field_matches(&self.county, city)
            || field_matches(&self.state, city)
    }
}

#[derive(Debug, Deserialize, Default)]
struct NominatimAddress {
    #[serde(default)]
    house_number: String,
    #[serde(default)]
    road: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    town: String,
    #[serde(default)]
    village: String,
    #[serde(default)]
    municipality: String,
    #[serde(default)]
    city_district: String,
    #[serde(default)]
    county: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    country: String,
    #[serde(default)]
    country_code: String,
}

#[derive(Debug, Deserialize, Default)]
struct NominatimItem {
    #[serde(default)]
    lat: String,
    #[serde(default)]
    lon: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    address: NominatimAddress,
}

impl NominatimItem {
    fn point(&self) -> Option<Point> {
        let lat = self.lat.parse::<f64>().ok()?;
        let lon = self.lon.parse::<f64>().ok()?;
        Some(Point {
            lat,
            lon,
            label: self.display_name.clone(),
            city: first_non_empty(&[
                &self.address.city,
                &self.address.town,
                &self.address.village,
                &self.address.municipality,
            ]),
            country: self.address.country.clone(),
            country_code: self.address.country_code.to_lowercase(),
            confident: false,
        })
    }

    fn in_city(&self, city: &str) -> bool {
        field_matches(&self.address.city, city)
            || field_matches(&self.address.town, city)
            || field_matches(&self.address.village, city)
            || field_matches(&self.address.municipality, city)
            || field_matches(&self.address.city_district, city)
            || field_matches(&self.address.county, city)
            || field_matches(&self.address.state, city)
    }
}

fn pick_geoapify_results(
    query: &str,
    city: &str,
    results: &[GeoapifyItem],
) -> (Option<Point>, Option<Point>) {
    let mut best = None;
    let mut fallback = None;
    let has_house = query_has_house_number(query);
    for it in results {
        if it.lat == 0.0 && it.lon == 0.0 {
            continue;
        }
        if !it.address_level() || !street_relevant(query, &it.street, &it.name) {
            continue;
        }
        let label = if it.formatted.is_empty() {
            format!("{} {}", it.street, it.housenumber).trim().to_string()
        } else {
            it.formatted.clone()
        };
        let mut p = Point {
            lat: it.lat,
            lon: it.lon,
            label,
            city: first_non_empty(&[
                &it.city,
                &it.town,
                &it.village,
                &it.municipality,
                &it.suburb,
                &it.district,
            ]),
            country: it.country.clone(),
            country_code: it.country_code.to_lowercase(),
            confident: false,
        };
        let city_ok = city.is_empty() || it.in_city(city);
        if fallback.is_none() && city_ok {
            fallback = Some(p.clone());
        }
        if city_ok && (!has_house || !it.housenumber.is_empty()) {
            p.confident = true;
            best = Some(p);
            return (best, fallback);
        }
    }
    (best, fallback)
}

fn pick_nominatim_results(
    query: &str,
    city: &str,
    items: &[NominatimItem],
) -> (Option<Point>, Option<Point>) {
    let mut fallback = None;
    let has_house = query_has_house_number(query);
    for it in items {
        let Some(mut p) = it.point() else {
            continue;
        };
        if p.lat == 0.0 && p.lon == 0.0 {
            continue;
        }
        if fallback.is_none() {
            fallback = Some(p.clone());
        }
        let city_ok = city.is_empty() || it.in_city(city);
        let house_ok = !has_house || !it.address.house_number.is_empty();
        if !city_ok || !house_ok {
            continue;
        }
        if !street_relevant(query, &it.address.road, &it.display_name) {
            continue;
        }
        p.confident = true;
        return (Some(p), fallback);
    }
    (None, fallback)
}

/// Геокодер: Geoapify (если есть ключ) → Nominatim fallback.
pub struct GeoClient {
    geoapify_url: String,
    nominatim_url: String,
    geoapify_key: String,
    user_agent: String,
    http: reqwest::Client,
    cache: Option<Arc<dyn GeoCache>>,
    last_nomi: Mutex<Option<Instant>>,
    last_geo: Mutex<Option<Instant>>,
}

impl GeoClient {
    pub fn new(cache: Option<Arc<dyn GeoCache>>, geoapify_key: &str) -> Self {
        let mut key = geoapify_key.trim().to_string();
        if key.is_empty() {
            key = std::env::var("GEOAPIFY_API_KEY")
                .unwrap_or_default()
                .trim()
                .to_string();
        }
        let user_agent = GEOCODER_USER_AGENT.to_string();
        let http = build_client(GEO_HTTP_TIMEOUT, &user_agent);
        Self {
            geoapify_url: DEFAULT_GEOAPIFY_URL.into(),
            nominatim_url: DEFAULT_NOMINATIM_URL.into(),
            geoapify_key: key,
            user_agent,
            http,
            cache,
            last_nomi: Mutex::new(None),
            last_geo: Mutex::new(None),
        }
    }

    pub fn with_geoapify_url(mut self, url: impl Into<String>) -> Self {
        self.geoapify_url = url.into();
        self
    }

    pub fn with_nominatim_url(mut self, url: impl Into<String>) -> Self {
        self.nominatim_url = url.into();
        self
    }

    pub fn with_user_agent(mut self, ua: impl Into<String>) -> Self {
        self.user_agent = ua.into();
        self.http = build_client(GEO_HTTP_TIMEOUT, &self.user_agent);
        self
    }

    pub fn with_cache(mut self, cache: Arc<dyn GeoCache>) -> Self {
        self.cache = Some(cache);
        self
    }

    fn cached(&self, key: &str) -> Option<Point> {
        let cache = self.cache.as_ref()?;
        let mut p = cache.get(key)?;
        p.confident = true;
        Some(p)
    }

    fn store(&self, key: &str, point: &Point) {
        if let Some(cache) = self.cache.as_ref() {
            cache.put(key, point);
        }
    }

    async fn geoapify(
        &self,
        query: &str,
        city: &str,
    ) -> (Option<Point>, Option<Point>, Option<GeoError>) {
        let base = if self.geoapify_url.is_empty() {
            DEFAULT_GEOAPIFY_URL
        } else {
            &self.geoapify_url
        };
        let Ok(mut url) = reqwest::Url::parse(base) else {
            return (
                None,
                None,
                Some(GeoError::Other("geocoder: bad url".into())),
            );
        };
        {
            let mut pairs = url.query_pairs_mut();
            pairs
                .append_pair("text", query)
                .append_pair("format", "json")
                .append_pair("limit", &GEOAPIFY_LIMIT.to_string())
                .append_pair("lang", "ru")
                .append_pair("apiKey", &self.geoapify_key);
        }
        let data = match self.get(url.as_str(), &self.last_geo, GEOAPIFY_INTERVAL).await {
            Ok(d) => d,
            Err(e) => return (None, None, Some(e)),
        };
        let out: GeoapifyResponse = match serde_json::from_slice(&data) {
            Ok(v) => v,
            Err(e) => return (None, None, Some(GeoError::Other(e.to_string()))),
        };
        let (best, fallback) = pick_geoapify_results(query, city, &out.results);
        (best, fallback, None)
    }

    async fn nominatim(
        &self,
        query: &str,
        city: &str,
    ) -> (Option<Point>, Option<Point>, Option<GeoError>) {
        let base = if self.nominatim_url.is_empty() {
            DEFAULT_NOMINATIM_URL
        } else {
            &self.nominatim_url
        };
        let Ok(mut url) = reqwest::Url::parse(base) else {
            return (
                None,
                None,
                Some(GeoError::Other("geocoder: bad url".into())),
            );
        };
        {
            let mut pairs = url.query_pairs_mut();
            pairs
                .append_pair("format", "json")
                .append_pair("addressdetails", "1")
                .append_pair("limit", &NOMINATIM_LIMIT.to_string())
                .append_pair("accept-language", "ru")
                .append_pair("q", query);
        }
        let data = match self
            .get(url.as_str(), &self.last_nomi, NOMINATIM_INTERVAL)
            .await
        {
            Ok(d) => d,
            Err(e) => return (None, None, Some(e)),
        };
        let out: Vec<NominatimItem> = match serde_json::from_slice(&data) {
            Ok(v) => v,
            Err(e) => return (None, None, Some(GeoError::Other(e.to_string()))),
        };
        let (best, fallback) = pick_nominatim_results(query, city, &out);
        (best, fallback, None)
    }

    async fn get(
        &self,
        url: &str,
        last: &Mutex<Option<Instant>>,
        interval: Duration,
    ) -> Result<Vec<u8>, GeoError> {
        gate(last, interval).await;
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| GeoError::Other(e.to_string()))?;
        if resp.status().as_u16() != 200 {
            return Err(GeoError::Http(resp.status().as_u16()));
        }
        let mut data = resp
            .bytes()
            .await
            .map_err(|e| GeoError::Other(e.to_string()))?
            .to_vec();
        if data.len() > GEO_BODY_LIMIT {
            data.truncate(GEO_BODY_LIMIT);
        }
        Ok(data)
    }
}

#[derive(Debug, Deserialize, Default)]
struct GeoapifyResponse {
    #[serde(default)]
    results: Vec<GeoapifyItem>,
}

impl GeoResolver for GeoClient {
    async fn resolve(&self, query: &str, city: &str) -> Result<Point, GeoError> {
        let query = query.trim();
        if query.is_empty() {
            return Err(GeoError::NotFound);
        }
        let key = normalize_geo_key(query);
        if let Some(p) = self.cached(&key) {
            return Ok(p);
        }

        let mut fallback: Option<Point> = None;
        let mut last_err: Option<GeoError> = None;

        if !self.geoapify_key.is_empty() {
            let (p, fb, err) = self.geoapify(query, city).await;
            if let Some(p) = p {
                self.store(&key, &p);
                return Ok(p);
            }
            if let Some(fb) = fb {
                fallback = Some(fb);
            }
            if let Some(e) = err {
                last_err = Some(e);
            }
        }

        let (p, fb, err) = self.nominatim(query, city).await;
        if let Some(p) = p {
            self.store(&key, &p);
            return Ok(p);
        }
        if fallback.is_none() {
            fallback = fb;
        }
        if let Some(e) = err {
            last_err = Some(e);
        }
        if let Some(mut f) = fallback {
            f.confident = false;
            return Ok(f);
        }
        if let Some(e) = last_err {
            return Err(e);
        }
        Err(GeoError::NotFound)
    }
}

async fn gate(last: &Mutex<Option<Instant>>, interval: Duration) {
    let mut guard = last.lock().await;
    if let Some(prev) = *guard {
        let elapsed = prev.elapsed();
        if interval > elapsed {
            tokio::time::sleep(interval - elapsed).await;
        }
    }
    *guard = Some(Instant::now());
}

fn build_client(timeout: Duration, user_agent: &str) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(timeout)
        .user_agent(user_agent)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}
