-- 0017: клиентский ключ (KDF) вместо пароля на сервере + шифрованный vault паролей.

ALTER TABLE sync.users ADD COLUMN IF NOT EXISTS password_enc text NOT NULL DEFAULT '';
ALTER TABLE sync.users ADD COLUMN IF NOT EXISTS key_wrap text NOT NULL DEFAULT '';

CREATE OR REPLACE FUNCTION api.auth_create_user(p_token text, p_data jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    v_id text;
    v_login text;
    v_password text;
    v_name text;
    v_roles text[];
    v_perms jsonb;
    v_now bigint := app.now_ms();
    v_created sync.users;
BEGIN
    IF NOT sync.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF p_data IS NULL OR jsonb_typeof(p_data) <> 'object' THEN
        RAISE EXCEPTION 'некорректные данные';
    END IF;
    v_id := trim(app.jtext(p_data, 'id'));
    IF v_id = '' THEN
        v_id := app.new_id('u');
    END IF;
    IF EXISTS (SELECT 1 FROM sync.users WHERE id = v_id) THEN
        RAISE EXCEPTION 'пользователь уже существует';
    END IF;
    v_login := lower(trim(app.jtext(p_data, 'login')));
    IF v_login = '' THEN
        RAISE EXCEPTION 'укажите имя';
    END IF;
    IF EXISTS (SELECT 1 FROM sync.users WHERE login IS NOT NULL AND lower(trim(login)) = v_login AND NOT deleted) THEN
        RAISE EXCEPTION 'имя уже занято';
    END IF;
    v_password := app.jtext(p_data, 'password');
    IF length(v_password) < 4 THEN
        RAISE EXCEPTION 'некорректный ключ';
    END IF;
    v_name := trim(app.jtext(p_data, 'name'));
    IF v_name = '' THEN
        RAISE EXCEPTION 'укажите имя';
    END IF;
    v_roles := app.jtext_array(p_data, 'roles');
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        RAISE EXCEPTION 'выберите хотя бы одну роль';
    END IF;
    IF EXISTS (
        SELECT 1 FROM unnest(v_roles) r
        WHERE r NOT IN ('admin', 'dispatcher', 'courier', 'helper')
    ) THEN
        RAISE EXCEPTION 'неизвестная роль';
    END IF;
    IF p_data ? 'permissions' AND jsonb_typeof(p_data -> 'permissions') = 'object' THEN
        v_perms := p_data -> 'permissions';
    ELSE
        v_perms := '{"show_phone":true}'::jsonb;
    END IF;
    INSERT INTO sync.users (
        id, login, password_hash, password_plain, password_enc, key_wrap, name, roles, permissions, rate_per_bottle,
        courier_id, status, created_at, updated_at, deleted
    ) VALUES (
        v_id, v_login, crypt(v_password, gen_salt('bf', 10)), '', COALESCE(app.jtext(p_data, 'passwordEnc'), ''), COALESCE(app.jtext(p_data, 'keyWrap'), ''), v_name, v_roles, v_perms,
        app.jfloat(p_data, 'ratePerBottle'), app.jtext(p_data, 'courierId'),
        'approved', v_now, v_now, false
    )
    RETURNING * INTO v_created;
    RETURN jsonb_build_object('ok', true, 'user', sync.user_json(v_created));
END
$$;

CREATE OR REPLACE FUNCTION api.auth_update_user(p_token text, p_id text, p_data jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    target sync.users;
    v_roles text[];
    v_perms jsonb;
    v_name text;
    v_login text;
    v_password text;
    v_pass_hash text;
    v_pass_enc text;
    v_key_wrap text;
    v_rate double precision;
    v_courier text;
    v_status text;
    v_deleted boolean;
    v_reset boolean;
    v_now bigint := app.now_ms();
    v_updated sync.users;
BEGIN
    IF NOT sync.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF p_data IS NULL OR jsonb_typeof(p_data) <> 'object' THEN
        RAISE EXCEPTION 'некорректные данные';
    END IF;
    IF NOT sync.is_admin(u) THEN
        IF NOT (p_data ? 'ratePerBottle') OR EXISTS (
            SELECT 1 FROM jsonb_object_keys(p_data) k
            WHERE k NOT IN ('id', 'ratePerBottle', 'updatedAt')
        ) THEN
            RAISE EXCEPTION 'диспетчер может менять только ставку за бутыль';
        END IF;
    END IF;
    SELECT * INTO target FROM sync.users WHERE id = p_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'пользователь не найден';
    END IF;
    v_deleted := app.jbool(p_data, 'deleted');
    v_reset := app.jbool(p_data, 'resetSession');
    IF (v_deleted OR v_reset) AND target.id = 'u-admin' THEN
        RAISE EXCEPTION 'главного администратора нельзя удалить или сбросить';
    END IF;
    IF v_deleted AND target.id = u.id THEN
        RAISE EXCEPTION 'нельзя удалить себя';
    END IF;
    IF p_data ? 'roles' THEN
        v_roles := app.jtext_array(p_data, 'roles');
    ELSE
        v_roles := target.roles;
    END IF;
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        v_roles := target.roles;
    END IF;
    IF EXISTS (
        SELECT 1 FROM unnest(v_roles) r
        WHERE r NOT IN ('admin', 'dispatcher', 'courier', 'helper')
    ) THEN
        RAISE EXCEPTION 'неизвестная роль';
    END IF;
    IF target.id = 'u-admin' AND NOT ('admin' = ANY(v_roles)) THEN
        RAISE EXCEPTION 'нельзя снять роль администратора с главного администратора';
    END IF;
    IF target.id = u.id AND NOT ('admin' = ANY(v_roles)) THEN
        RAISE EXCEPTION 'нельзя снять роль администратора с себя';
    END IF;
    IF p_data ? 'permissions' AND jsonb_typeof(p_data -> 'permissions') = 'object' THEN
        v_perms := p_data -> 'permissions';
    ELSE
        v_perms := target.permissions;
    END IF;
    v_name := COALESCE(NULLIF(trim(app.jtext(p_data, 'name')), ''), target.name);
    v_login := target.login;
    IF p_data ? 'login' THEN
        v_login := NULLIF(lower(trim(app.jtext(p_data, 'login'))), '');
        IF v_login IS NOT NULL AND EXISTS (
            SELECT 1 FROM sync.users
            WHERE id <> target.id AND login IS NOT NULL AND lower(trim(login)) = v_login AND NOT deleted
        ) THEN
            RAISE EXCEPTION 'имя уже занято';
        END IF;
    END IF;
    v_pass_hash := target.password_hash;
    v_pass_enc := target.password_enc;
    v_key_wrap := target.key_wrap;
    v_password := app.jtext(p_data, 'password');
    IF v_password <> '' THEN
        IF length(v_password) < 4 THEN
            RAISE EXCEPTION 'некорректный ключ';
        END IF;
        v_pass_hash := crypt(v_password, gen_salt('bf', 10));
    END IF;
    IF p_data ? 'passwordEnc' THEN
        v_pass_enc := COALESCE(app.jtext(p_data, 'passwordEnc'), '');
    END IF;
    IF p_data ? 'keyWrap' THEN
        v_key_wrap := COALESCE(app.jtext(p_data, 'keyWrap'), '');
    END IF;
    v_rate := target.rate_per_bottle;
    IF p_data ? 'ratePerBottle' AND jsonb_typeof(p_data -> 'ratePerBottle') <> 'null' THEN
        v_rate := app.jfloat(p_data, 'ratePerBottle');
    END IF;
    v_courier := target.courier_id;
    IF p_data ? 'courierId' AND jsonb_typeof(p_data -> 'courierId') <> 'null' THEN
        v_courier := app.jtext(p_data, 'courierId');
    END IF;
    v_status := COALESCE(NULLIF(app.jtext(p_data, 'status'), ''), target.status);
    UPDATE sync.users SET
        name = v_name,
        login = v_login,
        password_hash = v_pass_hash,
        password_plain = '',
        password_enc = v_pass_enc,
        key_wrap = v_key_wrap,
        roles = v_roles,
        permissions = v_perms,
        rate_per_bottle = v_rate,
        courier_id = v_courier,
        status = v_status,
        deleted = (v_deleted OR target.deleted),
        updated_at = v_now
    WHERE id = target.id
    RETURNING * INTO v_updated;
    IF v_reset OR v_deleted THEN
        DELETE FROM sync.tokens WHERE user_id = target.id;
    END IF;
    RETURN jsonb_build_object('ok', true, 'user', sync.user_json(v_updated));
END
$$;

CREATE OR REPLACE FUNCTION api.auth_vault(p_token text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
BEGIN
    IF NOT sync.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    RETURN jsonb_build_object(
        'ok', true,
        'wraps', COALESCE((
            SELECT jsonb_object_agg(id, key_wrap) FROM sync.users
            WHERE NOT deleted AND COALESCE(key_wrap, '') <> ''
        ), '{}'::jsonb),
        'passwords', COALESCE((
            SELECT jsonb_object_agg(id, password_enc) FROM sync.users
            WHERE NOT deleted AND COALESCE(password_enc, '') <> ''
        ), '{}'::jsonb)
    );
END
$$;

REVOKE ALL ON FUNCTION api.auth_create_user(text, jsonb), api.auth_update_user(text, text, jsonb), api.auth_vault(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.auth_create_user(text, jsonb), api.auth_update_user(text, text, jsonb), api.auth_vault(text) TO wd_client;
