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
    }
}

/**
 * Локальная база звонков (`filesDir/call_records.db`) с правилами OrderControl:
 * - отвеченный звонок сохраняется всегда;
 * - пропущенный — только в рабочее время (будни 08:00-17:00);
 * - повторный звонок с открытой (необработанной) записью по тому же номеру склеивается;
 * - скрытый номер сохраняется отдельной записью и не склеивается с другими.
 */
object CallStore {

    const val TYPE_INCOMING = "incoming"
    const val TYPE_MISSED = "missed"
    const val TYPE_ANSWERED = "answered"

    private const val DB_NAME = "call_records.db"
    private const val TABLE = "call_records"
    private const val MATCH_WINDOW_MS = 2 * 60 * 1000L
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
                created_at INTEGER NOT NULL
            )"""
        )
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_call_records_phone ON $TABLE(phone)")
        db.execSQL("CREATE INDEX IF NOT EXISTS idx_call_records_call_log ON $TABLE(call_log_id)")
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

        val db = open(context)
        db.use { d ->
            if (callLogId != null && isCallLogKnown(d, callLogId)) return@synchronized null
            val name = phone?.let { ContactLookup.findName(context, it) }
            val openRecord = if (phone != null) findOpenByPhone(d, phone) else null

            if (openRecord != null) {
                val mergedAnswered = answered || openRecord.type == TYPE_ANSWERED
                val values = ContentValues().apply {
                    put("incoming_at", incomingAt)
                    put("type", if (mergedAnswered) TYPE_ANSWERED else TYPE_MISSED)
                    put("duration_sec", duration ?: openRecord.durationSec)
                    if (openRecord.name.isNullOrBlank() && !name.isNullOrBlank()) put("name", name)
                    if (callLogId != null) put("call_log_id", callLogId)
                }
                d.update(TABLE, values, "id = ?", arrayOf(openRecord.id.toString()))
                return@synchronized openRecord.id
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
            }
            d.insert(TABLE, null, values)
        }
    }

    /** Завершение сессии PHONE_STATE: длительность/номер уточняются по журналу вызовов. */
    fun finalizeSession(context: Context, session: CallSession): Long? {
        val sessionNumber = PhoneNormalizer.normalize(session.number)
        val entry = if (CallLogReader.hasPermission(context)) {
            CallLogReader.findEntryForSession(context, session)
        } else {
            null
        }
        val matchingEntry = entry?.takeIf {
            sessionNumber == null || PhoneNormalizer.normalize(it.number) == sessionNumber
        }
        val durationSec = matchingEntry?.durationSec?.takeIf { it > 0 }
            ?: if (session.answered) {
                ((System.currentTimeMillis() - session.startedAt) / 1000).toInt().takeIf { it > 0 }
            } else {
                null
            }

        if (sessionNumber != null) {
            return registerIncoming(
                context = context,
                numberRaw = session.number,
                answered = session.answered,
                incomingAt = session.startedAt,
                callLogId = matchingEntry?.id,
                durationSec = durationSec,
            )
        }

        if (entry != null && !isCallLogKnown(context, entry.id)) {
            return registerIncoming(
                context = context,
                numberRaw = entry.number,
                answered = entry.answered,
                incomingAt = entry.date,
                callLogId = entry.id,
                durationSec = durationSec,
            )
        }

        return registerIncoming(
            context = context,
            numberRaw = null,
            answered = session.answered,
            incomingAt = session.startedAt,
            callLogId = null,
            durationSec = durationSec,
        )
    }

    /**
     * Догрузка пропущенных/входящих вызовов из системного журнала (на случай,
     * если процесс приложения не работал во время звонка).
     */
    fun catchUp(context: Context, hours: Int): Int {
        if (!CallLogReader.hasPermission(context)) return 0
        val now = System.currentTimeMillis()
        val since = now - hours.coerceAtLeast(1) * 60L * 60L * 1000L
        val entries = CallLogReader.incomingBetween(context, since, now)
        if (entries.isEmpty()) return 0

        var added = 0
        for (entry in entries.sortedBy { it.date }) {
            // Свежие звонки ещё обрабатывает PhoneStateReceiver.
            if (entry.date > now - RECENT_CALL_MS) continue
            if (isCallLogKnown(context, entry.id)) continue
            val phone = PhoneNormalizer.normalize(entry.number)
            if (phone != null && hasRecordNear(context, phone, entry.date, MATCH_WINDOW_MS)) {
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
        return added
    }

    fun list(context: Context, limit: Int): List<StoredCall> = synchronized(lock) {
        val result = ArrayList<StoredCall>()
        val safeLimit = limit.coerceIn(1, 500)
        val db = open(context)
        db.use { d ->
            d.rawQuery(
                "SELECT id, phone, name, type, incoming_at, duration_sec, processed, call_log_id " +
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

    fun markProcessed(context: Context, id: Long): Int = synchronized(lock) {
        val db = open(context)
        db.use { d ->
            val values = ContentValues().apply { put("processed", 1) }
            d.update(TABLE, values, "id = ?", arrayOf(id.toString()))
        }
    }

    private fun isCallLogKnown(context: Context, callLogId: Long): Boolean = synchronized(lock) {
        val db = open(context)
        db.use { d -> isCallLogKnown(d, callLogId) }
    }

    private fun isCallLogKnown(db: SQLiteDatabase, callLogId: Long): Boolean =
        db.rawQuery("SELECT 1 FROM $TABLE WHERE call_log_id = ? LIMIT 1", arrayOf(callLogId.toString()))
            .use { it.moveToFirst() }

    private fun hasRecordNear(context: Context, phone: String, at: Long, windowMs: Long): Boolean =
        synchronized(lock) {
            val db = open(context)
            db.use { d ->
                d.rawQuery(
                    "SELECT 1 FROM $TABLE WHERE phone = ? AND incoming_at BETWEEN ? AND ? LIMIT 1",
                    arrayOf(phone, (at - windowMs).toString(), (at + windowMs).toString()),
                ).use { it.moveToFirst() }
            }
        }

    private fun findOpenByPhone(db: SQLiteDatabase, phone: String): StoredCall? {
        db.rawQuery(
            "SELECT id, phone, name, type, incoming_at, duration_sec, processed, call_log_id " +
                "FROM $TABLE WHERE phone = ? AND processed = 0 ORDER BY id DESC LIMIT 1",
            arrayOf(phone),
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
