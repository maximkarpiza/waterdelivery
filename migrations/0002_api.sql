-- JSON-хелперы
CREATE OR REPLACE FUNCTION app.jtext(data jsonb, key text) RETURNS text
LANGUAGE sql IMMUTABLE AS $$
    SELECT COALESCE(data ->> key, '')
$$;

CREATE OR REPLACE FUNCTION app.jbool(data jsonb, key text) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE jsonb_typeof(data -> key)
        WHEN 'boolean' THEN (data ->> key)::boolean
        WHEN 'number' THEN (data ->> key)::numeric <> 0
        WHEN 'string' THEN lower(data ->> key) IN ('1', 'true')
        ELSE false
    END
$$;

CREATE OR REPLACE FUNCTION app.jbigint(data jsonb, key text) RETURNS bigint
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE
        WHEN jsonb_typeof(data -> key) = 'number' THEN (data ->> key)::numeric::bigint
        WHEN (data ->> key) ~ '^-?[0-9]+$' THEN (data ->> key)::bigint
        ELSE 0
    END
$$;

CREATE OR REPLACE FUNCTION app.jint(data jsonb, key text) RETURNS integer
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE
        WHEN jsonb_typeof(data -> key) = 'number' THEN (data ->> key)::numeric::integer
        WHEN (data ->> key) ~ '^-?[0-9]+$' THEN (data ->> key)::integer
        ELSE 0
    END
$$;

CREATE OR REPLACE FUNCTION app.jfloat(data jsonb, key text) RETURNS double precision
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE
        WHEN jsonb_typeof(data -> key) = 'number' THEN (data ->> key)::double precision
        WHEN (data ->> key) ~ '^-?[0-9]+(\.[0-9]+)?$' THEN (data ->> key)::double precision
        ELSE 0
    END
$$;

CREATE OR REPLACE FUNCTION app.jfloat_opt(data jsonb, key text) RETURNS double precision
LANGUAGE sql IMMUTABLE AS $$
    SELECT CASE
        WHEN data ? key AND jsonb_typeof(data -> key) = 'number' THEN (data ->> key)::double precision
        WHEN data ? key AND (data ->> key) ~ '^-?[0-9]+(\.[0-9]+)?$' THEN (data ->> key)::double precision
        ELSE NULL
    END
$$;

CREATE OR REPLACE FUNCTION app.jtext_array(data jsonb, key text) RETURNS text[]
LANGUAGE sql IMMUTABLE AS $$
    SELECT COALESCE(array_agg(value), '{}'::text[])
    FROM jsonb_array_elements_text(
        CASE WHEN jsonb_typeof(data -> key) = 'array' THEN data -> key ELSE '[]'::jsonb END
    )
$$;

CREATE OR REPLACE FUNCTION app.is_admin(u app.users) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT 'admin' = ANY(u.roles)
$$;

CREATE OR REPLACE FUNCTION app.is_dispatcher(u app.users) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT 'admin' = ANY(u.roles) OR 'dispatcher' = ANY(u.roles)
$$;

CREATE OR REPLACE FUNCTION app.has_role_name(u app.users, role text) RETURNS boolean
LANGUAGE sql IMMUTABLE AS $$
    SELECT role = ANY(u.roles)
$$;

CREATE OR REPLACE FUNCTION app.audit(
    p_user_id text, p_user_name text, p_entity text, p_entity_id text, p_action text, p_details text
) RETURNS void
LANGUAGE sql VOLATILE AS $$
    INSERT INTO app.audit (at, user_id, user_name, entity, entity_id, action, details)
    VALUES (app.now_ms(), COALESCE(p_user_id, ''), COALESCE(p_user_name, ''), p_entity, p_entity_id, p_action, COALESCE(p_details, ''))
$$;

CREATE OR REPLACE FUNCTION app.user_json(u app.users) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object(
        'id', u.id,
        'name', u.name,
        'roles', to_jsonb(u.roles),
        'permissions', u.permissions,
        'ratePerBottle', u.rate_per_bottle,
        'courierId', u.courier_id,
        'status', u.status,
        'createdAt', u.created_at,
        'updatedAt', u.updated_at
    )
    || CASE WHEN u.device <> '' THEN jsonb_build_object('device', u.device) ELSE '{}'::jsonb END
    || CASE WHEN u.platform <> '' THEN jsonb_build_object('platform', u.platform) ELSE '{}'::jsonb END
    || CASE WHEN u.approved_at <> 0 THEN jsonb_build_object('approvedAt', u.approved_at) ELSE '{}'::jsonb END
    || CASE WHEN u.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION app.district_json(d app.districts) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object('id', d.id, 'name', d.name, 'updatedAt', d.updated_at)
        || CASE WHEN d.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION app.pump_json(p app.pumps) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object('id', p.id, 'name', p.name, 'price', p.price, 'updatedAt', p.updated_at)
        || CASE WHEN p.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION app.address_json(a app.addresses) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object(
        'id', a.id,
        'canonical', a.canonical,
        'districtId', a.district_id,
        'pricePerBottle', a.price_per_bottle,
        'isOrg', a.is_org,
        'isPermanent', a.is_permanent,
        'notes', a.notes,
        'balance', a.balance,
        'phones', a.phones,
        'aliases', a.aliases,
        'updatedAt', a.updated_at
    )
    || CASE WHEN a.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION app.order_json(o app.orders) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object(
        'id', o.id,
        'addressId', o.address_id,
        'addressText', o.address_text,
        'district', o.district,
        'phone', o.phone,
        'payment', o.payment,
        'paymentDetails', o.payment_details,
        'deliveryDate', o.delivery_date,
        'kind', o.kind,
        'bottles', o.bottles,
        'pumpId', o.pump_id,
        'pumpQty', o.pump_qty,
        'priceTotal', o.price_total,
        'pricePerBottle', o.price_per_bottle,
        'isOrg', o.is_org,
        'note', o.note,
        'deposit', o.deposit,
        'depositBottles', o.deposit_bottles,
        'courierId', o.courier_id,
        'routeSeq', o.route_seq,
        'status', o.status,
        'sentAt', o.sent_at,
        'receivedAt', o.received_at,
        'viewedAt', o.viewed_at,
        'deliveredAt', o.delivered_at,
        'createdBy', o.created_by,
        'createdAt', o.created_at,
        'updatedAt', o.updated_at
    )
    || CASE WHEN o.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION app.expense_json(e app.expenses) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object(
        'id', e.id, 'userId', e.user_id, 'amount', e.amount, 'purpose', e.purpose,
        'date', e.date, 'createdAt', e.created_at, 'updatedAt', e.updated_at
    )
    || CASE WHEN e.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION app.deduction_json(d app.deductions) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object(
        'id', d.id, 'userId', d.user_id, 'amount', d.amount, 'comment', d.comment,
        'date', d.date, 'createdAt', d.created_at, 'updatedAt', d.updated_at
    )
    || CASE WHEN d.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION app.shift_json(s app.shifts) RETURNS jsonb
