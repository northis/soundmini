//! The playlists and tracks from the server, and the order of the track list.

use crate::api::{Playlist, Track};

#[derive(Default)]
pub(super) struct Catalog {
    playlists: Vec<Playlist>,
    /// Id of the open playlist, 0 before the first answer.
    playlist_id: i64,
    tracks: Vec<Track>,
    /// Indexes of `tracks` in the order of the list.
    order: Vec<usize>,
    /// The row that the keyboard acts on, as a track id.
    pub(super) selected: Option<i64>,
    pub(super) loaded: bool,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
}

impl Catalog {
    pub(super) fn new(playlist_id: i64) -> Catalog {
        Catalog {
            playlist_id,
            ..Default::default()
        }
    }

    pub(super) fn playlists(&self) -> &[Playlist] {
        &self.playlists
    }

    pub(super) fn playlist_id(&self) -> i64 {
        self.playlist_id
    }

    /// The open playlist.
    pub(super) fn playlist(&self) -> Option<&Playlist> {
        self.playlists.iter().find(|pl| pl.id == self.playlist_id)
    }

    /// Take the new list. When the open playlist is gone, open the synced one or
    /// the first one.
    pub(super) fn set_playlists(&mut self, playlists: Vec<Playlist>) {
        self.playlists = playlists;
        if self.playlists.is_empty() {
            self.loaded = true;
            self.clear_tracks();
        } else if self.playlist().is_none() {
            let synced = self.playlists.iter().find(|pl| pl.syncable);
            let fallback = synced.or_else(|| self.playlists.first());
            self.playlist_id = fallback.map_or(0, |pl| pl.id);
        }
    }

    /// Open another playlist. Its tracks come later.
    pub(super) fn open(&mut self, playlist_id: i64) {
        self.playlist_id = playlist_id;
        self.clear_tracks();
    }

    fn clear_tracks(&mut self) {
        self.tracks.clear();
        self.order.clear();
    }

    pub(super) fn set_tracks(&mut self, tracks: Vec<Track>, sort: &str, asc: bool) {
        self.tracks = tracks;
        self.sort(sort, asc);
    }

    pub(super) fn sort(&mut self, key: &str, asc: bool) {
        self.order = track_order(&self.tracks, key, asc);
    }

    /// Number of rows in the track list.
    pub(super) fn len(&self) -> usize {
        self.order.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// The track in a row of the list.
    pub(super) fn row(&self, index: usize) -> Option<&Track> {
        self.order.get(index).map(|&i| &self.tracks[i])
    }

    pub(super) fn track(&self, id: i64) -> Option<&Track> {
        self.tracks.iter().find(|track| track.id == id)
    }

    pub(super) fn row_of(&self, id: Option<i64>) -> Option<usize> {
        self.order
            .iter()
            .position(|&i| Some(self.tracks[i].id) == id)
    }

    pub(super) fn is_last(&self, id: i64) -> bool {
        self.order.last().is_some_and(|&i| self.tracks[i].id == id)
    }

    /// Id of the track to play after *current*, see `next_index`.
    pub(super) fn next(
        &self,
        current: Option<i64>,
        direction: i32,
        shuffle: Option<i32>,
    ) -> Option<i64> {
        if self.is_empty() {
            return None;
        }
        let next = next_index(self.row_of(current), self.len(), direction, shuffle);
        self.row(next).map(|track| track.id)
    }

    /// Move the selection by *step* rows and return the new row.
    pub(super) fn move_selection(&mut self, step: i32) -> Option<usize> {
        let last = self.len().checked_sub(1)?;
        let index = match self.row_of(self.selected) {
            Some(at) => (at as i32).saturating_add(step).clamp(0, last as i32) as usize,
            None if step == i32::MAX => last,
            None => 0,
        };
        self.selected = self.row(index).map(|track| track.id);
        Some(index)
    }
}

/// Track indexes in the order of the list.
fn track_order(tracks: &[Track], key: &str, asc: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&tracks[a], &tracks[b]);
        let ord = match key {
            "title" => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            "artist" => a.artist.to_lowercase().cmp(&b.artist.to_lowercase()),
            _ => a.number.cmp(&b.number),
        };
        if asc {
            ord
        } else {
            ord.reverse()
        }
    });
    order
}

