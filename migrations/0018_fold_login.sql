-- 0018: регистронезависимый поиск логина для кириллицы.

CREATE OR REPLACE FUNCTION app.fold_login(p text) RETURNS text
LANGUAGE sql IMMUTABLE
AS $$
    SELECT lower(translate(
        COALESCE(p, ''),
        'АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯІЇЄҐ',
        'абвгдеёжзийклмнопрстуфхцчшщъыьэюяіїєґ'
    ))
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
    RETURN jsonb_build_object('ok', true, 'token', v_token, 'user', sync.user_json(u));
END
$$;

REVOKE ALL ON FUNCTION api.auth_login(text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.auth_login(text, text) TO wd_client;
GRANT EXECUTE ON FUNCTION app.fold_login(text) TO wd_client;
