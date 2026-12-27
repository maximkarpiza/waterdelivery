-- Администраторы среди сотрудников: индивидуальный пароль для админских
-- действий, удаление сотрудников (мягкое) и сброс их сессий/устройств.
ALTER TABLE app.users
    ADD COLUMN IF NOT EXISTS admin_password_hash text NOT NULL DEFAULT '';
ALTER TABLE app.users
    ADD COLUMN IF NOT EXISTS admin_unlocked_until bigint NOT NULL DEFAULT 0;

CREATE OR REPLACE FUNCTION app.admin_unlocked(u app.users) RETURNS boolean
LANGUAGE sql STABLE AS $$
    SELECT app.is_admin(u) AND u.admin_unlocked_until > app.now_ms()
$$;

CREATE OR REPLACE FUNCTION app.require_admin_unlocked(p_token text) RETURNS app.users
LANGUAGE plpgsql STABLE AS $$
DECLARE
    u app.users;
BEGIN
    u := app.require_user(p_token);
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF u.admin_unlocked_until <= app.now_ms() THEN
        RAISE EXCEPTION 'admin_password_required';
    END IF;
    RETURN u;
END
$$;

-- ---------- Пароль администратора ----------

CREATE OR REPLACE FUNCTION api.admin_password_status(p_token text) RETURNS jsonb
LANGUAGE plpgsql STABLE SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_user(p_token);
BEGIN
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    RETURN jsonb_build_object(
        'ok', true,
        'hasPassword', COALESCE(u.admin_password_hash, '') <> '',
        'unlocked', u.admin_unlocked_until > app.now_ms()
    );
END
$$;

