-- Известные данные заказа для адреса: последние введённые значения
-- (телефон, цена за бутыль, оплата, бутыли, помпы, залог, примечание,
-- район, организация, курьер) для автозаполнения новых заказов.
ALTER TABLE app.addresses
    ADD COLUMN IF NOT EXISTS defaults jsonb NOT NULL DEFAULT '{}'::jsonb;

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
        'defaults', COALESCE(a.defaults, '{}'::jsonb),
        'updatedAt', a.updated_at
    )
    || CASE WHEN a.deleted THEN jsonb_build_object('deleted', true) ELSE '{}'::jsonb END
$$;

CREATE OR REPLACE FUNCTION app.apply_address(u app.users, data jsonb) RETURNS boolean
LANGUAGE plpgsql AS $$
DECLARE
    v_id text := app.jtext(data, 'id');
    v_updated bigint := app.jbigint(data, 'updatedAt');
    existing app.addresses;
    has_existing boolean;
    v_now bigint := app.now_ms();
    v_has_defaults boolean := jsonb_typeof(data->'defaults') = 'object';
    v_defaults jsonb := CASE WHEN jsonb_typeof(data->'defaults') = 'object' THEN data->'defaults' ELSE '{}'::jsonb END;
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
        phones, aliases, defaults, updated_at, deleted
    ) VALUES (
        v_id, trim(app.jtext(data, 'canonical')), app.jtext(data, 'districtId'),
        app.jfloat_opt(data, 'pricePerBottle'), app.jbool(data, 'isOrg'), app.jbool(data, 'isPermanent'),
        app.jtext(data, 'notes'), app.jfloat(data, 'balance'),
        to_jsonb(app.jtext_array(data, 'phones')), to_jsonb(app.jtext_array(data, 'aliases')),
        v_defaults, v_updated, app.jbool(data, 'deleted')
    )
    ON CONFLICT (id) DO UPDATE SET
        canonical = excluded.canonical, district_id = excluded.district_id,
        price_per_bottle = excluded.price_per_bottle, is_org = excluded.is_org,
        is_permanent = excluded.is_permanent, notes = excluded.notes, balance = excluded.balance,
        phones = excluded.phones, aliases = excluded.aliases,
        defaults = CASE WHEN v_has_defaults THEN excluded.defaults ELSE COALESCE(existing.defaults, '{}'::jsonb) END,
        updated_at = excluded.updated_at, deleted = excluded.deleted;
    PERFORM app.audit(u.id, u.name, 'address', v_id,
        CASE WHEN has_existing THEN 'update' ELSE 'create' END, trim(app.jtext(data, 'canonical')));
    RETURN true;
END
$$;
