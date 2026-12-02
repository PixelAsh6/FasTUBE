//! The play queue: its songs, the one playing, repeat, shuffle, and the songs of a
//! playlist still coming in. Only the state: the app starts the songs these pick, prefetches,
//! and asks for radio.

use crate::model::Track;

#[derive(Clone, Copy, PartialEq)]
pub enum Repeat {
    Off,
    All,
    One,
}

impl Repeat {
    /// Where a Repeat button goes next: off, all, one, off.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// A playlist's load whose next pages also go to the queue (mixed into what's still to
/// come while shuffle is on). `ran_out`: playback reached the end of what had come, and
/// carries on when more does (or the load ends).
#[derive(Clone)]
pub struct QueueFill {
    pub id: String,
    pub load: u64,
    pub ran_out: bool,
}

/// More of a playlist joined the queue.
pub struct Filled {
    /// Playback was waiting for it: go on to the next song.
    pub ran_out: bool,
    /// The song playing was the last one before.
    pub was_at_end: bool,
}

pub struct Queue {
    pub tracks: Vec<Track>,
    /// Songs that joined after it started (autoplay's, Play next, Add to queue): while one
    /// plays, it isn't the album or playlist it was started from that's playing.
    elsewhere: std::collections::HashSet<String>,
    /// The song playing (or paused, or loading).
    pub index: Option<usize>,
    pub repeat: Repeat,
    /// Shuffle is on: the songs' ids in the order they had, to go back to when it's off.
    /// A new queue starts with it off.
    unshuffled: Option<Vec<String>>,
    /// The queue is a playlist played while its songs were still coming in: the rest
    /// join the queue as they arrive.
    pub fill: Option<QueueFill>,
    /// Explicit songs are hidden: none join, and a queue started with some leaves them out.
    pub hide_explicit: bool,
    /// The songs that played before the current one, most recent first. Clicking one
    /// plays it, trading places with the song it replaced.
    pub history: Vec<Track>,
    /// Songs that came with the playlist being filled (the "rest of the songs"): the
    /// user's own queue ends before them, so Add to queue lands there, not at the
    /// very end.
    from_fill: std::collections::HashSet<String>,
    /// Smart shuffle's songs mixed in since shuffle went on (see `mix_in`).
    mixed: std::collections::HashSet<String>,
}

/// How many past songs the history keeps.
pub const HISTORY_CAP: usize = 200;

/// Smart shuffle mixes one song in after every this many.
const MIX_EVERY: usize = 3;

/// The queue as it was before a removal or a clear, for Undo: it comes back only onto
/// the queue that change left, untouched since.
pub struct Saved {
    tracks: Vec<Track>,
    elsewhere: std::collections::HashSet<String>,
    /// The playlist's own songs (see `Queue::from_fill`).
    from_fill: std::collections::HashSet<String>,
    index: Option<usize>,
    fill: Option<QueueFill>,
    /// Shuffle as it was: the order to go back to.
    unshuffled: Option<Vec<String>>,
    /// What the change left: its songs and the one playing.
    left: (Vec<String>, Option<usize>),
    /// Pages of the playlist it was filling from that came in since (and whether more
    /// were to come): they join it as it comes back.
    pages: Vec<(Vec<Track>, bool)>,
}

/// How many songs before and after the current one a saved session keeps: liked-songs
/// queues can run to 1000+ songs.
const SAVED_BEFORE: usize = 50;
const SAVED_AFTER: usize = 150;

impl Queue {
    pub fn new(repeat: Repeat) -> Self {
        Self {
            tracks: Vec::new(),
            elsewhere: Default::default(),
            from_fill: Default::default(),
            index: None,
            repeat,
            unshuffled: None,
            fill: None,
            hide_explicit: false,
            history: Vec::new(),
            mixed: Default::default(),
        }
    }

    pub fn shuffled(&self) -> bool {
        self.unshuffled.is_some()
    }

    /// Shuffle off, leaving the songs as they are.
    pub fn clear_shuffle(&mut self) {
        self.unshuffled = None;
        self.mixed.clear();
    }

    pub fn current(&self) -> Option<&Track> {
        self.index.and_then(|i| self.tracks.get(i))
    }

    /// The song playing joined after the queue started, rather than being what it was
    /// started with.
    pub fn plays_elsewhere(&self) -> bool {
        self.current()
            .is_some_and(|t| self.elsewhere.contains(&t.id))
    }

    fn note_added(&mut self, id: &str) {
        if !self.tracks.iter().any(|t| t.id == id) {
            self.elsewhere.insert(id.to_owned());
        }
    }

    /// The song playing is the last one.
    pub fn at_end(&self) -> bool {
        self.index.is_some_and(|i| i + 1 >= self.tracks.len())
    }

    /// The song playing goes to the top of the history: it's about to stop being the
    /// current one. Nothing happens without a song playing.
    pub fn retire_current(&mut self) {
        let Some(t) = self.current().cloned() else {
            return;
        };
        self.history.insert(0, t);
        self.history.truncate(HISTORY_CAP);
    }

    /// The clicked history song takes the current slot (and plays); the song that
    /// played joins the history in its place. Nothing changes with nothing playing.
    pub fn play_history(&mut self, i: usize) -> Option<Track> {
        let clicked = self.history.get(i)?.clone();
        let old = self.current()?.clone();
        let idx = self.index?;
        self.history[i] = old;
        self.tracks[idx] = clicked.clone();
        Some(clicked)
    }

    /// Play `tracks` from `start`; `fill`: a playlist still coming in, whose other songs
    /// follow. False (and nothing changes) when there are none. With explicit songs hidden
    /// they're left out, and an explicit `start` plays the next song that isn't.
    pub fn replace(
        &mut self,
        mut tracks: Vec<Track>,
        mut start: usize,
        fill: Option<QueueFill>,
    ) -> bool {
        if self.hide_explicit {
            start = tracks.iter().take(start).filter(|t| !t.explicit).count();
            tracks.retain(|t| !t.explicit);
        }
        if tracks.is_empty() {
            return false;
        }
        self.fill = fill;
        self.retire_current();
        self.index = Some(start.min(tracks.len() - 1));
        self.tracks = tracks;
        self.elsewhere.clear();
        self.unshuffled = None;
        self.mixed.clear();
        // What the list brought counts as its rest, past which the user's own queue
        // ends - loaded fully or not (a fully loaded playlist has no fill left, and
        // its songs are still Next up, not the user's queue).
        self.from_fill = self.tracks.iter().map(|t| t.id.clone()).collect();
        true
    }

    /// Only the song playing is left, for a radio from it to follow, without it starting
    /// over. Unlike `replace` it stays when it's an explicit one left to finish.
    pub fn keep_current(&mut self) -> Option<Track> {
        let cur = self.current()?.clone();
        self.tracks = vec![cur.clone()];
        self.index = Some(0);
        self.elsewhere.clear();
        self.unshuffled = None;
        self.mixed.clear();
        self.from_fill.clear();
        self.fill = None;
        Some(cur)
    }

    /// Play `tracks` shuffled, with shuffle on (see `shuffle_to_play`): false as `replace`.
    pub fn replace_shuffled(&mut self, mut tracks: Vec<Track>, fill: Option<QueueFill>) -> bool {
        let order = tracks.iter().map(|t| t.id.clone()).collect();
        super::shuffle_to_play(&mut tracks, self);
        let played = self.replace(tracks, 0, fill);
        if played {
            self.unshuffled = Some(order);
            self.mixed.clear();
        }
        played
    }

    /// Take up a queue from elsewhere (last session, another device), at `index`, which
    /// the caller has checked is one of `tracks`.
    /// `unshuffled`: shuffled, the order to go back to (see `saved_order`).
    pub fn adopt(&mut self, tracks: Vec<Track>, index: usize, unshuffled: Option<Vec<String>>) {
        self.tracks = tracks;
        self.elsewhere.clear();
        self.index = Some(index);
        self.fill = None;
        self.unshuffled = unshuffled;
        self.mixed.clear();
        self.from_fill.clear();
        self.drop_explicit();
    }

