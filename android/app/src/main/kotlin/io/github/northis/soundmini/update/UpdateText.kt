package io.github.northis.soundmini.update

import android.content.Context
import io.github.northis.soundmini.R

/** What the list and the settings say about the update. */
internal fun describe(state: UpdateState, context: Context): String {
    val version = state.available?.version
    return when {
        state.step == UpdateState.Step.CHECKING -> context.getString(R.string.update_checking)
        state.step == UpdateState.Step.DOWNLOADING -> context.getString(R.string.update_downloading)
        state.error != null -> context.getString(state.error)
        version != null -> context.getString(R.string.update_to, version)
        state.checked -> context.getString(R.string.update_none)
        else -> context.getString(R.string.update_check)
    }
}
