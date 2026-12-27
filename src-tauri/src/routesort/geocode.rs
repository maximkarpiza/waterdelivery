use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::models::Point;

const DEFAULT_PHOTON_URL: &str = "https://photon.komoot.io/api/";
const DEFAULT_NOMINATIM_URL: &str = "https://nominatim.openstreetmap.org/search";
const DEFAULT_GEOAPIFY_URL: &str = "https://api.geoapify.com/v1/geocode/search";
const DEFAULT_AUTOCOMPLETE_URL: &str = "https://api.geoapify.com/v1/geocode/autocomplete";

const PHOTON_INTERVAL: Duration = Duration::from_millis(150);
const NOMINATIM_INTERVAL: Duration = Duration::from_millis(1100);
const GEOAPIFY_INTERVAL: Duration = Duration::from_millis(250);
const GEOAPIFY_TIMEOUT: Duration = Duration::from_secs(6);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

const PHOTON_LIMIT: i32 = 8;
const NOMINATIM_LIMIT: i32 = 5;
const GEOAPIFY_LIMIT: i32 = 5;
const SUGGEST_RADIUS: i32 = 50000;
const SUGGEST_NEAR_RADIUS: f64 = 80000.0;
const SUGGEST_CACHE_TTL: Duration = Duration::from_secs(300);
const SUGGEST_CACHE_SIZE: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub enum GeocodeError {
    NotFound,
    Failed(String),
}

impl fmt::Display for GeocodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GeocodeError::NotFound => write!(f, "address not found"),
            GeocodeError::Failed(s) => write!(f, "{s}"),
        }
    }
}

impl GeocodeError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, GeocodeError::NotFound)
    }
}

#[derive(Clone, Copy)]
enum Svc {
    Photon,
    Nomi,
    Geo,
}

struct SuggestEntry {
    at: Instant,
    points: Vec<Point>,
}

pub struct Client {
    pub(crate) photon_url: String,
    pub(crate) nominatim_url: String,
    pub(crate) geoapify_url: String,
    pub(crate) autocomplete_url: String,
    geoapify_key: Mutex<String>,
    pub(crate) user_agent: String,
    http: reqwest::Client,
    last_photon: tokio::sync::Mutex<Option<Instant>>,
    last_nomi: tokio::sync::Mutex<Option<Instant>>,
    last_geo: tokio::sync::Mutex<Option<Instant>>,
    centers: Mutex<HashMap<String, Point>>,
    suggest_cache: Mutex<HashMap<String, SuggestEntry>>,
}

