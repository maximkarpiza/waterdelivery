package ru.ordercontrol.waterdelivery.native

import android.content.Context

/** Незавершённый телефонный разговор, хранимый между broadcast PHONE_STATE. */
data class CallSession(
    val subscriptionId: Int,
    val number: String?,
    val startedAt: Long,
    val answered: Boolean,
)

/**
 * Хранилище сессий звонков в SharedPreferences (аналог старого CallSessionStore).
 * Позволяет связать RINGING -> OFFHOOK -> IDLE, в том числе по нужной SIM.
 */
class CallSessionStore(context: Context) {

    private val prefs = context.applicationContext
        .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun start(subscriptionId: Int, number: String?, at: Long) {
        val existing = read(subscriptionId)
        if (existing != null && existing.answered) return

        val session = if (existing == null) {
            CallSession(subscriptionId, number, at, answered = false)
        } else {
            existing.copy(
                number = existing.number ?: number,
                startedAt = minOf(existing.startedAt, at),
            )
        }
        prefs.edit().putString(key(subscriptionId), encode(session)).commit()
    }

    fun markAnswered(subscriptionId: Int): Boolean = markAnsweredSession(subscriptionId) != null

    /** Помечает входящий звонок отвеченным и возвращает сессию (номер/время). */
    fun markAnsweredSession(subscriptionId: Int): CallSession? {
        val sessions = active()
        if (sessions.isEmpty()) return null
        val matched = if (subscriptionId >= 0) {
            sessions.firstOrNull { it.subscriptionId == subscriptionId }
        } else {
            null
        }
        val target = matched ?: sessions.maxByOrNull { it.startedAt } ?: return null
        val answered = if (target.answered) target else target.copy(answered = true)
        if (!target.answered) {
            prefs.edit()
                .putString(key(target.subscriptionId), encode(answered))
                .commit()
        }
        return answered
    }

    fun markOutgoing() {
        prefs.edit().putString(KEY_OUTGOING, OUTGOING_VALUE).commit()
    }

    fun clearOutgoing(): Boolean {
        if (prefs.getString(KEY_OUTGOING, null) != OUTGOING_VALUE) return false
        prefs.edit().remove(KEY_OUTGOING).commit()
        return true
    }

    fun active(): List<CallSession> {
        val now = System.currentTimeMillis()
        val all = prefs.all
        val live = ArrayList<CallSession>()
        val editor = prefs.edit()
        var changed = false

        for ((k, value) in all) {
            if (!k.startsWith(KEY_PREFIX)) continue
            val raw = value as? String ?: continue
            val session = decode(raw)
            if (session == null || now - session.startedAt > MAX_SESSION_MS) {
                editor.remove(k)
                changed = true
            } else {
                live.add(session)
            }
        }
        if (changed) editor.commit()
        return live
    }

    fun finish(subscriptionId: Int): List<CallSession> {
        val all = active()
        val target = if (subscriptionId < 0) {
            all
        } else {
            all.filter { it.subscriptionId == subscriptionId }.ifEmpty {
                all.filter { it.subscriptionId == UNKNOWN_SUBSCRIPTION }
            }
        }
        if (target.isEmpty()) return emptyList()

        val editor = prefs.edit()
        target.forEach { editor.remove(key(it.subscriptionId)) }
        editor.commit()
        return target
    }

    private fun read(subscriptionId: Int): CallSession? =
        prefs.getString(key(subscriptionId), null)
            ?.let(::decode)
            ?.takeIf { System.currentTimeMillis() - it.startedAt <= MAX_SESSION_MS }

    private fun key(subscriptionId: Int): String = "$KEY_PREFIX$subscriptionId"

    private fun encode(session: CallSession): String = listOf(
        session.subscriptionId,
        session.number.orEmpty(),
        session.startedAt,
        if (session.answered) 1 else 0,
    ).joinToString(SEPARATOR)

    private fun decode(raw: String): CallSession? {
        val parts = raw.split(SEPARATOR)
        if (parts.size != 4) return null
        val subscriptionId = parts[0].toIntOrNull() ?: return null
        val startedAt = parts[2].toLongOrNull() ?: return null
        return CallSession(
            subscriptionId = subscriptionId,
            number = parts[1].takeIf { it.isNotEmpty() },
            startedAt = startedAt,
            answered = parts[3] == "1",
        )
    }

    private companion object {
        const val PREFS_NAME = "water_native_call_sessions"
        const val KEY_PREFIX = "session_"
        const val KEY_OUTGOING = "outgoing_active"
        const val OUTGOING_VALUE = "1"
        const val SEPARATOR = "\u001F"
        const val UNKNOWN_SUBSCRIPTION = -1
        const val MAX_SESSION_MS = 10 * 60 * 1000L
    }
}
