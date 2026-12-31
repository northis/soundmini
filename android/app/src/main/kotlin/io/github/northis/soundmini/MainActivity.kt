package io.github.northis.soundmini

import android.Manifest
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.Menu
import android.view.View
import android.widget.AbsListView
import android.widget.ImageButton
import android.widget.ListView
import android.widget.PopupMenu
import android.widget.TextView
import io.github.northis.soundmini.api.Playlist
import io.github.northis.soundmini.api.Track
import io.github.northis.soundmini.api.UnauthorizedException
import io.github.northis.soundmini.library.Banner
import io.github.northis.soundmini.library.SortBy
import io.github.northis.soundmini.library.SyncState
import io.github.northis.soundmini.library.TrackAdapter
import io.github.northis.soundmini.library.choosePlaylist
import io.github.northis.soundmini.library.sorted
import io.github.northis.soundmini.log.EventLog
import io.github.northis.soundmini.login.LoginActivity
import io.github.northis.soundmini.player.PlaybackCommands
import io.github.northis.soundmini.player.PlaybackService
import io.github.northis.soundmini.player.PlayerActivity
import io.github.northis.soundmini.player.PlayerBar
import io.github.northis.soundmini.player.PlayerState
import io.github.northis.soundmini.settings.Background
import io.github.northis.soundmini.settings.SettingsActivity
import io.github.northis.soundmini.settings.Theme
import io.github.northis.soundmini.settings.background
import io.github.northis.soundmini.settings.explainBackground
import io.github.northis.soundmini.update.UpdateNotice
import io.github.northis.soundmini.update.UpdateState
import io.github.northis.soundmini.update.Updater
import io.github.northis.soundmini.update.describe
import java.util.concurrent.Executors

/** The tracks of a playlist, with the player bar under them. */
class MainActivity : Screen() {
    // A slow answer for one playlist must not hold up another one.
    private val worker = Executors.newCachedThreadPool()
    private var playlists = emptyList<Playlist>()

    /** Id of the open playlist, null before the first answer. */
    private var opened: Long? = null

    /** Grows with each load, so that late answers are dropped. */
    private var request = 0
    private var finishedSync: SyncState? = null

    /** Text resource of what is wrong with the list, or null. */
    private var notice: Int? = null

    private lateinit var adapter: TrackAdapter
    private lateinit var list: ListView
    private lateinit var bar: PlayerBar
    private lateinit var banner: Banner

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        if (app.settings.address.isEmpty()) {
            startActivity(LoginActivity.intent(this))
            finish()
            return
        }
        setContentView(R.layout.activity_main)
        opened = state?.getLong(PLAYLIST)?.takeIf { it > 0 } ?: app.playback.value?.playlist ?: app.settings.playlist
        adapter = TrackAdapter(app.covers)
        list = findViewById(R.id.tracks)
        list.emptyView = findViewById(R.id.empty)
        list.adapter = adapter
        list.setOnItemClickListener { _, _, row, _ -> press(adapter.tracks[row]) }
        val jump = findViewById<View>(R.id.jump)
        jump.setOnClickListener { scrollToCurrent() }
        list.setOnScrollListener(object : AbsListView.OnScrollListener {
            override fun onScrollStateChanged(view: AbsListView, state: Int) = Unit

            // The list calls this also after each change of its rows.
            override fun onScroll(view: AbsListView, first: Int, visible: Int, total: Int) {
                jump.visibility = if (isCurrentHidden()) View.VISIBLE else View.INVISIBLE
            }
        })
        bar = PlayerBar(findViewById(R.id.player_bar), app)
        banner = Banner(findViewById(R.id.banner)) {
            notice = null
            app.sync.state.value = null
        }
        findViewById<View>(R.id.playlist).setOnClickListener { choosePlaylist() }
        findViewById<View>(R.id.sync).setOnClickListener { startSync() }
        findViewById<View>(R.id.refresh).setOnClickListener { load(fromDisk = false) }
        findViewById<View>(R.id.retry).setOnClickListener { load(fromDisk = false) }
        findViewById<View>(R.id.sort).setOnClickListener(::chooseSort)
        findViewById<View>(R.id.settings).setOnClickListener {
            startActivity(Intent(this, SettingsActivity::class.java))
        }
        val theme = findViewById<ImageButton>(R.id.theme)
        theme.setImageResource(if (isDark) R.drawable.ic_sun else R.drawable.ic_moon)
        theme.contentDescription = getString(if (isDark) R.string.theme_light else R.string.theme_dark)
        theme.setOnClickListener {
            app.settings.theme = if (isDark) Theme.LIGHT else Theme.DARK
            recreate()
        }
        findViewById<View>(R.id.update).setOnClickListener { app.updater.install(this) }
        load(fromDisk = true)
        if (state == null) playOn(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        playOn(intent)
    }

    /** The user pressed the notification of a new version that interrupted the music. */
    private fun playOn(intent: Intent) {
        if (intent.getBooleanExtra(PLAY_ON, false)) startForegroundService(PlaybackCommands.resume(this))
        intent.removeExtra(PLAY_ON)
    }

