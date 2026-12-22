package ru.ordercontrol.waterdelivery

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.enableEdgeToEdge
import ru.ordercontrol.waterdelivery.native.CallGuardService
import ru.ordercontrol.waterdelivery.sync.SyncScheduler

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    CallGuardService.start(this)
    SyncScheduler.schedule(this)
    askBatteryExemptionOnce()
  }

  private fun askBatteryExemptionOnce() {
    try {
      val prefs = getSharedPreferences("wd_native", MODE_PRIVATE)
      if (prefs.getBoolean("battery_asked", false)) return
      val pm = getSystemService(PowerManager::class.java)
      if (pm != null && pm.isIgnoringBatteryOptimizations(packageName)) {
        prefs.edit().putBoolean("battery_asked", true).apply()
        return
      }
      prefs.edit().putBoolean("battery_asked", true).apply()
      if (Build.VERSION.SDK_INT >= 23) {
        val intent = Intent(
          Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS,
          Uri.parse("package:$packageName"),
        )
        startActivity(intent)
      }
    } catch (_: Exception) {
      // если диалог недоступен, сервис всё равно работает; пользователь может выдать разрешение вручную
    }
  }
}
