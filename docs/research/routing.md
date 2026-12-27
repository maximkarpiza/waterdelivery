# Маршрутизация и геокодинг: спецификация Go+Wails → Rust+Tauri 2

Источник: `C:\projects\waterdelivery-go` (не изменялся). Дата анализа: 2026-12-27.

## 0. Карта исходников

| Файл                                                                          | Роль                                                                                                                                                                                                                                                                                                                                                 |
| ----------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `routing.go`                                                                  | Авто-маршрут заказов: `PlanOrder`, `PlanRow`, `PlanResult`, `PlanRequest`, `PlanInput`, `RoutePlanner.Plan`, TSP (Held-Karp / NN + Or-opt), приоритет организаций, `Service.routePlan` (разбор снимка и запроса), `loadPlanOrdersFromSnapshot`                                                                                                       |
| `geo.go`                                                                      | Типы `Point`, `LatLng`, `Leg`, `Route`, `Trip`; `GeoDB` (`geocode_cache` в `client_state.db`); `GeoResolver`; `GeoClient` (Geoapify → Nominatim); адресная нормализация (`cleanQuery`, `streetHouse`, `houseBase`, `queryVariants`, `addressTokens`, `sameAddressText`, `addressScore`); `OSRMClient` (`/trip`, `/table`, `/route`); `metersBetween` |
| `routesort_service.go`                                                        | Прокси-методы корневого `Service` к `routeSort *app.Service`                                                                                                                                                                                                                                                                                         |
| `service.go`                                                                  | `newService`: создание `routeSort` (`rsapp.New(filepath.Join(dir,"routesort"))`), `Service.RoutePlan(body string) string`, таблица `geocode_cache` в `client_state.db`                                                                                                                                                                               |
| `internal/routesort/models/models.go`                                         | JSON-модели планировщика (`Row`, `Point`, `LatLng`, `SortRow`, `PlanRequest/PlanResult`, `ReorderRequest`, `SortResult`, `Progress`, `Synonym`, `Settings`, `NormalizeKey`)                                                                                                                                                                          |
| `internal/routesort/app/service.go`                                           | `Service`, `New`, `Paste/CopyText/Preview`, синонимы, `Suggest/SuggestFast`, `numberExtras`, `resolve`, `tableResult`, `Sort`, `groupStops`, `rotateToDepot`, `clusterEntries`, `countryMajority`                                                                                                                                                    |
| `internal/routesort/app/plan.go`                                              | `PlanRun`, `planEntries`, `resolveRunEnds`, `resolveClusters`, `majorityCountryCode`, `alignClusterCountries`, `remainingOrders`, `ReorderRun`                                                                                                                                                                                                       |
| `internal/routesort/app/positioned.go`                                        | Ветка `PlanRun` при наличии `Position > 0`: `hasOrderPositions`, `planPositionedRun`, `positionedCostMatrix`, `orderWithInsertions`                                                                                                                                                                                                                  |
| `internal/routesort/app/nearby.go`                                            | `nearbySameNameMeters = 1000`, `namedStopGroups`, `keepNamedGroupsTogether`, `sameStopSeq`                                                                                                                                                                                                                                                           |
| `internal/routesort/app/address.go`                                           | Дубликат адресной логики для планировщика + `addressPrefix`, `stripTrailingNumbers`, `suggestQueryVariants`                                                                                                                                                                                                                                          |
| `internal/routesort/app/settings.go`                                          | `geocoder.json`: загрузка/сохранение настроек, `clampGroupRadius`, `GetSettings`, `SaveSettings`                                                                                                                                                                                                                                                     |
| `internal/routesort/geocode/geocode.go`                                       | Геокодер планировщика: Geoapify search + autocomplete, Photon, Nominatim; `suggestCache`, `centers`, `GeocodeVariants`, `SuggestNear`, `SuggestPhoton`, `ExpectedCity`, `CityMatches`                                                                                                                                                                |
| `internal/routesort/osrm/osrm.go`                                             | OSRM-клиент планировщика (тот же протокол, что в `geo.go`)                                                                                                                                                                                                                                                                                           |
| `internal/routesort/store/store.go`                                           | SQLite `route-sort.db`: `synonyms`, `geocache`, `meta`; миграции; версия кэша `"4"`                                                                                                                                                                                                                                                                  |
| `internal/routesort/parser/parser.go`                                         | Разбор вставленного текста (табуляции, `;`, позиция, количество)                                                                                                                                                                                                                                                                                     |
| `internal/routesort/tsp/tsp.go`                                               | `Solve` (замкнутый цикл), `SolvePath` (открытый путь): Held-Karp ≤15, иначе NN + Or-opt                                                                                                                                                                                                                                                              |
| `frontend/src/RoutePlannerPanel.vue`                                          | Вкладка «Маршруты»; вызывает `Rs.GetSettings/SaveSettings/PlanRun/ReorderRun/SuggestFast/Suggest/SaveSynonym`                                                                                                                                                                                                                                        |
| `frontend/src/PlannerMap.vue`, `frontend/src/routesort/map.ts`                | Карта Leaflet + MapLibre, отрисовка `RunView[]` (ряды/старт/финиш/геометрия), клики по остановкам                                                                                                                                                                                                                                                    |
| `frontend/src/App.vue` (модал «Авто-маршрут»)                                 | `Svc.RoutePlan(JSON.stringify(body))`, применение `rows` к заказам                                                                                                                                                                                                                                                                                   |
| `docs/client.md`, `docs/architecture.md`, `docs/idea.md`, `docs/tech-task.md` | Описание обеих подсистем (см. §6)                                                                                                                                                                                                                                                                                                                    |

Тестов для `routing.go`/`geo.go` (авто-маршрут) нет вообще — покрытие только у `internal/routesort/*` и сквозного `TestRouteSortIntegration` (§4).

---

## 1. Две подсистемы

### 1.1 Сравнение

|                     | **«Авто-маршрут» заказов**                                                                                                                                                                                     | **Планировщик «Маршруты» (RouteSort)**                                                                                                                                                                                                                                                 |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Где                 | `routing.go`, `geo.go` (пакет `main`)                                                                                                                                                                          | `internal/routesort/*` + `routesort_service.go`                                                                                                                                                                                                                                        |
| Транспорт           | Wails-метод `Service.RoutePlan(body string) string` (комментарий «POST /api/route/plan» в `routing.go` устарел — HTTP-эндпоинта нет)                                                                           | Wails-методы корневого `Service`: `PlanRun`, `ReorderRun`, `Suggest`, `SuggestFast`, `GetSettings`, `SaveSettings`, синонимы, `Preview`, `Sort`, `Paste`, `CopyText`                                                                                                                   |
| Вход                | JSON `PlanRequest`: `date`, `courierId`, `start`, `end`, `load`, `city`, `orderIds`, `startTime`, `remaining`, `groupRadius`                                                                                   | `PlanRequest`/`ReorderRequest`/`SortRequest` — объекты моделей; заказы передаёт сам фронт (`number` = id заказа)                                                                                                                                                                       |
| Источник заказов    | Снимок `client_state.db` (`kv.snapshot`): `orders` + `addresses`; фильтрация по дате/статусу/курьеру или `orderIds`                                                                                            | Фронтенд сам отбирает заказы дня и передаёт `orders[]`; либо произвольный текст (`Sort`)                                                                                                                                                                                               |
| Геокодер            | Geoapify search → Nominatim. **Photon не используется**                                                                                                                                                        | Geoapify search → Photon (только без ключа) → Nominatim; подсказки: Geoapify autocomplete (+Photon fallback) / Photon                                                                                                                                                                  |
| Кэш координат       | `client_state.db` → `geocode_cache(query PK, lat, lon, label, updated_at)`                                                                                                                                     | `route-sort.db` → `geocache(key PK, lat, lon, label, city, country, country_code, confident, updated_at)` + `synonyms` + `meta(geocode_version="4")`                                                                                                                                   |
| Настройки           | Из `snapshot.settings`: `city`, `service_min`, `group_radius`, `geoapify_key` (строки); ключ API: настройка, иначе env `GEOAPIFY_API_KEY`                                                                      | `geocoder.json` в `<dataDir>/routesort/`: `geoapifyKey`, `groupRadius`, `returnToDepot`, `places`; env `GEOAPIFY_API_KEY` перекрывает файл при загрузке; фронт синхронизирует настройки из снимка через `SaveSettings`                                                                 |
| Группировка         | Два похожих адреса → 1 геокод (кластер до геокодинга); точки ≤ радиуса (по умолч. 100 м) → один останов                                                                                                        | То же + кластеры синонимов/override; группы одноимённых улиц в пределах 1000 м не разрываются между рейсами                                                                                                                                                                            |
| Отбор под загрузку  | Кандидаты сортируются **по возрастанию** расстояния от старта (ближние первыми), жадный набор; группа, не влезающая целиком, делится по заказам                                                                | Кандидаты сортируются **по убыванию** расстояния от старта (дальние первыми), жадный набор; группа одноимённых улиц не делится, но при нехватке места делится по остановам                                                                                                             |
| Оптимизация порядка | OSRM `/trip` (`source=first&destination=last`); иначе `/table` + собственный TSP; затем локальный поиск `optimizeOrder` (2-opt + Or-opt, штраф 120 с за домашнюю точку перед организацией); геометрия `/route` | `PlanRun`: OSRM `/trip` (`first`/`last`), иначе порядок как есть + `/route`; группы одноимённых возвращаются вместе и `/route` перестраивается. `Sort`: `/trip` (open или roundtrip), иначе `/table` + `tsp.Solve/SolvePath` + `/route`. `ReorderRun`: только `/route` без оптимизации |
| Время/ETA           | ETA (`eta` = `HH:MM`) от `startTime` (по умолч. 09:00) + `legDuration` + `service_min` (по умолч. 10 мин) на останов                                                                                           | ETA нет; `service_min` не используется; есть `legDuration`/`legDistance` на первом ряду остановка и `sameVisit` на остальных                                                                                                                                                           |
| Остаток             | `remaining[]` (`PlanOrder` с `status:"overload"`/`note` для негабаритных)                                                                                                                                      | `remaining[]` (`PlanOrder`), повторный вызов `PlanRun` пока не пусто; фронт сам подставляет `start = end` предыдущего и меняет местами                                                                                                                                                 |
| Особое              | Приоритет организаций (`isOrg`), пометка «уточнить» с `note`, 4-минутный контекст                                                                                                                              | Ручные позиции (`Position > 0`) с вставкой новых адресов в дешёвые разрывы; «подозрительные» города в `Sort`; `roundtrip`; синонимы; `garbage`-эвристика; событие `sort-progress`                                                                                                      |

### 1.2 Общие/различающиеся примитивы

```go
// geo.go (авто)
type Point struct {
    Lat float64 `json:"lat"`; Lon float64 `json:"lon"`; Label string `json:"label"`
    City string `json:"city,omitempty"`; Country string `json:"country,omitempty"`
    CountryCode string `json:"countryCode,omitempty"`; Confident bool `json:"confident,omitempty"`
}
type LatLng struct { Lat float64 `json:"lat"`; Lon float64 `json:"lon"` }
type Leg struct { Duration float64 `json:"duration"`; Distance float64 `json:"distance"` } // сек, метры
```

```go
// internal/routesort/models
type Point struct {
    Lat float64 `json:"lat"`; Lon float64 `json:"lon"`; Label string `json:"label"`
    City string `json:"city"`; Country string `json:"country"`; CountryCode string `json:"countryCode"`
    Confident bool `json:"confident,omitempty"`
}
type LatLng struct { Lat float64 `json:"lat"`; Lon float64 `json:"lon"` }
```

Различия JSON-тегов `Point`: в авто `city/country/countryCode` — `omitempty`, в планировщике — всегда присутствуют (пустые строки). `Confident` в обоих `omitempty`.

**Расстояние по земле — две разные формулы:**

- `metersBetween(a Point, b Point)` (и в `geo.go`, и в `app/service.go`): равнопромежуточная проекция
  `dy=(b.Lat-a.Lat)*110540; dx=(b.Lon-a.Lon)*111320*cos(a.Lat*π/180); hypot(dx,dy)`.
- `metersBetween(lat1,lon1,lat2,lon2)` в `internal/routesort/geocode` (только подсказки/фильтр 80 км): гаверсинус, `R=6371000`.

---

## 2. Авто-маршрут заказов (`routing.go`, `geo.go`)

### 2.1 Точка входа

```go
// service.go
func (s *Service) RoutePlan(body string) string {
    s.mu.Lock(); snap := append(json.RawMessage(nil), s.snapshot...); db := s.db; s.mu.Unlock()
    return s.routePlan(snap, db, body)
}
```

`routePlan(snap, db, body)` в `routing.go:967`:

1. `len(snap)==0` → `errJSON("нет данных для маршрута — сначала синхронизируйтесь")` (`{"ok":false,"error":...}`).
2. `json.Unmarshal(snap,&root)` ошибка → `errJSON("некорректный снимок")`.
3. **Проверка роли**: если `root.me.roles` — массив, то разрешено, только если есть строка `"admin"` или `"dispatcher"`; иначе `errJSON("нет доступа")`. Если `me`/`roles` отсутствуют или `roles` не массив — проверка **пропускается** (доступ разрешён).
4. `json.Unmarshal(body,&PlanRequest)` ошибка → `errJSON("некорректный json запроса")`.
5. `TrimSpace` для `Date, CourierID, Start, End, City`.
6. `loaded := loadPlanOrdersFromSnapshot(root,&req)`.
7. `hasSource := len(req.Remaining)>0 || len(req.OrderIDs)>0 || req.Date!=""`; если false → `errJSON("укажи дату")`.
8. Если `len(loaded)==0 && len(req.Remaining)==0` → JSON `PlanResult{OK:true, Rows:[], Remaining:[], Geometry:[], Message: "Нет заказов на "+req.Date}` (или `"Список адресов пуст"`, если дата пуста). Возвращается строка, а не `errJSON`.
9. Настройки: `settings := root["settings"]` (map, значения ожидаются строками):
   - `city = strings.TrimSpace(setting("city"))`
   - `serviceMin`: `setting("service_min")` через `Atoi`; принимается `0 <= n <= 240`, иначе `defaultServiceMin = 10`. Значение 0 допустимо (время обслуживания 0).
   - `groupRadius`: `ParseFloat(setting("group_radius"))`; ошибка парсинга → `100.0`; успех → `clampRadius(f)` (0…1000).
   - `geoKey = setting("geoapify_key")`.
10. `planner := &RoutePlanner{Geo: NewGeoClient(db, geoKey), Router: NewOSRMClient(), ServiceMin: serviceMin, GroupRadius: groupRadius}`.
11. `orders := loaded`; если `len(req.Remaining)>0` → `orders = req.Remaining` (остаток полностью заменяет выборку из снимка).
12. `req.City` пуст → `city` из настроек.
13. `gr := groupRadius`; если `req.GroupRadius != nil` → `gr = clampRadius(float64(*req.GroupRadius))`.
14. `ctx, cancel := context.WithTimeout(context.Background(), 4*time.Minute)`.
15. `res := planner.Plan(ctx, PlanInput{Orders: orders, Start, End, Load, City, StartTime, GroupRadius:&gr})`; `json.Marshal(res)` → строка (ошибка маршалинга → `errJSON`).

**Важно:** `req.City` после `TrimSpace` не нормализуется; пустой заменяется на `city` из настроек. `Orders` при `remaining` — это `PlanOrder[]` из прошлого ответа (с `lat/lon/label/status/note`), но `Plan` использует только `Address, Qty, Number, IsOrg`.

### 2.2 Отбор заказов из снимка (`loadPlanOrdersFromSnapshot`)

- `orders := root["orders"].([]any)`, `addresses := root["addresses"].([]any)`; `addrByID` по `addr.id`.
- Для каждого заказа-объекта:
  - пропустить `deleted == true`;
  - пропустить `status == "cancelled" || status == "canceled"`;
  - если `len(req.OrderIDs) > 0`: пропустить, если `o.id` не в списке (статус/дата/курьер тогда не важны);
  - иначе: `o.deliveryDate == strings.TrimSpace(req.Date)`, `status` ∈ {`"new"`,`"assigned"`}, и если `CourierID != ""` и `o.courierId != ""` и `o.courierId != CourierID` — пропустить (заказы без курьера проходят);
  - `createdAt` берётся как `float64` (0 при отсутствии).
- `sort.SliceStable` по `createdAt` по возрастанию.
- Формирование `PlanOrder` (i — индекс после сортировки):
  - `ID = o.id`, `Number = strconv.Itoa(i+1)` (перенумерация!),
  - `Address = TrimSpace(o.addressText)`; если пусто — `TrimSpace(addr.canonical)` по `o.addressId`;
  - `IsOrg`: `o.isOrg`; если `false` и адрес найден — `addr.isOrg` (т.е. `true` с заказа или адреса);
  - `Qty = int(o.bottles)` (float→int, дробная часть отбрасывается).

### 2.3 Кэш `geocode_cache` (в `client_state.db`)

```sql
CREATE TABLE IF NOT EXISTS geocode_cache(
  query TEXT PRIMARY KEY,
  lat REAL NOT NULL, lon REAL NOT NULL,
  label TEXT NOT NULL DEFAULT '',
  updated_at INTEGER NOT NULL          -- UnixMilli
);
```

- Ключ: `normalizeGeoKey(query)` = `strings.ToLower(TrimSpace(s))`, замена `ё→е`, `strings.Join(strings.Fields(s)," ")`. Ключ включает город, т.к. `query` уже собран `withCity`.
- `cachedGeoPoint`: `SELECT lat,lon,label`; при попадании возвращает `&Point{Lat,Lon,Label, Confident:true}` — **City/Country/CountryCode пусты, Confident всегда true**.
- `saveGeoPoint`: UPSERT `lat,lon,label,updated_at`, только `lat/lon/label` (Confident/City/Country не хранятся).
- Кэш сохраняет только «уверенные» результаты (`p != nil` от провайдеров); fallback-точки не кэшируются.
- Версионирования кэша (в отличие от планировщика) нет.

### 2.4 `GeoClient` (авто-маршрут)

```go
type GeoClient struct {
    GeoapifyURL  string // default "https://api.geoapify.com/v1/geocode/search"
    NominatimURL string // default "https://nominatim.openstreetmap.org/search"
    GeoapifyKey  string // из NewGeoClient(db, key): TrimSpace(geoapify_key) или env GEOAPIFY_API_KEY
    UserAgent    string // "WaterDelivery/0.1 (route planner)"
    HTTP         *http.Client // Timeout: 15s
    Cache        *GeoDB
    mu sync.Mutex; lastNomi, lastGeo time.Time
}
```

Константы: `nominatimInterval=1100ms`, `geoapifyInterval=250ms`, `nominatimLimit=5`, `geoapifyLimit=5`, лимит чтения тела `4 MiB`.

