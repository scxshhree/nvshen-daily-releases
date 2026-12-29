package com.nvshen.keystore

import android.app.Activity
import android.content.ClipData
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.content.pm.Signature
import android.net.Uri
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.Process
import android.provider.Settings
import android.system.Os
import android.system.OsConstants
import android.system.StructStat
import java.io.File
import java.io.FileDescriptor
import java.security.MessageDigest

internal const val APK_MIME = "application/vnd.android.package-archive"
internal const val UPDATE_APK_NAME = "payload.apk"
private const val UPDATE_FOLDER = "nvshen-updates-v1"
private const val MAX_APK_BYTES = 200L * 1024L * 1024L
private const val RELEASE_SEQUENCE_METADATA = "com.nvshen.workbench.RELEASE_SEQUENCE"
private const val RELEASE_SEQUENCE_PREFIX = "seq-"
private const val MAX_RELEASE_SEQUENCE = 9_007_199_254_740_991L
internal val apkSha256 = Regex("[0-9a-fA-F]{64}")

internal fun parseReleaseSequence(text: String?): Long? =
    text?.takeIf { it.length in 1..16 }?.toLongOrNull()
        ?.takeIf { it in 1..MAX_RELEASE_SEQUENCE && it.toString() == text }

@Suppress("DEPRECATION")
internal fun apkReleaseSequence(info: PackageInfo): Long? {
    val text = info.applicationInfo?.metaData?.get(RELEASE_SEQUENCE_METADATA) as? String ?: return null
    return if (text.startsWith(RELEASE_SEQUENCE_PREFIX)) {
        parseReleaseSequence(text.substring(RELEASE_SEQUENCE_PREFIX.length))
    } else null
}

@Suppress("DEPRECATION")
internal class StagedUpdateApk private constructor(private val file: File, private val stamp: Stamp) {
    val size: Long get() = stamp.size

    private data class Stamp(
        val device: Long, val inode: Long, val size: Long,
        val modified: Long, val changed: Long, val modifiedNanos: Long, val changedNanos: Long,
    )

    companion object {
        internal fun stagedFile(context: Context, supplied: String): File {
            val files = context.filesDir
            val expected = File(File(files.canonicalFile, UPDATE_FOLDER), UPDATE_APK_NAME)
            val native = File(File(files, UPDATE_FOLDER), UPDATE_APK_NAME).absolutePath
            require(supplied == expected.path || supplied == native)
            return expected
        }

        private fun stamp(stat: StructStat): Stamp {
            require(OsConstants.S_ISREG(stat.st_mode) && stat.st_nlink == 1L &&
                stat.st_uid == Process.myUid() && stat.st_size in 1..MAX_APK_BYTES)
            return Stamp(stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime, stat.st_ctime,
                if (Build.VERSION.SDK_INT >= 27) stat.st_mtim.tv_nsec else 0,
                if (Build.VERSION.SDK_INT >= 27) stat.st_ctim.tv_nsec else 0)
        }

        private fun stat(file: File): Stamp {
            val folder = Os.lstat(file.parentFile!!.path)
            require(OsConstants.S_ISDIR(folder.st_mode) && folder.st_uid == Process.myUid())
            return stamp(Os.lstat(file.path))
        }

        private fun <T> read(file: File, work: (FileDescriptor) -> T): T {
            val flags = OsConstants.O_RDONLY or OsConstants.O_CLOEXEC or OsConstants.O_NOFOLLOW or OsConstants.O_NONBLOCK
            val descriptor = Os.open(file.path, flags, 0)
            try {
                return work(descriptor)
            } finally {
                Os.close(descriptor)
            }
        }

        private fun version(info: PackageInfo) =
            if (Build.VERSION.SDK_INT >= 28) info.longVersionCode else info.versionCode.toLong()

        private fun signersMatch(installed: PackageInfo, candidate: PackageInfo): Boolean {
            if (Build.VERSION.SDK_INT < 28) {
                return compatibleApkSigners(installed.signatures, candidate.signatures, null)
            }
            val old = installed.signingInfo ?: return false
            val next = candidate.signingInfo ?: return false
            return compatibleApkSigners(old.apkContentsSigners, next.apkContentsSigners, next.signingCertificateHistory)
        }

        fun verify(
            context: Context, path: String, expectedVersion: Long, expectedSequence: Long, expectedSha256: String,
        ): StagedUpdateApk {
            require(expectedVersion > 0 && expectedSequence in 1..MAX_RELEASE_SEQUENCE && apkSha256.matches(expectedSha256))
            val file = stagedFile(context, path)
            val before = stat(file)
            val hash = MessageDigest.getInstance("SHA-256")
            read(file) { descriptor ->
                require(stamp(Os.fstat(descriptor)) == before)
                val buffer = ByteArray(64 * 1024)
                var offset = 0L
                while (offset < before.size) {
                    val length = minOf(buffer.size.toLong(), before.size - offset).toInt()
                    val count = Os.pread(descriptor, buffer, 0, length, offset)
                    require(count in 1..length)
                    hash.update(buffer, 0, count)
                    offset += count
                }
                require(stamp(Os.fstat(descriptor)) == before)
            }
            val bytes = expectedSha256.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
            require(MessageDigest.isEqual(hash.digest(), bytes) && stat(file) == before)
            val manager = context.packageManager
            val signingFlag = if (Build.VERSION.SDK_INT >= 28) PackageManager.GET_SIGNING_CERTIFICATES
            else PackageManager.GET_SIGNATURES
            val flags = signingFlag or PackageManager.GET_META_DATA
            val installed = manager.getPackageInfo(context.packageName, flags)
            val candidate = requireNotNull(manager.getPackageArchiveInfo(file.path, flags))
            val installedSequence = requireNotNull(apkReleaseSequence(installed))
            require(candidate.packageName == installed.packageName && installed.packageName == context.packageName &&
                version(candidate) == expectedVersion && expectedVersion > version(installed) &&
                expectedSequence > installedSequence && apkReleaseSequence(candidate) == expectedSequence &&
                signersMatch(installed, candidate) && stat(file) == before)
            return StagedUpdateApk(file, before)
        }
    }

