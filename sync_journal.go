package main

import (
	"crypto/rand"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"runtime"
	"sort"
	"strconv"
	"strings"
	"time"
)

// op — операция журнала синхронизации (изменение или бутстрап).
type syncOp struct {
	Seq        int64           `json:"seq,omitempty"`
	OpID       string          `json:"opId,omitempty"`
	Entity     string          `json:"entity"`
	Data       json.RawMessage `json:"data"`
	AuthorID   string          `json:"authorId,omitempty"`
	AuthorName string          `json:"authorName,omitempty"`
	At         int64           `json:"at,omitempty"`
	HLC        int64           `json:"hlc,omitempty"`
}

type syncPullResponse struct {
	Ok       bool            `json:"ok"`
	Error    string          `json:"error"`
	Me       json.RawMessage `json:"me"`
	Users    json.RawMessage `json:"users"`
	Seq      int64           `json:"seq"`
	Snapshot *struct {
		Seq  int64           `json:"seq"`
		Data json.RawMessage `json:"data"`
	} `json:"snapshot"`
	SnapshotSeq int64    `json:"snapshotSeq"`
	SnapshotAt  int64    `json:"snapshotAt"`
	Ops         []syncOp `json:"ops"`
	ServerTime  int64    `json:"serverTime"`
}

type syncPushResponse struct {
	Ok      bool   `json:"ok"`
	Error   string `json:"error"`
	Results []struct {
		OpID string `json:"opId"`
		Seq  int64  `json:"seq"`
	} `json:"results"`
	Rejected []struct {
		OpID  string `json:"opId"`
		Error string `json:"error"`
	} `json:"rejected"`
	Seq int64 `json:"seq"`
}

type outboxOp struct {
	LocalID   int64
	OpID      string
	Entity    string
	EntityID  string
	Data      string
	HLC       int64
	CreatedAt int64
}

// ---------- JSON / map helpers ----------

func decodeJSONMap(raw []byte) map[string]any {
	var m map[string]any
	if len(raw) == 0 || json.Unmarshal(raw, &m) != nil {
		return nil
	}
	return m
}

func asMap(v any) map[string]any {
	m, _ := v.(map[string]any)
	return m
}

func asSlice(v any) []any {
	s, _ := v.([]any)
	return s
}

func textOf(v any) string {
	switch t := v.(type) {
	case nil:
		return ""
	case string:
		return t
	case json.Number:
		return t.String()
	case float64:
		return strconv.FormatFloat(t, 'f', -1, 64)
	case float32:
		return strconv.FormatFloat(float64(t), 'f', -1, 32)
	case int:
		return strconv.Itoa(t)
	case int64:
		return strconv.FormatInt(t, 10)
	case bool:
		if t {
			return "true"
		}
		return "false"
	default:
		b, err := json.Marshal(t)
		if err != nil {
			return ""
		}
		return string(b)
	}
}

func intOf(v any) int64 {
	switch t := v.(type) {
	case nil:
		return 0
	case int:
		return int64(t)
	case int64:
		return t
	case float64:
		return int64(t)
	case float32:
		return int64(t)
	case json.Number:
		n, _ := t.Int64()
		return n
	case string:
		n, _ := strconv.ParseInt(strings.TrimSpace(t), 10, 64)
		return n
	case bool:
		if t {
			return 1
		}
		return 0
	}
	return 0
}

func floatOf(v any) float64 {
	switch t := v.(type) {
	case nil:
		return 0
	case float64:
		return t
	case float32:
		return float64(t)
	case int:
		return float64(t)
	case int64:
		return float64(t)
	case json.Number:
		f, _ := t.Float64()
		return f
	case string:
		f, _ := strconv.ParseFloat(strings.TrimSpace(t), 64)
		return f
	case bool:
		if t {
			return 1
		}
		return 0
	}
	return 0
}

func boolOf(v any) bool {
	switch t := v.(type) {
	case nil:
		return false
	case bool:
		return t
	case float64:
		return t != 0
	case int:
		return t != 0
	case int64:
		return t != 0
	case string:
		s := strings.ToLower(strings.TrimSpace(t))
		return s == "1" || s == "true"
	}
	return false
}

func jsonEqual(a, b any) bool {
	if a == nil && b == nil {
		return true
	}
	ab, err1 := json.Marshal(a)
	bb, err2 := json.Marshal(b)
	return err1 == nil && err2 == nil && string(ab) == string(bb)
}

func cloneMap(m map[string]any) map[string]any {
	out := make(map[string]any, len(m))
	for k, v := range m {
		out[k] = v
	}
	return out
}

func ensureSlice(state map[string]any, key string) []any {
	s := asSlice(state[key])
	if s == nil {
		s = []any{}
	}
	state[key] = s
	return s
}

func ensureMap(state map[string]any, key string) map[string]any {
	m := asMap(state[key])
	if m == nil {
		m = map[string]any{}
		state[key] = m
	}
	return m
}

func emptyState() map[string]any {
	return map[string]any{
		"rev":        int64(0),
		"serverTime": nowMS(),
		"me":         map[string]any{},
		"users":      []any{},
		"districts":  []any{},
		"pumps":      []any{},
		"addresses":  []any{},
		"orders":     []any{},
		"expenses":   []any{},
		"deductions": []any{},
		"shifts":     []any{},
		"settings":   map[string]any{},
	}
}

func isDispatcherUser(me map[string]any) bool {
	for _, r := range asSlice(me["roles"]) {
		s := textOf(r)
		if s == "admin" || s == "dispatcher" {
			return true
		}
	}
	return false
}

func hasRole(me map[string]any, role string) bool {
	for _, r := range asSlice(me["roles"]) {
		if textOf(r) == role {
			return true
		}
	}
	return false
}