impl Client {
    pub fn new(user_agent: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(DEFAULT_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Client {
            photon_url: DEFAULT_PHOTON_URL.to_string(),
            nominatim_url: DEFAULT_NOMINATIM_URL.to_string(),
            geoapify_url: DEFAULT_GEOAPIFY_URL.to_string(),
            autocomplete_url: DEFAULT_AUTOCOMPLETE_URL.to_string(),
            geoapify_key: Mutex::new(String::new()),
            user_agent: user_agent.to_string(),
            http,
            last_photon: tokio::sync::Mutex::new(None),
            last_nomi: tokio::sync::Mutex::new(None),
            last_geo: tokio::sync::Mutex::new(None),
            centers: Mutex::new(HashMap::new()),
            suggest_cache: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_key(&self, key: &str) {
        if let Ok(mut g) = self.geoapify_key.lock() {
            *g = key.to_string();
        }
    }

    pub fn key(&self) -> String {
        self.geoapify_key
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn has_key(&self) -> bool {
        self.geoapify_key
            .lock()
            .map(|g| !g.is_empty())
            .unwrap_or(false)
    }

    // GeocodeVariants tries every query variant with Geoapify first and only
    // then falls back to OpenStreetMap. The point is marked Confident only on
    // an exact match.
    pub async fn geocode_variants(
        &self,
        queries: &[String],
        city: &str,
        country_code: &str,
    ) -> Result<(Point, usize), GeocodeError> {
        if queries.is_empty() {
            return Err(GeocodeError::NotFound);
        }
        let mut city = city.trim().to_string();
        if city.is_empty() {
            city = expected_city(&queries[0]);
        }
        let country_code = country_code.trim().to_lowercase();

        let mut geo_fallback: Option<Point> = None;
        let mut geo_fallback_idx = 0usize;
        let mut gerr: Option<GeocodeError> = None;
        let has_key = self.has_key();
        if has_key {
            for (i, q) in queries.iter().enumerate() {
                let (p, fb, err) = self.geoapify(q, &city, &country_code).await;
                if let Some(mut p) = p {
                    p.confident = true;
                    return Ok((p, i));
                }
                if geo_fallback.is_none() && fb.is_some() {
                    geo_fallback = fb;
                    geo_fallback_idx = i;
                }
                if err.is_some() && gerr.is_none() {
                    gerr = err;
                }
            }
        }

        let mut fallback: Option<Point> = None;
        let mut fallback_idx = 0usize;
        let mut perr: Option<GeocodeError> = None;
        let osm_queries: Vec<(usize, &String)> = if has_key && queries.len() > 1 {
            vec![(queries.len() - 1, &queries[queries.len() - 1])]
        } else {
            queries.iter().enumerate().collect()
        };
        for (osm_idx, q) in osm_queries {
            if !has_key {
                let (p, fb, err) = self.photon(q, &city, &country_code).await;
                if let Some(mut p) = p {
                    p.confident = true;
                    return Ok((p, osm_idx));
                }
                if fallback.is_none() && fb.is_some() {
                    fallback = fb;
                    fallback_idx = osm_idx;
                }
                if err.is_some() && perr.is_none() {
                    perr = err;
                }
            }
            let (p, fb, err) = self.nominatim(q, &city, &country_code).await;
            if let Some(mut p) = p {
                p.confident = true;
                return Ok((p, osm_idx));
            }
            if fallback.is_none() && fb.is_some() {
                fallback = fb;
                fallback_idx = osm_idx;
            }
            if err.is_some() && perr.is_none() {
                perr = err;
            }
        }

        if let Some(p) = geo_fallback {
            return Ok((p, geo_fallback_idx));
        }
        if let Some(p) = fallback {
            if country_code.is_empty() {
                return Ok((p, fallback_idx));
            }
        }
        if let (Some(g), Some(p)) = (gerr, perr) {
            return Err(GeocodeError::Failed(format!(
                "geocode: geoapify: {}; nominatim: {}",
                g, p
            )));
        }
        Err(GeocodeError::NotFound)
    }

    // SuggestNear offers address candidates, biased towards city/near.
    pub async fn suggest_near(
        &self,
        text: &str,
        city: &str,
        near: Option<&Point>,
        limit: i32,
    ) -> Result<Vec<Point>, GeocodeError> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(vec![]);
        }
        let limit = if limit <= 0 || limit > 8 { 6 } else { limit };
        if let Some(cached) = self.cached_suggest(text, city, near, limit) {
            return Ok(cached);
        }

        if self.has_key() {
            let (points, gerr) = self.suggest_geoapify(text, city, near, limit).await;
            if !points.is_empty() {
                self.store_suggest(text, city, near, limit, &points);
                return Ok(points);
            }
            let (fallback, perr) =
                match self.suggest_photon_inner(text, city, near, limit).await {
                    Ok(pts) => (pts, None),
                    Err(e) => (Vec::new(), Some(e)),
                };
            if !fallback.is_empty() {
                self.store_suggest(text, city, near, limit, &fallback);
                return Ok(fallback);
            }
            if gerr.is_some() && perr.is_some() {
                return Err(gerr.unwrap());
            }
            self.store_suggest(text, city, near, limit, &[]);
            return Ok(vec![]);
        }

        let points = self.suggest_photon_inner(text, city, near, limit).await?;
        self.store_suggest(text, city, near, limit, &points);
        Ok(points)
    }

    // SuggestPhoton returns Photon candidates only.
    pub async fn suggest_photon(
        &self,
        text: &str,
        city: &str,
        near: Option<&Point>,
        limit: i32,
    ) -> Result<Vec<Point>, GeocodeError> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(vec![]);
        }
        let limit = if limit <= 0 || limit > 8 { 6 } else { limit };
        self.suggest_photon_inner(text, city, near, limit).await
    }

