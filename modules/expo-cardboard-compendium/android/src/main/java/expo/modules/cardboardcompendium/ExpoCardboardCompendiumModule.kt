package expo.modules.cardboardcompendium

import expo.modules.kotlin.Promise
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import android.os.Process
import java.util.concurrent.Executors
import java.util.concurrent.ThreadFactory

class ExpoCardboardCompendiumModule : Module() {
  // A plain AsyncFunction runs on the module's single queue, so ONE long call (an 80 s dataset patch in the slbop 0.46.0 log) made every
  // other call wait behind it, including the stateless file helpers that take no engine lock. Calls run on their own threads instead;
  // the engine still serialises the calls that need it behind its own lock (see ffi.rs).
  //
  // 0.0.16-2: the pool's threads run at a lower priority than the app's JS and UI threads. A sync (decode, patch, 8-thread block
  // encode) otherwise competes with them for every core, and slbop's device logs showed multi-second JS-thread stalls and UI frame
  // gaps while it ran. Threads the engine spawns inherit this priority. 8 is deliberately just under THREAD_PRIORITY_BACKGROUND (10):
  // from 10 up Android moves a thread into the background cpuset/cgroup, which would slow the native work several times over.
  private val pool = Executors.newCachedThreadPool(ThreadFactory { r ->
    Thread {
      try { Process.setThreadPriority(NATIVE_THREAD_PRIORITY) } catch (_: Throwable) { /* keep the default priority */ }
      r.run()
    }.apply { name = "coqe-call"; isDaemon = true }
  })

  private companion object {
    const val NATIVE_THREAD_PRIORITY = 8
  }

  override fun definition() = ModuleDefinition {
    Name("ExpoCardboardCompendium")
    AsyncFunction("call") { method: String, args: String, promise: Promise ->
      pool.execute {
        try {
          promise.resolve(Native.call(method, args))
        } catch (e: Throwable) {
          promise.reject("ERR_ENGINE_CALL", e.message ?: "engine call failed", e)
        }
      }
    }
  }
}
