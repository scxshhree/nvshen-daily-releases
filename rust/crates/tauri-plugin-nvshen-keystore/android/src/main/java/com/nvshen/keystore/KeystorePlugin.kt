package com.nvshen.keystore

import android.app.Activity
import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.PersistableBundle
import android.view.View
import android.view.ViewTreeObserver
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner

@TauriPlugin
class KeystorePlugin(private val activity: Activity) : Plugin(activity) {
    private val context = activity.applicationContext
    private val activityState = ActivityState(activity) { setActivityResumed(it) }
    private var preparingInstall = false
    init {
        check(installNative(KeystoreCipher())) { "Android credential provider initialization failed" }
        check(installDocuments(DocumentIo(activity))) { "Android migration document provider initialization failed" }
    }
    private external fun installNative(provider: KeystoreCipher): Boolean
    private external fun installDocuments(provider: DocumentIo): Boolean
    private external fun setActivityResumed(resumed: Boolean)

    @Command
    fun installedPackage(invoke: Invoke) {
        try {
            invoke.resolve(readInstalledPackage(context))
        } catch (_: PackageManager.NameNotFoundException) {
            invoke.reject("Cannot read the installed application")
        } catch (_: SecurityException) {
            invoke.reject("Cannot read the installed application")
        }
    }

    private fun active() = !activity.isFinishing && !activity.isDestroyed && activity.hasWindowFocus()

    @Command
    fun installUpdateApk(invoke: Invoke) {
        val args = invoke.getArgs()
        val path = args.opt("path") as? String
        val version = args.opt("versionCode") as? String
        val sha256 = args.opt("sha256") as? String
        val code = version?.toLongOrNull()
        val sequence = parseReleaseSequence(args.opt("releaseSequence") as? String)
        if (path.isNullOrEmpty() || path.length > 4096 || code == null || code <= 0 ||
            code.toString() != version || sequence == null || sha256 == null || !apkSha256.matches(sha256)) {
            invoke.reject("APK 安装请求无效")
            return
        }
        activity.runOnUiThread {
            if (!active() || preparingInstall) {
                invoke.reject("只能在应用前台手动确认 APK 安装")
                return@runOnUiThread
            }
            val foreground = InstallForeground(activity)
            preparingInstall = true
            try {
                foreground.start()
                Thread({
                    val apk = try {
                        StagedUpdateApk.verify(context, path, expectedVersion = code,
                            expectedSequence = sequence, expectedSha256 = sha256)
                    } catch (_: Exception) {
                        null
                    }
                    activity.runOnUiThread publish@{
                        val canPublish = active() && foreground.canPublish()
                        foreground.stop()
                        preparingInstall = false
                        if (!canPublish) {
                            invoke.reject("应用前台已变化，请重新确认 APK 安装")
                            return@publish
                        }
                        if (apk == null) {
                            invoke.reject("暂存 APK 的文件、包名、版本、发布序列或签名校验未通过")
                            return@publish
                        }
                        try {
                            val status = apk.openInstaller(activity)
                            invoke.resolve(JSObject().apply { put("status", status) })
                        } catch (_: Exception) {
                            invoke.reject("无法打开 Android 系统安装窗口")
                        }
                    }
                }, "NvshenApkVerify").start()
            } catch (_: RuntimeException) {
                foreground.stop()
                preparingInstall = false
                invoke.reject("无法启动 APK 验证")
            }
        }
    }

    @Command
    fun writeClipboardText(invoke: Invoke) {
        val text = invoke.getArgs().optString("text")
        if (text.isEmpty() || text.length > 256 * 1024 || '\u0000' in text) {
            invoke.reject("Invalid clipboard text")
            return
        }
        activity.runOnUiThread {
            if (activity.isFinishing || activity.isDestroyed || !activity.hasWindowFocus()) {
                invoke.reject("The clipboard requires the active application window")
                return@runOnUiThread
            }
            try {
                val clip = ClipData.newPlainText("Nvshen", text)
                clip.description.extras = PersistableBundle().apply {
                    putBoolean("android.content.extra.IS_SENSITIVE", true)
                }
                context.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
                invoke.resolve()
            } catch (_: RuntimeException) {
                invoke.reject("Cannot write the Android clipboard")
            }
        }
    }
}

internal class ActivityState(
    private val owner: Activity, private val changed: (Boolean) -> Unit,
) : Application.ActivityLifecycleCallbacks {
    @Volatile private var resumed = (owner as? LifecycleOwner)?.lifecycle?.currentState
        ?.isAtLeast(Lifecycle.State.RESUMED) == true

    init {
        changed(resumed)
        owner.application.registerActivityLifecycleCallbacks(this)
    }

    fun isResumed(): Boolean = resumed
    private fun update(value: Boolean) { resumed = value; changed(value) }
    override fun onActivityResumed(activity: Activity) { if (activity === owner) update(true) }
    override fun onActivityPaused(activity: Activity) { if (activity === owner) update(false) }
    override fun onActivityStopped(activity: Activity) { if (activity === owner) update(false) }
    override fun onActivityDestroyed(activity: Activity) {
        if (activity === owner) {
            update(false)
            owner.application.unregisterActivityLifecycleCallbacks(this)
        }
    }
    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
    override fun onActivityStarted(activity: Activity) {}
    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
}

internal class InstallForeground(private val owner: Activity) :
    Application.ActivityLifecycleCallbacks, ViewTreeObserver.OnWindowFocusChangeListener {
    private var left = false
    private var view: View? = null
    private var observer: ViewTreeObserver? = null

    fun start() {
        val decor = owner.window.decorView
        val tree = decor.viewTreeObserver
        tree.addOnWindowFocusChangeListener(this)
        view = decor
        observer = tree
        owner.application.registerActivityLifecycleCallbacks(this)
    }

    fun canPublish(): Boolean = !left && observer?.isAlive == true &&
        view === owner.window.decorView && view?.viewTreeObserver === observer

    fun stop() {
        owner.application.unregisterActivityLifecycleCallbacks(this)
        // A detached tree can move its listeners to the decor's current observer.
        val tree = observer?.takeIf { it.isAlive } ?: view?.viewTreeObserver
        if (tree?.isAlive == true) tree.removeOnWindowFocusChangeListener(this)
        observer = null
        view = null
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) { if (!hasFocus) left = true }
    override fun onActivityPaused(activity: Activity) { if (activity === owner) left = true }
    override fun onActivityDestroyed(activity: Activity) { if (activity === owner) left = true }
    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
    override fun onActivityStarted(activity: Activity) {}
    override fun onActivityResumed(activity: Activity) {}
    override fun onActivityStopped(activity: Activity) {}
    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
}

@Suppress("DEPRECATION")
internal fun readInstalledPackage(context: Context): JSObject {
    val name = context.packageName
    val pm = context.packageManager
    val info = pm.getPackageInfo(name, PackageManager.GET_META_DATA)
    val installer = try {
        if (Build.VERSION.SDK_INT >= 30) pm.getInstallSourceInfo(name).installingPackageName
        else pm.getInstallerPackageName(name)
    } catch (_: SecurityException) {
        null
    } catch (_: PackageManager.NameNotFoundException) {
        null
    }
    return JSObject().apply {
        put("packageName", name)
        put("versionName", info.versionName)
        put("versionCode", (if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()).toString())
        apkReleaseSequence(info)?.let { put("releaseSequence", it.toString()) }
        put("installerPackage", installer)
    }
}
