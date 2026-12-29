package com.nvshen.keystore;

import android.content.Context;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;

@RunWith(AndroidJUnit4.class)
public final class InstalledPackageInstrumentedTest {
    private static final String RELEASE_SEQUENCE_METADATA = "com.nvshen.workbench.RELEASE_SEQUENCE";

    @SuppressWarnings("deprecation")
    @Test public void showsOnlyTheRunningPackagesOwnVersionAndRecordedInstaller() throws Exception {
        Context context = InstrumentationRegistry.getInstrumentation().getTargetContext();
        String name = context.getPackageName();
        PackageManager pm = context.getPackageManager();
        PackageInfo info = pm.getPackageInfo(name, PackageManager.GET_META_DATA);
        JSONObject result = KeystorePluginKt.readInstalledPackage(context);
        assertEquals(name, result.getString("packageName"));
        assertEquals(info.versionName, result.optString("versionName", null));
        long code = Build.VERSION.SDK_INT >= 28 ? info.getLongVersionCode() : info.versionCode;
        assertEquals(Long.toString(code), result.getString("versionCode"));
        Long sequence = StagedUpdateApkKt.apkReleaseSequence(info);
        if (sequence == null) assertFalse(result.has("releaseSequence"));
        else assertEquals(sequence.toString(), result.get("releaseSequence"));
        String installer = Build.VERSION.SDK_INT >= 30
                ? pm.getInstallSourceInfo(name).getInstallingPackageName() : pm.getInstallerPackageName(name);
        assertEquals(installer, result.optString("installerPackage", null));
    }

    @Test public void requiresCanonicalStringSequenceInsideAppMetadata() {
        PackageInfo info = new PackageInfo();
        assertNull(StagedUpdateApkKt.apkReleaseSequence(info));
        info.applicationInfo = new ApplicationInfo();
        assertNull(StagedUpdateApkKt.apkReleaseSequence(info));
        Bundle metadata = new Bundle();
        info.applicationInfo.metaData = metadata;
        assertNull(StagedUpdateApkKt.apkReleaseSequence(info));

        metadata.putLong(RELEASE_SEQUENCE_METADATA, 1);
        assertNull(StagedUpdateApkKt.apkReleaseSequence(info));
        metadata.putString(RELEASE_SEQUENCE_METADATA, "1");
        assertNull(StagedUpdateApkKt.apkReleaseSequence(info));
        for (String bad : new String[]{"", "0", "-1", "+1", "01", " 1", "1 ", "\u0661",
                "9007199254740992", "99999999999999999999"}) {
            assertNull(bad, StagedUpdateApkKt.parseReleaseSequence(bad));
            metadata.putString(RELEASE_SEQUENCE_METADATA, "seq-" + bad);
            assertNull(bad, StagedUpdateApkKt.apkReleaseSequence(info));
        }
        for (long valid : new long[]{1L, 202611220014L, 9007199254740991L}) {
            assertEquals(Long.valueOf(valid), StagedUpdateApkKt.parseReleaseSequence(Long.toString(valid)));
            metadata.putString(RELEASE_SEQUENCE_METADATA, "seq-" + valid);
            assertEquals(Long.valueOf(valid), StagedUpdateApkKt.apkReleaseSequence(info));
        }
    }
}
