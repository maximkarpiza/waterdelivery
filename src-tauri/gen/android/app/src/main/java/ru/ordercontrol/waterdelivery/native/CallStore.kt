package ru.ordercontrol.waterdelivery.native

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

data class StoredCall(
    val id: Long,
    val phone: String?,
    val name: String?,
    val type: String,
    val incomingAt: Long,
    val durationSec: Int,
    val processed: Boolean,
    val callLogId: Long?,
    val resolvedAt: Long,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("id", id)
        put("phone", phone ?: JSONObject.NULL)
        put("name", name ?: JSONObject.NULL)
        put("type", type)
        put("incomingAt", incomingAt)
        put("durationSec", durationSec)
        put("processed", processed)
        put("callLogId", callLogId ?: JSONObject.NULL)
        put("resolvedAt", resolvedAt)
    }
}

/**
 * Локальная база звонков (`filesDir/call_records.db`) с правилами OrderControl:
 * - отвеченный звонок сохраняется всегда;
 * - пропущенный — только в рабочее время; он остаётся локальным и не создаёт
 *   заказ, пока оператор не перезвонит успешно (>= 10 с), не нажмёт
 *   «Заказ принят» или не удалит его;
 * - каждый звонок — отдельная запись, повторные не склеиваются;
 * - один и тот же звонок не дублируется: запись с уже известным `call_log_id`
 *   не вставляется повторно, а запись без него (создана при ответе) дополняется
 *   по номеру и времени начала (окно 15 с);
 * - скрытый номер хранится с phone = NULL и сопоставляется по времени.
 */
object CallStore {

    const val TYPE_INCOMING = "incoming"
    const val TYPE_MISSED = "missed"
    const val TYPE_ANSWERED = "answered"
    const val MIN_CALLBACK_SEC = 10

    private const val DB_NAME = "call_records.db"
    private const val TABLE = "call_records"
    private const val SAME_CALL_WINDOW_MS = 15_000L
    private const val LINK_WINDOW_MS = 60 * 1000L
    private val PENDING_MISSED_UNTIL = "phone IS (SELECT phone FROM $TABLE WHERE id = ?) " +
        "AND type = ? AND processed = 0 AND incoming_at <= (SELECT incoming_at FROM $TABLE WHERE id = ?)"
    private val lock = Any()

