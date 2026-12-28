package ru.ordercontrol.waterdelivery

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.webkit.WebView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONObject
import ru.ordercontrol.waterdelivery.native.CallLogReader
import ru.ordercontrol.waterdelivery.native.CallStore
import ru.ordercontrol.waterdelivery.native.NativeLifecycle
import ru.ordercontrol.waterdelivery.native.Notifications
import ru.ordercontrol.waterdelivery.native.SnapshotStore
import ru.ordercontrol.waterdelivery.sync.SyncScheduler
import ru.ordercontrol.waterdelivery.update.ApkInstaller
import ru.ordercontrol.waterdelivery.update.UpdateInfo
import ru.ordercontrol.waterdelivery.update.UpdateManager
import ru.ordercontrol.waterdelivery.widget.WidgetRefresh
import java.io.File
import java.io.IOException

class NotifyArgs {
    var title: String? = null
    var body: String? = null
    var id: Int? = null
}

class OrderNotifyArgs {
    var address: String? = null
    var bottles: Int? = null
    var phone: String? = null
    var note: String? = null
    var id: Int? = null
}

class UpdateArgs {
    var versionName: String? = null
    var versionCode: Int? = null
    var notes: String? = null
    var apkName: String? = null
    var apkUrl: String? = null
    var sizeBytes: Long? = null
    var force: Boolean? = null
}

class HoursArgs {
    var hours: Int? = null
}

class LimitArgs {
    var limit: Int? = null
}

class IdArgs {
    var id: Long? = null
}

class ApkPathArgs {
    var apkPath: String? = null
}

class ThemeArgs {
    var dark: Boolean? = null
}

class DialArgs {
    var phone: String? = null
}

@TauriPlugin
class WaterNativePlugin(private val activity: Activity) : Plugin(activity) {

    private val context: Context get() = activity.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val ioExecutor = java.util.concurrent.Executors.newCachedThreadPool()

    @Volatile
    private var lastListCatchUpAt = 0L

    override fun load(webView: WebView) {
        try {
            Notifications.ensureChannel(context)
        } catch (_: Throwable) {
        }
        runBackground {
            try {
                if (CallLogReader.hasPermission(context)) {
                    CallStore.catchUp(context, 24 * 7)
                    CallStore.refreshNames(context)
                    SyncScheduler.schedule(context)
                    SyncScheduler.scheduleCallOrder(context)
                }
            } catch (_: Throwable) {
            }
            try {
                WidgetRefresh.updateAllSync(context)
            } catch (_: Throwable) {
            }
        }
    }

    override fun onResume(activity: AppCompatActivity) {
        super.onResume(activity)
        NativeLifecycle.onResume(activity)
    }

    // --- Уведомления ---

    @Command
    fun showNotification(invoke: Invoke) {
        val args = invoke.parseArgs(NotifyArgs::class.java)
        val posted = Notifications.notify(
            context,
            args.title.orEmpty(),
            args.body.orEmpty(),
            args.id ?: 1001,
        )
        resolveOnMain(
            invoke,
            jsonOf(
                "ok" to posted,
                "posted" to posted,
                "permission" to Notifications.hasPermission(context),
            ),
        )
    }

    @Command
    fun showOrderNotification(invoke: Invoke) {
        val args = invoke.parseArgs(OrderNotifyArgs::class.java)
        val parts = ArrayList<String>()
        val address = args.address?.trim().orEmpty()
        if (address.isNotEmpty()) parts.add(address)
        val bottles = args.bottles ?: 0
        if (bottles > 0) parts.add("Бутыли: $bottles")
        val phone = args.phone?.trim().orEmpty()
        if (phone.isNotEmpty()) parts.add(phone)
        val note = args.note?.trim().orEmpty()
        if (note.isNotEmpty()) parts.add(note)
        val body = if (parts.isEmpty()) "Поступил новый заказ" else parts.joinToString(", ")
        val posted = Notifications.notify(context, "Новый заказ", body, args.id ?: 1003)
        resolveOnMain(
            invoke,
            jsonOf(
                "ok" to posted,
                "posted" to posted,
                "permission" to Notifications.hasPermission(context),
            ),
        )
    }