LANGUAGE sql IMMUTABLE AS $$
    SELECT jsonb_build_object(
        'userId', s.user_id, 'date', s.date, 'loadedAt', s.loaded_at,
        'finishedAt', s.finished_at, 'updatedAt', s.updated_at
    )
$$;

CREATE OR REPLACE FUNCTION app.user_by_token(p_token text) RETURNS app.users
LANGUAGE sql STABLE AS $$
    SELECT * FROM app.users
    WHERE token_hash = app.hash_token(p_token) AND token_hash <> ''
      AND status = 'approved' AND NOT deleted
    LIMIT 1
$$;

CREATE OR REPLACE FUNCTION app.require_user(p_token text) RETURNS app.users
LANGUAGE plpgsql STABLE AS $$
DECLARE
    u app.users;
BEGIN
    SELECT * INTO u FROM app.user_by_token(p_token);
    IF NOT FOUND THEN
        RAISE EXCEPTION 'требуется авторизация';
    END IF;
    RETURN u;
END
$$;

CREATE OR REPLACE FUNCTION app.snapshot(p_me app.users) RETURNS jsonb
LANGUAGE plpgsql STABLE AS $$
DECLARE
    v_rev bigint;
    v_settings jsonb;
    v_meta jsonb;
BEGIN
    SELECT COALESCE(NULLIF(value, ''), '0')::bigint INTO v_rev FROM app.meta WHERE key = 'rev';
    v_rev := COALESCE(v_rev, 0);

    SELECT COALESCE(jsonb_object_agg(key, value), '{}'::jsonb) INTO v_settings FROM app.settings;
    SELECT COALESCE(jsonb_object_agg(key, value), '{}'::jsonb) INTO v_meta
    FROM app.meta
    WHERE key IN ('tariffs', 'deposit', 'pump_price', 'city', 'service_min', 'group_radius', 'default_rate', 'geoapify_key');

    RETURN jsonb_build_object(
        'rev', v_rev,
        'serverTime', app.now_ms(),
        'me', app.user_json(p_me),
        'users', COALESCE((
            SELECT jsonb_agg(app.user_json(u) ORDER BY u.created_at)
            FROM app.users u WHERE NOT u.deleted
        ), '[]'::jsonb),
        'districts', COALESCE((
            SELECT jsonb_agg(app.district_json(d) ORDER BY d.name)
            FROM app.districts d
        ), '[]'::jsonb),
        'pumps', COALESCE((
            SELECT jsonb_agg(app.pump_json(p) ORDER BY p.name)
            FROM app.pumps p
        ), '[]'::jsonb),
        'addresses', COALESCE((
            SELECT jsonb_agg(app.address_json(a) ORDER BY a.canonical)
            FROM app.addresses a
        ), '[]'::jsonb),
        'orders', COALESCE((
            SELECT jsonb_agg(app.order_json(o) ORDER BY o.created_at)
            FROM app.orders o
            WHERE o.status <> 'delivered' OR o.delivery_date >= (app.business_today()::date - 60)::text OR o.delivery_date = ''
        ), '[]'::jsonb),
        'expenses', COALESCE((
            SELECT jsonb_agg(app.expense_json(e) ORDER BY e.created_at)
            FROM app.expenses e
        ), '[]'::jsonb),
        'deductions', COALESCE((
            SELECT jsonb_agg(app.deduction_json(d) ORDER BY d.created_at)
            FROM app.deductions d
        ), '[]'::jsonb),
        'shifts', COALESCE((
            SELECT jsonb_agg(app.shift_json(s))
            FROM app.shifts s
        ), '[]'::jsonb),
        'settings', v_meta || v_settings
    );
END
$$;

-- ---------- применение мутаций ----------

