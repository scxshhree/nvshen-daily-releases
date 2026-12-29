package com.nvshen.keystore;

import android.app.Activity;
import android.app.Dialog;
import android.os.SystemClock;
import android.view.View;
import androidx.test.core.app.ActivityScenario;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.activity.ComponentActivity;
import androidx.lifecycle.Lifecycle;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicReference;
import org.junit.Test;
import org.junit.runner.RunWith;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

@RunWith(AndroidJUnit4.class)
public final class InstallForegroundInstrumentedTest {
    public static final class OwnerActivity extends ComponentActivity {
        int pauses;

        @Override protected void onPause() {
            super.onPause();
            pauses++;
        }
    }

    @Test public void activityForegroundTracksPauseResumeAndDestroyWithoutFocusGuessing() {
        AtomicReference<ActivityState> state = new AtomicReference<>();
        AtomicBoolean resumed = new AtomicBoolean();
        try (ActivityScenario<OwnerActivity> scenario = ActivityScenario.launch(OwnerActivity.class)) {
            scenario.onActivity(owner -> state.set(new ActivityState(owner, value -> {
                resumed.set(value);
                return kotlin.Unit.INSTANCE;
            })));
            assertTrue("Already resumed owner is recognized at provider creation", resumed.get());
            assertTrue(state.get().isResumed());
            scenario.moveToState(Lifecycle.State.CREATED);
            assertFalse(resumed.get());
            assertFalse(state.get().isResumed());
            scenario.moveToState(Lifecycle.State.RESUMED);
            assertTrue(resumed.get());
            assertTrue(state.get().isResumed());
        }
        assertFalse("Destroy closes native foreground state", resumed.get());
        assertFalse(state.get().isResumed());
    }

    @Test public void dialogFocusLossInvalidatesOnlyTheInFlightRequest() {
        try (ActivityScenario<OwnerActivity> scenario = ActivityScenario.launch(OwnerActivity.class)) {
            awaitFocus(scenario, true);
            AtomicReference<InstallForeground> request = new AtomicReference<>();
            AtomicReference<Dialog> dialog = new AtomicReference<>();
            AtomicBoolean admitted = new AtomicBoolean();
            AtomicBoolean admittedAfterDialog = new AtomicBoolean();
            AtomicBoolean freshRequestAdmitted = new AtomicBoolean();
            AtomicInteger pauses = new AtomicInteger();
            try {
                scenario.onActivity(owner -> {
                    InstallForeground watch = new InstallForeground(owner);
                    request.set(watch);
                    watch.start();
                    admitted.set(watch.canPublish());
                    Dialog overlay = new Dialog(owner);
                    dialog.set(overlay);
                    overlay.setTitle("Window focus");
                    overlay.setContentView(new View(owner));
                    overlay.show();
                });
                awaitFocus(scenario, false);
                scenario.onActivity(owner -> dialog.get().dismiss());
                awaitFocus(scenario, true);
                scenario.onActivity(owner -> {
                    pauses.set(owner.pauses);
                    admittedAfterDialog.set(request.get().canPublish());
                    InstallForeground fresh = new InstallForeground(owner);
                    fresh.start();
                    try {
                        freshRequestAdmitted.set(fresh.canPublish());
                    } finally {
                        fresh.stop();
                    }
                });
                assertTrue(admitted.get());
                assertEquals("Dialog does not pause its owner", 0, pauses.get());
                assertFalse(admittedAfterDialog.get());
                assertTrue(freshRequestAdmitted.get());
            } finally {
                scenario.onActivity(owner -> {
                    if (dialog.get() != null) dialog.get().dismiss();
                    if (request.get() != null) request.get().stop();
                });
            }
        }
    }

    private static void awaitFocus(ActivityScenario<OwnerActivity> scenario, boolean expected) {
        AtomicBoolean focused = new AtomicBoolean();
        long deadline = SystemClock.uptimeMillis() + 5_000;
        do {
            scenario.onActivity(owner -> focused.set(owner.hasWindowFocus()));
            if (focused.get() == expected) return;
            SystemClock.sleep(25);
        } while (SystemClock.uptimeMillis() < deadline);
        assertEquals("Activity window focus", expected, focused.get());
    }
}