`NewGeoClient(db, key)` создаёт `GeoDB` (если `db!=nil`) и делает `CREATE TABLE IF NOT EXISTS geocode_cache`. Ключ: `TrimSpace(key)`, если пуст → `TrimSpace(os.Getenv("GEOAPIFY_API_KEY"))`.

#### `Resolve(ctx, query, city) (*Point, error)`

1. `query = TrimSpace`; пусто → `ErrGeoNotFound` (`errors.New("адрес не найден")`).
2. `key = normalizeGeoKey(query)`; если Cache и `cachedGeoPoint(key)` — вернуть точку (`Confident:true`).
3. Если `GeoapifyKey != ""`: вызвать `geoapify(ctx, query, city) → (p, fb, err)`.
   - `p != nil` → сохранить в кэш, вернуть `p` (Confident=true).
   - `fb != nil` → `fallback = fb` (первый); если `err != nil` → `lastErr = err`.
   - Проверка `ctx.Err()` → вернуть ошибку контекста.
4. Всегда затем `nominatim(ctx, query, city) → (p, fb, err)`.
   - `p != nil` → сохранить в кэш, вернуть.
   - `fallback == nil && fb != nil` → `fallback = fb`.
   - `err != nil` → `lastErr = err`.
5. Если `fallback != nil` → `fallback.Confident = false`, вернуть `fallback`.
6. Если `lastErr != nil` → вернуть `lastErr`.
7. Иначе `ErrGeoNotFound`.

Итого: **повторы/ретраи отсутствуют**, 429 не обрабатывается; ошибка Geoapify не мешает попробовать Nominatim; fallback (неточная точка) возвращается только если ни один провайдер не дал уверенной.

#### Geoapify search (`geoapify`)

```
GET {GeoapifyURL}?text=<QueryEscape(query)>&format=json&limit=5&lang=ru&apiKey=<QueryEscape(key)>
```

Заголовок `User-Agent`. Таймаут клиента 15 с. Ответ:

```json
{
  "results": [
    {
      "lat": 48.0,
      "lon": 37.8,
      "formatted": "...",
      "name": "...",
      "result_type": "building",
      "street": "...",
      "housenumber": "43",
      "city": "...",
      "town": "...",
      "village": "...",
      "municipality": "...",
      "district": "...",
      "suburb": "...",
      "county": "...",
      "state": "...",
      "country": "...",
      "country_code": "UA"
    }
  ]
}
```

Логика по каждому элементу:

- пропустить `Lat==0 && Lon==0`;
- `addressLevel()`: true если `Street!="" || Housenumber!=""`; иначе false для `ResultType` ∈ {`city`,`county`,`state`,`country`,`region`,`locality`}; иначе `ResultType!="" || Name!=""`;
- `streetRelevant(query, street, name, city)` (вариант из `geo.go`): берётся часть `query` до **последней** запятой; `meaningfulWords(part)` (после `cityKey`: lower, `ё→е`, `. , - ( ) " '` → пробел, схлопнуть пробелы; слова длиной ≥4 рун, не входящие в `streetTypeWords`, без цифр). Если слов нет → true. Иначе true, если хоть одно слово — подстрока `cityKey(street+" "+name)`;
- `label = Formatted`, если пусто — `TrimSpace(Street+" "+Housenumber)`;
- `Point{Lat,Lon,Label, City: firstNonEmpty(City,Town,Village,Municipality,Suburb,District), Country, CountryCode: ToLower(country_code)}`;
- `cityOK = city=="" || geoapifyInCity(it,city)` — совпадение `city` с любым из полей `City, Town, Village, Municipality, Suburb, District, County, State` по `fieldMatches` (непустое поле + `CityMatches`);
- если `fallback==nil && cityOK` → `fallback = p`;
- уверенный результат: `cityOK && (!hasHouse || Housenumber != "")`, где `hasHouse = queryHasHouseNumber(query)` — есть ли хоть одна цифра в `query` (`unicode.IsDigit`). Тогда `p.Confident=true`, вернуть.
- Если уверенного нет — `(nil, fallback, nil)`.

> В авто-маршруте **нет** фильтра `filter=countrycode:...`, нет ретрая на 429, нет автодополнения.

#### Nominatim (`nominatim`, авто)

```
GET {NominatimURL}?format=json&addressdetails=1&limit=5&accept-language=ru&q=<QueryEscape(query)>
```

Ответ `[{lat:"55.7",lon:"37.6",display_name:"...",address:{house_number,road,city,town,village,municipality,city_district,county,state,country,country_code}}]` (lat/lon — строки, парсятся `ParseFloat`; ошибка парсинга — элемент пропускается).

- `Point{Lat,Lon,Label:display_name, City: firstNonEmpty(city,town,village,municipality), Country, CountryCode: lower(country_code)}`.
- `hasHouse` как выше; `fallback` — первый валидный элемент (независимо от города);
- пропустить, если `!cityOK || !houseOK` (`city=="" || nominatimInCity(it,city)`; `!hasHouse || HouseNumber!=""`);
- `streetRelevant(query, it.Address.Road, it.DisplayName, city)` — если false, пропустить;
- иначе `p.Confident=true`, вернуть `(p, fallback, nil)`.
- Если ничего — `(nil, fallback, nil)`.

`CityMatches(resolved, expected)` (авто-версия `geo.go`): если `expected==""` или `resolved==""` → true; оба через `cityKey` (`ToLower`, `ё→е`, пунктуация `. , - ( ) " '` → пробел, схлопывание пробелов); точное равенство строк → true; иначе true при наличии хотя бы одного общего слова (поэтому `"Донецк"` не матчит `"Донецкая область"`, а `"г. Донецк"` матчит `"Донецк"`).

#### Адресная нормализация (обе подсистемы; код почти одинаков)

Регулярки:

- `addrTokenRe = [\p{L}\p{N}]+(?:[-/][\p{L}\p{N}]+)*`
- `parenRe = \([^)]*\)`
- `houseSuffixRe = (\d+\p{L}?)-\d+`

Словари (lower, `ё→е`):

- `addressNoise` (тип объекта, выкидывается из токенов): `улица, ул, проспект, просп, пр, переулок, пер, бульвар, бул, площадь, пл, проезд, шоссе, ш, набережная, наб, микрорайон, мкр, квартал, район, город, г, поселок, пос, село, деревня, станица, корпус, корп, строение, стр, владение, вл`.
- `officeWords` (номер помещения): `ап, апп, апартаменты, квартира, кв, офис, оф, кабинет, каб, комната, комн, ком, помещение, пом, павильон, пав, бутик, секция, секц, этаж, подъезд, подьезд`.
- `roomSuffixWords`: `ап, апп, апартаменты` (число перед ними — номер помещения).
- `streetTypeWords` (только `geocode.go` / `address.go`-аналоги): как `addressNoise`, но также `станция, квартира`; используется в `meaningfulWords`.

Функции:

- `normalizeAddr(s)`: `ToLower(TrimSpace(s))`, `ё→е`.
- `isNumberToken(s)`: непусто и все руны — цифры. `startsWithDigit(s)`: первая руна — цифра. `isWordToken(s)`: непусто и ни одной цифры.
- `cleanQuery(s)`: убрать `(___)` → пробел; разбить на токены; пройти i: `low=normalize(toks[i])`, `next=normalize(toks[i+1])`;
  если `roomSuffixWords[next] || (officeWords[low] && isNumberToken(next))` → `i++` (пропустить оба);
  если `officeWords[low]` → пропустить;
  иначе оставить токен. Результат `Join(out," ")`.
  - `"Соловьяненко 115а 405 Ап"` → `"Соловьяненко 115а"`; `"кв 20 Заречная 112-59"` → `"Заречная 112-59"`; `"Артема 112-59 код 20"` → без изменений; `"Панфилова 21-101 7 корпус"` → без изменений.
- `streetHouse(s)`: токены `normalizeAddr(s)`; идём справа налево, ищем пару `(w,n)`: `isWordToken(w) && len(w)>=3 рун && startsWithDigit(n) && !addressNoise[w] && !officeWords[w]` → вернуть `w+" "+n` (**в нижнем регистре!**); иначе `""`.
- `houseBase(s)`: `houseSuffixRe.ReplaceAllString(cleanQuery(s), "$1")` — `"Киевский 5в-93"` → `"Киевский 5в"`, `"Кутузова 25-14"` → `"Кутузова 25"`.
- `queryVariants(s)`: `clean=cleanQuery(s)`, `base=houseBase(s)`; если `base != clean` → `add(base)`, `add(clean)`; иначе `add(clean)`, `add(base)`; затем `add(streetHouse(s))`. `add` тримит, отбрасывает пустые и дубликаты по `normalizeAddr`. Максимум 3 варианта. Примеры: `"Кутузова 25-14"` → `["Кутузова 25","Кутузова 25-14"]`; `"Мира 3е-43"` → `["Мира 3е","Мира 3е-43"]`; `"Артёма 159"` → `["Артёма 159"]`.
- `addressTokens(s)`: убрать скобки, разбить на токены, `low=normalize`; если `roomSuffixWords[next] || (officeWords[low] && isNumberToken(next))` → пропустить пару; если `addressNoise[low] || officeWords[low]` → пропустить; иначе добавить `low`.
- `tokensMatch(a,b)`: равны → true; если `len(a)>len(b)` swap; если `len(a)<4` рун → false; иначе `HasPrefix(b,a)` (короткое — префикс длинного, порог 4 символа).
- `sameAddressText(a,b)`: токены обоих; сопоставление жадно без повторного использования токенов `a`; `matches >= 2` → true. Примеры: `"Куйб налог 510 Куйбышева 143а"` ~ `"Куйбышевская налоговая 204"` → true; `"Киевский 35-45"` ~ `"Киевский 18-56"` → false.
- `addressScore(s)`: `len([]rune(cleanQuery(s)))`; если `streetHouse(s) != ""` → `+1000`.
- `withCity(q, city)`: оба тримятся; `city==""` → q; если `normalizeAddr(q)` содержит `normalizeAddr(city)` → q; иначе `q + ", " + city`.

### 2.5 `RoutePlanner.Plan` — пошагово

```go
type RoutePlanner struct { Geo GeoResolver; Router RouteRouter; ServiceMin int; GroupRadius float64 }
const ( defaultServiceMin = 10; defaultRadius = 100.0; orgOrderPenalty = 120.0 )
type PlanInput struct { Orders []PlanOrder; Start, End string; Load int; City, StartTime string; GroupRadius *float64 }
```

Структуры запроса/ответа (JSON целиком):

```go
type PlanOrder struct {
    ID string `json:"id,omitempty"`; Address string `json:"address"`; Qty int `json:"qty"`
    Number string `json:"number,omitempty"`; IsOrg bool `json:"isOrg"`; Status string `json:"status,omitempty"`
    Note string `json:"note,omitempty"`; Lat float64 `json:"lat,omitempty"`; Lon float64 `json:"lon,omitempty"`
    Label string `json:"label,omitempty"`
}
type PlanRow struct {
    ID string `json:"id,omitempty"`; Number string `json:"number"`; Address string `json:"address"`
    Query string `json:"query,omitempty"`; Qty int `json:"qty"`; Lat float64 `json:"lat"`; Lon float64 `json:"lon"`
    Label string `json:"label"`; Status string `json:"status"`; // "ok" | "clarify"
    Note string `json:"note,omitempty"`; LegDuration float64 `json:"legDuration"`; LegDistance float64 `json:"legDistance"`
    SameVisit bool `json:"sameVisit,omitempty"`; IsOrg bool `json:"isOrg"`; ETA string `json:"eta"`
}
type PlanResult struct {
    OK bool `json:"ok"`; Start *Point `json:"start,omitempty"`; End *Point `json:"end,omitempty"`
    Rows []PlanRow `json:"rows"`; Remaining []PlanOrder `json:"remaining"`
    TotalTime float64 `json:"totalTime"`; TotalDist float64 `json:"totalDist"`
    Geometry []LatLng `json:"geometry"`; Message string `json:"message"`
}
type PlanRequest struct {
    Date string `json:"date"`; CourierID string `json:"courierId"`; Start string `json:"start"`; End string `json:"end"`
    Load int `json:"load"`; City string `json:"city"`; OrderIDs []string `json:"orderIds"`; StartTime string `json:"startTime"`
    Remaining []PlanOrder `json:"remaining"`; GroupRadius *int `json:"groupRadius"`
}
```

`failPlan(msg)` → `PlanResult{OK:false, Message:msg, Rows:[]PlanRow{}, Remaining:[]PlanOrder{}, Geometry:[]LatLng{}}`.

Шаги `Plan(ctx,in)`:

1. `in.Load <= 0` → `failPlan("Укажи, сколько бутылей берём в рейс")`.
2. `entries` из `in.Orders`: пропустить пустой `TrimSpace(Address)`; `qty = o.Qty`, если `<=0` → 1; `number = o.Number`, если пусто → `strconv.Itoa(i+1)` (i — индекс в исходном массиве `Orders`, **включая пропущенные пустые**); `status="ok"`. Пусто → `failPlan("Список адресов пуст")`.
3. `city=TrimSpace(in.City)`; `serviceMin = p.ServiceMin` (<=0 → 10); `serviceSec = serviceMin*60`; `radius = p.GroupRadius` (<=0 → 100.0); `startSec = 9*3600`; `parseHM(in.StartTime)` → если ok, `startSec=v`.
4. **Кластеризация до геокодинга** `clusterEntries(entries)`: новый адрес присоединяется к первому кластеру с `sameAddressText(rep, addr)`; `rep` заменяется на адрес с большим `addressScore`; иначе новый кластер. Для каждого кластера `p.resolve(ctx, rep, city) → (pt, query, err)` (err игнорируется); всем членам `point=pt`, `query=query` (при err pt=nil).
5. **Clarify**: для каждой записи: `point==nil` → `status="clarify"`, `note="не найден — уточни адрес"`; иначе если `!point.Confident` → `status="clarify"`, `label = point.Label` или `order.Address`, `note="нашли неточно: "+label+" — уточни точный адрес"`. Для clarify — `PlanRow{ID,Number,Address,Query,Qty,Status:"clarify",Note,IsOrg}`, при `point!=nil` ещё `Lat/Lon/Label`. `clarifyRows` в порядке записей; `clarifyCount`; `clarifyMsg = " Не найдено точно: %d адрес(ов) — уточни их и пересчитай рейс."` (если >0).
6. **Остановы**: `groupPlanStops(entries, radius)` — только `status=="ok" && point!=nil`; запись присоединяется к первому останову с `metersBetween(stop.point, pt) <= radius` (добавляется `entry index`, `qty +=`), иначе новый останов. Порядок остановов — по первому вхождению.
7. **Старт/финиш** (раньше отбора по загрузке):
   - `startPt,_,err := resolve(TrimSpace(in.Start), city)`; err или nil → `PlanResult{OK:false, Rows:clarifyRows, Remaining:[], Geometry:[], Message:"Не удалось найти начало рейса: "+resolveErrText(err)+clarifyMsg}`.
   - `!startPt.Confident` → `OK:false, Rows:clarifyRows, ..., Message:"Уточни начало рейса: нашли неточно «"+Label+"»"+clarifyMsg`.
   - `endPt=startPt`; если `TrimSpace(in.End)!=""` — аналогично: `"Не удалось найти конец рейса: ..."` / `"Уточни конец рейса: нашли неточно «...»"`.
   - `resolveErrText(nil)="адрес не найден"`, иначе `err.Error()`.
8. **Отбор под загрузку** (`capacity=in.Load`):
   - Для каждого останова `st`: если `st.qty <= capacity` → кандидат `{point, entries, qty, cost: metersBetween(startPt, st.point)}`;
   - иначе останов не влезает целиком → идём по его записям `ei`: если `q > capacity` → `oversizedEntries[ei]=true`, `oversized=append(fmt.Sprintf("%s (%d бут.)", label, q))` (`label=order.Address`, либо `point.Label` если непуст); иначе кандидат `{entries:[ei], qty:q, cost: metersBetween(startPt, entry.point)}`.
   - `sort.SliceStable(cands, cost ascending)`; жадный набор: `used+qty <= capacity` → включить (entries в `includedEntry`), `used+=qty`.
   - `remaining`: все записи, кроме `status=="clarify"` и `includedEntry[i]`, в исходном порядке записей: `PlanOrder{ID,Address,Qty,Number,IsOrg}`, при `point!=nil` — `Lat/Lon/Label`; для `oversizedEntries[i]`: `Status="overload"`, `Note="больше загрузки"`.
   - `oversizedNote = " Больше загрузки: " + Join(oversized, ", ") + "."`.
   - Если `selected` пуст: `PlanResult{OK:true, Start:startPt, End:endPt, Rows:clarifyRows, Remaining:remaining, Geometry:[], Message: TrimSpace(fmt.Sprintf("В рейс на %d бутылей не влезло ни одного адреса", capacity)+oversizedNote+clarifyMsg)}`.
9. **Дороги**: `m=len(selected)`; `points=[startPt, selected.point..., endPt]`; `endNode=m+1`.
   - `trip, tripErr = Router.FindTrip(ctx, points, false, "first", "last")`.
   - `trip` валиден если `tripErr==nil && trip!=nil && len(trip.Order)==len(points)`; `seq` = значения `pos` из `trip.Order` с `0 < pos < endNode`, преобразованные `pos-1`; `valid` если `len(seq)==m` и все `0<=si<m`. Если valid: `baseSeq=seq`, `legs=trip.Legs`, `geometry=trip.Geometry`, `tripOK=true`.
   - **Независимо** от успеха trip: `mat, err := Router.TableDurations(ctx, points)`; если `err==nil && len(mat)==len(points)` и все строки длины `len(points)`: `dur = копия mat`, для `i!=j && dur[i][j] <= 0` → `1e9`; иначе если `err!=nil` → `tableErr=err`.
   - Если `baseSeq==nil`: при `dur!=nil` — подматрица `sub` размера `m+1`: `sub[i]=dur[i][:m+1]` для `i=0..m` (только старт + выбранные, **без endNode**); `tour=solvePathTSP(sub)`; `baseSeq` = `ni-1` для `ni>0`; если длина != m → откат к `[0..m-1]`; при `dur==nil`: `baseSeq=[0..m-1]`, `routeNote="Порядок без оптимизации: "+tripErr.Error()` (если tripErr!=nil), `routeNote += "; матрица недоступна: "+tableErr` (если tableErr!=nil).
10. **Приоритет организаций + локальный поиск**: `evalStops[si].org=true`, если хоть одна запись останова `IsOrg`. `finalSeq=baseSeq`; если `dur!=nil` → `finalSeq=optimizeOrder(baseSeq, dur, evalStops)`.
11. `finalNodes = [0, finalSeq[i]+1..., endNode]`. `sameAsTrip = tripOK && intSlicesEqual(finalNodes, trip.Order)`.
    - если `sameAsTrip && len(legs)==m+1` → оставить legs/geometry от trip;
    - иначе: `legs=nil; geometry=nil`; `ordered[i]=points[finalNodes[i]]`; `rt, err := Router.BuildRoute(ctx, ordered)`; если `err==nil && rt!=nil && len(rt.Legs)==m+1` → `legs=rt.Legs`, `geometry=rt.Geometry`; иначе `buildErr=err` (если err==nil, но длина не та — `buildErr` nil и `legs` потом нулевые!).
    - если `len(legs)==0`: `legs=make([]Leg,m+1)`; при `dur!=nil` заполнить `Leg{Duration: dur[from][to]}` (Distance=0) для каждого ребра; если `buildErr!=nil` → в `routeNote` через пробел `"Маршрут по дорогам недоступен: "+buildErr.Error()`.
