package main

import (
	"database/sql"
	"encoding/json"
	"errors"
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

// callDraftRow — черновик заказа из звонка. Хранится только на устройстве,
// где приняли звонок, и попадает в общий список после ручной отправки.
type callDraftRow struct {
	ID        string
	CallID    int64
	Data      map[string]any
	CreatedAt int64
	UpdatedAt int64
	Edited    bool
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

// callRecordResolved: пропущенный звонок становится черновиком только после
// перезвона клиенту (>= 10 с) или ручной отметки «Заказ принят».
func callRecordResolved(c callRecordRow) bool {
	if strings.TrimSpace(c.Type) == "missed" {
		return c.Processed || c.ResolvedAt > 0
	}
	return strings.TrimSpace(c.Type) != ""
}

func readCallRecords(dataDir string) []callRecordRow {
	path := filepath.Join(dataDir, "call_records.db")
	if _, err := os.Stat(path); err != nil {
		return nil
	}
	cdb, err := sql.Open("sqlite3", path)
	if err != nil {
		return nil
	}
	defer cdb.Close()
	cdb.SetMaxOpenConns(1)
	selectSQL := `SELECT id, COALESCE(phone,''), COALESCE(name,''), COALESCE(type,''), COALESCE(incoming_at,0), COALESCE(processed,0), 0 FROM call_records ORDER BY id`
	if callsTableHasColumn(cdb, "resolved_at") {
		selectSQL = `SELECT id, COALESCE(phone,''), COALESCE(name,''), COALESCE(type,''), COALESCE(incoming_at,0), COALESCE(processed,0), COALESCE(resolved_at,0) FROM call_records ORDER BY id`
	}
	rows, err := cdb.Query(selectSQL)
	if err != nil {
		return nil
	}
	defer rows.Close()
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
	return calls
}

// autoOrdersFromCallsLocked создаёт черновики заказов из новых входящих
// звонков Android (call_records.db). Черновик остаётся на этом устройстве
// (call_drafts), пока диспетчер не отправит его в общий список.
// Первый вызов только запоминает текущий максимум id, чтобы не поднимать
// старую историю звонков.
func (s *Service) autoOrdersFromCallsLocked() {
	if s.cfg.Token == "" || len(s.snapshot) == 0 {
		return
	}
	calls := readCallRecords(s.dataDir)
	if len(calls) == 0 {
		return
	}
	maxID := calls[len(calls)-1].ID
	rawLast, _ := s.kvGet("autoCallLastID")
	if strings.TrimSpace(rawLast) == "" {
		s.setKVInt64("autoCallLastID", maxID)
		return
	}
	lastID, _ := strconv.ParseInt(strings.TrimSpace(rawLast), 10, 64)
	state := s.currentStateLocked()
	me := asMap(state["me"])
	if me == nil || !isDispatcherUser(me) {
		// Заказы из звонков ведёт только диспетчер/админ; история звонков
		// за время без этой роли не поднимается.
		if lastID < maxID {
			s.setKVInt64("autoCallLastID", maxID)
		}
		return
	}
	s.refreshDraftLabelsLocked(&state, me, calls)
	if lastID >= maxID {
		return
	}
	oldest := nowMS() - 7*24*60*60*1000
	for _, c := range calls {
		if c.ID <= lastID || s.callDoneLocked(c.ID) {
			continue
		}
		if !callRecordResolved(c) {
			// Пропущенный звонок ждёт перезвона или отметки «Заказ принят».
			continue
		}
		// Атомарно забираем звонок в обработку: второй экземпляр сервиса
		// (фоновый синк WorkManager) не должен создать дубль.
		res, err := s.db.Exec(`INSERT OR IGNORE INTO auto_call_done(call_id) VALUES (?1)`, c.ID)
		if err != nil {
			continue
		}
		if n, _ := res.RowsAffected(); n == 0 {
			continue
		}
		phone := strings.TrimSpace(c.Phone)
		if phone == "" || c.IncomingAt < oldest {
			continue
		}
		callAt := c.IncomingAt
		if callAt <= 0 {
			callAt = nowMS()
		}
		callDay := time.UnixMilli(callAt).In(time.FixedZone("MSK", 3*3600)).Format("2006-01-02")
		if callExcludedBySettings(state, phone, callAt) {
			continue
		}
		day := normalizeDeliveryDate(callDay, state)
		// Повторный звонок не создаёт второй черновик, пока на этот день уже
		// есть неотправленный черновик или активный заказ с тем же телефоном.
		if s.callDraftExistsLocked(phone, day) || activeOrderForPhoneDay(state, phone, day) {
			continue
		}
		data, err := buildCallOrderData(state, me, phone, c.Name, day, callAt, nowMS())
		if err != nil {
			continue
		}
		s.insertCallDraftLocked(data, c.ID)
		state = s.currentStateLocked()
	}
}

func (s *Service) callDoneLocked(callID int64) bool {
	var one int
	return s.db.QueryRow(`SELECT 1 FROM auto_call_done WHERE call_id = ?1`, callID).Scan(&one) == nil
}

func (s *Service) callDraftExistsLocked(phone, day string) bool {
	var one int
	return s.db.QueryRow(`SELECT 1 FROM call_drafts WHERE phone = ?1 AND day = ?2 LIMIT 1`, phone, day).Scan(&one) == nil
}

// activeOrderForPhoneDay — есть ли уже активный заказ с этим телефоном на день
// доставки (например, отправленный раньше черновик).
func activeOrderForPhoneDay(state map[string]any, phone, day string) bool {
	pk := phoneMatchKey(phone)
	if pk == "" {
		return false
	}
	for _, raw := range asSlice(state["orders"]) {
		o := asMap(raw)
		if o == nil || boolOf(o["deleted"]) {
			continue
		}
		switch textOf(o["status"]) {
		case "delivered", "cancelled":
			continue
		}
		if textOf(o["deliveryDate"]) == day && phoneMatchKey(textOf(o["phone"])) == pk {
			return true
		}
	}
	return false
}

func (s *Service) callDraftsRevLocked() int64 {
	return s.kvInt64Locked("callDraftsRev")
}

func (s *Service) bumpCallDraftsRevLocked() {
	s.setKVInt64("callDraftsRev", s.callDraftsRevLocked()+1)
}

// callDraftsLocked — черновики для интерфейса, свежие сверху.
func (s *Service) callDraftsLocked() []json.RawMessage {
	out := make([]json.RawMessage, 0)
	rows, err := s.db.Query(`SELECT data FROM call_drafts ORDER BY created_at DESC, id DESC`)
	if err != nil {
		return out
	}
	defer rows.Close()
	for rows.Next() {
		var raw string
		if rows.Scan(&raw) == nil && json.Valid([]byte(raw)) {
			out = append(out, json.RawMessage(raw))
		}
	}
	return out
}

func (s *Service) loadCallDraftRowsLocked() []callDraftRow {
	var out []callDraftRow
	rows, err := s.db.Query(`SELECT id, call_id, data, created_at, updated_at, edited FROM call_drafts ORDER BY created_at DESC, id DESC`)
	if err != nil {
		return nil
	}
	defer rows.Close()
	for rows.Next() {
		var d callDraftRow
		var raw string
		var edited int
		if rows.Scan(&d.ID, &d.CallID, &raw, &d.CreatedAt, &d.UpdatedAt, &edited) != nil {
			continue
		}
		d.Data = decodeJSONMap([]byte(raw))
		if d.Data == nil {
			continue
		}
		d.Edited = edited != 0
		out = append(out, d)
	}
	return out
}

func (s *Service) insertCallDraftLocked(data map[string]any, callID int64) bool {
	id := strings.TrimSpace(textOf(data["id"]))
	if id == "" {
		return false
	}
	now := nowMS()
	data["createdAt"] = now
	data["updatedAt"] = now
	b, err := json.Marshal(data)
	if err != nil {
		return false
	}
	res, err := s.db.Exec(
		`INSERT OR IGNORE INTO call_drafts(id, call_id, phone, day, data, created_at, updated_at, edited) VALUES (?1,?2,?3,?4,?5,?6,?6,0)`,
		id, callID, strings.TrimSpace(textOf(data["phone"])), strings.TrimSpace(textOf(data["deliveryDate"])), string(b), now,
	)
	if err != nil {
		return false
	}
	n, _ := res.RowsAffected()
	if n > 0 {
		s.bumpCallDraftsRevLocked()
	}
	return n > 0
}

func (s *Service) saveCallDraftDataLocked(id string, data map[string]any, edited bool) bool {
	b, err := json.Marshal(data)
	if err != nil {
		return false
	}
	_, err = s.db.Exec(`UPDATE call_drafts SET data = ?1, updated_at = ?2, edited = ?3 WHERE id = ?4`, string(b), nowMS(), edited, id)
	if err != nil {
		return false
	}
	s.bumpCallDraftsRevLocked()
	return true
}

// refreshDraftLabelsLocked подтягивает подпись контакта к черновикам, которые
// диспетчер ещё не редактировал: если номер подписали в телефонной книге
// позже звонка, черновик получает адрес и данные прошлого заказа.
func (s *Service) refreshDraftLabelsLocked(state *map[string]any, me map[string]any, calls []callRecordRow) {
	drafts := s.loadCallDraftRowsLocked()
	callByID := make(map[int64]callRecordRow, len(calls))
	for _, c := range calls {
		callByID[c.ID] = c
	}
	for _, d := range drafts {
		if d.CallID <= 0 || d.Edited {
			continue
		}
		c, ok := callByID[d.CallID]
		if !ok || strings.TrimSpace(c.Name) == "" {
			continue
		}
		day := textOf(d.Data["deliveryDate"])
		prepared, err := buildCallOrderData(*state, me, strings.TrimSpace(c.Phone), c.Name, day, c.IncomingAt, d.CreatedAt)
		if err != nil {
			continue
		}
		prepared["id"] = d.ID
		prepared["createdAt"] = d.CreatedAt
		prepared["updatedAt"] = d.CreatedAt
		prepared["deliveryDate"] = day
		changed := false
		for k, v := range prepared {
			if k == "id" || k == "createdAt" || k == "updatedAt" {
				continue
			}
			if !jsonEqual(d.Data[k], v) {
				changed = true
				break
			}
		}
		if !changed {
			continue
		}
		if s.saveCallDraftDataLocked(d.ID, prepared, false) {
			*state = s.currentStateLocked()
		}
	}
}

func (s *Service) callDraftDataLocked(id string) (map[string]any, error) {
	var raw string
	if err := s.db.QueryRow(`SELECT data FROM call_drafts WHERE id = ?1`, id).Scan(&raw); err != nil {
		return nil, errors.New("черновик не найден")
	}
	data := decodeJSONMap([]byte(raw))
	if data == nil {
		return nil, errors.New("черновик не найден")
	}
	return data, nil
}

// sendCallDraftLocked превращает черновик в обычный заказ: операция уходит в
// очередь и синхронизируется всем диспетчерам.
func (s *Service) sendCallDraftLocked(id string) error {
	id = strings.TrimSpace(id)
	data, err := s.callDraftDataLocked(id)
	if err != nil {
		return err
	}
	state := s.currentStateLocked()
	me := asMap(state["me"])
	now := nowMS()
	today := normalizeDeliveryDate(businessToday(state), state)
	// Черновик отправлен позже своего дня — заказ уходит на ближайший рабочий.
	if d := strings.TrimSpace(textOf(data["deliveryDate"])); d == "" || d < today {
		data["deliveryDate"] = today
	}
	if strings.TrimSpace(textOf(data["addressText"])) == "" {
		return errors.New("укажите адрес")
	}
	data["status"] = "new"
	if strings.TrimSpace(textOf(data["courierId"])) != "" {
		data["status"] = "assigned"
	}
	data["routeSeq"] = int64(0)
	data["deleted"] = false
	data["createdBy"] = textOf(me["id"])
	data["createdAt"] = now
	data["updatedAt"] = now
	delete(data, "copyOf")
	if err := s.enqueueMutationLocked("order", data); err != nil {
		return err
	}
	if _, err := s.db.Exec(`DELETE FROM call_drafts WHERE id = ?1`, id); err == nil {
		s.bumpCallDraftsRevLocked()
	}
	return nil
}

func (s *Service) callDraftIDsLocked() []string {
	ids := make([]string, 0)
	rows, err := s.db.Query(`SELECT id FROM call_drafts ORDER BY created_at ASC, id ASC`)
	if err != nil {
		return ids
	}
	defer rows.Close()
	for rows.Next() {
		var id string
		if rows.Scan(&id) == nil {
			ids = append(ids, id)
		}
	}
	return ids
}

// SendCallDraft — отправить черновик в общий список.
func (s *Service) SendCallDraft(id string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	if err := s.sendCallDraftLocked(id); err != nil {
		s.lastErr = "черновик: " + err.Error()
	}
	if s.cfg.Token != "" {
		s.syncLocked()
	}
	return s.stateJSONLocked()
}

// SendAllCallDrafts — отправить в общий список все черновики; черновики с
// ошибкой (например, без адреса) остаются на экране.
func (s *Service) SendAllCallDrafts() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var lastErr error
	for _, id := range s.callDraftIDsLocked() {
		if err := s.sendCallDraftLocked(id); err != nil {
			lastErr = err
		}
	}
	if lastErr != nil {
		s.lastErr = "черновик: " + lastErr.Error()
	}
	if s.cfg.Token != "" {
		s.syncLocked()
	}
	return s.stateJSONLocked()
}

// UpdateCallDraft — сохранить изменённый черновик.
func (s *Service) UpdateCallDraft(dataJSON string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var data map[string]any
	if err := json.Unmarshal([]byte(dataJSON), &data); err != nil || data == nil {
		s.lastErr = "некорректные данные черновика"
		return s.stateJSONLocked()
	}
	id := strings.TrimSpace(textOf(data["id"]))
	cur, err := s.callDraftDataLocked(id)
	if err != nil {
		s.lastErr = "черновик: " + err.Error()
		return s.stateJSONLocked()
	}
	merged := cloneMap(cur)
	for k, v := range data {
		merged[k] = v
	}
	merged["id"] = id
	merged["status"] = "new"
	merged["deleted"] = false
	merged["createdAt"] = cur["createdAt"]
	merged["updatedAt"] = nowMS()
	if !s.saveCallDraftDataLocked(id, merged, true) {
		s.lastErr = "черновик: не удалось сохранить"
	}
	return s.stateJSONLocked()
}

// CopyCallDraft — копия черновика с тем же телефоном (заказ на другой адрес).
func (s *Service) CopyCallDraft(id string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	srcID := strings.TrimSpace(id)
	src, err := s.callDraftDataLocked(srcID)
	if err != nil {
		s.lastErr = "черновик: " + err.Error()
		return s.stateJSONLocked()
	}
	now := nowMS()
	dst := cloneMap(src)
	dst["id"] = newLocalID("o")
	dst["createdAt"] = now
	dst["updatedAt"] = now
	dst["copyOf"] = srcID
	dst["status"] = "new"
	dst["deleted"] = false
	dst["courierId"] = ""
	dst["routeSeq"] = int64(0)
	b, err := json.Marshal(dst)
	if err != nil {
		s.lastErr = "черновик: не удалось скопировать"
		return s.stateJSONLocked()
	}
	_, err = s.db.Exec(
		`INSERT INTO call_drafts(id, call_id, phone, day, data, created_at, updated_at, edited) VALUES (?1, 0, ?2, ?3, ?4, ?5, ?5, 0)`,
		textOf(dst["id"]), strings.TrimSpace(textOf(src["phone"])), strings.TrimSpace(textOf(src["deliveryDate"])), string(b), now,
	)
	if err != nil {
		s.lastErr = "черновик: не удалось скопировать"
		return s.stateJSONLocked()
	}
	s.bumpCallDraftsRevLocked()
	return s.stateJSONLocked()
}

// DeleteCallDraft — удалить черновик (заказ по нему не создаётся).
func (s *Service) DeleteCallDraft(id string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	res, err := s.db.Exec(`DELETE FROM call_drafts WHERE id = ?1`, strings.TrimSpace(id))
	if err == nil {
		if n, _ := res.RowsAffected(); n > 0 {
			s.bumpCallDraftsRevLocked()
		}
	}
	return s.stateJSONLocked()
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

func buildCallOrderData(state, me map[string]any, phone, contactName, day string, callAt, now int64) (map[string]any, error) {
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
		if o == nil || boolOf(o["deleted"]) {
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