func newLocalID(prefix string) string {
	b := make([]byte, 8)
	if _, err := rand.Read(b); err != nil {
		return fmt.Sprintf("%s-%d", prefix, time.Now().UnixNano())
	}
	return prefix + "-" + hex.EncodeToString(b)
}

// ---------- даты и рабочие дни ----------

func moscowNow() time.Time {
	return time.Now().In(time.FixedZone("MSK", 3*3600))
}

func businessToday(state map[string]any) string {
	return moscowNow().Format("2006-01-02")
}

func holidaysSet(state map[string]any) map[string]bool {
	out := map[string]bool{}
	settings := asMap(state["settings"])
	if settings == nil {
		return out
	}
	raw := textOf(settings["holidays"])
	if strings.TrimSpace(raw) == "" {
		return out
	}
	var list []string
	if json.Unmarshal([]byte(raw), &list) != nil {
		return out
	}
	for _, h := range list {
		if h = strings.TrimSpace(h); h != "" {
			out[h] = true
		}
	}
	return out
}

func normalizeDeliveryDate(date string, state map[string]any) string {
	date = strings.TrimSpace(date)
	if date == "" {
		return businessToday(state)
	}
	d, err := time.Parse("2006-01-02", date)
	if err != nil {
		return date
	}
	holidays := holidaysSet(state)
	for i := 0; i < 366; i++ {
		if d.Weekday() != time.Sunday && !holidays[d.Format("2006-01-02")] {
			break
		}
		d = d.AddDate(0, 0, 1)
	}
	return d.Format("2006-01-02")
}

// ---------- нормализация и патчи ----------

func findEntityByID(list []any, id string) (int, map[string]any) {
	for i, raw := range list {
		m := asMap(raw)
		if m != nil && textOf(m["id"]) == id {
			return i, m
		}
	}
	return -1, nil
}

func findShift(list []any, userID, date string) (int, map[string]any) {
	for i, raw := range list {
		m := asMap(raw)
		if m != nil && textOf(m["userId"]) == userID && textOf(m["date"]) == date {
			return i, m
		}
	}
	return -1, nil
}

// buildPatch возвращает только изменившиеся поля (по сравнению с текущим
// состоянием). Для новой сущности — все поля.
func buildPatch(data, existing map[string]any, forceKeys ...string) map[string]any {
	patch := map[string]any{}
	for k, v := range data {
		if k == "history" || k == "_log" {
			continue
		}
		if existing != nil {
			if old, ok := existing[k]; ok && jsonEqual(old, v) {
				continue
			}
		}
		patch[k] = v
	}
	for _, k := range forceKeys {
		if v, ok := data[k]; ok {
			patch[k] = v
		}
	}
	if id, ok := data["id"]; ok {
		patch["id"] = id
	}
	return patch
}

func normalizeOrderInput(data map[string]any, state, me, existing map[string]any) (map[string]any, error) {
	out := cloneMap(data)
	delete(out, "history")
	delete(out, "_log")
	id := strings.TrimSpace(textOf(out["id"]))
	if id == "" {
		return nil, errors.New("нет id заказа")
	}
	out["id"] = id
	now := nowMS()
	if intOf(out["updatedAt"]) == 0 {
		out["updatedAt"] = now
	}
	status := strings.TrimSpace(textOf(out["status"]))
	if status == "" {
		status = "new"
	}
	out["status"] = status
	if strings.TrimSpace(textOf(out["payment"])) == "" {
		out["payment"] = "cash"
	}
	if strings.TrimSpace(textOf(out["kind"])) == "" {
		out["kind"] = "water"
	}
	delivery := normalizeDeliveryDate(textOf(out["deliveryDate"]), state)
	out["deliveryDate"] = delivery
	if strings.TrimSpace(textOf(out["courierId"])) == "" {
		if existing != nil {
			out["courierId"] = textOf(existing["courierId"])
		} else {
			out["courierId"] = ""
		}
	}
	if status == "assigned" && strings.TrimSpace(textOf(out["courierId"])) == "" {
		return nil, errors.New("не указан курьер")
	}
	if status == "sent" && intOf(out["sentAt"]) == 0 {
		out["sentAt"] = now
	}
	if status == "delivered" && intOf(out["deliveredAt"]) == 0 {
		out["deliveredAt"] = now
	}
	if status == "viewed" && intOf(out["viewedAt"]) == 0 {
		out["viewedAt"] = now
	}
	if existing == nil {
		if intOf(out["createdAt"]) == 0 {
			out["createdAt"] = now
		}
		if strings.TrimSpace(textOf(out["createdBy"])) == "" && me != nil {
			out["createdBy"] = textOf(me["id"])
		}
	}
	return out, nil
}

// ---------- применение операций к состоянию ----------

func appendOrderHistory(order map[string]any, op syncOp, changed map[string]any) {
	if len(changed) == 0 {
		return
	}
	history := asSlice(order["history"])
	at := op.At
	if at == 0 {
		at = nowMS()
	}
	entry := map[string]any{
		"at":         at,
		"authorId":   op.AuthorID,
		"authorName": op.AuthorName,
		"seq":        op.Seq,
		"changes":    changed,
	}
	history = append(history, entry)
	if len(history) > 50 {
		history = history[len(history)-50:]
	}
	order["history"] = history
}

