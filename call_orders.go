package main

import (
	"database/sql"
	"encoding/json"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"
)

type callRecordRow struct {
	ID         int64
	Phone      string
	Name       string
	Type       string
	IncomingAt int64
	Processed  bool
	ResolvedAt int64
}

func callsTableHasColumn(db *sql.DB, col string) bool {
	rows, err := db.Query(`PRAGMA table_info(call_records)`)
	if err != nil {
		return false
	}
	defer rows.Close()
	for rows.Next() {
		var cid, notNull, pk int
		var name, typ string
		var dflt sql.NullString
		if rows.Scan(&cid, &name, &typ, &notNull, &dflt, &pk) == nil && name == col {
			return true
		}
	}
	return false
}

// callRecordResolved: пропущенный звонок становится заказом только после
// пере́звона клиенту (>= 10 с) или ручной отметки «Заказ принят».
func callRecordResolved(c callRecordRow) bool {
	if strings.TrimSpace(c.Type) == "missed" {
		return c.Processed || c.ResolvedAt > 0
	}
	return strings.TrimSpace(c.Type) != ""
}

// autoOrdersFromCallsLocked создаёт черновики заказов из новых входящих
// звонков Android (call_records.db). Работает офлайн: заказ кладётся в outbox.
// Первый вызов только запоминает текущий максимум id, чтобы не поднимать
// старую историю звонков.
func (s *Service) autoOrdersFromCallsLocked() {
	if s.cfg.Token == "" || len(s.snapshot) == 0 {
		return
	}
	path := filepath.Join(s.dataDir, "call_records.db")
	if _, err := os.Stat(path); err != nil {
		return
	}
	cdb, err := sql.Open("sqlite3", path)
	if err != nil {
		return
	}
	defer cdb.Close()
	cdb.SetMaxOpenConns(1)
	hasResolved := callsTableHasColumn(cdb, "resolved_at")
	selectSQL := `SELECT id, COALESCE(phone,''), COALESCE(name,''), COALESCE(type,''), COALESCE(incoming_at,0), COALESCE(processed,0), 0 FROM call_records ORDER BY id`
	if hasResolved {
		selectSQL = `SELECT id, COALESCE(phone,''), COALESCE(name,''), COALESCE(type,''), COALESCE(incoming_at,0), COALESCE(processed,0), COALESCE(resolved_at,0) FROM call_records ORDER BY id`
	}
	rows, err := cdb.Query(selectSQL)
	if err != nil {
		return
	}
	var calls []callRecordRow
	for rows.Next() {
		var c callRecordRow
		var processed int
		var resolved int64
		if rows.Scan(&c.ID, &c.Phone, &c.Name, &c.Type, &c.IncomingAt, &processed, &resolved) == nil {
			c.Processed = processed != 0
			c.ResolvedAt = resolved
			calls = append(calls, c)
		}
	}
	rows.Close()
	if len(calls) == 0 {
		return
	}
	maxID := calls[len(calls)-1].ID
	rawLast, _ := s.kvGet("autoCallLastID")
	if strings.TrimSpace(rawLast) == "" {
		s.setKVInt64("autoCallLastID", maxID)
		return
	}
	// autoCallLastID — порог старой истории; новые звонки выше него
	// обрабатываются по мере разрешения (auto_call_done защищает от повторов).
	lastID, _ := strconv.ParseInt(strings.TrimSpace(rawLast), 10, 64)
	if lastID >= maxID {
		return
	}
	state := s.currentStateLocked()
	me := asMap(state["me"])
	if me == nil || !isDispatcherUser(me) {
		return
	}
	done := map[int64]bool{}
	if drows, derr := s.db.Query(`SELECT call_id FROM auto_call_done`); derr == nil {
		for drows.Next() {
			var id int64
			if drows.Scan(&id) == nil {
				done[id] = true
			}
		}
		drows.Close()
	}
	markDone := func(id int64) {
		_, _ = s.db.Exec(`INSERT OR IGNORE INTO auto_call_done(call_id) VALUES (?1)`, id)
		done[id] = true
	}
	autoIDs := s.loadAutoCallOrderIDsLocked()
	s.refreshAutoOrdersFromCallLabelsLocked(&state, me, calls, autoIDs)
	for _, c := range calls {
		if c.ID <= lastID || done[c.ID] {
			continue
		}
		if !callRecordResolved(c) {
			// Пропущенный звонок показывается в журнале, но в общие заказы
			// не попадает до пере́звона клиенту или ручной отметки.
			continue
		}
		phone := strings.TrimSpace(c.Phone)
		if phone == "" {
			markDone(c.ID)
			continue
		}
		callAt := c.IncomingAt
		if callAt <= 0 {
			callAt = nowMS()
		}
		day := time.UnixMilli(callAt).In(time.FixedZone("MSK", 3*3600)).Format("2006-01-02")
		if callExcludedBySettings(state, phone, callAt) {
			markDone(c.ID)
			continue
		}
		if s.autoOrderActiveForDayLocked(phone, day, state) {
			markDone(c.ID)
			continue
		}
		data, err := buildCallOrderData(state, me, phone, c.Name, day, callAt, nowMS(), autoIDs)
		if err != nil {
			continue
		}
		if err := s.enqueueMutationLocked("order", data); err != nil {
			continue
		}
		orderID := textOf(data["id"])
		autoIDs[orderID] = true
		_, _ = s.db.Exec(
			`INSERT OR REPLACE INTO auto_call_orders(call_id, phone, day, order_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)`,
			c.ID, phone, day, orderID, nowMS(),
		)
		markDone(c.ID)
		state = s.currentStateLocked()
	}
}

