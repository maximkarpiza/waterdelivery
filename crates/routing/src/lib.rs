//! Авто-маршрутизация рейсов: геокодинг адресов (Geoapify → Nominatim),
//! оптимизация порядка объезда через OSRM (/trip, /table + TSP, /route),
//! группировка остановов, отбор заказов под загрузку и ETA.

pub mod address;
pub mod cache;
pub mod geo;
pub mod models;
pub mod osrm;
pub mod planner;
mod tsp;

pub use cache::{GeoCache, MemoryGeoCache, SqliteGeoCache};
pub use geo::{city_matches, normalize_geo_key, GeoClient, GeoError, GeoResolver};
pub use models::*;
pub use osrm::{OsrmClient, RouteRouter};
pub use planner::{
    plan_route, serialize_plan_result, serialize_plan_result_pretty, RoutePlanner,
};
pub use tsp::{format_hm, parse_hm};

#[cfg(test)]
mod tests;
