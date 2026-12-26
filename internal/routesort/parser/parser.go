package parser

import (
	"strconv"
	"strings"

	"waterdelivery/desktop/internal/routesort/models"
)

// SplitLine takes the first non-empty tab-separated column of a pasted line so
// that a row accidentally copied from several spreadsheet columns still yields
// the address.
func SplitLine(line string) string {
	for _, part := range strings.Split(line, "\t") {
		if p := strings.TrimSpace(part); p != "" {
			return p
		}
	}
	return ""
}

// Parse turns pasted text into rows. Line numbers are 1-based and preserved,
// including empty lines, so the resulting numbers map back to spreadsheet rows.
// A number in one of the other tab-separated columns (or after ";" in the
// address) is read as the bottle count; without it the row means one bottle.
// When the paste has a leading position column ([позиция, адрес, бутылей]),
// the position is kept; an empty first column means a new address (position 0).
func Parse(text string) []models.Row {
	text = strings.ReplaceAll(text, "\r\n", "\n")
	text = strings.ReplaceAll(text, "\r", "\n")
	lines := strings.Split(text, "\n")
	rows := make([]models.Row, 0, len(lines))
	for i, line := range lines {
		addr, qty, pos := splitLine(line)
		rows = append(rows, models.Row{
			Index:    i + 1,
			Position: pos,
			Address:  addr,
			Qty:      qty,
			Empty:    addr == "",
		})
	}
	for len(rows) > 0 && rows[len(rows)-1].Empty {
		rows = rows[:len(rows)-1]
	}
	return rows
}

// splitLine parses one pasted line into address, bottle count and optional
// route position.
func splitLine(line string) (addr string, qty, pos int) {
	if strings.Contains(line, "\t") {
		parts := strings.Split(line, "\t")
		for i := range parts {
			parts[i] = strings.TrimSpace(parts[i])
		}
		first := parts[0]
		switch {
		case first == "":
			// A new address with an empty position column: [ , address, qty].
			if len(parts) >= 3 {
				if a, q, ok := addressQtyColumns(parts[1:]); ok {
					return a, q, 0
				}
			}
		default:
			if n, ok := positiveInt(first); ok {
				if a, q, ok2 := addressQtyColumns(parts[1:]); ok2 {
					return a, q, n
				}
			}
		}
	}
	addr, qty = splitAddressQty(line)
	return addr, qty, 0
}

// addressQtyColumns reads an address from the first text column and the bottle
// count from the next small integer column. It reports false when the columns
// do not contain an address (for example, only numbers).
func addressQtyColumns(parts []string) (string, int, bool) {
	addr := ""
	qty := 0
	found := false
	for _, p := range parts {
		if p == "" {
			continue
		}
		if !found {
			if isInteger(p) {
				return "", 0, false
			}
			addr = p
			found = true
			continue
		}
		if n, ok := smallInt(p); ok {
			qty = n
			break
		}
	}
	if !found {
		return "", 0, false
	}
	if qty == 0 {
		if i := strings.LastIndex(addr, ";"); i > 0 {
			if n, ok := smallInt(addr[i+1:]); ok {
				qty = n
				addr = strings.TrimSpace(addr[:i])
			}
		}
	}
	if qty <= 0 {
		qty = 1
	}
	return addr, qty, true
}

// splitAddressQty returns the address and the bottle count of one line.
func splitAddressQty(line string) (string, int) {
	parts := strings.Split(line, "\t")
	addr := ""
	qty := 0
	for _, part := range parts {
		p := strings.TrimSpace(part)
		if p == "" {
			continue
		}
		if addr == "" {
			addr = p
			continue
		}
		if n, ok := smallInt(p); ok {
			qty = n
			break
		}
	}
	if qty == 0 {
		if i := strings.LastIndex(addr, ";"); i > 0 {
			if n, ok := smallInt(addr[i+1:]); ok {
				qty = n
				addr = strings.TrimSpace(addr[:i])
			}
		}
	}
	if qty <= 0 {
		qty = 1
	}
	return addr, qty
}

func smallInt(s string) (int, bool) {
	n, err := strconv.Atoi(strings.TrimSpace(s))
	if err != nil || n <= 0 || n > 999 {
		return 0, false
	}
	return n, true
}

func positiveInt(s string) (int, bool) {
	n, err := strconv.Atoi(strings.TrimSpace(s))
	if err != nil || n <= 0 || n > 1000000 {
		return 0, false
	}
	return n, true
}

func isInteger(s string) bool {
	_, err := strconv.Atoi(strings.TrimSpace(s))
	return err == nil
}

// NonEmpty returns only the address rows.
func NonEmpty(rows []models.Row) []models.Row {
	out := make([]models.Row, 0, len(rows))
	for _, r := range rows {
		if !r.Empty {
			out = append(out, r)
		}
	}
	return out
}
