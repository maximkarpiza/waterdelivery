-- 0015: видимые пароли сотрудников, подтверждение/удаление пропущенных звонков, настройка missed_callback_min.

ALTER TABLE sync.users ADD COLUMN IF NOT EXISTS password_plain text NOT NULL DEFAULT '';

ALTER TABLE app.calls ADD COLUMN IF NOT EXISTS deleted boolean NOT NULL DEFAULT false;
ALTER TABLE app.calls ADD COLUMN IF NOT EXISTS resolved_by text NOT NULL DEFAULT '';
ALTER TABLE app.calls ADD COLUMN IF NOT EXISTS resolved_at bigint NOT NULL DEFAULT 0;

-- ---------- Сотрудники: сохраняем пароль открытым текстом для показа администратору ----------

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
        id, login, password_hash, password_plain, name, roles, permissions, rate_per_bottle,
        courier_id, status, created_at, updated_at, deleted
    ) VALUES (
        v_id, v_login, crypt(v_password, gen_salt('bf', 10)), v_password, v_name, v_roles, v_perms,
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
    v_pass_plain text;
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
    v_pass_plain := COALESCE(target.password_plain, '');
    v_password := app.jtext(p_data, 'password');
    IF v_password <> '' THEN
        IF length(v_password) < 4 THEN
            RAISE EXCEPTION 'пароль должен быть не короче 4 символов';
        END IF;
        v_pass_hash := crypt(v_password, gen_salt('bf', 10));
        v_pass_plain := v_password;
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
        password_plain = v_pass_plain,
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

CREATE OR REPLACE FUNCTION api.auth_passwords(p_token text) RETURNS jsonb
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
        'passwords', COALESCE((
            SELECT jsonb_object_agg(id, COALESCE(password_plain, ''))
            FROM sync.users
            WHERE NOT deleted
        ), '{}'::jsonb)
    );
END
$$;

-- ---------- Звонки: подтверждение и удаление любым диспетчером ----------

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
                'deleted', c.deleted,
                'resolvedBy', c.resolved_by,
                'resolvedAt', c.resolved_at,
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

CREATE OR REPLACE FUNCTION api.calls_ack(p_token text, p_id text, p_action text) RETURNS jsonb
LANGUAGE plpgsql SECURITY DEFINER
SET search_path = app, sync, public, pg_temp
AS $$
DECLARE
    u sync.users := sync.require_user(p_token);
    v_id text := trim(COALESCE(p_id, ''));
    v_action text := lower(trim(COALESCE(p_action, '')));
    v_now bigint := app.now_ms();
    v_row app.calls;
BEGIN
    IF NOT sync.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_id = '' THEN
        RAISE EXCEPTION 'не указан звонок';
    END IF;
    SELECT * INTO v_row FROM app.calls WHERE id = v_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'звонок не найден';
    END IF;
    IF v_action = 'delete' THEN
        UPDATE app.calls SET deleted = true, updated_at = v_now WHERE id = v_id;
    ELSIF v_action = 'resolved' THEN
        UPDATE app.calls
        SET processed = true, resolved_by = u.id, resolved_at = v_now, updated_at = v_now
        WHERE id = v_id;
    ELSE
        RAISE EXCEPTION 'неизвестное действие';
    END IF;
    RETURN jsonb_build_object('ok', true, 'id', v_id, 'action', v_action, 'updatedAt', v_now);
END
$$;

-- ---------- api.sync_push: разрешаем настройку missed_callback_min ----------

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
                    'bridge_url', 'places', 'holidays', 'send_batch_size',
                    'non_clients', 'non_clients_once', 'bridge_send_phone',
                    'missed_callback_min'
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

-- ---------- Права ----------

REVOKE ALL ON FUNCTION
    api.auth_create_user(text, jsonb),
    api.auth_update_user(text, text, jsonb),
    api.auth_passwords(text),
    api.sync_push(text, jsonb),
    api.sync_calls(text, jsonb),
    api.calls_since(text, bigint),
    api.calls_ack(text, text, text)
FROM PUBLIC;

GRANT EXECUTE ON FUNCTION
    api.auth_create_user(text, jsonb),
    api.auth_update_user(text, text, jsonb),
    api.auth_passwords(text),
    api.sync_push(text, jsonb),
    api.sync_calls(text, jsonb),
    api.calls_since(text, bigint),
    api.calls_ack(text, text, text)
TO wd_client;
