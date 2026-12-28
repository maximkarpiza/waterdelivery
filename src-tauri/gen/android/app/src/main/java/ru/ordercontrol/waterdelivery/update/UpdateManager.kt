package ru.ordercontrol.waterdelivery.update

import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Looper
import android.provider.Settings
import androidx.core.content.FileProvider
import org.json.JSONObject
import ru.ordercontrol.waterdelivery.BuildConfig
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.util.Locale
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

data class UpdateInfo(
    val versionName: String,
    val versionCode: Int,
    val notes: String,
    val apkName: String,
    val apkUrl: String,
    val sizeBytes: Long,
) {
    fun toJson(): JSONObject = JSONObject().apply {
        put("versionName", versionName)
        put("versionCode", versionCode)
        put("notes", notes)
        put("apkName", apkName)
        put("apkUrl", apkUrl)
        put("sizeBytes", sizeBytes)
    }

    companion object {
        fun fromArgs(
            versionName: String?,
            versionCode: Int?,
            notes: String?,
            apkName: String?,
            apkUrl: String?,
            sizeBytes: Long?,
        ): UpdateInfo = UpdateInfo(
            versionName = versionName.orEmpty(),
            versionCode = versionCode ?: 0,
            notes = notes.orEmpty(),
            apkName = apkName.orEmpty(),
            apkUrl = apkUrl.orEmpty(),
            sizeBytes = sizeBytes ?: 0L,
        )
    }
}

sealed class UpdateCheckResult {
    data class Available(val info: UpdateInfo) : UpdateCheckResult()
    data object UpToDate : UpdateCheckResult()
    data object NoNetwork : UpdateCheckResult()
    data class Failure(val reason: String) : UpdateCheckResult()
}

/** Проверка обновлений в публичной папке Яндекс.Диска (основной источник) и на GitHub Releases (запасной), скачивание APK. */
object UpdateManager {

    const val REPO = "maximkarpiza/waterdelivery"
    private const val YANDEX_PUBLIC_URL = "https://yadi.sk/d/s8ZG5O-2b3ELjQ"
    private const val YANDEX_DOWNLOAD_API = "https://cloud-api.yandex.net/v1/disk/public/resources/download"
    private const val UPDATES_DIR = "updates"
    private const val APK_PREFIX = "WaterDelivery-"
    private const val TIMEOUT_MS = 15_000
    private const val READ_TIMEOUT_MS = 30_000
    private const val USER_AGENT = "WaterDelivery (Android)"

    fun check(force: Boolean = false): UpdateCheckResult {
        val yandex = try {
            checkYandex(force)
        } catch (_: IOException) {
            UpdateCheckResult.NoNetwork
        } catch (e: Exception) {
            UpdateCheckResult.Failure(e.message ?: "Ошибка проверки")
        }
        if (yandex is UpdateCheckResult.Available || yandex is UpdateCheckResult.UpToDate) {
            return yandex
        }
        val primary = try {
            val body = get(latestReleaseUrl())
            if (body == null) UpdateCheckResult.Failure("HTTP") else parse(body, force)
        } catch (_: IOException) {
            UpdateCheckResult.NoNetwork
        } catch (e: Exception) {
            UpdateCheckResult.Failure(e.message ?: "Ошибка проверки")
        }
        return when (primary) {
            is UpdateCheckResult.Failure -> checkViaRedirect(force) ?: primary
            else -> primary
        }
    }

    private fun yandexDownloadHref(path: String): String {
        val encodedKey = URLEncoder.encode(YANDEX_PUBLIC_URL, "UTF-8")
        val encodedPath = URLEncoder.encode(path, "UTF-8")
        val body = getText("$YANDEX_DOWNLOAD_API?public_key=$encodedKey&path=$encodedPath")
            ?: throw IOException("Яндекс.Диск недоступен")
        val href = try {
            JSONObject(body).optString("href")
        } catch (_: Exception) {
            ""
        }
        if (href.isBlank()) throw IOException("Яндекс.Диск: нет ссылки на файл $path")
        return href
    }