12. `totalTime`, `totalDist` = суммы по legs.
13. **Строки и ETA**: `t=float64(startSec)`; `for pos, si := range finalSeq`: `st=selected[si]`; `leg=legs[pos]` (или нулевой); `t += leg.Duration`; `arrival=t`; `for j, ei := range st.entries`: `PlanRow{ID:order.ID, Number, Address, Query, Qty, Status:"ok", Lat, Lon, Label, IsOrg, ETA: formatHM(arrival)}`; `j==0` → `LegDuration=leg.Duration`, `LegDistance=leg.Distance`; иначе `SameVisit=true`. После останова `t = arrival + serviceSec`. Затем `rows = append(rows, clarifyRows...)`.
14. `msg`: если `len(remaining)>0`: `fmt.Sprintf("Осталось: %d адресов, %d бутылей.", len(remaining), sumQty)`; затем `msg = TrimSpace(Join([]string{msg, oversizedNote, clarifyMsg, routeNote}, " "))`.
15. Ответ: `PlanResult{OK:true, Start:startPt, End:endPt, Rows:rows, Remaining:remaining, TotalTime, TotalDist, Geometry:geometry, Message:msg}`.

**`resolve` в `RoutePlanner`** (`routing.go:561`):

- пусто → `(nil,"",ErrGeoNotFound)`;
- `variants=queryVariants(addr)`; если `TrimSpace(addr)` не найден в variants без учёта регистра (`EqualFold`) → вставить исходный `addr` первым;
- `firstQuery=withCity(variants[0], city)`; если `Geo==nil` → `(nil, firstQuery, ErrGeoNotFound)`;
- для каждого варианта `v`: `q=withCity(v,city)`; `pt,err=Geo.Resolve(ctx,q,city)`; при `err==nil && pt!=nil` → `(pt,q,nil)`; если err не `ErrGeoNotFound` и ещё не запоминали — `lastErr=err`; `ctx.Err()!=nil` → `(nil,q,ctx.Err())`;
- после цикла: `lastErr!=nil` → `(nil, firstQuery, lastErr)`; иначе `(nil, firstQuery, ErrGeoNotFound)`.

**Время (`parseHM`/`formatHM`)**:

- `parseHM(s)`: `TrimSpace`; пусто → false; `SplitN(":",2)`; `h` целое `0..24`; `m` (если есть) `0..59`; `h==24 && m!=0` → false; результат `h*3600+m*60`. Принимает `"9"`, `"09:05"`, `"24:00"`; не принимает `"9:5:0"` (второй кусок `"5:0"` не число).
- `formatHM(sec)`: `sec<0` → 0; `total=int(math.Round(sec/60))`; `h=total/60; m=total%60`; `fmt.Sprintf("%02d:%02d",h,m)`. Часы **не** сворачиваются по 24 (`"25:10"` валидно). Округление до минуты арифметическое (0.5 → вверх).

**TSP авто-маршрута** (`routing.go:657+`):

- `solvePathTSP(d)`: `n:=len(d)`; `n<=1` → `[0]`; если хоть одна строка не длины n → `[0]`; `n<=15` → `heldKarpPath(d,0)`; иначе `orOptPath(d, nearestNeighbourFrom(d,0))`.
- `heldKarpPath(d,start)`: открытый путь, начинается в `start`, посещает все остальные узлы (`rest`), матрица может быть асимметричной. `dp[mask][j]` — минимальная стоимость пути из `start`, покрывшего `mask`, закончившего в `rest[j]`; инициализация `dp[1<<j][j]=d[start][rest[j]]`; переходы `nm=mask|1<<k`, цена `dp[mask][j]+d[rest[j]][rest[k]]`; ответ — минимум `dp[full][j]`; восстановление по `parent`, разворот, в начало `start`. Сложность `O(2^m m^2)`, память `2^m * m` (при m=15: 32768×15).
- `nearestNeighbourFrom(d,start)`: жадный ближайший непосещённый; сравнение строго `<` (при равенстве первый по индексу); если `next<0` (все оставшиеся имели нечисловое/бесконечное?) — **есть защита**: берётся первый непосещённый.
- `orOptPath(d,tour)`: локальный поиск переноса отрезка длины `l=1..3`, `i` от 1 (старт не трогается) пока `i+l<=n`; `rest` без отрезка; вставка в позицию `p` от 1 до `len(rest)`, `p==i` пропускается; строгое улучшение `c < best-1e-9`; **не более 500 итераций**; после каждого улучшения — заново с начала.
- `pathCost(d,tour)` — сумма рёбер; при выходе индексов за границы ребро пропускается.
- `evalOrder(seq,dur,sw)`: `m=len(seq)`; если `seq` пуст → `dur[0][m+1]` (если есть), иначе 0. Иначе `prev=0; nonOrg=0`: для каждого `si` в seq: `node=si+1`; `cost += dur[prev][node]`; если `sw[si].org && nonOrg>0` → `cost += float64(nonOrg)*120.0`; если не org → `nonOrg++`; `prev=node`. В конце `cost += dur[prev][m+1]`.
  Смысл: организация не должна иметь перед собой (в порядке объезда) уже поставленные домашние точки; штраф = 120 с за каждую такую домашнюю точку.
- `optimizeOrder(seq,dur,sw)`: `n<=1` → копия; `out=копия(seq)`, `best=evalOrder`; до 200 итераций: сначала **2-opt** (разворот отрезка `[i..j]`, `0<=i<j<n`, копия, проверка `evalOrder < best-1e-9`; при первом улучшении перейти к следующей итерации); если улучшения не было — **Or-opt**: `l=1..3`, `l<n`, `i: 0..n-l`, `seg=out[i:i+l]`, `rest=out[:i]+out[i+l:]`, `pos=0..len(rest)`, `pos==i` пропустить, вставка `rest[:pos]+seg+rest[pos:]`; первое улучшение → следующая итерация; если улучшений нет — стоп.
- `legs` всегда `m+1` при нормальном сценарии (start→…→end). Если `/trip` вернул order, но finalSeq изменён `optimizeOrder`, делается `/route` по финальному порядку; геометрия `/trip` при этом не используется.

### 2.6 Поведение при отказах OSRM (авто)

- `/trip` недоступен, `/table` доступен: порядок из TSP (по подматрице без endNode), затем `optimizeOrder`, затем `/route`; при отказе `/route` — `legs` из `dur` (только duration), `geometry` `null` (!), в `message` через `routeNote` строка `"Маршрут по дорогам недоступен: ..."`.
- `/table` недоступен, `/trip` недоступен: порядок = порядок отбора (по возрастанию расстояния от старта, **без** приоритета организаций, т.к. `optimizeOrder` не вызывается), попытка `/route`; `routeNote = "Порядок без оптимизации: <tripErr>; матрица недоступна: <tableErr>"`.
- `/trip` успешен, `/table` нет: порядок OSRM, приоритет организаций **не** применяется (`finalSeq=baseSeq`), legs/geometry от trip (или `/route`, если бы порядок изменился — но он не меняется).
- `Router==nil`: `tripErr="маршрутизатор не настроен"`, `tableErr` не ставится (Router==nil ветка), порядок identity, `geometry=null`, legs нулевые, note `"Порядок без оптимизации: маршрутизатор не настроен"`.

### 2.7 Формат ошибок вне `PlanResult`

`errJSON(msg)` = `{"ok":false,"error":msg}` (строка JSON). Используется для: «нет данных для маршрута…», «некорректный снимок», «нет доступа», «некорректный json запроса», «укажи дату», ошибка маршалинга. Фронт (`App.vue:2108`) читает `res.error || res.message`.

### 2.8 Фронтенд авто-маршрута

`App.vue:2088 callRoutePlan()`:

```ts
const body = {
  date: activeDate,
  courierId: routeForm.courierId,
  start: routeForm.start,
  end: routeForm.end,
  load: Number(routeForm.load) || 0,
  city: routeForm.city,
  startTime: routeForm.startTime,
};
const raw = await Svc.RoutePlan(JSON.stringify(body));
const res = JSON.parse(raw);
if (!res.ok) {
  routeError = res.error || res.message || "Не удалось построить маршрут";
  return;
}
routeResult.value = res;
```

`applyRouteOrder()`: для `res.rows` с `row.id && row.status === "ok"` ищет заказ по `id`, шлёт мутацию `{...o, courierId, status: o.status==="new"?"assigned":o.status, routeSeq: seq++}` (seq 1..N только по ok-строкам). Остальные поля, задействованные в UI: `rows[].number/address/query/qty/lat/lon/label/status/note/legDuration/legDistance/sameVisit/isOrg/eta`, `start`, `end`, `remaining[]` (`qty` для суммы), `totalTime`, `totalDist`, `geometry`, `message`. Панель «Авто-маршрут» карту не использует (Leaflet-карта — только у планировщика).

---

## 3. Планировщик «Маршруты» (`internal/routesort`)

### 3.1 Размещение данных и жизненный цикл

- Корневой `newService`: для `runtime.GOOS != "android"` вызывается `rsapp.New(filepath.Join(dir,"routesort"))`; ошибка → `routeSort=nil` (все прокси-методы возвращают пустые значения/ошибку `"модуль сортировки маршрутов недоступен"`; `PlanRun`/`Sort` — `{Message: errRouteSortUnavailable.Error()}`). На Android `routeSort` всегда nil.
- `app.New(dataDir)`:
  - `store.Open(filepath.Join(dataDir,"route-sort.db"))` → фактически `<dataDir>/routesort/route-sort.db`;
  - `cfg := loadSettings(dataDir)` → `<dataDir>/routesort/geocoder.json`;
  - `geo := geocode.New("RouteSort/0.1 (address route sorter)")`; `geo.GeoapifyKey = cfg.GeoapifyKey`; `osrm.New(userAgent)`; `settingsPath = dataDir/geocoder.json`; `groupRadius=cfg.GroupRadius`; `returnToDepot=cfg.ReturnToDepot`; `places=cfg.Places`.
- `Service.Close()` закрывает `store`.
- Мьютекс `s.mu` сериализует `Sort`, `PlanRun`, `ReorderRun`, `Suggest*`, синонимы, настройки (`Suggest` берёт `s.bias` под мьютексом и отпускает его на время сети; `Sort`/`PlanRun` держат на всё время).

### 3.2 JSON-модели (`internal/routesort/models/models.go`)

```go
type Row struct {
    Index int `json:"index"`; Position int `json:"position,omitempty"`; Address string `json:"address"`
    Qty int `json:"qty"`; Empty bool `json:"empty"`
}
type Point struct {
    Lat float64 `json:"lat"`; Lon float64 `json:"lon"`; Label string `json:"label"`
    City string `json:"city"`; Country string `json:"country"`; CountryCode string `json:"countryCode"`
    Confident bool `json:"confident,omitempty"`
}
type LatLng struct { Lat float64 `json:"lat"`; Lon float64 `json:"lon"` }
type PreviewResult struct {
    Rows []Row `json:"rows"`; TotalLines int `json:"totalLines"`; EmptyCount int `json:"emptyCount"`; AddressCount int `json:"addressCount"`
}
type SortRow struct {
    Number string `json:"number"`; Index int `json:"index"`; Extra bool `json:"extra"`
    Address string `json:"address"`; Query string `json:"query"`; Qty int `json:"qty"`
    Lat float64 `json:"lat"`; Lon float64 `json:"lon"`; Label string `json:"label"`
    Status string `json:"status"` // ok | unresolved | suspicious | clarify
    Note string `json:"note"`; LegDuration float64 `json:"legDuration"`; LegDistance float64 `json:"legDistance"`
    SameVisit bool `json:"sameVisit,omitempty"`
}
type Extra struct { Anchor int `json:"anchor"`; Address string `json:"address"` }
type SortRequest struct {
    Text string `json:"text"`; Depot string `json:"depot"`; City string `json:"city"`
    Overrides map[string]string `json:"overrides"`; Extras []Extra `json:"extras"`
    GroupRadius *int `json:"groupRadius"`; ReturnToDepot *bool `json:"returnToDepot"`
}
type Settings struct {
    GeoapifyKey string `json:"geoapifyKey"`; GroupRadius int `json:"groupRadius"`
    ReturnToDepot bool `json:"returnToDepot"`; Places []string `json:"places"`
}
type PlanOrder struct {
    Address string `json:"address"`; Qty int `json:"qty"`; Number string `json:"number"`
    Index int `json:"index"`; Extra bool `json:"extra"`; Position int `json:"position,omitempty"`
}
type PlanRequest struct {
    Orders []PlanOrder `json:"orders"`; Start string `json:"start"`; End string `json:"end"`; Load int `json:"load"`
    City string `json:"city"`; Overrides map[string]string `json:"overrides"`; GroupRadius *int `json:"groupRadius"`
}
type ReorderRequest struct {
    Rows []SortRow `json:"rows"`; Start string `json:"start"`; End string `json:"end"`; City string `json:"city"`
    Overrides map[string]string `json:"overrides"`; GroupRadius *int `json:"groupRadius"`
}
type PlanResult struct {
    Start *Point `json:"start"`; End *Point `json:"end"`; Rows []SortRow `json:"rows"`
    Remaining []PlanOrder `json:"remaining"`; TotalTime float64 `json:"totalTime"`; TotalDist float64 `json:"totalDist"`
    Geometry []LatLng `json:"geometry"`; Message string `json:"message"`
}
type SortResult struct {
    Numbers []int `json:"numbers"`; ExtraNumbers []string `json:"extraNumbers"`; Rows []SortRow `json:"rows"`
    TotalTime float64 `json:"totalTime"`; TotalDist float64 `json:"totalDist"`; Geometry []LatLng `json:"geometry"`
    Depot *Point `json:"depot"`; Circular bool `json:"circular"`; Roundtrip bool `json:"roundtrip"`
    Garbage bool `json:"garbage"`; Message string `json:"message"`
}
type Progress struct { Stage string `json:"stage"`; Done int `json:"done"`; Total int `json:"total"`; Message string `json:"message"` }
type Synonym struct { Original string `json:"original"`; Display string `json:"display"`; Corrected string `json:"corrected"` }
func NormalizeKey(s string) string { // lower, collapse whitespace, trim trailing "."
    s = strings.Join(strings.Fields(strings.ToLower(strings.TrimSpace(s))), " ")
    return strings.TrimSuffix(s, ".")
}
```

Замечания: `PlanResult` не имеет `ok`; пустые/неинициализированные срезы в Go маршалятся как `null` (например `geometry` при отказе `/route` в `PlanRun`/`ReorderRun`, `rows` при раннем отказе `resolveRunEnds`). Фронт везде использует `res.rows || []`, `res.geometry || []`. В Rust-порте для совместимости лучше отдавать `[]`, но учитывать, что Go местами отдаёт `null` (для строгих тестов — проверить, что ожидает фронт).

### 3.3 SQLite `route-sort.db` (`store`)

Открытие: `sql.Open("sqlite", path+"?_pragma=busy_timeout(5000)&_pragma=journal_mode(WAL)")` (драйвер `modernc.org/sqlite`), `os.MkdirAll(dir, 0o755)`.

Схема:

```sql
CREATE TABLE IF NOT EXISTS synonyms (
  original TEXT PRIMARY KEY, corrected TEXT NOT NULL,
  updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE TABLE IF NOT EXISTS geocache (
  key TEXT PRIMARY KEY, lat REAL NOT NULL, lon REAL NOT NULL, label TEXT NOT NULL DEFAULT '',
  city TEXT NOT NULL DEFAULT '', country TEXT NOT NULL DEFAULT '', country_code TEXT NOT NULL DEFAULT '',
  confident INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
```

Миграции (ошибка с `duplicate column` игнорируется):

```
ALTER TABLE geocache ADD COLUMN country_code TEXT NOT NULL DEFAULT '';
DELETE FROM geocache WHERE country_code = '';
ALTER TABLE synonyms ADD COLUMN display TEXT NOT NULL DEFAULT '';
ALTER TABLE geocache ADD COLUMN confident INTEGER NOT NULL DEFAULT 0;
```

`refreshCache`: читает `meta.geocode_version`; если != `"4"` → `DELETE FROM geocache`, UPSERT `('geocode_version','4')`.

Методы:

- `Synonym(original)` → `SELECT corrected WHERE original = NormalizeKey(original)`; `("",false,nil)` при `ErrNoRows`.
- `SaveSynonym(original, corrected)` → UPSERT `(NormalizeKey(original), corrected, TrimSpace(original))` в `(original, corrected, display)`; `updated_at=datetime('now')`.
- `UpdateSynonym(original, corrected)` → `UPDATE synonyms SET corrected=?, updated_at=datetime('now') WHERE original=NormalizeKey(original)` (display не меняется).
- `DeleteSynonym(original)` → DELETE по `NormalizeKey`.
- `ListSynonyms()` → `SELECT original, display, corrected ORDER BY updated_at DESC, original`; если `TrimSpace(display)==""` → `display=original`.
- `CachedPoint(address)` → `SELECT lat,lon,label,city,country,country_code,confident WHERE key=NormalizeKey(address)`.
- `SavePoint(address, Point)` → UPSERT по `NormalizeKey(address)` всех полей, включая `confident` (0/1), `updated_at=datetime('now')`.

### 3.4 Разбор текста (`parser`)

`Parse(text) []Row`:

- заменить `\r\n` и `\r` на `\n`; Split по `\n`; нумерация `Index = i+1` (1-based, пустые строки сохраняются);
- завершающие пустые строки обрезаются (`for len>0 && last.Empty` → pop);
- `Row{Index, Position, Address, Qty, Empty: Address==""}`.

`splitLine(line) (addr string, qty, pos int)`:

- если есть `\t`: разбить, каждый кусок `TrimSpace`; `first=parts[0]`:
  - `first == ""`: если `len(parts)>=3` → `addressQtyColumns(parts[1:])`; при ok вернуть `(a,q,0)`.
  - иначе если `first` — целое `1..1000000` (`positiveInt`) → `addressQtyColumns(parts[1:])`; при ok вернуть `(a,q,n)` (позиция = first).
