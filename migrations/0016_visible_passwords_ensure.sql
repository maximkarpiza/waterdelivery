-- 0016: api.auth_passwords автоматически задаёт новый пароль аккаунтам,
-- у которых пароль был установлен до 0015 (password_plain пуст).

CREATE OR REPLACE FUNCTION api.auth_passwords(p_token text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    r record;
    v_pw text;
    i integer;
BEGIN
    IF NOT sync.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    FOR r IN
        SELECT id FROM sync.users
        WHERE NOT deleted
          AND COALESCE(login, '') <> ''
          AND COALESCE(password_hash, '') <> ''
          AND COALESCE(password_plain, '') = ''
    LOOP
        v_pw := '';
        FOR i IN 1..8 LOOP
            v_pw := v_pw || substr(
                'abcdefghjkmnpqrstuvwxyz23456789',
                1 + floor(random() * 31)::integer,
                1
            );
        END LOOP;
        UPDATE sync.users
        SET password_hash = crypt(v_pw, gen_salt('bf', 10)),
            password_plain = v_pw,
            updated_at = app.now_ms()
        WHERE id = r.id;
    END LOOP;
    RETURN jsonb_build_object(
        'ok', true,
        'passwords', COALESCE((
            SELECT jsonb_object_agg(id, COALESCE(password_plain, ''))
            FROM sync.users
            WHERE NOT deleted
        ), '{}'::jsonb)
    );
END
$$;

REVOKE ALL ON FUNCTION api.auth_passwords(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.auth_passwords(text) TO wd_client;
