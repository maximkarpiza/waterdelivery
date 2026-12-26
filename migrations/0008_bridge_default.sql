-- Включаем переходный мост в текущую рабочую Google Таблицу OrderControl:
-- старые сотрудники продолжают работать в прежнем приложении и видят заказы,
-- созданные в новом приложении через Apps Script Web App.
UPDATE app.settings
SET value = 'https://script.google.com/macros/s/AKfycbx--hHP_xxnAL-_Hth_RPK8Rt7n1COT6SlpdBIi8qolJVcuWbhKzWKt1fUp_YOMwkXp-A/exec',
    updated_at = (extract(epoch FROM now()) * 1000)::bigint
WHERE key = 'bridge_url' AND trim(COALESCE(value, '')) = '';

INSERT INTO app.settings (key, value, updated_at)
SELECT 'bridge_url',
       'https://script.google.com/macros/s/AKfycbx--hHP_xxnAL-_Hth_RPK8Rt7n1COT6SlpdBIi8qolJVcuWbhKzWKt1fUp_YOMwkXp-A/exec',
       (extract(epoch FROM now()) * 1000)::bigint
WHERE NOT EXISTS (SELECT 1 FROM app.settings WHERE key = 'bridge_url');
