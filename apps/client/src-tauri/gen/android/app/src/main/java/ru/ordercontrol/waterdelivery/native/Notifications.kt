package ru.ordercontrol.waterdelivery.native

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import ru.ordercontrol.waterdelivery.MainActivity
import ru.ordercontrol.waterdelivery.R

/** Канал уведомлений и показ уведомлений о новых заказах/сводке. */
object Notifications {

    const val CHANNEL_ID = "water_orders"
    private const val CHANNEL_NAME = "Заказы и сводки"

    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
            if (manager.getNotificationChannel(CHANNEL_ID) == null) {
                val channel = NotificationChannel(
                    CHANNEL_ID,
                    CHANNEL_NAME,
                    NotificationManager.IMPORTANCE_HIGH,
                ).apply {
                    description = "Уведомления о новых заказах и сводках"
                }
                manager.createNotificationChannel(channel)
            }
        }
    }

    fun hasPermission(context: Context): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return false
        }
        return NotificationManagerCompat.from(context).areNotificationsEnabled()
    }

    fun notify(context: Context, title: String, body: String, id: Int): Boolean {
        ensureChannel(context)
        if (!hasPermission(context)) return false
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or
                Intent.FLAG_ACTIVITY_CLEAR_TOP or
                Intent.FLAG_ACTIVITY_SINGLE_TOP
        }
        val pendingIntent = PendingIntent.getActivity(
            context,
            id,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_water)
            .setContentTitle(title.ifBlank { "WaterDelivery" })
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .setContentIntent(pendingIntent)
            .build()
        return try {
            NotificationManagerCompat.from(context).notify(id, notification)
            true
        } catch (_: SecurityException) {
            false
        }
    }

    fun notifySummary(context: Context, id: Int): Boolean {
        val summary = SnapshotStore.readOrderSummary(context)
        val title = if (summary.todayActive > 0) {
            "Заказы на сегодня: ${summary.todayActive}"
        } else {
            "Заказов на сегодня нет"
        }
        val body = if (summary.todayActive > 0) {
            "Новые: ${summary.newCount}, в доставке: ${summary.inDeliveryCount}, " +
                "доставлено: ${summary.deliveredToday} (${summary.date})"
        } else {
            "Доставлено сегодня: ${summary.deliveredToday} (${summary.date})"
        }
        return notify(context, title, body, id)
    }
}
