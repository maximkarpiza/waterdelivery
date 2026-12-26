package ru.ordercontrol.waterdelivery.native

import java.util.Calendar

/**
 * Рабочее время: будни 08:00-17:00 (локальное время устройства).
 * Пропущенные звонки вне рабочего времени не сохраняются.
 */
object WorkSchedule {

    private const val DEFAULT_START_MINUTE = 8 * 60
    private const val DEFAULT_END_MINUTE = 17 * 60

    fun isWorkingAt(epochMillis: Long): Boolean {
        val calendar = Calendar.getInstance()
        calendar.timeInMillis = epochMillis
        val dayOfWeek = calendar.get(Calendar.DAY_OF_WEEK)
        if (dayOfWeek == Calendar.SATURDAY || dayOfWeek == Calendar.SUNDAY) return false
        val minutes = calendar.get(Calendar.HOUR_OF_DAY) * 60 + calendar.get(Calendar.MINUTE)
        return minutes in DEFAULT_START_MINUTE until DEFAULT_END_MINUTE
    }
}
