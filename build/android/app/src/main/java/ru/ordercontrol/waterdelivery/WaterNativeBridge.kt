package ru.ordercontrol.waterdelivery

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.webkit.JavascriptInterface
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import org.json.JSONArray
import org.json.JSONObject
import ru.ordercontrol.waterdelivery.native.CallLogReader
import ru.ordercontrol.waterdelivery.native.CallStore
import ru.ordercontrol.waterdelivery.native.Notifications
import ru.ordercontrol.waterdelivery.native.SnapshotStore
import ru.ordercontrol.waterdelivery.update.ApkInstaller
import ru.ordercontrol.waterdelivery.update.UpdateInfo
import ru.ordercontrol.waterdelivery.update.UpdateManager
import ru.ordercontrol.waterdelivery.widget.WidgetRefresh
import java.io.IOException

/**
 * JS-интерфейс window.WaterNative для Android-натива в Wails (замена Tauri-плагину).
 * Методы синхронные, принимают JSON-строку и возвращают JSON-строку.
 */
class WaterNativeBridge(private val activity: Activity) {
    private val context: Context get() = activity.applicationContext

    companion object {
        const val REQUEST_CODE = 7421
    }

    @JavascriptInterface
    fun showNotification(payload: String): String {
        return try {
            val args = JSONObject(payload)
            val posted = Notifications.notify(
                context,
                args.optString("title"),
                args.optString("body"),
                if (args.has("id") && !args.isNull("id")) args.optInt("id") else 1001,
            )
            jsonOf(
                "ok" to posted,
                "posted" to posted,
                "permission" to Notifications.hasPermission(context),
            ).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка уведомления")).toString()
        }
    }

    @JavascriptInterface
    fun showOrderNotification(payload: String): String {
        return try {
            val args = JSONObject(payload)
            val parts = ArrayList<String>()
            val address = args.optString("address").trim()
            if (address.isNotEmpty()) parts.add(address)
            val bottles = args.optInt("bottles", 0)
            if (bottles > 0) parts.add("Бутыли: $bottles")
            val phone = args.optString("phone").trim()
            if (phone.isNotEmpty()) parts.add(phone)
            val note = args.optString("note").trim()
            if (note.isNotEmpty()) parts.add(note)
            val body = if (parts.isEmpty()) "Поступил новый заказ" else parts.joinToString(", ")
            val posted = Notifications.notify(
                context,
                "Новый заказ",
                body,
                if (args.has("id") && !args.isNull("id")) args.optInt("id") else 1003,
            )
            jsonOf(
                "ok" to posted,
                "posted" to posted,
                "permission" to Notifications.hasPermission(context),
            ).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка уведомления")).toString()
        }
    }

    @JavascriptInterface
    fun showSummaryNotification(payload: String): String {
        return try {
            val args = runCatching { JSONObject(payload) }.getOrNull()
            val id = if (args != null && args.has("id") && !args.isNull("id")) args.optInt("id") else 1002
            val posted = Notifications.notifySummary(context, id)
            val result = SnapshotStore.readOrderSummary(context).toJson()
            result.put("posted", posted)
            result.toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка уведомления")).toString()
        }
    }

    @JavascriptInterface
    fun refreshWidgets(payload: String): String {
        return try {
            val summary = WidgetRefresh.updateAllSync(context)
            jsonOf("ok" to true, "summary" to summary.toJson()).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка обновления виджетов")).toString()
        }
    }

    @JavascriptInterface
    fun getWidgetSummary(payload: String): String {
        return try {
            SnapshotStore.readOrderSummary(context).toJson().toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка чтения сводки")).toString()
        }
    }

    @JavascriptInterface
    fun getOrderSummary(payload: String): String {
        return try {
            SnapshotStore.readOrderSummary(context).toJson().toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка чтения сводки")).toString()
        }
    }

    @JavascriptInterface
    fun checkUpdate(payload: String): String {
        return try {
            val args = runCatching { JSONObject(payload) }.getOrNull()
            val force = args?.optBoolean("force", false) ?: false
            UpdateManager.resultToJson(UpdateManager.check(force)).toString()
        } catch (e: Exception) {
            jsonOf("status" to "error", "available" to false, "error" to (e.message ?: "Ошибка проверки")).toString()
        }
    }

