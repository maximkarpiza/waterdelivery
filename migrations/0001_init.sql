CREATE EXTENSION IF NOT EXISTS pgcrypto WITH SCHEMA public;

CREATE SCHEMA IF NOT EXISTS app;
CREATE SCHEMA IF NOT EXISTS api;

CREATE TABLE IF NOT EXISTS app.meta (
    key text PRIMARY KEY,
    value text NOT NULL
);

CREATE TABLE IF NOT EXISTS app.admin_auth (
    login text PRIMARY KEY,
    password_hash text NOT NULL,
    updated_at bigint NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS app.users (
    id text PRIMARY KEY,
    name text NOT NULL,
    roles text[] NOT NULL DEFAULT '{}',
    permissions jsonb NOT NULL DEFAULT '{}'::jsonb,
    rate_per_bottle double precision NOT NULL DEFAULT 0,
    courier_id text NOT NULL DEFAULT '',
    status text NOT NULL DEFAULT 'pending',
    token_hash text NOT NULL DEFAULT '',
    poll_token_hash text NOT NULL DEFAULT '',
    device text NOT NULL DEFAULT '',
    platform text NOT NULL DEFAULT '',
    created_at bigint NOT NULL DEFAULT 0,
    approved_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);

CREATE TABLE IF NOT EXISTS app.districts (
    id text PRIMARY KEY,
    name text NOT NULL,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);

CREATE TABLE IF NOT EXISTS app.pumps (
    id text PRIMARY KEY,
    name text NOT NULL,
    price double precision NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);

CREATE TABLE IF NOT EXISTS app.addresses (
    id text PRIMARY KEY,
    canonical text NOT NULL DEFAULT '',
    district_id text NOT NULL DEFAULT '',
    price_per_bottle double precision,
    is_org boolean NOT NULL DEFAULT false,
    is_permanent boolean NOT NULL DEFAULT false,
    notes text NOT NULL DEFAULT '',
    balance double precision NOT NULL DEFAULT 0,
    phones jsonb NOT NULL DEFAULT '[]'::jsonb,
    aliases jsonb NOT NULL DEFAULT '[]'::jsonb,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);

CREATE TABLE IF NOT EXISTS app.orders (
    id text PRIMARY KEY,
    address_id text NOT NULL DEFAULT '',
    address_text text NOT NULL DEFAULT '',
    district text NOT NULL DEFAULT '',
    phone text NOT NULL DEFAULT '',
    payment text NOT NULL DEFAULT 'cash',
    payment_details text NOT NULL DEFAULT '',
    delivery_date text NOT NULL DEFAULT '',
    kind text NOT NULL DEFAULT 'water',
    bottles integer NOT NULL DEFAULT 0,
    pump_id text NOT NULL DEFAULT '',
    pump_qty integer NOT NULL DEFAULT 0,
    price_total double precision NOT NULL DEFAULT 0,
    price_per_bottle double precision,
    is_org boolean NOT NULL DEFAULT false,
    note text NOT NULL DEFAULT '',
    deposit double precision NOT NULL DEFAULT 0,
    deposit_bottles integer NOT NULL DEFAULT 0,
    courier_id text NOT NULL DEFAULT '',
    route_seq integer NOT NULL DEFAULT 0,
    status text NOT NULL DEFAULT 'new',
    sent_at bigint NOT NULL DEFAULT 0,
    received_at bigint NOT NULL DEFAULT 0,
    viewed_at bigint NOT NULL DEFAULT 0,
    delivered_at bigint NOT NULL DEFAULT 0,
    created_by text NOT NULL DEFAULT '',
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);

CREATE TABLE IF NOT EXISTS app.expenses (
    id text PRIMARY KEY,
    user_id text NOT NULL DEFAULT '',
    amount double precision NOT NULL DEFAULT 0,
    purpose text NOT NULL DEFAULT '',
    date text NOT NULL DEFAULT '',
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);

CREATE TABLE IF NOT EXISTS app.deductions (
    id text PRIMARY KEY,
    user_id text NOT NULL DEFAULT '',
    amount double precision NOT NULL DEFAULT 0,
    comment text NOT NULL DEFAULT '',
    date text NOT NULL DEFAULT '',
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);

CREATE TABLE IF NOT EXISTS app.shifts (
    user_id text NOT NULL,
    date text NOT NULL,
    loaded_at bigint NOT NULL DEFAULT 0,
    finished_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, date)
);