CREATE OR REPLACE FUNCTION api.admin_set_password(p_token text, p_new_password text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_user(p_token);
    v_pwd text := COALESCE(p_new_password, '');
    v_now bigint := app.now_ms();
    v_ttl bigint := 2592000000;
BEGIN
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF COALESCE(u.admin_password_hash, '') <> '' AND u.admin_unlocked_until <= v_now THEN
        RAISE EXCEPTION 'admin_password_required';
    END IF;
    IF length(v_pwd) < 4 THEN
        RAISE EXCEPTION 'пароль должен быть не короче 4 символов';
    END IF;
    UPDATE app.users
    SET admin_password_hash = crypt(v_pwd, gen_salt('bf', 10)),
        admin_unlocked_until = v_now + v_ttl,
        updated_at = v_now
    WHERE id = u.id;
    PERFORM app.audit(u.id, u.name, 'auth', u.id, 'admin-password-set', '');
    RETURN jsonb_build_object('ok', true, 'unlockedUntil', v_now + v_ttl);
END
$$;

CREATE OR REPLACE FUNCTION api.admin_unlock(p_token text, p_password text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_user(p_token);
    v_now bigint := app.now_ms();
    v_ttl bigint := 2592000000;
BEGIN
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF COALESCE(u.admin_password_hash, '') = '' THEN
        RAISE EXCEPTION 'пароль администратора ещё не задан';
    END IF;
    IF crypt(COALESCE(p_password, ''), u.admin_password_hash) <> u.admin_password_hash THEN
        RAISE EXCEPTION 'неверный пароль администратора';
    END IF;
    UPDATE app.users
    SET admin_unlocked_until = v_now + v_ttl,
        updated_at = v_now
    WHERE id = u.id;
    PERFORM app.audit(u.id, u.name, 'auth', u.id, 'admin-unlock', '');
    RETURN jsonb_build_object('ok', true, 'unlockedUntil', v_now + v_ttl);
END
$$;

-- ---------- Вход/сессии ----------

CREATE OR REPLACE FUNCTION api.login_admin(p_login text, p_password text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    v_hash text;
    v_user app.users;
    v_token text;
    v_now bigint := app.now_ms();
BEGIN
    SELECT password_hash INTO v_hash FROM app.admin_auth WHERE login = trim(COALESCE(p_login, ''));
    IF v_hash IS NULL OR crypt(COALESCE(p_password, ''), v_hash) <> v_hash THEN
        RAISE EXCEPTION 'неверный логин или пароль';
    END IF;
    SELECT * INTO v_user FROM app.users
    WHERE 'admin' = ANY(roles) AND NOT deleted
    ORDER BY CASE WHEN id = 'u-admin' THEN 0 ELSE 1 END, created_at
    LIMIT 1;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'учётная запись администратора не найдена';
    END IF;
    v_token := encode(gen_random_bytes(20), 'hex');
    UPDATE app.users
    SET token_hash = app.hash_token(v_token),
        admin_unlocked_until = v_now + 2592000000,
        updated_at = v_now
    WHERE id = v_user.id;
    v_user.token_hash := app.hash_token(v_token);
    v_user.updated_at := v_now;
    v_user.admin_unlocked_until := v_now + 2592000000;
    PERFORM app.audit(v_user.id, v_user.name, 'auth', v_user.id, 'admin-login', '');
    RETURN jsonb_build_object('ok', true, 'token', v_token, 'me', app.user_json(v_user));
END
$$;

CREATE OR REPLACE FUNCTION api.request_access(p_name text, p_device text, p_platform text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    v_name text := trim(COALESCE(p_name, ''));
    v_now bigint := app.now_ms();
    v_poll text := encode(gen_random_bytes(16), 'hex');
    existing app.users;
    v_id text;
BEGIN
    IF v_name = '' THEN
        RAISE EXCEPTION 'укажите имя';
    END IF;
    SELECT * INTO existing FROM app.users
    WHERE status = 'approved' AND NOT deleted
      AND id <> 'u-admin'
      AND lower(trim(name)) = lower(v_name)
    ORDER BY created_at
    LIMIT 1;
    IF FOUND THEN
        UPDATE app.users
        SET poll_token_hash = app.hash_token(v_poll), device = COALESCE(p_device, ''),
            platform = COALESCE(p_platform, ''), updated_at = v_now
        WHERE id = existing.id;
        PERFORM app.audit('', v_name, 'access', existing.id, 'auto-bind', COALESCE(p_platform, ''));
        RETURN jsonb_build_object('ok', true, 'userId', existing.id, 'pollToken', v_poll);
    END IF;
    v_id := app.new_id('u');
    INSERT INTO app.users (id, name, roles, permissions, status, poll_token_hash, device, platform,
        created_at, updated_at, deleted)
    VALUES (v_id, v_name, ARRAY['dispatcher'], '{"show_phone":true}'::jsonb, 'pending',
        app.hash_token(v_poll), COALESCE(p_device, ''), COALESCE(p_platform, ''), v_now, v_now, false);
    PERFORM app.audit('', v_name, 'access', v_id, 'request', COALESCE(p_platform, ''));
    RETURN jsonb_build_object('ok', true, 'userId', v_id, 'pollToken', v_poll);
END
$$;

CREATE OR REPLACE FUNCTION api.poll_access(p_user_id text, p_poll_token text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users;
    v_token text;
BEGIN
    SELECT * INTO u FROM app.users
    WHERE id = COALESCE(p_user_id, '')
      AND poll_token_hash = app.hash_token(COALESCE(p_poll_token, ''))
      AND poll_token_hash <> ''
    LIMIT 1;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'заявка не найдена';
    END IF;
    IF u.status = 'approved' AND NOT u.deleted THEN
        v_token := encode(gen_random_bytes(20), 'hex');
        UPDATE app.users
        SET token_hash = app.hash_token(v_token),
            admin_unlocked_until = 0,
            updated_at = app.now_ms()
        WHERE id = u.id;
        u.token_hash := app.hash_token(v_token);
        u.admin_unlocked_until := 0;
        RETURN jsonb_build_object('ok', true, 'status', 'approved', 'token', v_token, 'me', app.user_json(u));
    END IF;
    IF u.status IN ('revoked', 'rejected') OR u.deleted THEN
        RETURN jsonb_build_object('ok', true, 'status', 'rejected');
    END IF;
    RETURN jsonb_build_object('ok', true, 'status', 'pending');
END
$$;

-- ---------- Админские API ----------

CREATE OR REPLACE FUNCTION api.admin_requests(p_token text) RETURNS jsonb
LANGUAGE plpgsql STABLE SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_admin_unlocked(p_token);
BEGIN
    RETURN jsonb_build_object('ok', true, 'requests', COALESCE((
        SELECT jsonb_agg(app.user_json(x) ORDER BY x.created_at)
        FROM app.users x WHERE x.status = 'pending' AND NOT x.deleted
    ), '[]'::jsonb));
END
$$;

CREATE OR REPLACE FUNCTION api.admin_approve(p_token text, p_payload jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_admin_unlocked(p_token);
    v_id text := app.jtext(p_payload, 'userId');
    target app.users;
    v_roles text[];
    v_perms jsonb;
    v_name text;
    v_rate double precision;
    v_courier text;
    v_now bigint := app.now_ms();
BEGIN
    IF v_id = '' THEN
        RAISE EXCEPTION 'неверный запрос';
    END IF;
    SELECT * INTO target FROM app.users WHERE id = v_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'пользователь не найден';
    END IF;
    v_roles := app.jtext_array(p_payload, 'roles');
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        v_roles := target.roles;
    END IF;
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        v_roles := ARRAY['dispatcher'];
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
    IF p_payload ? 'permissions' AND jsonb_typeof(p_payload -> 'permissions') = 'object' THEN
        v_perms := p_payload -> 'permissions';
    ELSE
        v_perms := target.permissions;
    END IF;
    v_name := NULLIF(trim(app.jtext(p_payload, 'name')), '');
    v_name := COALESCE(v_name, target.name);
    v_rate := app.jfloat(p_payload, 'ratePerBottle');
    IF v_rate = 0 THEN
        v_rate := target.rate_per_bottle;
    END IF;
    v_courier := app.jtext(p_payload, 'courierId');
    IF v_courier = '' THEN
        v_courier := target.courier_id;
    END IF;
    UPDATE app.users SET
        name = v_name, roles = v_roles, permissions = v_perms, rate_per_bottle = v_rate,
        courier_id = v_courier, status = 'approved',
        approved_at = CASE WHEN approved_at = 0 THEN v_now ELSE approved_at END,
        updated_at = v_now
    WHERE id = v_id;
    PERFORM app.audit(u.id, u.name, 'user', v_id, 'approve', array_to_string(v_roles, ','));
    RETURN jsonb_build_object('ok', true,
        'rev', COALESCE((SELECT value::bigint FROM app.meta WHERE key = 'rev'), 0),
        'userId', v_id);
END
$$;

CREATE OR REPLACE FUNCTION api.admin_reject(p_token text, p_user_id text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_admin_unlocked(p_token);
BEGIN
    IF COALESCE(p_user_id, '') = '' THEN
        RAISE EXCEPTION 'неверный запрос';
    END IF;
    IF p_user_id = 'u-admin' THEN
        RAISE EXCEPTION 'главного администратора нельзя отклонить';
    END IF;
    UPDATE app.users SET status = 'rejected', updated_at = app.now_ms() WHERE id = p_user_id;
    PERFORM app.audit(u.id, u.name, 'user', p_user_id, 'reject', '');
    RETURN jsonb_build_object('ok', true,
        'rev', COALESCE((SELECT value::bigint FROM app.meta WHERE key = 'rev'), 0));
END
$$;

-- ---------- Мутации ----------

CREATE OR REPLACE FUNCTION app.apply_setting(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_key text := trim(app.jtext(data, 'key'));
    v_value text := app.jtext(data, 'value');
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_key = '' THEN
        RAISE EXCEPTION 'пустой ключ';
    END IF;
    IF v_key IN ('deposit', 'pump_price') THEN
        IF NOT app.is_admin(u) THEN
            RAISE EXCEPTION 'только администратор';
        END IF;
        IF NOT app.admin_unlocked(u) THEN
            RAISE EXCEPTION 'admin_password_required';
        END IF;
    END IF;
    IF v_key IN ('tariffs', 'deposit', 'pump_price', 'city', 'service_min', 'group_radius', 'default_rate', 'geoapify_key') THEN
        INSERT INTO app.meta (key, value) VALUES (v_key, v_value)
        ON CONFLICT (key) DO UPDATE SET value = excluded.value;
        RETURN true;
    ELSIF v_key IN ('order_start', 'order_days', 'bonus', 'bridge_url', 'places', 'holidays') THEN
        INSERT INTO app.settings (key, value, updated_at) VALUES (v_key, v_value, app.now_ms())
        ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at;
        RETURN true;
    ELSE
        RAISE EXCEPTION 'неизвестная настройка';
    END IF;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_user_create(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_name text := trim(app.jtext(data, 'name'));
    v_roles text[] := app.jtext_array(data, 'roles');
    v_perms jsonb;
    v_now bigint := app.now_ms();
BEGIN
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF NOT app.admin_unlocked(u) THEN
        RAISE EXCEPTION 'admin_password_required';
    END IF;
    IF v_name = '' THEN
        RAISE EXCEPTION 'укажите имя';
    END IF;
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        RAISE EXCEPTION 'выберите хотя бы одну роль';
    END IF;
    IF EXISTS (
        SELECT 1 FROM unnest(v_roles) r
        WHERE r NOT IN ('admin', 'dispatcher', 'courier', 'helper')
    ) THEN
        RAISE EXCEPTION 'неизвестная роль';
    END IF;
    IF v_id = '' THEN
        v_id := app.new_id('u');
    END IF;
    IF data ? 'permissions' AND jsonb_typeof(data -> 'permissions') = 'object' THEN
        v_perms := data -> 'permissions';
    ELSE
        v_perms := '{"show_phone":true}'::jsonb;
    END IF;
    INSERT INTO app.users (id, name, roles, permissions, rate_per_bottle, courier_id, status,
        token_hash, poll_token_hash, created_at, approved_at, updated_at, deleted)
    VALUES (v_id, v_name, v_roles, v_perms, app.jfloat(data, 'ratePerBottle'), app.jtext(data, 'courierId'),
        'approved', '', '', v_now, v_now, v_now, false);
    PERFORM app.audit(u.id, u.name, 'user', v_id, 'create', v_name || ' (' || array_to_string(v_roles, ',') || ')');
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_user(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    target app.users;
    v_roles text[];
    v_perms jsonb;
    v_name text;
    v_rate double precision;
    v_courier text;
    v_status text;
    v_del boolean := app.jbool(data, 'deleted');
    v_reset boolean := app.jbool(data, 'resetSession');
    v_non_rate boolean;
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    v_non_rate := NOT (data ? 'ratePerBottle') OR EXISTS (
        SELECT 1 FROM jsonb_object_keys(data) k WHERE k NOT IN ('id', 'ratePerBottle', 'updatedAt')
    );
    IF v_non_rate THEN
        IF NOT app.is_admin(u) THEN
            RAISE EXCEPTION 'диспетчер может менять только ставку за бутыль';
        END IF;
        IF NOT app.admin_unlocked(u) THEN
            RAISE EXCEPTION 'admin_password_required';
        END IF;
    END IF;
    SELECT * INTO target FROM app.users WHERE id = v_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'пользователь не найден';
    END IF;
    IF (v_del OR v_reset) AND target.id = 'u-admin' THEN
        RAISE EXCEPTION 'главного администратора нельзя удалить или сбросить';
    END IF;
    IF v_del AND target.id = u.id THEN
        RAISE EXCEPTION 'нельзя удалить себя';
    END IF;
    v_roles := app.jtext_array(data, 'roles');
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
    IF target.id = u.id AND v_non_rate AND NOT ('admin' = ANY(v_roles)) THEN
        RAISE EXCEPTION 'нельзя снять роль администратора с себя';
    END IF;
    IF data ? 'permissions' AND jsonb_typeof(data -> 'permissions') = 'object' THEN
        v_perms := data -> 'permissions';
    ELSE
        v_perms := target.permissions;
    END IF;
    v_name := NULLIF(trim(app.jtext(data, 'name')), '');
    v_name := COALESCE(v_name, target.name);
    v_rate := target.rate_per_bottle;
    IF data ? 'ratePerBottle' AND jsonb_typeof(data -> 'ratePerBottle') <> 'null' THEN
        v_rate := app.jfloat(data, 'ratePerBottle');
    END IF;
    v_courier := target.courier_id;
    IF data ? 'courierId' AND jsonb_typeof(data -> 'courierId') <> 'null' THEN
        v_courier := app.jtext(data, 'courierId');
    END IF;
    v_status := NULLIF(app.jtext(data, 'status'), '');
    v_status := COALESCE(v_status, target.status);
    UPDATE app.users SET
        name = v_name, roles = v_roles, permissions = v_perms, rate_per_bottle = v_rate,
        courier_id = v_courier, status = v_status, updated_at = app.now_ms(),
        deleted = (v_del OR target.deleted),
        token_hash = CASE WHEN v_reset OR v_del THEN '' ELSE token_hash END,
        poll_token_hash = CASE WHEN v_reset OR v_del THEN '' ELSE poll_token_hash END,
        admin_unlocked_until = CASE WHEN v_reset OR v_del THEN 0 ELSE admin_unlocked_until END,
        admin_password_hash = CASE WHEN v_del THEN '' ELSE admin_password_hash END
    WHERE id = v_id;
    PERFORM app.audit(u.id, u.name, 'user', v_id,
        CASE WHEN v_del THEN 'delete' WHEN v_reset THEN 'reset-session' ELSE 'update' END,
        array_to_string(v_roles, ','));
    RETURN true;
END
$$;

REVOKE ALL ON FUNCTION
    api.admin_password_status(text),
    api.admin_set_password(text, text),
    api.admin_unlock(text, text)
FROM PUBLIC;
GRANT EXECUTE ON FUNCTION
    api.admin_password_status(text),
    api.admin_set_password(text, text),
    api.admin_unlock(text, text)
TO wd_client;
