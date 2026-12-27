CREATE OR REPLACE FUNCTION api.snapshot(p_token text) RETURNS jsonb
LANGUAGE plpgsql STABLE SECURITY DEFINER SET search_path = app, public, pg_temp AS $$
DECLARE
    u app.users;
BEGIN
    SELECT * INTO u FROM app.user_by_token(p_token);
    IF NOT FOUND THEN
        RAISE EXCEPTION 'требуется авторизация';
    END IF;
    RETURN app.snapshot(u);
END
$$;

REVOKE ALL ON FUNCTION api.snapshot(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.snapshot(text) TO wd_client;