    /// With explicit songs hidden, take them out, all but the one playing.
    pub fn drop_explicit(&mut self) {
        if !self.hide_explicit {
            return;
        }
        let mut i = 0;
        let (cur, mut index) = (self.index, self.index);
        self.tracks.retain(|t| {
            let keep = !t.explicit || Some(i) == cur;
            if !keep && cur.is_some_and(|c| i < c) {
                index = index.map(|c| c - 1);
            }
            i += 1;
            keep
        });
        self.index = index;
    }

    /// Next, or the end of a song: true when there's a song to play. At the end of a
    /// playlist still coming in, playback waits for its next songs. (Repeating one song
    /// is the caller's: a song's end replays it rather than coming here.)
    pub fn advance(&mut self) -> bool {
        let Some(i) = self.index else { return false };
        // The queue keeps its played rows above the current one, so the song stays
        // reachable; the history is for songs the queue itself let go of.
        if i + 1 < self.tracks.len() {
            self.index = Some(i + 1);
        } else if let Some(fill) = &mut self.fill {
            fill.ran_out = true;
            return false;
        } else if self.repeat == Repeat::All && !self.tracks.is_empty() {
            self.index = Some(0);
        } else {
            return false;
        }
        // An explicit song left to finish when those were hidden goes once it has.
        self.drop_explicit();
        !self
            .current()
            .is_some_and(|t| self.hide_explicit && t.explicit)
    }

    /// Back to the song before: false at the first.
    pub fn back(&mut self) -> bool {
        match self.index.filter(|&i| i > 0) {
            Some(i) => {
                self.index = Some(i - 1);
                self.drop_explicit();
                true
            }
            None => false,
        }
    }

    /// What plays after the current song, to fetch ahead.
    pub fn upcoming(&self) -> Option<&Track> {
        let i = self.index?;
        match self.repeat {
            Repeat::One => None,
            Repeat::All => self.tracks.get(i + 1).or(self.tracks.first()),
            Repeat::Off => self.tracks.get(i + 1),
        }
    }

    /// A song started: it no longer waits for a playlist's next songs.
    pub fn started(&mut self) {
        if let Some(fill) = &mut self.fill {
            fill.ran_out = false;
        }
    }

    /// Shuffle on: the song playing first, then all the others shuffled, those already
    /// played too (and what of a playlist is still coming in, as it comes). Off: the songs
    /// back in the order they had, going on from the song playing (see `unshuffle`).
    pub fn toggle_shuffle(&mut self) {
        if let Some(order) = self.unshuffled.take() {
            self.drop_mixed();
            return self.unshuffle(&order);
        }
        // Nothing to shuffle: the next queue would turn it off anyway.
        if self.tracks.is_empty() {
            return;
        }
        self.unshuffled = Some(self.tracks.iter().map(|t| t.id.clone()).collect());
        self.mixed.clear();
        let cur = self.index.filter(|&i| i < self.tracks.len());
        if let Some(c) = cur {
            self.tracks[..=c].rotate_right(1);
            self.index = Some(0);
        }
        let (done, rest) = self.tracks.split_at_mut(usize::from(cur.is_some()));
        super::shuffle(rest, done);
    }

    /// Put the songs in `order` (ids, of the songs shuffle started with and those that came
    /// in since), the song playing in its place there, so what comes after it plays next.
    /// Songs that joined while shuffled (Play next, Add to queue, autoplay) stay beside it:
    /// those that were to come right after it, those that played right before.
    fn unshuffle(&mut self, order: &[String]) {
        // Nothing playing: the songs in their order, any that joined last.
        let cur = self.index.filter(|&i| i < self.tracks.len());
        // Each song's place in `order`, a song in it twice taking its places in turn.
        let mut places: std::collections::HashMap<&str, std::collections::VecDeque<usize>> =
            Default::default();
        for (i, id) in order.iter().enumerate() {
            places.entry(id).or_default().push_back(i);
        }
        let place: Vec<Option<usize>> = self
            .tracks
            .iter()
            .map(|t| places.get_mut(t.id.as_str()).and_then(|p| p.pop_front()))
            .collect();
        // Where the song playing goes: its place, or (one that joined) after the nearest
        // song before it that has one.
        let at = match cur {
            None => (order.len(), 2),
            Some(cur) => match place[cur] {
                Some(p) => (p, 1),
                None => place[..cur]
                    .iter()
                    .rev()
                    .flatten()
                    .next()
                    .map_or((0, 0), |&p| (p, 2)),
            },
        };
        let key = |i: usize| match place[i] {
            Some(p) => (p, 1),
            None if at.1 != 1 => at,
            None => (at.0, if Some(i) < cur { 0 } else { 2 }),
        };
        // Stable: songs with one key keep the order they had.
        let mut new: Vec<usize> = (0..self.tracks.len()).collect();
        new.sort_by_key(|&i| key(i));
        self.index = cur.and_then(|cur| new.iter().position(|&i| i == cur));
        let mut old: Vec<Track> = self.tracks.iter_mut().map(std::mem::take).collect();
        self.tracks = new
            .into_iter()
            .map(|i| std::mem::take(&mut old[i]))
            .collect();
    }

    /// Play `t` after the current song: true when nothing was playing, so it starts now.
    /// A song the queue already has (the playlist's own too) moves up instead, so it
    /// reads as the user's and never sits in two sections at once.
    pub fn play_next(&mut self, t: Track) -> bool {
        let at = self.index.map_or(0, |i| i + 1).min(self.tracks.len());
        if let Some(pos) = self.tracks.iter().position(|x| x.id == t.id) {
            let queued = self.tracks.remove(pos);
            if self.index.is_some_and(|c| c > pos) {
                self.index = Some(self.index.unwrap() - 1);
            }
            let at = at - usize::from(pos < at);
            self.from_fill.remove(&queued.id);
            self.elsewhere.insert(queued.id.clone());
            self.tracks.insert(at.min(self.tracks.len()), queued);
            if self.index.is_some() {
                return false;
            }
            self.index = Some(0);
            return true;
        }
        self.note_added(&t.id);
        self.tracks.insert(at, t);
        if self.index.is_some() {
            return false;
        }
        self.index = Some(0);
        true
    }

    /// Play `tracks` after the current song, in the order given: each joins after the
    /// one before, so a pick of [a, b, c] plays a, then b, then c. Ones the queue has
    /// already move up, like [`Queue::play_next`].
    pub fn play_next_many(&mut self, tracks: Vec<Track>) {
        let mut at = self.index.map_or(0, |i| i + 1);
        for t in tracks {
            if let Some(pos) = self.tracks.iter().position(|x| x.id == t.id) {
                let queued = self.tracks.remove(pos);
                if self.index.is_some_and(|c| c > pos) {
                    self.index = Some(self.index.unwrap() - 1);
                }
                at -= usize::from(pos < at);
                self.from_fill.remove(&queued.id);
                self.elsewhere.insert(queued.id.clone());
                self.tracks.insert(at, queued);
            } else {
                self.note_added(&t.id);
                self.tracks.insert(at, t);
            }
            at += 1;
        }
        if self.index.is_none() && !self.tracks.is_empty() {
            self.index = Some(0);
        }
    }

    /// Add `t` where the user's own queue ends - past their added songs, before the
    /// playlist's rest (see `from_fill`) - so Add to queue doesn't bury it under the
    /// whole playlist. One the queue has moves there instead. True when nothing was
    /// playing, so it starts now.
    pub fn enqueue(&mut self, t: Track) -> bool {
        self.note_added(&t.id);
        if let Some(pos) = self.tracks.iter().position(|x| x.id == t.id) {
            // The song playing is where it is; any other row joins the adds' end.
            if self.index == Some(pos) {
                return false;
            }
            let at = self.user_queue_end().map_or(self.tracks.len(), |e| e + 1);
            let queued = self.tracks.remove(pos);
            if self.index.is_some_and(|c| c > pos) {
                self.index = Some(self.index.unwrap() - 1);
            }
            let at = at - usize::from(pos < at);
            self.from_fill.remove(&queued.id);
            self.elsewhere.insert(queued.id.clone());
            self.tracks.insert(at.min(self.tracks.len()), queued);
            return false;
        }
        match self.user_queue_end() {
            Some(after) => {
                self.tracks.insert(after + 1, t);
                false
            }
            // Nothing playing (or nothing queued past it): the end, where it starts.
            None => {
                self.tracks.push(t);
                if self.index.is_some() {
                    return false;
                }
                self.index = Some(self.tracks.len() - 1);
                true
            }
        }
    }

