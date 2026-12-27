package ru.ordercontrol.waterdelivery.native

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.view.View
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsControllerCompat
import ru.ordercontrol.waterdelivery.sync.SyncScheduler
import ru.ordercontrol.waterdelivery.widget.WidgetRefresh
import java.util.concurrent.Executors

/**
 * Инициализация нативных сервисов и обработка жизненного цикла (аналог Go NativeLifecycle):
 * догонка журнала звонков, планирование WorkManager, обновление виджетов, тема системных панелей.
 */
object NativeLifecycle {
    private val executor = Executors.newSingleThreadExecutor()

    fun onCreate(activity: Activity) {
        try {
            Notifications.ensureChannel(activity.applicationContext)
        } catch (_: Throwable) {
        }
        try {
            SyncScheduler.schedule(activity)
        } catch (_: Throwable) {
        }
        askBatteryExemptionOnce(activity)
        runCatchUp(activity)
    }

    fun onResume(activity: Activity) {
        runCatchUp(activity)
    }

    fun onPermissionsResult(activity: Activity) {
        runCatchUp(activity)
    }

    fun runCatchUp(activity: Activity) {
        val context = activity.applicationContext
        executor.execute {
            try {
                if (CallLogReader.hasPermission(context)) {
                    CallStore.catchUp(context, 24 * 7)
                    CallStore.refreshNames(context)
                    SyncScheduler.schedule(activity)
                    SyncScheduler.scheduleCallOrder(activity)
                }
            } catch (_: Throwable) {
            }
            try {
                WidgetRefresh.updateAllSync(context)
            } catch (_: Throwable) {
            }
        }
    }

    private fun askBatteryExemptionOnce(activity: Activity) {
        try {
            val prefs = activity.getSharedPreferences("wd_native", Context.MODE_PRIVATE)
            if (prefs.getBoolean("battery_asked", false)) return
            prefs.edit().putBoolean("battery_asked", true).apply()
            if (Build.VERSION.SDK_INT >= 23) {
                val pm = activity.getSystemService(Context.POWER_SERVICE) as? android.os.PowerManager
                if (pm != null && pm.isIgnoringBatteryOptimizations(activity.packageName)) return
                val intent = Intent(
                    Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                    Uri.parse("package:${activity.packageName}"),
                )
                activity.startActivity(intent)
            }
        } catch (_: Throwable) {
        }
    }

    /** Фон под системными панелями и цвет иконок статус-бара/навигации под тему приложения. */
    fun applyTheme(activity: Activity, dark: Boolean) {
        activity.runOnUiThread {
            try {
                val root: View? = activity.findViewById(android.R.id.content)
                root?.setBackgroundColor(Color.parseColor(if (dark) "#08121a" else "#eef3f7"))
            } catch (_: Throwable) {
            }
            try {
                val controller = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
                controller.setAppearanceLightStatusBars(!dark)
                controller.setAppearanceLightNavigationBars(!dark)
            } catch (_: Throwable) {
            }
        }
    }
}