    async fn suggest_geoapify(
        &self,
        text: &str,
        city: &str,
        near: Option<&Point>,
        limit: i32,
    ) -> (Vec<Point>, Option<GeocodeError>) {
        let base = if self.autocomplete_url.is_empty() {
            DEFAULT_AUTOCOMPLETE_URL
        } else {
            &self.autocomplete_url
        };
        let mut u = format!(
            "{}?text={}&format=json&limit={}&lang=ru&apiKey={}",
            base,
            qesc(text),
            limit,
            qesc(&self.key())
        );
        let (mut center, mut has_center) = self.city_center(city).await;
        if let Some(n) = near {
            center = n.clone();
            has_center = true;
        }
        if has_center {
            u.push_str(&format!(
                "&filter=circle:{:.6},{:.6},{}",
                center.lon, center.lat, SUGGEST_RADIUS
            ));
        }
        let deadline = tokio::time::Instant::now() + GEOAPIFY_TIMEOUT;
        let mut attempt = timeout_at_opt(
            deadline,
            self.get(&u, Svc::Geo, GEOAPIFY_INTERVAL),
        )
        .await;
        if let Err(_e) = &attempt {
            tokio::time::sleep(Duration::from_millis(400)).await;
            attempt = timeout_at_opt(deadline, self.get(&u, Svc::Geo, GEOAPIFY_INTERVAL)).await;
        }
        let resp = match attempt {
            Ok(r) => r,
            Err(e) => return (vec![], Some(e)),
        };
        let out: GeoapifyResponse = match resp.json().await {
            Ok(v) => v,
            Err(e) => return (vec![], Some(GeocodeError::Failed(e.to_string()))),
        };
        let mut points: Vec<Point> = Vec::new();
        for it in out.results {
            if (it.lat == 0.0 && it.lon == 0.0) || it.formatted.is_empty() || !it.address_level() {
                continue;
            }
            if !city.is_empty() && !geoapify_in_city(&it, city) {
                continue;
            }
            points.push(Point {
                lat: it.lat,
                lon: it.lon,
                label: it.formatted.clone(),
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
            });
            if points.len() as i32 >= limit {
                break;
            }
        }
        (points, None)
    }

    async fn suggest_photon_inner(
        &self,
        text: &str,
        city: &str,
        near: Option<&Point>,
        limit: i32,
    ) -> Result<Vec<Point>, GeocodeError> {
        let base = if self.photon_url.is_empty() {
            DEFAULT_PHOTON_URL
        } else {
            &self.photon_url
        };
        let mut u = format!("{}?q={}&limit={}", base, qesc(text), PHOTON_LIMIT);
        if let Some(n) = near {
            u.push_str(&format!("&lat={:.6}&lon={:.6}", n.lat, n.lon));
        } else if let Some(center) = self.photon_city_center(city).await {
            u.push_str(&format!("&lat={:.6}&lon={:.6}", center.lat, center.lon));
        }
        let resp = self.get(&u, Svc::Photon, PHOTON_INTERVAL).await?;
        let out: PhotonResponse = resp
            .json()
            .await
            .map_err(|e| GeocodeError::Failed(e.to_string()))?;
        struct Scored {
            point: Point,
            dist: f64,
        }
        let mut items: Vec<Scored> = Vec::new();
        for f in &out.features {
            if f.geometry.coordinates.len() < 2 {
                continue;
            }
            let p = Point {
                lat: f.geometry.coordinates[1],
                lon: f.geometry.coordinates[0],
                city: first_non_empty(&[
                    &f.properties.city,
                    &f.properties.town,
                    &f.properties.village,
                    &f.properties.municipality,
                ]),
                country: f.properties.country.clone(),
                country_code: f.properties.country_code.to_lowercase(),
                ..Default::default()
            };
            let label = if !f.properties.street.is_empty() {
                let mut l = format!("{} {}", f.properties.street, f.properties.housenumber)
                    .trim()
                    .to_string();
                let town = first_non_empty(&[
                    &f.properties.city,
                    &f.properties.town,
                    &f.properties.village,
                ]);
                if !town.is_empty() {
                    l.push_str(", ");
                    l.push_str(&town);
                }
                l
            } else {
                f.properties.name.clone()
            };
            let p = Point { label, ..p };
            if p.label.is_empty() {
                continue;
            }
            if let Some(n) = near {
                if !n.country_code.is_empty()
                    && !p.country_code.is_empty()
                    && !p.country_code.eq_ignore_ascii_case(&n.country_code)
                {
                    continue;
                }
                let d = meters_between(n.lat, n.lon, p.lat, p.lon);
                if d > SUGGEST_NEAR_RADIUS {
                    continue;
                }
                items.push(Scored { point: p, dist: d });
                continue;
            }
            if !city.is_empty() && !photon_in_city(f, city) {
                continue;
            }
            items.push(Scored { point: p, dist: 0.0 });
        }
        items.sort_by(|a, b| a.dist.partial_cmp(&b.dist).unwrap_or(std::cmp::Ordering::Equal));
        let mut points: Vec<Point> = Vec::new();
        for it in items {
            points.push(it.point);
            if points.len() as i32 >= limit {
                break;
            }
        }
        Ok(points)
    }