/// Place in the list of the track to play after *current*. *shuffle* is a random
/// number: with it the next track is any one but the current. *len* is not 0.
fn next_index(current: Option<usize>, len: usize, direction: i32, shuffle: Option<i32>) -> usize {
    let len = len as i32;
    let next = match (current, shuffle) {
        (Some(index), Some(random)) if direction > 0 && len > 1 => {
            (index as i32 + 1 + random % (len - 1)) % len
        }
        (Some(index), _) => (index as i32 + direction + len) % len,
        (None, _) => 0,
    };
    next as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist(id: i64, syncable: bool) -> Playlist {
        Playlist {
            id,
            syncable,
            ..Default::default()
        }
    }

    /// Tracks 1, 2 and 3 in the reverse order.
    fn catalog() -> Catalog {
        let tracks = [1, 2, 3].map(|id| Track {
            id,
            number: id,
            ..Default::default()
        });
        let mut catalog = Catalog::new(1);
        catalog.set_tracks(tracks.to_vec(), "number", false);
        catalog
    }

    // Catches: a case-sensitive sort, and a wrong order of equal keys.
    #[test]
    fn tracks_sort_by_the_chosen_column_and_keep_the_order_of_equal_ones() {
        let track = |number, title: &str, artist: &str| Track {
            number,
            title: title.to_string(),
            artist: artist.to_string(),
            ..Default::default()
        };
        let tracks = [
            track(3, "весна", "B"),
            track(1, "Arc", "a"),
            track(2, "Бор", "b"),
        ];
        assert_eq!(track_order(&tracks, "number", true), [1, 2, 0]);
        assert_eq!(track_order(&tracks, "number", false), [0, 2, 1]);
        assert_eq!(track_order(&tracks, "title", true), [1, 2, 0]);
        assert_eq!(track_order(&tracks, "artist", true), [1, 0, 2]);
        assert_eq!(track_order(&tracks, "artist", false), [0, 2, 1]);
    }

    #[test]
    fn the_next_track_wraps_and_shuffle_never_repeats_the_current_one() {
        assert_eq!(next_index(None, 3, -1, None), 0);
        assert_eq!(next_index(Some(2), 3, 1, None), 0);
        assert_eq!(next_index(Some(0), 3, -1, None), 2);
        for random in 0..10 {
            assert_ne!(next_index(Some(1), 3, 1, Some(random)), 1);
            // Back goes back also in shuffle.
            assert_eq!(next_index(Some(1), 3, -1, Some(random)), 0);
            assert_eq!(next_index(Some(0), 1, 1, Some(random)), 0);
        }
    }

    // Catches: an empty screen after the open playlist is deleted on the server.
    #[test]
    fn a_missing_playlist_is_replaced_by_the_synced_or_the_first_one() {
        let mut catalog = Catalog::new(2);
        catalog.set_playlists(vec![playlist(1, true), playlist(2, false)]);
        assert_eq!(catalog.playlist_id(), 2);
        catalog.set_playlists(vec![playlist(3, false), playlist(4, true)]);
        assert_eq!(catalog.playlist_id(), 4);
        catalog.set_playlists(vec![playlist(5, false), playlist(6, false)]);
        assert_eq!(catalog.playlist_id(), 5);
    }

    #[test]
    fn a_library_without_playlists_is_loaded_and_empty() {
        let mut catalog = catalog();
        catalog.set_playlists(Vec::new());
        assert!(catalog.loaded && catalog.is_empty());
        assert_eq!(catalog.next(None, 1, None), None);
        assert_eq!(catalog.move_selection(1), None);
    }

    #[test]
    fn the_next_track_follows_the_order_of_the_list() {
        let catalog = catalog();
        assert_eq!(catalog.next(Some(3), 1, None), Some(2));
        assert_eq!(catalog.next(Some(1), 1, None), Some(3));
        // The current track is not in the list: start from the top.
        assert_eq!(catalog.next(Some(9), 1, None), Some(3));
        assert!(catalog.is_last(1) && !catalog.is_last(3));
    }

    #[test]
    fn the_selection_moves_by_rows_and_stops_at_the_ends() {
        let mut catalog = catalog();
        // The End key without a selection goes to the last row.
        assert_eq!(catalog.move_selection(i32::MAX), Some(2));
        assert_eq!(catalog.selected, Some(1));
        assert_eq!(catalog.move_selection(1), Some(2));
        assert_eq!(catalog.move_selection(-i32::MAX), Some(0));
        assert_eq!(catalog.selected, Some(3));
        catalog.selected = None;
        assert_eq!(catalog.move_selection(-1), Some(0));
    }
}
