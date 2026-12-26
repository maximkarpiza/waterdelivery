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

func TestAutoOrdersFromCalls(t *testing.T) {
	dir := t.TempDir()
	svc, err := newService(dir, false)
	if err != nil {
		t.Fatal(err)
	}
	defer svc.Close()
	svc.cfg.Token = "test-token"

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
	}
	raw, _ := json.Marshal(state)
	svc.snapshot = raw

	callsDB := openCallsTestDB(t, filepath.Join(dir, "call_records.db"))
	defer callsDB.Close()
	msk := time.FixedZone("MSK", 3*3600)
	callAt := time.Date(2026, 12, 26, 10, 0, 0, 0, msk).UnixMilli()

	// 1. Первый запуск: существующая история звонков только фиксирует baseline.
	insertCallTest(t, callsDB, "+79490000001", "Козыря 23-33", "missed", callAt-3600_000)
	svc.autoOrdersFromCallsLocked()
	if got := svc.kvInt64("autoCallLastID"); got != 1 {
		t.Fatalf("baseline lastID = %d, want 1", got)
	}
	if n := svc.pendingCountLocked(); n != 0 {
		t.Fatalf("no orders expected on baseline, got %d", n)
	}

	// 2. Новый пропущенный звонок: сначала только в журнале, без заказа.
	missedID := insertCallTest(t, callsDB, "+79490000001", "Козыря 23-33", "missed", callAt)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 0 {
		t.Fatalf("unresolved missed call must not create order, pending = %d", n)
	}
	// Оператор нажал «Заказ принят» — теперь создаётся черновик с прошлым заказом.
	resolveCallTest(t, callsDB, missedID, callAt+30_000)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 1 {
		t.Fatalf("pending = %d, want 1", n)
	}
	o := lastOutboxOrderData(t, svc)
	if textOf(o["addressText"]) != "Козыря 23-33" || textOf(o["addressId"]) != "a1" {
		t.Fatalf("address not copied: %v", o)
	}
	if textOf(o["courierId"]) != "" || textOf(o["status"]) != "new" {
		t.Fatalf("courier/status wrong: courier=%v status=%v", o["courierId"], o["status"])
	}
	if textOf(o["phone"]) != "+79490000001" {
		t.Fatalf("phone = %v", o["phone"])
	}
	if textOf(o["payment"]) != "cashless" || intOf(o["bottles"]) != 2 || intOf(o["priceTotal"]) != 550 || textOf(o["note"]) != "после 16" {
		t.Fatalf("previous order fields not copied: %v", o)
	}
	if textOf(o["deliveryDate"]) != "2026-12-26" || textOf(o["createdBy"]) != "u-disp" {
		t.Fatalf("date/author wrong: %v %v", o["deliveryDate"], o["createdBy"])
	}

	// 3. Повторный звонок с того же номера в тот же день — без второго черновика.
	insertCallTest(t, callsDB, "+79490000001", "Козыря 23-33", "answered", callAt+600_000)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 1 {
		t.Fatalf("duplicate call must not create second order, pending=%d", n)
	}

	// 4. Новый номер с подписью контакта: подпись становится адресом.
	missedNewID := insertCallTest(t, callsDB, "+79491112233", "Новый адрес 15", "missed", callAt+900_000)
	resolveCallTest(t, callsDB, missedNewID, callAt+930_000)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 2 {
		t.Fatalf("pending = %d, want 2", n)
	}
	o = lastOutboxOrderData(t, svc)
	if textOf(o["addressText"]) != "Новый адрес 15" || textOf(o["addressId"]) != "" || textOf(o["courierId"]) != "" {
		t.Fatalf("contact label not used: %v", o)
	}
	if intOf(o["bottles"]) != 1 || intOf(o["priceTotal"]) != 300 || textOf(o["payment"]) != "cash" {
		t.Fatalf("base defaults wrong: %v", o)
	}

	// 5. Номер не в адресах, но подпись контакта совпадает с адресом из справочника.
	insertCallTest(t, callsDB, "+79495556677", "Пушкина 28-39", "answered", callAt+1200_000)
	svc.autoOrdersFromCallsLocked()
	o = lastOutboxOrderData(t, svc)
	if textOf(o["addressId"]) != "a2" || textOf(o["addressText"]) != "Пушкина 28-39" || textOf(o["district"]) != "Центр" {
		t.Fatalf("address by label not matched: %v", o)
	}
	if textOf(o["phone"]) != "+79495556677" {
		t.Fatalf("call phone must be used: %v", o["phone"])
	}

	// 6. Скрытый номер — пропускаем.
	insertCallTest(t, callsDB, "", "", "missed", callAt+1500_000)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 3 {
		t.Fatalf("hidden number must be skipped, pending=%d", n)
	}
	if got := svc.kvInt64("autoCallLastID"); got != 1 {
		t.Fatalf("baseline autoCallLastID = %d, want 1", got)
	}
}

