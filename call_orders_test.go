package main

import (
	"database/sql"
	"encoding/json"
	"path/filepath"
	"strconv"
	"testing"
	"time"
)

func openCallsTestDB(t *testing.T, path string) *sql.DB {
	t.Helper()
	db, err := sql.Open("sqlite3", path)
	if err != nil {
		t.Fatal(err)
	}
	_, err = db.Exec(`CREATE TABLE IF NOT EXISTS call_records (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		phone TEXT,
		name TEXT,
		type TEXT NOT NULL,
		incoming_at INTEGER NOT NULL,
		duration_sec INTEGER NOT NULL DEFAULT 0,
		processed INTEGER NOT NULL DEFAULT 0,
		call_log_id INTEGER,
		created_at INTEGER NOT NULL,
		resolved_at INTEGER NOT NULL DEFAULT 0
	)`)
	if err != nil {
		t.Fatal(err)
	}
	return db
}

func insertCallTest(t *testing.T, db *sql.DB, phone, name, typ string, incomingAt int64) int64 {
	t.Helper()
	resolvedAt := int64(0)
	if typ != "missed" {
		resolvedAt = incomingAt
	}
	res, err := db.Exec(
		`INSERT INTO call_records(phone, name, type, incoming_at, duration_sec, processed, created_at, resolved_at) VALUES (?,?,?,?,0,0,?,?)`,
		phone, name, typ, incomingAt, incomingAt, resolvedAt,
	)
	if err != nil {
		t.Fatal(err)
	}
	id, _ := res.LastInsertId()
	return id
}

// resolveCallTest имитирует ручную отметку «Заказ принят» (или успешный пере́звон).
func resolveCallTest(t *testing.T, db *sql.DB, id int64, at int64) {
	t.Helper()
	if _, err := db.Exec(
		`UPDATE call_records SET processed = 1, resolved_at = ? WHERE id = ?`,
		at, id,
	); err != nil {
		t.Fatal(err)
	}
}

func newDraftTestService(t *testing.T, mutate func(map[string]any)) (*Service, *sql.DB, int64, map[string]any) {
	t.Helper()
	dir := t.TempDir()
	svc, err := newService(dir, false)
	if err != nil {
		t.Fatal(err)
	}
	svc.cfg.Token = "test-token"
	t.Cleanup(func() { svc.Close() })

	state := emptyState()
	state["me"] = map[string]any{"id": "u-disp", "name": "Максим", "roles": []any{"dispatcher", "admin"}}
	state["settings"] = map[string]any{
		"tariffs": `[{"min":1,"max":1,"price":300},{"min":2,"max":2,"price":275},{"min":3,"max":0,"price":250}]`,
	}
	state["districts"] = []any{
		map[string]any{"id": "d1", "name": "Широкий"},
		map[string]any{"id": "d2", "name": "Центр"},
	}
	state["addresses"] = []any{
		map[string]any{
			"id": "a1", "canonical": "Козыря 23-33", "districtId": "d1",
			"phones": []any{"+79490000001"}, "aliases": []any{},
		},
		map[string]any{
			"id": "a2", "canonical": "Пушкина 28-39", "districtId": "d2",
			"phones": []any{}, "aliases": []any{},
		},
	}
	state["orders"] = []any{
		map[string]any{
			"id": "old-1", "addressId": "a1", "addressText": "Козыря 23-33", "district": "Широкий",
			"phone": "+79490000001", "payment": "cashless", "paymentDetails": "карта",
			"kind": "water", "bottles": 2, "pumpId": "", "pumpQty": 0, "priceTotal": 550,
			"pricePerBottle": nil, "isOrg": false, "note": "после 16", "deposit": 0, "depositBottles": 0,
			"courierId": "u-courier", "status": "delivered", "createdAt": 100, "updatedAt": 200,
		},
		map[string]any{
			"id": "old-2", "addressId": "a2", "addressText": "Пушкина 28-39", "district": "Центр",
			"phone": "+79495550000", "payment": "cash", "paymentDetails": "", "kind": "water",
			"bottles": 4, "pumpId": "", "pumpQty": 0, "priceTotal": 1000, "pricePerBottle": nil,
			"isOrg": false, "note": "безнал", "deposit": 0, "depositBottles": 0,
			"courierId": "u-courier", "status": "delivered", "createdAt": 100, "updatedAt": 200,
		},
	}
	if mutate != nil {
		mutate(state)
	}
	raw, _ := json.Marshal(state)
	svc.snapshot = raw

	callsDB := openCallsTestDB(t, filepath.Join(dir, "call_records.db"))
	t.Cleanup(func() { callsDB.Close() })

	msk := time.FixedZone("MSK", 3*3600)
	now := time.Now().In(msk)
	callAt := time.Date(now.Year(), now.Month(), now.Day(), 10, 0, 0, 0, msk).UnixMilli()

	// Baseline: история до первого запуска не поднимается.
	insertCallTest(t, callsDB, "+79490000000", "", "missed", callAt-3600_000)
	svc.autoOrdersFromCallsLocked()
	if got := svc.kvInt64("autoCallLastID"); got != 1 {
		t.Fatalf("baseline autoCallLastID = %d, want 1", got)
	}
	return svc, callsDB, callAt, svc.currentStateLocked()
}

