-- 0020: совместимость api.auth_login со старыми версиями приложений:
-- если пришёл не ключ, а пароль — сервер сам выводит ключ PBKDF2-HMAC-SHA256
-- (salt = 'wd-auth-v1:' || fold_login(логин), 50 000 итераций, 32 байта).

CREATE OR REPLACE FUNCTION app.derive_auth_key_legacy(p_login text, p_password text) RETURNS text
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    v_pw bytea := convert_to(COALESCE(p_password, ''), 'UTF8');
    v_msg bytea := convert_to('wd-auth-v1:' || app.fold_login(trim(COALESCE(p_login, ''))), 'UTF8') || '\x00000001'::bytea;
    v_u bytea := hmac(v_msg, v_pw, 'sha256');
    v_t bytea := v_u;
    i integer;
    j integer;
BEGIN
    FOR i IN 2..50000 LOOP
        v_u := hmac(v_u, v_pw, 'sha256');
        FOR j IN 0..31 LOOP
            v_t := set_byte(v_t, j, get_byte(v_t, j) # get_byte(v_u, j));
        END LOOP;
    END LOOP;
    RETURN encode(v_t, 'hex');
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
        -- старый клиент прислал пароль открытым текстом: выводим ключ на сервере
        IF crypt(app.derive_auth_key_legacy(v_login, p_password), u.password_hash) <> u.password_hash THEN
            RAISE EXCEPTION 'неверный логин или пароль';
        END IF;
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

REVOKE ALL ON FUNCTION app.derive_auth_key_legacy(text, text) FROM PUBLIC;
REVOKE ALL ON FUNCTION api.auth_login(text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.auth_login(text, text) TO wd_client;