    override fun onStart() {
        super.onStart()
        app.playback.observe(showPlayback)
        app.sync.state.observe(showSync)
        app.updater.state.observe(showUpdate)
        app.updater.checkIfDue()
        UpdateNotice.opened(app)
    }

    override fun onStop() {
        app.playback.remove(showPlayback)
        app.sync.state.remove(showSync)
        app.updater.state.remove(showUpdate)
        bar.stop()
        super.onStop()
    }

    override fun onSaveInstanceState(state: Bundle) {
        super.onSaveInstanceState(state)
        opened?.let { state.putLong(PLAYLIST, it) }
    }

    override fun onDestroy() {
        worker.shutdownNow()
        super.onDestroy()
    }

    /** Show the saved lists at once when [fromDisk], then those of the server. */
    private fun load(fromDisk: Boolean) {
        val library = app.library(app.api() ?: return)
        val current = ++request
        val wanted = opened
        if (adapter.isEmpty) showMessage(getString(R.string.loading), canRetry = false)
        worker.execute {
            if (fromDisk) {
                val saved = library.savedPlaylists().orEmpty()
                val playlist = choosePlaylist(saved, wanted)
                val tracks = playlist?.let { library.savedTracks(it.id) }
                if (tracks != null) onScreen(current) { show(saved, playlist, tracks) }
            }
            val result = runCatching {
                val found = library.playlists()
                val playlist = choosePlaylist(found, wanted)
                Triple(found, playlist, playlist?.let { library.tracks(it.id) }.orEmpty())
            }
            onScreen(current) {
                result.onSuccess { (found, playlist, tracks) ->
                    EventLog.write("library: ${found.size} playlists, ${tracks.size} tracks")
                    notice = null
                    showBanner()
                    show(found, playlist, tracks)
                    askForNotifications()
                    if (app.playback.value.isFrom(playlist)) startService(PlaybackCommands.listChanged(this))
                }.onFailure(::failed)
            }
        }
    }

    private fun onScreen(current: Int, action: () -> Unit) = runOnUiThread {
        if (!isDestroyed && current == request) action()
    }

    private fun show(found: List<Playlist>, playlist: Playlist?, tracks: List<Track>) {
        val first = adapter.isEmpty
        playlists = found
        opened = playlist?.id
        findViewById<TextView>(R.id.playlist).text = playlist?.name ?: getString(R.string.app_name)
        findViewById<View>(R.id.sync).visibility = if (playlist?.canSync == true) View.VISIBLE else View.GONE
        adapter.tracks = inOrder(tracks)
        val message = if (playlist == null) R.string.library_empty else R.string.playlist_empty
        showMessage(getString(message), canRetry = false)
        if (playlist != null) offerToPlay(playlist.id)
        showPlayback(app.playback.value)
        if (first) scrollToCurrent()
    }

