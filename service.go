package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"hash/fnv"
	"net"
	"net/url"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"
	"github.com/jackc/pgx/v5/pgxpool"
	_ "github.com/ncruces/go-sqlite3/driver"

	rsapp "waterdelivery/desktop/internal/routesort/app"
)

const dbProbeTimeout = 4 * time.Second

type Config struct {
	DbURL string `json:"dbUrl"`
	Token string `json:"token"`
}

type State struct {
	ServerURL    string            `json:"serverUrl"`
	HasToken     bool              `json:"hasToken"`
	Snapshot     json.RawMessage   `json:"snapshot"`
	PendingCount int               `json:"pendingCount"`
	LastSyncAt   int64             `json:"lastSyncAt"`
	LastError    string            `json:"lastError"`
	CallDrafts   []json.RawMessage `json:"callDrafts"`
	DraftsRev    int64             `json:"draftsRev"`
}

type outboxRow struct {
	ID     int64
	Entity string
	Data   string
}

// Service — Go-бэкенд приложения Wails (единая база для Windows и Android).
type Service struct {
	mu        sync.Mutex
	dataDir   string
	dbPath    string
	db        *sql.DB
	cfg       Config
	snapshot  json.RawMessage
	history   string
	lastSync  int64
	lastErr   string
	pool      *pgxpool.Pool
	poolURL   string
	routeSort *rsapp.Service
	stopCh    chan struct{}
	closeOnce sync.Once
}

func nowMS() int64 {
	return time.Now().UnixMilli()
}

func errJSON(message string) string {
	b, _ := json.Marshal(map[string]any{"ok": false, "error": message})
	return string(b)
}

func dbErrMessage(err error) string {
	var pgErr *pgconn.PgError
	if errors.As(err, &pgErr) {
		if pgErr.Message != "" {
			return pgErr.Message
		}
	}
	var urlErr *url.Error
	if errors.As(err, &urlErr) && urlErr.Err != nil {
		return urlErr.Err.Error()
	}
	return err.Error()
}

func NewService(dir string) (*Service, error) {
	return newService(dir, true)
}

