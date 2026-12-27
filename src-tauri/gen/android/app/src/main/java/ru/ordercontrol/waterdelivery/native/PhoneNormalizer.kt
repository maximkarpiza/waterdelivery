package ru.ordercontrol.waterdelivery.native

/**
 * Нормализация телефонного номера по правилам OrderControl:
 * `8XXXXXXXXXX`, `7XXXXXXXXXX`, `9XXXXXXXXX`, `+7...` -> `+7XXXXXXXXXX`.
 * Скрытые/неизвестные номера -> `null`.
 */
object PhoneNormalizer {

    private val HIDDEN_VALUES = setOf("-1", "-2", "-3", "0")

    private val HIDDEN_MARKERS = listOf(
        "private",
        "unknown",
        "restricted",
        "скрыт",
        "неизвест",
        "аноним",
    )

    fun normalize(raw: String?): String? {
        if (raw == null) return null
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return null
        if (trimmed in HIDDEN_VALUES) return null
        val lower = trimmed.lowercase()
        if (HIDDEN_MARKERS.any { lower.contains(it) }) return null

        val digits = digits(raw).removePrefix("00")
        if (digits.isEmpty()) return null
        if (digits.length < 10) return digits

        return when {
            digits.length == 10 -> "+7$digits"
            digits.length == 11 && (digits[0] == '8' || digits[0] == '7') ->
                "+7${digits.substring(1)}"

            else -> "+$digits"
        }
    }

    fun digits(raw: String?): String = raw.orEmpty().filter { it.isDigit() }
}