func draftList(t *testing.T, svc *Service) []map[string]any {
	t.Helper()
	raw := svc.callDraftsLocked()
	out := make([]map[string]any, 0, len(raw))
	for _, item := range raw {
		m := decodeJSONMap(item)
		if m != nil {
			out = append(out, m)
		}
	}
	return out
}

func draftByPhone(t *testing.T, svc *Service, phone string) map[string]any {
	t.Helper()
	var found map[string]any
	for _, d := range draftList(t, svc) {
		if textOf(d["phone"]) == phone {
			if found == nil || intOf(d["createdAt"]) >= intOf(found["createdAt"]) {
				found = d
			}
		}
	}
	return found
}

func lastOutboxOrderData(t *testing.T, svc *Service) map[string]any {
	t.Helper()
	if n := svc.pendingCountLocked(); n == 0 {
		t.Fatal("outbox is empty")
	}
	var entity, data string
	if err := svc.db.QueryRow(`SELECT entity, data FROM outbox_ops WHERE local_id = (SELECT MAX(local_id) FROM outbox_ops)`).Scan(&entity, &data); err != nil {
		t.Fatal(err)
	}
	if entity != "order" {
		t.Fatalf("last op entity = %s", entity)
	}
	return decodeJSONMap([]byte(data))
}

func mskDay(ms int64) string {
	return time.UnixMilli(ms).In(time.FixedZone("MSK", 3*3600)).Format("2006-01-02")
}

func TestCallDraftsFromResolvedCalls(t *testing.T) {
	svc, callsDB, callAt, _ := newDraftTestService(t, nil)

	// Неразрешённый пропущенный — черновика нет.
	missedID := insertCallTest(t, callsDB, "+79490000001", "Козыря 23-33", "missed", callAt)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 0 {
		t.Fatalf("unresolved missed created drafts: %d", got)
	}

	// «Заказ принят» — черновик с данными прошлого заказа адреса/телефона.
	resolveCallTest(t, callsDB, missedID, callAt+30_000)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 1 {
		t.Fatalf("drafts = %d, want 1", got)
	}
	d := draftByPhone(t, svc, "+79490000001")
	if d == nil {
		t.Fatal("draft by phone not found")
	}
	if textOf(d["addressText"]) != "Козыря 23-33" || textOf(d["addressId"]) != "a1" {
		t.Fatalf("address not copied: %v", d)
	}
	if textOf(d["courierId"]) != "" || textOf(d["status"]) != "new" || d["callAuto"] != true {
		t.Fatalf("courier/status/callAuto wrong: %v", d)
	}
	if textOf(d["phone"]) != "+79490000001" {
		t.Fatalf("phone = %v", d["phone"])
	}
	if textOf(d["payment"]) != "cashless" || intOf(d["bottles"]) != 2 || intOf(d["priceTotal"]) != 550 || textOf(d["note"]) != "после 16" {
		t.Fatalf("previous order fields not copied: %v", d)
	}
	if textOf(d["createdBy"]) != "u-disp" {
		t.Fatalf("createdBy = %v", d["createdBy"])
	}
	state := svc.currentStateLocked()
	wantDate := normalizeDeliveryDate(mskDay(callAt), state)
	if textOf(d["deliveryDate"]) != wantDate {
		t.Fatalf("deliveryDate = %v, want %s", d["deliveryDate"], wantDate)
	}

	// Повторный отвеченный звонок с того же номера в тот же день — без второго черновика.
	insertCallTest(t, callsDB, "+79490000001", "Козыря 23-33", "answered", callAt+600_000)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 1 {
		t.Fatalf("repeat call created draft: drafts=%d", got)
	}

	// Номер не в адресах, но подпись контакта совпадает с адресом справочника.
	missedNewID := insertCallTest(t, callsDB, "+79491112233", "Пушкина 28-39", "missed", callAt+900_000)
	resolveCallTest(t, callsDB, missedNewID, callAt+930_000)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 2 {
		t.Fatalf("drafts = %d, want 2", got)
	}
	d2 := draftByPhone(t, svc, "+79491112233")
	if d2 == nil || textOf(d2["addressId"]) != "a2" || textOf(d2["addressText"]) != "Пушкина 28-39" || textOf(d2["district"]) != "Центр" {
		t.Fatalf("address by label not matched: %v", d2)
	}

	// Скрытый номер — черновика нет.
	hiddenID := insertCallTest(t, callsDB, "", "", "missed", callAt+1500_000)
	resolveCallTest(t, callsDB, hiddenID, callAt+1530_000)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 2 {
		t.Fatalf("hidden number created draft: drafts=%d", got)
	}
	if got := svc.kvInt64("autoCallLastID"); got != 1 {
		t.Fatalf("baseline autoCallLastID = %d, want 1", got)
	}
}