    /** For the news about versions. The controls of the music do not need it. */
    private fun askForNotifications() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        if (!Updater.isEnabled || app.settings.notificationsAsked) return
        app.settings.notificationsAsked = true
        requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
    }

    private val showUpdate: (UpdateState) -> Unit = { state ->
        val row = findViewById<TextView>(R.id.update)
        row.visibility = if (state.available == null) View.GONE else View.VISIBLE
        row.text = describe(state, this)
    }

    private fun failed(error: Throwable) {
        EventLog.write("library: cannot load: $error")
        if (error is UnauthorizedException) {
            // The music goes on from the cache.
            app.tokens.clear()
            startActivity(LoginActivity.intent(this, expired = true))
        }
        if (adapter.isEmpty) {
            showMessage(getString(R.string.library_failed, error.message.orEmpty()), canRetry = true)
        } else {
            notice = if (error is UnauthorizedException) R.string.login_expired else R.string.saved_list
            showBanner()
        }
    }

    private fun showMessage(text: String, canRetry: Boolean) {
        findViewById<TextView>(R.id.empty_text).text = text
        findViewById<View>(R.id.retry).visibility = if (canRetry) View.VISIBLE else View.GONE
    }

    /** While nothing plays, Play goes on with the open playlist from its last place. */
    private fun offerToPlay(playlist: Long) {
        val state = app.playback.value
        if (state?.wanted == true || state?.playlist == playlist || adapter.isEmpty) return
        // Without a state the service can be loading the list right now.
        if (state?.active == true) stopService(Intent(this, PlaybackService::class.java))
        val saved = app.settings.position(playlist)
        val track = adapter.tracks.find { it.id == saved?.track }
        app.settings.playlist = playlist
        app.playback.value = PlayerState(
            playlist,
            track ?: adapter.tracks.first(),
            position = if (track == null || saved == null) 0 else saved.ms,
        )
    }

    private fun scrollToCurrent() {
        val row = currentRow()
        if (row < 0) return
        // Stops a fling, which would carry the list away again.
        list.smoothScrollBy(0, 0)
        list.setSelectionFromTop(row, resources.displayMetrics.heightPixels / 4)
    }

    /** The current track is in the list, but not fully on the screen. */
    private fun isCurrentHidden(): Boolean {
        val row = currentRow()
        if (row < 0) return false
        val view = list.getChildAt(row - list.firstVisiblePosition) ?: return true
        return view.top < 0 || view.bottom > list.height
    }

    private fun currentRow() = adapter.tracks.indexOfFirst { it.id == adapter.current }

    private val showPlayback: (PlayerState?) -> Unit = { state ->
        bar.show(state)
        adapter.current = state?.takeIf { it.playlist == opened }?.track?.id
        if (state?.wanted == true && !app.settings.backgroundExplained && background() != Background.ALLOWED) {
            app.settings.backgroundExplained = true
            explainBackground()
        }
        val tracks = adapter.tracks
        worker.execute {
            val cached = tracks.filter { app.cache.find(it) != null }.map { it.id }.toSet()
            runOnUiThread {
                if (tracks === adapter.tracks) adapter.cached = cached
                bar.refresh()
            }
        }
    }

    private val showSync: (SyncState?) -> Unit = { state ->
        showBanner()
        if (state != null) follow(state)
    }

    /** A sync goes first, then what is wrong with the list. */
    private fun showBanner() {
        val sync = app.sync.state.value
        val notice = notice
        when {
            sync != null -> banner.show(sync.job)
            notice != null -> banner.show(notice)
            else -> banner.hide()
        }
    }

    private fun follow(state: SyncState) {
        if (state.unauthorized) {
            app.sync.state.value = null
            failed(UnauthorizedException())
            return
        }
        if (state.job.running || state.job.error != null || state === finishedSync) return
        finishedSync = state
        list.postDelayed({ if (app.sync.state.value === state) app.sync.state.value = null }, SYNC_DONE_SHOWN)
        load(fromDisk = false)
    }

    private fun startSync() {
        app.sync.start(app.api() ?: return, opened ?: return)
    }

    private fun press(track: Track) {
        val state = app.playback.value
        when {
            state?.playlist != opened || state?.track?.id != track.id ->
                startForegroundService(PlaybackCommands.play(this, opened ?: return, track.id))
            state.wanted -> startActivity(Intent(this, PlayerActivity::class.java))
            else -> startForegroundService(PlaybackCommands.toggle(this))
        }
    }

    private fun choosePlaylist() {
        val names = playlists.map { getString(R.string.playlist_row, it.name, it.trackCount) }
        val selected = playlists.indexOfFirst { it.id == opened }
        AlertDialog.Builder(this)
            .setTitle(R.string.choose_playlist)
            .setSingleChoiceItems(names.toTypedArray(), selected) { dialog, index ->
                dialog.dismiss()
                if (index != selected) open(playlists[index])
            }
            .show()
    }

    private fun open(playlist: Playlist) {
        opened = playlist.id
        adapter.tracks = emptyList()
        findViewById<TextView>(R.id.playlist).text = playlist.name
        load(fromDisk = true)
    }

    private fun chooseSort(button: View) {
        val settings = app.settings
        val names = listOf(R.string.sort_number, R.string.sort_title, R.string.sort_artist)
        val popup = PopupMenu(this, button)
        names.forEachIndexed { index, name ->
            popup.menu.add(SORT_GROUP, index, Menu.NONE, name).isChecked = index == settings.sortBy.ordinal
        }
        popup.menu.setGroupCheckable(SORT_GROUP, true, true)
        val descending = popup.menu.add(Menu.NONE, names.size, Menu.NONE, R.string.sort_descending)
        descending.setCheckable(true).isChecked = settings.descending
        popup.setOnMenuItemClickListener { item ->
            if (item === descending) {
                settings.descending = !settings.descending
            } else {
                settings.sortBy = SortBy.entries[item.itemId]
            }
            adapter.tracks = inOrder(adapter.tracks)
            scrollToCurrent()
            if (app.playback.value.isFrom(opened)) startService(PlaybackCommands.listChanged(this))
            true
        }
        popup.show()
    }

    private fun inOrder(tracks: List<Track>) = sorted(tracks, app.settings.sortBy, app.settings.descending)

    private fun PlayerState?.isFrom(playlist: Playlist?) = isFrom(playlist?.id)

    /** The service plays this playlist, so it must know about a change of the list. */
    private fun PlayerState?.isFrom(playlist: Long?) = this != null && active && this.playlist == playlist

    companion object {
        private const val PLAYLIST = "playlist"
        private const val PLAY_ON = "play_on"
        private const val SORT_GROUP = 1
        private const val SYNC_DONE_SHOWN = 8_000L

        /** Opens the list, and goes on with the music when [playOn]. */
        fun intent(context: Context, playOn: Boolean): Intent =
            Intent(context, MainActivity::class.java).putExtra(PLAY_ON, playOn)
    }
}
