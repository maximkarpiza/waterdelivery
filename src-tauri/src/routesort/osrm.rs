use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::models::{LatLng, Point};

const OSRM_TIMEOUT: Duration = Duration::from_secs(30);
const UNAVAILABLE: &str = "серверы маршрутизации недоступны";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Leg {
    pub duration: f64,
    pub distance: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Route {
    pub geometry: Vec<LatLng>,
    pub legs: Vec<Leg>,
}

#[derive(Clone, Debug, Default)]
pub struct Trip {
    // Order[tripPos] = index in the input points
    pub order: Vec<i32>,
    pub geometry: Vec<LatLng>,
    pub legs: Vec<Leg>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Geometry {
    coordinates: Vec<[f64; 2]>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Waypoint {
    waypoint_index: i32,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TripItem {
    geometry: Geometry,
    legs: Vec<Leg>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TripResponse {
    code: String,
    waypoints: Vec<Waypoint>,
    trips: Vec<TripItem>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct TableResponse {
    code: String,
    durations: Vec<Vec<f64>>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RouteItem {
    geometry: Geometry,
    legs: Vec<Leg>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RouteResponse {
    code: String,
    routes: Vec<RouteItem>,
}

pub struct Client {
    pub bases: Vec<String>,
    pub user_agent: String,
    http: reqwest::Client,
}

impl Client {
    pub fn new(user_agent: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(OSRM_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Client {
            bases: vec![
                "https://routing.openstreetmap.de/routed-car".to_string(),
                "https://router.project-osrm.org".to_string(),
            ],
            user_agent: user_agent.to_string(),
            http,
        }
    }

    #[allow(dead_code)]
    pub fn with_bases(user_agent: &str, bases: Vec<String>) -> Self {
        let mut c = Self::new(user_agent);
        c.bases = bases;
        c
    }

    // FindTrip solves the travelling salesman problem on the road network.
    pub async fn find_trip(
        &self,
        pts: &[Point],
        roundtrip: bool,
        source: &str,
        destination: &str,
    ) -> Result<Trip, String> {
        if pts.len() < 2 {
            return Ok(Trip {
                order: vec![0],
                ..Default::default()
            });
        }
        let path = coords(pts);
        let mut query = "?overview=full&geometries=geojson&steps=false".to_string();
        if roundtrip {
            query.push_str("&roundtrip=true");
        } else {
            query.push_str(&format!(
                "&roundtrip=false&source={}&destination={}",
                source, destination
            ));
        }
        for base in &self.bases {
            let url = format!("{}/trip/v1/driving/{}{}", base, path, query);
            let data = match self.get(&url).await {
                Ok(d) => d,
                Err(_) => continue,
            };
            let resp: TripResponse = match serde_json::from_slice(&data) {
                Ok(r) => r,
                Err(_) => continue,
            };
            if resp.code != "Ok" || resp.trips.is_empty() || resp.waypoints.len() != pts.len() {
                continue;
            }
            let mut out = Trip {
                order: vec![0; pts.len()],
                legs: resp.trips[0].legs.clone(),
                geometry: resp.trips[0]
                    .geometry
                    .coordinates
                    .iter()
                    .map(|p| LatLng { lat: p[1], lon: p[0] })
                    .collect(),
            };
            for (i, w) in resp.waypoints.iter().enumerate() {
                if w.waypoint_index < 0 || w.waypoint_index as usize >= pts.len() {
                    return Err("osrm: bad trip order".to_string());
                }
                out.order[w.waypoint_index as usize] = i as i32;
            }
            return Ok(out);
        }
        Err(UNAVAILABLE.to_string())
    }

    // TableDurations returns the travel time matrix in seconds.
    pub async fn table_durations(&self, pts: &[Point]) -> Result<Vec<Vec<f64>>, String> {
        if pts.len() < 2 {
            return Err("osrm: matrix needs at least two points".to_string());
        }
        let path = coords(pts);
        for base in &self.bases {
            let url = format!("{}/table/v1/driving/{}?annotations=duration", base, path);
            let data = match self.get(&url).await {
                Ok(d) => d,
                Err(_) => continue,
            };
            let resp: TableResponse = match serde_json::from_slice(&data) {
                Ok(r) => r,
                Err(_) => continue,
            };
            if resp.code != "Ok" || resp.durations.len() != pts.len() {
                continue;
            }
            return Ok(resp.durations);
        }
        Err(UNAVAILABLE.to_string())
    }

    // BuildRoute returns the road route through the points in order.
    pub async fn build_route(&self, pts: &[Point]) -> Result<Route, String> {
        if pts.len() < 2 {
            return Ok(Route::default());
        }
        let path = coords(pts);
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
                Ok(r) => r,
                Err(_) => continue,
            };
            if resp.code != "Ok" || resp.routes.is_empty() {
                continue;
            }
            return Ok(Route {
                legs: resp.routes[0].legs.clone(),
                geometry: resp.routes[0]
                    .geometry
                    .coordinates
                    .iter()
                    .map(|p| LatLng { lat: p[1], lon: p[0] })
                    .collect(),
            });
        }
        Err(UNAVAILABLE.to_string())
    }

    async fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        let mut req = self.http.get(url);
        if !self.user_agent.is_empty() {
            req = req.header(reqwest::header::USER_AGENT, &self.user_agent);
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        if resp.status() != reqwest::StatusCode::OK {
            return Err(format!("osrm: http {}", resp.status().as_u16()));
        }
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        let limit = 32usize << 20;
        if bytes.len() > limit {
            return Ok(bytes[..limit].to_vec());
        }
        Ok(bytes.to_vec())
    }
}

fn coords(pts: &[Point]) -> String {
    let mut b = String::new();
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            b.push(';');
        }
        b.push_str(&format!("{:.6},{:.6}", p.lon, p.lat));
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_server(body: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        format!("http://{}", addr)
    }

    #[tokio::test]
    async fn find_trip_order_maps_visit_pos_to_input_index() {
        let base = spawn_server(
            r#"{"code":"Ok",
            "waypoints":[
              {"hint":"a","waypoint_index":2,"location":[37.9,48],"distance":1},
              {"hint":"a","waypoint_index":0,"location":[37.8,48],"distance":1},
              {"hint":"a","waypoint_index":1,"location":[37.82,48],"distance":1}],
            "trips":[{"geometry":{"coordinates":[[37.8,48],[37.9,48],[37.82,48]]},
            "legs":[{"duration":10,"distance":100},{"duration":20,"distance":200}]}]}"#,
        )
        .await;
        let c = Client::with_bases("", vec![base]);
        let pts = vec![
            Point { lat: 48.0, lon: 37.80, ..Default::default() },
            Point { lat: 48.0, lon: 37.82, ..Default::default() },
            Point { lat: 48.0, lon: 37.90, ..Default::default() },
        ];
        let trip = c.find_trip(&pts, false, "first", "last").await.unwrap();
        assert_eq!(trip.order, vec![1, 2, 0]);
        assert_eq!(trip.legs.len(), 2);
    }
}