    private fun checkYandex(force: Boolean): UpdateCheckResult {
        val href = yandexDownloadHref("/latest.json")
        val body = getText(href) ?: return UpdateCheckResult.Failure("Яндекс.Диск: нет latest.json")
        val json = try {
            JSONObject(body)
        } catch (_: Exception) {
            return UpdateCheckResult.Failure("Ответ не JSON")
        }
        val rawTag = json.optString("version").trim()
        val tag = rawTag.removePrefix("v").removePrefix("V")
        if (tag.isEmpty()) return UpdateCheckResult.Failure("Нет версии в latest.json")
        val tagCode = tag.substringAfterLast('.').toIntOrNull() ?: 0
        val cmp = compareWithCurrent(tag, tagCode)
        if (!force && (cmp == null || cmp <= 0)) return UpdateCheckResult.UpToDate
        if (force && cmp != null && cmp < 0) {
            return UpdateCheckResult.Failure(
                "На Яндекс.Диске версия $tag старее установленной (${BuildConfig.VERSION_NAME})"
            )
        }
        val apk = json.optJSONObject("android")
            ?: return UpdateCheckResult.Failure("В latest.json нет APK")
        val name = apk.optString("name").trim()
        if (name.isEmpty()) return UpdateCheckResult.Failure("В latest.json нет имени APK")
        return UpdateCheckResult.Available(
            UpdateInfo(
                versionName = tag,
                versionCode = tagCode,
                notes = json.optString("body").trim(),
                apkName = name,
                apkUrl = "yandex://$name",
                sizeBytes = apk.optLong("size"),
            )
        )
    }

    fun resultToJson(result: UpdateCheckResult): JSONObject {
        val json = JSONObject().apply {
            put("currentVersionName", BuildConfig.VERSION_NAME)
            put("currentVersionCode", BuildConfig.VERSION_CODE)
        }
        return when (result) {
            is UpdateCheckResult.Available -> json.apply {
                put("status", "available")
                put("available", true)
                put("info", result.info.toJson())
                put("versionName", result.info.versionName)
                put("versionCode", result.info.versionCode)
                put("notes", result.info.notes)
                put("apkName", result.info.apkName)
                put("apkUrl", result.info.apkUrl)
                put("sizeBytes", result.info.sizeBytes)
            }
            UpdateCheckResult.UpToDate -> json.apply {
                put("status", "up_to_date")
                put("available", false)
            }
            UpdateCheckResult.NoNetwork -> json.apply {
                put("status", "no_network")
                put("available", false)
                put("error", "Нет сети")
            }
            is UpdateCheckResult.Failure -> json.apply {
                put("status", "error")
                put("available", false)
                put("error", result.reason)
            }
        }
    }

    /** Скачивает APK и проверяет пакет/версию; возвращает файл готового APK. */
    @Throws(IOException::class)
    fun download(context: Context, info: UpdateInfo): File {
        if (info.apkUrl.isBlank()) throw IOException("Не указана ссылка на APK")
        val dir = File(context.filesDir, UPDATES_DIR).apply { mkdirs() }
        val apkName = info.apkName.substringAfterLast('/').substringAfterLast('\\')
            .ifBlank { "update.apk" }
        val target = File(dir, apkName)
        val part = File(dir, "$apkName.part")
        if (target.exists()) target.delete()

        var lastError: Exception? = null
        for (attempt in 0 until 3) {
            try {
                part.delete()
                downloadFile(info.apkUrl, part)
                if (!part.renameTo(target)) {
                    part.copyTo(target, overwrite = true)
                    part.delete()
                }
                verify(context, target, info)
                return target
            } catch (e: FatalUpdateException) {
                part.delete()
                target.delete()
                throw IOException(e.message)
            } catch (e: Exception) {
                lastError = e
                part.delete()
                if (attempt < 2) {
                    try {
                        Thread.sleep(1000L * (attempt + 1))
                    } catch (_: InterruptedException) {
                    }
                }
            }
        }
        throw IOException("Не удалось скачать обновление: ${lastError?.message ?: "ошибка сети"}")
    }

    private fun checkViaRedirect(force: Boolean): UpdateCheckResult? {
        return try {
            val connection = URL("https://github.com/$REPO/releases/latest")
                .openConnection() as HttpURLConnection
            val location = try {
                connection.instanceFollowRedirects = false
                connection.connectTimeout = TIMEOUT_MS
                connection.readTimeout = TIMEOUT_MS
                connection.setRequestProperty("User-Agent", USER_AGENT)
                if (connection.responseCode !in 300..399) {
                    null
                } else {
                    connection.getHeaderField("Location")
                }
            } finally {
                connection.disconnect()
            }
            val rawTag = location
                ?.takeIf { it.contains("/tag/") }
                ?.substringAfterLast("/tag/")
                ?.trim()
                ?.takeIf { it.isNotBlank() }
                ?: return null
            val tag = rawTag.removePrefix("v").removePrefix("V")
            val tagCode = tag.substringAfterLast('.').toIntOrNull()
            val cmp = compareWithCurrent(tag, tagCode)
            if (!force && (cmp == null || cmp <= 0)) return UpdateCheckResult.UpToDate
            if (force && cmp != null && cmp < 0) {
                return UpdateCheckResult.Failure(olderReleaseReason(tag))
            }
            val releaseRef = if (rawTag.startsWith("v") || rawTag.startsWith("V")) rawTag else "v$tag"
            UpdateCheckResult.Available(
                UpdateInfo(
                    versionName = tag,
                    versionCode = tagCode ?: 0,
                    notes = "",
                    apkName = "$APK_PREFIX$tag.apk",
                    apkUrl = "https://github.com/$REPO/releases/download/$releaseRef/$APK_PREFIX$tag.apk",
                    sizeBytes = 0L,
                )
            )
        } catch (_: Exception) {
            null
        }
    }

