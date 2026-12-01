//! Playback state: the queue, shuffle/repeat, and what is current. Pure
//! logic (ported from TubeFast's player state); the audio device lives in
//! `audio::Player`; UI-facing helpers on `FastubeApp` connect the two, so
//! this stays testable headless.

use std::ops::Not;

use fastube_core::models::Track;

/// What happens after a track ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// Where the current queue came from. The search page's live play/pause
/// buttons compare this tag for artist, album and playlist targets (a
/// song target compares the video id), so the pause glyph shows exactly
/// while that card's own playback is on. Every queue replacement sets
/// it: a song click tags the video, a fetched collection tags its
/// origin.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum PlayOrigin {
    /// No queue has been started yet.
    #[default]
    None,
    /// A single track queue: a song row, the best-result song card, or
    /// the player bar's fallback. The value is the video id.
    Song(String),
    /// The queue is an artist's top songs; the value is the channel id.
    Artist(String),
    /// The queue is an album's tracks; the value is the release browse id.
    Album(String),
    /// The queue is a playlist's tracks; the value is the playlist id.
    Playlist(String),
}

impl PlayOrigin {
    /// The id the origin names, when there is one.
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Song(id) | Self::Artist(id) | Self::Album(id) | Self::Playlist(id) => Some(id),
        }
    }
}

#[derive(Default)]
pub struct PlayerState {
    /// The playback queue; `current` indexes into it.
    pub queue: Vec<Track>,
    pub current: Option<usize>,
    pub repeat: Repeat,
    /// Shuffle: `order` holds shuffled indices into `queue`.
    pub shuffle: bool,
    order: Vec<usize>,
    /// What the queue came from (the search cards' live-button target).
    pub origin: PlayOrigin,
    /// Resolved stream URLs by video id (yt-dlp answers expire; a re-resolve
    /// on failure refreshes them).
    pub resolved: std::collections::HashMap<String, ResolvedTrack>,
    /// Video ids the playing item was already resolved for, so a drained
    /// sink advances instead of replaying.
    played_once: std::collections::HashSet<String>,
}

/// A resolved stream URL with its fetch time.
#[derive(Clone, Debug)]
pub struct ResolvedTrack {
    pub stream_url: String,
    pub title: String,
    pub author: String,
    pub duration_secs: u64,
}

impl PlayerState {
    /// The track that should be audible right now.
    pub fn current_track(&self) -> Option<&Track> {
        self.queue.get(*self.current.as_ref()?)
    }

    /// Replaces the queue and starts at `index`.
    pub fn play_all(&mut self, tracks: Vec<Track>, start: usize) {
        self.queue = tracks;
        self.current = self
            .queue
            .is_empty()
            .not()
            .then_some(start.min(self.queue.len() - 1));
        self.rebuild_order();
        self.played_once.clear();
    }

    /// Appends to the queue; plays immediately when nothing is current.
    pub fn enqueue(&mut self, track: Track) -> bool {
        let was_empty = self.queue.is_empty();
        self.queue.push(track);
        self.rebuild_order();
        if was_empty {
            self.current = Some(0);
            self.played_once.clear();
            return true;
        }
        false
    }

    /// Removes a queued track by index (queue drawer delete, a later
    /// milestone).
    pub fn remove(&mut self, index: usize) {
        if index >= self.queue.len() {
            return;
        }
        self.queue.remove(index);
        self.order.retain(|&i| i != index);
        self.order = self
            .order
            .iter()
            .map(|&i| if i > index { i - 1 } else { i })
            .collect();
        match self.current {
            Some(c) if c == index => self.current = None, // died with the row
            Some(c) if c > index => self.current = Some(c - 1),
            _ => {}
        }
    }

    pub fn clear(&mut self) {
        self.queue.clear();
        self.order.clear();
        self.current = None;
        self.origin = PlayOrigin::None;
        self.played_once.clear();
    }

    /// The next queue index under the current shuffle/repeat mode. `None`
    /// ends the queue (repeat off + the last track finished).
    pub fn advance_from(&mut self, finished: Option<usize>) -> Option<usize> {
        let current = finished.or(self.current)?;
        match self.repeat {
            Repeat::One => Some(current),
            Repeat::All => Some(self.next_index(current)),
            Repeat::Off => {
                let pos = self
                    .order
                    .iter()
                    .position(|&i| i == current)
                    .unwrap_or(self.order.len() - 1);
                (pos + 1 < self.order.len()).then(|| self.order[pos + 1])
            }
        }
    }

    fn next_index(&self, from: usize) -> usize {
        if self.order.len() < 2 {
            return 0;
        }
        let pos = self
            .order
            .iter()
            .position(|&i| i == from)
            .unwrap_or(self.order.len() - 1);
        (pos + 1) % self.order.len()
    }