- иначе (или если не сработало): `addr,qty = splitAddressQty(line)` (та же логика, что `addressQtyColumns` по частям `line`, без позиции).
- `addressQtyColumns(parts)`: идём по непустым: первый — адрес (если он «целое число» → fail); следующий «маленький» положительный int `1..999` (`smallInt`) — количество (break); если qty не найден и в адресе есть `;` (`LastIndex(";")>0`), а хвост после `;` — `smallInt` → qty = он, адрес = `TrimSpace(до ;)`; `qty<=0` → 1.
- Следствия: формат `[позиция]\tадрес\t[бутылей]`; позиция >0 — «старая» позиция маршрута, пустая позиция — новый адрес; `qty` по умолчанию 1. Доп. колонка с телефоном (`+7949...`) не является `smallInt` (>999 или не число) и игнорируется.
- Примеры из тестов: `"1\tАртема 98-412\t1"` → pos=1, qty=1; `"2\tАртема 98-125\t2"` → pos=2, qty=2; `"\tВатутина 5-55\t2"` → pos=0, qty=2; `"4\tМира 11а; 4"` → pos=4, addr `"Мира 11а"`, qty=4; `"Мира 3\t2"` → addr `"Мира 3"`, qty=2; `"Куйбышева 147-34"` → qty=1; `"Артема 110\t3\t+79493052566"` → addr `"Артема 110"`, qty=3.

`NonEmpty(rows)` — только `!Empty`.

### 3.5 Адресная логика планировщика (`app/address.go`)

Те же `cleanQuery`, `streetHouse`, `houseBase`, `queryVariants`, `addressTokens`, `tokensMatch`, `sameAddressText`, `addressScore` (см. §2.4 — код совпадает, включая `normalizeAddr`, словари, `streetHouse` в нижнем регистре и `queryVariants` max 3).

Дополнительно:

- `addressPrefix(s)`: токены исходного (не нормализованного) `s`; для `i` слева направо первая пара `(toks[i], toks[i+1])`, где `isWordToken(normalize(toks[i])) && len>=3 && startsWithDigit(toks[i+1]) && !addressNoise[low] && !officeWords[low]` → `Join(toks[:i+2]," ")` (сохраняет исходный регистр; первая подходящая, а не крайняя справа, как в `streetHouse`).
- `stripTrailingNumbers(s)`: `Fields`; пока `len>1 && startsWithDigit(last)` — убрать последний; `Join(" ")`.
- `suggestQueryVariants(s)` (для подсказок, max 4):
  - `clean=cleanQuery(s)`;
  - если `p=addressPrefix(s)` непуст → `add(p)`, `add(houseBase(p))`;
  - `add(clean)`, `add(houseBase(s))`, `add(stripTrailingNumbers(clean))`;
  - `add` отбрасывает `TrimSpace` длиной <2 рун и дубликаты по `normalizeAddr`; затем обрезка до 4.
  - Примеры (тест): `"Артема 112-59 код 20"` → `["Артема 112-59","Артема 112","Артема 112-59 код 20","Артема 112 код 20"]`; `"Щорса 110-206 Вниз Елки"` → `["Щорса 110-206","Щорса 110","Щорса 110-206 Вниз Елки","Щорса 110 Вниз Елки"]`; `"Вишневского роддом 22к"` → `["Вишневского роддом 22к","Вишневского роддом"]`; `"Мира"` → `["Мира"]`.

### 3.6 Геокодер планировщика (`internal/routesort/geocode`)

```go
type Client struct {
    PhotonURL string       // "https://photon.komoot.io/api/"
    NominatimURL string    // "https://nominatim.openstreetmap.org/search"
    GeoapifyURL string     // "https://api.geoapify.com/v1/geocode/search"
    AutocompleteURL string // "https://api.geoapify.com/v1/geocode/autocomplete"
    GeoapifyKey string
    UserAgent string       // "RouteSort/0.1 (address route sorter)"
    HTTP *http.Client      // Timeout: 15s
    // mu, lastPhoton, lastNomi, lastGeo time.Time
    // centerMu, centers map[string]Point
    // suggestMu, suggestCache map[string]suggestEntry (at time.Time, points []Point)
}
```

Константы: `photonInterval=150ms`, `nominatimInterval=1100ms`, `geoapifyInterval=250ms`, `geoapifyTimeout=6s`, `defaultTimeout=15s`, `photonLimit=8`, `nominatimLimit=5`, `geoapifyLimit=5`, `suggestRadius=50000` (круг для autocomplete), `suggestNearRadius=80000` (метры вокруг известной точки), `suggestCacheTTL=5min`, `suggestCacheSize=256`.

Все запросы — `GET` с заголовком `User-Agent`; не-200 → ошибка `"unexpected status <status>"`; тело читается потоково (`json.NewDecoder(resp.Body)`), лимита на размер тела в этом клиенте нет. `gate(ctx,last,interval)` — глобальный мьютекс + ожидание `interval - time.Since(last)` до отправки; таймер прерывается по `ctx.Done()`; если ожидания не было — `*last=time.Now()` (обновляется и после неудачного запроса).

**Провайдеры (запросы/ответы):**

1. **Geoapify search** (`geoapify(ctx, query, city, countryCode) (best, fallback *Point, err error)`):

```
GET {GeoapifyURL}?text=<esc(query)>&format=json&limit=5&lang=ru&apiKey=<esc(key)>[&filter=countrycode:<cc>]
```

- контекст с таймаутом 6 с; при ошибке и `strings.Contains(err.Error(),"429")` — пауза 500 мс (или `ctx.Done()`) и один повтор;
- по результатам: пропуск `(lat==0&&lon==0)`, `!addressLevel()`, `!streetRelevant(query, it)` (та же логика `meaningfulWords`); `label=Formatted` или `Street+" "+Housenumber`;
- `Point{Lat,Lon,Label, City: firstNonEmpty(City,Town,Village,Municipality,Suburb,District), Country, CountryCode: lower}`;
- `countryOK = countryCode=="" || p.CountryCode==countryCode`; `cityOK = city=="" || geoapifyInCity(it,city)` (поля City, Town, Village, Municipality, Suburb, District, County, State);
- `fallback = p` первый при `fallback==nil && countryOK`;
- уверенный: `countryOK && cityOK && (!hasHouse || it.Housenumber!="")` → вернуть `p`.
- иначе `(nil, fallback, nil)`.

2. **Geoapify autocomplete** (`suggestGeoapify(ctx, text, city, near, limit)`):

```
GET {AutocompleteURL}?text=<esc(text)>&format=json&limit=<limit>&lang=ru&apiKey=<esc(key)>
    [&filter=circle:<lon(center)>,<lat(center)>,50000]
```

- `center` = `*near` если `near!=nil`, иначе `cityCenter(ctx, city)`; `cityCenter` делает Geoapify search `text=<city>&limit=1` и кэширует в `centers[cityKey(city)]` (ошибки не кэшируются); только при наличии ключа;
- таймаут 6 с; при ошибке пауза 400 мс (или ctx) и один повтор;
- фильтр результатов: не `(0,0)`, `Formatted!=""`, `addressLevel()`, и если `city!=""` → `geoapifyInCity`; `label=Formatted`; `City=firstNonEmpty(...)`; `CountryCode=lower`; `limit` штук.
- **Confident не выставляется** (подсказки).

3. **Photon** (`photon(ctx, query, city, countryCode)` для `GeocodeVariants`):

```
GET {PhotonURL}?q=<esc(query)>&limit=8
```

(без `addressdetails`; `lat/lon` не передаются в обычном поиске)

```json
{"features":[{"geometry":{"coordinates":[lon,lat]},"properties":{"name":"...","street":"...","housenumber":"...","city":"...","town":"...","village":"...","municipality":"...","district":"...","county":"...","state":"...","country":"...","countrycode":"UA"}}]}
```

- координаты `Lat=coordinates[1]`, `Lon=coordinates[0]`; `City=firstNonEmpty(city,town,village,municipality)`; `Country`; `CountryCode=lower(countrycode)`; `Label = TrimSpace(street+" "+housenumber)` если `street!=""`, иначе `Name`;
- `fallback` — первый фича с `CountryCode==countryCode` (или любой, если cc пуст);
- уверенный: `(city=="" || photonInCity(f,city))` (City, Town, Village, Municipality, District, County, State) и `(cc=="" || EqualFold(p.CountryCode, cc))` → вернуть; иначе `(nil, fallback, nil)`.

4. **Photon подсказки** (`suggestPhoton(ctx, text, city, near, limit)`):

```
GET {PhotonURL}?q=<esc(text)>&limit=8[&lat=<near.Lat или центр города>&lon=<...>]
```

- `lat/lon`: если `near!=nil` — из `near`; иначе `photonCityCenter(ctx,city)` — Photon `q=<city>&limit=1`, кэш `centers["photon:"+cityKey(city)]` (кэшируется только успех);
- `Label`: если `Street!=""` → `TrimSpace(Street+" "+Housenumber)` + (если `firstNonEmpty(City,Town,Village)!=""` → `", "+town`); иначе `Name`; пустой label → пропуск;
- если `near!=nil`: отбросить при несовпадении `CountryCode` (если оба непусты, `!EqualFold`), `d=haversine(near,p)`; отбросить `d>80000`; копить `{point,dist}`; затем **сортировка по dist возрастанию**, взять `limit` первых;
- иначе: фильтр `city=="" || photonInCity(f,city)`; порядок как пришёл; взять `limit`.
- `limit` по умолчанию 6, если `<=0` или `>8`; иначе `limit`.

5. **Nominatim** (`nominatim(ctx, query, city, countryCode)`):

```
GET {NominatimURL}?q=<esc(query)>&format=jsonv2&limit=5&addressdetails=1&accept-language=ru[&countrycodes=<cc>]
```

- ответ `[]nominatimItem` (lat/lon строки → `ParseFloat`; `display_name`; `address.{city,town,village,municipality,city_district,county,state,country,country_code}`);
- `Point{Lat,Lon,Label:DisplayName, City: firstNonEmpty(City,Town,Village,Municipality), Country, CountryCode: lower}`;
- `fallback` — первый с `cc=="" || EqualFold(p.CountryCode, cc)`;
- вернуть первый, у которого `city=="" || nominatimInCity(it,city)` (City, Town, Village, Municipality, CityDistrict, County, State); иначе `(nil, fallback, nil)`.
- ВНИМАНИЕ: Nominatim-результат с пустым `CountryCode` (частый случай у OSM) НЕ проходит проверку `countryOK` для fallback, но **может** быть возвращён как уверенный (`best`), т.к. условие города не включает страну! (В `GeocodeVariants` p.Confident=true, CountryCode="".)

**`GeocodeVariants(ctx, queries, city, countryCode) (*Point, int, error)`** — основной вход `resolve`:

- пустой `queries` → `ErrNotFound` (`errors.New("address not found")`).
- `city=TrimSpace(city)`; если пуст → `city = ExpectedCity(queries[0])`; `cc=lower(TrimSpace(cc))`.
- Если `GeoapifyKey != ""`: для `i,q` — `geoapify(ctx,q,city,cc)`:
  - `p!=nil` → `p.Confident=true`, вернуть `(p,i,nil)`;
  - если `geoFallback==nil && fb!=nil` → `geoFallback=fb; geoFallbackIdx=i`;
  - если `err!=nil && gerr==nil` → `gerr=err`; при `ctx.Err()!=nil` → вернуть ошибку ctx.
- `osmQueries = queries`; если ключ есть и `len(queries)>1` → `osmQueries = queries[len(queries)-1:]` (в OSM идёт только последний, самый простой вариант; `osmIdx` для него = `len(queries)-1`).
- Для каждого `q` в `osmQueries`:
  - если `GeoapifyKey == ""`: `photon(ctx,q,city,cc)` → `p!=nil` → Confident=true, вернуть `(p, osmIdx, nil)`; fallback запомнить; ошибку в `perr`.
  - затем всегда `nominatim(ctx,q,city,cc)` → `p!=nil` → Confident=true, вернуть; fallback; ошибку в `perr`.
- Если ничего не нашли уверенно: `geoFallback!=nil` → вернуть его (`Confident=false`); иначе `fallback!=nil && countryCode==""` → вернуть (`Confident=false`); иначе если `gerr!=nil && perr!=nil` → `fmt.Errorf("geocode: geoapify: %v; nominatim: %w", gerr, perr)`; иначе `ErrNotFound`.
  - Т.е. при заданном `countryCode` неточный fallback не возвращается (нужен для исправления страны).

**`ExpectedCity(query)`**: взять хвост после последней запятой; `TrimSpace`; `looksLikeCity(tail)`:

- длина ≥3 рун; все руны — буквы, пробел, `-`, `.` (цифры запрещены);
- `cityKey(tail)` не из стоп-списка: `ул, улица, пер, переулок, пр, проспект, просп, бул, бульвар, пл, площадь, ш, шоссе, наб, набережная, кв, квартира, дом, д, корп, корпус, стр, строение`;
- иначе вернуть хвост. Примеры: `"Мира 3е-43, Донецк"` → `"Донецк"`; `"Мира 3е-43, 43"` → `""`; `"улица Ленина, д. 5"` → `""`; `"18 Партизан 50, Донецк"` → `"Донецк"`.

**`CityMatches` / `fieldMatches` / `cityKey` / `meaningfulWords`** — те же, что в §2.4 (в `geocode.go` свои копии; `fieldMatches(field,expected)`: `field==""` → false, иначе `CityMatches`).

**`SuggestNear(ctx, text, city, near, limit)`** (12 с контекст в `Service.Suggest`):

- `text=TrimSpace`; пусто → `nil,nil`; `limit<=0||limit>8` → 6; проверить `cachedSuggest(text,city,near,limit)` → вернуть;
- если `GeoapifyKey != ""`: `suggestGeoapify` → если есть точки → `storeSuggest`, вернуть; при `ctx.Err()` → ошибка; иначе `suggestPhoton` → если есть → `storeSuggest`, вернуть; если `gerr!=nil && perr!=nil` → вернуть `gerr`; иначе `storeSuggest(nil)` → `nil,nil`;
- иначе: `suggestPhoton`; ошибка → вернуть; `storeSuggest`; вернуть.
- Ключ кэша: `lower(TrimSpace(text))+"|"+lower(TrimSpace(city))` + (если near: `fmt.Sprintf("|%.3f,%.3f",near.Lat,near.Lon)`) + `|limit`. TTL 5 мин; при `len(cache)>=256` кэш полностью очищается; пустой результат тоже кэшируется (в ветке с ключом).
- `SuggestPhoton(ctx,text,city,near,limit)` — только `suggestPhoton` без кэша (используется `SuggestFast`, контекст 8 с); лимит нормализуется так же (6 если вне 1..8).
- `mergeSuggestions(primary, extra, limit)` — объединяет списки, отбрасывая дубли с расстоянием `<60 м` или одинаковым `NormalizeKey(Label)`; **в текущем коде не используется** (фронт сам мержит по label).

**`Service.suggestByVariants`**: `variants := suggestQueryVariants(text)`; для каждого варианта последовательно: `SuggestPhoton` (если `photonOnly`/`SuggestFast`) или `SuggestNear`; при `err==nil && len(pts)>0` — вернуть; при `err!=nil` — запомнить `lastErr` и `break` (считать сервис недоступным); при `ctx.Err()!=nil` — break. Если варианты кончились без результата — `(nil,lastErr)`. `bias` (последняя успешно разрешённая точка) читается под мьютексом и передаётся как `near`.

### 3.7 OSRM-клиент планировщика (`internal/routesort/osrm`)

Идентичен `OSRMClient` из `geo.go` по протоколу и поведению:

- `Bases = ["https://routing.openstreetmap.de/routed-car", "https://router.project-osrm.org"]` (перебираются по порядку при ошибке), `UserAgent = userAgent` (`"RouteSort/0.1 (address route sorter)"`), `HTTP.Timeout = 30s`, лимит чтения тела `32 MiB`.
- `coords(pts)`: `fmt.Sprintf("%.6f,%.6f", p.Lon, p.Lat)` через `;`.
- `FindTrip(ctx, pts, roundtrip, source, destination)`:
  - `len(pts)<2` → `&Trip{Order:[]int{0}}, nil`;
  - `GET {base}/trip/v1/driving/{coords}?overview=full&geometries=geojson&steps=false`, далее при `roundtrip` — `&roundtrip=true`, иначе `&roundtrip=false&source=<source>&destination=<destination>`;
  - ответ: `code`, `waypoints[].waypoint_index`, `trips[0].geometry.coordinates [][lon,lat]`, `trips[0].legs[{duration,distance}]`;
  - принимать только `code=="Ok"`, `len(trips)>0`, `len(waypoints)==len(pts)`;
  - **`Order[waypoint_index] = i`** (waypoints идут в порядке входных точек; order — массив «позиция посещения → индекс входной точки»); `Geometry` — `{Lat:p[1], Lon:p[0]}`; `Legs` — как есть;
  - если `waypoint_index` вне `[0,len(pts))` → ошибка `"osrm: bad trip order"` (без перебора других баз!).
  - Нет маршрута — `"серверы маршрутизации недоступны"`.
- `TableDurations(ctx, pts)`: `<2` → ошибка `"osrm: matrix needs at least two points"`; `GET {base}/table/v1/driving/{coords}?annotations=duration`; `code=="Ok"` и `len(durations)==len(pts)` → вернуть `durations`.
- `BuildRoute(ctx, pts)`: `<2` → `&Route{}, nil`; `GET {base}/route/v1/driving/{coords}?overview=full&geometries=geojson&steps=false`; `code=="Ok" && len(routes)>0` → `Legs`, `Geometry` (`{Lat:c[1],Lon:c[0]}`); иначе перебор баз; в конце `"серверы маршрутизации недоступны"`.
- Null/0/отрицательные `duration` в `durations`: Go `encoding/json` кладёт `null` в `float64` как 0; в `Sort` и `PlanRun`/`optimize` явно заменяются на `1e9` там, где это предусмотрено (`Sort`: `i!=j && <=0` → `1e9`; `positionedCostMatrix`: `<0 || Inf || NaN` → `1e12`, **0 остаётся 0**; `PlanRun` матрицу `/table` не использует).
- `/trip` не ретраится на 429 и не имеет таймаута короче клиентского 30 с.

### 3.8 TSP-пакет (`internal/routesort/tsp`)

- `Solve(d [][]float64) []int` — замкнутый цикл, узел 0 фиксирован (старт и финиш): при `n<=1` → `[0]`; не квадратная/несоответствующая матрица → `[0]`; `n<=15` → `heldKarp(d)`, иначе `orOpt(d, nearestNeighbour(d))`.
  - `heldKarp`: `dp[mask][j]` по узлам `1..n-1` (`m=n-1`), старт 0: `dp[1<<j][j]=d[0][j+1]`; переходы `dp[mask][j]+d[j+1][k+1]`; финал `min_j dp[full][j]+d[j+1][0]`; восстановление → `[0, ...]`.
  - `nearestNeighbour` = `nearestNeighbourFrom(d,0)`; **без защиты от `next<0`** (рассчитывает на заполненную конечную матрицу).
  - `orOpt(d,tour)`: перестановка отрезков `l=1..2`, `i` от 1, `i+l<=n`, вставка в позиции `p=1..len(rest)`, `tourCost` считается с замыканием `tour[(i+1)%n]`; цикл `for { ... if !improved return }` — **без ограничения итераций**; строгое улучшение `c < best-1e-9`.