CREATE OR REPLACE FUNCTION app.apply_order(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_now bigint := app.now_ms();
    v_updated bigint := app.jbigint(data, 'updatedAt');
    existing app.orders;
    has_existing boolean;
    v_status text;
    v_payment text;
    v_kind text;
    v_delivery text;
    v_payment_details text;
    v_note text;
    v_viewed bigint;
    v_delivered bigint;
    v_sent bigint;
    v_received bigint;
    v_courier text;
    v_holidays jsonb := '[]'::jsonb;
    v_raw_holidays text;
    v_d date;
BEGIN
    IF v_id = '' THEN
        RAISE EXCEPTION 'нет id';
    END IF;
    IF v_updated = 0 THEN
        v_updated := v_now;
    END IF;
    SELECT * INTO existing FROM app.orders WHERE id = v_id;
    has_existing := FOUND;

    IF NOT app.is_dispatcher(u) THEN
        IF NOT has_existing OR existing.courier_id <> u.id THEN
            RAISE EXCEPTION 'нет прав на этот заказ';
        END IF;
        IF v_updated < existing.updated_at THEN
            RETURN false;
        END IF;
        v_status := app.jtext(data, 'status');
        v_viewed := app.jbigint(data, 'viewedAt');
        v_delivered := app.jbigint(data, 'deliveredAt');
        v_payment := app.jtext(data, 'payment');
        v_payment_details := app.jtext(data, 'paymentDetails');
        v_note := app.jtext(data, 'note');
        IF v_status = 'delivered' AND v_delivered = 0 THEN
            v_delivered := v_now;
        END IF;
        IF v_status = 'viewed' AND v_viewed = 0 THEN
            v_viewed := v_now;
        END IF;
        UPDATE app.orders
        SET status = v_status, viewed_at = v_viewed, delivered_at = v_delivered,
            payment = v_payment, payment_details = v_payment_details, note = v_note,
            updated_at = v_now
        WHERE id = v_id;
        PERFORM app.audit(u.id, u.name, 'order', v_id, 'courier-update', v_status);
        RETURN true;
    END IF;

    IF has_existing AND existing.updated_at > v_updated THEN
        RETURN false;
    END IF;

    v_status := NULLIF(app.jtext(data, 'status'), '');
    v_status := COALESCE(v_status, 'new');
    v_payment := NULLIF(app.jtext(data, 'payment'), '');
    v_payment := COALESCE(v_payment, 'cash');
    v_kind := NULLIF(app.jtext(data, 'kind'), '');
    v_kind := COALESCE(v_kind, 'water');
    v_delivery := NULLIF(app.jtext(data, 'deliveryDate'), '');
    v_delivery := COALESCE(v_delivery, app.business_today());
    v_courier := app.jtext(data, 'courierId');

    SELECT value INTO v_raw_holidays FROM app.settings WHERE key = 'holidays';
    BEGIN
        v_holidays := COALESCE(v_raw_holidays, '[]')::jsonb;
    EXCEPTION WHEN others THEN
        v_holidays := '[]'::jsonb;
    END;

    BEGIN
        v_d := v_delivery::date;
        FOR i IN 1..366 LOOP
            IF extract(dow FROM v_d)::int <> 0 AND NOT EXISTS (
                SELECT 1 FROM jsonb_array_elements_text(
                    CASE WHEN jsonb_typeof(v_holidays) = 'array' THEN v_holidays ELSE '[]'::jsonb END
                ) h WHERE trim(h) = v_d::text
            ) THEN
                EXIT;
            END IF;
            v_d := v_d + 1;
        END LOOP;
        v_delivery := v_d::text;
    EXCEPTION WHEN others THEN
        -- нераспознанная дата сохраняется как есть (как в прежнем сервере)
        NULL;
    END;

    v_sent := app.jbigint(data, 'sentAt');
    IF v_status = 'sent' AND v_sent = 0 THEN
        v_sent := v_now;
    END IF;
    IF v_status = 'assigned' AND v_courier = '' THEN
        RAISE EXCEPTION 'не указан курьер';
    END IF;
    v_received := app.jbigint(data, 'receivedAt');
    v_viewed := app.jbigint(data, 'viewedAt');
    v_delivered := app.jbigint(data, 'deliveredAt');

    INSERT INTO app.orders (
        id, address_id, address_text, district, phone, payment, payment_details, delivery_date, kind,
        bottles, pump_id, pump_qty, price_total, price_per_bottle, is_org, note, deposit, deposit_bottles,
        courier_id, route_seq, status, sent_at, received_at, viewed_at, delivered_at,
        created_by, created_at, updated_at, deleted
    ) VALUES (
        v_id, app.jtext(data, 'addressId'), app.jtext(data, 'addressText'), app.jtext(data, 'district'),
        app.jtext(data, 'phone'), v_payment, app.jtext(data, 'paymentDetails'), v_delivery, v_kind,
        app.jint(data, 'bottles'), app.jtext(data, 'pumpId'), app.jint(data, 'pumpQty'),
        app.jfloat(data, 'priceTotal'), app.jfloat_opt(data, 'pricePerBottle'), app.jbool(data, 'isOrg'),
        app.jtext(data, 'note'), app.jfloat(data, 'deposit'), app.jint(data, 'depositBottles'),
        v_courier, app.jint(data, 'routeSeq'), v_status, v_sent, v_received, v_viewed, v_delivered,
        COALESCE(NULLIF(app.jtext(data, 'createdBy'), ''), CASE WHEN has_existing THEN existing.created_by ELSE u.id END),
        CASE WHEN has_existing THEN existing.created_at ELSE COALESCE(NULLIF(app.jbigint(data, 'createdAt'), 0), v_now) END,
        v_updated, app.jbool(data, 'deleted')
    )
    ON CONFLICT (id) DO UPDATE SET
        address_id = excluded.address_id, address_text = excluded.address_text, district = excluded.district,
        phone = excluded.phone, payment = excluded.payment, payment_details = excluded.payment_details,
        delivery_date = excluded.delivery_date, kind = excluded.kind, bottles = excluded.bottles,
        pump_id = excluded.pump_id, pump_qty = excluded.pump_qty, price_total = excluded.price_total,
        price_per_bottle = excluded.price_per_bottle, is_org = excluded.is_org, note = excluded.note,
        deposit = excluded.deposit, deposit_bottles = excluded.deposit_bottles, courier_id = excluded.courier_id,
        route_seq = excluded.route_seq, status = excluded.status, sent_at = excluded.sent_at,
        received_at = excluded.received_at, viewed_at = excluded.viewed_at, delivered_at = excluded.delivered_at,
        updated_at = excluded.updated_at, deleted = excluded.deleted;

    PERFORM app.audit(u.id, u.name, 'order', v_id,
        CASE WHEN has_existing THEN 'update' ELSE 'create' END,
        v_status || ' ' || to_char(app.jfloat(data, 'priceTotal'), 'FM999999990'));
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_address(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_updated bigint := app.jbigint(data, 'updatedAt');
    existing app.addresses;
    has_existing boolean;
    v_now bigint := app.now_ms();
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_id = '' THEN
        v_id := app.new_id('a');
    END IF;
    SELECT * INTO existing FROM app.addresses WHERE id = v_id;
    has_existing := FOUND;
    IF has_existing AND existing.updated_at > v_updated AND v_updated <> 0 THEN
        RETURN false;
    END IF;
    IF v_updated = 0 THEN
        v_updated := v_now;
    END IF;
    INSERT INTO app.addresses (
        id, canonical, district_id, price_per_bottle, is_org, is_permanent, notes, balance,
        phones, aliases, updated_at, deleted
    ) VALUES (
        v_id, trim(app.jtext(data, 'canonical')), app.jtext(data, 'districtId'),
        app.jfloat_opt(data, 'pricePerBottle'), app.jbool(data, 'isOrg'), app.jbool(data, 'isPermanent'),
        app.jtext(data, 'notes'), app.jfloat(data, 'balance'),
        to_jsonb(app.jtext_array(data, 'phones')), to_jsonb(app.jtext_array(data, 'aliases')),
        v_updated, app.jbool(data, 'deleted')
    )
    ON CONFLICT (id) DO UPDATE SET
        canonical = excluded.canonical, district_id = excluded.district_id,
        price_per_bottle = excluded.price_per_bottle, is_org = excluded.is_org,
        is_permanent = excluded.is_permanent, notes = excluded.notes, balance = excluded.balance,
        phones = excluded.phones, aliases = excluded.aliases, updated_at = excluded.updated_at,
        deleted = excluded.deleted;
    PERFORM app.audit(u.id, u.name, 'address', v_id,
        CASE WHEN has_existing THEN 'update' ELSE 'create' END, trim(app.jtext(data, 'canonical')));
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.norm_addr(p text) RETURNS text
LANGUAGE sql IMMUTABLE AS $$
    SELECT btrim(regexp_replace(lower(translate(COALESCE(p, ''), 'Ёё', 'Ее')), '\s+', ' ', 'g'))
$$;

CREATE OR REPLACE FUNCTION app.apply_address_merge(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_from_id text := app.jtext(data, 'fromId');
    v_to_id text := app.jtext(data, 'toId');
    v_updated bigint := app.jbigint(data, 'updatedAt');
    v_now bigint := app.now_ms();
    v_from app.addresses;
    v_to app.addresses;
    v_alias text;
    v_aliases jsonb := '[]'::jsonb;
    v_seen_alias text[] := '{}';
    v_norm text;
    v_phones jsonb := '[]'::jsonb;
    v_seen_phone text[] := '{}';
    v_phone text;
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_from_id = '' OR v_to_id = '' OR v_from_id = v_to_id THEN
        RAISE EXCEPTION 'нужны два разных адреса';
    END IF;
    SELECT * INTO v_from FROM app.addresses WHERE id = v_from_id;
    IF NOT FOUND OR v_from.deleted THEN
        RAISE EXCEPTION 'объединяемый адрес не найден';
    END IF;
    SELECT * INTO v_to FROM app.addresses WHERE id = v_to_id;
    IF NOT FOUND OR v_to.deleted THEN
        RAISE EXCEPTION 'основной адрес не найден';
    END IF;
    IF v_updated > v_now THEN
        v_now := v_updated;
    END IF;

    FOR v_alias IN SELECT jsonb_array_elements_text(v_to.aliases) LOOP
        v_alias := trim(v_alias);
        v_norm := app.norm_addr(v_alias);
        IF v_alias <> '' AND v_norm <> app.norm_addr(v_to.canonical) AND NOT (v_norm = ANY(v_seen_alias)) THEN
            v_seen_alias := array_append(v_seen_alias, v_norm);
            v_aliases := v_aliases || to_jsonb(v_alias);
        END IF;
    END LOOP;
    v_alias := trim(v_from.canonical);
    v_norm := app.norm_addr(v_alias);
    IF v_alias <> '' AND v_norm <> app.norm_addr(v_to.canonical) AND NOT (v_norm = ANY(v_seen_alias)) THEN
        v_seen_alias := array_append(v_seen_alias, v_norm);
        v_aliases := v_aliases || to_jsonb(v_alias);
    END IF;
    FOR v_alias IN SELECT jsonb_array_elements_text(v_from.aliases) LOOP
        v_alias := trim(v_alias);
        v_norm := app.norm_addr(v_alias);
        IF v_alias <> '' AND v_norm <> app.norm_addr(v_to.canonical) AND NOT (v_norm = ANY(v_seen_alias)) THEN
            v_seen_alias := array_append(v_seen_alias, v_norm);
            v_aliases := v_aliases || to_jsonb(v_alias);
        END IF;
    END LOOP;

    FOR v_phone IN
        SELECT value FROM jsonb_array_elements_text(v_to.phones)
        UNION ALL
        SELECT value FROM jsonb_array_elements_text(v_from.phones)
    LOOP
        v_phone := trim(v_phone);
        IF v_phone <> '' AND NOT (v_phone = ANY(v_seen_phone)) THEN
            v_seen_phone := array_append(v_seen_phone, v_phone);
            v_phones := v_phones || to_jsonb(v_phone);
        END IF;
    END LOOP;

    IF v_to.district_id = '' AND v_from.district_id <> '' THEN
        v_to.district_id := v_from.district_id;
    END IF;
    IF v_to.price_per_bottle IS NULL AND v_from.price_per_bottle IS NOT NULL THEN
        v_to.price_per_bottle := v_from.price_per_bottle;
    END IF;
    IF NOT v_to.is_org AND v_from.is_org THEN
        v_to.is_org := true;
    END IF;

    UPDATE app.orders
    SET address_id = v_to.id, address_text = v_to.canonical,
        district = CASE WHEN district = '' THEN v_to.district_id ELSE district END,
        updated_at = v_now
    WHERE address_id = v_from_id;

    UPDATE app.addresses
    SET district_id = v_to.district_id, price_per_bottle = v_to.price_per_bottle,
        is_org = v_to.is_org, phones = v_phones, aliases = v_aliases, updated_at = v_now
    WHERE id = v_to_id;

    UPDATE app.addresses SET deleted = true, updated_at = v_now WHERE id = v_from_id;

    PERFORM app.audit(u.id, u.name, 'address', v_to_id, 'merge', v_from.canonical || ' → ' || v_to.canonical);
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_district(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_name text := trim(app.jtext(data, 'name'));
    v_updated bigint := app.jbigint(data, 'updatedAt');
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_name = '' THEN
        RAISE EXCEPTION 'пустое название';
    END IF;
    IF v_id = '' THEN
        v_id := app.new_id('d');
    END IF;
    IF v_updated = 0 THEN
        v_updated := app.now_ms();
    END IF;
    INSERT INTO app.districts (id, name, updated_at, deleted)
    VALUES (v_id, v_name, v_updated, app.jbool(data, 'deleted'))
    ON CONFLICT (id) DO UPDATE SET name = excluded.name, updated_at = excluded.updated_at, deleted = excluded.deleted;
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_pump(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_name text := trim(app.jtext(data, 'name'));
    v_updated bigint := app.jbigint(data, 'updatedAt');
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_name = '' THEN
        RAISE EXCEPTION 'пустое название';
    END IF;
    IF v_id = '' THEN
        v_id := app.new_id('p');
    END IF;
    IF v_updated = 0 THEN
        v_updated := app.now_ms();
    END IF;
    INSERT INTO app.pumps (id, name, price, updated_at, deleted)
    VALUES (v_id, v_name, app.jfloat(data, 'price'), v_updated, app.jbool(data, 'deleted'))
    ON CONFLICT (id) DO UPDATE SET name = excluded.name, price = excluded.price,
        updated_at = excluded.updated_at, deleted = excluded.deleted;
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_setting(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_key text := trim(app.jtext(data, 'key'));
    v_value text := app.jtext(data, 'value');
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_key = '' THEN
        RAISE EXCEPTION 'нет ключа';
    END IF;
    IF v_key IN ('deposit', 'pump_price') AND NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF v_key IN ('tariffs', 'deposit', 'pump_price', 'city', 'service_min', 'group_radius', 'default_rate', 'geoapify_key') THEN
        INSERT INTO app.meta (key, value) VALUES (v_key, v_value)
        ON CONFLICT (key) DO UPDATE SET value = excluded.value;
        RETURN true;
    ELSIF v_key IN ('order_start', 'order_days', 'bonus', 'bridge_url', 'places', 'holidays') THEN
        INSERT INTO app.settings (key, value, updated_at) VALUES (v_key, v_value, app.now_ms())
        ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at;
        RETURN true;
    ELSE
        RAISE EXCEPTION 'неизвестная настройка';
    END IF;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_expense(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_user text := NULLIF(app.jtext(data, 'userId'), '');
    v_now bigint := app.now_ms();
    v_updated bigint := app.jbigint(data, 'updatedAt');
    v_date text := NULLIF(app.jtext(data, 'date'), '');
    v_created bigint := app.jbigint(data, 'createdAt');
BEGIN
    v_user := COALESCE(v_user, u.id);
    IF NOT app.is_dispatcher(u) AND v_user <> u.id THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_id = '' THEN
        v_id := app.new_id('e');
        v_created := v_now;
    END IF;
    IF v_updated = 0 THEN
        v_updated := v_now;
    END IF;
    IF v_created = 0 THEN
        v_created := v_now;
    END IF;
    v_date := COALESCE(v_date, app.business_today());
    INSERT INTO app.expenses (id, user_id, amount, purpose, date, created_at, updated_at, deleted)
    VALUES (v_id, v_user, app.jfloat(data, 'amount'), app.jtext(data, 'purpose'), v_date, v_created, v_updated, app.jbool(data, 'deleted'))
    ON CONFLICT (id) DO UPDATE SET
        user_id = excluded.user_id, amount = excluded.amount, purpose = excluded.purpose,
        date = excluded.date, updated_at = excluded.updated_at, deleted = excluded.deleted;
    PERFORM app.audit(u.id, u.name, 'expense', v_id, 'save',
        to_char(app.jfloat(data, 'amount'), 'FM999999990') || ' ' || app.jtext(data, 'purpose'));
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_deduction(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_now bigint := app.now_ms();
    v_updated bigint := app.jbigint(data, 'updatedAt');
    v_date text := NULLIF(app.jtext(data, 'date'), '');
    v_created bigint := app.jbigint(data, 'createdAt');
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF v_id = '' THEN
        v_id := app.new_id('ded');
        v_created := v_now;
    END IF;
    IF v_updated = 0 THEN
        v_updated := v_now;
    END IF;
    IF v_created = 0 THEN
        v_created := v_now;
    END IF;
    v_date := COALESCE(v_date, app.business_today());
    INSERT INTO app.deductions (id, user_id, amount, comment, date, created_at, updated_at, deleted)
    VALUES (v_id, app.jtext(data, 'userId'), app.jfloat(data, 'amount'), app.jtext(data, 'comment'), v_date, v_created, v_updated, app.jbool(data, 'deleted'))
    ON CONFLICT (id) DO UPDATE SET
        user_id = excluded.user_id, amount = excluded.amount, comment = excluded.comment,
        date = excluded.date, updated_at = excluded.updated_at, deleted = excluded.deleted;
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_shift(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_user text := NULLIF(app.jtext(data, 'userId'), '');
    v_date text := NULLIF(app.jtext(data, 'date'), '');
    v_updated bigint := app.jbigint(data, 'updatedAt');
BEGIN
    v_user := COALESCE(v_user, u.id);
    IF NOT app.is_dispatcher(u) AND v_user <> u.id THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    v_date := COALESCE(v_date, app.business_today());
    IF v_updated = 0 THEN
        v_updated := app.now_ms();
    END IF;
    INSERT INTO app.shifts (user_id, date, loaded_at, finished_at, updated_at)
    VALUES (v_user, v_date, app.jbigint(data, 'loadedAt'), app.jbigint(data, 'finishedAt'), v_updated)
    ON CONFLICT (user_id, date) DO UPDATE SET
        loaded_at = excluded.loaded_at, finished_at = excluded.finished_at, updated_at = excluded.updated_at;
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_user_create(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_name text := trim(app.jtext(data, 'name'));
    v_roles text[] := app.jtext_array(data, 'roles');
    v_perms jsonb;
    v_now bigint := app.now_ms();
BEGIN
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF v_name = '' THEN
        RAISE EXCEPTION 'укажите имя';
    END IF;
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        RAISE EXCEPTION 'выберите хотя бы одну роль';
    END IF;
    IF 'admin' = ANY(v_roles) THEN
        RAISE EXCEPTION 'роль администратора здесь не выдаётся';
    END IF;
    IF v_id = '' THEN
        v_id := app.new_id('u');
    END IF;
    IF data ? 'permissions' AND jsonb_typeof(data -> 'permissions') = 'object' THEN
        v_perms := data -> 'permissions';
    ELSE
        v_perms := '{"show_phone":true}'::jsonb;
    END IF;
    INSERT INTO app.users (id, name, roles, permissions, rate_per_bottle, courier_id, status,
        token_hash, poll_token_hash, created_at, approved_at, updated_at, deleted)
    VALUES (v_id, v_name, v_roles, v_perms, app.jfloat(data, 'ratePerBottle'), app.jtext(data, 'courierId'),
        'approved', '', '', v_now, v_now, v_now, false);
    PERFORM app.audit(u.id, u.name, 'user', v_id, 'create', v_name || ' (' || array_to_string(v_roles, ',') || ')');
    RETURN true;
END
$$;

CREATE OR REPLACE FUNCTION app.apply_user(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    target app.users;
    v_roles text[];
    v_perms jsonb;
    v_name text;
    v_rate double precision;
    v_courier text;
    v_status text;
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет прав';
    END IF;
    IF NOT app.is_admin(u) THEN
        IF NOT (data ? 'ratePerBottle') OR EXISTS (
            SELECT 1 FROM jsonb_object_keys(data) k WHERE k NOT IN ('id', 'ratePerBottle', 'updatedAt')
        ) THEN
            RAISE EXCEPTION 'диспетчер может менять только ставку за бутыль';
        END IF;
    END IF;
    SELECT * INTO target FROM app.users WHERE id = v_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'пользователь не найден';
    END IF;
    v_roles := app.jtext_array(data, 'roles');
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        v_roles := target.roles;
    END IF;
    IF data ? 'permissions' AND jsonb_typeof(data -> 'permissions') = 'object' THEN
        v_perms := data -> 'permissions';
    ELSE
        v_perms := target.permissions;
    END IF;
    v_name := NULLIF(trim(app.jtext(data, 'name')), '');
    v_name := COALESCE(v_name, target.name);
    v_rate := target.rate_per_bottle;
    IF data ? 'ratePerBottle' AND jsonb_typeof(data -> 'ratePerBottle') <> 'null' THEN
        v_rate := app.jfloat(data, 'ratePerBottle');
    END IF;
    v_courier := target.courier_id;
    IF data ? 'courierId' AND jsonb_typeof(data -> 'courierId') <> 'null' THEN
        v_courier := app.jtext(data, 'courierId');
    END IF;
    v_status := NULLIF(app.jtext(data, 'status'), '');
    v_status := COALESCE(v_status, target.status);
    UPDATE app.users SET
        name = v_name, roles = v_roles, permissions = v_perms, rate_per_bottle = v_rate,
        courier_id = v_courier, status = v_status, updated_at = app.now_ms(),
        deleted = (app.jbool(data, 'deleted') OR target.deleted)
    WHERE id = v_id;
    PERFORM app.audit(u.id, u.name, 'user', v_id, 'update', array_to_string(v_roles, ','));
    RETURN true;
END
$$;

-- ---------- API ----------

CREATE OR REPLACE FUNCTION api.health() RETURNS jsonb
LANGUAGE sql STABLE AS $$
    SELECT jsonb_build_object('ok', true, 'service', 'waterdelivery', 'time', app.now_ms())
$$;

CREATE OR REPLACE FUNCTION api.login_admin(p_login text, p_password text) RETURNS jsonb
LANGUAGE plpgsql AS $$
DECLARE
    v_hash text;
    v_user app.users;
    v_token text;
    v_now bigint := app.now_ms();
BEGIN
    SELECT password_hash INTO v_hash FROM app.admin_auth WHERE login = trim(COALESCE(p_login, ''));
    IF v_hash IS NULL OR crypt(COALESCE(p_password, ''), v_hash) <> v_hash THEN
        RAISE EXCEPTION 'неверный логин или пароль';
    END IF;
    SELECT * INTO v_user FROM app.users
    WHERE 'admin' = ANY(roles) AND NOT deleted
    ORDER BY CASE WHEN id = 'u-admin' THEN 0 ELSE 1 END, created_at
    LIMIT 1;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'учётная запись администратора не найдена';
    END IF;
    v_token := encode(gen_random_bytes(20), 'hex');
    UPDATE app.users SET token_hash = app.hash_token(v_token), updated_at = v_now WHERE id = v_user.id;
    v_user.updated_at := v_now;
    PERFORM app.audit(v_user.id, v_user.name, 'auth', v_user.id, 'admin-login', '');
    RETURN jsonb_build_object('ok', true, 'token', v_token, 'me', app.user_json(v_user));
END
$$;

CREATE OR REPLACE FUNCTION api.request_access(p_name text, p_device text, p_platform text) RETURNS jsonb
LANGUAGE plpgsql AS $$
DECLARE
    v_name text := trim(COALESCE(p_name, ''));
    v_now bigint := app.now_ms();
    v_poll text := encode(gen_random_bytes(16), 'hex');
    existing app.users;
    v_id text;
BEGIN
    IF v_name = '' THEN
        RAISE EXCEPTION 'укажите имя';
    END IF;
    SELECT * INTO existing FROM app.users
    WHERE status = 'approved' AND NOT deleted
      AND id <> 'u-admin' AND NOT ('admin' = ANY(roles))
      AND lower(trim(name)) = lower(v_name)
    ORDER BY created_at
    LIMIT 1;
    IF FOUND THEN
        UPDATE app.users
        SET poll_token_hash = app.hash_token(v_poll), device = COALESCE(p_device, ''),
            platform = COALESCE(p_platform, ''), updated_at = v_now
        WHERE id = existing.id;
        PERFORM app.audit('', v_name, 'access', existing.id, 'auto-bind', COALESCE(p_platform, ''));
        RETURN jsonb_build_object('ok', true, 'userId', existing.id, 'pollToken', v_poll);
    END IF;
    v_id := app.new_id('u');
    INSERT INTO app.users (id, name, roles, permissions, status, poll_token_hash, device, platform,
        created_at, updated_at, deleted)
    VALUES (v_id, v_name, ARRAY['dispatcher'], '{"show_phone":true}'::jsonb, 'pending',
        app.hash_token(v_poll), COALESCE(p_device, ''), COALESCE(p_platform, ''), v_now, v_now, false);
    PERFORM app.audit('', v_name, 'access', v_id, 'request', COALESCE(p_platform, ''));
    RETURN jsonb_build_object('ok', true, 'userId', v_id, 'pollToken', v_poll);
END
$$;

CREATE OR REPLACE FUNCTION api.poll_access(p_user_id text, p_poll_token text) RETURNS jsonb
LANGUAGE plpgsql AS $$
DECLARE
    u app.users;
    v_token text;
BEGIN
    SELECT * INTO u FROM app.users
    WHERE id = COALESCE(p_user_id, '')
      AND poll_token_hash = app.hash_token(COALESCE(p_poll_token, ''))
      AND poll_token_hash <> ''
    LIMIT 1;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'заявка не найдена';
    END IF;
    IF u.status = 'approved' AND NOT u.deleted THEN
        v_token := encode(gen_random_bytes(20), 'hex');
        UPDATE app.users SET token_hash = app.hash_token(v_token), updated_at = app.now_ms() WHERE id = u.id;
        u.token_hash := app.hash_token(v_token);
        RETURN jsonb_build_object('ok', true, 'status', 'approved', 'token', v_token, 'me', app.user_json(u));
    END IF;
    IF u.status IN ('revoked', 'rejected') OR u.deleted THEN
        RETURN jsonb_build_object('ok', true, 'status', 'rejected');
    END IF;
    RETURN jsonb_build_object('ok', true, 'status', 'pending');
END
$$;

CREATE OR REPLACE FUNCTION api.snapshot(p_token text) RETURNS jsonb
LANGUAGE plpgsql STABLE AS $$
DECLARE
    u app.users := app.require_user(p_token);
BEGIN
    RETURN app.snapshot(u);
END
$$;

CREATE OR REPLACE FUNCTION api.sync(p_token text, p_mutations jsonb) RETURNS jsonb
LANGUAGE plpgsql AS $$
DECLARE
    u app.users := app.require_user(p_token);
    m jsonb;
    ent text;
    d jsonb;
    ch boolean;
    changed boolean := false;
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
    RETURN jsonb_build_object('ok', true, 'snapshot', app.snapshot(u));
END
$$;

CREATE OR REPLACE FUNCTION api.orders_history(p_token text) RETURNS jsonb
LANGUAGE plpgsql STABLE AS $$
DECLARE
    u app.users := app.require_user(p_token);
    v_orders jsonb;
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет доступа';
    END IF;
    SELECT COALESCE(jsonb_agg(app.order_json(o) ORDER BY o.delivery_date, o.created_at), '[]'::jsonb)
    INTO v_orders
    FROM app.orders o
    WHERE o.status = 'delivered' AND NOT o.deleted;
    RETURN jsonb_build_object('ok', true, 'rev', COALESCE((SELECT value::bigint FROM app.meta WHERE key = 'rev'), 0), 'orders', v_orders);
END
$$;

CREATE OR REPLACE FUNCTION api.admin_requests(p_token text) RETURNS jsonb
LANGUAGE plpgsql STABLE AS $$
DECLARE
    u app.users := app.require_user(p_token);
BEGIN
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    RETURN jsonb_build_object('ok', true, 'requests', COALESCE((
        SELECT jsonb_agg(app.user_json(x) ORDER BY x.created_at)
        FROM app.users x WHERE x.status = 'pending' AND NOT x.deleted
    ), '[]'::jsonb));
END
$$;

CREATE OR REPLACE FUNCTION api.admin_approve(p_token text, p_payload jsonb) RETURNS jsonb
LANGUAGE plpgsql AS $$
DECLARE
    u app.users := app.require_user(p_token);
    v_id text := app.jtext(p_payload, 'userId');
    target app.users;
    v_roles text[];
    v_perms jsonb;
    v_name text;
    v_rate double precision;
    v_courier text;
    v_now bigint := app.now_ms();
BEGIN
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF v_id = '' THEN
        RAISE EXCEPTION 'неверный запрос';
    END IF;
    SELECT * INTO target FROM app.users WHERE id = v_id;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'пользователь не найден';
    END IF;
    v_roles := app.jtext_array(p_payload, 'roles');
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        v_roles := target.roles;
    END IF;
    IF COALESCE(array_length(v_roles, 1), 0) = 0 THEN
        v_roles := ARRAY['dispatcher'];
    END IF;
    IF p_payload ? 'permissions' AND jsonb_typeof(p_payload -> 'permissions') = 'object' THEN
        v_perms := p_payload -> 'permissions';
    ELSE
        v_perms := target.permissions;
    END IF;
    v_name := NULLIF(trim(app.jtext(p_payload, 'name')), '');
    v_name := COALESCE(v_name, target.name);
    v_rate := app.jfloat(p_payload, 'ratePerBottle');
    IF v_rate = 0 THEN
        v_rate := target.rate_per_bottle;
    END IF;
    v_courier := app.jtext(p_payload, 'courierId');
    IF v_courier = '' THEN
        v_courier := target.courier_id;
    END IF;
    UPDATE app.users SET
        name = v_name, roles = v_roles, permissions = v_perms, rate_per_bottle = v_rate,
        courier_id = v_courier, status = 'approved',
        approved_at = CASE WHEN approved_at = 0 THEN v_now ELSE approved_at END,
        updated_at = v_now
    WHERE id = v_id;
    PERFORM app.audit(u.id, u.name, 'user', v_id, 'approve', array_to_string(v_roles, ','));
    RETURN jsonb_build_object('ok', true,
        'rev', COALESCE((SELECT value::bigint FROM app.meta WHERE key = 'rev'), 0),
        'userId', v_id);
END
$$;

CREATE OR REPLACE FUNCTION api.admin_reject(p_token text, p_user_id text) RETURNS jsonb
LANGUAGE plpgsql AS $$
DECLARE
    u app.users := app.require_user(p_token);
BEGIN
    IF NOT app.is_admin(u) THEN
        RAISE EXCEPTION 'только администратор';
    END IF;
    IF COALESCE(p_user_id, '') = '' THEN
        RAISE EXCEPTION 'неверный запрос';
    END IF;
    UPDATE app.users SET status = 'rejected', updated_at = app.now_ms() WHERE id = p_user_id;
    PERFORM app.audit(u.id, u.name, 'user', p_user_id, 'reject', '');
    RETURN jsonb_build_object('ok', true,
        'rev', COALESCE((SELECT value::bigint FROM app.meta WHERE key = 'rev'), 0));
END
$$;

CREATE OR REPLACE FUNCTION api.audit(p_token text) RETURNS jsonb
LANGUAGE plpgsql STABLE AS $$
DECLARE
    u app.users := app.require_user(p_token);
BEGIN
    IF NOT app.is_dispatcher(u) THEN
        RAISE EXCEPTION 'нет доступа';
    END IF;
    RETURN jsonb_build_object('ok', true, 'audit', COALESCE((
        SELECT jsonb_agg(jsonb_build_object(
            'at', a.at, 'userName', a.user_name, 'entity', a.entity,
            'entityId', a.entity_id, 'action', a.action, 'details', a.details
        ) ORDER BY a.id DESC)
        FROM (SELECT * FROM app.audit ORDER BY id DESC LIMIT 300) a
    ), '[]'::jsonb));
END
$$;

-- Все публичные функции api.* выполняются с правами владельца (postgres).
DO $$
DECLARE
    f record;
BEGIN
    FOR f IN
        SELECT p.oid::regprocedure AS sig
        FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace
        WHERE n.nspname = 'api'
    LOOP
        EXECUTE format('ALTER FUNCTION %s SECURITY DEFINER', f.sig);
        EXECUTE format('ALTER FUNCTION %s SET search_path = app, public, pg_temp', f.sig);
    END LOOP;
END
$$;

-- Права: приложение вызывает только api.*; таблицы и внутренние функции недоступны.
REVOKE ALL ON SCHEMA app FROM PUBLIC, wd_client;
REVOKE ALL ON ALL TABLES IN SCHEMA app FROM PUBLIC, wd_client;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA app FROM PUBLIC, wd_client;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA app FROM PUBLIC, wd_client;

REVOKE ALL ON SCHEMA api FROM PUBLIC;
GRANT USAGE ON SCHEMA api TO wd_client;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA api FROM PUBLIC;
GRANT EXECUTE ON FUNCTION
    api.health(),
    api.login_admin(text, text),
    api.request_access(text, text, text),
    api.poll_access(text, text),
    api.snapshot(text),
    api.sync(text, jsonb),
    api.orders_history(text),
    api.admin_requests(text),
    api.admin_approve(text, jsonb),
    api.admin_reject(text, text),
    api.audit(text)
TO wd_client;