    private fun open(context: Context): SQLiteDatabase {
        val file = File(context.filesDir, DB_NAME)
        val db = SQLiteDatabase.openOrCreateDatabase(file, null)
        db.execSQL(
            """CREATE TABLE IF NOT EXISTS $TABLE (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                phone TEXT,
                name TEXT,
                type TEXT NOT NULL,
                incoming_at INTEGER NOT NULL,
                duration_sec INTEGER NOT NULL DEFAULT 0,
                processed INTEGER NOT NULL DEFAULT 0,
                call_log_id INTEGER,
                created_at INTEGER NOT NULL,
                resolved_at INTEGER NOT NULL DEFAULT 0
            )"""
        )
        try {
            db.execSQL("ALTER TABLE $TABLE ADD COLUMN resolved_at INTEGER NOT NULL DEFAULT 0")
        } catch (_: Exception) {
        }
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_call_records_phone ON $TABLE(phone)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_call_records_call_log ON $TABLE(call_log_id)")
        db.execSQL(
            """CREATE TABLE IF NOT EXISTS call_callbacks (
                phone TEXT NOT NULL,
                at INTEGER NOT NULL,
                PRIMARY KEY(phone, at)
            )"""
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_call_callbacks_at ON call_callbacks(at)")
        return db
    }

    fun registerIncoming(
        context: Context,
        numberRaw: String?,
        answered: Boolean,
        incomingAt: Long,
        callLogId: Long?,
        durationSec: Int?,
    ): Long? = synchronized(lock) {
        val working = WorkSchedule.isWorkingAt(incomingAt)
        if (!answered && !working) return@synchronized null
        val phone = PhoneNormalizer.normalize(numberRaw)
        val duration = durationSec?.takeIf { it > 0 }
        val type = if (answered) TYPE_ANSWERED else TYPE_MISSED
        val resolvedAt = if (answered) {
            incomingAt.takeIf { it > 0 } ?: System.currentTimeMillis()
        } else {
            0L
        }

        val db = open(context)
        db.use { d ->
            if (callLogId != null && isCallLogKnown(d, callLogId)) return@synchronized null
            val name = phone?.let { ContactLookup.findName(context, it) }
            val sameCall = findSameCall(d, phone, incomingAt)

            if (sameCall != null) {
                // Один и тот же звонок: запись при ответе дополняется, а не дублируется.
                val mergedAnswered = answered || sameCall.type == TYPE_ANSWERED
                val values = ContentValues().apply {
                    put("type", if (mergedAnswered) TYPE_ANSWERED else TYPE_MISSED)
                    put("duration_sec", duration ?: sameCall.durationSec)
                    if (mergedAnswered && sameCall.resolvedAt <= 0L) {
                        put(
                            "resolved_at",
                            incomingAt.takeIf { it > 0 } ?: System.currentTimeMillis(),
                        )
                    }
                    if (sameCall.name.isNullOrBlank() && !name.isNullOrBlank()) put("name", name)
                    if (callLogId != null) put("call_log_id", callLogId)
                }
                d.update(TABLE, values, "id = ?", arrayOf(sameCall.id.toString()))
                return@synchronized sameCall.id
            }

            val values = ContentValues().apply {
                put("phone", phone)
                put("name", name)
                put("type", type)
                put("incoming_at", incomingAt)
                put("duration_sec", duration ?: 0)
                put("processed", 0)
                if (callLogId != null) put("call_log_id", callLogId)
                put("created_at", System.currentTimeMillis())
                put("resolved_at", resolvedAt)
            }
            val inserted = d.insertWithOnConflict(TABLE, null, values, SQLiteDatabase.CONFLICT_IGNORE)
            // 0 (игнорированный конфликт) или -1 — строка не вставлена.
            if (inserted <= 0L) null else inserted
        }
    }

    /** Завершение сессии PHONE_STATE: длительность/номер уточняются по журналу вызовов. */
    fun finalizeSession(context: Context, session: CallSession): Long? {
        val sessionNumber = PhoneNormalizer.normalize(session.number)
        val hasLog = CallLogReader.hasPermission(context)
        val rawEntry = if (hasLog) CallLogReader.findRawEntryForSession(context, session) else null
        // Отклонённые, заблокированные (чёрный список) и отменённые звонки не сохраняем.
        if (rawEntry != null && !CallLogReader.isStorableType(rawEntry.type)) return null
        val allowedEntry = rawEntry?.takeIf { CallLogReader.isStorableType(it.type) }
        // При доступе к журналу непропущенный входящий без записи MISSED не сохраняем:
        // если это был реальный пропущенный, его доберёт catchUp, когда журнал обновится.
        if (!session.answered && hasLog && allowedEntry == null) return null
        val answered = session.answered || allowedEntry?.answered == true

        val matchingEntry = allowedEntry?.takeIf {
            sessionNumber == null || PhoneNormalizer.normalize(it.number) == sessionNumber
        }
        val durationSec = matchingEntry?.durationSec?.takeIf { it > 0 }
            ?: if (answered) {
                ((System.currentTimeMillis() - session.startedAt) / 1000).toInt().takeIf { it > 0 }
            } else {
                null
            }

        if (sessionNumber != null) {
            return registerIncoming(
                context = context,
                numberRaw = session.number,
                answered = answered,
                incomingAt = session.startedAt,
                callLogId = matchingEntry?.id,
                durationSec = durationSec,
            )
        }

        if (matchingEntry != null && !isCallLogKnown(context, matchingEntry.id)) {
            return registerIncoming(
                context = context,
                numberRaw = matchingEntry.number,
                answered = answered,
                incomingAt = matchingEntry.date,
                callLogId = matchingEntry.id,
                durationSec = durationSec,
            )
        }

        if (!hasLog) {
            return registerIncoming(
                context = context,
                numberRaw = null,
                answered = answered,
                incomingAt = session.startedAt,
                callLogId = null,
                durationSec = durationSec,
            )
        }
        return null
    }

    /**
     * Догрузка пропущенных/входящих вызовов из системного журнала (на случай,
     * если процесс приложения не работал во время звонка), и проверка успешных
     * пере́звонов клиентам. Запись журнала, чей звонок уже сохранён при ответе
     * (без `call_log_id`), дополняет его, а не дублирует.
     */
    fun catchUp(context: Context, hours: Int): Int {
        if (!CallLogReader.hasPermission(context)) return 0
        val now = System.currentTimeMillis()
        val since = now - hours.coerceAtLeast(1) * 60L * 60L * 1000L
        val entries = CallLogReader.incomingBetween(context, since, now)

        var added = 0
        synchronized(lock) {
            val db = open(context)
            db.use { d ->
                for (entry in entries.sortedBy { it.date }) {
                    // Свежие звонки ещё обрабатывает PhoneStateReceiver.
                    if (entry.date > now - RECENT_CALL_MS) continue
                    if (isCallLogKnown(d, entry.id)) continue
                    val sameCall = findSameCall(d, PhoneNormalizer.normalize(entry.number), entry.date, LINK_WINDOW_MS)
                    if (sameCall != null) {
                        val answered = entry.answered || sameCall.type == TYPE_ANSWERED
                        val values = ContentValues().apply {
                            put("call_log_id", entry.id)
                            if (entry.durationSec > 0) put("duration_sec", entry.durationSec)
                            if (answered) {
                                put("type", TYPE_ANSWERED)
                                if (sameCall.resolvedAt <= 0L) {
                                    put("resolved_at", entry.date.takeIf { it > 0 } ?: now)
                                }
                            }
                        }
                        if (d.update(TABLE, values, "id = ?", arrayOf(sameCall.id.toString())) > 0) added++
                        continue
                    }
                    val id = registerIncoming(
                        context = context,
                        numberRaw = entry.number,
                        answered = entry.answered,
                        incomingAt = entry.date,
                        callLogId = entry.id,
                        durationSec = entry.durationSec,
                    )
                    if (id != null) added++
                }
            }
        }
        resolveCallbacks(context, hours)
        return added
    }

    /**
     * Успешный пере́звон клиенту — исходящий звонок с разговором от 10 секунд.
     * Снимает «пропущен»: запись становится отвеченной и попадает в заказы.
     */
    fun resolveCallbacks(context: Context, hours: Int): Int = synchronized(lock) {
        if (!CallLogReader.hasPermission(context)) return@synchronized 0
        val now = System.currentTimeMillis()
        val since = now - hours.coerceAtLeast(1) * 60L * 60L * 1000L
        val outgoing = CallLogReader.outgoingBetween(context, since, now)
            .filter { it.durationSec >= MIN_CALLBACK_SEC }
        if (outgoing.isEmpty()) return@synchronized 0

        var resolved = 0
        val db = open(context)
        db.use { d ->
            d.delete("call_callbacks", "at < ?", arrayOf((now - 14L * 24L * 60L * 60L * 1000L).toString()))
            for (entry in outgoing.sortedBy { it.date }) {
                val phone = PhoneNormalizer.normalize(entry.number) ?: continue
                // Запоминаем исходящий перезвон: Rust закроет по нему общие пропущенные в облаке.
                val cb = ContentValues().apply {
                    put("phone", phone)
                    put("at", entry.date.takeIf { it > 0 } ?: now)
                }
                d.insertWithOnConflict("call_callbacks", null, cb, SQLiteDatabase.CONFLICT_REPLACE)
                val ids = ArrayList<Pair<Long, Int>>()
                d.rawQuery(
                    "SELECT id, duration_sec FROM $TABLE WHERE phone = ? AND type = ? " +
                        "AND processed = 0 AND incoming_at <= ?",
                    arrayOf(phone, TYPE_MISSED, entry.date.toString()),
                ).use { c ->
                    while (c.moveToNext()) ids.add(c.getLong(0) to c.getInt(1))
                }
                for ((id, oldDuration) in ids) {
                    val values = ContentValues().apply {
                        put("type", TYPE_ANSWERED)
                        put("duration_sec", maxOf(oldDuration, entry.durationSec))
                        put("processed", 1)
                        put("resolved_at", entry.date.takeIf { it > 0 } ?: now)
                    }
                    resolved += d.update(TABLE, values, "id = ?", arrayOf(id.toString()))
                }
            }
        }
        resolved
    }

    fun list(context: Context, limit: Int): List<StoredCall> = synchronized(lock) {
        val result = ArrayList<StoredCall>()
        val safeLimit = limit.coerceIn(1, 500)
        val db = open(context)
        db.use { d ->
            d.rawQuery(
                "SELECT id, phone, name, type, incoming_at, duration_sec, processed, call_log_id, resolved_at " +
                    "FROM $TABLE ORDER BY incoming_at DESC, id DESC LIMIT ?",
                arrayOf(safeLimit.toString()),
            ).use { cursor ->
                while (cursor.moveToNext()) {
                    result.add(
                        StoredCall(
                            id = cursor.getLong(0),
                            phone = if (cursor.isNull(1)) null else cursor.getString(1),
                            name = if (cursor.isNull(2)) null else cursor.getString(2),
                            type = cursor.getString(3),
                            incomingAt = cursor.getLong(4),
                            durationSec = cursor.getInt(5),
                            processed = cursor.getInt(6) != 0,
                            callLogId = if (cursor.isNull(7)) null else cursor.getLong(7),
                            resolvedAt = if (cursor.isNull(8)) 0L else cursor.getLong(8),
                        )
                    )
                }
            }
        }
        result
    }

    fun count(context: Context): Long = synchronized(lock) {
        val db = open(context)
        db.use { d ->
            d.rawQuery("SELECT COUNT(*) FROM $TABLE", null).use { c ->
                if (c.moveToFirst()) c.getLong(0) else 0L
            }
        }
    }

    /** Подписывает сохранённые звонки именами из контактов Android (если контакт появился позже). */
    fun refreshNames(context: Context): Int = synchronized(lock) {
        if (!ContactLookup.hasPermission(context)) return 0
        val db = open(context)
        var changed = 0
        db.use { d ->
            val updates = ArrayList<Pair<Long, String>>()
            d.rawQuery(
                "SELECT id, phone FROM $TABLE WHERE phone IS NOT NULL AND trim(COALESCE(name, '')) = ''",
                null,
            ).use { c ->
                while (c.moveToNext()) {
                    val id = c.getLong(0)
                    val phone = c.getString(1) ?: continue
                    val name = ContactLookup.findName(context, phone) ?: continue
                    if (name.isNotBlank()) updates.add(id to name)
                }
            }
            for ((id, name) in updates) {
                val values = ContentValues().apply { put("name", name) }
                changed += d.update(TABLE, values, "id = ?", arrayOf(id.toString()))
            }
        }
        changed
    }

    /** Ручная отметка «Заказ принят»: снимает пропущенный звонок и все более ранние необработанные пропущенные того же номера. */
    fun markProcessed(context: Context, id: Long): Int = synchronized(lock) {
        if (id <= 0) return@synchronized 0
        val db = open(context)
        db.use { d ->
            if (!isPendingMissed(d, id)) return@synchronized 0
            val values = ContentValues().apply {
                put("processed", 1)
                put("resolved_at", System.currentTimeMillis())
            }
            d.update(TABLE, values, PENDING_MISSED_UNTIL, arrayOf(id.toString(), TYPE_MISSED, id.toString()))
        }
    }

    /** Удаление необработанного пропущенного звонка вместе с более ранними необработанными пропущенными того же номера. */
    fun delete(context: Context, id: Long): Int = synchronized(lock) {
        if (id <= 0) return@synchronized 0
        val db = open(context)
        db.use { d ->
            if (!isPendingMissed(d, id)) return@synchronized 0
            d.delete(TABLE, PENDING_MISSED_UNTIL, arrayOf(id.toString(), TYPE_MISSED, id.toString()))
        }
    }

    private fun isCallLogKnown(context: Context, callLogId: Long): Boolean = synchronized(lock) {
        val db = open(context)
        db.use { d -> isCallLogKnown(d, callLogId) }
    }

    private fun isCallLogKnown(db: SQLiteDatabase, callLogId: Long): Boolean =
        db.rawQuery("SELECT 1 FROM $TABLE WHERE call_log_id = ? LIMIT 1", arrayOf(callLogId.toString()))
            .use { it.moveToFirst() }

    private fun isPendingMissed(db: SQLiteDatabase, id: Long): Boolean =
        db.rawQuery(
            "SELECT 1 FROM $TABLE WHERE id = ? AND type = ? AND processed = 0 LIMIT 1",
            arrayOf(id.toString(), TYPE_MISSED),
        ).use { it.moveToFirst() }

    /** Звонок, сохранённый при ответе без `call_log_id`: тот же номер и время начала в окне SAME_CALL_WINDOW_MS. */
    private fun findSameCall(
        db: SQLiteDatabase,
        phone: String?,
        incomingAt: Long,
        windowMs: Long = SAME_CALL_WINDOW_MS,
    ): StoredCall? {
        db.rawQuery(
            "SELECT id, phone, name, type, incoming_at, duration_sec, processed, call_log_id, resolved_at " +
                "FROM $TABLE WHERE phone IS ? AND call_log_id IS NULL " +
                "AND abs(incoming_at - ?) <= $windowMs ORDER BY id DESC LIMIT 1",
            arrayOf(phone, incomingAt.toString()),
        ).use { cursor ->
            if (!cursor.moveToFirst()) return null
            return StoredCall(
                id = cursor.getLong(0),
                phone = if (cursor.isNull(1)) null else cursor.getString(1),
                name = if (cursor.isNull(2)) null else cursor.getString(2),
                type = cursor.getString(3),
                incomingAt = cursor.getLong(4),
                durationSec = cursor.getInt(5),
                processed = cursor.getInt(6) != 0,
                callLogId = if (cursor.isNull(7)) null else cursor.getLong(7),
                resolvedAt = if (cursor.isNull(8)) 0L else cursor.getLong(8),
            )
        }
    }

    fun callsToJson(list: List<StoredCall>): JSONArray {
        val array = JSONArray()
        list.forEach { array.put(it.toJson()) }
        return array
    }

    private const val RECENT_CALL_MS = 2 * 60 * 1000L
}