- `SolvePath(d [][]float64, start int) []int` — открытый путь из `start`: `n<=1` → `[0]`; проверка квадратности; `start` вне диапазона → 0; `n<=15` → `heldKarpPath(d,start)`, иначе `orOptPath(d, nearestNeighbourFrom(d,start))`.
  - `heldKarpPath` — тот же алгоритм, что в `routing.go` (см. §2.5).
  - `orOptPath`: `l=1..3`, `i` от 1, вставка `p=1..len(rest)`, `pathCost` без замыкания; без лимита итераций.

В `PlanRun` этот пакет **не используется** (там только OSRM `/trip`, иначе identity). В `Sort` — используется.

### 3.9 `Service.resolve` — как планировщик геокодирует адрес

```go
type resolved struct { query string; point *models.Point; err error }
func (s *Service) resolve(ctx context.Context, pasted string, overrides map[string]string, city, countryCode string) resolved
```

1. `base=pasted`; если `ov=TrimSpace(overrides[pasted])` непуст → `base=ov`; иначе если `syn,ok,err := store.Synonym(pasted)` и `err==nil && ok` → `base=syn` (синоним хранится по `NormalizeKey(pasted)`).
2. `bases := queryVariants(base)`; если `TrimSpace(base)` не найден в них без учёта регистра → вставить `TrimSpace(base)` первым. `queries[i] = withCity(bases[i], city)` (город через `NormalizeKey`-подстроку; см. §2.4).
3. `expected := city`; если пуст → `geocode.ExpectedCity(queries[0])`.
4. **Если `countryCode == ""`**: для `i,q` по `queries`: `p,ok,err := store.CachedPoint(q)`; если `err==nil && ok && geocode.CityMatches(p.City, expected)`:
   - если `i>0 && bases[i] != pasted` → `saveAutoSynonym(pasted, bases[i])`;
   - `s.bias = p`; вернуть `{query:q, point:p}`.
   - Кэш проверяется **до** провайдеров; `Confident` берётся из строки кэша как есть; страна не проверяется (в старых строках её может не быть).
5. `p, idx, err := geo.GeocodeVariants(ctx, queries, city, countryCode)`; `err!=nil` → `{query:queries[0], err}`.
6. `idx` вне диапазона → 0; `query=queries[idx]`; `store.SavePoint(query,*p)` (сохраняется и `Confident=false`!); если `bases[idx] != pasted` → `saveAutoSynonym(pasted, bases[idx])`; `s.bias=p`; вернуть `{query, p}`.
7. `saveAutoSynonym(pasted, base)`: если для `pasted` уже есть синоним (`store.Synonym` → `has`) — **не перезаписывать** (ручной синоним главнее); иначе `SaveSynonym(pasted, base)`.
   - Примечание: при попадании в кэш на варианте `i>0` автосиноним сохраняется; при `i==0` — нет. При геокодинге — если выбранный `bases[idx] != pasted`.

### 3.10 `Service.Sort` (legacy-метод, полный текстовый планировщик)

Вход `SortRequest`: `Text, Depot, City, Overrides, Extras, GroupRadius *int, ReturnToDepot *bool`. Вызывает `parser.Parse`, `clusterEntries`, `resolve` (параллельно), `/trip` или `/table`+`tsp`+`/route`. Используется ли фронтом сейчас — **нет** (в `frontend/src` вызовов `Rs.Sort/Preview/Paste/CopyText/ListSynonyms/UpdateSynonym/DeleteSynonym` нет), но методы экспортированы и описаны в `docs/client.md` (старая вкладка RouteSort). Для паритета нужно реализовать.

Шаги:

1. `ctx` 4 мин; `rows := parser.Parse(req.Text)`; `active := parser.NonEmpty(rows)`; если пусто → `SortResult{Message:"Список адресов пуст — вставь адреса из буфера обмена"}`; `city := TrimSpace(req.City)`.
2. `extras := numberExtras(req.Extras, len(rows))`: для каждого `Extra` с непустым `TrimSpace(Address)` и `1 <= Anchor <= totalLines`: `counts[anchor]++`; номер `fmt.Sprintf("%d-%d", anchor, counts[anchor]+1)` → первый «10-2», второй «10-3»; пустые/вне диапазона пропускаются.
3. `entries`: для `active` — `entry{row, number: Itoa(row.Index)}`; для extras — `entry{row: Row{Address: ex.address}, number: ex.number, extra:true}` (Index=0, Qty=0).
4. `clusters := clusterEntries(entries, req.Overrides)`: как в §2.4, но `rep` — лучший по `addressScore`; затем для каждого кластера, если у любого члена `TrimSpace(overrides[addr]) != ""` → `rep = этот override` (первый по порядку членов).
5. `workers = 5` если `GeoapifyKey != ""`, иначе 1; `min(workers, len(clusters))`; горутины берут индексы через `atomic.AddInt32`, пишут `clusterRes[i]=resolve(ctx, clusters[i].rep, req.Overrides, city, "")`; после каждого — `emitProgress(Progress{Stage:"geocode", Done:n, Total:len(clusters), Message:"Геокодинг: %d из %d"})`.
6. Присвоить `entries[m].res = clusterRes[ci]` для членов.
7. Статусы: все `"ok"`; для `res.err != nil` → `"unresolved"`, `unresolved++`; если `errors.Is(err, geocode.ErrNotFound)` → `notFound++`, иначе `networkErr++` и `firstErr` (первая). Если `unresolved>0 && unresolved==len(entries) && notFound==len(entries) && len(entries)>=3` → `SortResult{Garbage:true, Message:"Это не адреса — скопируй заново"}`. Если `unresolved>0` → `msg = fmt.Sprintf("Не удалось распознать %d адрес(ов) — уточни их", unresolved)`, либо при `networkErr>0 && firstErr!=nil` → `"Геокодер недоступен: "+firstErr.Error()`; вернуть `tableResult(entries,msg)`.
8. **Страна большинства**: `countryMajority(entries)` — counts по `lower(CountryCode)` непустых точек; код/имя/количество с `n > best` (первый по мапе при равенстве); если `cc!="" && best*2 >= len(entries)`: `majorityCountry=cc`; для каждой записи с точкой, `CountryCode!=""` и `!EqualFold(CountryCode,majorityCountry)` → повторный `resolve(ctx, Address, req.Overrides, city, majorityCountry)`; если `r.err==nil && r.point!=nil && EqualFold(r.point.CountryCode,majorityCountry)` → заменить `res`.
   - Замечание: `best*2 >= len(entries)` — знаменатель включает extras.
9. **Clarify**: для записей с `point!=nil`: `note=""`; если `!Confident` → `note="Нашли неточно: "+Label+" — уточни точный адрес"`; иначе если `majorityCountry!="" && CountryCode!="" && !EqualFold(CountryCode,majorityCountry)` → `note="Нашли в другой стране: "+Label+" — уточни точный адрес"`; если `note!=""` → `status="clarify"`, `Note=note`, `clarify++`. Если `clarify>0` → `tableResult(entries, fmt.Sprintf("Не найдено точно: %d адрес(ов) — уточни их", clarify))`.
10. **Depot**: если `TrimSpace(req.Depot)!=""`: `emitProgress({Stage:"geocode", Message:"Геокодинг точки загрузки"})`; `r := resolve(ctx, req.Depot, nil, city, majorityCountry)`; `r.err!=nil || r.point==nil` → `tableResult(entries, "Не удалось распознать точку загрузки: "+resolveErr(r.err))`; `!r.point.Confident` → `tableResult(entries, "Точку загрузки найдено неточно — уточни адрес")`; иначе `depot=r.point`. `resolveErr(nil)="адрес не найден"`.
11. **Подозрительные города**: counts по `NormalizeKey(point.City)` (только непустые City), `cityName[key]` — первое встреченное имя; `majority` — ключ с максимальным count (`n > best`); если `majority!="" && best*2 >= len(entries)`: для записей с `point!=nil && City!="" && NormalizeKey(City)!=majority` → `status="suspicious"`, `note=fmt.Sprintf("Город: %s, ожидался %s", p.City, cityName[majority])`, `suspicious++`.
12. **Остановы**: `radius = s.groupRadius`, если `req.GroupRadius != nil` → `clampGroupRadius(*req.GroupRadius)` (0..1000); `stops := groupStops(entries, float64(radius))` (пропуск `point==nil || status=="clarify"`; объединение в первый останов в пределах радиуса; `suspicious` участвуют). `nodes = [depot] (если есть) + точки остановов`. `roundtrip = s.returnToDepot`; если `req.ReturnToDepot != nil` → `*req.ReturnToDepot`.
13. Если `len(nodes)==1`: вернуть `SortResult{Numbers:[], Geometry:[{Lat,Lon} одной точки], Circular:roundtrip, Roundtrip:roundtrip, Rows: ...}` (`Depot` не заполняется!): по каждому stop → каждому entry `SortRow{Number,Index,Extra,Address,Query,Lat,Lon,Label,Status,Note}`, `ExtraNumbers`/`Numbers` (Index) в порядке остановов; номера в исходном порядке членов.
14. Иначе `stopOffset=1` если depot!=nil; `result = SortResult{Depot:depot, Circular:roundtrip, Roundtrip:roundtrip}`.
    - `emitProgress({Stage:"route", Message:"Маршрут по дорогам"})`; `trip, tripErr := osrm.FindTrip(ctx, nodes, roundtrip, "first", "any")` (**destination всегда "any"**);
    - если `tripErr==nil`: если `roundtrip && depot!=nil` → `trip = rotateToDepot(trip)` (если `Order[0]!=0`: найти `k` с `Order[k]==0`; `Order = Order[k:]+Order[:k]`; если `len(Legs)==len(Order)` — так же повернуть `Legs`); `nodesInTrip=trip.Order`; если `stopOffset==1 && len>0 && nodesInTrip[0]==0` → отрезать первый; `order = append(nodesInTrip[ni]-stopOffset)`; `legs=trip.Legs`; `geometry=trip.Geometry`.
    - иначе: `emitProgress({Stage:"table", Message:"Матрица времени по дорогам"})`; `durations, err := osrm.TableDurations(ctx, nodes)`; ошибка → `tableResult(entries, "Не удалось построить матрицу времени: "+err.Error())`; заменить `i!=j && <=0` → `1e9`; `tour = tsp.Solve(durations)` если `roundtrip`, иначе `tsp.SolvePath(durations, 0)`; `order = tour[stopOffset:]` минус `stopOffset`; `routePts = nodes` в порядке `tour` (+ `nodes[tour[0]]` если roundtrip); `route, err := osrm.BuildRoute(ctx, routePts)`; при успехе `legs=route.Legs`, `geometry=route.Geometry`; `routeErr=err`; если `len(legs)==0`: к `TotalTime` прибавить `durations[indexOf(nodes, routePts[i])][indexOf(nodes, routePts[i+1])]` (indexOf по точному совпадению Lat и Lon, иначе 0); `Message="Маршрут по дорогам недоступен — показаны только точки." + (при routeErr: " "+routeErr.Error())`.
    - `result.Geometry = geometry` (может быть `null`).
15. **Строки**: `for pos,node := range order`: `st=stops[node]`; `tripPos=pos+stopOffset`; `legIdx=tripPos-1`; если `legIdx<0 && roundtrip` → `legIdx=len(legs)-1`; `legDur/legDist` из `legs[legIdx]` если индекс валиден. Для `j,ei` в `st.entries`: `SortRow{Number,Index,Extra,Address,Query,Lat,Lon,Label,Status,Note}` (**Qty не заполняется**; `SameVisit` не выставляется); `j==0` → `LegDuration/LegDistance`; `ExtraNumbers` или `Numbers` (`row.Index`). `result.Rows` в порядке объезда.
16. `TotalTime/TotalDist` — суммы по всем `legs`.
17. Сообщения: если `len(stops)==1 && depot!=nil` → `Message += " Все адреса в одной точке — маршрут только туда и обратно."`; если `suspicious>0` → `Message += fmt.Sprintf(" %d адрес(ов) в другом городе — проверь карту.", suspicious)`; `emitProgress({Stage:"done", Message:"Готово"})`. `TrimSpace` не делается (строки добавляются с ведущим пробелом).

`tableResult(entries, message)`: `SortResult{Message, Rows}` — по всем `entries` в исходном порядке: `SortRow{Number, Index, Extra, Address, Query, Status, Note}` + `Lat/Lon/Label` если `point!=nil`; `Qty`=0; `SameVisit`=false; `Geometry`=nil; `Depot`=nil.

### 3.11 `Service.PlanRun` — планирование рейса

#### 3.11.1 Подготовка и общая часть

1. `s.mu.Lock`; `ctx` 4 мин.
2. `req.Load <= 0` → `PlanResult{Message:"Укажи, сколько бутылей берём в рейс"}`.
3. `entries := planEntries(req.Orders)`: пропуск пустого `TrimSpace(Address)`; `qty = o.Qty`, `<=0` → 1; `number = o.Number`, если пусто → `strconv.Itoa(o.Index)` (при `Index=0` получится `"0"`); `entry{row: Row{Index:o.Index, Position:o.Position, Address:addr, Qty:qty}, number:number, extra:o.Extra}`. Пусто → `PlanResult{Message:"Список адресов пуст"}`. `city := TrimSpace(req.City)`.
4. `clusters := clusterEntries(entries, req.Overrides)` (см. §3.10 п.4).
5. `clusterRes := resolveClusters(ctx, clusters, req.Overrides, city)`: `workers=5` при ключе Geoapify иначе 1; `resolve(rep, overrides, city, "")` для каждого; прогресс `geocode` «Геокодинг: n из total»; порядок результатов соответствует индексам кластеров.
6. `alignClusterCountries(ctx, clusters, clusterRes, req.Overrides, city)`: `majority := majorityCountryCode(clusterRes)` (counts по lower CountryCode непустых точек; `n > best`; вернуть `""` если `majority==""` или `best*2 < len(res)`); для кластеров с точкой и непустым `CountryCode` != majority: `r := resolve(rep, overrides, city, majority)`; если `r.err==nil && r.point!=nil && EqualFold(r.point.CountryCode, majority)` → `res[i]=r`.
7. Присвоить `entries[m].res = clusterRes[ci]`.
8. **Clarify** (по кластерам, строки — по каждому члену кластера): `majorityCC := majorityCountryCode(clusterRes)` (после выравнивания); для кластера `r`:
   - `r.point==nil` → `"Не найден — уточни адрес"`;
   - `!r.point.Confident` → `"Нашли неточно: "+label+" — уточни точный адрес"`, где `label = r.point.Label` или `clusters[ci].rep`;
   - `majorityCC!="" && r.point.CountryCode!="" && !EqualFold(r.point.CountryCode,majorityCC)` → `"Нашли в другой стране: "+label+" — уточни точный адрес"`;
   - иначе без note. Для каждого члена: `entry.status="clarify"`, `entry.note=note`; `SortRow{Number, Index, Extra, Address, Query, Qty: e.row.Qty, Status:"clarify", Note}` + `Lat/Lon/Label` при точке; `clarifyRows.append`; `clarify++` (на каждую запись-член, не на кластер).
   - `clarifyMsg = " Не найдено точно: %d адрес(ов) — уточни их и пересчитай рейс."` при `clarify>0`.
9. `radius := s.groupRadius`; если `req.GroupRadius != nil` → `clampGroupRadius(*req.GroupRadius)`.
10. Если `hasOrderPositions(entries)` (есть запись с `row.Position > 0`) → ветка `planPositionedRun` (§3.11.3). Иначе — обычная.

#### 3.11.2 Обычная ветка (`PlanRun`)

11. `stops := groupStops(entries, float64(radius))` (записи с `status=="clarify"` и `point==nil` пропускаются; иначе — в первый останов в пределах радиуса, иначе новый). Если `len(stops)==0`: при `len(clarifyRows)>0` → `PlanResult{Rows: clarifyRows, Message: TrimSpace(clarifyMsg)}`; иначе `PlanResult{Message:"Список адресов пуст"}`.
12. `startRes, endRes, fail := resolveRunEnds(ctx, req, city, clarifyRows, clarifyMsg)`:
    - `startRes := resolve(ctx, req.Start, nil, city, "")`; ошибка/nil → `PlanResult{Message:"Не удалось найти начало рейса: "+resolveErr(err)}` (Rows/Remaining nil → `null`!);
    - `!Confident` → `PlanResult{Rows: clarifyRows, Message:"Уточни начало рейса: нашли неточно «"+Label+"»"+clarifyMsg}`;
    - `endRes=startRes`; если `TrimSpace(req.End)!=""`: `resolve(ctx, req.End, nil, city, "")`; ошибка/nil → `PlanResult{Message:"Не удалось найти конец рейса: "+...}` (Rows не передаются!); `!Confident` → `PlanResult{Rows: clarifyRows, Message:"Уточни конец рейса: нашли неточно «"+Label+"»"+clarifyMsg}`.
13. **Группы одноимённых остановов** `groupOf := namedStopGroups(stops, entries, 1000.0)`:
    - `keys[i] = firstAddressToken(entries[stops[i].entries[0]].row.Address)` — первый токен `addressTokens` (нижний регистр, `ё→е`, цифры допустимы — например `"18"` у `"18 партсъезда 50"`);
    - для `i` по порядку: если не назначен — группа `[i]`; если `keys[i] != ""`, для `j>i`: если `j` не назначен, `keys[j]!=""`, `tokensMatch(keys[i], keys[j])`, `metersBetween(stops[i].point, stops[j].point) <= 1000` → назначить в группу. Сравнение только с якорем `i` (без цепочек вдоль длинной улицы).
14. **Кандидаты**: для каждого останова — `q := stopQty` (сумма `Qty` записей); если `q > capacity` → `oversizedStop[si]=true`, `oversized.append(fmt.Sprintf("%s (%d бут.)", label, q))`, где `label = point.Label`, иначе `entries[stops[si].entries[0]].row.Address`. Затем по каждой группе `g`: `members` = не oversized остановы; `gq` = сумма; если пусто — пропуск; если `gq <= capacity`: `cost = min по members metersBetween(start, stops[si].point)`; кандидат `{stops: members, qty: gq, cost}`; иначе — по каждому `si` из members отдельный кандидат `{stops:[si], qty: stopQty, cost: dist(start, point)}` (группа делится).
15. Сортировка `cands` по `cost` **убыванию** (стабильная). Жадный набор: если `used + c.qty <= capacity` → все остановы `c.stops` в `included` (в порядке следования групп), `inSet[si]=true`, `used += qty`. (Пропуск не влезающего кандидата, идти дальше.)
16. `oversizedNote = " Больше загрузки: "+Join(oversized,", ")+"."` при наличии.
17. Если `len(included)==0`: `PlanResult{Start: startRes.point, End: endRes.point, Remaining: remainingOrders(stops, entries, inSet), Message: TrimSpace(fmt.Sprintf("В рейс на %d бутылей не влезло ни одного адреса",capacity)+oversizedNote)}` (Rows null, Geometry null).
18. `remainingOrders`: по остановам в порядке `stops`, для `inSet[si]==false`: все записи `PlanOrder{Address: row.Address, Qty: row.Qty, Number: e.number, Index: row.Index, Extra: e.extra, Position: row.Position}`.
19. `points = [start, stops[included]..., end]`; `emitProgress({Stage:"route", Message:"Маршрут рейса"})`.
    - `trip, err := osrm.FindTrip(ctx, points, false, "first", "last")`; если `err==nil`: `order=trip.Order; legs=trip.Legs; geometry=trip.Geometry`;
    - иначе: `tripNote="Порядок без оптимизации: "+err.Error()`; `order=[0..len(points)-1]`; `route, rerr := osrm.BuildRoute(ctx, points)`; если `route != nil` → `legs=route.Legs`, `geometry=route.Geometry`; иначе если `rerr != nil` → `tripNote += "; маршрут недоступен: "+rerr.Error()`.