func newService(dir string, background bool) (*Service, error) {
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return nil, err
	}
	dbPath := filepath.Join(dir, "client_state.db")
	db, err := sql.Open("sqlite3", dbPath)
	if err != nil {
		return nil, err
	}
	db.SetMaxOpenConns(1)
	if _, err := db.Exec(`PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS outbox(id INTEGER PRIMARY KEY AUTOINCREMENT, entity TEXT NOT NULL, data TEXT NOT NULL, created_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS outbox_ops(local_id INTEGER PRIMARY KEY AUTOINCREMENT, op_id TEXT NOT NULL UNIQUE, entity TEXT NOT NULL, entity_id TEXT NOT NULL DEFAULT '', data TEXT NOT NULL, hlc INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS local_audit(id INTEGER PRIMARY KEY AUTOINCREMENT, seq INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL DEFAULT 0, user_id TEXT NOT NULL DEFAULT '', user_name TEXT NOT NULL DEFAULT '', entity TEXT NOT NULL DEFAULT '', entity_id TEXT NOT NULL DEFAULT '', action TEXT NOT NULL DEFAULT '', details TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS auto_call_done(call_id INTEGER PRIMARY KEY);
CREATE TABLE IF NOT EXISTS call_drafts(id TEXT PRIMARY KEY, call_id INTEGER NOT NULL DEFAULT 0, phone TEXT NOT NULL DEFAULT '', day TEXT NOT NULL DEFAULT '', data TEXT NOT NULL, created_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0, edited INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX IF NOT EXISTS idx_call_drafts_call ON call_drafts(phone, day) WHERE call_id > 0;
CREATE TABLE IF NOT EXISTS geocode_cache(query TEXT PRIMARY KEY, lat REAL NOT NULL, lon REAL NOT NULL, label TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS synced_calls(id TEXT PRIMARY KEY, db_synced_at INTEGER NOT NULL DEFAULT 0, history_synced_at INTEGER NOT NULL DEFAULT 0, name TEXT NOT NULL DEFAULT '', db_sig TEXT NOT NULL DEFAULT '', hist_sig TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS calls_cache(id TEXT PRIMARY KEY, user_id TEXT NOT NULL DEFAULT '', user_name TEXT NOT NULL DEFAULT '', phone TEXT NOT NULL DEFAULT '', contact_name TEXT NOT NULL DEFAULT '', call_type TEXT NOT NULL DEFAULT '', incoming_at INTEGER NOT NULL DEFAULT 0, duration_sec INTEGER NOT NULL DEFAULT 0, processed INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0);`); err != nil {
		db.Close()
		return nil, err
	}
	_, _ = db.Exec(`ALTER TABLE synced_calls ADD COLUMN name TEXT NOT NULL DEFAULT ''`)
	_, _ = db.Exec(`ALTER TABLE synced_calls ADD COLUMN db_sig TEXT NOT NULL DEFAULT ''`)
	_, _ = db.Exec(`ALTER TABLE synced_calls ADD COLUMN hist_sig TEXT NOT NULL DEFAULT ''`)
	_, _ = db.Exec(`ALTER TABLE call_drafts ADD COLUMN edited INTEGER NOT NULL DEFAULT 0`)
	_, _ = db.Exec(`CREATE INDEX IF NOT EXISTS outbox_ops_created_idx ON outbox_ops(local_id)`)
	s := &Service{dataDir: dir, dbPath: dbPath, db: db, stopCh: make(chan struct{})}
	if runtime.GOOS != "android" {
		if rs, rsErr := rsapp.New(filepath.Join(dir, "routesort")); rsErr == nil {
			s.routeSort = rs
		}
	}
	if raw, err := s.kvGet("config"); err == nil && raw != "" {
		_ = json.Unmarshal([]byte(raw), &s.cfg)
	}
	if raw, err := s.kvGet("snapshot"); err == nil && strings.TrimSpace(raw) != "" && json.Valid([]byte(raw)) {
		s.snapshot = json.RawMessage(raw)
	}
	if raw, err := s.kvGet("history"); err == nil {
		s.history = raw
	}
	if raw, err := s.kvGet("lastSync"); err == nil && raw != "" {
		fmt.Sscan(raw, &s.lastSync)
	}
	if background {
		go s.backgroundSync()
	}
	return s, nil
}

func (s *Service) Close() {
	s.closeOnce.Do(func() {
		close(s.stopCh)
		s.mu.Lock()
		defer s.mu.Unlock()
		if s.pool != nil {
			s.pool.Close()
			s.pool = nil
		}
		if s.routeSort != nil {
			_ = s.routeSort.Close()
			s.routeSort = nil
		}
		_ = s.db.Close()
	})
}

func (s *Service) kvGet(key string) (string, error) {
	var v string
	err := s.db.QueryRow(`SELECT value FROM kv WHERE key = ?1`, key).Scan(&v)
	if errors.Is(err, sql.ErrNoRows) {
		return "", nil
	}
	return v, err
}

func (s *Service) kvSet(key, value string) error {
	_, err := s.db.Exec(`INSERT INTO kv(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value`, key, value)
	return err
}

func (s *Service) saveConfigLocked() {
	b, _ := json.Marshal(map[string]string{"dbUrl": s.cfg.DbURL, "token": s.cfg.Token})
	_ = s.kvSet("config", string(b))
}

// setTokenLocked меняет токен доступа; при смене пользователя локальные
// рабочие данные и очередь очищаются.
func (s *Service) setTokenLocked(token string) {
	token = strings.TrimSpace(token)
	if s.cfg.Token != token {
		s.resetLocalBusinessLocked()
	}
	s.cfg.Token = token
	s.saveConfigLocked()
}

func (s *Service) pendingCountLocked() int {
	var n int
	_ = s.db.QueryRow(`SELECT COUNT(*) FROM outbox_ops`).Scan(&n)
	return n
}