    @Command
    fun showSummaryNotification(invoke: Invoke) {
        val args = runCatching { invoke.parseArgs(NotifyArgs::class.java) }.getOrNull()
        val id = args?.id ?: 1002
        try {
            val posted = Notifications.notifySummary(context, id)
            val result = SnapshotStore.readOrderSummary(context).toJson()
            result.put("posted", posted)
            resolveOnMain(invoke, result)
        } catch (e: Exception) {
            resolveOnMain(invoke, jsonOf("ok" to false, "error" to (e.message ?: "Ошибка уведомления")))
        }
    }

    // --- Виджеты и сводка ---

    @Command
    fun refreshWidgets(invoke: Invoke) {
        runBackground {
            val result = try {
                val summary = WidgetRefresh.updateAllSync(context)
                jsonOf("ok" to true, "summary" to summary.toJson())
            } catch (e: Exception) {
                jsonOf("ok" to false, "error" to (e.message ?: "Ошибка обновления виджетов"))
            }
            resolveOnMain(invoke, result)
        }
    }

    @Command
    fun getWidgetSummary(invoke: Invoke) {
        runBackground {
            val result = try {
                SnapshotStore.readOrderSummary(context).toJson().put("ok", true)
            } catch (e: Exception) {
                jsonOf("ok" to false, "error" to (e.message ?: "Ошибка чтения сводки"))
            }
            resolveOnMain(invoke, result)
        }
    }

    @Command
    fun getOrderSummary(invoke: Invoke) {
        getWidgetSummary(invoke)
    }

    // --- Обновления APK ---

    @Command
    fun checkUpdate(invoke: Invoke) {
        val args = runCatching { invoke.parseArgs(UpdateArgs::class.java) }.getOrNull()
        val force = args?.force ?: false
        runBackground {
            val result = try {
                UpdateManager.resultToJson(UpdateManager.check(force))
            } catch (e: Exception) {
                jsonOf("status" to "error", "available" to false, "error" to (e.message ?: "Ошибка проверки"))
            }
            resolveOnMain(invoke, result)
        }
    }

    private fun resolveUpdateInfo(args: UpdateArgs?): UpdateInfo {
        val info = UpdateInfo.fromArgs(
            versionName = args?.versionName,
            versionCode = args?.versionCode,
            notes = args?.notes,
            apkName = args?.apkName,
            apkUrl = args?.apkUrl,
            sizeBytes = args?.sizeBytes,
        )
        if (info.apkUrl.isNotBlank()) return info
        return when (val result = UpdateManager.check(args?.force ?: false)) {
            is ru.ordercontrol.waterdelivery.update.UpdateCheckResult.Available -> result.info
            else -> {
                val json = UpdateManager.resultToJson(result)
                throw IOException(json.optString("error", "Обновление не найдено"))
            }
        }
    }

    @Command
    fun downloadAndInstallUpdate(invoke: Invoke) {
        val args = runCatching { invoke.parseArgs(UpdateArgs::class.java) }.getOrNull()
        runBackground {
            val result = try {
                val info = resolveUpdateInfo(args)
                val apk = UpdateManager.download(context, info)
                if (!ApkInstaller.canInstall(context)) {
                    jsonOf(
                        "ok" to false,
                        "status" to "install_permission_required",
                        "error" to "Нужно разрешение на установку приложений",
                        "apkPath" to apk.absolutePath,
                        "versionName" to info.versionName,
                    )
                } else if (!ApkInstaller.install(activity, apk)) {
                    jsonOf(
                        "ok" to false,
                        "status" to "install_not_started",
                        "error" to "Системный установщик не открылся — попробуйте ещё раз или установите APK из файла",
                        "apkPath" to apk.absolutePath,
                        "versionName" to info.versionName,
                    )
                } else {
                    jsonOf(
                        "ok" to true,
                        "status" to "install_started",
                        "apkPath" to apk.absolutePath,
                        "versionName" to info.versionName,
                    )
                }
            } catch (e: Exception) {
                jsonOf(
                    "ok" to false,
                    "status" to "error",
                    "error" to (e.message ?: "Не удалось скачать обновление"),
                )
            }
            resolveOnMain(invoke, result)
        }
    }