    fn cached_suggest(
        &self,
        text: &str,
        city: &str,
        near: Option<&Point>,
        limit: i32,
    ) -> Option<Vec<Point>> {
        let key = suggest_cache_key(text, city, near, limit);
        let cache = self.suggest_cache.lock().ok()?;
        let e = cache.get(&key)?;
        if e.at.elapsed() > SUGGEST_CACHE_TTL {
            return None;
        }
        Some(e.points.clone())
    }

    fn store_suggest(
        &self,
        text: &str,
        city: &str,
        near: Option<&Point>,
        limit: i32,
        points: &[Point],
    ) {
        let key = suggest_cache_key(text, city, near, limit);
        if let Ok(mut cache) = self.suggest_cache.lock() {
            if cache.len() >= SUGGEST_CACHE_SIZE {
                cache.clear();
            }
            cache.insert(
                key,
                SuggestEntry {
                    at: Instant::now(),
                    points: points.to_vec(),
                },
            );
        }
    }

    // photonCityCenter resolves and caches the coordinates of city for Photon biasing.
    async fn photon_city_center(&self, city: &str) -> Option<Point> {
        let city = city.trim();
        if city.is_empty() {
            return None;
        }
        let key = format!("photon:{}", city_key(city));
        if let Ok(centers) = self.centers.lock() {
            if let Some(p) = centers.get(&key) {
                return Some(p.clone());
            }
        }
        let base = if self.photon_url.is_empty() {
            DEFAULT_PHOTON_URL
        } else {
            &self.photon_url
        };
        let u = format!("{}?q={}&limit=1", base, qesc(city));
        let resp = self.get(&u, Svc::Photon, PHOTON_INTERVAL).await.ok()?;
        let out: PhotonResponse = resp.json().await.ok()?;
        let f = out.features.first()?;
        if f.geometry.coordinates.len() < 2 {
            return None;
        }
        let p = Point {
            lat: f.geometry.coordinates[1],
            lon: f.geometry.coordinates[0],
            ..Default::default()
        };
        if let Ok(mut centers) = self.centers.lock() {
            centers.insert(key, p.clone());
        }
        Some(p)
    }

    // cityCenter resolves and caches the coordinates of city for Geoapify biasing.
    async fn city_center(&self, city: &str) -> (Point, bool) {
        let city = city.trim();
        if city.is_empty() || !self.has_key() {
            return (Point::default(), false);
        }
        let key = city_key(city);
        if let Ok(centers) = self.centers.lock() {
            if let Some(p) = centers.get(&key) {
                return (p.clone(), true);
            }
        }
        let base = if self.geoapify_url.is_empty() {
            DEFAULT_GEOAPIFY_URL
        } else {
            &self.geoapify_url
        };
        let u = format!(
            "{}?text={}&format=json&limit=1&lang=ru&apiKey={}",
            base,
            qesc(city),
            qesc(&self.key())
        );
        let deadline = tokio::time::Instant::now() + GEOAPIFY_TIMEOUT;
        let resp = match timeout_at_opt(deadline, self.get(&u, Svc::Geo, GEOAPIFY_INTERVAL)).await {
            Ok(r) => r,
            Err(_) => return (Point::default(), false),
        };
        let out: GeoapifyResponse = match resp.json().await {
            Ok(v) => v,
            Err(_) => return (Point::default(), false),
        };
        let Some(it) = out.results.first() else {
            return (Point::default(), false);
        };
        if it.lat == 0.0 && it.lon == 0.0 {
            return (Point::default(), false);
        }
        let p = Point {
            lat: it.lat,
            lon: it.lon,
            ..Default::default()
        };
        if let Ok(mut centers) = self.centers.lock() {
            centers.insert(key, p.clone());
        }
        (p, true)
    }