    fun open(): ParcelFileDescriptor {
        require(stat(file) == stamp)
        return read(file) { descriptor ->
            require(stamp(Os.fstat(descriptor)) == stamp)
            ParcelFileDescriptor.dup(descriptor)
        }
    }

    fun openInstaller(activity: Activity): String {
        require(stat(file) == stamp)
        val manager = activity.packageManager
        if (Build.VERSION.SDK_INT >= 26 && !manager.canRequestPackageInstalls()) {
            val settings = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", activity.packageName, null))
            activity.startActivity(systemActivity(manager, settings))
            return "settingsOpened"
        }

        val uri = UpdateApkProvider.issue(activity, this)
        try {
            val install = Intent(Intent.ACTION_INSTALL_PACKAGE).setDataAndType(uri, APK_MIME)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            install.clipData = ClipData.newRawUri(UPDATE_APK_NAME, uri)
            activity.startActivity(systemActivity(manager, install, requireInstaller = true))
            return "installerOpened"
        } catch (error: Exception) {
            UpdateApkProvider.revoke(activity, uri)
            throw error
        }
    }
}

private fun systemActivity(manager: PackageManager, intent: Intent, requireInstaller: Boolean = false): Intent {
    val flags = PackageManager.MATCH_DEFAULT_ONLY or PackageManager.MATCH_SYSTEM_ONLY
    val target = manager.queryIntentActivities(intent, flags).mapNotNull { it.activityInfo }.firstOrNull {
        it.enabled && it.exported && (it.applicationInfo.flags and ApplicationInfo.FLAG_SYSTEM) != 0 &&
            (!requireInstaller || manager.checkPermission("android.permission.INSTALL_PACKAGES", it.packageName) ==
                PackageManager.PERMISSION_GRANTED)
    }
    requireNotNull(target)
    return intent.setComponent(ComponentName(target.packageName, target.name))
}

internal fun compatibleApkSigners(
    installed: Array<Signature>?, candidate: Array<Signature>?, candidateHistory: Array<Signature>?,
): Boolean {
    if (installed.isNullOrEmpty() || candidate.isNullOrEmpty()) return false
    if (installed.size == candidate.size && installed.toSet() == candidate.toSet()) return true
    if (installed.size != 1 || candidate.size != 1 || candidateHistory.isNullOrEmpty()) return false
    // Android parsed the rotation proof. The system installer enforces its install capabilities.
    return candidateHistory.last() == candidate.single() &&
        candidateHistory.asList().dropLast(1).contains(installed.single())
}
