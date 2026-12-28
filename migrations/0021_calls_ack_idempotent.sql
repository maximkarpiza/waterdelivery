-- 0021: удаление звонка идемпотентно (если звонка ещё нет в облаке — не ошибка);
-- это нужно, чтобы удаление локального пропущенного всегда доходило до облака.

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
    IF v_action = 'delete' THEN
        IF NOT FOUND THEN
            RETURN jsonb_build_object('ok', true, 'id', v_id, 'action', v_action, 'updatedAt', v_now);
        END IF;
        UPDATE app.calls SET deleted = true, updated_at = v_now WHERE id = v_id;
    ELSIF v_action = 'resolved' THEN
        IF NOT FOUND THEN
            RAISE EXCEPTION 'звонок не найден';
        END IF;
        UPDATE app.calls
        SET processed = true, resolved_by = u.id, resolved_at = v_now, updated_at = v_now
        WHERE id = v_id;
    ELSE
        RAISE EXCEPTION 'неизвестное действие';
    END IF;
    RETURN jsonb_build_object('ok', true, 'id', v_id, 'action', v_action, 'updatedAt', v_now);
END
$$;

REVOKE ALL ON FUNCTION api.calls_ack(text, text, text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.calls_ack(text, text, text) TO wd_client;