func TestCallDraftsSkipNonClients(t *testing.T) {
	svc, callsDB, callAt, _ := newDraftTestService(t, func(state map[string]any) {
		settings := asMap(state["settings"])
		settings["non_clients"] = `["79490000001"]`
	})

	// Постоянный «не клиент».
	id := insertCallTest(t, callsDB, "+79490000001", "Спам", "missed", callAt)
	resolveCallTest(t, callsDB, id, callAt+1000)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 0 {
		t.Fatalf("permanent non-client created draft: %d", got)
	}

	// Разовый «не клиент» для конкретного звонка.
	state2 := svc.currentStateLocked()
	settings := asMap(state2["settings"])
	settings["non_clients_once"] = `["` + phoneMatchKey("+79490000002") + `:` + strconv.FormatInt(callAt+1000, 10) + `"]`
	svc.snapshot, _ = json.Marshal(state2)
	id = insertCallTest(t, callsDB, "+79490000002", "", "missed", callAt+1000)
	resolveCallTest(t, callsDB, id, callAt+2000)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 0 {
		t.Fatalf("one-time non-client created draft: %d", got)
	}

	// Следующий звонок с того же номера — черновик.
	id = insertCallTest(t, callsDB, "+79490000002", "", "missed", callAt+60_000)
	resolveCallTest(t, callsDB, id, callAt+61_000)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 1 {
		t.Fatalf("next call must create draft: drafts=%d", got)
	}
	d := draftByPhone(t, svc, "+79490000002")
	if d == nil || textOf(d["addressText"]) != "+79490000002" || d["callAuto"] != true {
		t.Fatalf("unexpected draft: %v", d)
	}
}

func TestCallDraftLabelRefreshAndEdit(t *testing.T) {
	svc, callsDB, callAt, _ := newDraftTestService(t, nil)

	callID := insertCallTest(t, callsDB, "+79495556677", "", "missed", callAt)
	resolveCallTest(t, callsDB, callID, callAt+20_000)
	svc.autoOrdersFromCallsLocked()
	d := draftByPhone(t, svc, "+79495556677")
	if d == nil || textOf(d["addressId"]) != "" || textOf(d["addressText"]) != "+79495556677" {
		t.Fatalf("unlabeled draft wrong: %v", d)
	}
	orderID := textOf(d["id"])

	// Оператор подписал номер в контактах — черновик получает адрес и прошлый заказ.
	if _, err := callsDB.Exec(`UPDATE call_records SET name = ? WHERE id = ?`, "Пушкина 28-39", callID); err != nil {
		t.Fatal(err)
	}
	svc.autoOrdersFromCallsLocked()
	d = draftByPhone(t, svc, "+79495556677")
	if textOf(d["id"]) != orderID || textOf(d["addressId"]) != "a2" || textOf(d["addressText"]) != "Пушкина 28-39" || textOf(d["district"]) != "Центр" {
		t.Fatalf("label not matched to address: %v", d)
	}
	if intOf(d["bottles"]) != 4 || intOf(d["priceTotal"]) != 1000 || textOf(d["note"]) != "безнал" {
		t.Fatalf("previous order not copied: %v", d)
	}

	// Диспетчер изменил черновик — подпись контакта его больше не перезаписывает.
	d["note"] = "исправлено оператором"
	b, _ := json.Marshal(d)
	svc.UpdateCallDraft(string(b))
	if _, err := callsDB.Exec(`UPDATE call_records SET name = ? WHERE id = ?`, "Козыря 23-33", callID); err != nil {
		t.Fatal(err)
	}
	svc.autoOrdersFromCallsLocked()
	d = draftByPhone(t, svc, "+79495556677")
	if textOf(d["note"]) != "исправлено оператором" || textOf(d["addressId"]) != "a2" {
		t.Fatalf("edited draft overwritten: %v", d)
	}
}