    /// Steps back one track (shuffle-aware).
    pub fn previous_index(&self) -> Option<usize> {
        let from = self.current?;
        if self.order.len() < 2 {
            return Some(from);
        }
        let pos = self.order.iter().position(|&i| i == from)?;
        let prev = (pos + self.order.len() - 1) % self.order.len();
        Some(self.order[prev])
    }

    /// Marks the current track played (drained sink auto-advance uses it).
    pub fn mark_played(&mut self, video_id: &str) {
        self.played_once.insert(video_id.to_owned());
    }

    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        self.rebuild_order();
    }

    fn rebuild_order(&mut self) {
        let mut indices: Vec<usize> = (0..self.queue.len()).collect();
        if self.shuffle && !indices.is_empty() {
            // Deterministic shuffle seeded from the queue contents, so
            // tests stay reproducible; a fresh queue reshuffles.
            let mut seed: u64 = self
                .queue
                .iter()
                .map(|t| t.video_id.bytes().map(u64::from).sum::<u64>())
                .sum();
            for i in (1..indices.len()).rev() {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let j = (seed >> 33) as usize % (i + 1);
                indices.swap(i, j);
            }
            // Keep the current track first when reshuffling mid-playback.
            if let Some(c) = self.current
                && let Some(pos) = indices.iter().position(|&i| i == c)
            {
                indices.swap(0, pos);
            }
        }
        self.order = indices;
    }

    /// Playback order (shuffled or straight).
    pub fn order(&self) -> &[usize] {
        &self.order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Track {
        Track {
            video_id: id.to_owned(),
            title: format!("Track {id}"),
            author: "Artist".into(),
            duration_secs: 180,
            thumbnail_url: None,
            is_music: true,
            is_episode: false,
            album_id: None,
            artist_id: None,
            album: None,
        }
    }

    #[test]
    fn play_all_then_advance_in_order() {
        let mut state = PlayerState::default();
        state.play_all(vec![track("a"), track("b"), track("c")], 0);
        assert_eq!(state.current_track().unwrap().video_id, "a");
        assert_eq!(state.advance_from(None), Some(1));
        state.current = Some(1);
        assert_eq!(state.advance_from(None), Some(2));
    }

    #[test]
    fn repeat_one_stays_put() {
        let mut state = PlayerState::default();
        state.play_all(vec![track("a"), track("b")], 0);
        state.repeat = Repeat::One;
        assert_eq!(state.advance_from(None), Some(0));
    }

    #[test]
    fn repeat_all_wraps() {
        let mut state = PlayerState::default();
        state.play_all(vec![track("a"), track("b")], 1);
        state.repeat = Repeat::All;
        state.current = Some(1);
        assert_eq!(state.advance_from(None), Some(0));
    }

    #[test]
    fn repeat_off_ends_after_the_last_track() {
        let mut state = PlayerState::default();
        state.play_all(vec![track("a"), track("b")], 1);
        assert_eq!(state.advance_from(None), None);
    }

    #[test]
    fn enqueue_on_empty_starts_playing() {
        let mut state = PlayerState::default();
        assert!(state.enqueue(track("x")));
        assert_eq!(state.current, Some(0));
        assert!(!state.enqueue(track("y")));
        assert_eq!(state.current, Some(0));
    }

    #[test]
    fn remove_keeps_current_pointing_at_the_same_track() {
        let mut state = PlayerState::default();
        state.play_all(vec![track("a"), track("b"), track("c")], 2);
        state.remove(0);
        assert_eq!(state.current, Some(1));
        assert_eq!(state.current_track().unwrap().video_id, "c");
        state.remove(1);
        assert_eq!(state.current, None);
    }

    #[test]
    fn shuffle_keeps_current_first_and_covers_everything() {
        let mut state = PlayerState::default();
        state.play_all(vec![track("a"), track("b"), track("c"), track("d")], 2);
        state.toggle_shuffle();
        let order = state.order().to_vec();
        assert_eq!(order.len(), 4);
        let mut seen = order.clone();
        seen.sort();
        assert_eq!(seen, vec![0, 1, 2, 3], "a permutation");
        assert_eq!(order[0], 2, "current track leads the shuffle");
    }

    #[test]
    fn previous_steps_back_straight() {
        let mut state = PlayerState::default();
        state.play_all(vec![track("a"), track("b"), track("c")], 1);
        assert_eq!(state.previous_index(), Some(0));
    }

    /// The origin tag names the queue's source, and clearing the queue
    /// drops it (nothing is playing, no card may claim "pause").
    #[test]
    fn the_origin_tag_travels_with_the_queue() {
        let mut state = PlayerState::default();
        assert_eq!(state.origin, PlayOrigin::None);
        state.origin = PlayOrigin::Artist("UCabc".into());
        state.play_all(vec![track("a")], 0);
        assert_eq!(state.origin, PlayOrigin::Artist("UCabc".into()));
        assert_eq!(state.origin.id(), Some("UCabc"));
        state.clear();
        assert_eq!(state.origin, PlayOrigin::None);
    }
}
