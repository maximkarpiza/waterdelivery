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
                        val answered = store.markAnsweredSession(subscriptionId)
                        if (answered == null) {
                            store.markOutgoing()
                        } else {
                            // Ответили на входящий: сразу сохраняем звонок и ставим
                            // задачу создать черновик заказа, не дожидаясь отбоя.
                            // Без номера не сохраняем: иначе при отбое получился бы дубль
                            // (строка с номером из журнала не склеится со строкой без номера).
                            if (PhoneNormalizer.normalize(answered.number) != null) {
                                try {
                                    CallStore.registerIncoming(
                                        context = appContext,
                                        numberRaw = answered.number,
                                        answered = true,
                                        incomingAt = answered.startedAt,
                                        callLogId = null,
                                        durationSec = null,
                                    )
                                } catch (_: Exception) {
                                }
                            }
                            try {
                                SyncScheduler.scheduleCallOrder(appContext)
                            } catch (_: Exception) {
                            }
                        }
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
                        if (outgoing) {
                            // Исходящий звонок (пере́звон клиенту): после отбоя проверяем,
                            // что разговор длился от 10 секунд, и снимаем «пропущен».
                            try {
                                Thread.sleep(CALL_LOG_CATCH_UP_MS)
                            } catch (_: InterruptedException) {
                            }
                            var resolved = 0
                            try {
                                resolved = CallStore.resolveCallbacks(appContext, 24)
                            } catch (_: Exception) {
                            }
                            if (resolved > 0) {
                                try {
                                    SyncScheduler.scheduleCallOrder(appContext)
                                } catch (_: Exception) {
                                }
                            }
                        } else {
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
