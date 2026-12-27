-- 0019: активность сотрудников (последний визит/вход, наличие сессии) для отображения «в сети / был / не подключался».

ALTER TABLE sync.users ADD COLUMN IF NOT EXISTS last_seen_at bigint NOT NULL DEFAULT 0;
ALTER TABLE sync.users ADD COLUMN IF NOT EXISTS last_login_at bigint NOT NULL DEFAULT 0;

CREATE OR REPLACE FUNCTION sync.user_json(u sync.users) RETURNS jsonb
LANGUAGE sql STABLE AS $$
    SELECT jsonb_build_object(
        'id', u.id,
        'name', u.name,
        'login', COALESCE(u.login, ''),
        'hasPassword', COALESCE(u.password_hash, '') <> '',
        'roles', to_jsonb(u.roles),
        'permissions', u.permissions,
        'ratePerBottle', u.rate_per_bottle,
        'courierId', u.courier_id,
        'status', u.status,
        'createdAt', u.created_at,
        'updatedAt', u.updated_at,
        'lastSeenAt', COALESCE(u.last_seen_at, 0),
        'lastLoginAt', COALESCE(u.last_login_at, 0),
        'hasSession', EXISTS (SELECT 1 FROM sync.tokens t WHERE t.user_id = u.id)
    )
    || CASE WHEN u.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION sync.require_user(p_token text) RETURNS sync.users
LANGUAGE plpgsql AS $$
DECLARE
    u sync.users;
    v_now bigint := app.now_ms();
BEGIN
    SELECT su.* INTO u
    FROM sync.tokens t
    JOIN sync.users su ON su.id = t.user_id
    WHERE t.token_hash = sync.hash_token(p_token)
      AND su.status = 'approved'
      AND NOT su.deleted
    LIMIT 1;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'требуется авторизация';
    END IF;
    IF COALESCE(u.last_seen_at, 0) < v_now - 5000 THEN
        UPDATE sync.users SET last_seen_at = v_now WHERE id = u.id;
        u.last_seen_at := v_now;
    END IF;
    RETURN u;
END
$$;

CREATE OR REPLACE FUNCTION api.auth_login(p_login text, p_password text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users;
    v_token text;
    v_now bigint := app.now_ms();
    v_login text := app.fold_login(trim(COALESCE(p_login, '')));
BEGIN
    IF v_login = '' THEN
        RAISE EXCEPTION 'неверный логин или пароль';
    END IF;
    SELECT * INTO u FROM sync.users
    WHERE login IS NOT NULL
      AND app.fold_login(login) = v_login
      AND status = 'approved'
      AND NOT deleted
    LIMIT 1;
    IF NOT FOUND OR COALESCE(u.password_hash, '') = '' THEN
        RAISE EXCEPTION 'неверный логин или пароль';
    END IF;
    IF crypt(COALESCE(p_password, ''), u.password_hash) <> u.password_hash THEN
        RAISE EXCEPTION 'неверный логин или пароль';
    END IF;
    v_token := encode(gen_random_bytes(32), 'hex');
    INSERT INTO sync.tokens (token_hash, user_id, created_at)
    VALUES (sync.hash_token(v_token), u.id, v_now);
    UPDATE sync.users SET last_login_at = v_now, last_seen_at = v_now WHERE id = u.id;
    u.last_login_at := v_now;
    u.last_seen_at := v_now;
    RETURN jsonb_build_object('ok', true, 'token', v_token, 'user', sync.user_json(u));
END
$$;

REVOKE ALL ON FUNCTION api.auth_login(text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.auth_login(text, text) TO wd_client;
