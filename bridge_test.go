//go:build android

package main

import "testing"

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
	})
	if got != "Терминал подъезд 2 тел +79990001122" {
		t.Fatalf("comment = %q", got)
	}
	got = orderBridgeComment(bridgeOrderRow{
		Note:    "звонить +79990001122",
		Phone:   "+79990001122",
		Payment: "cash",
	})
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
