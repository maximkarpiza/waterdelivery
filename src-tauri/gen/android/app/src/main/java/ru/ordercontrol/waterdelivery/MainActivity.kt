package ru.ordercontrol.waterdelivery

import android.content.pm.ActivityInfo
import android.os.Bundle
import ru.ordercontrol.waterdelivery.native.NativeLifecycle

class MainActivity : TauriActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        try {
            NativeLifecycle.onCreate(this)
        } catch (_: Throwable) {
        }
    }

    override fun onResume() {
        super.onResume()
        try {
            NativeLifecycle.onResume(this)
        } catch (_: Throwable) {
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        try {
            NativeLifecycle.onPermissionsResult(this)
        } catch (_: Throwable) {
        }
    }
}