    @Command
    fun openInstallPermission(invoke: Invoke) {
        val run = Runnable {
            val ok = try {
                ApkInstaller.openInstallPermission(activity)
            } catch (_: Exception) {
                false
            }
            resolveOnMain(
                invoke,
                if (ok) jsonOf("ok" to true)
                else jsonOf("ok" to false, "error" to "Не удалось открыть настройки разрешения"),
            )
        }
        if (Looper.myLooper() == Looper.getMainLooper()) run.run() else activity.runOnUiThread(run)
    }

    @Command
    fun installDownloadedApk(invoke: Invoke) {
        val args = runCatching { invoke.parseArgs(ApkPathArgs::class.java) }.getOrNull()
        val path = args?.apkPath.orEmpty()
        if (path.isBlank()) {
            resolveOnMain(invoke, jsonOf("ok" to false, "error" to "Нет файла обновления"))
            return
        }
        val ok = ApkInstaller.install(activity, File(path), skipPermissionCheck = true)
        resolveOnMain(
            invoke,
            if (ok) jsonOf("ok" to true)
            else jsonOf("ok" to false, "error" to "Системный установщик не открылся"),
        )
    }

    @Command
    fun canInstall(invoke: Invoke) {
        resolveOnMain(invoke, jsonOf("ok" to true, "granted" to ApkInstaller.canInstall(context)))
    }

    // --- Разрешения и звонки ---

