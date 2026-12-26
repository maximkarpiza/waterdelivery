-- Звонки, сохранённые мобильными устройствами (локальная база Android call_records.db),
-- для резервного хранения в облачной БД. В таблицу Google они дублируются
-- через существующий Apps Script (action="sync", вкладка history).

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
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_user(p_token);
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
        )
        VALUES (
            v_id,
            u.id,
            u.name,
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

REVOKE ALL ON FUNCTION api.sync_calls(text, jsonb) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.sync_calls(text, jsonb) TO wd_client;
