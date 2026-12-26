package parser

import (
	"strings"
	"testing"
)

func TestParseKeepsPositions(t *testing.T) {
	text := "Донецк, ул. Артёма 100\n\n\tДонецк, пр. Мира 5 \t 555\n"
	rows := Parse(text)
	if len(rows) != 3 {
		t.Fatalf("want 3 rows, got %d", len(rows))
	}
	if rows[0].Index != 1 || rows[0].Address != "Донецк, ул. Артёма 100" {
		t.Fatalf("bad row 0: %+v", rows[0])
	}
	if !rows[1].Empty || rows[1].Index != 2 {
		t.Fatalf("row 1 must be empty with index 2: %+v", rows[1])
	}
	if rows[2].Address != "Донецк, пр. Мира 5" {
		t.Fatalf("tab column not stripped: %q", rows[2].Address)
	}
}

func TestParseCRLF(t *testing.T) {
	rows := Parse("a\r\nb\r\n")
	if len(rows) != 2 || rows[1].Address != "b" {
		t.Fatalf("unexpected rows: %+v", rows)
	}
}

func TestNonEmpty(t *testing.T) {
	rows := Parse("x\n\ny")
	got := NonEmpty(rows)
	if len(got) != 2 || strings.TrimSpace(got[0].Address) != "x" {
		t.Fatalf("unexpected: %+v", got)
	}
}

func TestParseRoutePositions(t *testing.T) {
	text := strings.Join([]string{
		"1\tАртема 98-412\t1",
		"2\tАртема 98-411\t1",
		"2\tАртема 98-125\t2",
		"3\tМира 25-73\t1",
		"",
		"\tВатутина 5-55\t2",
		"4\tМира 11а; 4",
	}, "\n")
	rows := Parse(text)
	if len(rows) != 7 {
		t.Fatalf("want 7 rows, got %d: %+v", len(rows), rows)
	}
	if rows[0].Position != 1 || rows[0].Address != "Артема 98-412" || rows[0].Qty != 1 {
		t.Fatalf("bad row 0: %+v", rows[0])
	}
	if rows[1].Position != 2 || rows[2].Position != 2 || rows[2].Qty != 2 {
		t.Fatalf("duplicate position lost: %+v %+v", rows[1], rows[2])
	}
	if !rows[4].Empty {
		t.Fatalf("blank line must stay empty: %+v", rows[4])
	}
	if rows[5].Position != 0 || rows[5].Address != "Ватутина 5-55" || rows[5].Qty != 2 {
		t.Fatalf("new address row: %+v", rows[5])
	}
	if rows[6].Position != 4 || rows[6].Address != "Мира 11а" || rows[6].Qty != 4 {
		t.Fatalf("semicolon qty row: %+v", rows[6])
	}
}

func TestParseQuantity(t *testing.T) {
	rows := Parse("Мира 3\t2\nКуйбышева 147-34\nАртема 110\t3\t+79493052566\nМира 11а; 4\n")
	if len(rows) != 4 {
		t.Fatalf("want 4 rows, got %d", len(rows))
	}
	want := []struct {
		addr string
		qty  int
	}{
		{"Мира 3", 2},
		{"Куйбышева 147-34", 1},
		{"Артема 110", 3},
		{"Мира 11а", 4},
	}
	for i, w := range want {
		if rows[i].Address != w.addr || rows[i].Qty != w.qty {
			t.Errorf("row %d = %q/%d, want %q/%d", i, rows[i].Address, rows[i].Qty, w.addr, w.qty)
		}
	}
}
