package main

import (
	"bytes"
	"database/sql"
	"encoding/json"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"
)

type localCall struct {
	LocalID     int64  `json:"-"`
	ID          string `json:"id"`
	Phone       string `json:"phone"`
	Name        string `json:"name"`
	Type        string `json:"type"`
	IncomingAt  int64  `json:"incomingAt"`
	DurationSec int    `json:"durationSec"`
	Processed   bool   `json:"processed"`
}

type callSyncState struct {
	DBAt    int64
	HistAt  int64
	Name    string
	DBSig   string
	HistSig string
}

type callHistoryPushItem struct {
	ID          string `json:"id"`
	Phone       string `json:"phone"`
	Address     string `json:"address"`
	District    string `json:"district"`
	Bottles     string `json:"bottles"`
	Comment     string `json:"comment"`
	ProcessedAt int64  `json:"processedAt"`
}

func callSyncID(operatorID string, localID, incomingAt int64) string {
	return fmt.Sprintf("%s:%d:%d", operatorID, localID, incomingAt)
}

func callSyncSig(c localCall) string {
	return fmt.Sprintf("%s|%d|%t|%s|%s",
		strings.TrimSpace(c.Type), c.DurationSec, c.Processed,
		strings.TrimSpace(c.Name), strings.TrimSpace(c.Phone))
}

// callShareable: неразрешённый пропущенный звонок остаётся только локально
// (в журнале устройства) и не попадает в общую историю/облако.
func callShareable(c localCall) bool {
	return strings.TrimSpace(c.Type) != "missed" || c.Processed
}

func callHistoryComment(c localCall) string {
	kind := "Звонок"
	switch c.Type {
	case "answered":
		kind = "Звонок: отвечен"
	case "missed":
		kind = "Звонок: пропущен"
	default:
		if strings.TrimSpace(c.Type) != "" {
			kind = "Звонок: " + c.Type
		}
	}
	if c.DurationSec > 0 {
		kind += fmt.Sprintf(" · %d с", c.DurationSec)
	}
	if c.Processed {
		if strings.TrimSpace(c.Type) == "missed" {
			kind += " · заказ принят"
		} else {
			kind += " · обработан"
		}
	}
	return kind
}

func (s *Service) snapshotMeLocked() (string, string) {
	var head struct {
		Me struct {
			ID   string `json:"id"`
			Name string `json:"name"`
		} `json:"me"`
	}
	if len(s.snapshot) > 0 {
		_ = json.Unmarshal(s.snapshot, &head)
	}
	return strings.TrimSpace(head.Me.ID), strings.TrimSpace(head.Me.Name)
}

func (s *Service) bridgeURLLocked() string {
	var snap struct {
		Settings map[string]string `json:"settings"`
	}
	if len(s.snapshot) == 0 || json.Unmarshal(s.snapshot, &snap) != nil {
		return ""
	}
	return strings.TrimSpace(snap.Settings["bridge_url"])
}

