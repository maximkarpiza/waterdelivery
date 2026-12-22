package ru.ordercontrol.waterdelivery.native

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.ContactsContract
import androidx.core.content.ContextCompat

/** Поиск имени абонента по нормализованному номеру с коротким кэшем. */
object ContactLookup {

    private val lock = Any()
    private var cache: Map<String, String> = emptyMap()
    private var cachedAt = 0L

    fun hasPermission(context: Context): Boolean =
        ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CONTACTS) ==
            PackageManager.PERMISSION_GRANTED

    fun findName(context: Context, phone: String?): String? {
        val normalized = PhoneNormalizer.normalize(phone) ?: return null
        if (!hasPermission(context)) return null
        val map = synchronized(lock) {
            val now = System.currentTimeMillis()
            if (mapExpired(now)) {
                cache = loadContacts(context)
                cachedAt = now
            }
            cache
        }
        return map[normalized]
    }

    private fun mapExpired(now: Long): Boolean =
        cache.isEmpty() || now - cachedAt > CACHE_TTL_MS

    private fun loadContacts(context: Context): Map<String, String> {
        val result = HashMap<String, String>()
        try {
            context.contentResolver.query(
                ContactsContract.CommonDataKinds.Phone.CONTENT_URI,
                arrayOf(
                    ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME,
                    ContactsContract.CommonDataKinds.Phone.NUMBER,
                ),
                null,
                null,
                null,
            )?.use { cursor ->
                val nameIndex = cursor.getColumnIndex(ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME)
                val numberIndex = cursor.getColumnIndex(ContactsContract.CommonDataKinds.Phone.NUMBER)
                if (nameIndex < 0 || numberIndex < 0) return result
                while (cursor.moveToNext()) {
                    val name = cursor.getString(nameIndex)?.trim().orEmpty()
                    if (name.isEmpty()) continue
                    val number = cursor.getString(numberIndex)
                    val normalized = PhoneNormalizer.normalize(number) ?: continue
                    if (!result.containsKey(normalized)) result[normalized] = name
                }
            }
        } catch (_: Exception) {
            return result
        }
        return result
    }

    private const val CACHE_TTL_MS = 60 * 1000L
}
