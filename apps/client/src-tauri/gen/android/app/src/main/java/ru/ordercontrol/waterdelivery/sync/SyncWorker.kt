package ru.ordercontrol.waterdelivery.sync

import android.content.Context
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.concurrent.TimeUnit

/**
 * Фоновая синхронизация через Rust-ядро приложения (JNI), когда приложение закрыто.
 * Работает по сети, отправляет outbox и обновляет локальный снимок в client_state.db.
 */
class SyncWorker(context: Context, params: WorkerParameters) : Worker(context, params) {

    override fun doWork(): Result {
        return try {
            when (NativeSync.sync(applicationContext.filesDir.absolutePath)) {
                1, 0 -> Result.success()
                else -> Result.retry()
            }
        } catch (_: Throwable) {
            Result.retry()
        }
    }
}

/** JNI-мост к Rust-функции `Java_..._NativeSync_sync` (модуль `apps/client/src-tauri/src/lib.rs`). */
object NativeSync {
    init {
        try {
            System.loadLibrary("waterdelivery_client_lib")
        } catch (_: Throwable) {
        }
    }

    @JvmStatic
    external fun sync(dataDir: String): Int
}

object SyncScheduler {
    private const val PERIODIC = "water_sync_periodic"
    private const val IMMEDIATE = "water_sync_now"

    fun schedule(context: Context) {
        val app = context.applicationContext
        try {
            val constraints = Constraints.Builder()
                .setRequiredNetworkType(NetworkType.CONNECTED)
                .build()
            val periodic = PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES, 5, TimeUnit.MINUTES)
                .setConstraints(constraints)
                .build()
            WorkManager.getInstance(app).enqueueUniquePeriodicWork(
                PERIODIC,
                ExistingPeriodicWorkPolicy.KEEP,
                periodic,
            )
            val immediate = OneTimeWorkRequestBuilder<SyncWorker>()
                .setConstraints(constraints)
                .build()
            WorkManager.getInstance(app).enqueueUniqueWork(
                IMMEDIATE,
                ExistingWorkPolicy.KEEP,
                immediate,
            )
        } catch (_: Throwable) {
        }
    }
}
