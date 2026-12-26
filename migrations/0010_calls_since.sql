-- Инкрементальная выдача общей истории звонков админам/диспетчерам.
-- Клиент хранит всё принятое локально (calls_cache) и запрашивает только
-- записи с updated_at > последнего известного значения.

CREATE OR REPLACE FUNCTION api.calls_since(p_token text, p_since bigint DEFAULT 0) RETURNS jsonb
LANGUAGE plpgsql STABLE SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_user(p_token);
BEGIN
    IF NOT app.is_dispatcher(u) THEN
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

REVOKE ALL ON FUNCTION api.calls_since(text, bigint) FROM PUBLIC, wd_client;
GRANT EXECUTE ON FUNCTION api.calls_since(text, bigint) TO wd_client;