    private fun resolveUpdateInfo(args: JSONObject?): UpdateInfo {
        val info = UpdateInfo.fromArgs(
            versionName = args?.optString("versionName") ?: "",
            versionCode = args?.optInt("versionCode", 0) ?: 0,
            notes = args?.optString("notes") ?: "",
            apkName = args?.optString("apkName") ?: "",
            apkUrl = args?.optString("apkUrl") ?: "",
            sizeBytes = args?.optLong("sizeBytes", 0L) ?: 0L,
        )
        if (info.apkUrl.isNotBlank()) return info
        val force = args?.optBoolean("force", false) ?: false
        return when (val result = UpdateManager.check(force)) {
            is ru.ordercontrol.waterdelivery.update.UpdateCheckResult.Available -> result.info
            else -> {
                val json = UpdateManager.resultToJson(result)
                throw IOException(json.optString("error", "Обновление не найдено"))
            }
        }
    }

    @JavascriptInterface
    fun downloadAndInstallUpdate(payload: String): String {
        return try {
            val args = runCatching { JSONObject(payload) }.getOrNull()
            val info = resolveUpdateInfo(args)
            val apk = UpdateManager.download(context, info)
            if (!ApkInstaller.canInstall(context)) {
                jsonOf(
                    "ok" to false,
                    "status" to "install_permission_required",
                    "error" to "Нужно разрешение на установку приложений",
                    "apkPath" to apk.absolutePath,
                    "versionName" to info.versionName,
                ).toString()
            } else if (!ApkInstaller.install(activity, apk)) {
                jsonOf(
                    "ok" to false,
                    "status" to "install_not_started",
                    "error" to "Системный установщик не открылся — попробуйте ещё раз или установите APK из файла",
                    "apkPath" to apk.absolutePath,
                    "versionName" to info.versionName,
                ).toString()
            } else {
                jsonOf(
                    "ok" to true,
                    "status" to "install_started",
                    "apkPath" to apk.absolutePath,
                    "versionName" to info.versionName,
                ).toString()
            }
        } catch (e: Exception) {
            jsonOf(
                "ok" to false,
                "status" to "error",
                "error" to (e.message ?: "Не удалось скачать обновление"),
            ).toString()
        }
    }

    @JavascriptInterface
    fun openInstallPermission(payload: String): String {
        return try {
            ApkInstaller.openInstallPermission(context)
            jsonOf("ok" to true).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Не удалось открыть настройки")).toString()
        }
    }

    @JavascriptInterface
    fun canInstall(payload: String): String {
        return jsonOf("ok" to true, "granted" to ApkInstaller.canInstall(context)).toString()
    }