func lastOutboxOrderData(t *testing.T, svc *Service) map[string]any {
	t.Helper()
	ops, err := svc.loadOutboxOpsLocked()
	if err != nil || len(ops) == 0 {
		t.Fatalf("outbox empty: %v", err)
	}
	var entity string
	var data string
	if err := svc.db.QueryRow(`SELECT entity, data FROM outbox_ops WHERE local_id = (SELECT MAX(local_id) FROM outbox_ops)`).Scan(&entity, &data); err != nil {
		t.Fatal(err)
	}
	if entity != "order" {
		t.Fatalf("last op entity = %s", entity)
	}
	return decodeJSONMap([]byte(data))
}

func TestAutoOrderPicksUpContactLabelLater(t *testing.T) {
	dir := t.TempDir()
	svc, err := newService(dir, false)
	if err != nil {
		t.Fatal(err)
	}
	defer svc.Close()
	svc.cfg.Token = "test-token"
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
		map[string]any{"id": "a1", "canonical": "Козыря 23-33", "districtId": "d1", "phones": []any{}, "aliases": []any{}},
		map[string]any{"id": "a2", "canonical": "Пушкина 28-39", "districtId": "d2", "phones": []any{}, "aliases": []any{}},
	}
	state["orders"] = []any{
		map[string]any{
			"id": "old-2", "addressId": "a2", "addressText": "Пушкина 28-39", "district": "Центр",
			"phone": "+79495550000", "payment": "cash", "paymentDetails": "", "kind": "water",
			"bottles": 4, "pumpId": "", "pumpQty": 0, "priceTotal": 1000, "pricePerBottle": nil,
			"isOrg": false, "note": "безнал", "deposit": 0, "depositBottles": 0,
			"courierId": "u-courier", "status": "delivered", "createdAt": 100, "updatedAt": 200,
		},
	}
	raw, _ := json.Marshal(state)
	svc.snapshot = raw
	callsDB := openCallsTestDB(t, filepath.Join(dir, "call_records.db"))
	defer callsDB.Close()
	callAt := time.Date(2026, 12, 26, 11, 0, 0, 0, time.FixedZone("MSK", 3*3600)).UnixMilli()

	insertCallTest(t, callsDB, "+79490000000", "", "missed", callAt-60_000)
	svc.autoOrdersFromCallsLocked() // baseline

	// Звонок с новым номером без подписи: черновик с номером вместо адреса.
	callID := insertCallTest(t, callsDB, "+79495556677", "", "missed", callAt)
	resolveCallTest(t, callsDB, callID, callAt+20_000)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 1 {
		t.Fatalf("pending = %d, want 1", n)
	}
	first := lastOutboxOrderData(t, svc)
	orderID := textOf(first["id"])
	if textOf(first["addressId"]) != "" || textOf(first["addressText"]) != "+79495556677" {
		t.Fatalf("unlabeled draft wrong: %v", first)
	}

	// Оператор подписал номер в контактах -> имя обновилось в call_records.
	if _, err := callsDB.Exec(`UPDATE call_records SET name = ? WHERE id = ?`, "Пушкина 28-39", callID); err != nil {
		t.Fatal(err)
	}
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 2 {
		t.Fatalf("label update op expected, pending = %d", n)
	}
	upd := lastOutboxOrderData(t, svc)
	if textOf(upd["id"]) != orderID {
		t.Fatalf("update must target same draft: got %v want %v", upd["id"], orderID)
	}
	if textOf(upd["addressId"]) != "a2" || textOf(upd["addressText"]) != "Пушкина 28-39" || textOf(upd["district"]) != "Центр" {
		t.Fatalf("contact label not matched to address: %v", upd)
	}
	if intOf(upd["bottles"]) != 4 || intOf(upd["priceTotal"]) != 1000 || textOf(upd["note"]) != "безнал" {
		t.Fatalf("previous order not copied on label update: %v", upd)
	}
	merged := map[string]any{}
	for k, v := range first {
		merged[k] = v
	}
	for k, v := range upd {
		merged[k] = v
	}
	if textOf(merged["courierId"]) != "" || textOf(merged["status"]) != "new" || textOf(merged["phone"]) != "+79495556677" {
		t.Fatalf("courier/status/phone wrong after label update: %v", merged)
	}

	// Диспетчер отредактировал черновик -> будущие изменения подписи его не перезаписывают.
	stateNow := svc.currentStateLocked()
	_, cur := findEntityByID(asSlice(stateNow["orders"]), orderID)
	if cur == nil {
		t.Fatal("draft order not found in state")
	}
	edited := map[string]any{"id": orderID, "note": "исправлено оператором", "updatedAt": intOf(cur["createdAt"]) + 5000}
	if err := svc.enqueueMutationLocked("order", edited); err != nil {
		t.Fatal(err)
	}
	before := svc.pendingCountLocked()
	if _, err := callsDB.Exec(`UPDATE call_records SET name = ? WHERE id = ?`, "Козыря 23-33", callID); err != nil {
		t.Fatal(err)
	}
	svc.autoOrdersFromCallsLocked()
	if after := svc.pendingCountLocked(); after != before {
		t.Fatalf("edited draft must not be auto-overwritten: pending %d -> %d", before, after)
	}
}