    // geoapify returns the best candidate in the requested city plus a fallback.
    async fn geoapify(
        &self,
        query: &str,
        city: &str,
        country_code: &str,
    ) -> (Option<Point>, Option<Point>, Option<GeocodeError>) {
        let base = if self.geoapify_url.is_empty() {
            DEFAULT_GEOAPIFY_URL
        } else {
            &self.geoapify_url
        };
        let mut u = format!(
            "{}?text={}&format=json&limit={}&lang=ru&apiKey={}",
            base,
            qesc(query),
            GEOAPIFY_LIMIT,
            qesc(&self.key())
        );
        if !country_code.is_empty() {
            u.push_str("&filter=");
            u.push_str(&qesc(&format!("countrycode:{}", country_code)));
        }
        let deadline = tokio::time::Instant::now() + GEOAPIFY_TIMEOUT;
        let mut attempt = timeout_at_opt(deadline, self.get(&u, Svc::Geo, GEOAPIFY_INTERVAL)).await;
        if let Err(e) = &attempt {
            if e.to_string().contains("429") {
                tokio::time::sleep(Duration::from_millis(500)).await;
                attempt = timeout_at_opt(deadline, self.get(&u, Svc::Geo, GEOAPIFY_INTERVAL)).await;
            }
        }
        let resp = match attempt {
            Ok(r) => r,
            Err(e) => return (None, None, Some(e)),
        };
        let out: GeoapifyResponse = match resp.json().await {
            Ok(v) => v,
            Err(e) => return (None, None, Some(GeocodeError::Failed(e.to_string()))),
        };

        let has_house = query_has_house_number(query);
        let mut fallback: Option<Point> = None;
        for it in &out.results {
            if it.lat == 0.0 && it.lon == 0.0 {
                continue;
            }
            if !it.address_level() || !street_relevant(query, it) {
                continue;
            }
            let label = if it.formatted.is_empty() {
                format!("{} {}", it.street, it.housenumber).trim().to_string()
            } else {
                it.formatted.clone()
            };
            let p = Point {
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
            let country_ok = country_code.is_empty() || p.country_code == country_code;
            let city_ok = city.is_empty() || geoapify_in_city(it, city);
            if fallback.is_none() && country_ok {
                fallback = Some(p.clone());
            }
            if country_ok && city_ok && (!has_house || !it.housenumber.is_empty()) {
                return (Some(p), fallback, None);
            }
        }
        (None, fallback, None)
    }

    // photon returns the best candidate in the requested city plus a fallback.
    async fn photon(
        &self,
        query: &str,
        city: &str,
        country_code: &str,
    ) -> (Option<Point>, Option<Point>, Option<GeocodeError>) {
        let base = if self.photon_url.is_empty() {
            DEFAULT_PHOTON_URL
        } else {
            &self.photon_url
        };
        let u = format!("{}?q={}&limit={}", base, qesc(query), PHOTON_LIMIT);
        let resp = match self.get(&u, Svc::Photon, PHOTON_INTERVAL).await {
            Ok(r) => r,
            Err(e) => return (None, None, Some(e)),
        };
        let out: PhotonResponse = match resp.json().await {
            Ok(v) => v,
            Err(e) => return (None, None, Some(GeocodeError::Failed(e.to_string()))),
        };
        let mut fallback: Option<Point> = None;
        for f in &out.features {
            if f.geometry.coordinates.len() < 2 {
                continue;
            }
            let label = if !f.properties.street.is_empty() {
                format!("{} {}", f.properties.street, f.properties.housenumber)
                    .trim()
                    .to_string()
            } else {
                f.properties.name.clone()
            };
            let p = Point {
                lat: f.geometry.coordinates[1],
                lon: f.geometry.coordinates[0],
                label,
                city: first_non_empty(&[
                    &f.properties.city,
                    &f.properties.town,
                    &f.properties.village,
                    &f.properties.municipality,
                ]),
                country: f.properties.country.clone(),
                country_code: f.properties.country_code.to_lowercase(),
                confident: false,
            };
            if fallback.is_none() && (country_code.is_empty() || p.country_code == country_code) {
                fallback = Some(p.clone());
            }
            if (city.is_empty() || photon_in_city(f, city))
                && (country_code.is_empty()
                    || p.country_code.eq_ignore_ascii_case(country_code))
            {
                return (Some(p), fallback, None);
            }
        }
        (None, fallback, None)
    }

    async fn nominatim(
        &self,
        query: &str,
        city: &str,
        country_code: &str,
    ) -> (Option<Point>, Option<Point>, Option<GeocodeError>) {
        let base = if self.nominatim_url.is_empty() {
            DEFAULT_NOMINATIM_URL
        } else {
            &self.nominatim_url
        };
        let mut u = format!(
            "{}?q={}&format=jsonv2&limit={}&addressdetails=1&accept-language=ru",
            base,
            qesc(query),
            NOMINATIM_LIMIT
        );
        if !country_code.is_empty() {
            u.push_str("&countrycodes=");
            u.push_str(&qesc(country_code));
        }
        let resp = match self.get(&u, Svc::Nomi, NOMINATIM_INTERVAL).await {
            Ok(r) => r,
            Err(e) => return (None, None, Some(e)),
        };
        let out: Vec<NominatimItem> = match resp.json().await {
            Ok(v) => v,
            Err(e) => return (None, None, Some(GeocodeError::Failed(e.to_string()))),
        };
        let mut fallback: Option<Point> = None;
        for it in &out {
            let Some(p) = it.point() else {
                continue;
            };
            if fallback.is_none()
                && (country_code.is_empty() || p.country_code.eq_ignore_ascii_case(country_code))
            {
                fallback = Some(p.clone());
            }
            if city.is_empty() || nominatim_in_city(it, city) {
                return (Some(p), fallback, None);
            }
        }
        (None, fallback, None)
    }

    async fn gate(&self, svc: Svc, interval: Duration) {
        let lock = match svc {
            Svc::Photon => &self.last_photon,
            Svc::Nomi => &self.last_nomi,
            Svc::Geo => &self.last_geo,
        };
        let mut guard = lock.lock().await;
        if let Some(last) = *guard {
            let elapsed = last.elapsed();
            if elapsed < interval {
                tokio::time::sleep(interval - elapsed).await;
            }
        }
        *guard = Some(Instant::now());
    }

    async fn get(&self, url: &str, svc: Svc, interval: Duration) -> Result<reqwest::Response, GeocodeError> {
        self.gate(svc, interval).await;
        let mut req = self.http.get(url);
        if !self.user_agent.is_empty() {
            req = req.header(reqwest::header::USER_AGENT, &self.user_agent);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| GeocodeError::Failed(e.to_string()))?;
        if resp.status() != reqwest::StatusCode::OK {
            return Err(GeocodeError::Failed(format!(
                "unexpected status {}",
                resp.status()
            )));
        }
        Ok(resp)
    }
}

async fn timeout_at_opt<F, T>(
    deadline: tokio::time::Instant,
    fut: F,
) -> Result<T, GeocodeError>
where
    F: std::future::Future<Output = Result<T, GeocodeError>>,
{
    match tokio::time::timeout_at(deadline, fut).await {
        Ok(r) => r,
        Err(_) => Err(GeocodeError::Failed("context deadline exceeded".into())),
    }
}

fn first_non_empty(values: &[&str]) -> String {
    for v in values {
        if !v.is_empty() {
            return (*v).to_string();
        }
    }
    String::new()
}

fn qesc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

// metersBetween is the great-circle distance in metres.
pub(crate) fn meters_between(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const EARTH_RADIUS: f64 = 6371000.0;
    let rad = |d: f64| d * std::f64::consts::PI / 180.0;
    let d_lat = rad(lat2 - lat1);
    let d_lon = rad(lon2 - lon1);
    let h = (d_lat / 2.0).sin() * (d_lat / 2.0).sin()
        + rad(lat1).cos() * rad(lat2).cos() * (d_lon / 2.0).sin() * (d_lon / 2.0).sin();
    2.0 * EARTH_RADIUS * h.sqrt().asin()
}

fn suggest_cache_key(text: &str, city: &str, near: Option<&Point>, limit: i32) -> String {
    let mut key = format!(
        "{}|{}",
        text.trim().to_lowercase(),
        city.trim().to_lowercase()
    );
    if let Some(n) = near {
        key.push_str(&format!("|{:.3},{:.3}", n.lat, n.lon));
    }
    key.push_str(&format!("|{}", limit));
    key
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct GeoapifyResponse {
    results: Vec<GeoapifyItem>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
struct GeoapifyItem {
    lat: f64,
    lon: f64,
    formatted: String,
    name: String,
    result_type: String,
    street: String,
    housenumber: String,
    city: String,
    town: String,
    village: String,
    municipality: String,
    district: String,
    suburb: String,
    county: String,
    state: String,
    country: String,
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
}

fn query_has_house_number(query: &str) -> bool {
    query.chars().any(|c| c.is_numeric())
}

fn street_relevant(query: &str, it: &GeoapifyItem) -> bool {
    let part = match query.rfind(',') {
        Some(i) => &query[..i],
        None => query,
    };
    let toks = meaningful_words(part);
    if toks.is_empty() {
        return true;
    }
    let hay = city_key(&format!("{} {}", it.street, it.name));
    toks.iter().any(|t| hay.contains(t.as_str()))
}

fn is_street_type_word(w: &str) -> bool {
    matches!(
        w,
        "улица"
            | "проспект"
            | "переулок"
            | "бульвар"
            | "площадь"
            | "шоссе"
            | "проезд"
            | "набережная"
            | "микрорайон"
            | "квартал"
            | "район"
            | "поселок"
            | "город"
            | "село"
            | "деревня"
            | "станция"
            | "корпус"
            | "квартира"
            | "строение"
            | "владение"
    )
}

fn meaningful_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for w in city_key(s).split_whitespace() {
        if w.chars().count() < 4 || is_street_type_word(w) {
            continue;
        }
        if w.chars().any(|c| c.is_numeric()) {
            continue;
        }
        out.push(w.to_string());
    }
    out
}

fn geoapify_in_city(it: &GeoapifyItem, city: &str) -> bool {
    field_matches(&it.city, city)
        || field_matches(&it.town, city)
        || field_matches(&it.village, city)
        || field_matches(&it.municipality, city)
        || field_matches(&it.suburb, city)
        || field_matches(&it.district, city)
        || field_matches(&it.county, city)
        || field_matches(&it.state, city)
}

// CityMatches reports whether a resolved city is the expected one.
pub fn city_matches(resolved: &str, expected: &str) -> bool {
    if expected.is_empty() || resolved.is_empty() {
        return true;
    }
    let ka = city_key(resolved);
    let kb = city_key(expected);
    let a: Vec<&str> = ka.split_whitespace().collect();
    let b: Vec<&str> = kb.split_whitespace().collect();
    if a.is_empty() || b.is_empty() {
        return true;
    }
    if a.join(" ") == b.join(" ") {
        return true;
    }
    for x in &a {
        for y in &b {
            if x == y {
                return true;
            }
        }
    }
    false
}

pub(crate) fn city_key(s: &str) -> String {
    let lowered = s.trim().to_lowercase().replace('ё', "е");
    let mut mapped = String::with_capacity(lowered.len());
    for c in lowered.chars() {
        match c {
            '.' | ',' | '-' | '(' | ')' | '"' | '\'' => mapped.push(' '),
            _ => mapped.push(c),
        }
    }
    mapped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn field_matches(field: &str, expected: &str) -> bool {
    if field.is_empty() {
        return false;
    }
    city_matches(field, expected)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PhotonResponse {
    features: Vec<PhotonFeature>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PhotonFeature {
    geometry: PhotonGeometry,
    properties: PhotonProperties,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PhotonGeometry {
    coordinates: Vec<f64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PhotonProperties {
    name: String,
    street: String,
    housenumber: String,
    city: String,
    town: String,
    village: String,
    municipality: String,
    district: String,
    county: String,
    state: String,
    country: String,
    #[serde(rename = "countrycode")]
    country_code: String,
}

fn photon_in_city(f: &PhotonFeature, city: &str) -> bool {
    let p = &f.properties;
    field_matches(&p.city, city)
        || field_matches(&p.town, city)
        || field_matches(&p.village, city)
        || field_matches(&p.municipality, city)
        || field_matches(&p.district, city)
        || field_matches(&p.county, city)
        || field_matches(&p.state, city)
}

// ExpectedCity extracts a city from the tail of a free-form address.
pub fn expected_city(query: &str) -> String {
    let Some(i) = query.rfind(',') else {
        return String::new();
    };
    let tail = query[i + 1..].trim();
    if !looks_like_city(tail) {
        return String::new();
    }
    tail.to_string()
}

fn looks_like_city(s: &str) -> bool {
    if s.chars().count() < 3 {
        return false;
    }
    for c in s.chars() {
        if c.is_numeric() {
            return false;
        }
        if !c.is_alphabetic() && c != ' ' && c != '-' && c != '.' {
            return false;
        }
    }
    !matches!(
        city_key(s).as_str(),
        "ул" | "улица"
            | "пер"
            | "переулок"
            | "пр"
            | "проспект"
            | "просп"
            | "бул"
            | "бульвар"
            | "пл"
            | "площадь"
            | "ш"
            | "шоссе"
            | "наб"
            | "набережная"
            | "кв"
            | "квартира"
            | "дом"
            | "д"
            | "корп"
            | "корпус"
            | "стр"
            | "строение"
    )
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NominatimItem {
    lat: String,
    lon: String,
    display_name: String,
    address: NominatimAddress,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NominatimAddress {
    city: String,
    town: String,
    village: String,
    municipality: String,
    city_district: String,
    county: String,
    state: String,
    country: String,
    country_code: String,
}

impl NominatimItem {
    fn point(&self) -> Option<Point> {
        let lat: f64 = self.lat.parse().ok()?;
        let lon: f64 = self.lon.parse().ok()?;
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
}

fn nominatim_in_city(it: &NominatimItem, city: &str) -> bool {
    let a = &it.address;
    field_matches(&a.city, city)
        || field_matches(&a.town, city)
        || field_matches(&a.village, city)
        || field_matches(&a.municipality, city)
        || field_matches(&a.city_district, city)
        || field_matches(&a.county, city)
        || field_matches(&a.state, city)
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::models::normalize_key;

    #[test]
    fn city_matches_cases() {
        let cases = [
            ("Донецк", "Донецк", true),
            ("г. Донецк", "Донецк", true),
            ("Донецк", "", true),
            ("", "Донецк", true),
            ("Донецкая область", "Донецк", false),
            ("Макеевка", "Донецк", false),
        ];
        for (resolved, expected, want) in cases {
            assert_eq!(city_matches(resolved, expected), want);
        }
    }

    #[test]
    fn expected_city_cases() {
        let cases = [
            ("Мира 3е-43, Донецк", "Донецк"),
            ("Мира 3е-43, 43", ""),
            ("улица Ленина, д. 5", ""),
            ("Мира 3е-43", ""),
            ("18 Партизан 50, Донецк", "Донецк"),
        ];
        for (query, want) in cases {
            assert_eq!(expected_city(query), want, "{query}");
        }
    }

    #[test]
    fn street_relevant_cases() {
        let cases: [(&str, GeoapifyItem, bool); 5] = [
            (
                "Мира 3е-43, Донецк",
                GeoapifyItem {
                    street: "Мира проспект".into(),
                    city: "Донецк".into(),
                    ..Default::default()
                },
                true,
            ),
            (
                "Артема 108-5, Донецк",
                GeoapifyItem {
                    street: "Артёма улица".into(),
                    city: "Донецк".into(),
                    ..Default::default()
                },
                true,
            ),
            (
                "Будапештская 4-14, Донецк",
                GeoapifyItem {
                    street: "4-й Гвардейский проспект".into(),
                    city: "Донецк".into(),
                    ..Default::default()
                },
                false,
            ),
            (
                "Будапештская 4-14, Донецк",
                GeoapifyItem {
                    result_type: "city".into(),
                    name: "Донецк".into(),
                    city: "Донецк".into(),
                    ..Default::default()
                },
                false,
            ),
            (
                "14-75, Донецк",
                GeoapifyItem {
                    street: "Савченко улица".into(),
                    city: "Донецк".into(),
                    ..Default::default()
                },
                true,
            ),
        ];
        for (query, item, want) in cases {
            assert_eq!(item.address_level() && street_relevant(query, &item), want);
        }
    }

    #[test]
    fn normalize_key_works() {
        assert_eq!(normalize_key("  Мира  11а. "), "мира 11а");
        assert_eq!(normalize_key("Дом 10."), "дом 10");
    }
}
