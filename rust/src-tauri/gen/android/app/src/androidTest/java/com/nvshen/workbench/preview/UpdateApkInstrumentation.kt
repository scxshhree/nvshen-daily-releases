package com.nvshen.workbench.preview

import android.app.Instrumentation
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import app.tauri.plugin.Invoke
import app.tauri.plugin.PluginHandle
import java.io.File
import org.json.JSONObject

class UpdateApkInstrumentation : Instrumentation() {
    private val main = Handler(Looper.getMainLooper())
    private lateinit var arguments: Bundle

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        this.arguments = arguments ?: Bundle()
        start()
    }

    override fun onStart() {
        try {
            check(targetContext.packageName == "com.nvshen.workbench.preview.pickercheck" &&
                (targetContext.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0) {
                "The test requires the isolated debug APK"
            }
            val args = JSONObject()
                .put("sha256", requireNotNull(arguments.getString("sha256")))
                .put("versionCode", requireNotNull(arguments.getString("versionCode")))
                .put("releaseSequence", requireNotNull(arguments.getString("releaseSequence")))
                .put("path", File(targetContext.filesDir, "nvshen-updates-v1/payload.apk").absolutePath)
            targetContext.startActivity(
                Intent(Intent.ACTION_MAIN)
                    .addCategory(Intent.CATEGORY_LAUNCHER)
                    .setClassName(targetContext, MainActivity::class.java.name)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
            val deadline = SystemClock.elapsedRealtime() + 30_000
            main.post { submitWhenFocused(args.toString(), deadline) }
        } catch (error: Exception) {
            report("harnessError", error.toString())
        }
    }

    private fun submitWhenFocused(args: String, deadline: Long) {
        val timeout = Runnable { report("harnessError", "No plugin response") }
        try {
            val manager = app.tauri.plugin.PluginManager
            val activity = manager.activity as? MainActivity
            if (activity == null || !activity.hasWindowFocus() || activity.isFinishing || activity.isDestroyed) {
                check(SystemClock.elapsedRealtime() < deadline) { "MainActivity did not gain focus" }
                main.postDelayed({ submitWhenFocused(args, deadline) }, 100)
                return
            }

            // Reuse the registered command and its mapper without changing the app's dependencies.
            val plugins = manager.javaClass.getDeclaredField("plugins").apply { isAccessible = true }
                .get(manager) as Map<*, *>
            val handle = plugins["nvshen-keystore"] as? PluginHandle
            if (handle == null) {
                check(SystemClock.elapsedRealtime() < deadline) { "The native plugin was not registered" }
                main.postDelayed({ submitWhenFocused(args, deadline) }, 100)
                return
            }
            val mapper = PluginHandle::class.java.getDeclaredField("jsonMapper").apply { isAccessible = true }
            val longType = Long::class.javaPrimitiveType!!
            val constructor = Invoke::class.java.getConstructor(
                longType, String::class.java, longType, longType,
                Function2::class.java, String::class.java, mapper.type,
            )
            val respond: (Long, String) -> Unit = { callback, data ->
                main.removeCallbacks(timeout)
                report(if (callback == 1L) "resolved" else "rejected", data)
            }
            val invoke = constructor.newInstance(0L, "installUpdateApk", 1L, 2L, respond, args, mapper.get(handle))
            main.postDelayed(timeout, 30_000)
            handle.invoke(invoke)
        } catch (error: Exception) {
            main.removeCallbacks(timeout)
            report("harnessError", error.toString())
        }
    }

    private fun report(result: String, data: String) {
        val value = runCatching { JSONObject(data) }.getOrNull() ?: data
        Log.i("NvshenUpdateCheck", JSONObject().put("result", result).put("data", value).toString())
        // Do not finish instrumentation here: the installer may still need the in-process provider grant.
    }
}
