-- Оптимизация синхронизации: если клиент передал известный rev и с момента
-- последней синхронизации ничего не изменилось, полный снимок не собирается.
DROP FUNCTION IF EXISTS api.sync(text, jsonb);

CREATE OR REPLACE FUNCTION api.sync(p_token text, p_mutations jsonb, p_known_rev bigint DEFAULT NULL)
RETURNS jsonb
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path = app, public, pg_temp
AS $$
DECLARE
    u app.users := app.require_user(p_token);
    m jsonb;
    ent text;
    d jsonb;
    ch boolean;
    changed boolean := false;
    v_rev bigint;
BEGIN
    IF p_mutations IS NULL OR jsonb_typeof(p_mutations) <> 'array' THEN
        RAISE EXCEPTION 'неверный запрос';
    END IF;
    FOR m IN SELECT value FROM jsonb_array_elements(p_mutations) LOOP
        ent := COALESCE(m ->> 'entity', '');
        d := COALESCE(m -> 'data', '{}'::jsonb);
        BEGIN
            IF ent = 'order' THEN
                ch := app.apply_order(u, d);
            ELSIF ent = 'address' THEN
                ch := app.apply_address(u, d);
            ELSIF ent = 'address_merge' THEN
                ch := app.apply_address_merge(u, d);
            ELSIF ent = 'district' THEN
                ch := app.apply_district(u, d);
            ELSIF ent = 'pump' THEN
                ch := app.apply_pump(u, d);
            ELSIF ent = 'setting' THEN
                ch := app.apply_setting(u, d);
            ELSIF ent = 'expense' THEN
                ch := app.apply_expense(u, d);
            ELSIF ent = 'deduction' THEN
                ch := app.apply_deduction(u, d);
            ELSIF ent = 'shift' THEN
                ch := app.apply_shift(u, d);
            ELSIF ent = 'user' THEN
                ch := app.apply_user(u, d);
            ELSIF ent = 'user_create' THEN
                ch := app.apply_user_create(u, d);
            ELSE
                RAISE EXCEPTION 'неизвестная сущность';
            END IF;
            IF ch THEN
                changed := true;
            END IF;
        EXCEPTION WHEN others THEN
            RETURN jsonb_build_object('ok', false, 'error', ent || ': ' || SQLERRM);
        END;
    END LOOP;
    SELECT * INTO u FROM app.user_by_token(p_token);
    SELECT COALESCE(NULLIF(value, ''), '0')::bigint INTO v_rev FROM app.meta WHERE key = 'rev';
    v_rev := COALESCE(v_rev, 0);
    IF NOT changed AND p_known_rev IS NOT NULL AND p_known_rev = v_rev THEN
        RETURN jsonb_build_object('ok', true, 'unchanged', true, 'rev', v_rev);
    END IF;
    RETURN jsonb_build_object('ok', true, 'rev', v_rev, 'snapshot', app.snapshot(u));
END
$$;

REVOKE ALL ON FUNCTION api.sync(text, jsonb, bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION api.sync(text, jsonb, bigint) TO wd_client;