func (s *Service) stateLocked() State {
	var snap json.RawMessage
	if len(s.snapshot) > 0 {
		if s.pendingCountLocked() > 0 {
			state := s.currentStateLocked()
			if b, err := json.Marshal(state); err == nil {
				snap = b
			}
		} else {
			snap = s.snapshotWithCallsLocked()
		}
	}
	return State{
		ServerURL:    s.cfg.DbURL,
		HasToken:     s.cfg.Token != "",
		Snapshot:     snap,
		PendingCount: s.pendingCountLocked(),
		LastSyncAt:   s.lastSync,
		LastError:    s.lastErr,
		CallDrafts:   s.callDraftsLocked(),
		DraftsRev:    s.callDraftsRevLocked(),
	}
}

func (s *Service) stateJSONLocked() string {
	b, _ := json.Marshal(s.stateLocked())
	return string(b)
}

func (s *Service) resolvedURLLocked() string {
	urls := s.candidateURLsLocked()
	if len(urls) == 0 {
		return ""
	}
	return urls[0]
}

// candidateURLsLocked возвращает адреса БД для подключения: основной и
// зеркальный amvera.dev/amvera.tech (если применимо).
func (s *Service) candidateURLsLocked() []string {
	base := strings.TrimSpace(s.cfg.DbURL)
	if !strings.HasPrefix(base, "postgres://") && !strings.HasPrefix(base, "postgresql://") {
		base = strings.TrimSpace(os.Getenv("WD_DB_URL"))
		if base == "" {
			base = strings.TrimSpace(defaultDBURL)
		}
	}
	if base == "" {
		return nil
	}
	urls := []string{base}
	if alt := alternateAmveraURL(base); alt != "" && alt != base {
		urls = append(urls, alt)
	}
	return urls
}

func alternateAmveraURL(raw string) string {
	u, err := url.Parse(raw)
	if err != nil || u.Host == "" {
		return ""
	}
	host := u.Hostname()
	port := u.Port()
	var altHost string
	switch {
	case strings.HasSuffix(host, ".amvera.dev"):
		altHost = strings.TrimSuffix(host, ".amvera.dev") + ".amvera.tech"
	case strings.HasSuffix(host, ".amvera.tech"):
		altHost = strings.TrimSuffix(host, ".amvera.tech") + ".amvera.dev"
	default:
		return ""
	}
	if port != "" {
		altHost = net.JoinHostPort(altHost, port)
	}
	u.Host = altHost
	return u.String()
}

// pickWorkingURL проверяет адреса параллельно и возвращает первый успешно
// подключившийся (с учётом авторизации и TLS).
func pickWorkingURL(urls []string) (string, error) {
	if len(urls) == 0 {
		return "", errors.New("не настроено подключение к базе данных")
	}
	if len(urls) == 1 {
		return urls[0], nil
	}
	type probeResult struct {
		url string
		err error
	}
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()
	results := make(chan probeResult, len(urls))
	for _, u := range urls {
		go func(u string) {
			pctx, pcancel := context.WithTimeout(ctx, dbProbeTimeout)
			defer pcancel()
			conn, err := pgx.Connect(pctx, u)
			if err == nil {
				cctx, ccancel := context.WithTimeout(context.Background(), time.Second)
				_ = conn.Close(cctx)
				ccancel()
			}
			results <- probeResult{url: u, err: err}
		}(u)
	}
	var errs []string
	for range urls {
		res := <-results
		if res.err == nil {
			cancel()
			return res.url, nil
		}
		errs = append(errs, dbErrMessage(res.err))
	}
	return "", errors.New(strings.Join(errs, "; "))
}

func (s *Service) resetPoolLocked() {
	if s.pool != nil {
		s.pool.Close()
		s.pool = nil
	}
	s.poolURL = ""
}

func isPGServerError(err error) bool {
	var pgErr *pgconn.PgError
	return errors.As(err, &pgErr)
}