func TestCallDraftCopyDeleteSend(t *testing.T) {
	svc, callsDB, callAt, state := newDraftTestService(t, nil)

	id := insertCallTest(t, callsDB, "+79160000001", "Новый адрес 15", "missed", callAt)
	resolveCallTest(t, callsDB, id, callAt+30_000)
	svc.autoOrdersFromCallsLocked()
	d := draftByPhone(t, svc, "+79160000001")
	if d == nil {
		t.Fatal("draft not found")
	}
	srcID := textOf(d["id"])

	// Копия: тот же телефон, новый id, поле copyOf.
	svc.CopyCallDraft(srcID)
	if got := len(draftList(t, svc)); got != 2 {
		t.Fatalf("after copy drafts = %d, want 2", got)
	}
	var copyDraft map[string]any
	for _, x := range draftList(t, svc) {
		if textOf(x["id"]) != srcID {
			copyDraft = x
		}
	}
	if copyDraft == nil || textOf(copyDraft["copyOf"]) != srcID || textOf(copyDraft["phone"]) != "+79160000001" || textOf(copyDraft["courierId"]) != "" {
		t.Fatalf("copy wrong: %v", copyDraft)
	}
	copyID := textOf(copyDraft["id"])

	// Удаление копии с подтверждением (подтверждение — в интерфейсе).
	svc.DeleteCallDraft(copyID)
	if got := len(draftList(t, svc)); got != 1 {
		t.Fatalf("after delete drafts = %d, want 1", got)
	}

	// Отправка: заказ уходит в очередь; дата из прошлого переносится на сегодняшний рабочий день.
	d = draftByPhone(t, svc, "+79160000001")
	d["deliveryDate"] = "2020-01-02"
	d["addressText"] = "Новый адрес 15"
	b, _ := json.Marshal(d)
	svc.UpdateCallDraft(string(b))
	svc.cfg.Token = "" // не ходить в сеть при проверке очереди
	svc.SendCallDraft(srcID)
	if got := len(draftList(t, svc)); got != 0 {
		t.Fatalf("draft not removed after send: %d", got)
	}
	order := lastOutboxOrderData(t, svc)
	if textOf(order["id"]) != srcID || textOf(order["status"]) != "new" || textOf(order["createdBy"]) != "u-disp" {
		t.Fatalf("sent order wrong: %v", order)
	}
	wantDate := normalizeDeliveryDate(businessToday(state), svc.currentStateLocked())
	if textOf(order["deliveryDate"]) != wantDate {
		t.Fatalf("sent deliveryDate = %v, want %s", order["deliveryDate"], wantDate)
	}

	// Пока заказ активен, повторный звонок с этого номера второй черновик не создаёт.
	repeat := insertCallTest(t, callsDB, "+79160000001", "Новый адрес 15", "missed", callAt+600_000)
	resolveCallTest(t, callsDB, repeat, callAt+630_000)
	svc.cfg.Token = "test-token"
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 0 {
		t.Fatalf("repeat call after send created draft: %d", got)
	}
}

func TestCallDraftSendAllKeepsInvalid(t *testing.T) {
	svc, callsDB, callAt, _ := newDraftTestService(t, nil)

	id1 := insertCallTest(t, callsDB, "+79161110001", "Первый адрес", "missed", callAt)
	id2 := insertCallTest(t, callsDB, "+79161110002", "Второй адрес", "missed", callAt+1000)
	resolveCallTest(t, callsDB, id1, callAt+30_000)
	resolveCallTest(t, callsDB, id2, callAt+31_000)
	svc.autoOrdersFromCallsLocked()
	if got := len(draftList(t, svc)); got != 2 {
		t.Fatalf("drafts = %d, want 2", got)
	}
	for _, d := range draftList(t, svc) {
		if textOf(d["phone"]) == "+79161110002" {
			d["addressText"] = ""
			b, _ := json.Marshal(d)
			svc.UpdateCallDraft(string(b))
		}
	}
	svc.cfg.Token = ""
	svc.SendAllCallDrafts()
	left := draftList(t, svc)
	if len(left) != 1 || textOf(left[0]["phone"]) != "+79161110002" {
		t.Fatalf("after SendAll drafts = %v", left)
	}
	if n := svc.pendingCountLocked(); n != 1 {
		t.Fatalf("outbox orders = %d, want 1", n)
	}
}