type autoCallLink struct {
	CallID  int64
	Phone   string
	Day     string
	OrderID string
}

// refreshAutoOrdersFromCallLabelsLocked подтягивает подпись контакта к уже
// созданным черновикам: если оператор подписал новый номер позже звонка,
// черновик (ещё не тронутый диспетчером) получает адрес и данные прошлого
// заказа автоматически.
func (s *Service) refreshAutoOrdersFromCallLabelsLocked(state *map[string]any, me map[string]any, calls []callRecordRow, autoIDs map[string]bool) {
	rows, err := s.db.Query(`SELECT call_id, phone, day, order_id FROM auto_call_orders WHERE order_id <> ''`)
	if err != nil {
		return
	}
	var links []autoCallLink
	for rows.Next() {
		var l autoCallLink
		if rows.Scan(&l.CallID, &l.Phone, &l.Day, &l.OrderID) == nil {
			links = append(links, l)
		}
	}
	rows.Close()
	if len(links) == 0 {
		return
	}
	callByID := make(map[int64]callRecordRow, len(calls))
	for _, c := range calls {
		callByID[c.ID] = c
	}
	for _, l := range links {
		c, ok := callByID[l.CallID]
		if !ok || strings.TrimSpace(c.Name) == "" {
			continue
		}
		_, order := findEntityByID(asSlice((*state)["orders"]), l.OrderID)
		if order == nil || boolOf(order["deleted"]) {
			continue
		}
		if textOf(order["status"]) != "new" || textOf(order["courierId"]) != "" {
			continue
		}
		// Автообновляем только нетронутый черновик: у него updatedAt == createdAt.
		createdAt := intOf(order["createdAt"])
		if createdAt == 0 || intOf(order["updatedAt"]) != createdAt {
			continue
		}
		phone := strings.TrimSpace(c.Phone)
		if phone == "" {
			phone = l.Phone
		}
		if callExcludedBySettings(*state, phone, c.IncomingAt) {
			continue
		}
		prepared, err := buildCallOrderData(*state, me, phone, c.Name, l.Day, c.IncomingAt, createdAt, autoIDs)
		if err != nil {
			continue
		}
		if v, ok := order["callAt"]; ok {
			prepared["callAt"] = v
		}
		prepared["id"] = l.OrderID
		prepared["createdBy"] = textOf(order["createdBy"])
		prepared["createdAt"] = order["createdAt"]
		prepared["updatedAt"] = order["createdAt"]
		prepared["status"] = "new"
		prepared["courierId"] = ""
		prepared["deleted"] = false
		if d := textOf(order["deliveryDate"]); d != "" {
			prepared["deliveryDate"] = d
		}
		changed := false
		for k, v := range prepared {
			if k == "id" || k == "createdAt" || k == "updatedAt" {
				continue
			}
			if !jsonEqual(order[k], v) {
				changed = true
				break
			}
		}
		if !changed {
			continue
		}
		if err := s.enqueueMutationLocked("order", prepared); err != nil {
			continue
		}
		*state = s.currentStateLocked()
	}
}

func (s *Service) loadAutoCallOrderIDsLocked() map[string]bool {
	out := map[string]bool{}
	rows, err := s.db.Query(`SELECT order_id FROM auto_call_orders WHERE order_id <> ''`)
	if err != nil {
		return out
	}
	defer rows.Close()
	for rows.Next() {
		var id string
		if rows.Scan(&id) == nil && id != "" {
			out[id] = true
		}
	}
	return out
}