    /// Whether row `i` came with the playlist being filled (the "Next up" section).
    pub fn is_playlist_rest(&self, i: usize) -> bool {
        self.tracks
            .get(i)
            .is_some_and(|t| self.from_fill.contains(&t.id))
    }

    /// Song `from` goes before row `before`, into the section `fill` names: an order
    /// move and a section move in one (dragging between the queue's sections).
    pub fn move_to(&mut self, from: usize, before: usize, fill: bool) -> bool {
        if from >= self.tracks.len() || Some(from) == self.index {
            return false;
        }
        let t = self.tracks.remove(from);
        let mut before = before;
        if before > from {
            before -= 1;
        }
        let before = before.min(self.tracks.len());
        if fill {
            self.from_fill.insert(t.id.clone());
        } else {
            self.from_fill.remove(&t.id);
        }
        self.tracks.insert(before, t);
        true
    }

    /// `t` joins before row `before`, in the section `fill` names. A song the queue
    /// already has moves there (see [`Queue::play_next`]): a copy would answer to its
    /// old section, not the one it was dropped into.
    pub fn insert_into(&mut self, before: usize, t: Track, fill: bool) {
        if let Some(pos) = self.tracks.iter().position(|x| x.id == t.id) {
            self.move_to(pos, before, fill);
            return;
        }
        self.note_added(&t.id);
        let before = before.min(self.tracks.len());
        if fill {
            self.from_fill.insert(t.id.clone());
        }
        self.tracks.insert(before, t);
    }

    /// Where the user's own queue ends: the last song after the current one that
    /// didn't come with the playlist. `None` with nothing playing (the queue's end is
    /// the list's end).
    fn user_queue_end(&self) -> Option<usize> {
        let cur = self.index?;
        let mut end = cur;
        for i in cur + 1..self.tracks.len() {
            if !self.from_fill.contains(&self.tracks[i].id) {
                end = i;
            }
        }
        Some(end)
    }

    /// Take song `i` out, unless it's the one playing: the queue before, for Undo.
    pub fn remove(&mut self, i: usize) -> Option<Saved> {
        if i >= self.tracks.len() || Some(i) == self.index {
            return None;
        }
        let before = self.save();
        self.tracks.remove(i);
        if let Some(cur) = self.index.filter(|&c| c > i) {
            self.index = Some(cur - 1);
        }
        Some(self.left(before))
    }

    /// The rows at once (the one playing stays): the queue is snapshotted once, so
    /// Undo puts the whole batch back. `None` when nothing went.
    pub fn remove_many(&mut self, rows: &[usize]) -> Option<Saved> {
        let mut rows: Vec<usize> = rows.to_vec();
        rows.sort_unstable();
        rows.dedup();
        let before = self.save();
        let mut taken = 0;
        for &i in rows.iter().rev() {
            if i < self.tracks.len() && Some(i) != self.index {
                self.tracks.remove(i);
                taken += 1;
            }
        }
        if taken == 0 {
            return None;
        }
        // The current song shifts down by however many of its predecessors went.
        if let Some(cur) = self.index {
            let gone_before = rows.iter().filter(|&&r| r < cur).count();
            self.index = Some(cur.saturating_sub(gone_before));
        }
        Some(self.left(before))
    }

    /// Everything but the song playing goes, the songs played before it too, and a
    /// playlist still coming in stops joining: the queue before, for Undo. `None` when
    /// there's nothing to take out.
    pub fn clear(&mut self) -> Option<Saved> {
        let keep = self.current().cloned();
        if self.tracks.len() <= usize::from(keep.is_some()) && self.fill.is_none() {
            return None;
        }
        let before = self.save();
        self.tracks = keep.into_iter().collect();
        self.index = self.index.map(|_| 0);
        self.fill = None;
        self.from_fill.clear();
        Some(self.left(before))
    }

    /// The queue as it was before a change, if nothing has changed it since: `None`
    /// (and nothing changes) otherwise. True when playback was waiting at the end for more
    /// and now has a next song to go on to.
    /// `playing_it`: what's playing is the playlist it was filling from.
    pub fn restore(&mut self, s: Saved, playing_it: impl Fn(&str) -> bool) -> Option<bool> {
        if self.fingerprint() != s.left {
            return None;
        }
        let waiting = self.fill.as_ref().is_some_and(|f| f.ran_out);
        (
            self.tracks,
            self.elsewhere,
            self.index,
            self.fill,
            self.unshuffled,
            self.from_fill,
        ) = (
            s.tracks,
            s.elsewhere,
            s.index,
            s.fill,
            s.unshuffled,
            s.from_fill,
        );
        self.mixed.clear();
        for (tracks, more) in s.pages {
            let Some(f) = &self.fill else { break };
            let (id, load) = (f.id.clone(), f.load);
            self.fill_from(&id, load, tracks, more, playing_it(&id));
        }
        if !waiting {
            return Some(false);
        }
        if self.at_end()
            && let Some(f) = &mut self.fill
        {
            f.ran_out = true;
        }
        Some(!self.at_end())
    }

    /// [`Self::fill_from`], with `saved` (the queue before a change, for Undo) getting
    /// the page too when it was filling from that load. Joining this queue then isn't a
    /// change that keeps it from coming back.
    pub fn fill_saved(
        &mut self,
        saved: Option<&mut Saved>,
        id: &str,
        load: u64,
        tracks: Vec<Track>,
        more: bool,
        playing_it: bool,
    ) -> Option<Filled> {
        let Some(s) = saved.filter(|s| {
            s.fill
                .as_ref()
                .is_some_and(|f| f.id == id && f.load == load)
        }) else {
            return self.fill_from(id, load, tracks, more, playing_it);
        };
        let untouched = self.fingerprint() == s.left;
        s.pages.push((tracks.clone(), more));
        let filled = self.fill_from(id, load, tracks, more, playing_it);
        if untouched {
            s.left = self.fingerprint();
        }
        filled
    }

    fn save(&self) -> Saved {
        Saved {
            tracks: self.tracks.clone(),
            elsewhere: self.elsewhere.clone(),
            from_fill: self.from_fill.clone(),
            index: self.index,
            fill: self.fill.clone(),
            unshuffled: self.unshuffled.clone(),
            left: Default::default(),
            pages: Vec::new(),
        }
    }

    fn left(&self, mut before: Saved) -> Saved {
        before.left = self.fingerprint();
        before
    }

    fn fingerprint(&self) -> (Vec<String>, Option<usize>) {
        (
            self.tracks.iter().map(|t| t.id.clone()).collect(),
            self.index,
        )
    }

    /// Smart shuffle: `tracks` (a radio's) mixed into what's still to come while shuffled,
    /// one after every `MIX_EVERY` songs past the next one (it may be loading already),
    /// without songs already queued. They go again with shuffle (see `drop_mixed`).
    pub fn mix_in(&mut self, tracks: Vec<Track>) {
        let Some(i) = self.index.filter(|_| self.unshuffled.is_some()) else {
            return;
        };
        let mut have: std::collections::HashSet<String> =
            self.tracks.iter().map(|t| t.id.clone()).collect();
        let mut at = i + 1;
        for t in tracks
            .into_iter()
            .filter(|t| !(self.hide_explicit && t.explicit) && have.insert(t.id.clone()))
        {
            at += MIX_EVERY;
            if at > self.tracks.len() {
                break;
            }
            self.mixed.insert(t.id.clone());
            // Mixed-in radio songs are the list's own (Next up), like a radio's.
            self.from_fill.insert(t.id.clone());
            self.tracks.insert(at, t);
            at += 1;
        }
    }

    /// Whether Smart shuffle mixed this song in.
    pub fn is_mixed(&self, id: &str) -> bool {
        self.mixed.contains(id)
    }

    /// Smart shuffle's songs still to come go (shuffle went off, or Smart shuffle did).
    pub fn drop_mixed(&mut self) {
        let Some(cur) = self.index else { return };
        let mixed = std::mem::take(&mut self.mixed);
        let mut i = 0;
        self.tracks.retain(|t| {
            i += 1;
            i - 1 <= cur || !mixed.contains(&t.id)
        });
    }

