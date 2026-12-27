-- Разрешаем настройку bridge_send_phone: отправка телефона в Google Таблицу (по умолчанию выключена).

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
                    'non_clients', 'non_clients_once', 'bridge_send_phone'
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

REVOKE ALL ON FUNCTION api.sync_push(text, jsonb) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.sync_push(text, jsonb) TO wd_client;
