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

    /** Сохраняем только входящие/пропущенные; отклонённые, заблокированные и отменённые — никогда. */
    fun isStorableType(type: Int): Boolean =
        type == CallLog.Calls.INCOMING_TYPE || type == CallLog.Calls.MISSED_TYPE

    fun incomingBetween(context: Context, fromMillis: Long, toMillis: Long): List<CallLogEntry> =
        queryEntries(
            context,
            fromMillis,
            toMillis,
            intArrayOf(CallLog.Calls.INCOMING_TYPE, CallLog.Calls.MISSED_TYPE),
        )

    /** Исходящие звонки (пере́звоны клиентам) для проверки успешного дозвона. */
    fun outgoingBetween(context: Context, fromMillis: Long, toMillis: Long): List<CallLogEntry> =
        queryEntries(
            context,
            fromMillis,
            toMillis,
            intArrayOf(CallLog.Calls.OUTGOING_TYPE),
        )

    /**
     * Ближайшая запись журнала около начала сессии (любого типа), чтобы отличить
     * пропущенный звонок от отклонённого/заблокированного/отменённого.
     */
    fun findRawEntryForSession(context: Context, session: CallSession): CallLogEntry? {
        val entries = queryEntries(
            context,
            session.startedAt - CLOCK_SKEW_MS,
            session.startedAt + MATCH_WINDOW_MS,
            null,
        )
        return entries
            .filter { it.date in (session.startedAt - CLOCK_SKEW_MS)..(session.startedAt + MATCH_WINDOW_MS) }
            .minByOrNull { kotlin.math.abs(it.date - session.startedAt) }
    }

    private fun queryEntries(
        context: Context,
        fromMillis: Long,
        toMillis: Long,
        types: IntArray?,
    ): List<CallLogEntry> {
        if (!hasPermission(context)) return emptyList()
        val result = ArrayList<CallLogEntry>()
        var selection = "${CallLog.Calls.DATE} >= ? AND ${CallLog.Calls.DATE} <= ?"
        val args = ArrayList<String>()
        args.add(fromMillis.toString())
        args.add(toMillis.toString())
        if (types != null && types.isNotEmpty()) {
            selection += " AND ${CallLog.Calls.TYPE} IN (${types.joinToString(",") { "?" }})"
            types.forEach { args.add(it.toString()) }
        }
        try {
            context.contentResolver.query(
                CallLog.Calls.CONTENT_URI,
                PROJECTION,
                selection,
                args.toTypedArray(),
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