20. **Сохранение групп**: `seq` = для `pos` из `order` с `0 < pos < len(points)-1` → `included[pos-1]`; `grouped := keepNamedGroupsTogether(seq, groupOf)` — группы длины ≥2 становятся подряд (члены сохраняют относительный порядок), группа ставится на место первого своего члена в `seq` (алгоритм: идём по seq; при первом встреченном члене мульти-группы выводим всех её членов в порядке их появления в seq, остальных членов при следующих встречах пропускаем; одиночки и не-члены — как есть). Если `!sameStopSeq(seq, grouped)`: `newOrder = [0, posIncluded[grouped...], len(points)-1]`; `routePts = points[newOrder]`; `route, rerr := osrm.BuildRoute(ctx, routePts)`; если `rerr==nil`: `order=newOrder; legs=route.Legs; geometry=route.Geometry`; иначе `tripNote += " Не удалось перестроить маршрут: "+rerr.Error()` (остаётся старый order/legs/geometry).
21. `result := PlanResult{Start, End, Remaining: remainingOrders(...), Geometry: geometry}`; `TotalTime/TotalDist` = суммы `legs`.
22. **Строки**: `for rp, pos := range order`: если `pos<=0 || pos>=len(points)-1` → continue; `si=included[pos-1]`; `st=stops[si]`; `legDur/legDist` из `legs[rp-1]` если `0 <= rp-1 < len(legs)`; для `j, ei` в `st.entries`: `SortRow{Number, Index, Extra, Address, Query, Qty: row.Qty, Lat, Lon, Label, Status:"ok"}`; `j==0` → `LegDuration/LegDistance`; иначе `SameVisit=true`; append. Затем `result.Rows = append(result.Rows, clarifyRows...)`.
23. **Message** (из пустой строки, `strings.TrimSpace` в конце): если `len(remaining)>0` → `" Осталось: %d адресов, %d бутылей."` (`len(remaining)` — число заказов, сумма Qty); `oversizedNote`; `clarifyMsg`; `tripNote` (`" "+tripNote`). Итог `TrimSpace`.

#### 3.11.3 Ветка с позициями (`planPositionedRun` в `positioned.go`)

Вызывается, если хоть у одного заказа `Position > 0`.

1. `posEntries` — записи с `Position>0` (sort.SliceStable по `Position`), `newEntries` — с `Position==0` (в исходном порядке). Clarify-записей в `entries` нет.
2. `posStops = groupStops(posEntries, radius)`, `newStops = groupStops(newEntries, radius)`. Если оба пусты → `clarifyRows` или `"Список адресов пуст"`.
3. `resolveRunEnds` как в §3.11.2; `start`, `end` — значения точек; `capacity=req.Load`.
4. **Позиционные остановы** в порядке позиций: `used=0`; для `i` по `posStops`: `q=stopQty`; если `q > capacity` → `oversized.append("%s (%d бут.)")`, continue; если `used+q > capacity` → **break** (префикс: этот и все следующие остаются в `remaining`); иначе `used+=q`, `baseIdx.append(i)`, `baseIncluded[i]=true`.
5. **Новые остановы**: `cands` для не-oversized (`q>capacity` → oversized, без кандидата) с `cost=metersBetween(start, point)`; сортировка по `cost` **убыванию**; жадный набор: `if used+c.qty > capacity → continue`; иначе `used+=qty`, `newIdx`, `newIncluded`. (Дальние новые адреса встраиваются первыми.)
6. `oversizedNote` как обычно. `remaining`: сначала не включённые `posStops` (в порядке `posStops`), затем не включённые `newStops` (в порядке `newStops`); элементы `PlanOrder` из соответствующих `src` (`posEntries`/`newEntries`) с полями `Address,Qty,Number,Index,Extra,Position`.
7. Если `len(baseIdx)==0 && len(newIdx)==0`: `PlanResult{Start, End, Remaining, Message: TrimSpace(fmt.Sprintf("В рейс на %d бутылей не влезло ни одного адреса",capacity)+oversizedNote)}`.
8. `baseOrd` (со `position` = `posEntries[st.entries[0]].row.Position`, `0` если entries пуст), `basePos`; `newOrd` (позиция 0).
9. `mat := positionedCostMatrix(ctx, start, end, baseOrd, newOrd)`:
   - `pts = [start, base points..., end, added points...]`, `n=len(pts)`;
   - пробуем `osrm.TableDurations(ctx, pts)`: если `err==nil && len(d)==n` и все строки длины `n` → `mat[i][j] = d[i][j]`, при этом `i!=j` и (`v<0 || IsInf || IsNaN`) → `1e12`; **0 остаётся 0**; `mat[i][i]=0`; вернуть;
   - иначе fallback: `mat[i][j]=metersBetween(pts[i], pts[j])` для `i!=j`.
10. `seq := orderWithInsertions(basePos, len(newOrd), mat)`:
    - узлы: `0`=start, `1..baseCount`=base, `endNode=baseCount+1`, `baseCount+2+ai`=added[ai];
    - `seq=[0,1,..,baseCount,endNode]`; `remaining=[true]*addedCount`;
    - пока есть добавленные: для каждого ещё не вставленного `ai` и каждого разрыва `g` (между `seq[g]` и `seq[g+1]`): пропустить разрыв, если оба конца — базовые остановы (`1..baseCount`) с равными `basePos[a-1]==basePos[b-1]` и `basePos[a-1]>0` (один визит нельзя разрывать); `delta = cost[a][node]+cost[node][b]-cost[a][b]`; выбрать строго минимальный (`delta < bestCost-1e-9`; при равенстве — первый по порядку `ai`, затем по позиции разрыва); если найден — вставить узел в `seq` сразу после `seq[g]` (`append 0`, copy с g+2, seq[g+1]=node); пометить использованным; повторить. Если не найдено — break (не может случиться при непустом remaining);
    - результат: убрать `0` и `endNode`; `node<=baseCount` → `node-1` (индекс в `baseOrd`); иначе `baseCount + (node-(baseCount+2))` (индекс в `newOrd`).
11. `finalStops`: по `seq` — `baseOrd[item]` при `item<len(baseOrd)`, иначе `newOrd[item-len(baseOrd)]`.
12. `points = [start, finalStops.point..., end]`; `emitProgress({Stage:"route", Message:"Маршрут рейса"})`; `route, routeErr := osrm.BuildRoute(ctx, points)` (только `/route`!); при успехе `legs=route.Legs`, `Geometry=route.Geometry`.
13. Строки: для `si, st` в `finalStops`: `legDur/legDist` из `legs[si]` если `routeErr==nil && si<len(legs)`; для `j, ei` в `st.st.entries`: `SortRow{Number, Index, Extra, Address, Query, Qty, Lat, Lon, Label, Status:"ok"}`; `j==0` → leg; иначе `SameVisit=true`. Затем `clarifyRows`. `TotalTime/Dist` — суммы `legs`.
14. `inserted` = сумма `len(newStops[i].entries)` по включённым `newIncluded[i]`. `Message`: `" Осталось: ..."` (если remaining), `" Встроено новых адресов: %d."` (если inserted>0), `oversizedNote`, `clarifyMsg`, при `routeErr!=nil` `" Маршрут по дорогам недоступен: "+routeErr.Error()`; `TrimSpace`.

Тест `TestPlanPositionedInsertsNewAddresses` ожидает порядок `["Новый 5","Дом 10","Дом 20","Дом 20а","Новый 25","Дом 40"]` при `basePos=[1,2,2,3]` и строках с номерами `["6","1","2","3","5","4"]`.

### 3.12 `Service.ReorderRun`

Вход `ReorderRequest{Rows []SortRow, Start, End, City, Overrides, GroupRadius *int}`. Контекст 2 мин, `s.mu`.

1. Разделить `req.Rows`: `status=="clarify"` → `clarify`, остальные → `routed` (порядок сохраняется). Если `routed` пуст → `PlanResult{Rows: clarify, Message:"В рейсе нет адресов для маршрута"}`.
2. `city=TrimSpace`; `startRes := resolve(ctx, req.Start, nil, city, "")`; ошибка/nil → `PlanResult{Rows: append(routed, clarify...), Message:"Не удалось найти начало рейса: "+resolveErr}`; `endRes=startRes`; если `TrimSpace(End)!=""` → `resolve(...)`; ошибка/nil → `PlanResult{Rows: append(routed, clarify...), Message:"Не удалось найти конец рейса: "+...}`. **Confident не проверяется** (в отличие от PlanRun). `res.Start/End` выставляются.
3. `radius` из `s.groupRadius` или `req.GroupRadius` (clamp); `limit=float64(radius)`.
4. Остановы — **цепочная** группировка по порядку `routed` (не `groupStops`!): `p := Point{Lat: row.Lat, Lon: row.Lon, Label: row.Label}`; если есть предыдущий останов и `metersBetween(prev.point, p) <= limit` → добавить `row` в него; иначе новый останов. (Соседние строки в пределах радиуса сливаются; `SameVisit` в результате выставляется для `j>0`.)
5. `points=[start, stops..., end]`; `route, err := osrm.BuildRoute(ctx, points)`.
6. Для `si, st` в stops: `legDur/legDist` = `route.Legs[si]` если `err==nil && si<len(route.Legs)`; для `j,row` в `st.rows`: `row.LegDuration=0`, `row.LegDistance=0`, `row.SameVisit = j>0`; `j==0` → `LegDuration/LegDistance = leg`; append в `res.Rows`.
7. Если `err==nil`: `res.Geometry = route.Geometry`; `for i := range route.Legs { if i <= len(stops) { res.TotalTime += Legs[i].Duration; TotalDist += Legs[i].Distance } }`. Иначе `res.Message = "Маршрут по дорогам недоступен: "+err.Error()`.
8. `res.Rows = append(res.Rows, clarify...)`.

### 3.13 `GetSettings` / `SaveSettings` / `geocoder.json`

Файл `geocoder.json` в `dataDir` (`<appData>/routesort/geocoder.json`):

```go
type fileSettings struct {
    GeoapifyKey string `json:"geoapifyKey"`; GroupRadius *int `json:"groupRadius"`
    ReturnToDepot *bool `json:"returnToDepot"`; Places []string `json:"places"`
}
```

`loadSettings(dataDir)`:

- `st = {GeoapifyKey: TrimSpace(os.Getenv("GEOAPIFY_API_KEY")), GroupRadius: 100, ReturnToDepot: true}`;
- нет файла/битый JSON → вернуть `st`; иначе:
  - если `st.GeoapifyKey == ""` → `st.GeoapifyKey = TrimSpace(f.GeoapifyKey)` (**env перекрывает файл**);
  - `f.GroupRadius != nil` → `clampGroupRadius`; `f.ReturnToDepot != nil` → значение; `st.Places = cleanPlaces(f.Places)`.
- `cleanPlaces`: trim, пропуск пустых, дедупликация по `ToLower`, порядок и регистр первого вхождения сохраняются; результат не nil (`make(...,0)`).

`clampGroupRadius(m)`: `<0 → 0`, `>1000 → 1000`, иначе `m`.

`GetSettings()` (под мьютексом): `{GeoapifyKey: s.geo.GeoapifyKey, GroupRadius: s.groupRadius, ReturnToDepot: s.returnToDepot, Places: cleanPlaces(s.places)}`.

`SaveSettings(st)` (под мьютексом): `key=TrimSpace(st.GeoapifyKey)`; `radius=clampGroupRadius(st.GroupRadius)`; `json.MarshalIndent(fileSettings{...},"","  ")` + `\n`; `os.WriteFile(path, data, 0o600)`; затем обновить память: `s.geo.GeoapifyKey=key; s.groupRadius=radius; s.returnToDepot=st.ReturnToDepot; s.places=cleanPlaces(st.Places)`.

> `saveAutoSynonym` и ручные синонимы не зависят от `Settings.Places`; `Places` используется только фронтендом (`props.places` для старта/финиша), бэкенд `places` не читает.

### 3.14 `Paste`, `CopyText`, `Preview`, синонимы

- `Paste()` — `application.Get().Clipboard.Text()` (Wails); при отсутствии app/clipboard → `""`.
- `CopyText(text) bool` — `a.Clipboard.SetText(text)`; нет clipboard → `false`.
- `Preview(text) PreviewResult` — `rows := parser.Parse(text)`; `{Rows: rows, TotalLines: len(rows)}`; `EmptyCount++` для `Empty`, иначе `AddressCount++`.
- `ListSynonyms() ([]Synonym, error)` — `synonyms` (новые первыми: `ORDER BY updated_at DESC, original`); если в строке `display` пуст → `display=original`.
- `SaveSynonym(original, corrected) error` — UPSERT; `UpdateSynonym(original, corrected) error` — UPDATE `corrected`; `DeleteSynonym(original) error` — DELETE (ключ — `NormalizeKey(original)`). Ошибки БД возвращаются как есть; при `routeSort==nil` — `errRouteSortUnavailable`.

### 3.15 Wails-методы и контракт фронтенда

Прокси в `routesort_service.go` (корневой `Service`; при `routeSort==nil` — пустые значения / `errRouteSortUnavailable` / `{Message: err}`):

| Метод                  | Сигнатура Go                                    | Возврат                                                            |
| ---------------------- | ----------------------------------------------- | ------------------------------------------------------------------ |
| `Paste`                | `() string`                                     | текст буфера                                                       |
| `CopyText`             | `(text string) bool`                            | успех                                                              |
| `Preview`              | `(text string) models.PreviewResult`            | строки без геокодинга                                              |
| `ListSynonyms`         | `() ([]models.Synonym, error)`                  | список                                                             |
| `SaveSynonym`          | `(original, corrected string) error`            | —                                                                  |
| `UpdateSynonym`        | `(original, corrected string) error`            | —                                                                  |
| `DeleteSynonym`        | `(original string) error`                       | —                                                                  |
| `Suggest`              | `(text, city string) ([]models.Point, error)`   | Geoapify autocomplete (+Photon фолбэк) по вариантам; контекст 12 с |
| `SuggestFast`          | `(text, city string) ([]models.Point, error)`   | только Photon по вариантам; контекст 8 с                           |
| `Sort`                 | `(req models.SortRequest) models.SortResult`    | полный текстовый планировщик                                       |
| `PlanRun`              | `(req models.PlanRequest) models.PlanResult`    | один рейс + остаток                                                |
| `ReorderRun`           | `(req models.ReorderRequest) models.PlanResult` | пересчёт без оптимизации                                           |
| `GetSettings`          | `() models.Settings`                            | текущие настройки                                                  |
| `SaveSettings`         | `(st models.Settings) error`                    | запись `geocoder.json`                                             |
| `RoutePlan` (корневой) | `(body string) string`                          | JSON `PlanResult` или `{"ok":false,"error":...}`                   |

**Как реально использует фронтенд** (`RoutePlannerPanel.vue`, `script setup`, строки 578–1575; bindings `frontend/bindings/waterdelivery/desktop/service.ts`):

- `Rs.GetSettings()` / `Rs.SaveSettings({geoapifyKey, groupRadius, returnToDepot, places})` — `syncRouteSortSettings()` перед `PlanRun`: `key = TrimSpace(props.geoapifyKey)` (из `snapshot.settings.geoapify_key`), `radius = Number(props.groupRadius) || 100`; если `st.geoapifyKey` или `st.groupRadius` отличаются → `SaveSettings({geoapifyKey:key, groupRadius:radius, returnToDepot: st?.returnToDepot ?? true, places: props.places || []})`. Ошибки синхронизации глушатся (`/* настройки RouteSort недоступны — работаем с текущими */`).
- `Rs.PlanRun(req)` — `buildRun()`:
  ```ts
  const req: PlanRequest = {
    orders: todo.map((o) => ({
      address: addressText(o).trim(),
      qty: Math.max(1, Number(o.bottles) || 1),
      number: o.id,
      index: 0,
      extra: false,
    })),
    start: form.start.trim(),
    end: form.end.trim() || form.start.trim(),
    load: effectiveLoad, // load из формы минус бутыли уже доставленных (для первого рейса)
    city: form.city.trim() || props.city.trim(),
    overrides: null,
    groupRadius: Number(props.groupRadius) || 100,
  };
  ```
  где `todo = unplannedOrders` = выбранные заказы курьера, не входящие в `usedIds` (все `row.number` уже собранных рейсов + `pendingClarify`). Ответ: если `rows` пусты → ошибка (`res.message`); `okRows = rows.filter(status==="ok")`; если их нет → `pendingClarify = rows.filter(status!=="ok")` и ошибка; иначе рейс добавляется в `plannedRuns` (`{id, courierId, params:{start,end,load,city}, result:res}`); все `row.number` считаются использованными; если остались заказы — `form.start = run.params.end; form.end = prevStart` (следующий рейс едет обратно), notice «Рейс N готов. Осталось заказов: K (B бут.)».
  - `number` в `PlanOrder` = **id заказа**, и `row.number` в ответе фронт использует как id (в `applyPlan`, `usedIds`, `pendingClarify`).
