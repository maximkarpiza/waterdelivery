package main

import (
	"database/sql"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"
)

func TestCallSyncID(t *testing.T) {
	if got := callSyncID("u-anton", 12, 1700000000000); got != "u-anton:12:1700000000000" {
		t.Fatalf("callSyncID = %q", got)
	}
}

func TestCallHistoryComment(t *testing.T) {
	if got := callHistoryComment(localCall{Type: "answered", DurationSec: 24}); got != "Звонок: отвечен · 24 с" {
		t.Fatalf("answered comment = %q", got)
	}
	if got := callHistoryComment(localCall{Type: "missed"}); got != "Звонок: пропущен" {
		t.Fatalf("missed comment = %q", got)
	}
	if got := callHistoryComment(localCall{Type: "answered", DurationSec: 5, Processed: true}); !strings.Contains(got, "обработан") {
		t.Fatalf("processed comment = %q", got)
	}
	if got := callHistoryComment(localCall{Type: "missed", Processed: true}); !strings.Contains(got, "заказ принят") {
		t.Fatalf("accepted missed comment = %q", got)
	}
	if callShareable(localCall{Type: "missed"}) || !callShareable(localCall{Type: "missed", Processed: true}) || !callShareable(localCall{Type: "answered"}) {
		t.Fatalf("callShareable rules wrong")
	}
}

func TestReadLocalCalls(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "call_records.db")
	db, err := sql.Open("sqlite3", path)
	if err != nil {
		t.Fatal(err)
	}
	_, err = db.Exec(`CREATE TABLE call_records (
		id INTEGER PRIMARY KEY AUTOINCREMENT,
		phone TEXT, name TEXT, type TEXT NOT NULL,
		incoming_at INTEGER NOT NULL, duration_sec INTEGER NOT NULL DEFAULT 0,
		processed INTEGER NOT NULL DEFAULT 0
	);
	INSERT INTO call_records(phone, name, type, incoming_at, duration_sec, processed)
	VALUES ('+79990001122', 'Иван', 'answered', 1000, 24, 1),
	       (NULL, NULL, 'missed', 2000, 0, 0);`)
	if err != nil {
		t.Fatal(err)
	}
	db.Close()

	calls, err := readLocalCalls(dir)
	if err != nil {
		t.Fatal(err)
	}
	if len(calls) != 2 {
		t.Fatalf("len = %d, want 2", len(calls))
	}
	if calls[0].IncomingAt != 2000 || calls[1].Phone != "+79990001122" || !calls[1].Processed {
		t.Fatalf("calls = %#v", calls)
	}
}

func TestBridgeCallsHistoryPayload(t *testing.T) {
	var got map[string]any
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost {
			t.Errorf("method = %s", r.Method)
		}
		_ = json.NewDecoder(r.Body).Decode(&got)
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"ok":true,"accepted":["u-1:2:300"],"history":[]}`))
	}))
	defer srv.Close()

	items := []callHistoryPushItem{{
		ID:          "u-1:2:300",
		Phone:       "+79990001122",
		Address:     "Иван",
		Comment:     "Звонок: отвечен · 10 с",
		ProcessedAt: 300,
	}}
	accepted := bridgeCallsHistory(srv.URL, "Максим", items)
	if !accepted["u-1:2:300"] {
		t.Fatalf("accepted = %#v", accepted)
	}
	if got["action"] != "sync" || got["operator"] != "Максим" {
		t.Fatalf("payload = %#v", got)
	}
	push, _ := got["push"].([]any)
	if len(push) != 1 {
		t.Fatalf("push len = %d", len(push))
	}
	item, _ := push[0].(map[string]any)
	if item["phone"] != "+79990001122" || item["comment"] != "Звонок: отвечен · 10 с" {
		t.Fatalf("item = %#v", item)
	}
}
