-- Быстрый лимит показа заказов курьеру (send_batch_size):
-- пустое значение или 0 — курьер видит все отправленные ему заказы;
-- положительное число — на экране показываются партии указанного размера.
-- Разрешаем ключ в app.apply_setting (сохранение с экрана «Заказы» и из настроек).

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
        RAISE EXCEPTION 'пустой ключ';
    END IF;
    IF v_key IN ('deposit', 'pump_price') THEN
        IF NOT app.is_admin(u) THEN
            RAISE EXCEPTION 'только администратор';
        END IF;
        IF NOT app.admin_unlocked(u) THEN
            RAISE EXCEPTION 'admin_password_required';
        END IF;
    END IF;
    IF v_key IN ('tariffs', 'deposit', 'pump_price', 'city', 'service_min', 'group_radius', 'default_rate', 'geoapify_key') THEN
        INSERT INTO app.meta (key, value) VALUES (v_key, v_value)
        ON CONFLICT (key) DO UPDATE SET value = excluded.value;
        RETURN true;
    ELSIF v_key IN ('order_start', 'order_days', 'bonus', 'bridge_url', 'places', 'holidays', 'send_batch_size') THEN
        INSERT INTO app.settings (key, value, updated_at) VALUES (v_key, v_value, app.now_ms())
        ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at;
        RETURN true;
    ELSE
        RAISE EXCEPTION 'неизвестная настройка';
    END IF;
END
$$;