    private fun parse(body: String, force: Boolean): UpdateCheckResult {
        val json = try {
            JSONObject(body)
        } catch (_: Exception) {
            return UpdateCheckResult.Failure("Ответ не JSON")
        }
        val rawTag = json.optString("tag_name").trim()
        val tag = rawTag.removePrefix("v").removePrefix("V")
        if (tag.isEmpty()) return UpdateCheckResult.Failure("Нет тега релиза")
        val tagCode = tag.substringAfterLast('.').toIntOrNull()
        val cmp = compareWithCurrent(tag, tagCode)
        if (!force && (cmp == null || cmp <= 0)) return UpdateCheckResult.UpToDate
        if (force && cmp != null && cmp < 0) {
            return UpdateCheckResult.Failure(olderReleaseReason(tag))
        }

        val assets = json.optJSONArray("assets")
            ?: return UpdateCheckResult.Failure("В релизе нет файлов")
        val expected = "$APK_PREFIX$tag.apk"
        var fallback: UpdateInfo? = null
        for (i in 0 until assets.length()) {
            val asset = assets.optJSONObject(i) ?: continue
            val name = asset.optString("name")
            val url = asset.optString("browser_download_url")
            if (!name.endsWith(".apk", ignoreCase = true) || url.isBlank()) continue
            val info = UpdateInfo(
                versionName = tag,
                versionCode = tagCode ?: 0,
                notes = json.optString("body").trim(),
                apkName = name,
                apkUrl = url,
                sizeBytes = asset.optLong("size"),
            )
            if (name.equals(expected, ignoreCase = true) ||
                name.endsWith("-$tag.apk", ignoreCase = true)
            ) {
                return UpdateCheckResult.Available(info)
            }
            if (fallback == null) fallback = info
        }
        return fallback?.let { UpdateCheckResult.Available(it) }
            ?: UpdateCheckResult.Failure("В релизе нет APK")
    }

    private fun compareWithCurrent(tag: String, tagCode: Int?): Int? {
        val latest = parseVersion(tag)
        val current = parseVersion(BuildConfig.VERSION_NAME)
        if (latest != null && current != null) {
            return compareVersions(latest, current)
        }
        if (tagCode != null) return tagCode.compareTo(BuildConfig.VERSION_CODE)
        return null
    }

    private fun olderReleaseReason(tag: String): String =
        "На GitHub версия $tag старее установленной (${BuildConfig.VERSION_NAME})"

    private fun parseVersion(name: String): List<Int>? {
        val cleaned = name.trim()
            .removePrefix("v")
            .removePrefix("V")
            .substringBefore('-')
            .substringBefore('+')
        if (cleaned.isEmpty()) return null
        val parts = cleaned.split('.').mapNotNull { it.toIntOrNull() }
        return parts.takeIf { it.isNotEmpty() }
    }

    private fun compareVersions(a: List<Int>, b: List<Int>): Int {
        val size = maxOf(a.size, b.size)
        for (i in 0 until size) {
            val left = a.getOrElse(i) { 0 }
            val right = b.getOrElse(i) { 0 }
            if (left != right) return left.compareTo(right)
        }
        return 0
    }

    private fun resolveDownloadUrl(raw: String): String {
        if (raw.startsWith("yandex://")) {
            return yandexDownloadHref("/" + raw.removePrefix("yandex://"))
        }
        return raw
    }

    private fun downloadFile(urlString: String, file: File) {
        var current = URL(resolveDownloadUrl(urlString))
        var redirects = 0
        while (true) {
            val connection = current.openConnection() as HttpURLConnection
            connection.instanceFollowRedirects = false
            connection.connectTimeout = TIMEOUT_MS
            connection.readTimeout = READ_TIMEOUT_MS
            connection.setRequestProperty("User-Agent", USER_AGENT)
            connection.setRequestProperty("Accept", "*/*")
            val code = connection.responseCode
            if (code in 300..399) {
                val location = connection.getHeaderField("Location")
                connection.disconnect()
                if (location.isNullOrBlank() || redirects++ >= MAX_REDIRECTS) {
                    throw IOException("Ошибка редиректа")
                }
                current = URL(current, location)
                continue
            }
            if (code != HttpURLConnection.HTTP_OK) {
                connection.disconnect()
                throw IOException("HTTP $code")
            }
            try {
                connection.inputStream.use { input ->
                    FileOutputStream(file).use { output ->
                        val buffer = ByteArray(BUFFER_SIZE)
                        while (true) {
                            val read = input.read(buffer)
                            if (read < 0) break
                            output.write(buffer, 0, read)
                        }
                    }
                }
            } finally {
                connection.disconnect()
            }
            return
        }
    }