// autoOrderActiveForDayLocked — не создаём второй черновик на тот же номер в
// тот же день, пока прошлый черновик ещё актуален (не доставлен/не отменён).
func (s *Service) autoOrderActiveForDayLocked(phone, day string, state map[string]any) bool {
	var orderID string
	err := s.db.QueryRow(
		`SELECT order_id FROM auto_call_orders WHERE phone = ?1 AND day = ?2 ORDER BY created_at DESC LIMIT 1`,
		phone, day,
	).Scan(&orderID)
	if err != nil || orderID == "" {
		return false
	}
	_, o := findEntityByID(asSlice(state["orders"]), orderID)
	if o == nil {
		return false
	}
	if boolOf(o["deleted"]) {
		return false
	}
	status := textOf(o["status"])
	return status != "delivered" && status != "cancelled"
}

func phoneMatchKey(raw string) string {
	var b strings.Builder
	for _, r := range raw {
		if r >= '0' && r <= '9' {
			b.WriteRune(r)
		}
	}
	d := b.String()
	if len(d) > 10 {
		d = d[len(d)-10:]
	}
	return d
}

func districtNameByID(state map[string]any, id string) string {
	if id == "" {
		return ""
	}
	for _, raw := range asSlice(state["districts"]) {
		d := asMap(raw)
		if d != nil && textOf(d["id"]) == id {
			return textOf(d["name"])
		}
	}
	return ""
}

func tariffOrderPrice(state map[string]any, bottles int64) int64 {
	if bottles <= 0 {
		return 0
	}
	settings := asMap(state["settings"])
	if settings != nil {
		raw := textOf(settings["tariffs"])
		var list []struct {
			Min   float64 `json:"min"`
			Max   float64 `json:"max"`
			Price float64 `json:"price"`
		}
		if json.Unmarshal([]byte(raw), &list) == nil {
			for _, t := range list {
				if float64(bottles) >= t.Min && (t.Max == 0 || float64(bottles) <= t.Max) {
					return int64(t.Price) * bottles
				}
			}
		}
	}
	switch bottles {
	case 1:
		return 300
	case 2:
		return 550
	default:
		return 250 * bottles
	}
}

func findAddressByPhoneOrLabel(state map[string]any, phone, label string) map[string]any {
	pk := phoneMatchKey(phone)
	addrList := asSlice(state["addresses"])
	if pk != "" {
		for _, raw := range addrList {
			a := asMap(raw)
			if a == nil || boolOf(a["deleted"]) {
				continue
			}
			for _, p := range asSlice(a["phones"]) {
				if phoneMatchKey(textOf(p)) == pk {
					return a
				}
			}
		}
	}
	labelNorm := normAddrText(label)
	if labelNorm != "" {
		for _, raw := range addrList {
			a := asMap(raw)
			if a == nil || boolOf(a["deleted"]) {
				continue
			}
			if normAddrText(textOf(a["canonical"])) == labelNorm {
				return a
			}
			for _, al := range asSlice(a["aliases"]) {
				if normAddrText(textOf(al)) == labelNorm {
					return a
				}
			}
		}
	}
	return nil
}

func settingStringList(settings map[string]any, key string) []string {
	if settings == nil {
		return nil
	}
	raw := strings.TrimSpace(textOf(settings[key]))
	if raw == "" {
		return nil
	}
	var list []string
	if json.Unmarshal([]byte(raw), &list) != nil {
		return nil
	}
	return list
}

// callExcludedBySettings проверяет метки «не клиент»: постоянную
// (settings.non_clients) и разовую для конкретного звонка
// (settings.non_clients_once, элементы "<10 цифр номера>:<incomingAt>").
func callExcludedBySettings(state map[string]any, phone string, callAt int64) bool {
	settings := asMap(state["settings"])
	if settings == nil {
		return false
	}
	pk := phoneMatchKey(phone)
	if pk == "" {
		return false
	}
	for _, entry := range settingStringList(settings, "non_clients") {
		if phoneMatchKey(entry) == pk {
			return true
		}
	}
	token := pk + ":" + strconv.FormatInt(callAt, 10)
	for _, entry := range settingStringList(settings, "non_clients_once") {
		if strings.TrimSpace(entry) == token {
			return true
		}
	}
	return false
}

