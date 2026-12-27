use std::future::Future;
use std::time::Duration;

use anyhow::{anyhow, Result};
use serde::Deserialize;

use crate::geo::GEOCODER_USER_AGENT;
use crate::models::{LatLng, Leg, Point, Route, Trip};

const OSRM_HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const OSRM_BODY_LIMIT: usize = 32 << 20;

/// Интерфейс OSRM (в тестах подменяется фейком).
pub trait RouteRouter: Send + Sync {
    fn find_trip(
        &self,
        pts: &[Point],
        roundtrip: bool,
        source: &str,
        destination: &str,
    ) -> impl Future<Output = Result<Trip>> + Send;

    fn table_durations(
        &self,
        pts: &[Point],
    ) -> impl Future<Output = Result<Vec<Vec<f64>>>> + Send;

    fn build_route(&self, pts: &[Point]) -> impl Future<Output = Result<Route>> + Send;
}

pub struct OsrmClient {
    pub bases: Vec<String>,
    pub user_agent: String,
    http: reqwest::Client,
}

impl Default for OsrmClient {
    fn default() -> Self {
        Self::new()
    }
}

impl OsrmClient {
    pub fn new() -> Self {
        let user_agent = GEOCODER_USER_AGENT.to_string();
        Self {
            bases: vec![
                "https://routing.openstreetmap.de/routed-car".to_string(),
                "https://router.project-osrm.org".to_string(),
            ],
            user_agent: user_agent.clone(),
            http: build_client(OSRM_HTTP_TIMEOUT, &user_agent),
        }
    }

    pub fn with_bases(mut self, bases: Vec<String>) -> Self {
        self.bases = bases;
        self
    }

    pub fn with_user_agent(mut self, ua: impl Into<String>) -> Self {
        self.user_agent = ua.into();
        self.http = build_client(OSRM_HTTP_TIMEOUT, &self.user_agent);
        self
    }

    async fn get(&self, url: &str) -> Result<Vec<u8>> {
        let resp = self.http.get(url).send().await?;
        if resp.status().as_u16() != 200 {
            return Err(anyhow!("osrm: http {}", resp.status().as_u16()));
        }
        let mut data = resp.bytes().await?.to_vec();
        if data.len() > OSRM_BODY_LIMIT {
            data.truncate(OSRM_BODY_LIMIT);
        }
        Ok(data)
    }
}

pub fn osrm_coords(pts: &[Point]) -> String {
    let mut out = String::new();
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        out.push_str(&format!("{:.6},{:.6}", p.lon, p.lat));
    }
    out
}

#[derive(Debug, Deserialize)]
struct OsrmWaypoint {
    #[serde(default)]
    waypoint_index: i32,
}

#[derive(Debug, Deserialize)]
struct OsrmGeometry {
    #[serde(default)]
    coordinates: Vec<[f64; 2]>,
}

#[derive(Debug, Deserialize)]
struct OsrmTrip {
    #[serde(default)]
    geometry: Option<OsrmGeometry>,
    #[serde(default)]
    legs: Vec<Leg>,
}

#[derive(Debug, Deserialize)]
struct TripResponse {
    #[serde(default)]
    code: String,
    #[serde(default)]
    waypoints: Vec<OsrmWaypoint>,
    #[serde(default)]
    trips: Vec<OsrmTrip>,
}

#[derive(Debug, Deserialize)]
struct TableResponse {
    #[serde(default)]
    code: String,
    #[serde(default)]
    durations: Vec<Vec<f64>>,
}

#[derive(Debug, Deserialize)]
struct RouteResponse {
    #[serde(default)]
    code: String,
    #[serde(default)]
    routes: Vec<OsrmTrip>,
}

fn geometry_points(geometry: Option<OsrmGeometry>) -> Vec<LatLng> {
    geometry
        .map(|g| {
            g.coordinates
                .into_iter()
                .map(|p| LatLng { lat: p[1], lon: p[0] })
                .collect()
        })
        .unwrap_or_default()
}

impl RouteRouter for OsrmClient {
    /// Оптимизация порядка объезда через OSRM /trip.
    async fn find_trip(
        &self,
        pts: &[Point],
        roundtrip: bool,
        source: &str,
        destination: &str,
    ) -> Result<Trip> {
        if pts.len() < 2 {
            return Ok(Trip {
                order: vec![0],
                ..Trip::default()
            });
        }
        let path = osrm_coords(pts);
        let mut query = "?overview=full&geometries=geojson&steps=false".to_string();
        if roundtrip {
            query.push_str("&roundtrip=true");
        } else {
            query.push_str("&roundtrip=false&source=");
            query.push_str(source);
            query.push_str("&destination=");
            query.push_str(destination);
        }
        for base in &self.bases {
            let url = format!("{}/trip/v1/driving/{}{}", base, path, query);
            let data = match self.get(&url).await {
                Ok(d) => d,
                Err(_) => continue,
            };
            let resp: TripResponse = match serde_json::from_slice(&data) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if resp.code != "Ok" || resp.trips.is_empty() || resp.waypoints.len() != pts.len() {
                continue;
            }
            let mut order = vec![0usize; pts.len()];
            for (i, w) in resp.waypoints.iter().enumerate() {
                if w.waypoint_index < 0 || w.waypoint_index as usize >= pts.len() {
                    return Err(anyhow!("osrm: bad trip order"));
                }
                order[w.waypoint_index as usize] = i;
            }
            let trip = resp.trips.into_iter().next().unwrap();
            return Ok(Trip {
                order,
                geometry: geometry_points(trip.geometry),
                legs: trip.legs,
            });
        }
        Err(anyhow!("серверы маршрутизации недоступны"))
    }

    /// Матрица времени в пути (секунды) через OSRM /table.
    async fn table_durations(&self, pts: &[Point]) -> Result<Vec<Vec<f64>>> {
        if pts.len() < 2 {
            return Err(anyhow!("osrm: matrix needs at least two points"));
        }
        let path = osrm_coords(pts);
        for base in &self.bases {
            let url = format!(
                "{}/table/v1/driving/{}?annotations=duration",
                base, path
            );
            let data = match self.get(&url).await {
                Ok(d) => d,
                Err(_) => continue,
            };
            let resp: TableResponse = match serde_json::from_slice(&data) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if resp.code != "Ok" || resp.durations.len() != pts.len() {
                continue;
            }
            return Ok(resp.durations);
        }
        Err(anyhow!("серверы маршрутизации недоступны"))
    }

    /// Геометрия и плечи по заданному порядку точек через OSRM /route.
    async fn build_route(&self, pts: &[Point]) -> Result<Route> {
        if pts.len() < 2 {
            return Ok(Route::default());
        }
        let path = osrm_coords(pts);
        for base in &self.bases {
            let url = format!(
                "{}/route/v1/driving/{}?overview=full&geometries=geojson&steps=false",
                base, path
            );
            let data = match self.get(&url).await {
                Ok(d) => d,
                Err(_) => continue,
            };
            let resp: RouteResponse = match serde_json::from_slice(&data) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if resp.code != "Ok" || resp.routes.is_empty() {
                continue;
            }
            let route = resp.routes.into_iter().next().unwrap();
            return Ok(Route {
                geometry: geometry_points(route.geometry),
                legs: route.legs,
            });
        }
        Err(anyhow!("серверы маршрутизации недоступны"))
    }
}

fn build_client(timeout: Duration, user_agent: &str) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(timeout)
        .user_agent(user_agent)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}
