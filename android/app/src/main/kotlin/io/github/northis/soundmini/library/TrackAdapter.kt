package io.github.northis.soundmini.library

import android.os.Build
import android.view.LayoutInflater
import android.view.View
import android.view.ViewGroup
import android.widget.BaseAdapter
import android.widget.TextView
import io.github.northis.soundmini.R
import io.github.northis.soundmini.api.Track
import io.github.northis.soundmini.cover.Covers
import io.github.northis.soundmini.player.clock

/** Rows of the track list. */
class TrackAdapter(private val covers: Covers) : BaseAdapter() {
    var tracks = emptyList<Track>()
        set(value) {
            field = value
            notifyDataSetChanged()
        }

    /** Id of the track that plays, or null. */
    var current: Long? = null
        set(value) {
            if (field == value) return
            field = value
            notifyDataSetChanged()
        }

    /** Ids of the tracks on the disk. */
    var cached = emptySet<Long>()
        set(value) {
            if (field == value) return
            field = value
            notifyDataSetChanged()
        }

    override fun getCount() = tracks.size

    override fun getItem(position: Int) = tracks[position]

    override fun getItemId(position: Int) = tracks[position].id

    override fun hasStableIds() = true

    override fun getView(position: Int, old: View?, parent: ViewGroup): View {
        val row = old ?: LayoutInflater.from(parent.context).inflate(R.layout.row_track, parent, false)
        val track = tracks[position]
        val isCurrent = track.id == current
        row.isActivated = isCurrent
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            row.stateDescription = if (isCurrent) row.context.getString(R.string.current_track) else null
        }
        row.findViewById<TextView>(R.id.title).text = track.title
        row.findViewById<TextView>(R.id.details).text = listOfNotNull(track.artist, track.album).joinToString(" · ")
        row.findViewById<TextView>(R.id.duration).text = track.durationMs?.let(::clock)
        row.findViewById<View>(R.id.cached).visibility = if (track.id in cached) View.VISIBLE else View.INVISIBLE
        covers.show(row.findViewById(R.id.cover), track.coverUrl, Covers.Size.THUMB)
        return row
    }
}