func applyOrderPatch(state map[string]any, data map[string]any, op syncOp, me map[string]any) {
	orders := ensureSlice(state, "orders")
	id := strings.TrimSpace(textOf(data["id"]))
	if id == "" {
		return
	}
	idx, order := findEntityByID(orders, id)
	created := order == nil
	if created {
		order = map[string]any{"id": id}
	} else {
		order = cloneMap(order)
	}
	changed := map[string]any{}
	for k, v := range data {
		if k == "history" || k == "_log" {
			continue
		}
		order[k] = v
		if k != "id" && k != "updatedAt" {
			changed[k] = v
		}
	}
	now := op.At
	if now == 0 {
		now = nowMS()
	}
	if strings.TrimSpace(textOf(order["status"])) == "" {
		order["status"] = "new"
	}
	if strings.TrimSpace(textOf(order["payment"])) == "" {
		order["payment"] = "cash"
	}
	if strings.TrimSpace(textOf(order["kind"])) == "" {
		order["kind"] = "water"
	}
	if strings.TrimSpace(textOf(order["deliveryDate"])) == "" {
		order["deliveryDate"] = businessToday(state)
	} else {
		order["deliveryDate"] = normalizeDeliveryDate(textOf(order["deliveryDate"]), state)
	}
	status := textOf(order["status"])
	if status == "sent" && intOf(order["sentAt"]) == 0 {
		order["sentAt"] = now
	}
	if status == "delivered" && intOf(order["deliveredAt"]) == 0 {
		order["deliveredAt"] = now
	}
	if status == "viewed" && intOf(order["viewedAt"]) == 0 {
		order["viewedAt"] = now
	}
	if created {
		if intOf(order["createdAt"]) == 0 {
			order["createdAt"] = now
		}
		if strings.TrimSpace(textOf(order["createdBy"])) == "" {
			order["createdBy"] = op.AuthorID
		}
	}
	appendOrderHistory(order, op, changed)
	if created {
		orders = append(orders, order)
		state["orders"] = orders
	} else {
		orders[idx] = order
	}
	// Курьер видит только свои заказы: если заказ переназначен другому —
	// убираем его из локального состояния.
	if me != nil && !isDispatcherUser(me) && hasRole(me, "courier") {
		myID := textOf(me["id"])
		if textOf(order["courierId"]) != myID {
			pruned := make([]any, 0, len(orders))
			for _, raw := range orders {
				m := asMap(raw)
				if m != nil && textOf(m["id"]) == id {
					continue
				}
				pruned = append(pruned, raw)
			}
			state["orders"] = pruned
		}
	}
}

func applyAddressPatch(state map[string]any, data map[string]any) {
	addresses := ensureSlice(state, "addresses")
	id := strings.TrimSpace(textOf(data["id"]))
	if id == "" {
		return
	}
	idx, existing := findEntityByID(addresses, id)
	var addr map[string]any
	if existing == nil {
		addr = map[string]any{"id": id}
	} else {
		addr = cloneMap(existing)
	}
	for k, v := range data {
		addr[k] = v
	}
	if s, ok := addr["canonical"]; ok {
		addr["canonical"] = strings.TrimSpace(textOf(s))
	}
	if asSlice(addr["phones"]) == nil {
		addr["phones"] = []any{}
	}
	if asSlice(addr["aliases"]) == nil {
		addr["aliases"] = []any{}
	}
	if asMap(addr["defaults"]) == nil {
		addr["defaults"] = map[string]any{}
	}
	if existing == nil {
		addresses = append(addresses, addr)
	} else {
		addresses[idx] = addr
	}
	state["addresses"] = addresses
}

func normAddrText(s string) string {
	s = strings.ToLower(strings.ReplaceAll(strings.ReplaceAll(strings.TrimSpace(s), "ё", "е"), "Ё", "Е"))
	return strings.Join(strings.Fields(s), " ")
}

func appendUniqueString(list []string, seen map[string]bool, value, canonicalNorm string) []string {
	value = strings.TrimSpace(value)
	norm := normAddrText(value)
	if value == "" || norm == canonicalNorm || seen[norm] {
		return list
	}
	seen[norm] = true
	return append(list, value)
}

func applyAddressMerge(state map[string]any, data map[string]any, op syncOp) {
	addresses := ensureSlice(state, "addresses")
	fromID := textOf(data["fromId"])
	toID := textOf(data["toId"])
	if fromID == "" || toID == "" || fromID == toID {
		return
	}
	fromIdx, fromAddr := findEntityByID(addresses, fromID)
	toIdx, toAddr := findEntityByID(addresses, toID)
	if fromAddr == nil || toAddr == nil || boolOf(fromAddr["deleted"]) || boolOf(toAddr["deleted"]) {
		return
	}
	to := cloneMap(toAddr)
	from := cloneMap(fromAddr)
	canonicalNorm := normAddrText(textOf(to["canonical"]))
	seenAlias := map[string]bool{}
	aliases := make([]any, 0)
	collectAlias := func(v any) {
		alias := strings.TrimSpace(textOf(v))
		norm := normAddrText(alias)
		if alias != "" && norm != canonicalNorm && !seenAlias[norm] {
			seenAlias[norm] = true
			aliases = append(aliases, alias)
		}
	}
	for _, a := range asSlice(to["aliases"]) {
		collectAlias(a)
	}
	collectAlias(from["canonical"])
	for _, a := range asSlice(from["aliases"]) {
		collectAlias(a)
	}
	phones := make([]any, 0)
	seenPhone := map[string]bool{}
	for _, src := range []any{to["phones"], from["phones"]} {
		for _, p := range asSlice(src) {
			phone := strings.TrimSpace(textOf(p))
			if phone != "" && !seenPhone[phone] {
				seenPhone[phone] = true
				phones = append(phones, phone)
			}
		}
	}
	if textOf(to["districtId"]) == "" && textOf(from["districtId"]) != "" {
		to["districtId"] = from["districtId"]
	}
	if to["pricePerBottle"] == nil && from["pricePerBottle"] != nil {
		to["pricePerBottle"] = from["pricePerBottle"]
	}
	if !boolOf(to["isOrg"]) && boolOf(from["isOrg"]) {
		to["isOrg"] = true
	}
	now := intOf(data["updatedAt"])
	if now == 0 {
		now = op.At
	}
	if now == 0 {
		now = nowMS()
	}
	// Переносим заказы со старого адреса на новый.
	orders := ensureSlice(state, "orders")
	for i, raw := range orders {
		o := asMap(raw)
		if o == nil || textOf(o["addressId"]) != fromID {
			continue
		}
		updated := cloneMap(o)
		updated["addressId"] = toID
		updated["addressText"] = to["canonical"]
		if textOf(updated["district"]) == "" {
			updated["district"] = textOf(to["districtId"])
		}
		updated["updatedAt"] = now
		changes := map[string]any{"addressId": toID, "addressText": to["canonical"]}
		appendOrderHistory(updated, op, changes)
		orders[i] = updated
	}
	to["phones"] = phones
	to["aliases"] = aliases
	to["updatedAt"] = now
	addresses[toIdx] = to
	deletedFrom := cloneMap(from)
	deletedFrom["deleted"] = true
	deletedFrom["updatedAt"] = now
	addresses[fromIdx] = deletedFrom
	state["addresses"] = addresses
	state["orders"] = orders
}

