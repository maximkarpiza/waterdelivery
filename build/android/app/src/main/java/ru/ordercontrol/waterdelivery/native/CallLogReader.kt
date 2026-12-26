package ru.ordercontrol.waterdelivery.native

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.CallLog
import androidx.core.content.ContextCompat

data class CallLogEntry(
    val id: Long,
    val number: String?,
    val date: Long,
    val type: Int,
    val durationSec: Int,
) {
    val answered: Boolean get() = type == CallLog.Calls.INCOMING_TYPE
}

/** Чтение системного журнала вызовов. */
object CallLogReader {

    fun hasPermission(context: Context): Boolean =
        ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CALL_LOG) ==
            PackageManager.PERMISSION_GRANTED

    fun incomingBetween(context: Context, fromMillis: Long, toMillis: Long): List<CallLogEntry> {
        if (!hasPermission(context)) return emptyList()
        val result = ArrayList<CallLogEntry>()
        val selection = "${CallLog.Calls.DATE} >= ? AND ${CallLog.Calls.DATE} <= ? " +
            "AND ${CallLog.Calls.TYPE} IN (?, ?, ?)"
        val args = arrayOf(
            fromMillis.toString(),
            toMillis.toString(),
            CallLog.Calls.INCOMING_TYPE.toString(),
            CallLog.Calls.MISSED_TYPE.toString(),
            CallLog.Calls.REJECTED_TYPE.toString(),
        )
        try {
            context.contentResolver.query(
                CallLog.Calls.CONTENT_URI,
                PROJECTION,
                selection,
                args,
                "${CallLog.Calls.DATE} DESC",
            )?.use { cursor ->
                val idIndex = cursor.getColumnIndexOrThrow(CallLog.Calls._ID)
                val numberIndex = cursor.getColumnIndexOrThrow(CallLog.Calls.NUMBER)
                val dateIndex = cursor.getColumnIndexOrThrow(CallLog.Calls.DATE)
                val typeIndex = cursor.getColumnIndexOrThrow(CallLog.Calls.TYPE)
                val durationIndex = cursor.getColumnIndexOrThrow(CallLog.Calls.DURATION)
                while (cursor.moveToNext()) {
                    result.add(
                        CallLogEntry(
                            id = cursor.getLong(idIndex),
                            number = cursor.getString(numberIndex),
                            date = cursor.getLong(dateIndex),
                            type = cursor.getInt(typeIndex),
                            durationSec = cursor.getInt(durationIndex),
                        )
                    )
                }
            }
        } catch (_: SecurityException) {
            return emptyList()
        } catch (_: Exception) {
            return emptyList()
        }
        return result
    }

    /** Ближайшая запись входящего вызова около времени начала сессии. */
    fun findEntryForSession(context: Context, session: CallSession): CallLogEntry? =
        incomingBetween(context, session.startedAt - CLOCK_SKEW_MS, session.startedAt + MATCH_WINDOW_MS)
            .filter { it.date in (session.startedAt - CLOCK_SKEW_MS)..(session.startedAt + MATCH_WINDOW_MS) }
            .minByOrNull { kotlin.math.abs(it.date - session.startedAt) }

    private val PROJECTION = arrayOf(
        CallLog.Calls._ID,
        CallLog.Calls.NUMBER,
        CallLog.Calls.DATE,
        CallLog.Calls.TYPE,
        CallLog.Calls.DURATION,
    )
    private const val CLOCK_SKEW_MS = 5 * 1000L
    private const val MATCH_WINDOW_MS = 60 * 1000L
}
