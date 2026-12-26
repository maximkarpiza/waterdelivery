package ru.ordercontrol.waterdelivery.native

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import ru.ordercontrol.waterdelivery.sync.SyncScheduler

/**
 * Автозапуск фонового захвата звонков при включении Android и после обновления APK.
 */
class BootReceiver : BroadcastReceiver() {

    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        if (action !in TRIGGERS) return
        val app = context.applicationContext
        SyncScheduler.schedule(app)
        Thread {
            try {
                CallStore.catchUp(app, 24 * 7)
                CallStore.refreshNames(app)
                SyncScheduler.scheduleCallOrder(app)
            } catch (_: Exception) {
            }
        }.start()
    }

    private companion object {
        val TRIGGERS = setOf(
            Intent.ACTION_BOOT_COMPLETED,
            Intent.ACTION_MY_PACKAGE_REPLACED,
            "android.intent.action.QUICKBOOT_POWERON",
            "com.htc.intent.action.QUICKBOOT_POWERON",
        )
    }
}