func applySimpleEntityPatch(state map[string]any, collection string, data map[string]any, defaults func(m map[string]any)) string {
	list := ensureSlice(state, collection)
	id := strings.TrimSpace(textOf(data["id"]))
	if id == "" {
		return ""
	}
	idx, existing := findEntityByID(list, id)
	var item map[string]any
	if existing == nil {
		item = map[string]any{"id": id}
	} else {
		item = cloneMap(existing)
	}
	for k, v := range data {
		item[k] = v
	}
	if defaults != nil {
		defaults(item)
	}
	if existing == nil {
		list = append(list, item)
	} else {
		list[idx] = item
	}
	state[collection] = list
	return id
}

func applyShiftPatch(state map[string]any, data map[string]any) string {
	list := ensureSlice(state, "shifts")
	userID := textOf(data["userId"])
	date := textOf(data["date"])
	if userID == "" || date == "" {
		return ""
	}
	idx, existing := findShift(list, userID, date)
	var item map[string]any
	if existing == nil {
		item = map[string]any{"userId": userID, "date": date}
	} else {
		item = cloneMap(existing)
	}
	for k, v := range data {
		item[k] = v
	}
	if intOf(item["updatedAt"]) == 0 {
		item["updatedAt"] = nowMS()
	}
	if existing == nil {
		list = append(list, item)
	} else {
		list[idx] = item
	}
	state["shifts"] = list
	return userID + "|" + date
}

func applySettingPatch(state map[string]any, data map[string]any) string {
	settings := ensureMap(state, "settings")
	key := strings.TrimSpace(textOf(data["key"]))
	if key == "" {
		return ""
	}
	settings[key] = textOf(data["value"])
	return key
}

// applyOpToState применяет операцию журнала к материализованному состоянию.
// Если db == nil, локальный аудит не пишется (наложение очереди outbox на чтение).
func applyOpToState(state map[string]any, op syncOp, db *sql.DB) error {
	var data map[string]any
	if len(op.Data) == 0 || json.Unmarshal(op.Data, &data) != nil || data == nil {
		return errors.New("некорректные данные операции")
	}
	me := asMap(state["me"])
	entityID := ""
	action := "update"
	switch op.Entity {
	case "order":
		entityID = textOf(data["id"])
		orders := ensureSlice(state, "orders")
		if _, existing := findEntityByID(orders, entityID); existing == nil {
			action = "create"
		}
		if boolOf(data["deleted"]) {
			action = "delete"
		}
		applyOrderPatch(state, data, op, me)
	case "address":
		entityID = textOf(data["id"])
		addresses := ensureSlice(state, "addresses")
		if _, existing := findEntityByID(addresses, entityID); existing == nil {
			action = "create"
		}
		if boolOf(data["deleted"]) {
			action = "delete"
		}
		applyAddressPatch(state, data)
	case "address_merge":
		entityID = textOf(data["fromId"]) + "->" + textOf(data["toId"])
		action = "merge"
		applyAddressMerge(state, data, op)
	case "district":
		entityID = applySimpleEntityPatch(state, "districts", data, func(m map[string]any) {
			if s, ok := m["name"]; ok {
				m["name"] = strings.TrimSpace(textOf(s))
			}
			if intOf(m["updatedAt"]) == 0 {
				m["updatedAt"] = nowMS()
			}
		})
		action = "update"
	case "pump":
		entityID = applySimpleEntityPatch(state, "pumps", data, func(m map[string]any) {
			if s, ok := m["name"]; ok {
				m["name"] = strings.TrimSpace(textOf(s))
			}
			if intOf(m["updatedAt"]) == 0 {
				m["updatedAt"] = nowMS()
			}
		})
		action = "update"
	case "expense":
		entityID = applySimpleEntityPatch(state, "expenses", data, func(m map[string]any) {
			if textOf(m["date"]) == "" {
				m["date"] = businessToday(state)
			}
			if intOf(m["createdAt"]) == 0 {
				m["createdAt"] = nowMS()
			}
			if intOf(m["updatedAt"]) == 0 {
				m["updatedAt"] = nowMS()
			}
		})
		action = "save"
	case "deduction":
		entityID = applySimpleEntityPatch(state, "deductions", data, func(m map[string]any) {
			if textOf(m["date"]) == "" {
				m["date"] = businessToday(state)
			}
			if intOf(m["createdAt"]) == 0 {
				m["createdAt"] = nowMS()
			}
			if intOf(m["updatedAt"]) == 0 {
				m["updatedAt"] = nowMS()
			}
		})
		action = "save"
	case "shift":
		entityID = applyShiftPatch(state, data)
		action = "save"
	case "setting":
		entityID = applySettingPatch(state, data)
		action = "save"
	default:
		return fmt.Errorf("неизвестная сущность: %s", op.Entity)
	}
	if db != nil {
		details := ""
		if op.Entity == "order" {
			if st := textOf(data["status"]); st != "" {
				details = st
			}
		}
		_, _ = db.Exec(
			`INSERT INTO local_audit(seq, at, user_id, user_name, entity, entity_id, action, details)
			 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)`,
			op.Seq, op.At, op.AuthorID, op.AuthorName, op.Entity, entityID, action, details,
		)
	}
	return nil
}

