package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"strings"
	"time"
)

type bridgeOrderRow struct {
	ID           string  `json:"id"`
	AddressText  string  `json:"addressText"`
	District     string  `json:"district"`
	Phone        string  `json:"phone"`
	Payment      string  `json:"payment"`
	DeliveryDate string  `json:"deliveryDate"`
	Bottles      int     `json:"bottles"`
	Note         string  `json:"note"`
	Status       string  `json:"status"`
	Deleted      bool    `json:"deleted"`
	PriceTotal   float64 `json:"priceTotal"`
	CreatedBy    string  `json:"createdBy"`
}

// isSheetImportedOrder — заказ пришёл из Google Таблицы при импорте:
// он уже есть в листе, поэтому обратно через мост не отправляется.
func isSheetImportedOrder(o bridgeOrderRow) bool {
	return strings.HasPrefix(o.ID, "imp-") || strings.TrimSpace(o.CreatedBy) == "import"
}

type bridgeSnapshot struct {
	Orders   []bridgeOrderRow  `json:"orders"`
	Settings map[string]string `json:"settings"`
}

// sheetTabName превращает 2026-12-19 в 19.12.26 (имя вкладки таблицы).
func sheetTabName(date string) string {
	parts := strings.Split(strings.TrimSpace(date), "-")
	if len(parts) != 3 || len(parts[0]) != 4 || len(parts[1]) != 2 || len(parts[2]) != 2 {
		return ""
	}
	return fmt.Sprintf("%s.%s.%s", parts[2], parts[1], parts[0][2:])
}

func bridgeSettingBool(v string) bool {
	switch strings.ToLower(strings.TrimSpace(v)) {
	case "1", "true", "yes", "on", "да":
		return true
	}
	return false
}

// orderBridgeComment формирует комментарий строки таблицы в духе OrderControl:
// примечание заказа, способ оплаты и (только при включённом переключателе) телефон.
func orderBridgeComment(o bridgeOrderRow, sendPhone bool) string {
	parts := make([]string, 0, 3)
	switch strings.TrimSpace(o.Payment) {
	case "cashless":
		parts = append(parts, "Безнал")
	case "terminal":
		parts = append(parts, "Терминал")
	}
	note := strings.TrimSpace(o.Note)
	if note != "" {
		parts = append(parts, note)
	}
	phone := strings.TrimSpace(o.Phone)
	if sendPhone && phone != "" && !strings.Contains(note, phone) {
		parts = append(parts, "тел "+phone)
	}
	return strings.TrimSpace(strings.Join(parts, " "))
}

func orderIDsFromOutbox(list []outboxRow) []string {
	seen := make(map[string]bool)
	ids := make([]string, 0)
	for _, r := range list {
		if r.Entity != "order" {
			continue
		}
		var d struct {
			ID string `json:"id"`
		}
		if json.Unmarshal([]byte(r.Data), &d) != nil || d.ID == "" || seen[d.ID] {
			continue
		}
		seen[d.ID] = true
		ids = append(ids, d.ID)
	}
	return ids
}

// bridgeOrdersLocked отправляет заказы, изменённые этим клиентом, в Google
// Таблицу через Apps Script (переходный период, пока старые сотрудники
// работают в OrderControl). Вызывается без удержания блокировки сервиса.
func bridgeOrders(snapshot json.RawMessage, orderIDs []string) {
	if len(orderIDs) == 0 || len(snapshot) == 0 {
		return
	}
	var snap bridgeSnapshot
	if err := json.Unmarshal(snapshot, &snap); err != nil {
		log.Printf("google sheet bridge: bad snapshot: %v", err)
		return
	}
	bridgeURL := strings.TrimSpace(snap.Settings["bridge_url"])
	if bridgeURL == "" {
		return
	}
	wanted := make(map[string]bool, len(orderIDs))
	for _, id := range orderIDs {
		wanted[id] = true
	}
	type sheetOrder struct {
		Address  string `json:"address"`
		Bottles  int    `json:"bottles"`
		Comment  string `json:"comment"`
		District string `json:"district"`
		OtherDay bool   `json:"otherDay"`
	}
	sendPhone := bridgeSettingBool(snap.Settings["bridge_send_phone"])
	tabs := make(map[string][]sheetOrder)
	for _, o := range snap.Orders {
		if !wanted[o.ID] || o.Deleted || o.Status == "cancelled" || isSheetImportedOrder(o) {
			continue
		}
		addr := strings.TrimSpace(o.AddressText)
		if addr == "" {
			continue
		}
		tab := sheetTabName(o.DeliveryDate)
		if tab == "" {
			continue
		}
		tabs[tab] = append(tabs[tab], sheetOrder{
			Address:  addr,
			Bottles:  o.Bottles,
			Comment:  orderBridgeComment(o, sendPhone),
			District: o.District,
			OtherDay: false,
		})
	}
	if len(tabs) == 0 {
		return
	}
	go func() {
		client := &http.Client{Timeout: 20 * time.Second}
		for tab, orders := range tabs {
			body, err := json.Marshal(map[string]any{
				"tab":    tab,
				"orders": orders,
			})
			if err != nil {
				continue
			}
			req, err := http.NewRequest(http.MethodPost, bridgeURL, bytes.NewReader(body))
			if err != nil {
				log.Printf("google sheet bridge: request error: %v", err)
				continue
			}
			req.Header.Set("Content-Type", "application/json")
			resp, err := client.Do(req)
			if err != nil {
				log.Printf("google sheet bridge: %s: %v", tab, err)
				continue
			}
			respBody, _ := io.ReadAll(io.LimitReader(resp.Body, 4096))
			resp.Body.Close()
			var result struct {
				Ok    bool   `json:"ok"`
				Error string `json:"error"`
			}
			if json.Unmarshal(respBody, &result) == nil && !result.Ok {
				log.Printf("google sheet bridge: %s: error=%s", tab, result.Error)
			} else if resp.StatusCode != http.StatusOK {
				log.Printf("google sheet bridge: %s: HTTP %d", tab, resp.StatusCode)
			}
		}
	}()
}