func buildCallOrderData(state, me map[string]any, phone, contactName, day string, callAt, now int64, autoIDs map[string]bool) (map[string]any, error) {
	phone = strings.TrimSpace(phone)
	label := strings.TrimSpace(contactName)
	addr := findAddressByPhoneOrLabel(state, phone, label)
	var addrID, canon, cardDistrict string
	if addr != nil {
		addrID = textOf(addr["id"])
		canon = textOf(addr["canonical"])
		cardDistrict = districtNameByID(state, textOf(addr["districtId"]))
	}

	pk := phoneMatchKey(phone)
	labelNorm := normAddrText(label)
	canonNorm := normAddrText(canon)
	var prev map[string]any
	var prevKey int64 = -1
	for _, raw := range asSlice(state["orders"]) {
		o := asMap(raw)
		if o == nil || boolOf(o["deleted"]) || autoIDs[textOf(o["id"])] {
			continue
		}
		match := false
		if addrID != "" && textOf(o["addressId"]) == addrID {
			match = true
		}
		if !match && canonNorm != "" && normAddrText(textOf(o["addressText"])) == canonNorm {
			match = true
		}
		if !match && labelNorm != "" && normAddrText(textOf(o["addressText"])) == labelNorm {
			match = true
		}
		if !match && pk != "" && phoneMatchKey(textOf(o["phone"])) == pk {
			match = true
		}
		if !match {
			continue
		}
		t := intOf(o["updatedAt"])
		if t == 0 {
			t = intOf(o["createdAt"])
		}
		if t > prevKey {
			prev = o
			prevKey = t
		}
	}

	data := map[string]any{
		"id":             newLocalID("o"),
		"addressId":      "",
		"addressText":    "",
		"district":       "",
		"phone":          phone,
		"payment":        "cash",
		"paymentDetails": "",
		"deliveryDate":   day,
		"kind":           "water",
		"bottles":        int64(1),
		"pumpId":         "",
		"pumpQty":        int64(0),
		"priceTotal":     tariffOrderPrice(state, 1),
		"pricePerBottle": nil,
		"isOrg":          false,
		"note":           "",
		"deposit":        float64(0),
		"depositBottles": int64(0),
		"courierId":      "",
		"routeSeq":       int64(0),
		"status":         "new",
		"sentAt":         int64(0),
		"receivedAt":     int64(0),
		"viewedAt":       int64(0),
		"deliveredAt":    int64(0),
		"callAuto":       true,
		"callAt":         callAt,
		"createdBy":      textOf(me["id"]),
		"createdAt":      now,
		"updatedAt":      now,
		"deleted":        false,
	}

	if prev != nil {
		for _, k := range []string{
			"addressId", "addressText", "district", "payment", "paymentDetails",
			"kind", "bottles", "pumpId", "pumpQty", "priceTotal", "pricePerBottle",
			"isOrg", "note", "deposit", "depositBottles",
		} {
			if v, ok := prev[k]; ok {
				data[k] = v
			}
		}
	} else if addr != nil {
		if defs := asMap(addr["defaults"]); defs != nil {
			for _, k := range []string{
				"payment", "paymentDetails", "kind", "bottles", "pumpId", "pumpQty",
				"pricePerBottle", "isOrg", "note", "depositBottles",
			} {
				if v, ok := defs[k]; ok && v != nil {
					data[k] = v
				}
			}
		} else {
			for _, k := range []string{"payment", "bottles", "pumpQty", "pricePerBottle", "isOrg", "note", "depositBottles"} {
				if v, ok := addr[k]; ok && v != nil {
					data[k] = v
				}
			}
		}
	}

	if addr != nil {
		data["addressId"] = addrID
		data["addressText"] = canon
		if textOf(data["district"]) == "" {
			data["district"] = cardDistrict
		}
		if textOf(data["addressText"]) == "" {
			data["addressText"] = label
		}
	} else if prev != nil {
		// адрес/район уже скопированы из прошлого заказа
	} else if label != "" {
		data["addressText"] = label
	} else {
		data["addressText"] = phone
	}

	bottles := intOf(data["bottles"])
	if bottles < 0 {
		bottles = 0
	}
	data["bottles"] = bottles
	if prev == nil || data["priceTotal"] == nil {
		data["priceTotal"] = tariffOrderPrice(state, bottles)
	}
	data["phone"] = phone
	data["courierId"] = ""
	data["routeSeq"] = int64(0)
	data["status"] = "new"
	data["deleted"] = false
	data["deliveryDate"] = day
	data["createdBy"] = textOf(me["id"])
	data["createdAt"] = now
	data["updatedAt"] = now
	return data, nil
}