// ---------- сервис: очередь, синхронизация, снимки ----------

func (s *Service) kvInt64(key string) int64 {
	raw, _ := s.kvGet(key)
	n, _ := strconv.ParseInt(strings.TrimSpace(raw), 10, 64)
	return n
}

func (s *Service) setKVInt64(key string, value int64) {
	_ = s.kvSet(key, strconv.FormatInt(value, 10))
}

func (s *Service) loadOutboxOpsLocked() ([]outboxOp, error) {
	rows, err := s.db.Query(`SELECT local_id, op_id, entity, entity_id, data, hlc, created_at FROM outbox_ops ORDER BY local_id LIMIT 500`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var list []outboxOp
	for rows.Next() {
		var r outboxOp
		if err := rows.Scan(&r.LocalID, &r.OpID, &r.Entity, &r.EntityID, &r.Data, &r.HLC, &r.CreatedAt); err != nil {
			return nil, err
		}
		list = append(list, r)
	}
	return list, rows.Err()
}

// currentStateLocked отдаёт материализованный снимок с наложенными
// несинхронизированными операциями очереди.
func (s *Service) currentStateLocked() map[string]any {
	base := s.snapshotWithCallsLocked()
	var state map[string]any
	if len(base) > 0 {
		state = decodeJSONMap(base)
	}
	if state == nil {
		state = emptyState()
	}
	me := asMap(state["me"])
	rows, err := s.db.Query(`SELECT local_id, op_id, entity, entity_id, data, hlc, created_at FROM outbox_ops ORDER BY local_id`)
	if err != nil {
		return state
	}
	defer rows.Close()
	for rows.Next() {
		var r outboxOp
		if err := rows.Scan(&r.LocalID, &r.OpID, &r.Entity, &r.EntityID, &r.Data, &r.HLC, &r.CreatedAt); err != nil {
			continue
		}
		op := syncOp{
			OpID:       r.OpID,
			Entity:     r.Entity,
			Data:       json.RawMessage(r.Data),
			AuthorID:   textOf(me["id"]),
			AuthorName: textOf(me["name"]),
			HLC:        r.HLC,
			At:         r.CreatedAt,
		}
		_ = applyOpToState(state, op, nil)
	}
	return state
}

func (s *Service) enqueueMutationLocked(entity string, data map[string]any) error {
	if data == nil {
		return errors.New("некорректные данные мутации")
	}
	state := s.currentStateLocked()
	me := asMap(state["me"])
	now := nowMS()
	var entityID string
	var patch map[string]any

	switch entity {
	case "order":
		id := strings.TrimSpace(textOf(data["id"]))
		if id == "" {
			return errors.New("нет id заказа")
		}
		_, existing := findEntityByID(asSlice(state["orders"]), id)
		if me != nil && hasRole(me, "courier") && !isDispatcherUser(me) {
			if existing == nil || textOf(existing["courierId"]) != textOf(me["id"]) {
				return errors.New("нет прав на этот заказ")
			}
		}
		normalized, err := normalizeOrderInput(data, state, me, existing)
		if err != nil {
			return err
		}
		patch = buildPatch(normalized, existing)
		entityID = id
	case "address":
		out := cloneMap(data)
		delete(out, "history")
		id := strings.TrimSpace(textOf(out["id"]))
		if id == "" {
			id = newLocalID("a")
			out["id"] = id
		}
		if intOf(out["updatedAt"]) == 0 {
			out["updatedAt"] = now
		}
		for _, key := range []string{"phones", "aliases"} {
			if v, ok := out[key]; ok {
				arr := make([]any, 0)
				for _, item := range asSlice(v) {
					arr = append(arr, textOf(item))
				}
				out[key] = arr
			}
		}
		_, existing := findEntityByID(asSlice(state["addresses"]), id)
		patch = buildPatch(out, existing)
		entityID = id
	case "address_merge":
		fromID := textOf(data["fromId"])
		toID := textOf(data["toId"])
		if fromID == "" || toID == "" || fromID == toID {
			return errors.New("нужны два разных адреса")
		}
		out := cloneMap(data)
		if intOf(out["updatedAt"]) == 0 {
			out["updatedAt"] = now
		}
		patch = out
		entityID = fromID + "->" + toID
	case "district", "pump":
		prefix := "d"
		collection := "districts"
		if entity == "pump" {
			prefix = "p"
			collection = "pumps"
		}
		out := cloneMap(data)
		delete(out, "history")
		id := strings.TrimSpace(textOf(out["id"]))
		if id == "" {
			id = newLocalID(prefix)
			out["id"] = id
		}
		if transformed, ok := out["name"]; ok {
			out["name"] = strings.TrimSpace(textOf(transformed))
		}
		if intOf(out["updatedAt"]) == 0 {
			out["updatedAt"] = now
		}
		if strings.TrimSpace(textOf(out["name"])) == "" {
			if _, existing := findEntityByID(asSlice(state[collection]), id); existing == nil {
				return errors.New("пустое название")
			}
		}
		_, existing := findEntityByID(asSlice(state[collection]), id)
		patch = buildPatch(out, existing)
		entityID = id
	case "setting":
		key := strings.TrimSpace(textOf(data["key"]))
		if key == "" {
			return errors.New("пустой ключ")
		}
		if (key == "deposit" || key == "pump_price") && !hasRole(me, "admin") {
			return errors.New("только администратор")
		}
		value := textOf(data["value"])
		patch = map[string]any{"key": key, "value": value}
		entityID = key
	case "expense":
		out := cloneMap(data)
		id := strings.TrimSpace(textOf(out["id"]))
		if id == "" {
			id = newLocalID("e")
			out["id"] = id
		}
		_, existing := findEntityByID(asSlice(state["expenses"]), id)
		if strings.TrimSpace(textOf(out["userId"])) == "" {
			if existing != nil {
				out["userId"] = textOf(existing["userId"])
			} else {
				out["userId"] = textOf(me["id"])
			}
		}
		if strings.TrimSpace(textOf(out["date"])) == "" && existing == nil {
			out["date"] = businessToday(state)
		}
		if intOf(out["createdAt"]) == 0 && existing == nil {
			out["createdAt"] = now
		}
		if intOf(out["updatedAt"]) == 0 {
			out["updatedAt"] = now
		}
		patch = buildPatch(out, existing, "userId")
		entityID = id
	case "deduction":
		out := cloneMap(data)
		id := strings.TrimSpace(textOf(out["id"]))
		if id == "" {
			id = newLocalID("ded")
			out["id"] = id
		}
		_, existing := findEntityByID(asSlice(state["deductions"]), id)
		if strings.TrimSpace(textOf(out["userId"])) == "" && existing != nil {
			out["userId"] = textOf(existing["userId"])
		}
		if strings.TrimSpace(textOf(out["date"])) == "" && existing == nil {
			out["date"] = businessToday(state)
		}
		if intOf(out["createdAt"]) == 0 && existing == nil {
			out["createdAt"] = now
		}
		if intOf(out["updatedAt"]) == 0 {
			out["updatedAt"] = now
		}
		patch = buildPatch(out, existing, "userId")
		entityID = id
	case "shift":
		out := cloneMap(data)
		userID := strings.TrimSpace(textOf(out["userId"]))
		if userID == "" {
			userID = textOf(me["id"])
			out["userId"] = userID
		}
		date := strings.TrimSpace(textOf(out["date"]))
		if date == "" {
			date = businessToday(state)
			out["date"] = date
		}
		if intOf(out["updatedAt"]) == 0 {
			out["updatedAt"] = now
		}
		_, existing := findShift(asSlice(state["shifts"]), userID, date)
		patch = buildPatch(out, existing, "userId", "date")
		entityID = userID + "|" + date
	default:
		return errors.New("неизвестная сущность: " + entity)
	}

	patchJSON, err := json.Marshal(patch)
	if err != nil {
		return err
	}
	opID := newLocalID("op")
	_, err = s.db.Exec(
		`INSERT INTO outbox_ops(op_id, entity, entity_id, data, hlc, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)`,
		opID, entity, entityID, string(patchJSON), now, now,
	)
	if err != nil {
		return err
	}
	s.lastErr = ""
	return nil
}

func (s *Service) handleSyncErrorLocked(err error) {
	msg := dbErrMessage(err)
	s.lastErr = "ошибка синхронизации: " + msg
	if strings.Contains(msg, "требуется авторизация") {
		s.cfg.Token = ""
		s.saveConfigLocked()
		s.lastErr = "доступ отозван или устарел, войдите заново"
	}
}

// syncJournalLocked отправляет очередь операций и забирает новые операции
// журнала с сервера, применяя их к локальному снимку.
func (s *Service) syncJournalLocked() bool {
	if s.cfg.Token == "" {
		s.lastErr = "нет доступа"
		return false
	}
	// Автосоздание черновиков заказов из входящих звонков Android.
	s.autoOrdersFromCallsLocked()

	// 1. Отправляем очередь.
	pending, err := s.loadOutboxOpsLocked()
	if err != nil {
		s.lastErr = err.Error()
		return false
	}
	var bridgeRows []outboxRow
	rejectedMsg := ""
	if len(pending) > 0 {
		payload := make([]map[string]any, 0, len(pending))
		for _, r := range pending {
			payload = append(payload, map[string]any{
				"opId":   r.OpID,
				"entity": r.Entity,
				"data":   json.RawMessage(r.Data),
				"hlc":    r.HLC,
				"at":     r.CreatedAt,
			})
		}
		body, _ := json.Marshal(payload)
		raw, err := s.pgCallLocked(`SELECT api.sync_push($1, $2::jsonb)`, s.cfg.Token, string(body))
		if err != nil {
			s.handleSyncErrorLocked(err)
			return false
		}
		var res syncPushResponse
		if err := json.Unmarshal(raw, &res); err != nil {
			s.lastErr = "ошибка синхронизации: " + err.Error()
			return false
		}
		if !res.Ok {
			s.lastErr = "ошибка синхронизации: " + res.Error
			return false
		}
		accepted := map[string]bool{}
		for _, r := range res.Results {
			accepted[r.OpID] = true
		}
		rejected := map[string]string{}
		for _, r := range res.Rejected {
			rejected[r.OpID] = r.Error
			if rejectedMsg == "" {
				rejectedMsg = r.OpID + ": " + r.Error
			}
		}
		tx, txErr := s.db.Begin()
		if txErr == nil {
			for _, r := range pending {
				if accepted[r.OpID] || rejected[r.OpID] != "" {
					_, _ = tx.Exec(`DELETE FROM outbox_ops WHERE op_id = ?1`, r.OpID)
				}
			}
			_ = tx.Commit()
		}
		for _, r := range pending {
			if accepted[r.OpID] {
				bridgeRows = append(bridgeRows, outboxRow{Entity: r.Entity, Data: r.Data})
			}
		}
		if rejectedMsg != "" && s.cfg.Token != "" {
			s.lastErr = "операция отклонена сервером: " + rejectedMsg
		}
	}

	// 2. Забираем операции журнала (и снимок при необходимости).
	applied := s.kvInt64("appliedSeq")
	var state map[string]any
	if len(s.snapshot) > 0 {
		state = decodeJSONMap(s.snapshot)
	}
	if state == nil {
		state = emptyState()
	}
	bootstrap := len(s.snapshot) == 0
	var (
		lastMe     json.RawMessage
		lastUsers  json.RawMessage
		lastServer int64
		lastSeq    int64
		snapshotAt int64
	)
	for {
		raw, err := s.pgCallLocked(`SELECT api.sync_pull($1, $2, $3, $4)`, s.cfg.Token, applied, bootstrap, 500)
		if err != nil {
			s.handleSyncErrorLocked(err)
			return false
		}
		var res syncPullResponse
		if err := json.Unmarshal(raw, &res); err != nil {
			s.lastErr = "ошибка синхронизации: " + err.Error()
			return false
		}
		if !res.Ok {
			s.lastErr = "ошибка синхронизации: " + res.Error
			return false
		}
		lastMe = res.Me
		lastUsers = res.Users
		lastServer = res.ServerTime
		lastSeq = res.Seq
		snapshotAt = res.SnapshotAt
		if res.Snapshot != nil && len(res.Snapshot.Data) > 0 {
			snapState := decodeJSONMap(res.Snapshot.Data)
			if snapState == nil {
				snapState = emptyState()
			}
			state = snapState
			applied = res.Snapshot.Seq
			bootstrap = false
		} else if bootstrap {
			bootstrap = false
		}
		for _, op := range res.Ops {
			if err := applyOpToState(state, op, s.db); err != nil {
				s.lastErr = "ошибка операции " + op.OpID + ": " + err.Error()
				continue
			}
			applied = op.Seq
		}
		if len(res.Ops) < 500 {
			break
		}
		bootstrap = false
	}

	// 3. Актуальные пользователи и «я» — из сервера доступа.
	if len(lastMe) > 0 {
		if me := decodeJSONMap(lastMe); me != nil {
			state["me"] = me
		}
	}
	if len(lastUsers) > 0 {
		var users []any
		if json.Unmarshal(lastUsers, &users) == nil {
			state["users"] = users
		}
	}
	if lastServer > 0 {
		state["serverTime"] = lastServer
	}
	state["rev"] = applied
	b, err := json.Marshal(state)
	if err != nil {
		s.lastErr = "ошибка сохранения состояния: " + err.Error()
		return false
	}
	oldSnapshot := s.snapshot
	s.snapshot = b
	_ = s.kvSet("snapshot", string(s.snapshot))
	s.setKVInt64("appliedSeq", applied)
	// Первый синк после входа: зафиксировать начало отсчёта звонков, чтобы
	// не создавать заказы из старой истории звонков.
	if raw, _ := s.kvGet("autoCallLastID"); strings.TrimSpace(raw) == "" {
		s.autoOrdersFromCallsLocked()
	}
	s.setKVInt64("lastSync", lastSeq)
	s.lastSync = nowMS()
	_ = s.kvSet("lastSync", strconv.FormatInt(s.lastSync, 10))

	// 4. Суточный снимок: собирает полное Windows-устройство админа/диспетчера.
	me := asMap(s.snapshotMeMap())
	if isDispatcherUser(me) && runtime.GOOS != "android" {
		putAt := s.kvInt64("snapshotPutAt")
		effective := snapshotAt
		if putAt > effective {
			effective = putAt
		}
		if effective == 0 || nowMS()-effective >= 24*60*60*1000 {
			raw, err := s.pgCallLocked(`SELECT api.sync_snapshot_put($1, $2, $3::jsonb)`, s.cfg.Token, applied, string(s.snapshot))
			if err == nil && len(raw) > 0 {
				s.setKVInt64("snapshotPutAt", nowMS())
			}
		}
	}

	if rejectedMsg != "" {
		s.lastErr = "операция отклонена сервером: " + rejectedMsg
	} else {
		s.lastErr = ""
	}
	s.notifySnapshotChanges(oldSnapshot, s.snapshot)
	orderBridgeAfterSync(append(json.RawMessage(nil), s.snapshot...), bridgeRows)
	s.syncCallsLocked()
	s.syncSharedCallsLocked(false)
	s.refreshNativeWidgets()
	return true
}

func (s *Service) snapshotMeMap() map[string]any {
	if len(s.snapshot) == 0 {
		return nil
	}
	state := decodeJSONMap(s.snapshot)
	if state == nil {
		return nil
	}
	return asMap(state["me"])
}

// ---------- вход и управление сотрудниками ----------

func (s *Service) loginLocked(login, password string) string {
	raw, err := s.pgCallLocked(`SELECT api.auth_login($1, $2)`, login, password)
	if err != nil {
		return errJSON(dbErrMessage(err))
	}
	var res struct {
		Ok    bool            `json:"ok"`
		Token string          `json:"token"`
		Error string          `json:"error"`
		User  json.RawMessage `json:"user"`
	}
	if err := json.Unmarshal(raw, &res); err != nil {
		return errJSON("некорректный ответ сервера")
	}
	if !res.Ok || res.Token == "" {
		if res.Error != "" {
			return errJSON(res.Error)
		}
		return errJSON("не удалось войти")
	}
	s.setTokenLocked(res.Token)
	_ = res.User
	s.lastErr = ""
	s.syncJournalLocked()
	out, _ := json.Marshal(map[string]any{
		"ok":    true,
		"state": json.RawMessage(s.stateJSONLocked()),
	})
	return string(out)
}

func (s *Service) mutateUserLocked(entity string, data map[string]any) {
	if s.cfg.Token == "" {
		s.lastErr = "нет доступа"
		return
	}
	body, _ := json.Marshal(data)
	var sqlText string
	var args []any
	if entity == "user_create" {
		sqlText = `SELECT api.auth_create_user($1, $2::jsonb)`
		args = []any{s.cfg.Token, string(body)}
	} else {
		id := textOf(data["id"])
		if id == "" {
			s.lastErr = "не указан сотрудник"
			return
		}
		if boolOf(data["resetSession"]) {
			raw, err := s.pgCallLocked(`SELECT api.auth_reset_access($1, $2)`, s.cfg.Token, id)
			if err != nil {
				s.lastErr = dbErrMessage(err)
				return
			}
			var res struct {
				Ok    bool   `json:"ok"`
				Error string `json:"error"`
			}
			if json.Unmarshal(raw, &res) != nil || !res.Ok {
				s.lastErr = res.Error
				return
			}
			s.lastErr = ""
			return
		}
		sqlText = `SELECT api.auth_update_user($1, $2, $3::jsonb)`
		args = []any{s.cfg.Token, id, string(body)}
	}
	raw, err := s.pgCallLocked(sqlText, args...)
	if err != nil {
		s.lastErr = dbErrMessage(err)
		return
	}
	var res struct {
		Ok    bool            `json:"ok"`
		User  json.RawMessage `json:"user"`
		Error string          `json:"error"`
	}
	if err := json.Unmarshal(raw, &res); err != nil || !res.Ok {
		if res.Error != "" {
			s.lastErr = res.Error
		} else {
			s.lastErr = "не удалось сохранить сотрудника"
		}
		return
	}
	s.lastErr = ""
	if len(res.User) == 0 || len(s.snapshot) == 0 {
		return
	}
	user := decodeJSONMap(res.User)
	if user == nil {
		return
	}
	state := decodeJSONMap(s.snapshot)
	if state == nil {
		return
	}
	users := ensureSlice(state, "users")
	uid := textOf(user["id"])
	idx, existing := findEntityByID(users, uid)
	if boolOf(user["deleted"]) {
		if existing != nil {
			merged := cloneMap(existing)
			for k, v := range user {
				merged[k] = v
			}
			users[idx] = merged
		}
	} else if existing == nil {
		users = append(users, user)
	} else {
		users[idx] = user
	}
	state["users"] = users
	if textOf(asMap(state["me"])["id"]) == uid {
		state["me"] = user
	}
	if b, err := json.Marshal(state); err == nil {
		s.snapshot = b
		_ = s.kvSet("snapshot", string(s.snapshot))
	}
}

// resetLocalBusinessLocked очищает локальные рабочие данные при смене
// пользователя/выходе (очередь и снимок).
func (s *Service) resetLocalBusinessLocked() {
	s.snapshot = nil
	s.history = ""
	_, _ = s.db.Exec(`DELETE FROM kv WHERE key IN ('snapshot', 'history', 'appliedSeq', 'rev')`)
	_, _ = s.db.Exec(`DELETE FROM outbox_ops`)
	_, _ = s.db.Exec(`DELETE FROM local_audit`)
	_, _ = s.db.Exec(`DELETE FROM call_drafts`)
	s.setKVInt64("callDraftsRev", s.callDraftsRevLocked()+1)
}

// RefreshHistoryLocal собирает историю доставленных заказов из локального
// снимка (раньше приходила из облака отдельным запросом).
func (s *Service) refreshHistoryLocalLocked() string {
	if s.cfg.Token == "" {
		return errJSON("нет доступа")
	}
	state := decodeJSONMap(s.snapshot)
	orders := make([]any, 0)
	if state != nil {
		for _, raw := range asSlice(state["orders"]) {
			o := asMap(raw)
			if o == nil || boolOf(o["deleted"]) || textOf(o["status"]) != "delivered" {
				continue
			}
			orders = append(orders, o)
		}
	}
	sort.SliceStable(orders, func(i, j int) bool {
		a, b := asMap(orders[i]), asMap(orders[j])
		da, db := textOf(a["deliveryDate"]), textOf(b["deliveryDate"])
		if da != db {
			return da < db
		}
		return intOf(a["createdAt"]) < intOf(b["createdAt"])
	})
	res := map[string]any{"ok": true, "orders": orders}
	b, _ := json.Marshal(res)
	s.history = string(b)
	_ = s.kvSet("history", s.history)
	return s.history
}

func (s *Service) auditLogLocalLocked() string {
	rows, err := s.db.Query(`SELECT at, user_name, entity, entity_id, action, details FROM local_audit ORDER BY id DESC LIMIT 300`)
	if err != nil {
		return `{"ok":false,"audit":[]}`
	}
	defer rows.Close()
	list := make([]any, 0)
	for rows.Next() {
		var at int64
		var userName, entity, entityID, action, details string
		if err := rows.Scan(&at, &userName, &entity, &entityID, &action, &details); err != nil {
			continue
		}
		list = append(list, map[string]any{
			"at":       at,
			"userName": userName,
			"entity":   entity,
			"entityId": entityID,
			"action":   action,
			"details":  details,
		})
	}
	b, _ := json.Marshal(map[string]any{"ok": true, "audit": list})
	return string(b)
}
