package io.github.trmquang93.rustcanvas.plugin

import android.app.Activity
import android.app.Application
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.LifecycleRegistry
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.ArgumentCaptor
import org.mockito.Mockito

/** An Activity (and LifecycleOwner) in [state] whose `application` is [app]; Mockito inline mocks the final `getApplication`. */
private fun fakeActivity(state: Lifecycle.State, app: Application): Activity {
    val registry = LifecycleRegistry.createUnsafe(Mockito.mock(LifecycleOwner::class.java)).also { it.currentState = state }
    val activity = Mockito.mock(Activity::class.java, Mockito.withSettings().extraInterfaces(LifecycleOwner::class.java))
    Mockito.`when`(activity.application).thenReturn(app)
    Mockito.`when`((activity as LifecycleOwner).lifecycle).thenReturn(registry)
    return activity
}

/** An Application that keeps the one registered callback so a test can fire it. */
private fun fakeApp(): Pair<Application, () -> Application.ActivityLifecycleCallbacks> {
    val app = Mockito.mock(Application::class.java)
    val captor = ArgumentCaptor.forClass(Application.ActivityLifecycleCallbacks::class.java)
    return app to { Mockito.verify(app).registerActivityLifecycleCallbacks(captor.capture()); captor.value }
}

class LifecyclePluginTest {
    private val events = mutableListOf<String>()
    private val ctx = RustCanvasContext("lifecycle") { events += it.name }

    @Test fun coldStartAlreadyResumedSendsForegroundOnceFromStart() {
        val (app, cb) = fakeApp()
        LifecyclePlugin().start(RustCanvasEnv(fakeActivity(Lifecycle.State.RESUMED, app), ctx))
        assertEquals(listOf("Foreground"), events)
    }

    @Test fun notYetResumedSendsNothingFromStartThenOnResumeSendsForegroundOnce() {
        val (app, cb) = fakeApp()
        val activity = fakeActivity(Lifecycle.State.STARTED, app)
        LifecyclePlugin().start(RustCanvasEnv(activity, ctx))
        assertEquals(emptyList<String>(), events)
        cb().onActivityResumed(activity)
        assertEquals(listOf("Foreground"), events)
    }

    @Test fun warmBackgroundThenForegroundStillSent() {
        val (app, cb) = fakeApp()
        val activity = fakeActivity(Lifecycle.State.RESUMED, app)
        LifecyclePlugin().start(RustCanvasEnv(activity, ctx))
        events.clear()
        cb().onActivityStopped(activity)
        cb().onActivityResumed(activity)
        assertEquals(listOf("Background", "Foreground"), events)
    }
}
