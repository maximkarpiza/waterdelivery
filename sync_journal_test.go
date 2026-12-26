package main

import (
	"encoding/json"
	"os"
	"testing"
)

func makeOp(t *testing.T, entity string, data map[string]any, authorID, authorName string, seq int64) syncOp {
	t.Helper()
	b, err := json.Marshal(data)
	if err != nil {
		t.Fatalf("marshal op data: %v", err)
	}
	return syncOp{
		Seq: seq, OpID: "op", Entity: entity, Data: b,
		AuthorID: authorID, AuthorName: authorName, At: 1000 + seq,
	}
}

func TestBuildPatchOnlyChangedFields(t *testing.T) {
	existing := map[string]any{"id": "o-1", "status": "new", "note": "old", "priceTotal": float64(300)}
	data := map[string]any{"id": "o-1", "status": "delivered", "note": "old", "priceTotal": float64(300), "updatedAt": float64(5)}
	patch := buildPatch(data, existing)
	if _, ok := patch["note"]; ok {
		t.Fatalf("unchanged field must not be in patch: %v", patch)
	}
	if patch["status"] != "delivered" || patch["updatedAt"] == nil {
		t.Fatalf("changed fields missing in patch: %v", patch)
	}
	if patch["id"] != "o-1" {
		t.Fatalf("id must be in patch: %v", patch)
	}
}

func TestNormalizeDeliveryDateSkipsSundayAndHoliday(t *testing.T) {
	state := map[string]any{
		"settings": map[string]any{"holidays": `["2026-12-28"]`},
	}
	// 2026-12-27 — воскресенье, 28 — праздник => 29.
	if got := normalizeDeliveryDate("2026-12-27", state); got != "2026-12-29" {
		t.Fatalf("normalizeDeliveryDate = %q, want 2026-12-29", got)
	}
	if got := normalizeDeliveryDate("2026-12-26", state); got != "2026-12-26" {
		t.Fatalf("working day must stay: %q", got)
	}
}

func TestApplyOrderPatchRecordsHistoryAndCourierFields(t *testing.T) {
	state := emptyState()
	state["me"] = map[string]any{"id": "u-courier", "name": "Курьер", "roles": []any{"courier"}}
	state["orders"] = []any{
		map[string]any{"id": "o-1", "status": "sent", "courierId": "u-courier", "priceTotal": float64(300)},
	}
	// Курьер меняет статус и цену своего заказа — разрешено, всё попадает в историю.
	op := makeOp(t, "order", map[string]any{
		"id": "o-1", "status": "delivered", "deliveredAt": 1001, "priceTotal": float64(250),
	}, "u-courier", "Курьер", 1)
	if err := applyOpToState(state, op, nil); err != nil {
		t.Fatal(err)
	}
	orders := asSlice(state["orders"])
	if len(orders) != 1 {
		t.Fatalf("orders len = %d", len(orders))
	}
	o := asMap(orders[0])
	if o["status"] != "delivered" || intOf(o["priceTotal"]) != 250 {
		t.Fatalf("patch not applied: %v", o)
	}
	history := asSlice(o["history"])
	if len(history) != 1 {
		t.Fatalf("history len = %d, want 1", len(history))
	}
	h := asMap(history[0])
	if h["authorName"] != "Курьер" {
		t.Fatalf("history author = %v", h["authorName"])
	}
	changes := asMap(h["changes"])
	if changes["status"] != "delivered" || intOf(changes["priceTotal"]) != 250 {
		t.Fatalf("history changes = %v", changes)
	}
}

func TestOrderReassignedRemovedFromCourierState(t *testing.T) {
	state := emptyState()
	state["me"] = map[string]any{"id": "u-c1", "name": "Курьер 1", "roles": []any{"courier"}}
	state["orders"] = []any{
		map[string]any{"id": "o-1", "status": "sent", "courierId": "u-c1"},
	}
	op := makeOp(t, "order", map[string]any{"id": "o-1", "courierId": "u-c2"}, "u-disp", "Диспетчер", 2)
	if err := applyOpToState(state, op, nil); err != nil {
		t.Fatal(err)
	}
	if len(asSlice(state["orders"])) != 0 {
		t.Fatalf("reassigned order must disappear from courier state: %v", state["orders"])
	}
}