func TestAutoOrderSkipsNonClients(t *testing.T) {
	dir := t.TempDir()
	svc, err := newService(dir, false)
	if err != nil {
		t.Fatal(err)
	}
	defer svc.Close()
	svc.cfg.Token = "test-token"
	state := emptyState()
	state["me"] = map[string]any{"id": "u-disp", "name": "Максим", "roles": []any{"dispatcher", "admin"}}
	state["settings"] = map[string]any{
		"tariffs":     `[{"min":1,"max":1,"price":300},{"min":2,"max":2,"price":275},{"min":3,"max":0,"price":250}]`,
		"non_clients": `["79490000001"]`,
	}
	state["districts"] = []any{}
	state["addresses"] = []any{}
	state["orders"] = []any{}
	raw, _ := json.Marshal(state)
	svc.snapshot = raw
	_ = svc.kvSet("autoCallLastID", "0")
	callsDB := openCallsTestDB(t, filepath.Join(dir, "call_records.db"))
	defer callsDB.Close()
	callAt := time.Date(2026, 12, 26, 12, 0, 0, 0, time.FixedZone("MSK", 3*3600)).UnixMilli()

	// Постоянный «не клиент» — заказ не создаётся.
	callID := insertCallTest(t, callsDB, "+79490000001", "Спам", "missed", callAt)
	resolveCallTest(t, callsDB, callID, callAt+1000)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 0 {
		t.Fatalf("permanent non-client must be skipped, pending=%d", n)
	}

	// Разовый «не клиент» для конкретного звонка — пропускаем только его.
	state2 := svc.currentStateLocked()
	st := asMap(state2["settings"])
	st["non_clients_once"] = `["` + phoneMatchKey("+79490000002") + `:` + strconv.FormatInt(callAt+1000, 10) + `"]`
	svc.snapshot, _ = json.Marshal(state2)
	callID = insertCallTest(t, callsDB, "+79490000002", "", "missed", callAt+1000)
	resolveCallTest(t, callsDB, callID, callAt+2000)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 0 {
		t.Fatalf("one-time non-client call must be skipped, pending=%d", n)
	}

	// Следующий звонок с того же номера снова создаёт заказ.
	callID = insertCallTest(t, callsDB, "+79490000002", "", "missed", callAt+60_000)
	resolveCallTest(t, callsDB, callID, callAt+61_000)
	svc.autoOrdersFromCallsLocked()
	if n := svc.pendingCountLocked(); n != 1 {
		t.Fatalf("next call must create order, pending=%d", n)
	}
	o := lastOutboxOrderData(t, svc)
	if textOf(o["phone"]) != "+79490000002" || o["callAuto"] != true {
		t.Fatalf("unexpected auto order: %v", o)
	}
}