    private fun granted(permission: String): Boolean =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    private fun permissionStatusJson(): JSONObject = jsonOf(
        "ok" to true,
        "readPhoneState" to granted(Manifest.permission.READ_PHONE_STATE),
        "readCallLog" to granted(Manifest.permission.READ_CALL_LOG),
        "readContacts" to granted(Manifest.permission.READ_CONTACTS),
        "postNotifications" to if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            granted(Manifest.permission.POST_NOTIFICATIONS)
        } else {
            true
        },
        "installPackages" to ApkInstaller.canInstall(context),
    )

    @JavascriptInterface
    fun requestNativePermissions(payload: String): String {
        val permissions = ArrayList<String>()
        permissions.add(Manifest.permission.READ_PHONE_STATE)
        permissions.add(Manifest.permission.READ_CALL_LOG)
        permissions.add(Manifest.permission.READ_CONTACTS)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            permissions.add(Manifest.permission.POST_NOTIFICATIONS)
        }
        activity.runOnUiThread {
            try {
                ActivityCompat.requestPermissions(activity, permissions.toTypedArray(), REQUEST_CODE)
            } catch (_: Exception) {
            }
        }
        return permissionStatusJson().toString()
    }

    @JavascriptInterface
    fun getNativePermissions(payload: String): String {
        return permissionStatusJson().toString()
    }

    @JavascriptInterface
    fun syncCalls(payload: String): String {
        return try {
            val args = runCatching { JSONObject(payload) }.getOrNull()
            val hours = args?.optInt("hours", 1) ?: 1
            val added = CallStore.catchUp(context, hours)
            jsonOf("ok" to true, "added" to added, "total" to CallStore.count(context)).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка чтения журнала звонков")).toString()
        }
    }

    @JavascriptInterface
    fun listCalls(payload: String): String {
        return try {
            val args = runCatching { JSONObject(payload) }.getOrNull()
            val limit = args?.optInt("limit", 50) ?: 50
            val calls = CallStore.list(context, limit)
            jsonOf("ok" to true, "calls" to CallStore.callsToJson(calls)).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка чтения звонков")).toString()
        }
    }

    @JavascriptInterface
    fun markCallProcessed(payload: String): String {
        return try {
            val args = runCatching { JSONObject(payload) }.getOrNull()
            val id = args?.optLong("id", 0L) ?: 0L
            val changed = CallStore.markProcessed(context, id)
            if (changed > 0) {
                try {
                    ru.ordercontrol.waterdelivery.sync.SyncScheduler.scheduleCallOrder(context)
                } catch (_: Exception) {
                }
            }
            jsonOf("ok" to true, "changed" to changed).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка отметки звонка")).toString()
        }
    }

    @JavascriptInterface
    fun deleteCall(payload: String): String {
        return try {
            val args = runCatching { JSONObject(payload) }.getOrNull()
            val id = args?.optLong("id", 0L) ?: 0L
            val removed = CallStore.delete(context, id)
            jsonOf("ok" to true, "removed" to removed).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка удаления звонка")).toString()
        }
    }

    @JavascriptInterface
    fun setTheme(payload: String): String {
        return try {
            val args = JSONObject(payload)
            val dark = args.optBoolean("dark", false)
            (activity as? com.wails.app.MainActivity)?.applyTheme(dark)
            jsonOf("ok" to true).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Ошибка темы")).toString()
        }
    }

    @JavascriptInterface
    fun dial(payload: String): String {
        return try {
            val args = runCatching { JSONObject(payload) }.getOrNull()
            val raw = args?.optString("phone")?.trim().orEmpty()
            val phone = raw.filter { it.isDigit() || it == '+' }
            if (phone.isEmpty()) {
                return jsonOf("ok" to false, "error" to "Пустой номер").toString()
            }
            val intent = Intent(Intent.ACTION_DIAL, android.net.Uri.parse("tel:" + android.net.Uri.encode(phone)))
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(intent)
            jsonOf("ok" to true).toString()
        } catch (e: Exception) {
            jsonOf("ok" to false, "error" to (e.message ?: "Не удалось открыть набор номера")).toString()
        }
    }

    private fun jsonOf(vararg pairs: Pair<String, Any?>): JSONObject {
        val obj = JSONObject()
        for ((key, value) in pairs) {
            obj.put(key, value ?: JSONObject.NULL)
        }
        return obj
    }
}

/** Инициализация и обработка разрешений для нативных сервисов (замена Tauri-плагина). */
object NativeLifecycle {
    private val executor = java.util.concurrent.Executors.newSingleThreadExecutor()

    fun onCreate(activity: Activity) {
        try {
            Notifications.ensureChannel(activity.applicationContext)
        } catch (_: Exception) {
        }
        try {
            ru.ordercontrol.waterdelivery.sync.SyncScheduler.schedule(activity)
        } catch (_: Exception) {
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

    private fun runCatchUp(activity: Activity) {
        val context = activity.applicationContext
        executor.execute {
            try {
                if (CallLogReader.hasPermission(context)) {
                    CallStore.catchUp(context, 24 * 7)
                    CallStore.refreshNames(context)
                    ru.ordercontrol.waterdelivery.sync.SyncScheduler.schedule(activity)
                    ru.ordercontrol.waterdelivery.sync.SyncScheduler.scheduleCallOrder(activity)
                }
            } catch (_: Exception) {
            }
            try {
                WidgetRefresh.updateAllSync(context)
            } catch (_: Exception) {
            }
        }
    }

    private fun askBatteryExemptionOnce(activity: Activity) {
        try {
            val prefs = activity.getSharedPreferences("wd_native", Context.MODE_PRIVATE)
            if (prefs.getBoolean("battery_asked", false)) return
            val pm = activity.getSystemService(Context.POWER_SERVICE) as? android.os.PowerManager
            if (pm != null && pm.isIgnoringBatteryOptimizations(activity.packageName)) {
                prefs.edit().putBoolean("battery_asked", true).apply()
                return
            }
            prefs.edit().putBoolean("battery_asked", true).apply()
            if (Build.VERSION.SDK_INT >= 23) {
                val intent = android.content.Intent(
                    android.provider.Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
                    android.net.Uri.parse("package:${activity.packageName}"),
                )
                activity.startActivity(intent)
            }
        } catch (_: Exception) {
        }
    }
}
