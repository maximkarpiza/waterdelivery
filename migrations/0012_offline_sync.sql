-- Офлайн-синхронизация: доступы и журнал действий на сервере, рабочие данные на устройствах.
-- Схема sync хранит только учётные записи, токены, журнал операций (op-log),
-- минимальный индекс заказов (владелец/адрес) и суточный снимок состояния.

CREATE SCHEMA IF NOT EXISTS sync;

-- ---------- Учётные записи и токены ----------

CREATE TABLE IF NOT EXISTS sync.users (
    id text PRIMARY KEY,
    login text,
    password_hash text,
    name text NOT NULL DEFAULT '',
    roles text[] NOT NULL DEFAULT '{}',
    permissions jsonb NOT NULL DEFAULT '{}'::jsonb,
    rate_per_bottle double precision NOT NULL DEFAULT 0,
    courier_id text NOT NULL DEFAULT '',
    status text NOT NULL DEFAULT 'approved',
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);

CREATE UNIQUE INDEX IF NOT EXISTS sync_users_login_key
    ON sync.users (lower(trim(login)))
    WHERE login IS NOT NULL AND NOT deleted;

CREATE TABLE IF NOT EXISTS sync.tokens (
    token_hash text PRIMARY KEY,
    user_id text NOT NULL REFERENCES sync.users(id) ON DELETE CASCADE,
    created_at bigint NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS sync_tokens_user_idx ON sync.tokens (user_id);

-- ---------- Журнал операций ----------

CREATE TABLE IF NOT EXISTS sync.ops (
    seq bigserial PRIMARY KEY,
    op_id text NOT NULL UNIQUE,
    author_id text NOT NULL,
    author_name text NOT NULL DEFAULT '',
    entity text NOT NULL,
    entity_id text NOT NULL DEFAULT '',
    data jsonb NOT NULL DEFAULT '{}'::jsonb,
    hlc bigint NOT NULL DEFAULT 0,
    created_at bigint NOT NULL DEFAULT 0,
    accepted_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS sync_ops_entity_idx ON sync.ops (entity, entity_id);
CREATE INDEX IF NOT EXISTS sync_ops_accepted_idx ON sync.ops (accepted_at);

-- Кому из курьеров видна конкретная операция журнала.
CREATE TABLE IF NOT EXISTS sync.op_audience (
    seq bigint NOT NULL,
    user_id text NOT NULL,
    PRIMARY KEY (seq, user_id)
);

CREATE INDEX IF NOT EXISTS sync_op_audience_user_idx ON sync.op_audience (user_id, seq);

-- Минимальный индекс для проверки прав курьера и фильтрации заказов.
CREATE TABLE IF NOT EXISTS sync.order_index (
    order_id text PRIMARY KEY,
    courier_id text NOT NULL DEFAULT '',
    address_id text NOT NULL DEFAULT '',
    updated_seq bigint NOT NULL DEFAULT 0
);

-- Суточный снимок состояния (одна строка, заменяется более новым seq).
CREATE TABLE IF NOT EXISTS sync.snapshot (
    id smallint PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    seq bigint NOT NULL DEFAULT 0,
    data jsonb NOT NULL DEFAULT '{}'::jsonb,
    author_id text NOT NULL DEFAULT '',
    updated_at timestamptz NOT NULL DEFAULT now()
);

-- ---------- Перенос доступов из старой схемы ----------

INSERT INTO sync.users (
    id, login, password_hash, name, roles, permissions, rate_per_bottle,
    courier_id, status, created_at, updated_at, deleted
)
SELECT
    u.id,
    CASE WHEN u.id = 'u-admin' THEN (
        SELECT a.login FROM app.admin_auth a ORDER BY a.updated_at DESC LIMIT 1
    ) ELSE NULL END,
    CASE WHEN u.id = 'u-admin' THEN (
        SELECT a.password_hash FROM app.admin_auth a ORDER BY a.updated_at DESC LIMIT 1
    ) ELSE NULL END,
    u.name,
    u.roles,
    u.permissions,
    u.rate_per_bottle,
    u.courier_id,
    CASE WHEN u.status = 'approved' THEN 'approved' ELSE u.status END,
    u.created_at,
    u.updated_at,
    u.deleted
FROM app.users u
WHERE NOT u.deleted
ON CONFLICT (id) DO NOTHING;

-- Начальный снимок: текущие рабочие данные из старой схемы (seq = 0).
INSERT INTO sync.snapshot (id, seq, data, author_id)
SELECT 1, 0, app.snapshot(u), u.id
FROM app.users u
WHERE u.id = 'u-admin'
  AND NOT EXISTS (SELECT 1 FROM sync.snapshot WHERE id = 1);

INSERT INTO sync.snapshot (id, seq, data)
SELECT 1, 0, '{}'::jsonb
WHERE NOT EXISTS (SELECT 1 FROM sync.snapshot WHERE id = 1);

-- ---------- Вспомогательные функции ----------

CREATE OR REPLACE FUNCTION sync.hash_token(p_token text) RETURNS text
LANGUAGE sql IMMUTABLE AS $$
    SELECT encode(digest(COALESCE(p_token, ''), 'sha256'), 'hex')
$$;

CREATE OR REPLACE FUNCTION sync.is_admin(u sync.users) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT 'admin' = ANY(u.roles)
$$;

CREATE OR REPLACE FUNCTION sync.is_dispatcher(u sync.users) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT 'admin' = ANY(u.roles) OR 'dispatcher' = ANY(u.roles)
$$;

CREATE OR REPLACE FUNCTION sync.user_json(u sync.users) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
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
        'updatedAt', u.updated_at
    )
    || CASE WHEN u.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION sync.require_user(p_token text) RETURNS sync.users
LANGUAGE plpgsql STABLE AS $$
DECLARE
    u sync.users;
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
    RETURN u;
END
$$;

-- Фильтрация снимка для курьера: только его заказы, адреса этих заказов,
-- его траты/вычеты/смены и он сам в users.
CREATE OR REPLACE FUNCTION sync.filter_snapshot(p_data jsonb, p_uid text, p_me jsonb) RETURNS jsonb
LANGUAGE plpgsql IMMUTABLE AS $$
DECLARE
    v jsonb := COALESCE(p_data, '{}'::jsonb);
    v_orders jsonb;
    v_addresses jsonb;
    v_list jsonb;
BEGIN
    SELECT COALESCE(jsonb_agg(o), '[]'::jsonb) INTO v_orders
    FROM jsonb_array_elements(CASE WHEN jsonb_typeof(v -> 'orders') = 'array' THEN v -> 'orders' ELSE '[]'::jsonb END) o
    WHERE o ->> 'courierId' = p_uid;

    SELECT COALESCE(jsonb_agg(a), '[]'::jsonb) INTO v_addresses
    FROM jsonb_array_elements(CASE WHEN jsonb_typeof(v -> 'addresses') = 'array' THEN v -> 'addresses' ELSE '[]'::jsonb END) a
    WHERE EXISTS (
        SELECT 1 FROM jsonb_array_elements(v_orders) o WHERE o ->> 'addressId' = a ->> 'id'
    );

    v := jsonb_set(v, '{orders}', v_orders, true);
    v := jsonb_set(v, '{addresses}', v_addresses, true);
    v := jsonb_set(v, '{me}', p_me, true);
    v := jsonb_set(v, '{users}', jsonb_build_array(p_me), true);

    SELECT COALESCE(jsonb_agg(x), '[]'::jsonb) INTO v_list
    FROM jsonb_array_elements(CASE WHEN jsonb_typeof(v -> 'expenses') = 'array' THEN v -> 'expenses' ELSE '[]'::jsonb END) x
    WHERE x ->> 'userId' = p_uid;
    v := jsonb_set(v, '{expenses}', v_list, true);

    SELECT COALESCE(jsonb_agg(x), '[]'::jsonb) INTO v_list
    FROM jsonb_array_elements(CASE WHEN jsonb_typeof(v -> 'deductions') = 'array' THEN v -> 'deductions' ELSE '[]'::jsonb END) x
    WHERE x ->> 'userId' = p_uid;
    v := jsonb_set(v, '{deductions}', v_list, true);

    SELECT COALESCE(jsonb_agg(x), '[]'::jsonb) INTO v_list
    FROM jsonb_array_elements(CASE WHEN jsonb_typeof(v -> 'shifts') = 'array' THEN v -> 'shifts' ELSE '[]'::jsonb END) x
    WHERE x ->> 'userId' = p_uid;
    v := jsonb_set(v, '{shifts}', v_list, true);

    IF v ? 'calls' THEN
        SELECT COALESCE(jsonb_agg(x), '[]'::jsonb) INTO v_list
        FROM jsonb_array_elements(CASE WHEN jsonb_typeof(v -> 'calls') = 'array' THEN v -> 'calls' ELSE '[]'::jsonb END) x
        WHERE x ->> 'userId' = p_uid;
        v := jsonb_set(v, '{calls}', v_list, true);
    END IF;

    RETURN v;
END
$$;

-- ---------- API: вход и доступы ----------

CREATE OR REPLACE FUNCTION api.auth_login(p_login text, p_password text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users;
    v_token text;
    v_now bigint := app.now_ms();
    v_login text := lower(trim(COALESCE(p_login, '')));
BEGIN
    IF v_login = '' THEN
        RAISE EXCEPTION 'неверный логин или пароль';
    END IF;
    SELECT * INTO u FROM sync.users
    WHERE login IS NOT NULL
      AND lower(trim(login)) = v_login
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

CREATE OR REPLACE FUNCTION api.auth_logout(p_token text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
BEGIN
    DELETE FROM sync.tokens WHERE token_hash = sync.hash_token(p_token);
    RETURN jsonb_build_object('ok', true);
END
$$;

CREATE OR REPLACE FUNCTION api.auth_me(p_token text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
BEGIN
    RETURN jsonb_build_object('ok', true, 'user', sync.user_json(u));
END
$$;

CREATE OR REPLACE FUNCTION api.auth_users(p_token text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    v_users jsonb;
BEGIN
    IF sync.is_dispatcher(u) THEN
        SELECT COALESCE(jsonb_agg(sync.user_json(x) ORDER BY x.created_at), '[]'::jsonb)
        INTO v_users
        FROM sync.users x
        WHERE NOT x.deleted;
    ELSE
        v_users := jsonb_build_array(sync.user_json(u));
    END IF;
    RETURN jsonb_build_object('ok', true, 'users', v_users, 'me', sync.user_json(u));
END
$$;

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
        RAISE EXCEPTION 'укажите логин';
    END IF;
    IF EXISTS (SELECT 1 FROM sync.users WHERE login IS NOT NULL AND lower(trim(login)) = v_login AND NOT deleted) THEN
        RAISE EXCEPTION 'логин уже занят';
    END IF;
    v_password := app.jtext(p_data, 'password');
    IF length(v_password) < 4 THEN
        RAISE EXCEPTION 'пароль должен быть не короче 4 символов';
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
        id, login, password_hash, name, roles, permissions, rate_per_bottle,
        courier_id, status, created_at, updated_at, deleted
    ) VALUES (
        v_id, v_login, crypt(v_password, gen_salt('bf', 10)), v_name, v_roles, v_perms,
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
            RAISE EXCEPTION 'логин уже занят';
        END IF;
    END IF;
    v_pass_hash := target.password_hash;
    v_password := app.jtext(p_data, 'password');
    IF v_password <> '' THEN
        IF length(v_password) < 4 THEN
            RAISE EXCEPTION 'пароль должен быть не короче 4 символов';
        END IF;
        v_pass_hash := crypt(v_password, gen_salt('bf', 10));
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

CREATE OR REPLACE FUNCTION api.auth_reset_access(p_token text, p_user_id text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    target sync.users;
BEGIN
    IF NOT sync.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    SELECT * INTO target FROM sync.users WHERE id = p_user_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'пользователь не найден';
    END IF;
    IF target.id = 'u-admin' THEN
        RAISE EXCEPTION 'главного администратора нельзя сбросить';
    END IF;
    DELETE FROM sync.tokens WHERE user_id = target.id;
    RETURN jsonb_build_object('ok', true);
END
$$;

-- ---------- API: журнал операций ----------

CREATE OR REPLACE FUNCTION api.sync_push(p_token text, p_ops jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    v_item jsonb;
    v_op_id text;
    v_entity text;
    v_data jsonb;
    v_entity_id text;
    v_seq bigint;
    v_now bigint := app.now_ms();
    v_results jsonb := '[]'::jsonb;
    v_rejected jsonb := '[]'::jsonb;
    v_idx sync.order_index%ROWTYPE;
    v_has_idx boolean;
    v_old_courier text;
    v_new_courier text;
    v_new_address text;
    v_user_id text;
    v_key text;
    v_name text;
    v_hlc bigint;
BEGIN
    IF p_ops IS NULL OR jsonb_typeof(p_ops) <> 'array' THEN
        RAISE EXCEPTION 'неверный запрос';
    END IF;

    FOR v_item IN SELECT value FROM jsonb_array_elements(p_ops) LOOP
        v_op_id := COALESCE(v_item ->> 'opId', '');
        v_entity := COALESCE(v_item ->> 'entity', '');
        v_data := COALESCE(v_item -> 'data', '{}'::jsonb);
        v_entity_id := '';
        IF v_op_id = '' THEN
            v_rejected := v_rejected || jsonb_build_array(jsonb_build_object('opId', '', 'error', 'нет opId'));
            CONTINUE;
        END IF;
        SELECT seq INTO v_seq FROM sync.ops WHERE op_id = v_op_id;
        IF FOUND THEN
            v_results := v_results || jsonb_build_array(jsonb_build_object('opId', v_op_id, 'seq', v_seq));
            CONTINUE;
        END IF;
        IF jsonb_typeof(v_data) <> 'object' THEN
            v_rejected := v_rejected || jsonb_build_array(jsonb_build_object('opId', v_op_id, 'error', 'некорректные данные'));
            CONTINUE;
        END IF;
        BEGIN
            IF v_entity = 'order' THEN
                v_entity_id := COALESCE(v_data ->> 'id', '');
                IF v_entity_id = '' THEN
                    RAISE EXCEPTION 'нет id заказа';
                END IF;
                IF NOT sync.is_dispatcher(u) THEN
                    SELECT * INTO v_idx FROM sync.order_index WHERE order_id = v_entity_id;
                    IF NOT FOUND OR v_idx.courier_id <> u.id THEN
                        RAISE EXCEPTION 'нет прав на этот заказ';
                    END IF;
                END IF;
            ELSIF v_entity = 'address' THEN
                IF NOT sync.is_dispatcher(u) THEN
                    RAISE EXCEPTION 'нет прав';
                END IF;
                v_entity_id := COALESCE(v_data ->> 'id', '');
                IF v_entity_id = '' THEN
                    RAISE EXCEPTION 'нет id адреса';
                END IF;
            ELSIF v_entity = 'address_merge' THEN
                IF NOT sync.is_dispatcher(u) THEN
                    RAISE EXCEPTION 'нет прав';
                END IF;
                IF COALESCE(v_data ->> 'fromId', '') = '' OR COALESCE(v_data ->> 'toId', '') = ''
                    OR v_data ->> 'fromId' = v_data ->> 'toId' THEN
                    RAISE EXCEPTION 'нужны два разных адреса';
                END IF;
                v_entity_id := (v_data ->> 'fromId') || '->' || (v_data ->> 'toId');
            ELSIF v_entity = 'district' OR v_entity = 'pump' THEN
                IF NOT sync.is_dispatcher(u) THEN
                    RAISE EXCEPTION 'нет прав';
                END IF;
                v_entity_id := COALESCE(v_data ->> 'id', '');
                IF v_entity_id = '' THEN
                    RAISE EXCEPTION 'нет id';
                END IF;
                IF v_data ? 'name' THEN
                    v_name := trim(COALESCE(v_data ->> 'name', ''));
                    IF v_name = '' THEN
                        RAISE EXCEPTION 'пустое название';
                    END IF;
                END IF;
            ELSIF v_entity = 'setting' THEN
                IF NOT sync.is_dispatcher(u) THEN
                    RAISE EXCEPTION 'нет прав';
                END IF;
                v_key := trim(COALESCE(v_data ->> 'key', ''));
                IF v_key = '' THEN
                    RAISE EXCEPTION 'пустой ключ';
                END IF;
                IF v_key IN ('deposit', 'pump_price') AND NOT sync.is_admin(u) THEN
                    RAISE EXCEPTION 'только администратор';
                END IF;
                IF v_key NOT IN (
                    'tariffs', 'deposit', 'pump_price', 'city', 'service_min', 'group_radius',
                    'default_rate', 'geoapify_key', 'order_start', 'order_days', 'bonus',
                    'bridge_url', 'places', 'holidays', 'send_batch_size'
                ) THEN
                    RAISE EXCEPTION 'неизвестная настройка';
                END IF;
                v_entity_id := v_key;
            ELSIF v_entity = 'expense' THEN
                v_entity_id := COALESCE(v_data ->> 'id', '');
                IF v_entity_id = '' THEN
                    RAISE EXCEPTION 'нет id';
                END IF;
                IF NOT sync.is_dispatcher(u) AND COALESCE(v_data ->> 'userId', '') <> u.id THEN
                    RAISE EXCEPTION 'нет прав';
                END IF;
            ELSIF v_entity = 'deduction' THEN
                IF NOT sync.is_dispatcher(u) THEN
                    RAISE EXCEPTION 'нет прав';
                END IF;
                v_entity_id := COALESCE(v_data ->> 'id', '');
                IF v_entity_id = '' THEN
                    RAISE EXCEPTION 'нет id';
                END IF;
            ELSIF v_entity = 'shift' THEN
                v_user_id := COALESCE(v_data ->> 'userId', '');
                IF v_user_id = '' OR COALESCE(v_data ->> 'date', '') = '' THEN
                    RAISE EXCEPTION 'нужны userId и date';
                END IF;
                IF NOT sync.is_dispatcher(u) AND v_user_id <> u.id THEN
                    RAISE EXCEPTION 'нет прав';
                END IF;
                v_entity_id := v_user_id || '|' || (v_data ->> 'date');
            ELSE
                RAISE EXCEPTION 'неизвестная сущность';
            END IF;

            v_hlc := CASE WHEN COALESCE(v_item ->> 'hlc', '') ~ '^-?[0-9]+$'
                THEN (v_item ->> 'hlc')::bigint ELSE 0 END;

            INSERT INTO sync.ops (
                op_id, author_id, author_name, entity, entity_id, data, hlc, created_at
            ) VALUES (
                v_op_id, u.id, u.name, v_entity, v_entity_id, v_data, v_hlc,
                COALESCE(NULLIF(v_item ->> 'at', '')::bigint, v_now)
            )
            RETURNING seq INTO v_seq;

            IF v_entity = 'order' THEN
                SELECT * INTO v_idx FROM sync.order_index WHERE order_id = v_entity_id;
                v_has_idx := FOUND;
                v_old_courier := CASE WHEN v_has_idx THEN v_idx.courier_id ELSE '' END;
                v_new_courier := CASE WHEN v_data ? 'courierId'
                    THEN COALESCE(v_data ->> 'courierId', '') ELSE v_old_courier END;
                v_new_address := CASE WHEN v_data ? 'addressId'
                    THEN COALESCE(v_data ->> 'addressId', '')
                    ELSE CASE WHEN v_has_idx THEN v_idx.address_id ELSE '' END END;
                INSERT INTO sync.order_index (order_id, courier_id, address_id, updated_seq)
                VALUES (v_entity_id, v_new_courier, v_new_address, v_seq)
                ON CONFLICT (order_id) DO UPDATE SET
                    courier_id = excluded.courier_id,
                    address_id = excluded.address_id,
                    updated_seq = excluded.updated_seq;
                IF v_old_courier <> '' THEN
                    INSERT INTO sync.op_audience (seq, user_id) VALUES (v_seq, v_old_courier)
                    ON CONFLICT DO NOTHING;
                END IF;
                IF v_new_courier <> '' THEN
                    INSERT INTO sync.op_audience (seq, user_id) VALUES (v_seq, v_new_courier)
                    ON CONFLICT DO NOTHING;
                END IF;
                INSERT INTO sync.op_audience (seq, user_id) VALUES (v_seq, u.id)
                ON CONFLICT DO NOTHING;
            ELSIF v_entity = 'address_merge' THEN
                UPDATE sync.order_index
                SET address_id = v_data ->> 'toId', updated_seq = v_seq
                WHERE address_id = v_data ->> 'fromId';
            ELSIF v_entity IN ('expense', 'deduction', 'shift') THEN
                v_user_id := COALESCE(v_data ->> 'userId', '');
                IF v_user_id <> '' THEN
                    INSERT INTO sync.op_audience (seq, user_id) VALUES (v_seq, v_user_id)
                    ON CONFLICT DO NOTHING;
                END IF;
                INSERT INTO sync.op_audience (seq, user_id) VALUES (v_seq, u.id)
                ON CONFLICT DO NOTHING;
            END IF;

            v_results := v_results || jsonb_build_array(jsonb_build_object('opId', v_op_id, 'seq', v_seq));
        EXCEPTION WHEN others THEN
            v_rejected := v_rejected || jsonb_build_array(
                jsonb_build_object('opId', v_op_id, 'error', SQLERRM)
            );
        END;
    END LOOP;

    RETURN jsonb_build_object(
        'ok', true,
        'results', v_results,
        'rejected', v_rejected,
        'seq', COALESCE((SELECT max(seq) FROM sync.ops), 0)
    );
END
$$;

CREATE OR REPLACE FUNCTION api.sync_pull(
    p_token text,
    p_since bigint DEFAULT 0,
    p_bootstrap boolean DEFAULT false,
    p_limit integer DEFAULT 500
) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    v_disp boolean := sync.is_dispatcher(u);
    v_snap sync.snapshot%ROWTYPE;
    v_has_snap boolean;
    v_snap_out jsonb;
    v_snap_ms bigint := 0;
    v_min_seq bigint;
    v_since bigint := COALESCE(p_since, 0);
    v_limit integer := LEAST(GREATEST(COALESCE(p_limit, 500), 1), 2000);
    v_ops jsonb;
    v_users jsonb;
BEGIN
    SELECT * INTO v_snap FROM sync.snapshot WHERE id = 1;
    v_has_snap := FOUND;
    IF v_has_snap THEN
        v_snap_ms := (extract(epoch FROM v_snap.updated_at) * 1000)::bigint;
    END IF;

    SELECT min(seq) INTO v_min_seq FROM sync.ops;
    IF p_bootstrap OR (
        v_has_snap AND v_since < v_snap.seq
        AND (v_min_seq IS NULL OR v_since < v_min_seq - 1)
    ) THEN
        IF v_has_snap THEN
            IF v_disp THEN
                v_snap_out := v_snap.data;
            ELSE
                v_snap_out := sync.filter_snapshot(v_snap.data, u.id, sync.user_json(u));
            END IF;
            v_since := v_snap.seq;
        END IF;
    END IF;

    IF v_disp THEN
        SELECT COALESCE(jsonb_agg(jsonb_build_object(
            'seq', o.seq, 'opId', o.op_id, 'entity', o.entity, 'data', o.data,
            'authorId', o.author_id, 'authorName', o.author_name,
            'at', o.created_at, 'hlc', o.hlc
        ) ORDER BY o.seq), '[]'::jsonb)
        INTO v_ops
        FROM (
            SELECT * FROM sync.ops WHERE seq > v_since ORDER BY seq LIMIT v_limit
        ) o;
        SELECT COALESCE(jsonb_agg(sync.user_json(x) ORDER BY x.created_at), '[]'::jsonb)
        INTO v_users
        FROM sync.users x
        WHERE NOT x.deleted;
    ELSE
        SELECT COALESCE(jsonb_agg(jsonb_build_object(
            'seq', o.seq, 'opId', o.op_id, 'entity', o.entity, 'data', o.data,
            'authorId', o.author_id, 'authorName', o.author_name,
            'at', o.created_at, 'hlc', o.hlc
        ) ORDER BY o.seq), '[]'::jsonb)
        INTO v_ops
        FROM (
            SELECT o.* FROM sync.ops o
            WHERE o.seq > v_since
              AND (
                  o.entity IN ('address', 'address_merge', 'district', 'pump', 'setting')
                  OR o.author_id = u.id
                  OR EXISTS (
                      SELECT 1 FROM sync.op_audience a
                      WHERE a.seq = o.seq AND a.user_id = u.id
                  )
              )
            ORDER BY o.seq
            LIMIT v_limit
        ) o;
        v_users := jsonb_build_array(sync.user_json(u));
    END IF;

    RETURN jsonb_build_object(
        'ok', true,
        'me', sync.user_json(u),
        'users', COALESCE(v_users, '[]'::jsonb),
        'seq', COALESCE((SELECT max(seq) FROM sync.ops), 0),
        'snapshot', CASE WHEN v_snap_out IS NULL THEN NULL
            ELSE jsonb_build_object('seq', v_snap.seq, 'data', v_snap_out) END,
        'snapshotSeq', COALESCE(CASE WHEN v_has_snap THEN v_snap.seq ELSE 0 END, 0),
        'snapshotAt', v_snap_ms,
        'ops', COALESCE(v_ops, '[]'::jsonb),
        'serverTime', app.now_ms()
    );
END
$$;

CREATE OR REPLACE FUNCTION api.sync_snapshot_put(p_token text, p_seq bigint, p_data jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    v_latest bigint;
    v_seq bigint;
    v_purged integer := 0;
BEGIN
    IF NOT sync.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF p_data IS NULL OR jsonb_typeof(p_data) <> 'object' THEN
        RAISE EXCEPTION 'некорректный снимок';
    END IF;
    v_latest := COALESCE((SELECT max(seq) FROM sync.ops), 0);
    IF p_seq IS NULL OR p_seq < 0 OR p_seq > v_latest THEN
        RAISE EXCEPTION 'некорректный номер снимка';
    END IF;
    INSERT INTO sync.snapshot (id, seq, data, author_id, updated_at)
    VALUES (1, p_seq, p_data, u.id, now())
    ON CONFLICT (id) DO UPDATE SET
        seq = excluded.seq,
        data = excluded.data,
        author_id = excluded.author_id,
        updated_at = excluded.updated_at
    WHERE excluded.seq >= sync.snapshot.seq;
    SELECT seq INTO v_seq FROM sync.snapshot WHERE id = 1;

    -- Журнал храним минимум сутки; старше суток — можно чистить то, что уже
    -- покрыто снимком.
    DELETE FROM sync.ops
    WHERE seq <= v_seq AND accepted_at < now() - interval '1 day';
    GET DIAGNOSTICS v_purged = ROW_COUNT;
    DELETE FROM sync.op_audience a
    WHERE NOT EXISTS (SELECT 1 FROM sync.ops o WHERE o.seq = a.seq);

    RETURN jsonb_build_object('ok', true, 'seq', v_seq, 'purged', v_purged);
END
$$;

-- ---------- Совместимость: звонки Android используют новый токен ----------

CREATE TABLE IF NOT EXISTS app.calls (
    id text PRIMARY KEY,
    user_id text NOT NULL DEFAULT '',
    user_name text NOT NULL DEFAULT '',
    phone text NOT NULL DEFAULT '',
    contact_name text NOT NULL DEFAULT '',
    call_type text NOT NULL DEFAULT '',
    incoming_at bigint NOT NULL DEFAULT 0,
    duration_sec integer NOT NULL DEFAULT 0,
    processed boolean NOT NULL DEFAULT false,
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS calls_incoming_at_idx ON app.calls (incoming_at DESC);
CREATE INDEX IF NOT EXISTS calls_user_idx ON app.calls (user_id, incoming_at DESC);

CREATE OR REPLACE FUNCTION api.sync_calls(p_token text, p_calls jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    v_item jsonb;
    v_count integer := 0;
    v_now bigint := app.now_ms();
    v_id text;
BEGIN
    IF p_calls IS NULL OR jsonb_typeof(p_calls) <> 'array' THEN
        RAISE EXCEPTION 'некорректный список звонков';
    END IF;
    FOR v_item IN SELECT jsonb_array_elements(p_calls) LOOP
        v_id := trim(app.jtext(v_item, 'id'));
        IF v_id = '' THEN
            CONTINUE;
        END IF;
        INSERT INTO app.calls (
            id, user_id, user_name, phone, contact_name, call_type,
            incoming_at, duration_sec, processed, created_at, updated_at
        ) VALUES (
            v_id, u.id, u.name,
            trim(app.jtext(v_item, 'phone')),
            trim(app.jtext(v_item, 'name')),
            trim(app.jtext(v_item, 'type')),
            app.jbigint(v_item, 'incomingAt'),
            app.jint(v_item, 'durationSec'),
            app.jbool(v_item, 'processed'),
            COALESCE(NULLIF(app.jbigint(v_item, 'incomingAt'), 0), v_now),
            v_now
        )
        ON CONFLICT (id) DO UPDATE SET
            user_id = EXCLUDED.user_id,
            user_name = EXCLUDED.user_name,
            phone = EXCLUDED.phone,
            contact_name = EXCLUDED.contact_name,
            call_type = EXCLUDED.call_type,
            incoming_at = EXCLUDED.incoming_at,
            duration_sec = EXCLUDED.duration_sec,
            processed = EXCLUDED.processed,
            updated_at = EXCLUDED.updated_at;
        v_count := v_count + 1;
    END LOOP;
    RETURN jsonb_build_object('ok', true, 'saved', v_count);
END
$$;

CREATE OR REPLACE FUNCTION api.calls_since(p_token text, p_since bigint DEFAULT 0) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
BEGIN
    IF NOT sync.is_dispatcher(u) THEN
        RETURN jsonb_build_object('ok', true, 'calls', '[]'::jsonb, 'serverTime', app.now_ms());
    END IF;
    RETURN jsonb_build_object(
        'ok', true,
        'serverTime', app.now_ms(),
        'calls', COALESCE((
            SELECT jsonb_agg(jsonb_build_object(
                'id', c.id,
                'userId', c.user_id,
                'userName', c.user_name,
                'phone', c.phone,
                'name', c.contact_name,
                'type', c.call_type,
                'incomingAt', c.incoming_at,
                'durationSec', c.duration_sec,
                'processed', c.processed,
                'updatedAt', c.updated_at
            ) ORDER BY c.updated_at ASC, c.id ASC)
            FROM (
                SELECT * FROM app.calls
                WHERE updated_at > COALESCE(p_since, 0)
                ORDER BY updated_at ASC, id ASC
                LIMIT 1000
            ) c
        ), '[]'::jsonb)
    );
END
$$;

-- ---------- Права ----------

REVOKE ALL ON SCHEMA sync FROM PUBLIC, wd_client;
REVOKE ALL ON ALL TABLES IN SCHEMA sync FROM PUBLIC, wd_client;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA sync FROM PUBLIC, wd_client;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA sync FROM PUBLIC, wd_client;

REVOKE ALL ON FUNCTION
    api.auth_login(text, text),
    api.auth_logout(text),
    api.auth_me(text),
    api.auth_users(text),
    api.auth_create_user(text, jsonb),
    api.auth_update_user(text, text, jsonb),
    api.auth_reset_access(text, text),
    api.sync_push(text, jsonb),
    api.sync_pull(text, bigint, boolean, integer),
    api.sync_snapshot_put(text, bigint, jsonb),
    api.sync_calls(text, jsonb),
    api.calls_since(text, bigint)
FROM PUBLIC;

GRANT EXECUTE ON FUNCTION
    api.auth_login(text, text),
    api.auth_logout(text),
    api.auth_me(text),
    api.auth_users(text),
    api.auth_create_user(text, jsonb),
    api.auth_update_user(text, text, jsonb),
    api.auth_reset_access(text, text),
    api.sync_push(text, jsonb),
    api.sync_pull(text, bigint, boolean, integer),
    api.sync_snapshot_put(text, bigint, jsonb),
    api.sync_calls(text, jsonb),
    api.calls_since(text, bigint)
TO wd_client;