    /// Radio songs for `seed` join the end, without the seed or songs already queued.
    /// Returns whether the song playing was the last one.
    pub fn add_radio(&mut self, seed: &str, tracks: Vec<Track>) -> bool {
        let have: std::collections::HashSet<String> =
            self.tracks.iter().map(|t| t.id.clone()).collect();
        let was_at_end = self.at_end();
        let added: Vec<Track> = tracks
            .into_iter()
            .filter(|t| {
                t.id != seed && !have.contains(&t.id) && !(self.hide_explicit && t.explicit)
            })
            .collect();
        // A radio the app started counts as the list's own (Next up), not as the
        // user's queue: only Play next and Add to queue are theirs.
        self.from_fill.extend(added.iter().map(|t| t.id.clone()));
        self.tracks.extend(added);
        was_at_end
    }

    /// The next page of the playlist the queue fills from (`id`, `load`) joins it; `more`:
    /// pages still follow. `playing_it`: the queue still plays that playlist. `None` when
    /// the page doesn't apply (though the last one still ends the fill); an empty last
    /// page that does still says whether playback was waiting for it.
    pub fn fill_from(
        &mut self,
        id: &str,
        load: u64,
        tracks: Vec<Track>,
        more: bool,
        playing_it: bool,
    ) -> Option<Filled> {
        let fill = self
            .fill
            .as_mut()
            .filter(|f| f.id == id && f.load == load)?;
        let ran_out = std::mem::take(&mut fill.ran_out);
        if !more {
            self.fill = None;
        }
        if !playing_it {
            return None;
        }
        let hide = self.hide_explicit;
        // A song Smart shuffle mixed in is the playlist's own after all: its copy from here
        // stays, and the mixed-in one, if still to come, goes.
        for t in tracks.iter().filter(|t| !(hide && t.explicit)) {
            if self.mixed.remove(&t.id) {
                self.elsewhere.remove(&t.id);
                let cur = self.index.unwrap_or(0);
                if let Some(at) = self.tracks.iter().skip(cur + 1).position(|x| x.id == t.id) {
                    self.tracks.remove(cur + 1 + at);
                }
            }
            self.from_fill.insert(t.id.clone());
        }
        let was_at_end = self.at_end();
        if let Some(order) = &mut self.unshuffled {
            order.extend(tracks.iter().map(|t| t.id.clone()));
        }
        self.tracks
            .extend(tracks.into_iter().filter(|t| !(hide && t.explicit)));
        if self.unshuffled.is_some() {
            // Mixed into what's still to come, past the next song (it may be loading already).
            let from = self
                .index
                .map_or(0, |i| i + if was_at_end { 1 } else { 2 })
                .min(self.tracks.len());
            let (done, rest) = self.tracks.split_at_mut(from);
            super::shuffle(rest, done);
        }
        Some(Filled {
            ran_out,
            was_at_end,
        })
    }

    /// The part of the queue a saved session keeps, and the current song's place in it.
    pub fn saved(&self) -> Option<(&[Track], usize)> {
        let i = self.index?;
        let from = i.saturating_sub(SAVED_BEFORE);
        let to = (i + SAVED_AFTER).min(self.tracks.len());
        Some((&self.tracks[from..to], i - from))
    }

    /// Shuffled, the order to go back to of the songs a saved session keeps (`saved`).
    pub fn saved_order(&self) -> Option<Vec<String>> {
        let (kept, _) = self.saved()?;
        let ids: std::collections::HashSet<&str> = kept.iter().map(|t| t.id.as_str()).collect();
        Some(
            self.unshuffled
                .as_ref()?
                .iter()
                .filter(|id| ids.contains(id.as_str()))
                .cloned()
                .collect(),
        )
    }

    /// Of the songs a saved session keeps, those Smart shuffle mixed in, so they're still
    /// its after a restart: shuffle going off takes them out again.
    pub fn saved_mixed(&self) -> Vec<String> {
        let Some((kept, _)) = self.saved() else {
            return Vec::new();
        };
        kept.iter()
            .filter(|t| self.mixed.contains(&t.id))
            .map(|t| t.id.clone())
            .collect()
    }

    /// A restored session's Smart shuffle songs (`saved_mixed`), while it's still shuffled.
    pub fn restore_mixed(&mut self, ids: Vec<String>) {
        if self.shuffled() {
            self.mixed = ids
                .into_iter()
                .filter(|id| self.tracks.iter().any(|t| t.id == *id))
                .collect();
        }
    }

    /// Of the songs a saved session keeps, those the user added (Play next, Add to
    /// queue): without them the restored queue counts everything as the playlist's
    /// rest, and Add to queue lands past the whole list.
    pub fn saved_elsewhere(&self) -> Vec<String> {
        let Some((kept, _)) = self.saved() else {
            return Vec::new();
        };
        kept.iter()
            .filter(|t| self.elsewhere.contains(&t.id))
            .map(|t| t.id.clone())
            .collect()
    }

    /// A restored session's user-added songs (`saved_elsewhere`): they stay the queue's
    /// own after the restart, and everything else counts as the playlist's rest again.
    pub fn restore_elsewhere(&mut self, ids: Vec<String>) {
        self.elsewhere = ids
            .into_iter()
            .filter(|id| self.tracks.iter().any(|t| &t.id == id))
            .collect();
        self.from_fill = self
            .tracks
            .iter()
            .map(|t| t.id.clone())
            .filter(|id| !self.elsewhere.contains(id))
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::{HISTORY_CAP, Queue, QueueFill, Repeat, Track};

    #[test]
    fn playing_through_stays_in_the_queue_and_a_traded_song_takes_its_seat() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a"), track("b"), track("c")], 0, None);
        assert!(q.history.is_empty());
        // Playing through keeps the played rows in the queue: no history entry.
        assert!(q.advance());
        assert!(q.history.is_empty());
        assert_eq!(q.current().map(|t| t.id.as_str()), Some("b"));
        // A queue that lets its songs go retires the one that played. The clicked
        // history song then takes the current slot, and the one playing joins the
        // history in its place.
        q.replace(vec![track("z")], 0, None);
        assert_eq!(
            q.history.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["b"]
        );
        let played = q.play_history(0).unwrap();
        assert_eq!(played.id, "b");
        assert_eq!(q.current().map(|t| t.id.as_str()), Some("b"));
        assert_eq!(q.tracks[q.index.unwrap()].id, "b");
        assert_eq!(
            q.history.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["z"]
        );
        // Nothing playing: nothing to trade with.
        let mut q2 = Queue::new(Repeat::Off);
        q2.history.push(track("x"));
        assert!(q2.play_history(0).is_none());
        assert_eq!(q2.history.len(), 1);
    }