- `Rs.ReorderRun({rows, start: run.params.start, end: run.params.end, city: run.params.city, overrides: null, groupRadius})` — `reorderRunRows(runIndex, rows)`: `rows` — новый порядок всех строк рейса (включая clarify-строки в конце); если `!(res.rows||[]).length` → ошибка; иначе `run.result = res`, `plannerNotice = res.message`. Используется из `moveStop` (стрелки ↑/↓ по ok-строкам), `applyMapManualOrder` (клики по карте), `handleMapLink` (перенос «сразу за якорем»). После любого `ReorderRun` `applied=false`.
- `Rs.SuggestFast(text, city)` (8 с) и `Rs.Suggest(text, city)` (12 с) — диалог «уточнить»: `fast = await SuggestFast(...).catch(()=>[])`; если непусто → `clarifySugs = fast.filter(p => p.label)`; `full = await Suggest(...).catch(()=>[])`; если непусто → мерж `[...full, ...clarifySugs]` с дедупликацией по `p.label` (полный список приоритетнее, но фактически сначала `full`, затем fast-элементы с новыми label). Ожидаемые поля `Point`: `label, lat, lon` (и прочие из модели).
- `Rs.SaveSynonym(row.address, corrected)` — при сохранении уточнения (если `corrected !== row.address`; ошибки глушатся). Затем фронт обновляет заказ: `saveOrders([{...order, addressText: corrected}], ...)`.
- `Rs.Sort`, `Rs.Preview`, `Rs.Paste`, `Rs.CopyText`, `Rs.ListSynonyms`, `Rs.UpdateSynonym`, `Rs.DeleteSynonym` в `frontend/src` **не вызываются** (остались в bindings и docs). `Suggest`/`SaveSynonym` без `ListSynonyms`/`DeleteSynonym` — UI управления синонимами нет.
- Поля ответа `PlanResult`, которые читает панель: `rows[].{number,index,extra,address,query,qty,lat,lon,label,status,note,legDuration,legDistance,sameVisit}`; `start/end` (`Point` — для карты: `lat,lon,label`), `geometry[]` (`lat,lon`), `totalTime`, `totalDist`, `message`, `remaining[]` (в UI напрямую не показывается, но `remaining` влияет на сообщение и на `usedIds`? нет — `usedIds` строится по `rows`/`pendingClarify`; `remaining` не используется). `manualStopKey(row) = (row.extra ? "x" : "s") + ":" + row.number` — ключ остановки для карты, поэтому `extra` и `number` должны быть стабильны.
- Карта: `PlannerMap` (`runs: RunView[]`) → `renderRunsMap` (`map.ts`): рисует `geometry` (полилиния, стиль зависит от режима), маркеры по `rows` с `status!=="clarify"` и ненулевыми `lat/lon`, старт (`"С"`, подпись «Рейс N: старт — label»), финиш (`"Ф"`), для совпадающих координат (по `lat.toFixed(5)`/`lon.toFixed(5)`) разводит пины по кругу; клики передают `(runIndex, row)`. `RunView` собирается как `{rows, start: result.start, end: result.end, geometry: result.geometry || [], color, runNo}`.

### 3.16 Событие прогресса

`emitProgress(p)` → `application.Get().Event.Emit("sort-progress", p)` (если приложение доступно). `Progress{stage,done,total,message}`:

- `PlanRun`: `geocode` («Геокодинг: n из total», done/total), `route` («Маршрут рейса»), в `positioned` тоже `route`;
- `Sort`: `geocode` (по кластерам; для депо — `{Stage:"geocode", Message:"Геокодинг точки загрузки"}`), `route` («Маршрут по дорогам»), `table` («Матрица времени по дорогам»), `done` («Готово»);
- `ReorderRun`, `Suggest*`, настройки — без событий.
- Фронтенд `sort-progress` сейчас **не слушает** (поиск по `src` без результатов). Для Tauri можно не эмитить или эмитить совместимо (`Event.Emit`).

---

## 4. Тесты

### 4.1 Покрытие по пакетам

**`internal/routesort/app`** (offline, кроме двух live):

- `service_test.go`:
  - `TestNumberExtras`: extras `(10,A),(2,Б),(10,В),(10,"   "),(0,Г),(5,Д),(11,Мимо)` при `totalLines=10` → ровно `10-2 A`, `2-2 Б`, `10-3 В`, `5-2 Д` (пустой/0/11 отброшены).
  - `TestGroupStopsMergesSamePoint`: p(48.01,37.8), q(48.02,37.81), near(48.0105,37.80001), radius 100 → 2 останова; первый `entries=[0,2,3]`, второй `[1]`.
  - `TestGroupStopsKeepsFarPoints`: две точки ~150 м, radius 100 → 2 останова.
  - `TestCleanQuery`: 5 кейсов (см. §2.4).
  - `TestQueryVariantsHouseFirst`: `Кутузова 25-14` → `["Кутузова 25","Кутузова 25-14"]`; `Мира 3е-43` → `["Мира 3е","Мира 3е-43"]`; `Киевский 5в-93` → `["Киевский 5в","Киевский 5в-93"]`; `Артёма 159` → `["Артёма 159"]`.
  - `TestSameAddressText`: 8 кейсов (true для Соловьяненко 115а 405/407 Ап; Куйб налог 510 Куйбышева 143а ~ Куйб Налог 413; Куйб Налог 413 ~ Куйбышевская налоговая 204; Куйбышева 143а ~ Куйб налог 510…; false для 147-34 vs 143а; Мира 3е-43 vs Мира 11а катюша; Киевский 35-45 vs 18-56; Артёма 98-103 vs 185а-134).
  - `TestClusterEntries`: 6 адресов → 3 кластера `[0,1]`, `[2]`, `[3,4,5]`, `rep[2]="Куйб налог 510 Куйбышева 143а"`.
  - `TestHospitalCluster`: `"Вишневского Роддом 21 Каб."`, `"Вишневского Роддом Ординаторская просп. Панфилова, 3"`, `"Вишневского роддом 22к"` → 1 кластер из 3.
- `nearby_test.go`:
  - `TestNearbyNamedStopsStayTogether`: остановы (Вишн. Дет. Инф. Реаним.; Порт-артурная 119; Вишневского роддом…; Мира 1), точки pVishn/pFar/pOther; порядок `[0,1,2,3]` → `[0,2,1,3]`.
  - `TestNamedStopsDoNotGroupUnrelated`: Куйбышева 211 и 250 в ~1.5 км → все группы по 1.
- `positioned_test.go` (fake OSRM через `httptest`: `/table` даёт `duration = |lon_i-lon_j|*100000`, `/route` — `duration=|Δlon|*100000`, `distance=duration*10`; точки с шагом `lon=37+x*0.002`, `lat=48`):
  - `TestOrderWithInsertionsKeepsBaseOrder`: `values=[0,10,20,20,40,50,25,5]`, `basePos=[1,2,2,3]`, 2 added → `[5,0,1,2,4,3]`.
  - `TestOrderWithInsertionsNoNewStops`: → `[0,1]`.
  - `TestPlanPositionedInsertsNewAddresses`: Load 10, 6 заказов с позициями (вход не отсортирован) → порядок `[Новый 5, Дом 10, Дом 20, Дом 20а, Новый 25, Дом 40]`, номера `["6","1","2","3","5","4"]`, `message` содержит `"Встроено новых адресов: 2."`, `Rows[2].SameVisit` и `Rows[3].SameVisit` ложны (позиция 2 не разрывается).
  - `TestPlanPositionedLeavesNewAddressesWhenNoRoom`: Load 4 → порядок `[Дом 10, Дом 20, Дом 20а, Дом 40]`, `remaining` 2 новых, message содержит `"Осталось: 2 адресов, 2 бутылей."`, без «Встроено», `remaining[].position==0`.
  - `TestPlanPositionedPrefersFartherNewAddress`: Load 2 → в рейсе `Дом 40` (pos 1) и `Новый 25`; `Новый 5` в remaining; message содержит `"Встроено новых адресов: 1."` и `"Осталось: 1 адресов, 1 бутылей."`.
  - `TestPlanRunPrefersFartherStopsFromLoading`: Load 4, Дом 10/30/50 по 2 бут. → в рейсе Дом 30 и Дом 50, `Дом 10` в remaining.
- `variants_test.go`: `TestSuggestQueryVariants` — 4 кейса (см. §3.5).
- `depot_test.go` (LIVE, только при `ROUTESORT_NET=1`): `TestSortWithDepot`: 12 адресов Донецка + extra `{Anchor:3, Address:"Панфилова 21-101"}`; ждёт `!Garbage`, `Depot!=nil`, `Circular=true` (ReturnToDepot по умолч. true), `Numbers` 12, `ExtraNumbers=["3-2"]`, `len(Geometry)>=2`, первая и последняя точка геометрии в пределах 50 м от депо, расстояние между ними ≤1 м (петля), `Rows[0].LegDuration>0`.
- `integration_test.go` (LIVE, `ROUTESORT_NET=1`): `TestSortRealNetwork` — 19 адресов + extra `{3,"Панфилова 21-101"}`; при неудаче повтор с `Overrides` (3 адреса); ждёт `!Garbage`, если маршрут есть — `len(Numbers)==19`, `ExtraNumbers=["3-2"]`; если нет — просто логирует статусы (не падает).

**`internal/routesort/geocode`** (все offline, `httptest`):

- `TestPhotonFound`: Photon feature street Тверская 1, Москва, Россия → Lat=55.7558, Lon=37.6173, Label `"Тверская 1"`, City `"Москва"`, Country `"Россия"`; photonServer проверяет наличие `User-Agent`.
- `TestPhotonEmptyNominatimFound`: Photon пуст → Nominatim; coords 55.7558/37.6173, Label `"Москва, Тверская улица, 1"`, City/Country.
- `TestNotFound`: пусто оба → `errors.Is(err, ErrNotFound)`.
- `TestPhotonErrorFallsBack`: Photon 500 → Nominatim; Санкт-Петербург coords 59.9343/30.3351.
- `TestRateLimitSequential`: 2 последовательных Photon-запроса проходят (проверка gate).
- `TestCityMatches`: 6 кейсов: `("Донецк","Донецк")=true`, `("г. Донецк","Донецк")=true`, `("Донецк","")=true`, `("","Донецк")=true`, `("Донецкая область","Донецк")=false`, `("Макеевка","Донецк")=false`.
- `TestExpectedCity`: `"Мира 3е-43, Донецк"→"Донецк"`, `"Мира 3е-43, 43"→""`, `"улица Ленина, д. 5"→""`, `"Мира 3е-43"→""`, `"18 Партизан 50, Донецк"→"Донецк"`.
- `TestPhotonSkipsOtherCity`: Photon даёт Макеевка и Зугрэс по «Мира 43», Nominatim — Донецк; `GeocodeCity("Мира 3е-43, Донецк","Донецк")` → City `"Донецк"`, Lat 48.0173054.
- `TestPhotonPrefersRequestedCity`: Photon: Макеевка (39.9479869,48.3383817), Донецк (37.8178294,48.0173054); Nominatim 500; результат — Донецк 48.0173054.
- `TestGeocodeInCountry`: Photon пуст; Nominatim проверяет `countrycodes=ua`, возвращает 48.0365179/37.8100546, city Донецк, country_code ua → `CountryCode="ua"`, City="Донецк".
- `TestStreetRelevant`: 5 кейсов (см. §3.6: Мира→Мира проспект true; Артема→Артёма улица true; Будапештская→4-й Гвардейский проспект false; city-результат Донецк false; `"14-75, Донецк"`→Савченко true).
- `TestGeoapifyPreferred`: Geoapify-сервер получает `filter=countrycode:ua`; в ответе два элемента (Донецк RU city, затем building Мира проспект 43 Донецк UA) → выбран UA (48.02, CountryCode ua).
- **Live-тестов в geocode нет** (все через httptest).

**`internal/routesort/osrm`**: `TestFindTripOrderVisitPosToInputIdx` — ответ OSRM с `waypoints` (индексы 2,0,1) и двумя legs; ожидает `Order=[1,2,0]`, `len(Legs)==2`. Подменяет `Bases=[]string{srv.URL}`, `HTTP=srv.Client()`.

**`internal/routesort/parser`**: `TestParseKeepsPositions` (3 строки; строка 2 пустая с Index 2; таб-колонка отрезана: `"Донецк, пр. Мира 5"`), `TestParseCRLF`, `TestNonEmpty`, `TestParseRoutePositions` (7 строк, детали в §3.4), `TestParseQuantity` (4 строки: qty 2,1,3,4).

**`internal/routesort/store`**: `TestGeocacheDroppedOnVersionChange` (SavePoint, перезапись `meta.geocode_version='1'`, повторное Open → CachedPoint miss), `TestGeocacheKeepsConfidentFlag` (round-trip `Confident=true`), `TestSynonymListUpdateDelete` (Save/List/Update/Delete; display сохраняется при Update).

**`internal/routesort/tsp`**:

- `TestSymmetricSquare`: квадрат со стороной 1 (диагонали √2) → оптимальный цикл стоимости 4, `tour[0]==0`, все узлы по одному разу.
- `TestAsymmetricBruteForce`: матрица 6×6; результат должен совпасть с полным перебором (точность 1e-9, так как n=6 ≤15 → Held-Karp).
- `TestLargeDeterministic`: n=20, сид 42 → валидный цикл длины 20 из 0.
- `TestTrivial`: n=0 (`nil`) и n=1 → `[0]`; n=2 валидный цикл.
- `TestSolvePathBruteForce`: 6×6, `start=2`, перебор по остальным → точное совпадение.
- `TestSolvePathLarge`: n=22, сид 7 → валидный путь из 0 длины 22, стоимость пути строго меньше стоимости замкнутого цикла `Solve` на той же матрице.

**Корневой пакет `main`**: `TestRouteSortIntegration` (`routesort_service_test.go`) — `svc, _ := newService(t.TempDir(), false)`; `svc.routeSort != nil` (пропуск на android); `Preview("Донецк, ул. Артёма, 74\t4\nДонецк, пр. Ильича, 15\t6")` → `AddressCount==2`; `SaveSettings({GeoapifyKey:"test-key", GroupRadius:150, ReturnToDepot:true, Places:["Склад 1","Гараж"]})` → `GetSettings` совпадает; `SaveSynonym("Артёма 74","Донецк, улица Артёма, 74")` → `ListSynonyms` 1 элемент с `Corrected`; `DeleteSynonym` → пусто.

### 4.2 Live-тесты

- Только `TestSortWithDepot` и `TestSortRealNetwork` в `internal/routesort/app`, включаются переменной окружения `ROUTESORT_NET=1` (иначе `t.Skip`). Ходят в публичные Photon/Nominatim/OSRM (и Geoapify, если задан ключ через env). В CI по умолчанию не запускаются.
- Авто-маршрут (`routing.go`, `geo.go`) live/unit-тестов **не имеет**; `TestRoutePlan`-подобных тестов нет.

---

## 5. Подводные камни и детали, которые нужно сохранить при переносе на Rust

### 5.1 Общие

1. **Единицы**: `Leg.Duration` — секунды (float), `Leg.Distance` — метры (float). `TotalTime` — секунды, `TotalDist` — метры. `groupRadius` — метры (int в запросах; в `snapshot.settings.group_radius` — строка, парсится как float в авто-маршруте). `service_min` — минуты (0..240 в авто). `startTime` — `HH:MM` локальное время (UTC+3 подразумевается, но код работает с секундами от полуночи без таймзон; дата не используется).
2. **Локальные строки сообщений** — фронт показывает `res.message`/`res.error` как есть; все формулировки приведены выше дословно, включая `%d адрес(ов)`, отступы-пробелы и `TrimSpace`.
3. **`Point.Confident`** — критичный флаг: `false`/отсутствует → строка `clarify`/`unresolved`, не маршрутизируется. Кэши в двух подсистемах по-разному относятся к флагу: авто-кэш всегда отдаёт `Confident=true` (и не хранит его); кэш планировщика хранит `confident` (0/1) и отдаёт как есть (может быть `false` после сохранения fallback-точки в `SavePoint`!). При этом `resolve` возвращает `point` с `Confident=false` из кэша и строка уходит в `clarify` (повторный геокодинг не случается, пока запись в кэше). Для Rust-порта либо сохранять поведение, либо (лучше) явно не кэшировать `Confident=false` (но тогда поменяется поведение — решить осознанно).
4. **Семантика пустых/`null` срезов**: Go-`nil` slice → JSON `null`, пустой литерал `[]T{}` → `[]`. В `PlanResult` авто-маршрута `Geometry` может быть `null` при отказе `/route`; в `PlanRun`/`ReorderRun` `Geometry`, `Rows`, `Remaining` могут быть `null`. Фронт устойчив (`|| []`), но тесты/клиенты могут проверять.
5. **Порядок полей JSON** не важен для фронта; важно наличие всех полей без `omitempty` (они всегда должны сериализоваться, даже `0`/`""`/`false`). `omitempty`-поля: `Point.Confident`, `PlanOrder.id/number/status/note/lat/lon/label`, `PlanRow.id/query/note/sameVisit`, `SortRow.sameVisit`, `Row.position`, `PlanOrder.position`, `LatLng` всегда.
6. **Регулярки и Unicode**: `\p{L}\p{N}` — Unicode-классы (кириллица входит); длина слов считается в рунах (`len([]rune(...))`), а не в байтах. `strings.ToLower` — Unicode-aware (в Rust `to_lowercase`). `ё→е` выполняется после `ToLower`.
7. **Нормализация `NormalizeKey` (планировщик) vs `normalizeAddr` (адреса)**: `NormalizeKey` = lower + схлопывание пробелов + снятие **одной** конечной точки; `normalizeAddr` = lower + `ё→е`; `cityKey` дополнительно заменяет `. , - ( ) " '` на пробел. Не путать: ключ `geocache`/`synonyms` — `NormalizeKey(address)` (без `ё→е`!); ключ авто-кэша — `normalizeGeoKey` (с `ё→е`, без снятия точки).
8. **`addressTokens`/`sameAddressText`** — жадное сопоставление без повторного использования токенов; порог 2 совпадения и `tokensMatch` только для префиксов при длине ≥4. Это определяет кластеры и «склейку» похожих адресов (в т.ч. ошибочную, как в тестах) — переписывать один-в-один.
9. **`streetHouse` возвращает нижний регистр** (`normalizeAddr`), тогда как `cleanQuery`/`houseBase` сохраняют исходный регистр токенов. В `queryVariants` это влияет только на дедупликацию по `normalizeAddr` и на запрос «улица + дом» в нижнем регистре (если он не совпал с другими по нормализованному виду). В `addressPrefix` (планировщик) — исходный регистр.
10. **`withCity`** использует подстроку, а не границу слова: город `"Донецк"` не добавится, если строка уже содержит `"донецк"` в любом месте; `"Донецк"` и `"донецкий"` разные. `NormalizeKey` для планировщика, `normalizeAddr` для авто.
11. **Метрики расстояний**: для группировки — равнопромежуточная (110540/111320·cos(широта первого)); для подсказок (Photon 80 км) — гаверсинус. Не заменять одной формулой, если нужна побитовая совместимость результатов группировки.
12. **Время**: `parseHM` допускает `"9"`, `"09:05"`, `"24:00"`; `formatHM` округляет `sec/60` до целой минуты (`math.Round`, .5 вверх), формат `%02d:%02d`, часы могут быть ≥24, отрицательное → 0. `DateTime`/таймзоны не используются; «сегодня» и рабочие дни — не здесь (см. другую подсистему).
13. **Ошибки сети/таймауты**: разные HTTP-клиенты и интервалы у авто (15 с, geo 250 мс, nomi 1100 мс, без ретраев) и планировщика (15 с, photon 150 мс, nomi 1100 мс, geo 250 мс; Geoapify ретрай через 500 мс только при `"429"` в тексте ошибки; autocomplete — ретрай через 400 мс при любой ошибке). OSRM — 30 с, перебор двух баз, без ретраев.
14. **`User-Agent`** обязателен (Photon/Nominatim требуют; тест `photonServer` падает при пустом). Разные строки в авто и планировщике.
15. **Лимиты тел**: авто геокодер читает `LimitReader(4<<20)`, OSRM — `32<<20`; клиент планировщика — потоково без явного лимита (в Rust стоит поставить разумный, но не меньше 32 MiB для OSRM).
16. **Секреты**: ключ Geoapify никогда не компилируется в бинарь; `GEOAPIFY_API_KEY` через env; в авто — приоритет у `snapshot.settings.geoapify_key` (env только если настройка пуста); в планировщике при загрузке env перекрывает файл, но `SaveSettings` (вызываемый фронтом после синхронизации настроек) перезаписывает in-memory ключ значением из настроек приложения — даже пустым (тогда Geoapify отключается). Файл `geocoder.json` пишется с правами `0600`.

