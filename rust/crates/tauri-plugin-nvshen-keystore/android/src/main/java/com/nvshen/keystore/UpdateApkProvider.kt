package com.nvshen.keystore

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.provider.OpenableColumns
import java.io.FileNotFoundException
import java.util.UUID

/** Only the transient installer grant can read the exact APK approved by native code. */
class UpdateApkProvider : ContentProvider() {
    private data class Handoff(val uri: Uri, val apk: StagedUpdateApk, val until: Long)

    companion object {
        @Volatile private var handoff: Handoff? = null
        private val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)

        internal fun issue(context: Context, apk: StagedUpdateApk): Uri {
            handoff?.let { revoke(context, it.uri) }
            val uri = Uri.Builder().scheme("content").authority("${context.packageName}.nvshen-update")
                .appendPath(UUID.randomUUID().toString()).appendPath(UPDATE_APK_NAME).build()
            handoff = Handoff(uri, apk, SystemClock.elapsedRealtime() + 10 * 60 * 1000)
            return uri
        }

        internal fun revoke(context: Context, uri: Uri) {
            if (handoff?.uri == uri) handoff = null
            context.revokeUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }

        private fun lookup(uri: Uri) =
            handoff?.takeIf { it.uri == uri && SystemClock.elapsedRealtime() < it.until }?.apk
    }

    override fun onCreate() = true
    override fun getType(uri: Uri): String? = lookup(uri)?.let { APK_MIME }

    override fun query(
        uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?,
    ): Cursor? {
        val apk = lookup(uri) ?: return null
        val names = (projection ?: columns).filter { it in columns }.toTypedArray()
        return MatrixCursor(names, 1).apply {
            val row = newRow()
            for (name in names) row.add(if (name == OpenableColumns.DISPLAY_NAME) UPDATE_APK_NAME else apk.size)
        }
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val apk = if (mode == "r") lookup(uri) else null
        try {
            if (apk != null) return apk.open()
        } catch (_: Exception) {
            // Do not return a changed file or disclose the app's private paths.
        }
        throw FileNotFoundException("Verified update APK unavailable")
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = throw UnsupportedOperationException()
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = throw UnsupportedOperationException()
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?) =
        throw UnsupportedOperationException()
}
