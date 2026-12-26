package ru.ordercontrol.waterdelivery.widget

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import ru.ordercontrol.waterdelivery.native.OrderSummary
import ru.ordercontrol.waterdelivery.native.SnapshotStore
import java.util.concurrent.Executors

/** Обновление обоих виджетов по локальному снимку `client_state.db`. */
object WidgetRefresh {

    private val executor = Executors.newSingleThreadExecutor()

    fun updateAll(context: Context) {
        val appContext = context.applicationContext
        executor.execute {
            try {
                updateAllSync(appContext)
            } catch (_: Exception) {
            }
        }
    }

    fun updateAllSync(context: Context): OrderSummary {
        val summary = SnapshotStore.readOrderSummary(context)
        OrdersWidgetProvider.render(context)
        UnprocessedWidgetProvider.render(context, summary)
        return summary
    }
}

/** Общая база провайдеров виджетов. */
abstract class WidgetProvider : AppWidgetProvider() {

    override fun onUpdate(
        context: Context,
        appWidgetManager: AppWidgetManager,
        appWidgetIds: IntArray,
    ) {
        WidgetRefresh.updateAll(context)
    }

    override fun onEnabled(context: Context) {
        WidgetRefresh.updateAll(context)
    }
}

internal fun widgetTargets(
    context: Context,
    provider: Class<*>,
): Pair<AppWidgetManager, IntArray>? {
    val manager = AppWidgetManager.getInstance(context)
    val ids = manager.getAppWidgetIds(ComponentName(context, provider))
    return ids.takeIf { it.isNotEmpty() }?.let { manager to it }
}
