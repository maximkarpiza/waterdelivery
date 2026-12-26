package main

import (
	"testing"

	rsmodels "waterdelivery/desktop/internal/routesort/models"
)

func TestRouteSortIntegration(t *testing.T) {
	dir := t.TempDir()
	svc, err := newService(dir, false)
	if err != nil {
		t.Fatalf("newService: %v", err)
	}
	defer svc.Close()
	if svc.routeSort == nil {
		t.Fatal("RouteSort service is not initialized")
	}

	preview := svc.Preview("Донецк, ул. Артёма, 74\t4\nДонецк, пр. Ильича, 15\t6")
	if preview.AddressCount != 2 {
		t.Fatalf("preview address count = %d, want 2", preview.AddressCount)
	}

	want := rsmodels.Settings{
		GeoapifyKey:   "test-key",
		GroupRadius:   150,
		ReturnToDepot: true,
		Places:        []string{"Склад 1", "Гараж"},
	}
	if err := svc.SaveSettings(want); err != nil {
		t.Fatalf("SaveSettings: %v", err)
	}
	got := svc.GetSettings()
	if got.GeoapifyKey != want.GeoapifyKey || got.GroupRadius != want.GroupRadius || len(got.Places) != 2 {
		t.Fatalf("GetSettings = %+v, want %+v", got, want)
	}

	if err := svc.SaveSynonym("Артёма 74", "Донецк, улица Артёма, 74"); err != nil {
		t.Fatalf("SaveSynonym: %v", err)
	}
	list, err := svc.ListSynonyms()
	if err != nil || len(list) != 1 || list[0].Corrected != "Донецк, улица Артёма, 74" {
		t.Fatalf("ListSynonyms = %+v, %v", list, err)
	}
	if err := svc.DeleteSynonym("Артёма 74"); err != nil {
		t.Fatalf("DeleteSynonym: %v", err)
	}
	list, err = svc.ListSynonyms()
	if err != nil || len(list) != 0 {
		t.Fatalf("synonyms after delete = %+v, %v", list, err)
	}
}
