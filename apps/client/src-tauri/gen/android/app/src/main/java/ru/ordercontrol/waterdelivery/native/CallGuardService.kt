package ru.ordercontrol.waterdelivery.native

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import ru.ordercontrol.waterdelivery.MainActivity
import ru.ordercontrol.waterdelivery.R
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/**
 * Постоянный фоновый сервис захвата звонков. Запускается при загрузке Android,
 * после обновления приложения и при каждом открытии приложения.
 * Держит процесс живым, периодически добирает пропущенные звонки из журнала.
 */
class CallGuardService : Service() {

    private val executor = Executors.newSingleThreadScheduledExecutor()

    override fun onCreate() {
        super.onCreate()
        createChannel()
        try {
            val notification = buildNotification()
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
        } catch (_: Exception) {
        }
        scheduleCatchUp()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        scheduleCatchUp()
        return START_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        super.onTaskRemoved(rootIntent)
        // Страховка: если пользователь смахнул задачу, сервис пытается перезапуститься.
        try {
            val restart = Intent(applicationContext, CallGuardService::class.java)
            val flags = PendingIntent.FLAG_ONE_SHOT or
                if (Build.VERSION.SDK_INT >= 23) PendingIntent.FLAG_IMMUTABLE else 0
            val pending = if (Build.VERSION.SDK_INT >= 26) {
                PendingIntent.getForegroundService(applicationContext, 1001, restart, flags)
            } else {
                PendingIntent.getService(applicationContext, 1001, restart, flags)
            }
            val alarm = getSystemService(Context.ALARM_SERVICE) as android.app.AlarmManager
            alarm.set(android.app.AlarmManager.RTC_WAKEUP, System.currentTimeMillis() + 3000L, pending)
        } catch (_: Exception) {
        }
    }

    override fun onDestroy() {
        try {
            executor.shutdownNow()
        } catch (_: Exception) {
        }
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun scheduleCatchUp() {
        executor.scheduleWithFixedDelay({
            try {
                CallStore.catchUp(applicationContext, 48)
            } catch (_: Exception) {
            }
        }, 0L, 60L, TimeUnit.SECONDS)
    }

    private fun createChannel() {
        if (Build.VERSION.SDK_INT >= 26) {
            val manager = getSystemService(NotificationManager::class.java)
            if (manager.getNotificationChannel(CHANNEL_ID) == null) {
                val channel = NotificationChannel(
                    CHANNEL_ID,
                    "Захват звонков",
                    NotificationManager.IMPORTANCE_LOW,
                ).apply {
                    description = "Сервис сохраняет входящие звонки в фоне"
                    setShowBadge(false)
                }
                manager.createNotificationChannel(channel)
            }
        }
    }

    private fun buildNotification(): android.app.Notification {
        val open = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pending = PendingIntent.getActivity(
            this,
            0,
            open,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_water)
            .setContentTitle("Доставка воды")
            .setContentText("Сохранение звонков работает в фоне")
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(pending)
            .build()
    }

    companion object {
        const val CHANNEL_ID = "water_call_guard"
        const val NOTIFICATION_ID = 4101

        fun start(context: Context) {
            try {
                val intent = Intent(context.applicationContext, CallGuardService::class.java)
                ContextCompat.startForegroundService(context.applicationContext, intent)
            } catch (_: Exception) {
            }
        }
    }
}