func TestAddressMergeMovesOrdersAndMergesContacts(t *testing.T) {
	state := emptyState()
	state["addresses"] = []any{
		map[string]any{
			"id": "a-from", "canonical": "Ленина 1", "districtId": "d-1",
			"phones": []any{"+79990000001"}, "aliases": []any{"Ленина 1а"},
		},
		map[string]any{
			"id": "a-to", "canonical": "Ленина 1", "districtId": "",
			"phones": []any{"+79990000002"}, "aliases": []any{},
		},
	}
	state["orders"] = []any{
		map[string]any{"id": "o-1", "addressId": "a-from", "addressText": "Ленина 1а", "district": ""},
	}
	op := makeOp(t, "address_merge", map[string]any{"fromId": "a-from", "toId": "a-to", "updatedAt": 555}, "u-disp", "Диспетчер", 3)
	if err := applyOpToState(state, op, nil); err != nil {
		t.Fatal(err)
	}
	addrs := asSlice(state["addresses"])
	to := asMap(addrs[1])
	if to["districtId"] != "d-1" {
		t.Fatalf("district must transfer: %v", to)
	}
	if len(asSlice(to["phones"])) != 2 {
		t.Fatalf("phones must merge: %v", to["phones"])
	}
	aliases := asSlice(to["aliases"])
	foundAlias := false
	for _, a := range aliases {
		if textOf(a) == "Ленина 1а" {
			foundAlias = true
		}
	}
	if !foundAlias {
		t.Fatalf("old alias/canonical must be kept: %v", aliases)
	}
	from := asMap(addrs[0])
	if !boolOf(from["deleted"]) {
		t.Fatalf("source address must be marked deleted: %v", from)
	}
	o := asMap(asSlice(state["orders"])[0])
	if o["addressId"] != "a-to" || o["addressText"] != "Ленина 1" || o["district"] != "d-1" {
		t.Fatalf("order must move to target address: %v", o)
	}
	history := asSlice(o["history"])
	if len(history) != 1 {
		t.Fatalf("order history must record address move, got %d", len(history))
	}
}

func TestIdentityAndSettingsOp(t *testing.T) {
	state := emptyState()
	op := makeOp(t, "setting", map[string]any{"key": "city", "value": "Москва"}, "u-disp", "Диспетчер", 4)
	if err := applyOpToState(state, op, nil); err != nil {
		t.Fatal(err)
	}
	if textOf(asMap(state["settings"])["city"]) != "Москва" {
		t.Fatalf("setting not applied: %v", state["settings"])
	}
}

// Интеграционный тест с реальной БД запускается только при заданных
// WD_DB_URL, WD_TEST_LOGIN, WD_TEST_PASSWORD. Ничего не изменяет в данных:
// входит, забирает снимок, выходит (токен удаляется).
func TestLoginSyncIntegration(t *testing.T) {
	dbURL := os.Getenv("WD_DB_URL")
	login := os.Getenv("WD_TEST_LOGIN")
	password := os.Getenv("WD_TEST_PASSWORD")
	if dbURL == "" || login == "" || password == "" {
		t.Skip("WD_DB_URL/WD_TEST_LOGIN/WD_TEST_PASSWORD не заданы")
	}
	svc, err := newService(t.TempDir(), false)
	if err != nil {
		t.Fatal(err)
	}
	defer svc.Close()
	svc.cfg.DbURL = dbURL
	raw := svc.Login(login, password)
	var res struct {
		Ok    bool   `json:"ok"`
		Error string `json:"error"`
		State struct {
			HasToken bool            `json:"hasToken"`
			Snapshot json.RawMessage `json:"snapshot"`
			LastErr  string          `json:"lastError"`
		} `json:"state"`
	}
	if err := json.Unmarshal([]byte(raw), &res); err != nil {
		t.Fatalf("login response: %v %s", err, raw)
	}
	if !res.Ok || !res.State.HasToken {
		t.Fatalf("login failed: %s", raw)
	}
	snap := decodeJSONMap(res.State.Snapshot)
	if snap == nil || asMap(snap["me"]) == nil {
		t.Fatalf("snapshot missing after login: lastError=%s", res.State.LastErr)
	}
	if len(asSlice(snap["users"])) == 0 {
		t.Fatalf("users list is empty after sync")
	}
	_ = svc.Logout()
}