func (s *Service) ensurePoolLocked() (*pgxpool.Pool, error) {
	urls := s.candidateURLsLocked()
	if len(urls) == 0 {
		return nil, errors.New("не настроено подключение к базе данных")
	}
	if s.pool != nil {
		return s.pool, nil
	}
	pgURL, err := pickWorkingURL(urls)
	if err != nil {
		return nil, err
	}
	cfg, err := pgxpool.ParseConfig(pgURL)
	if err != nil {
		return nil, err
	}
	cfg.MaxConns = 2
	cfg.MinConns = 0
	cfg.MaxConnIdleTime = 5 * time.Minute
	cfg.ConnConfig.ConnectTimeout = 15 * time.Second
	ctx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
	defer cancel()
	pool, err := pgxpool.NewWithConfig(ctx, cfg)
	if err != nil {
		return nil, err
	}
	if err := pool.Ping(ctx); err != nil {
		pool.Close()
		return nil, err
	}
	_ = s.kvSet("dbUrlResolved", pgURL)
	if s.pool != nil {
		s.pool.Close()
	}
	s.pool = pool
	s.poolURL = pgURL
	return pool, nil
}

func (s *Service) pgCallLocked(sqlText string, args ...any) (json.RawMessage, error) {
	pool, err := s.ensurePoolLocked()
	if err != nil {
		return nil, err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 45*time.Second)
	defer cancel()
	var raw []byte
	if err := pool.QueryRow(ctx, sqlText, args...).Scan(&raw); err != nil {
		if !isPGServerError(err) {
			s.resetPoolLocked()
		}
		return nil, err
	}
	return json.RawMessage(raw), nil
}

func (s *Service) backgroundSync() {
	select {
	case <-time.After(500 * time.Millisecond):
	case <-s.stopCh:
		return
	}
	for {
		s.mu.Lock()
		if s.cfg.Token != "" {
			s.syncLocked()
		}
		s.mu.Unlock()
		select {
		case <-time.After(30 * time.Second):
		case <-s.stopCh:
			return
		}
	}
}

func (s *Service) syncLocked() bool {
	return s.syncJournalLocked()
}

// RefreshCalls — принудительное обновление общей истории звонков (кнопка «Обновить»).
func (s *Service) RefreshCalls() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.cfg.Token != "" {
		s.syncSharedCallsLocked(true)
	}
	return s.stateJSONLocked()
}

// notifySnapshotChanges — уведомления Android при синхронизации (реализуются в android-файле).
func (s *Service) notifySnapshotChanges(old, new json.RawMessage) {
	_ = old
	_ = new
}

func (s *Service) refreshNativeWidgets() {}

// ---------- Публичные методы сервиса (биндинги Wails) ----------

func (s *Service) GetState() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.stateJSONLocked()
}

// GetStateStamp возвращает лёгкую метку состояния (без снимка), чтобы
// фронтенд не запрашивал и не парсил весь снимок каждые 4 секунды.
func (s *Service) GetStateStamp() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	h := fnv.New64a()
	_, _ = h.Write(s.snapshot)
	b, _ := json.Marshal(map[string]any{
		"hasToken":     s.cfg.Token != "",
		"pendingCount": s.pendingCountLocked(),
		"lastSyncAt":   s.lastSync,
		"lastError":    s.lastErr,
		"snapLen":      len(s.snapshot),
		"snapHash":     h.Sum64(),
		"draftsRev":    s.callDraftsRevLocked(),
	})
	return string(b)
}

func (s *Service) SetServer(serverURL string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.cfg.DbURL = strings.TrimRight(strings.TrimSpace(serverURL), "/")
	s.resetPoolLocked()
	s.saveConfigLocked()
	return s.stateJSONLocked()
}

func (s *Service) RequestAccess(name, device, platform string) string {
	_ = name
	_ = device
	_ = platform
	return errJSON("вход по логину и паролю, заявки отключены")
}

func (s *Service) PollAccess(userID, pollToken string) string {
	_ = userID
	_ = pollToken
	return errJSON("вход по логину и паролю, заявки отключены")
}

// Login — вход сотрудника (или администратора) по логину и паролю.
func (s *Service) Login(login, password string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.loginLocked(login, password)
}