    #[test]
    fn add_to_queue_lands_past_the_user_s_songs_not_the_playlist_s() {
        let mut q = Queue::new(Repeat::Off);
        let songs: Vec<Track> = ["p1", "p2", "p3"].map(track).into();
        q.replace(
            songs,
            0,
            Some(QueueFill {
                id: "pl".into(),
                load: 1,
                ran_out: false,
            }),
        );
        q.play_next(track("u1"));
        q.enqueue(track("u2"));
        let ids: Vec<&str> = q.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["p1", "u1", "u2", "p2", "p3"]);
        // A third add joins the user's queue's end, before the playlist's rest.
        q.enqueue(track("u3"));
        let ids: Vec<&str> = q.tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["p1", "u1", "u2", "u3", "p2", "p3"]);
    }

    #[test]
    fn a_batch_removal_takes_the_rows_at_once_and_keeps_the_current_in_place() {
        let mut q = Queue::new(Repeat::Off);
        let songs: Vec<Track> = ["a", "b", "c", "d", "e"].map(track).into();
        q.replace(songs, 1, None); // playing b (row 1)
        // Rows 0 and 3 go (a and d); b and the rest shift up.
        let saved = q.remove_many(&[3, 0]).unwrap();
        assert_eq!(
            q.tracks.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["b", "c", "e"]
        );
        assert_eq!(q.index, Some(0));
        // Undo puts the whole batch back, onto the queue the change left.
        assert_eq!(q.fingerprint(), saved.left);
        q.restore(saved, |_| false);
        assert_eq!(q.tracks.len(), 5);
        assert_eq!(q.index, Some(1));
        // The current row is skipped, so a pick holding only it removes nothing.
        assert!(q.remove_many(&[1]).is_none());
        assert_eq!(q.tracks.len(), 5);
    }

    #[test]
    fn a_replaced_queue_leaves_its_song_in_the_history_capped() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("old")], 0, None);
        for i in 0..HISTORY_CAP + 20 {
            q.replace(vec![track(&format!("n{i}"))], 0, None);
        }
        assert_eq!(q.history.len(), HISTORY_CAP);
        // Most recent first; the last song to replace is still playing, so the one
        // before it tops the history.
        assert_eq!(q.history[0].id, format!("n{}", HISTORY_CAP + 18));
        // A replace with nothing in it changes nothing, so it doesn't retire either.
        assert!(!q.replace(vec![], 0, None));
        assert_eq!(q.history[0].id, format!("n{}", HISTORY_CAP + 18));
    }

    #[test]
    fn autoplay_and_added_songs_arent_what_the_queue_was_started_from() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a"), track("b")], 0, None);
        assert!(!q.plays_elsewhere());
        q.play_next(track("next"));
        q.enqueue(track("last"));
        q.add_radio("b", vec![track("radio"), track("a")]);
        let ids: Vec<&str> = q.tracks.iter().map(|t| t.id.as_str()).collect();
        // Add to queue lands past the user's own adds, before what the list brought.
        assert_eq!(ids, ["a", "next", "last", "b", "radio"]);
        // The radio's song is the list's own now; only the user's adds count as elsewhere.
        for (i, elsewhere) in [false, true, true, false, false].into_iter().enumerate() {
            q.index = Some(i);
            assert_eq!(q.plays_elsewhere(), elsewhere, "{}", ids[i]);
        }
        // Back to a song of its own, and a new queue forgets them.
        assert!(q.back() && q.back() && q.back() && q.back());
        assert!(!q.plays_elsewhere());
        q.replace(vec![track("radio")], 0, None);
        assert!(!q.plays_elsewhere());
    }

    #[test]
    fn smart_shuffle_mixes_one_in_every_three_and_takes_them_out_with_shuffle() {
        let mut q = Queue::new(Repeat::Off);
        let songs: Vec<Track> = ["a", "b", "c", "d", "e", "f", "g", "h"].map(track).into();
        // Not shuffled: nothing joins.
        q.replace(songs.clone(), 0, None);
        q.mix_in(vec![track("r1")]);
        assert_eq!(q.tracks.len(), 8);
        q.replace_shuffled(songs, None);
        let before: Vec<String> = q.tracks.iter().map(|t| t.id.clone()).collect();
        // Songs already queued don't come again, and none goes past the end.
        q.mix_in(vec![
            track("r1"),
            track(&before[3]),
            track("r1"),
            track("r2"),
            track("r3"),
        ]);
        let mixed: Vec<usize> = q
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.id.starts_with('r'))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(mixed, [4, 8], "{:?}", ids(&q));
        assert!(q.is_mixed(&q.tracks[4].id) && !q.is_mixed(&q.tracks[3].id));
        assert!(q.advance() && q.advance());
        let playing = q.current().unwrap().id.clone();
        q.toggle_shuffle();
        // Off: the ones still to come go, the song playing stays playing.
        assert_eq!(q.current().unwrap().id, playing);
        assert!(
            !q.tracks.iter().any(|t| t.id.starts_with('r')),
            "{:?}",
            ids(&q)
        );
        assert_eq!(q.tracks.len(), 8);
    }

    #[test]
    fn smart_shuffles_songs_dont_carry_over_into_the_next_queue() {
        let songs: Vec<Track> = ["a", "b", "c", "d", "e", "f", "g", "h"].map(track).into();
        let mut q = Queue::new(Repeat::Off);
        q.replace_shuffled(songs, None);
        q.mix_in(vec![track("r1")]);
        assert!(q.tracks.iter().any(|t| t.id == "r1"));
        // An album with that song in it, played in order: it's the album's own now.
        q.replace(vec![track("x"), track("r1"), track("y")], 0, None);
        q.drop_mixed();
        assert_eq!(ids(&q), ["x", "r1", "y"]);
    }

    #[test]
    fn a_mixed_in_song_the_playlist_has_too_stays_once_with_shuffle_off() {
        let songs: Vec<Track> = ["a", "b", "c", "d", "e", "f", "g", "h"].map(track).into();
        let mut q = Queue::new(Repeat::Off);
        q.replace_shuffled(songs, filling("PL1", 1));
        q.mix_in(vec![track("p9")]);
        // The playlist's next page has it: the mixed-in copy still to come goes.
        q.fill_from("PL1", 1, vec![track("p9"), track("i")], false, true);
        assert_eq!(
            q.tracks.iter().filter(|t| t.id == "p9").count(),
            1,
            "{:?}",
            ids(&q)
        );
        q.toggle_shuffle();
        assert_eq!(
            q.tracks.iter().filter(|t| t.id == "p9").count(),
            1,
            "{:?}",
            ids(&q)
        );
        assert_eq!(q.tracks.len(), 10);
    }

    #[test]
    fn a_song_added_again_becomes_the_user_s() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a"), track("b")], 0, None);
        // "b" was the list's own; adding it moves it past the adds, and from then on
        // it counts as theirs.
        q.enqueue(track("b"));
        assert_eq!(ids(&q), ["a", "b"]);
        q.index = Some(1);
        assert!(q.plays_elsewhere());
        assert!(!q.is_playlist_rest(1));
    }

    #[test]
    fn hidden_explicit_songs_stay_out_of_the_queue() {
        let e = |id: &str| Track {
            explicit: true,
            ..track(id)
        };
        let mut q = Queue::new(Repeat::Off);
        q.hide_explicit = true;
        // Started at an explicit song: the next clean one plays, or else the last.
        assert!(q.replace(
            vec![e("a"), track("b"), e("c"), track("d"), e("f")],
            2,
            None
        ));
        assert_eq!(
            (ids(&q), q.current().unwrap().id.as_str()),
            (vec!["b", "d"], "d")
        );
        assert!(q.replace(vec![track("b"), e("c")], 1, None));
        assert_eq!(q.current().unwrap().id, "b");
        assert!(!q.replace(vec![e("c")], 0, None));
        // Radio and a playlist's next pages leave them out too.
        q.add_radio("b", vec![e("r1"), track("r2")]);
        q.fill = filling("PL1", 1);
        q.fill_from("PL1", 1, vec![e("p1"), track("p2")], false, true);
        assert_eq!(ids(&q), ["b", "r2", "p2"]);
        // Turned on with some queued: all go but the one playing.
        let mut q = queue(&["a", "b", "c", "d"], 2, Repeat::Off);
        for i in [0, 2, 3] {
            q.tracks[i].explicit = true;
        }
        q.drop_explicit();
        assert_eq!(ids(&q).len(), 4);
        q.hide_explicit = true;
        q.drop_explicit();
        assert_eq!((ids(&q), q.index), (vec!["b", "c"], Some(1)));
        // It goes once playback moves on, and Repeat All doesn't come back to it.
        q.repeat = Repeat::All;
        assert!(q.advance());
        assert_eq!((ids(&q), q.index), (vec!["b"], Some(0)));
        let mut q = queue(&["a"], 0, Repeat::All);
        q.tracks[0].explicit = true;
        q.hide_explicit = true;
        assert!(!q.advance());
    }

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            title: id.into(),
            artists: vec![],
            ..Default::default()
        }
    }

    fn queue(songs: &[&str], index: usize, repeat: Repeat) -> Queue {
        let mut q = Queue::new(repeat);
        assert!(q.replace(songs.iter().map(|s| track(s)).collect(), index, None));
        q
    }

    fn ids(q: &Queue) -> Vec<&str> {
        q.tracks.iter().map(|t| t.id.as_str()).collect()
    }

    fn filling(id: &str, load: u64) -> Option<QueueFill> {
        Some(QueueFill {
            id: id.into(),
            load,
            ran_out: false,
        })
    }

    #[test]
    fn sections_take_a_row_or_a_newcomer() {
        let mut q = queue(&["p1", "p2", "p3"], 0, Repeat::Off);
        q.fill = Some(QueueFill {
            id: "pl".into(),
            load: 1,
            ran_out: false,
        });
        q.from_fill = ["p1", "p2", "p3"].iter().map(|s| s.to_string()).collect();
        // A playlist song dragged into the user's section: order and section both move.
        assert!(q.move_to(2, 1, false));
        assert_eq!(ids(&q), ["p1", "p3", "p2"]);
        assert!(!q.is_playlist_rest(1));
        assert!(q.is_playlist_rest(2));
        // The song playing never moves by drag.
        assert!(!q.move_to(0, 2, false));
        // A song dragged in lands in the section it was let go in, before the row hit.
        q.insert_into(0, track("u"), true);
        assert_eq!(ids(&q), ["u", "p1", "p3", "p2"]);
        assert!(q.is_playlist_rest(0));
    }

    #[test]
    fn next_and_back_follow_repeat() {
        let mut q = queue(&["a", "b"], 0, Repeat::Off);
        assert!(q.advance());
        assert_eq!(q.index, Some(1));
        // At the end: stays there, unless repeating all.
        assert!(!q.advance());
        assert_eq!(q.index, Some(1));
        q.repeat = Repeat::All;
        assert!(q.advance());
        assert_eq!(q.index, Some(0));
        // Next moves on even when repeating one song (the song's own end replays it).
        q.repeat = Repeat::One;
        assert!(q.advance());
        assert_eq!(q.index, Some(1));
        assert!(q.back());
        assert!(!q.back());
        assert_eq!(q.index, Some(0));
        // Nothing queued: nothing to do.
        assert!(!Queue::new(Repeat::All).advance());
    }

    #[test]
    fn what_plays_next_is_fetched_ahead() {
        let q = queue(&["a", "b"], 1, Repeat::Off);
        assert!(q.upcoming().is_none());
        let q = queue(&["a", "b"], 1, Repeat::All);
        assert_eq!(q.upcoming().unwrap().id, "a");
        let q = queue(&["a", "b"], 0, Repeat::One);
        assert!(q.upcoming().is_none());
        let q = queue(&["a", "b"], 0, Repeat::Off);
        assert_eq!(q.upcoming().unwrap().id, "b");
    }

    #[test]
    fn playing_nothing_leaves_the_queue_as_it_was() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a")], 0, filling("PL1", 1));
        assert!(!q.replace(vec![], 0, None));
        assert_eq!(ids(&q), ["a"]);
        assert_eq!(q.fill.as_ref().unwrap().id, "PL1");
        // A start past the end plays the last song.
        assert!(q.replace(vec![track("x"), track("y")], 9, None));
        assert_eq!(q.current().unwrap().id, "y");
    }

    #[test]
    fn songs_added_by_hand() {
        let mut q = Queue::new(Repeat::Off);
        // Into an empty queue: it starts.
        assert!(q.enqueue(track("a")));
        assert_eq!(q.index, Some(0));
        assert!(!q.enqueue(track("c")));
        assert!(!q.play_next(track("b")));
        assert_eq!(ids(&q), ["a", "b", "c"]);
        let mut empty = Queue::new(Repeat::Off);
        assert!(empty.play_next(track("x")));
        assert_eq!(empty.current().unwrap().id, "x");

        // Taking one out keeps the song playing where it is; the one playing stays.
        q.index = Some(2);
        assert!(q.remove(0).is_some());
        assert_eq!(ids(&q), ["b", "c"]);
        assert_eq!(q.current().unwrap().id, "c");
        assert!(q.remove(1).is_none());
        assert!(q.remove(5).is_none());
        assert_eq!(ids(&q), ["b", "c"]);
    }

    #[test]
    fn undoing_a_removal_brings_back_the_queue_as_it_was() {
        // A song played before the current one: the current one moves up a place.
        let mut q = queue(&["a", "b", "c", "d"], 2, Repeat::Off);
        q.enqueue(track("e"));
        // e goes after the current song, before the playlist's rest.
        assert_eq!(ids(&q), ["a", "b", "c", "e", "d"]);
        let saved = q.remove(0).unwrap();
        assert_eq!((ids(&q), q.index), (vec!["b", "c", "e", "d"], Some(1)));
        assert!(q.restore(saved, |_| true).is_some());
        assert_eq!((ids(&q), q.index), (vec!["a", "b", "c", "e", "d"], Some(2)));
        // "e" still counts as added, not as what the queue was started from.
        q.index = Some(3);
        assert!(q.plays_elsewhere());
    }

    #[test]
    fn a_restored_session_keeps_the_user_s_adds_in_the_queue() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a"), track("b"), track("c")], 0, None);
        q.play_next(track("n"));
        q.enqueue(track("z"));
        let (kept, index) = q.saved().unwrap();
        let kept: Vec<Track> = kept.to_vec();
        let elsewhere = q.saved_elsewhere();

        let mut back = Queue::new(Repeat::Off);
        back.adopt(kept.clone(), index, None);
        assert_eq!(ids(&back), ["a", "n", "z", "b", "c"]);
        // The restore brings the adds back: the playlist's own rows read as its rest
        // again, and the adds as the queue's own.
        back.restore_elsewhere(elsewhere);
        assert!(back.is_playlist_rest(0) && back.is_playlist_rest(4));
        assert!(!back.is_playlist_rest(1) && !back.is_playlist_rest(2));
        back.index = Some(1);
        assert!(back.plays_elsewhere());
        // Add to queue lands past the adds again, not past the whole list.
        back.enqueue(track("q"));
        assert_eq!(ids(&back), ["a", "n", "z", "q", "b", "c"]);
        // A session saved before anything was added: everything reads as the list's.
        let mut back = Queue::new(Repeat::Off);
        back.adopt(kept, index, None);
        back.restore_elsewhere(Vec::new());
        assert!(back.is_playlist_rest(1));
    }

    #[test]
    fn play_next_moves_a_song_the_queue_already_has() {
        let mut q = queue(&["a", "b", "c", "d"], 0, Repeat::Off);
        q.play_next(track("d"));
        assert_eq!(ids(&q), ["a", "d", "b", "c"]);
        // It reads as the user's now; the rest of the list stays where it was.
        assert!(!q.is_playlist_rest(1));
        assert!(q.is_playlist_rest(2) && q.is_playlist_rest(3));
        assert_eq!(q.index, Some(0), "the song playing holds its place");
        // The song playing itself can't be taken out from under the playback.
        q.play_next(track("a"));
        assert_eq!(ids(&q), ["a", "d", "b", "c"]);
    }

    #[test]
    fn a_batch_pick_moves_the_queued_ones_up_in_order() {
        let mut q = queue(&["a", "b", "c", "d"], 0, Repeat::Off);
        q.play_next_many(vec![track("b"), track("y")]);
        assert_eq!(ids(&q), ["a", "b", "y", "c", "d"]);
        assert!(!q.is_playlist_rest(1));
        assert!(q.is_playlist_rest(3) && q.is_playlist_rest(4));
    }

    #[test]
    fn add_to_queue_moves_a_queued_song_past_the_user_s_adds() {
        let mut q = queue(&["a", "b", "c", "d"], 0, Repeat::Off);
        q.play_next(track("c"));
        assert_eq!(ids(&q), ["a", "c", "b", "d"]);
        // "d" already waits in the list's rest: it joins the adds' end instead.
        q.enqueue(track("d"));
        assert_eq!(ids(&q), ["a", "c", "d", "b"]);
        assert!(!q.is_playlist_rest(2) && q.is_playlist_rest(3));
        // A new one lands after the moved song, and the one playing stays put.
        q.enqueue(track("x"));
        assert_eq!(ids(&q), ["a", "c", "d", "x", "b"]);
        q.enqueue(track("a"));
        assert_eq!(ids(&q), ["a", "c", "d", "x", "b"]);
    }

    #[test]
    fn dragging_a_listed_song_into_a_section_moves_it_there() {
        let mut q = queue(&["a", "b", "c"], 0, Repeat::Off);
        q.insert_into(1, track("c"), false);
        assert_eq!(ids(&q), ["a", "c", "b"]);
        assert!(
            !q.is_playlist_rest(1),
            "In queue by the drop, not by its past"
        );
        // Back the other way: the row reads as the list's again.
        q.insert_into(3, track("c"), true);
        assert_eq!(ids(&q), ["a", "b", "c"]);
        assert!(q.is_playlist_rest(2));
    }

    #[test]
    fn undoing_a_clear_brings_back_what_played_and_whats_to_come() {
        let mut q = queue(&["a", "b", "c", "d"], 1, Repeat::Off);
        q.fill = filling("PL1", 7);
        let saved = q.clear().unwrap();
        assert_eq!(
            (ids(&q), q.index, q.fill.is_none()),
            (vec!["b"], Some(0), true)
        );
        assert!(q.clear().is_none(), "only the song playing is left");
        assert!(q.restore(saved, |_| true).is_some());
        assert_eq!((ids(&q), q.index), (vec!["a", "b", "c", "d"], Some(1)));
        let fill = q.fill.as_ref().unwrap();
        assert_eq!((fill.id.as_str(), fill.load), ("PL1", 7));
        // With nothing playing, all of it goes.
        q.index = None;
        q.clear().unwrap();
        assert!(q.tracks.is_empty() && q.index.is_none());
        assert!(Queue::new(Repeat::Off).clear().is_none());
    }

    #[test]
    fn pages_that_come_in_while_an_undo_waits_join_the_queue_it_brings_back() {
        // Cleared: the page goes nowhere now, and joins the queue back from Undo.
        let mut q = queue(&["a", "b"], 0, Repeat::Off);
        q.fill = filling("PL1", 7);
        let mut saved = q.clear().unwrap();
        assert!(
            q.fill_saved(Some(&mut saved), "PL2", 7, vec![track("x")], true, true)
                .is_none()
        );
        assert!(
            q.fill_saved(Some(&mut saved), "PL1", 7, vec![track("c")], true, true)
                .is_none()
        );
        assert!(q.restore(saved, |_| true).is_some());
        assert_eq!(ids(&q), ["a", "b", "c"]);
        assert!(q.fill.is_some(), "more is to come");
        // Taken out of: the page joins now, and isn't a change that stops the Undo.
        let mut saved = q.remove(1).unwrap();
        q.fill_saved(Some(&mut saved), "PL1", 7, vec![track("d")], false, true)
            .unwrap();
        assert_eq!(ids(&q), ["a", "c", "d"]);
        assert!(q.restore(saved, |_| true).is_some());
        assert_eq!(ids(&q), ["a", "b", "c", "d"]);
        assert!(q.fill.is_none(), "that was the last page");
    }

    #[test]
    fn playback_waiting_at_the_end_still_waits_or_goes_on_after_an_undo() {
        // The song after it taken out, then playback reached the end and waits: Undo brings
        // that song back to go on to.
        let mut q = queue(&["a", "b", "c"], 1, Repeat::Off);
        q.fill = filling("PL1", 7);
        let saved = q.remove(2).unwrap();
        assert!(!q.advance());
        assert_eq!(q.restore(saved, |_| true), Some(true));
        assert_eq!(ids(&q), ["a", "b", "c"]);
        // An earlier song taken out: still at the end, so it waits on for the next page.
        let mut q = queue(&["a", "b", "c"], 2, Repeat::Off);
        q.fill = filling("PL1", 7);
        let saved = q.remove(0).unwrap();
        assert!(!q.advance());
        assert_eq!(q.restore(saved, |_| true), Some(false));
        let f = q
            .fill_from("PL1", 7, vec![track("d")], false, true)
            .unwrap();
        assert!(f.ran_out);
    }

    #[test]
    fn undoing_a_clear_brings_back_shuffle_as_it_was() {
        let songs = numbered(20);
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let mut q = queue(&refs, 0, Repeat::Off);
        q.toggle_shuffle();
        let shuffled = ids(&q).iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let saved = q.clear().unwrap();
        // Off and on again with only the song playing left: the same songs, still undoable.
        q.toggle_shuffle();
        q.toggle_shuffle();
        assert!(q.restore(saved, |_| true).is_some());
        assert!(q.shuffled());
        assert_eq!(ids(&q), shuffled);
        q.toggle_shuffle();
        assert_eq!(ids(&q), refs);
    }

    #[test]
    fn a_queue_changed_since_isnt_undone() {
        let mut q = queue(&["a", "b", "c"], 0, Repeat::Off);
        let saved = q.remove(2).unwrap();
        q.enqueue(track("x"));
        assert!(q.restore(saved, |_| true).is_none());
        // x joins the user's queue: right after the song playing, before the rest.
        assert_eq!(ids(&q), ["a", "x", "b"]);
        // Playback moving on counts too: the song playing would be another.
        let saved = q.clear().unwrap();
        q.enqueue(track("y"));
        q.advance();
        assert!(q.restore(saved, |_| true).is_none());
        assert_eq!((ids(&q), q.index), (vec!["a", "y"], Some(1)));
    }

    #[test]
    fn radio_adds_only_new_songs() {
        let mut q = queue(&["seed", "a"], 1, Repeat::Off);
        assert!(q.add_radio(
            "seed",
            vec![track("seed"), track("a"), track("b"), track("c")]
        ));
        assert_eq!(ids(&q), ["seed", "a", "b", "c"]);
        assert!(!q.add_radio("seed", vec![track("d")]));
    }

    #[test]
    fn radio_from_the_song_playing_keeps_it() {
        let mut q = queue(&["a", "b", "c"], 1, Repeat::Off);
        q.fill = filling("PL1", 1);
        q.unshuffled = Some(vec!["c".into(), "b".into(), "a".into()]);
        assert_eq!(q.keep_current().unwrap().id, "b");
        assert_eq!((ids(&q), q.index), (vec!["b"], Some(0)));
        assert!(q.fill.is_none() && !q.shuffled());
        // Its radio follows it, and a later one adds only what's new.
        assert!(q.add_radio("b", vec![track("b"), track("x"), track("y")]));
        assert_eq!(ids(&q), ["b", "x", "y"]);
        assert_eq!(q.current().unwrap().id, "b");

        // An explicit song left to finish once those were hidden stays too.
        let mut q = queue(&["a", "e"], 1, Repeat::Off);
        q.tracks[1].explicit = true;
        q.hide_explicit = true;
        assert_eq!(q.keep_current().unwrap().id, "e");
        assert_eq!(ids(&q), ["e"]);
        assert!(Queue::new(Repeat::Off).keep_current().is_none());
    }

    #[test]
    fn a_playlist_still_coming_in_fills_the_queue() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a"), track("b")], 0, filling("PL1", 3));
        // Another playlist's page, or another load's, doesn't join.
        assert!(
            q.fill_from("PL2", 3, vec![track("x")], true, true)
                .is_none()
        );
        assert!(
            q.fill_from("PL1", 2, vec![track("x")], true, true)
                .is_none()
        );
        let f = q.fill_from("PL1", 3, vec![track("c")], true, true).unwrap();
        assert!(!f.ran_out && !f.was_at_end);
        assert_eq!(ids(&q), ["a", "b", "c"]);

        // Playback reached the end before the next page: it waits, then carries on.
        q.index = Some(2);
        assert!(!q.advance());
        assert!(q.fill.as_ref().unwrap().ran_out);
        let f = q
            .fill_from("PL1", 3, vec![track("d")], false, true)
            .unwrap();
        assert!(f.ran_out && f.was_at_end);
        assert!(q.fill.is_none());
        assert!(q.advance());
        assert_eq!(q.current().unwrap().id, "d");
    }

    #[test]
    fn waiting_for_a_playlist_comes_before_repeating_it() {
        let mut q = Queue::new(Repeat::All);
        q.replace(vec![track("a"), track("b")], 1, filling("PL1", 1));
        // At the end of what came: it waits rather than starting over.
        assert!(!q.advance());
        assert_eq!(q.index, Some(1));
        // The load ends with nothing more: playback goes on, and now starts over.
        let f = q.fill_from("PL1", 1, vec![], false, true).unwrap();
        assert!(f.ran_out && f.was_at_end);
        assert!(q.fill.is_none());
        assert!(q.advance());
        assert_eq!(q.index, Some(0));
    }

    #[test]
    fn filling_stops_when_something_else_plays() {
        let mut q = Queue::new(Repeat::Off);
        q.replace(vec![track("a")], 0, filling("PL1", 1));
        // The queue plays something else now: the page doesn't join, and the last one ends the fill.
        assert!(
            q.fill_from("PL1", 1, vec![track("b")], true, false)
                .is_none()
        );
        assert!(q.fill.is_some());
        assert!(
            q.fill_from("PL1", 1, vec![track("c")], false, false)
                .is_none()
        );
        assert!(q.fill.is_none());
        assert_eq!(ids(&q), ["a"]);
        // A song starting means it no longer waits.
        q.replace(vec![track("a")], 0, filling("PL1", 2));
        q.advance();
        q.started();
        assert!(!q.fill.as_ref().unwrap().ran_out);
    }

    fn numbered(n: usize) -> Vec<String> {
        (0..n).map(|i| i.to_string()).collect()
    }

    #[test]
    fn shuffle_on_puts_the_song_playing_first_and_off_puts_the_order_back() {
        let songs = numbered(40);
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let mut q = queue(&refs, 5, Repeat::Off);
        q.toggle_shuffle();
        assert!(q.shuffled());
        // The song playing first, then all the others, those played too.
        assert_eq!((ids(&q)[0], q.index), ("5", Some(0)));
        let mut rest: Vec<&str> = ids(&q)[1..].to_vec();
        let others: Vec<&str> = refs.iter().copied().filter(|&s| s != "5").collect();
        // 39 songs coming back in their order by chance is too unlikely to happen.
        assert_ne!(rest, others);
        rest.sort_by_key(|s| s.parse::<u32>().unwrap());
        assert_eq!(rest, others);
        // A few shuffled songs later, off goes on from the song playing in its own place.
        q.advance();
        q.advance();
        let playing = q.current().unwrap().id.clone();
        q.toggle_shuffle();
        assert!(!q.shuffled());
        assert_eq!(ids(&q), refs);
        assert_eq!(q.current().unwrap().id, playing);
        // With nothing playing, all of it shuffles and comes back.
        q.index = None;
        q.toggle_shuffle();
        assert_ne!(ids(&q), refs);
        q.toggle_shuffle();
        assert_eq!((ids(&q), q.index), (refs.clone(), None));
        // An empty queue has nothing to shuffle.
        let mut empty = Queue::new(Repeat::Off);
        empty.toggle_shuffle();
        assert!(!empty.shuffled());
        // A new queue starts with it off.
        q.toggle_shuffle();
        q.replace(vec![track("a")], 0, None);
        assert!(!q.shuffled());
    }

    #[test]
    fn songs_added_while_shuffled_stay_beside_the_song_playing() {
        let mut q = queue(&["a", "b", "c", "d", "e"], 0, Repeat::Off);
        q.toggle_shuffle();
        // "x" played between two of the shuffled songs, "y" is up next, "z" last.
        let at = q.index.unwrap() + 1;
        q.tracks.insert(at, track("x"));
        q.advance();
        q.advance();
        q.play_next(track("y"));
        q.enqueue(track("z"));
        let playing = q.current().unwrap().id.clone();
        q.toggle_shuffle();
        let order = ids(&q);
        let i = q.index.unwrap();
        assert_eq!(order[i], playing);
        assert_eq!(order[i - 1], "x");
        // The adds follow the song playing, y then z (a shuffle can slot the pair
        // anywhere after it; its own order keeps them in sequence).
        let iy = order.iter().position(|&s| s == "y").unwrap();
        let iz = order.iter().position(|&s| s == "z").unwrap();
        assert!(iy > i);
        assert!(iz > iy);
        let theirs: Vec<&str> = order
            .iter()
            .copied()
            .filter(|s| !["x", "y", "z"].contains(s))
            .collect();
        assert_eq!(theirs, ["a", "b", "c", "d", "e"]);
        // A song that joined, playing: it comes back beside the one it joined after.
        let mut q = queue(&["a", "b", "c"], 0, Repeat::Off);
        q.toggle_shuffle();
        // Add to queue slots "z" right after the song playing (the playlist's rest
        // isn't the user's), and it takes over from "a" when it plays.
        q.enqueue(track("z"));
        q.index = Some(1);
        q.toggle_shuffle();
        assert_eq!(ids(&q), ["a", "z", "b", "c"]);
        assert_eq!(q.index, Some(1));
    }

    #[test]
    fn a_shuffled_playlists_next_pages_mix_in_and_come_back_in_order() {
        let songs = numbered(40);
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let mut q = Queue::new(Repeat::Off);
        assert!(q.replace_shuffled(
            refs[..10].iter().map(|s| track(s)).collect(),
            filling("PL1", 1)
        ));
        q.advance();
        q.advance();
        // The song after the current one stays: it may be loading already.
        let first: Vec<String> = ids(&q)[..4].iter().map(|s| s.to_string()).collect();
        let more: Vec<Track> = (10..40).map(|i| track(&i.to_string())).collect();
        q.fill_from("PL1", 1, more, true, true).unwrap();
        assert_eq!(ids(&q)[..4], first);
        assert_ne!(ids(&q)[4..], refs[4..]);
        let mut all = ids(&q);
        all.sort_by_key(|s| s.parse::<u32>().unwrap());
        assert_eq!(all, refs);
        q.toggle_shuffle();
        assert_eq!(ids(&q), refs);
        // Pages after it's off join in order.
        q.fill_from("PL1", 1, vec![track("40")], false, true)
            .unwrap();
        assert_eq!(ids(&q).last(), Some(&"40"));
    }

    #[test]
    fn a_saved_session_keeps_the_songs_around_the_current_one() {
        let songs: Vec<String> = (0..300).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let q = queue(&refs, 120, Repeat::Off);
        let (saved, i) = q.saved().unwrap();
        assert_eq!((saved.len(), i), (200, 50));
        assert_eq!(saved[i].id, "120");
        let q = queue(&refs[..10], 3, Repeat::Off);
        let (saved, i) = q.saved().unwrap();
        assert_eq!((saved.len(), i), (10, 3));
        assert!(Queue::new(Repeat::Off).saved().is_none());
    }

    #[test]
    fn a_saved_session_stays_shuffled() {
        let songs: Vec<String> = (0..300).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = songs.iter().map(String::as_str).collect();
        let mut q = queue(&refs, 0, Repeat::Off);
        q.toggle_shuffle();
        let (saved, i) = q.saved().unwrap();
        let order = q.saved_order().unwrap();
        // Only the songs it keeps, in the order they had.
        let mut kept: Vec<&str> = saved.iter().map(|t| t.id.as_str()).collect();
        kept.sort_by_key(|s| s.parse::<u32>().unwrap());
        assert_eq!(order, kept);

        let mut back = Queue::new(Repeat::Off);
        back.adopt(saved.to_vec(), i, Some(order));
        assert!(back.shuffled());
        back.toggle_shuffle();
        assert_eq!(ids(&back), kept);
        assert!(queue(&refs, 0, Repeat::Off).saved_order().is_none());
    }

    #[test]
    fn smart_shuffles_songs_are_still_its_after_a_restart() {
        let songs: Vec<Track> = ["a", "b", "c", "d", "e", "f", "g", "h"].map(track).into();
        let mut q = Queue::new(Repeat::Off);
        q.replace_shuffled(songs, None);
        q.mix_in(vec![track("r1"), track("r2")]);
        let (saved, i) = q.saved().unwrap();
        let (order, mixed) = (q.saved_order(), q.saved_mixed());
        assert_eq!(mixed, ["r1", "r2"]);

        let mut back = Queue::new(Repeat::Off);
        back.adopt(saved.to_vec(), i, order);
        back.restore_mixed(mixed);
        assert!(back.is_mixed("r1"));
        // Shuffle off: they go, rather than all landing after the song playing.
        back.toggle_shuffle();
        assert!(
            !back.tracks.iter().any(|t| t.id.starts_with('r')),
            "{:?}",
            ids(&back)
        );
        assert_eq!(back.tracks.len(), 8);
    }
}