    @Command
    fun requestNativePermissions(invoke: Invoke) {
        val permissions = ArrayList<String>()
        permissions.add(Manifest.permission.READ_PHONE_STATE)
        permissions.add(Manifest.permission.READ_CALL_LOG)
        permissions.add(Manifest.permission.READ_CONTACTS)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            permissions.add(Manifest.permission.POST_NOTIFICATIONS)
        }
        handle!!.requestPermissions(invoke, permissions.toTypedArray(), "onNativePermissionsResult")
    }

    @PermissionCallback
    fun onNativePermissionsResult(invoke: Invoke) {
        if (CallLogReader.hasPermission(context)) {
            runBackground {
                try {
                    CallStore.catchUp(context, 24 * 7)
                    CallStore.refreshNames(context)
                    SyncScheduler.schedule(context)
                    SyncScheduler.scheduleCallOrder(context)
                } catch (_: Throwable) {
                }
                try {
                    WidgetRefresh.updateAllSync(context)
                } catch (_: Throwable) {
                }
            }
        }
        resolveOnMain(invoke, permissionStatusJson())
    }

    @Command
    fun getNativePermissions(invoke: Invoke) {
        resolveOnMain(invoke, permissionStatusJson())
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

    @Command
    fun syncCalls(invoke: Invoke) {
        val args = runCatching { invoke.parseArgs(HoursArgs::class.java) }.getOrNull()
        val hours = args?.hours ?: 1
        runBackground {
            val result = try {
                val added = CallStore.catchUp(context, hours)
                CallStore.refreshNames(context)
                jsonOf("ok" to true, "added" to added, "total" to CallStore.count(context))
            } catch (e: Exception) {
                jsonOf("ok" to false, "error" to (e.message ?: "Ошибка чтения журнала звонков"))
            }
            resolveOnMain(invoke, result)
        }
    }

    @Command
    fun listCalls(invoke: Invoke) {
        val args = runCatching { invoke.parseArgs(LimitArgs::class.java) }.getOrNull()
        val limit = args?.limit ?: 50
        runBackground {
            val result = try {
                val now = System.currentTimeMillis()
                if (now - lastListCatchUpAt > 5000L) {
                    lastListCatchUpAt = now
                    try {
                        // Догоняем системный журнал прямо перед отдачей списка:
                        // звонок мог случиться, пока приложение было закрыто.
                        CallStore.catchUp(context, 24 * 7)
                        CallStore.refreshNames(context)
                    } catch (_: Throwable) {
                    }
                }
                val calls = CallStore.list(context, limit)
                jsonOf("ok" to true, "calls" to CallStore.callsToJson(calls))
            } catch (e: Exception) {
                jsonOf("ok" to false, "error" to (e.message ?: "Ошибка чтения звонков"))
            }
            resolveOnMain(invoke, result)
        }
    }

    @Command
    fun markCallProcessed(invoke: Invoke) {
        val args = runCatching { invoke.parseArgs(IdArgs::class.java) }.getOrNull()
        val id = args?.id ?: 0L
        runBackground {
            val result = try {
                val changed = CallStore.markProcessed(context, id)
                if (changed > 0) {
                    try {
                        SyncScheduler.scheduleCallOrder(context)
                    } catch (_: Throwable) {
                    }
                }
                jsonOf("ok" to true, "changed" to changed)
            } catch (e: Exception) {
                jsonOf("ok" to false, "error" to (e.message ?: "Ошибка отметки звонка"))
            }
            resolveOnMain(invoke, result)
        }
    }

    @Command
    fun deleteCall(invoke: Invoke) {
        val args = runCatching { invoke.parseArgs(IdArgs::class.java) }.getOrNull()
        val id = args?.id ?: 0L
        runBackground {
            val result = try {
                val removed = CallStore.delete(context, id)
                jsonOf("ok" to true, "removed" to removed)
            } catch (e: Exception) {
                jsonOf("ok" to false, "error" to (e.message ?: "Ошибка удаления звонка"))
            }
            resolveOnMain(invoke, result)
        }
    }

    // --- Тема и звонок ---

    @Command
    fun setTheme(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(ThemeArgs::class.java)
            val dark = args.dark ?: false
            NativeLifecycle.applyTheme(activity, dark)
            resolveOnMain(invoke, jsonOf("ok" to true))
        } catch (e: Exception) {
            resolveOnMain(invoke, jsonOf("ok" to false, "error" to (e.message ?: "Ошибка темы")))
        }
    }

    @Command
    fun dial(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(DialArgs::class.java)
            val phone = args.phone.orEmpty().trim().filter { it.isDigit() || it == '+' }
            if (phone.isEmpty()) {
                resolveOnMain(invoke, jsonOf("ok" to false, "error" to "Пустой номер"))
                return
            }
            val intent = Intent(Intent.ACTION_DIAL, Uri.parse("tel:" + Uri.encode(phone)))
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            context.startActivity(intent)
            resolveOnMain(invoke, jsonOf("ok" to true))
        } catch (e: Exception) {
            resolveOnMain(invoke, jsonOf("ok" to false, "error" to (e.message ?: "Не удалось открыть набор номера")))
        }
    }

    @Command
    fun appInfo(invoke: Invoke) {
        runBackground {
            val result = try {
                val pi = context.packageManager.getPackageInfo(context.packageName, 0)
                jsonOf(
                    "ok" to true,
                    "version" to (pi.versionName ?: ""),
                    "versionCode" to (if (Build.VERSION.SDK_INT >= 28) pi.longVersionCode else @Suppress("DEPRECATION") pi.versionCode.toLong()),
                    "platform" to "android",
                )
            } catch (e: Exception) {
                jsonOf("ok" to false, "error" to (e.message ?: "Ошибка"))
            }
            resolveOnMain(invoke, result)
        }
    }

    // --- Вспомогательное ---

    private fun runBackground(block: () -> Unit) {
        ioExecutor.execute {
            try {
                block()
            } catch (_: Throwable) {
            }
        }
    }

    private fun resolveOnMain(invoke: Invoke, result: JSONObject) {
        mainHandler.post {
            try {
                invoke.resolve(JSObject(result.toString()))
            } catch (_: Throwable) {
            }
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
