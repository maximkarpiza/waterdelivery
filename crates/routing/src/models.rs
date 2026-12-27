use serde::{Deserialize, Serialize};

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Точка маршрута, найденная геокодером.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Point {
    #[serde(default)]
    pub lat: f64,
    #[serde(default)]
    pub lon: f64,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub city: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub country: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub country_code: String,
    /// Точное совпадение (дом и город подтверждены); примерные результаты
    /// не маршрутизируются, а уходят в «уточнить».
    #[serde(default, skip_serializing_if = "is_false")]
    pub confident: bool,
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct LatLng {
    #[serde(default)]
    pub lat: f64,
    #[serde(default)]
    pub lon: f64,
}

/// Участок между соседними точками маршрута.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Leg {
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub distance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    #[serde(default)]
    pub geometry: Vec<LatLng>,
    #[serde(default)]
    pub legs: Vec<Leg>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Trip {
    #[serde(default)]
    pub order: Vec<usize>,
    #[serde(default)]
    pub geometry: Vec<LatLng>,
    #[serde(default)]
    pub legs: Vec<Leg>,
}

/// Заказ, участвующий в рейсе (и элемент остатка).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlanOrder {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub qty: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub number: String,
    #[serde(default)]
    pub is_org: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lat: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub lon: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// Строка маршрута рейса в порядке объезда.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlanRow {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default)]
    pub number: String,
    #[serde(default)]
    pub address: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub query: String,
    #[serde(default)]
    pub qty: i32,
    #[serde(default)]
    pub lat: f64,
    #[serde(default)]
    pub lon: f64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default)]
    pub leg_duration: f64,
    #[serde(default)]
    pub leg_distance: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub same_visit: bool,
    #[serde(default)]
    pub is_org: bool,
    #[serde(default)]
    pub eta: String,
}

/// Ответ POST /api/route/plan (один рейс за вызов).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlanResult {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Point>,
    #[serde(default)]
    pub rows: Vec<PlanRow>,
    #[serde(default)]
    pub remaining: Vec<PlanOrder>,
    #[serde(default)]
    pub total_time: f64,
    #[serde(default)]
    pub total_dist: f64,
    #[serde(default)]
    pub geometry: Vec<LatLng>,
    #[serde(default)]
    pub message: String,
}

/// Тело POST /api/route/plan.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlanRequest {
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub courier_id: String,
    #[serde(default)]
    pub start: String,
    #[serde(default)]
    pub end: String,
    #[serde(default)]
    pub load: i32,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub order_ids: Vec<String>,
    #[serde(default)]
    pub start_time: String,
    #[serde(default)]
    pub remaining: Vec<PlanOrder>,
    #[serde(default)]
    pub group_radius: Option<i32>,
}

/// Вход планировщика (без привязки к HTTP/БД).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PlanInput {
    pub orders: Vec<PlanOrder>,
    pub start: String,
    pub end: String,
    pub load: i32,
    pub city: String,
    pub start_time: String,
    pub group_radius: Option<f64>,
}

/// Разбирает JSON тела POST /api/route/plan.
pub fn parse_plan_request(json: &str) -> Result<PlanRequest, serde_json::Error> {
    serde_json::from_str(json)
}

/// Ограничивает радиус группировки диапазоном 0..=1000 м.
pub fn clamp_radius(v: f64) -> f64 {
    if v < 0.0 {
        return 0.0;
    }
    if v > 1000.0 {
        return 1000.0;
    }
    v
}

impl PlanRequest {
    /// Превращает запрос во вход планировщика. Если в запросе передан
    /// `remaining`, он имеет приоритет; иначе используется `loaded_orders`
    /// (заказы, загруженные из БД по дате/курьеру/orderIds).
    pub fn into_plan_input(mut self, loaded_orders: Vec<PlanOrder>) -> PlanInput {
        self.date = self.date.trim().to_string();
        self.courier_id = self.courier_id.trim().to_string();
        self.start = self.start.trim().to_string();
        self.end = self.end.trim().to_string();
        self.city = self.city.trim().to_string();
        let orders = if !self.remaining.is_empty() {
            self.remaining
        } else {
            loaded_orders
        };
        PlanInput {
            orders,
            start: self.start,
            end: self.end,
            load: self.load,
            city: self.city,
            start_time: self.start_time,
            group_radius: self.group_radius.map(|r| clamp_radius(r as f64)),
        }
    }
}
