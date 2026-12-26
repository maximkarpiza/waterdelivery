package main

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"
)

func TestSheetTabName(t *testing.T) {
	if got := sheetTabName("2026-12-19"); got != "19.12.26" {
		t.Fatalf("sheetTabName = %q, want 19.12.26", got)
	}
	if got := sheetTabName("bad"); got != "" {
		t.Fatalf("sheetTabName(bad) = %q", got)
	}
}

func TestOrderBridgeComment(t *testing.T) {
	got := orderBridgeComment(bridgeOrderRow{
		Note:    "подъезд 2",
		Phone:   "+79990001122",
		Payment: "terminal",
	}, false)
	if got != "Терминал подъезд 2" {
		t.Fatalf("comment without phone = %q", got)
	}
	got = orderBridgeComment(bridgeOrderRow{
		Note:    "подъезд 2",
		Phone:   "+79990001122",
		Payment: "terminal",
	}, true)
	if got != "Терминал подъезд 2 тел +79990001122" {
		t.Fatalf("comment with phone = %q", got)
	}
	got = orderBridgeComment(bridgeOrderRow{
		Note:    "звонить +79990001122",
		Phone:   "+79990001122",
		Payment: "cash",
	}, true)
	if got != "звонить +79990001122" {
		t.Fatalf("comment duplicate phone = %q", got)
	}
}

func TestIsSheetImportedOrder(t *testing.T) {
	if !isSheetImportedOrder(bridgeOrderRow{ID: "imp-1234-7"}) {
		t.Fatal("order with imp- id must be treated as imported")
	}
	if !isSheetImportedOrder(bridgeOrderRow{ID: "o-1", CreatedBy: "import"}) {
		t.Fatal("order with createdBy=import must be treated as imported")
	}
	if isSheetImportedOrder(bridgeOrderRow{ID: "o-1", CreatedBy: "u-admin"}) {
		t.Fatal("regular order must be sent to sheet")
	}
}

// Заказ, отправленный из черновика звонка, должен уходить в Google Таблицу
// тем же мостом, что и обычный заказ (accepted outbox row → bridgeOrders).
func TestDraftOrderGoesToSheet(t *testing.T) {
	type sheetReq struct {
		Tab    string `json:"tab"`
		Orders []struct {
			Address  string `json:"address"`
			Bottles  int    `json:"bottles"`
			Comment  string `json:"comment"`
			District string `json:"district"`
			OtherDay bool   `json:"otherDay"`
		} `json:"orders"`
	}
	gotCh := make(chan sheetReq, 1)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req sheetReq
		if err := json.NewDecoder(r.Body).Decode(&req); err == nil {
			gotCh <- req
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"ok":true}`))
	}))
	defer srv.Close()

	// Так выглядит принятая сервером операция order из SendCallDraft.
	outboxRowData := `{"id":"o-draft-1","addressText":"Козыря 23-33","district":"Широкий","phone":"+79490000001","payment":"cashless","paymentDetails":"карта","deliveryDate":"2026-12-26","kind":"water","bottles":2,"note":"подъезд 2","status":"new","callAuto":true,"createdBy":"u-disp"}`
	ids := orderIDsFromOutbox([]outboxRow{{Entity: "order", Data: outboxRowData}})
	if len(ids) != 1 || ids[0] != "o-draft-1" {
		t.Fatalf("orderIDsFromOutbox = %v, want [o-draft-1]", ids)
	}

	snap, _ := json.Marshal(map[string]any{
		"settings": map[string]string{"bridge_url": srv.URL},
		"orders": []map[string]any{{
			"id":           "o-draft-1",
			"addressText":  "Козыря 23-33",
			"district":     "Широкий",
			"phone":        "+79490000001",
			"payment":      "cashless",
			"deliveryDate": "2026-12-26",
			"bottles":      2,
			"note":         "подъезд 2",
			"status":       "new",
			"callAuto":     true,
			"createdBy":    "u-disp",
		}},
	})
	bridgeOrders(snap, ids)

	select {
	case req := <-gotCh:
		if req.Tab != "26.12.26" || len(req.Orders) != 1 {
			t.Fatalf("sheet request = %+v", req)
		}
		o := req.Orders[0]
		if o.Address != "Козыря 23-33" || o.Bottles != 2 || o.District != "Широкий" || o.Comment != "Безнал подъезд 2" {
			t.Fatalf("sheet order = %+v", o)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("order was not sent to Google Sheet bridge")
	}
}

func TestDraftOrderSheetPhoneToggle(t *testing.T) {
	gotCh := make(chan string, 1)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var req struct {
			Orders []struct {
				Comment string `json:"comment"`
			} `json:"orders"`
		}
		if err := json.NewDecoder(r.Body).Decode(&req); err == nil && len(req.Orders) > 0 {
			gotCh <- req.Orders[0].Comment
		}
		w.Header().Set("Content-Type", "application/json")
		_, _ = w.Write([]byte(`{"ok":true}`))
	}))
	defer srv.Close()

	snap, _ := json.Marshal(map[string]any{
		"settings": map[string]string{"bridge_url": srv.URL, "bridge_send_phone": "1"},
		"orders": []map[string]any{{
			"id":           "o-draft-2",
			"addressText":  "Козыря 23-33",
			"district":     "Широкий",
			"phone":        "+79490000001",
			"payment":      "cash",
			"deliveryDate": "2026-12-26",
			"bottles":      1,
			"note":         "",
			"status":       "new",
			"createdBy":    "u-disp",
		}},
	})
	bridgeOrders(snap, []string{"o-draft-2"})
	select {
	case comment := <-gotCh:
		if comment != "тел +79490000001" {
			t.Fatalf("comment with enabled phone toggle = %q", comment)
		}
	case <-time.After(3 * time.Second):
		t.Fatal("order was not sent to Google Sheet bridge")
	}
}