CREATE TABLE IF NOT EXISTS app.settings (
    key text PRIMARY KEY,
    value text NOT NULL,
    updated_at bigint NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS app.audit (
    id bigserial PRIMARY KEY,
    at bigint NOT NULL,
    user_id text NOT NULL DEFAULT '',
    user_name text NOT NULL DEFAULT '',
    entity text NOT NULL,
    entity_id text NOT NULL,
    action text NOT NULL,
    details text NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS app.geocode_cache (
    query text PRIMARY KEY,
    lat double precision NOT NULL,
    lon double precision NOT NULL,
    label text NOT NULL DEFAULT '',
    updated_at bigint NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS orders_address_idx ON app.orders (address_id);
CREATE INDEX IF NOT EXISTS orders_courier_date_idx ON app.orders (courier_id, delivery_date);
CREATE INDEX IF NOT EXISTS orders_delivery_date_idx ON app.orders (delivery_date);
CREATE INDEX IF NOT EXISTS orders_updated_idx ON app.orders (updated_at);
CREATE INDEX IF NOT EXISTS addresses_updated_idx ON app.addresses (updated_at);
CREATE INDEX IF NOT EXISTS expenses_user_date_idx ON app.expenses (user_id, date);
CREATE INDEX IF NOT EXISTS deductions_user_date_idx ON app.deductions (user_id, date);
CREATE INDEX IF NOT EXISTS users_token_hash_idx ON app.users (token_hash);
CREATE INDEX IF NOT EXISTS users_poll_token_hash_idx ON app.users (poll_token_hash);
CREATE INDEX IF NOT EXISTS audit_at_idx ON app.audit (at);

INSERT INTO app.meta (key, value) VALUES
    ('rev', '0'),
    ('tariffs', '[{"min":1,"max":1,"price":300},{"min":2,"max":2,"price":275},{"min":3,"max":0,"price":250}]'),
    ('deposit', '600'),
    ('pump_price', '400'),
    ('city', ''),
    ('service_min', '10'),
    ('group_radius', '100'),
    ('default_rate', '0')
ON CONFLICT (key) DO NOTHING;

INSERT INTO app.users (id, name, roles, permissions, status, created_at, approved_at, updated_at)
VALUES ('u-admin', 'Администратор', ARRAY['admin'], '{"show_phone":true}'::jsonb, 'approved',
        (extract(epoch FROM now()) * 1000)::bigint, (extract(epoch FROM now()) * 1000)::bigint,
        (extract(epoch FROM now()) * 1000)::bigint)
ON CONFLICT (id) DO NOTHING;

CREATE OR REPLACE FUNCTION app.now_ms() RETURNS bigint
LANGUAGE sql STABLE AS $$
    SELECT (extract(epoch FROM now()) * 1000)::bigint
$$;

CREATE OR REPLACE FUNCTION app.business_today() RETURNS text
LANGUAGE sql STABLE AS $$
    SELECT (now() AT TIME ZONE 'Europe/Moscow')::date::text
$$;

CREATE OR REPLACE FUNCTION app.new_id(prefix text) RETURNS text
LANGUAGE sql VOLATILE AS $$
    SELECT prefix || '-' || encode(gen_random_bytes(6), 'hex')
$$;

CREATE OR REPLACE FUNCTION app.bump_rev() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO app.meta (key, value) VALUES ('rev', '1')
    ON CONFLICT (key) DO UPDATE
        SET value = (COALESCE(NULLIF(app.meta.value, ''), '0')::bigint + 1)::text;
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
    PERFORM app.bump_rev();
    IF TG_OP = 'DELETE' THEN
        RETURN OLD;
    END IF;
    RETURN NEW;
END
$$;

DROP TRIGGER IF EXISTS meta_rev_trigger ON app.meta;
CREATE TRIGGER meta_rev_trigger
    AFTER INSERT OR UPDATE OR DELETE ON app.meta
    FOR EACH ROW EXECUTE FUNCTION app.bump_rev_meta();

DO $$
DECLARE
    t text;
BEGIN
    FOREACH t IN ARRAY ARRAY['users', 'districts', 'pumps', 'addresses', 'orders', 'expenses', 'deductions', 'shifts', 'settings']
    LOOP
        EXECUTE format('DROP TRIGGER IF EXISTS rev_trigger ON app.%I', t);
        EXECUTE format(
            'CREATE TRIGGER rev_trigger AFTER INSERT OR UPDATE OR DELETE ON app.%I FOR EACH STATEMENT EXECUTE FUNCTION app.bump_rev()',
            t
        );
    END LOOP;
END
$$;

CREATE OR REPLACE FUNCTION app.hash_token(p_token text) RETURNS text
LANGUAGE sql IMMUTABLE AS $$
    SELECT encode(digest(coalesce(p_token, ''), 'sha256'), 'hex')
$$;

CREATE OR REPLACE FUNCTION app.set_admin_password(p_password text) RETURNS void
LANGUAGE sql AS $$
    INSERT INTO app.admin_auth (login, password_hash, updated_at)
    VALUES ('admin', crypt(p_password, gen_salt('bf', 10)), app.now_ms())
    ON CONFLICT (login) DO UPDATE
        SET password_hash = excluded.password_hash, updated_at = excluded.updated_at;
$$;

-- Роль приложения создаётся без пароля; пароль и LOGIN выдаёт wd-admin setup-roles.
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'wd_client') THEN
        CREATE ROLE wd_client NOLOGIN;
    END IF;
    EXECUTE format('GRANT CONNECT ON DATABASE %I TO wd_client', current_database());
END
$$;

REVOKE ALL ON SCHEMA app FROM PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA app FROM PUBLIC;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA app FROM PUBLIC;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA app FROM PUBLIC;
REVOKE CREATE ON SCHEMA public FROM PUBLIC;

ALTER DEFAULT PRIVILEGES IN SCHEMA app REVOKE EXECUTE ON FUNCTIONS FROM PUBLIC;