    private fun verify(context: Context, file: File, info: UpdateInfo) {
        if (!file.isFile || file.length() == 0L) throw FatalUpdateException("Пустой файл обновления")
        val archive = context.packageManager.getPackageArchiveInfo(file.absolutePath, 0)
            ?: throw FatalUpdateException("APK не читается")
        if (archive.packageName != context.packageName) {
            throw FatalUpdateException("APK другого приложения")
        }
        val latest = parseVersion(info.versionName)
        val apkVersion = parseVersion(archive.versionName.orEmpty())
        val versionOk = when {
            latest != null && apkVersion != null -> compareVersions(apkVersion, latest) >= 0
            info.versionCode > 0 -> archive.longVersionCode >= info.versionCode
            else -> true
        }
        if (!versionOk) throw FatalUpdateException("Скачанная версия APK старее ожидаемой")
    }

    private fun get(requestUrl: String): String? {
        val connection = URL(requestUrl).openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = TIMEOUT_MS
            connection.readTimeout = TIMEOUT_MS
            connection.setRequestProperty("Accept", "application/vnd.github+json")
            connection.setRequestProperty("User-Agent", USER_AGENT)
            if (connection.responseCode != HttpURLConnection.HTTP_OK) return null
            return connection.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
        } finally {
            connection.disconnect()
        }
    }

    private fun getText(requestUrl: String): String? {
        val connection = URL(requestUrl).openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = TIMEOUT_MS
            connection.readTimeout = TIMEOUT_MS
            connection.setRequestProperty("User-Agent", USER_AGENT)
            if (connection.responseCode != HttpURLConnection.HTTP_OK) return null
            return connection.inputStream.use { it.readBytes().toString(Charsets.UTF_8) }
        } finally {
            connection.disconnect()
        }
    }

    private fun latestReleaseUrl(): String = "https://api.github.com/repos/$REPO/releases/latest"

    private class FatalUpdateException(message: String) : Exception(message)

    private const val BUFFER_SIZE = 64 * 1024
    private const val MAX_REDIRECTS = 5
}

/** Установка скачанного APK через FileProvider (authority `${applicationId}.fileprovider`). */
object ApkInstaller {

    fun canInstall(context: Context): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            context.packageManager.canRequestPackageInstalls()
        } else {
            true
        }

    fun openInstallPermission(context: Context): Boolean {
        val pkgUri = Uri.parse("package:${context.packageName}")
        val candidates = listOf(
            Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, pkgUri),
            Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES),
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, pkgUri),
            Intent(Settings.ACTION_SECURITY_SETTINGS),
            Intent(Settings.ACTION_SETTINGS),
        )
        for (base in candidates) {
            val intent = Intent(base).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            try {
                if (intent.resolveActivity(context.packageManager) == null) continue
                context.startActivity(intent)
                return true
            } catch (_: Exception) {
                continue
            }
        }
        return false
    }

    /**
     * Запуск системного установщика. Только из Activity на UI-потоке:
     * запуск из applicationContext/фонового потока на Android 10+ может
     * «стартовать» интент без видимого диалога установки.
     */
    fun install(activity: Activity, apk: File, skipPermissionCheck: Boolean = false): Boolean {
        if (!apk.isFile) return false
        if (!skipPermissionCheck && !canInstall(activity)) return false
        val uri = try {
            FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", apk)
        } catch (_: Exception) {
            return false
        }
        val mime = "application/vnd.android.package-archive"
        val intents = listOf(
            Intent(Intent.ACTION_VIEW),
            Intent(Intent.ACTION_INSTALL_PACKAGE),
        ).map { base ->
            base.apply {
                setDataAndType(uri, mime)
                clipData = ClipData.newUri(activity.contentResolver, apk.name, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
        val intent = intents.firstOrNull { it.resolveActivity(activity.packageManager) != null }
            ?: return false
        val launched = AtomicBoolean(false)
        val done = CountDownLatch(1)
        val run = {
            try {
                activity.startActivity(intent)
                launched.set(true)
            } catch (_: Exception) {
                launched.set(false)
            } finally {
                done.countDown()
            }
        }
        if (Looper.myLooper() == Looper.getMainLooper()) {
            run()
        } else {
            activity.runOnUiThread(run)
        }
        try {
            done.await(4, TimeUnit.SECONDS)
        } catch (_: InterruptedException) {
        }
        return launched.get()
    }
}