func readLocalCalls(dataDir string) ([]localCall, error) {
	path := filepath.Join(dataDir, "call_records.db")
	if _, err := os.Stat(path); err != nil {
		return nil, nil
	}
	db, err := sql.Open("sqlite3", path)
	if err != nil {
		return nil, err
	}
	defer db.Close()
	db.SetMaxOpenConns(1)
	_, _ = db.Exec(`PRAGMA busy_timeout=2000`)
	rows, err := db.Query(`
		SELECT id, COALESCE(phone, ''), COALESCE(name, ''), COALESCE(type, ''),
		       incoming_at, COALESCE(duration_sec, 0), COALESCE(processed, 0)
		FROM call_records
		ORDER BY incoming_at DESC, id DESC
		LIMIT 2000`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []localCall
	for rows.Next() {
		var c localCall
		var processed int
		if err := rows.Scan(&c.LocalID, &c.Phone, &c.Name, &c.Type, &c.IncomingAt, &c.DurationSec, &processed); err != nil {
			return nil, err
		}
		c.Processed = processed != 0
		out = append(out, c)
	}
	return out, rows.Err()
}

func (s *Service) loadSyncedCallsLocked() map[string]callSyncState {
	out := make(map[string]callSyncState)
	rows, err := s.db.Query(`SELECT id, db_synced_at, history_synced_at, name, db_sig, hist_sig FROM synced_calls`)
	if err != nil {
		return out
	}
	defer rows.Close()
	for rows.Next() {
		var id string
		var st callSyncState
		if rows.Scan(&id, &st.DBAt, &st.HistAt, &st.Name, &st.DBSig, &st.HistSig) == nil {
			out[id] = st
		}
	}
	return out
}

func (s *Service) saveCallStatesLocked(changed map[string]callSyncState) {
	for id, st := range changed {
		_, _ = s.db.Exec(
			`INSERT INTO synced_calls(id, db_synced_at, history_synced_at, name, db_sig, hist_sig) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
			 ON CONFLICT(id) DO UPDATE SET db_synced_at = excluded.db_synced_at, history_synced_at = excluded.history_synced_at,
			   name = excluded.name, db_sig = excluded.db_sig, hist_sig = excluded.hist_sig`,
			id, st.DBAt, st.HistAt, st.Name, st.DBSig, st.HistSig,
		)
	}
}

func (s *Service) uploadCallsDBLocked(items []localCall) bool {
	if len(items) == 0 {
		return true
	}
	data, err := json.Marshal(items)
	if err != nil {
		return false
	}
	raw, err := s.pgCallLocked(`SELECT api.sync_calls($1, $2::jsonb)`, s.cfg.Token, string(data))
	if err != nil {
		log.Printf("calls sync: db error: %v", err)
		return false
	}
	var res struct {
		Ok    bool   `json:"ok"`
		Error string `json:"error"`
	}
	if json.Unmarshal(raw, &res) != nil || !res.Ok {
		log.Printf("calls sync: db rejected: %s", res.Error)
		return false
	}
	return true
}

func bridgeCallsHistory(url, operator string, items []callHistoryPushItem) map[string]bool {
	accepted := make(map[string]bool)
	if url == "" || len(items) == 0 {
		return accepted
	}
	body, err := json.Marshal(map[string]any{
		"action":   "sync",
		"operator": operator,
		"push":     items,
	})
	if err != nil {
		return accepted
	}
	client := &http.Client{Timeout: 12 * time.Second}
	req, err := http.NewRequest(http.MethodPost, url, bytes.NewReader(body))
	if err != nil {
		log.Printf("call sheet bridge: request error: %v", err)
		return accepted
	}
	req.Header.Set("Content-Type", "application/json")
	resp, err := client.Do(req)
	if err != nil {
		log.Printf("call sheet bridge: %v", err)
		return accepted
	}
	defer resp.Body.Close()
	respBody, _ := io.ReadAll(io.LimitReader(resp.Body, 1<<20))
	var result struct {
		Ok       bool     `json:"ok"`
		Error    string   `json:"error"`
		Accepted []string `json:"accepted"`
	}
	if json.Unmarshal(respBody, &result) != nil || !result.Ok {
		msg := result.Error
		if msg == "" {
			msg = fmt.Sprintf("HTTP %d", resp.StatusCode)
		}
		log.Printf("call sheet bridge: %s", msg)
		return accepted
	}
	for _, id := range result.Accepted {
		if id != "" {
			accepted[id] = true
		}
	}
	return accepted
}

func (s *Service) kvInt64Locked(key string) int64 {
	raw, _ := s.kvGet(key)
	var v int64
	fmt.Sscan(raw, &v)
	return v
}

type cachedCallRow struct {
	ID          string `json:"id"`
	UserID      string `json:"userId"`
	UserName    string `json:"userName"`
	Phone       string `json:"phone"`
	Name        string `json:"name"`
	Type        string `json:"type"`
	IncomingAt  int64  `json:"incomingAt"`
	DurationSec int    `json:"durationSec"`
	Processed   bool   `json:"processed"`
	UpdatedAt   int64  `json:"updatedAt"`
}

// syncSharedCallsLocked догружает в локальную calls_cache только новые/изменённые
// звонки других устройств (api.calls_since); уже полученное навсегда остаётся локально.
// Автоопрос — не чаще раза в 5 минут; force=true (кнопка «Обновить») — сразу.
func (s *Service) syncSharedCallsLocked(force bool) {
	if s.cfg.Token == "" {
		return
	}
	meID, _ := s.snapshotMeLocked()
	if meID == "" {
		return
	}
	now := nowMS()
	if !force && now-s.kvInt64Locked("calls_shared_fetch_at") < 5*60*1000 {
		return
	}
	_ = s.kvSet("calls_shared_fetch_at", fmt.Sprintf("%d", now))
	last := s.kvInt64Locked("calls_shared_since")
	raw, err := s.pgCallLocked(`SELECT api.calls_since($1, $2)`, s.cfg.Token, last)
	if err != nil {
		return
	}
	var res struct {
		Ok    bool            `json:"ok"`
		Calls []cachedCallRow `json:"calls"`
	}
	if json.Unmarshal(raw, &res) != nil || !res.Ok || len(res.Calls) == 0 {
		return
	}
	maxUpdated := last
	for _, c := range res.Calls {
		proc := 0
		if c.Processed {
			proc = 1
		}
		_, _ = s.db.Exec(
			`INSERT INTO calls_cache(id,user_id,user_name,phone,contact_name,call_type,incoming_at,duration_sec,processed,updated_at)
			 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
			 ON CONFLICT(id) DO UPDATE SET user_id=excluded.user_id, user_name=excluded.user_name, phone=excluded.phone,
			   contact_name=excluded.contact_name, call_type=excluded.call_type, incoming_at=excluded.incoming_at,
			   duration_sec=excluded.duration_sec, processed=excluded.processed, updated_at=excluded.updated_at`,
			c.ID, c.UserID, c.UserName, c.Phone, c.Name, c.Type, c.IncomingAt, c.DurationSec, proc, c.UpdatedAt,
		)
		if c.UpdatedAt > maxUpdated {
			maxUpdated = c.UpdatedAt
		}
	}
	if maxUpdated > last {
		_ = s.kvSet("calls_shared_since", fmt.Sprintf("%d", maxUpdated))
	}
}

// snapshotWithCallsLocked подставляет в локальный снимок всю накопленную
// локальную историю звонков (calls_cache), чтобы не терять старые звонки
// и не перезапрашивать их у сервера.
func (s *Service) snapshotWithCallsLocked() json.RawMessage {
	var snap map[string]any
	if json.Unmarshal(s.snapshot, &snap) != nil || snap == nil {
		return s.snapshot
	}
	rows, err := s.db.Query(`SELECT id,user_id,user_name,phone,contact_name,call_type,incoming_at,duration_sec,processed,updated_at
		FROM calls_cache ORDER BY incoming_at DESC, id DESC`)
	if err != nil {
		return s.snapshot
	}
	defer rows.Close()
	calls := make([]cachedCallRow, 0)
	for rows.Next() {
		var c cachedCallRow
		var proc int
		if rows.Scan(&c.ID, &c.UserID, &c.UserName, &c.Phone, &c.Name, &c.Type, &c.IncomingAt, &c.DurationSec, &proc, &c.UpdatedAt) == nil {
			c.Processed = proc != 0
			calls = append(calls, c)
		}
	}
	if len(calls) > 0 {
		snap["calls"] = calls
	}
	b, err := json.Marshal(snap)
	if err != nil {
		return s.snapshot
	}
	return b
}

// syncCallsLocked отправляет новые записи из локальной базы звонков Android
// в облачную БД и в Google Таблицу (через существующий Apps Script, action="sync").
// Всё хранится локально (call_records.db + synced_calls); облако и таблица
// получают только новые/изменённые звонки, партиями и с паузами.
func (s *Service) syncCallsLocked() {
	calls, err := readLocalCalls(s.dataDir)
	if err != nil || len(calls) == 0 {
		return
	}
	operatorID, operatorName := s.snapshotMeLocked()
	if operatorID == "" {
		operatorID = "device"
	}
	if operatorName == "" {
		operatorName = operatorID
	}
	for i := range calls {
		calls[i].ID = callSyncID(operatorID, calls[i].LocalID, calls[i].IncomingAt)
	}
	states := s.loadSyncedCallsLocked()
	changed := make(map[string]callSyncState)
	getState := func(id string) callSyncState {
		if st, ok := changed[id]; ok {
			return st
		}
		return states[id]
	}
	var pendingDB []localCall
	var pendingHist []localCall
	for _, c := range calls {
		if !callShareable(c) {
			continue
		}
		st := states[c.ID]
		sig := callSyncSig(c)
		if st.DBAt == 0 || st.DBSig != sig {
			pendingDB = append(pendingDB, c)
		}
		if strings.TrimSpace(c.Phone) != "" && (st.HistAt == 0 || st.HistSig != sig) {
			pendingHist = append(pendingHist, c)
		}
	}
	now := nowMS()
	const callsBatchLimit = 100
	if len(pendingDB) > callsBatchLimit {
		pendingDB = pendingDB[:callsBatchLimit]
	}
	if len(pendingHist) > callsBatchLimit {
		pendingHist = pendingHist[:callsBatchLimit]
	}
	if len(pendingDB) > 0 && s.uploadCallsDBLocked(pendingDB) {
		for _, c := range pendingDB {
			st := getState(c.ID)
			st.DBAt = now
			st.Name = strings.TrimSpace(c.Name)
			st.DBSig = callSyncSig(c)
			changed[c.ID] = st
		}
	}
	if len(pendingHist) > 0 {
		url := s.bridgeURLLocked()
		if url != "" {
			items := make([]callHistoryPushItem, 0, len(pendingHist))
			for _, c := range pendingHist {
				items = append(items, callHistoryPushItem{
					ID:          c.ID,
					Phone:       strings.TrimSpace(c.Phone),
					Address:     strings.TrimSpace(c.Name),
					District:    "",
					Bottles:     "",
					Comment:     callHistoryComment(c),
					ProcessedAt: c.IncomingAt,
				})
			}
			accepted := bridgeCallsHistory(url, operatorName, items)
			for _, c := range pendingHist {
				if !accepted[c.ID] {
					continue
				}
				st := getState(c.ID)
				st.HistAt = now
				st.Name = strings.TrimSpace(c.Name)
				st.HistSig = callSyncSig(c)
				changed[c.ID] = st
			}
		}
	}
	if len(changed) > 0 {
		s.saveCallStatesLocked(changed)
	}
}
