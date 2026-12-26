package ru.ordercontrol.waterdelivery.native

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.telephony.TelephonyManager
import ru.ordercontrol.waterdelivery.sync.SyncScheduler

/**
 * Перехват PHONE_STATE: RINGING -> OFFHOOK -> IDLE.
 * После IDLE запись звонка сохраняется в локальную SQLite (`CallStore`).
 */
class PhoneStateReceiver : BroadcastReceiver() {

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != TelephonyManager.ACTION_PHONE_STATE_CHANGED) return
        val state = intent.getStringExtra(TelephonyManager.EXTRA_STATE) ?: return
        val subscriptionId = intent.getIntExtra(EXTRA_SUBSCRIPTION, -1)
        val number = intent.getStringExtra(TelephonyManager.EXTRA_INCOMING_NUMBER)

        val pendingResult = goAsync()
        val appContext = context.applicationContext
        Thread {
            try {
                val store = CallSessionStore(appContext)
                when (state) {
                    TelephonyManager.EXTRA_STATE_RINGING -> store.start(
                        subscriptionId = subscriptionId,
                        number = number,
                        at = System.currentTimeMillis(),
                    )

                    TelephonyManager.EXTRA_STATE_OFFHOOK -> {
                        val incoming = store.markAnswered(subscriptionId)
                        if (!incoming) store.markOutgoing()
                    }

                    TelephonyManager.EXTRA_STATE_IDLE -> {
                        val outgoing = store.clearOutgoing()
                        val sessions = store.finish(subscriptionId)
                        if (!outgoing && sessions.isNotEmpty()) {
                            // Даём системе дописать запись в журнал вызовов.
                            try {
                                Thread.sleep(CALL_LOG_CATCH_UP_MS)
                            } catch (_: InterruptedException) {
                            }
                            sessions.forEach { session ->
                                try {
                                    CallStore.finalizeSession(appContext, session)
                                } catch (_: Exception) {
                                }
                            }
                            try {
                                CallStore.catchUp(appContext, 1)
                            } catch (_: Exception) {
                            }
                        }
                        if (!outgoing) {
                            try {
                                SyncScheduler.scheduleCallOrder(appContext)
                            } catch (_: Exception) {
                            }
                        }
                    }
                }
            } catch (_: Exception) {
            } finally {
                pendingResult.finish()
            }
        }.start()
    }

    private companion object {
        const val EXTRA_SUBSCRIPTION = "subscription"
        const val CALL_LOG_CATCH_UP_MS = 2_500L
    }
}
