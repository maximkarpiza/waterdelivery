CREATE OR REPLACE FUNCTION app.increment_rev() RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO app.meta (key, value) VALUES ('rev', '1')
    ON CONFLICT (key) DO UPDATE
        SET value = (COALESCE(NULLIF(app.meta.value, ''), '0')::bigint + 1)::text;
END
$$;

CREATE OR REPLACE FUNCTION app.bump_rev() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM app.increment_rev();
    RETURN NULL;
END
$$;

CREATE OR REPLACE FUNCTION app.bump_rev_meta() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        IF OLD.key = 'rev' THEN
            RETURN OLD;
        END IF;
    ELSE
        IF NEW.key = 'rev' THEN
            RETURN NEW;
        END IF;
    END IF;
    PERFORM app.increment_rev();
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END
$$;