func (s *Service) AdminLoginPassword(login, password string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.loginLocked(login, password)
}

func (s *Service) AdminLogin(token string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	token = strings.TrimSpace(token)
	if token == "" {
		s.cfg.Token = ""
		s.saveConfigLocked()
		s.lastErr = "токен пуст"
		return s.stateJSONLocked()
	}
	s.setTokenLocked(token)
	s.syncLocked()
	return s.stateJSONLocked()
}

func (s *Service) Logout() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	token := s.cfg.Token
	s.setTokenLocked("")
	s.lastErr = ""
	if token != "" && s.pool != nil {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		var raw []byte
		_ = s.pool.QueryRow(ctx, `SELECT api.auth_logout($1)`, token).Scan(&raw)
		cancel()
	}
	return s.stateJSONLocked()
}

func (s *Service) Sync() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.syncLocked()
	return s.stateJSONLocked()
}

func (s *Service) Mutate(entity, data string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var obj map[string]any
	if err := json.Unmarshal([]byte(data), &obj); err != nil || obj == nil {
		s.lastErr = "некорректные данные мутации"
		return s.stateJSONLocked()
	}
	if entity == "user" || entity == "user_create" {
		s.mutateUserLocked(entity, obj)
		return s.stateJSONLocked()
	}
	if err := s.enqueueMutationLocked(entity, obj); err != nil {
		s.lastErr = err.Error()
		return s.stateJSONLocked()
	}
	if s.cfg.Token != "" {
		s.syncLocked()
	}
	return s.stateJSONLocked()
}

func (s *Service) MutateBatch(mutationsJSON string) string {
	s.mu.Lock()
	defer s.mu.Unlock()
	var list []struct {
		Entity string          `json:"entity"`
		Data   json.RawMessage `json:"data"`
	}
	if err := json.Unmarshal([]byte(mutationsJSON), &list); err != nil {
		s.lastErr = "некорректные данные мутаций"
		return s.stateJSONLocked()
	}
	for _, item := range list {
		if item.Entity == "" || len(item.Data) == 0 || string(item.Data) == "null" {
			continue
		}
		var obj map[string]any
		if json.Unmarshal(item.Data, &obj) != nil || obj == nil {
			continue
		}
		if item.Entity == "user" || item.Entity == "user_create" {
			s.mutateUserLocked(item.Entity, obj)
			continue
		}
		if err := s.enqueueMutationLocked(item.Entity, obj); err != nil {
			s.lastErr = err.Error()
			return s.stateJSONLocked()
		}
	}
	if s.cfg.Token != "" {
		s.syncLocked()
	}
	return s.stateJSONLocked()
}

func (s *Service) History() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.history == "" {
		return `{"ok":true,"orders":[]}`
	}
	return s.history
}

func (s *Service) RefreshHistory() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.cfg.Token == "" {
		return errJSON("нет доступа")
	}
	return s.refreshHistoryLocalLocked()
}

func (s *Service) AdminRequests() string {
	return `{"ok":true,"requests":[]}`
}

func (s *Service) AdminApprove(data string) string {
	_ = data
	return errJSON("заявки на доступ отключены: администратор создаёт сотрудника с логином и паролем")
}

func (s *Service) AdminReject(userID string) string {
	_ = userID
	return errJSON("заявки на доступ отключены")
}

func (s *Service) AdminPasswordStatus() string {
	return `{"ok":true,"hasPassword":true,"unlocked":true}`
}

func (s *Service) AdminSetPassword(password string) string {
	_ = password
	return `{"ok":true}`
}

func (s *Service) AdminUnlock(password string) string {
	_ = password
	return `{"ok":true}`
}

func (s *Service) AuditLog() string {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.auditLogLocalLocked()
}

func (s *Service) RoutePlan(body string) string {
	s.mu.Lock()
	snap := append(json.RawMessage(nil), s.snapshot...)
	db := s.db
	s.mu.Unlock()
	return s.routePlan(snap, db, body)
}
