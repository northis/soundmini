package io.github.northis.soundmini

/** A value that the screens follow. Main thread only. Remove a listener when its screen stops. */
class Observed<T>(initial: T) {
    private val listeners = mutableListOf<(T) -> Unit>()

    var value: T = initial
        set(value) {
            field = value
            listeners.toList().forEach { it(value) }
        }

    /** Call [listener] now and after each change. */
    fun observe(listener: (T) -> Unit) {
        listeners += listener
        listener(value)
    }

    fun remove(listener: (T) -> Unit) {
        listeners -= listener
    }
}
