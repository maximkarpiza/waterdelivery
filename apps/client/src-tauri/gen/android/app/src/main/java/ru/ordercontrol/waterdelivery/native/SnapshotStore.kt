package ru.ordercontrol.waterdelivery.native

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.Calendar
import java.util.Locale

data class OrderSummary(
    val todayActive: Int,
    val newCount: Int,
    val inDeliveryCount: Int,
    val deliveredToday: Int,
    val date: String,
    val sourceFound: Boolean,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("ok", true)
        put("todayActive", todayActive)
        put("newCount", newCount)
        put("inDeliveryCount", inDeliveryCount)
        put("deliveredToday", deliveredToday)
        put("date", date)
        put("sourceFound", sourceFound)
    }
}

/**
 * Читает локальный снимок Tauri-клиента (`kv` -> `snapshot`) из `client_state.db`.
 * На Android `app_data_dir` Tauri — это `context.dataDir`, но файл может лежать
 * и в `filesDir` (разные версии/пути), поэтому ищем устойчиво по кандидатам.
 */
object SnapshotStore {

    private const val DB_NAME = "client_state.db"
    private val lock = Any()

    fun findStateDb(context: Context): File? {
        val appContext = context.applicationContext
        val candidates = LinkedHashSet<File>()
        val filesDir = appContext.filesDir
        val dataDir = appContext.applicationInfo.dataDir?.let { File(it) }
        // Tauri app_data_dir на Android — корень данных приложения (context.dataDir),
        // поэтому сначала ищем рабочий client_state.db там, затем в filesDir.
        try {
            candidates.add(File(appContext.dataDir, DB_NAME))
        } catch (_: Exception) {
        }
        filesDir.parentFile?.let { candidates.add(File(it, DB_NAME)) }
        dataDir?.let {
            candidates.add(File(it, DB_NAME))
            candidates.add(File(File(it, "files"), DB_NAME))
        }
        candidates.add(File(filesDir, DB_NAME))
        candidates.firstOrNull { it.isFile && it.length() > 0 }?.let { return it }

        val roots = ArrayList<File>()
        dataDir?.let { roots.add(it) }
        roots.add(filesDir)
        filesDir.parentFile?.let { roots.add(it) }
        for (root in roots) {
            try {
                root.listFiles()?.forEach { child ->
                    if (child.isFile && child.name == DB_NAME) return child
                    if (child.isDirectory && child.name in setOf("files", "app_data", "data")) {
                        val nested = File(child, DB_NAME)
                        if (nested.isFile) return nested
                    }
                }
            } catch (_: Exception) {
            }
        }
        return candidates.firstOrNull { it.isFile }
    }

    fun readSnapshot(context: Context): JSONObject? = synchronized(lock) {
        val file = findStateDb(context) ?: return null
        repeat(4) { attempt ->
            try {
                val flags = if (attempt < 3) {
                    SQLiteDatabase.OPEN_READONLY
                } else {
                    SQLiteDatabase.OPEN_READWRITE
                }
                val db = SQLiteDatabase.openDatabase(file.absolutePath, null, flags)
                db.use { database ->
                    val raw = database.rawQuery(
                        "SELECT value FROM kv WHERE key = ? LIMIT 1",
                        arrayOf("snapshot"),
                    ).use { cursor ->
                        if (cursor.moveToFirst()) cursor.getString(0) else null
                    }
                    if (raw.isNullOrBlank()) return null
                    return JSONObject(raw)
                }
            } catch (_: Exception) {
                try {
                    Thread.sleep(50L * (attempt + 1))
                } catch (_: InterruptedException) {
                }
            }
        }
        null
    }

    fun readOrderSummary(context: Context, now: Long = System.currentTimeMillis()): OrderSummary {
        val calendar = Calendar.getInstance()
        calendar.timeInMillis = now
        val date = String.format(
            Locale.US,
            "%04d-%02d-%02d",
            calendar.get(Calendar.YEAR),
            calendar.get(Calendar.MONTH) + 1,
            calendar.get(Calendar.DAY_OF_MONTH),
        )
        val snapshot = readSnapshot(context)
            ?: return OrderSummary(0, 0, 0, 0, date, sourceFound = false)

        val orders = snapshot.optJSONArray("orders") ?: JSONArray()
        var active = 0
        var newCount = 0
        var inDelivery = 0
        var delivered = 0
        for (i in 0 until orders.length()) {
            val order = orders.optJSONObject(i) ?: continue
            if (order.optBoolean("deleted", false)) continue
            if (order.optString("deliveryDate") != date) continue
            val status = order.optString("status", "new").ifBlank { "new" }
            when (status) {
                "cancelled" -> Unit
                "delivered" -> delivered++
                "new" -> {
                    active++
                    newCount++
                }
                "assigned", "sent", "received", "viewed" -> {
                    active++
                    inDelivery++
                }
                else -> active++
            }
        }
        return OrderSummary(
            todayActive = active,
            newCount = newCount,
            inDeliveryCount = inDelivery,
            deliveredToday = delivered,
            date = date,
            sourceFound = true,
        )
    }
}