### 5.2 Авто-маршрут (`routing.go`, `geo.go`)

17. **Проверка роли**: если `me.roles` отсутствует/не массив — доступ разрешён; если массив — только `admin`/`dispatcher`. Стоит сохранить (или явно ужесточить отдельным решением).
18. **Отбор заказов**: без `orderIds` — только `status new|assigned` и дата `deliveryDate == req.Date` (после `TrimSpace`); `courierId` фильтрует только при непустом `courierId` у заказа; `createdAt` — float (мс или сек, как в снимке), сортировка стабильная; `Number` перенумеровывается `1..n` после сортировки; `isOrg` = `order.isOrg || address.isOrg`; `qty` из `order.bottles` (float→int). При `orderIds` фильтры по дате/статусу/курьеру **не** применяются (только `deleted`/`cancelled`). При `remaining` выборка из снимка не используется вообще.
19. **Геокодер авто — только Geoapify search + Nominatim**. Не подключать Photon (это изменит поведение и лимиты). `streetRelevant` в обеих подсистемах устроен одинаково (часть запроса до последней запятой, `meaningfulWords`, подстрока в `cityKey(street+" "+name)`), но «поиск улицы» в авто получает сырые `street`/`name` Geoapify, а в планировщике — `it.Street`/`it.Name` через `streetRelevant(query, it)`; логика сопоставления эквивалентна.
20. **Кэш авто не хранит город/страну** и всегда `Confident=true`; ключ — нормализованный запрос **с городом**. `CityMatches`/`streetRelevant` для кэшированных точек не вызываются. `updated_at` — `time.Now().UnixMilli()`.
21. **`Resolve`**: порядок Geoapify → Nominatim; fallback от Geoapify сохраняется и может использоваться, даже если Nominatim ничего не дал; `fallback.Confident=false`. При ошибке обоих и наличии fallback — вернуть fallback, а не ошибку.
22. **Кластеризация** до геокодинга по `sameAddressText`; в кластере `rep` — с максимальным `addressScore` (длина `cleanQuery` в рунах + 1000 за наличие `streetHouse`), при равенстве — первый. Ошибка геокодинга кластера → `point=nil` у всех членов.
23. **Ранние выходы до отбора по загрузке**: старт/финиш геокодируются раньше, чем отбираются остановы; при ошибке старта/финиша `Rows=clarifyRows`, `Remaining=[]`, `Geometry=[]`, `OK=false`; при удачном, но пустом отборе `OK=true`, `Rows=clarifyRows`, `Remaining` заполнен, `Geometry=[]`.
24. **Отбор**: кандидаты — по возрастанию расстояния от старта (в отличие от планировщика!), группа с `qty<=capacity` — целиком; иначе делится на отдельные заказы (те, что `q>capacity`, → `overload` + `oversized`, не кандидаты). `remaining` в исходном порядке записей, с `Status:"overload"` и `Note:"больше загрузки"` только у негабаритных; `Number` — перенумерованный (1..n), `ID` сохраняется.
25. **`/trip` в авто**: `FindTrip(points,false,"first","last")`; валидация `len(Order)==len(points)` и что все промежуточные `pos` в `(0,endNode)`. `/table` запрашивается **всегда**, даже при успешном `/trip` (нужен для `optimizeOrder`); если `/table` упал — приоритет организаций не применяется, порядок от `/trip` остаётся.
26. **TSP авто** работает по подматрице `m+1` (старт + выбранные остановы, **без финиша**), Held-Karp ≤15 (m+1≤15, т.е. до 14 остановов), иначе NN + Or-opt (≤500 итераций, отрезки 1..3). При `len(seq)!=m` после TSP — откат к identity.
27. **Приоритет организаций**: штраф `120.0` за каждую домашнюю точку, стоящую перед организацией (считается накопленное число не-org остановов перед каждой org-остановкой); `optimizeOrder` — 2-opt (развороты) затем Or-opt (перенос отрезков 1..3), ≤200 итераций, строгое улучшение `1e-9`; `stopEval.org = true`, если **любая** запись останова `isOrg`. Штраф в секундах суммируется с дорожным временем.
28. **ETA**: `t = startSec + legDuration` для каждого останова (`legs[pos]` — плечо от предыдущей точки, где `legs[0]` — от старта); для всех строк одного останова `ETA` одинакова; после останова `t += serviceMin*60` (время обслуживания добавляется **после** ETA, к следующему плечу). Первое плечо — старт→первый останов; последнее плечо (последний останов→финиш) входит в `totalTime`/`totalDist`, но не в ETA. Если `legs` пришлось собрать из `dur`, `Distance=0`.
29. **`legDuration/legDistance`**: у первой строки останова — плечо до этого останова; у остальных строк того же останова — `sameVisit:true` и нулевые плечи. `clarify`-строки идут в конце `rows`, без `legDuration`.
30. **Группировка остановов** — «первый подходящий» (не транзитивная кластеризация и не по среднему): запись попадает в первый останов, чья точка в пределах радиуса. Радиус 0 допустим (только одинаковые координаты, `<=0`).
31. **`geometry`** — массив `{lat,lon}` (уже не `[lon,lat]`); при `/route`-фейле без `/trip` геометрия `nil` → `null`; `legs` из `dur` — только duration (distance 0). Если `/route` вернул неожиданное число плеч (`!=m+1`), код молча оставляет `legs` нулевыми и пустую геометрию без note (маловероятно, но поведение зафиксировано).
32. **`start`/`end` в ответе** — полные `Point` (с `Confident:true`, т.к. проверено), `end` равен `start`, если `End` пуст.

### 5.3 Планировщик «Маршруты»

33. **Две реализации TSP**: авто-маршрут (`routing.go`, ≤500 итераций Or-opt, открытый путь по подматрице) и `tsp`-пакет (без лимита итераций, `Solve` — замкнутый цикл с зафиксированным 0, `SolvePath` — открытый, используется только в `Sort`). `PlanRun` TSP-пакет не использует.
34. **`PlanRun` fallback при отказе `/trip`** — просто identity-порядок + `/route` (без `/table` и TSP!), в отличие от `Sort`, где есть `/table`+TSP. Не «улучшать» это при переносе без решения.
35. **`namedStopGroups`**: сравнение только с якорем (первым остановом группы), `tokensMatch` по первому токену адреса; порог 1000 м; группы не делятся при отборе (если целиком не влезают — делятся по остановам на кандидатов), а после `/trip` склеиваются обратно (`keepNamedGroupsTogether`), пересчёт геометрии через `/route`.
36. **Направление отбора в `PlanRun`**: дальние от старта первыми (в авто — ближние). В positioned-ветке новые адреса тоже дальние первыми, а позиционные — строго префиксом в порядке `Position` (не влезающий останавливает набор: `break`).
37. **Позиции (`Position`)**: если есть хоть один `Position>0`, весь рейс строится positioned-алгоритмом. Позиционные остановы группируются `groupStops` (по радиусу) и сортируются по `Position` (стабильно); новые (`Position=0`) вставляются жадным `orderWithInsertions` по стоимости из матрицы `/table` (или по прямой при отказе), при этом нельзя разрывать разрыв между двумя базовыми остановами с одинаковой позицией (`>0`); стоимость вставки `cost[a][node]+cost[node][b]-cost[a][b]`; при равенстве — первый по порядку `ai`, затем первый разрыв. В ответе `remaining` сохраняет `position`; сообщение «Встроено новых адресов: N.» считает **заказы** (entries), а не остановы.
38. **`positionedCostMatrix`**: `0` из OSRM `/table` **не** заменяется на `1e12` (только `<0`, `Inf`, `NaN`); в `Sort` и в авто `<=0` заменяется на `1e9`. В `PlanRun` при `/table`-фейле (positioned) fallback — прямая `metersBetween` (не ошибка).
39. **`groupStops`** (общий для Sort/PlanRun/positioned) пропускает `point==nil` и `status=="clarify"`, но включает `unresolved`/`suspicious` (в `Sort` они не доходят до группировки — при unresolved>0 возврат раньше; suspicious доходят и участвуют в маршруте).
40. **`Sort`**: `numbers` — `Index` непустых строк (1-based из исходного текста), `extraNumbers` — строки вида `"anchor-k"`; extras имеют `Index=0`, `Qty=0` (и в `SortRow.qty` не заполняется вообще); `Garbage` только если все записи `unresolved` и все — `ErrNotFound` и `len(entries)>=3`; `Circular`/`Roundtrip` = `roundtrip` (в ветке с depot при `returnToDepot` по умолчанию true; для одного узла — тоже выставляются); `Depot` не заполняется в ветке `len(nodes)==1`; `rotateToDepot` крутит `Order` и `Legs`; `FindTrip(...,"first","any")` даже для открытого маршрута; при `/trip`-успехе и `roundtrip` узел 0 обязан быть первым (поворот); при `/trip`-фейле `tsp.Solve`/`SolvePath`; в `Sort` `Rows[].qty` = 0 (Qty не заполняется), `SameVisit` = false; `TotalTime/Dist` в fallback-ветке `/table` частично прибавляются по `durations[indexOf(...)]` (сравнение точек по точному равенству `Lat`/`Lon`, иначе index 0!).
41. **`Sort` порог «города большинства»** `best*2 >= len(entries)` (включая extras) и `countryMajority` — среди точек с непустым `CountryCode`; первая по порядку мапы при равенстве непредсказуема (в Go итерация по map случайна! При равных count результат `countryMajority`/`majority`/`majorityCountryCode` может «плавать» — в Rust стоит сделать детерминированный выбор, но учитывать, что тесты на это не опираются). То же в `Sort` для majority города и в `PlanRun`/`alignClusterCountries`.
42. **`resolve` и синонимы**: автосиноним сохраняется только если его ещё нет (ручной не перезаписывается); синоним ищется по `NormalizeKey(pasted)` (включая `overrides` — они приоритетнее синонима: `overrides` проверяется первым, затем `store.Synonym`); при кэш-хите на варианте `i>0` и `bases[i] != pasted` автосиноним тоже сохраняется; `query` в ответе — фактически использованный `queries[idx]` (с городом), даже при кэш-хите; `bias` обновляется на каждом успешном `resolve` (в т.ч. из кэша).
43. **`Suggest`/`SuggestFast`**: подсказки **не** выставляют `Confident`; `SuggestNear` кэширует ответы (включая пустые, если ключ задан), `SuggestFast`/`SuggestPhoton` не кэширует; при наличии ключа Geoapify — сначала autocomplete, Photon только если пусто/нет ключа; лимит по умолчанию 6 (если `<=0` или `>8`), жёсткий `photonLimit=8`; вектор вариантов ограничен 4; первый непустой вариант останавливает перебор; при сетевой ошибке перебор вариантов прекращается и возвращается `lastErr` (фронт глотает и продолжает). `Suggest` — 12 с, `SuggestFast` — 8 с. В `SuggestNear` при ключе возвращается `gerr` (Geoapify), если Photon тоже упал с ошибкой (`gerr != nil && perr != nil`).
44. **Частичные отказы в `resolveRunEnds`**: если не найден старт/финиш, `Rows`/`Remaining` в `PlanResult` — `nil` (`null`), **кроме** случая `!Confident` для старта/финиша, когда `Rows=clarifyRows`. Это же и в `PlanRun`, и в positioned-ветке.
45. **`ReorderRun`** не проверяет `Confident` старта/финиша (достаточно, что точка найдена), группирует строки **цепочкой** по соседству (а не в первый подходящий останов), не оптимизирует порядок, вызывает только `/route`, для каждого останова перезаписывает `LegDuration/LegDistance` (первая строка) и `SameVisit` (остальные); `TotalTime/TotalDist` суммирует `route.Legs[i]` для `i <= len(stops)` (при штатных данных — все плечи). `message` при ошибке `/route` = `"Маршрут по дорогам недоступен: ..."`, при успехе — `""`.
46. **`Preview`/`Paste`/`CopyText`**: в Tauri clipboard-функции требуют плагина/разрешений; логика `Preview` чисто на `parser.Parse`.
47. **`Settings`**: `GeoapifyKey` возвращается фронту в открытом виде (`GetSettings`); `groupRadius` clamp 0..1000; `returnToDepot` по умолчанию `true`; `places` чистятся от пустых и дублей без учёта регистра. Файл `geocoder.json` — JSON с отступами 2 пробела + `\n`, права `0600`.
48. **Событие `sort-progress`** — Wails-специфичное (`application.Get().Event.Emit`); в Tauri заменить на `app.emit("sort-progress", ...)` (или не эмитить, фронт не слушает). Полезно сохранить payload `Progress`.
49. **Android**: `routeSort` не создаётся (все proxied-методы возвращают пустые/ошибку), но `RoutePlan` (авто) работает на всех платформах. Учесть при портировании `cfg(target_os)`.
50. **Wails bindings имён**: `frontend/src/RoutePlannerPanel.vue` импортирует `* as Rs from "../bindings/waterdelivery/desktop/service"` и вызывает `Rs.GetSettings`, `Rs.SaveSettings`, `Rs.PlanRun`, `Rs.ReorderRun`, `Rs.Suggest`, `Rs.SuggestFast`, `Rs.SaveSynonym`. В Tauri нужно сохранить эти имена команд (или провайдить совместимый TS-слой).

---

## 6. Что говорят документы (сводка)

- `docs/architecture.md` (строки 60): «Авто-маршрут (`routing.go`, `geo.go`): геокодинг (Geoapify → Nominatim, кэш в `client_state.db`), группировка остановов (радиус по умолчанию 100 м), отбор под загрузку, OSRM /trip → /table + TSP (Held-Karp ≤15, иначе nearest neighbour + Or-opt) → /route, приоритет организаций, ETA от `startTime`, остаток `remaining`».
- `docs/client.md`: таблица Wails-методов — `RoutePlan` («Авто-маршрут (`routing.go`, `geo.go`)»), и абзац про «Маршрутизацию (RouteSort)»: вкладка «Маршруты» (`RoutePlannerPanel.vue` + `PlannerMap.vue` + `routesort/map.ts`), `PlanRun`, `ReorderRun`, `SuggestFast`/`Suggest`, сохранение синонима, применение (`courierId`, `routeSeq`, `assigned`), настройки из waterdelivery, Go-пакеты в `internal/routesort/*`, методы через корневой `Service` (`routesort_service.go`), событие `sort-progress`, локальная БД в `<dataDir>/routesort/`.
- `docs/idea.md` (99–137): мотивация; детали «как сделано в RouteSort» и «что добавляем»: приоритет организаций, время обслуживания 10 мин (настраивается, бывает 2 и 20), загрузки 1–3, остаток бутылей, синонимы/геокодинг на своём сервере; OSRM `/trip` открытый start/end, `/table` + TSP, `/route`; ручная правка порядка без реоптимизации; ETA от времени выезда; похожие адреса кластеризуются; точки ближе радиуса (100 м) — один останов; остановы с одинаковым названием улицы/места в пределах ~1 км не разрываются; непонятные адреса «уточнить» с синонимом; заказы больше загрузки — «больше загрузки»; группы делятся.
- `docs/tech-task.md` (6.5, строки 179–207): то же + «временных окон заказов нет (время доставки удалено), порядок учитывает дорогу и приоритет организаций, ETA от времени выезда», «время обслуживания на точке — в среднем 10 минут (настраивается)», «загрузки: диспетчер или курьер вводит количество бутылей; 1–3», «отображение, сколько бутылей ещё свободно; возможен остаток бутылей между загрузками/рейсами», «непонятные адреса не угадываются: статус “уточнить”; исправление запоминается как синоним», «выбор старта/финиша, отбор по удалённости от старта, пока хватает загрузки; остаток — на следующий рейс, начало следующего = конец предыдущего», «заказы больше загрузки помечаются; не влезающие целиком группы делятся», «при недоступности OSRM — /table + свой TSP (Held-Karp ≤15, иначе NN + Or-opt), геометрия — /route», «ручная правка порядка пересчитывает плечи и время по дорогам без реоптимизации».
- Прогресс (`sort-progress`) в документации упомянут, но текущий фронт его не слушает.

---

## 7. Быстрый чек-лист паритета при переносе на Rust

1. Сохранить имена и формы JSON-полей (`serde` с `omitempty`-семантикой там, где она есть; отдельно решить вопрос `null` vs `[]`).
2. Один-в-один перенести строковые константы сообщений/ошибок и их форматирование.
3. Сохранить все таймауты, интервалы rate-limit, лимиты, ретраи, `User-Agent`, набор провайдеров и порядок fallback'ов (особенно различия авто vs планировщик: Photon, ретраи 429, `filter=countrycode`, `format=json` vs `jsonv2`).
4. Сохранить нормализацию адресов и обе формулы расстояния с точностью до сравнений (`<= radius`, `< best - 1e-9`).
5. Сохранить порядок шагов `Plan` (старт/финиш до отбора), направление сортировки кандидатов (авто — вверх, `PlanRun` — вниз), правила штрафа организаций и лимиты итераций (500/200), `ETA`/`service_min`, формирование `remaining`/`overload`.
6. Сохранить точные TSP-алгоритмы (включая отсутствие защиты `next<0` в `tsp`-пакете при порче матрицы — либо задокументировать осознанное отличие), `indexOf` по точному совпадению координат в `Sort`-fallback.
7. Сохранить структуру SQLite-таблиц обеих БД (важно для миграции существующих данных пользователей: `client_state.db.geocode_cache` в `client_state.db` и `route-sort.db` с `meta.geocode_version="4"`, `synonyms`, `geocache`), а также путь и формат `geocoder.json`.
8. Реализовать `Paste`/`CopyText` через Tauri clipboard-плагин (или отключить, если UI не используется), `sort-progress` — через Tauri events.
9. Учесть Android-исключение для `routeSort` и доступность `RoutePlan` на всех платформах.
10. Перенести/расширить тесты: в первую очередь offline-тесты `parser`, `store`, `tsp`, `geocode`, `osrm`, `app` (service/nearby/positioned/variants) и `TestRouteSortIntegration`; для авто-маршрута тестов нет — по возможности добавить unit-тесты на `cleanQuery`/`queryVariants`/`sameAddressText`/`parseHM`/`formatHM`/`heldKarpPath`/`orOptPath`/`evalOrder`/`optimizeOrder` и интеграционный тест `Plan` с fake OSRM/GeoResolver.
