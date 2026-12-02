//! How one song gives way to the next (Settings › Playback): the styles and
//! what older settings meant in their terms.

/// The transition styles. The styles that don't fade still swap songs the
/// keep-playing way: the old one plays on at full volume while the next
/// loads, and steps aside in a declick's time once it does - so a skip never
/// waits on the network in silence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransitionStyle {
    /// Songs play one at a time; their ends are theirs.
    #[default]
    Normal,
    /// Consecutive songs chain sample-accurately at their ends.
    Gapless,
    /// Songs fade into each other over the set length.
    Crossfade,
    /// The crossfade rides a filter sweep: the outgoing song muffles away,
    /// the incoming one opens up, and together they hold the level.
    SmartFade,
}

impl TransitionStyle {
    pub const ALL: [TransitionStyle; 4] = [
        Self::Normal,
        Self::Gapless,
        Self::Crossfade,
        Self::SmartFade,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Gapless => "gapless",
            Self::Crossfade => "crossfade",
            Self::SmartFade => "smart_fade",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "normal" => Self::Normal,
            "gapless" => Self::Gapless,
            "crossfade" => Self::Crossfade,
            "smart_fade" => Self::SmartFade,
            _ => return None,
        })
    }

    /// Whether a song's natural end chains the next one behind it, staged
    /// sample-accurately (the styles that fade own their ends instead).
    pub fn chains(self) -> bool {
        matches!(self, Self::Gapless)
    }

    /// Whether a song fades into the one after it.
    pub fn fades(self) -> bool {
        matches!(self, Self::Crossfade | Self::SmartFade)
    }

    /// Whether a crossfade rides the filter sweep.
    pub fn sweeps(self) -> bool {
        matches!(self, Self::SmartFade)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => crate::tr!("settings-transition-normal"),
            Self::Gapless => crate::tr!("settings-transition-gapless"),
            Self::Crossfade => crate::tr!("settings-transition-crossfade"),
            Self::SmartFade => crate::tr!("settings-transition-smartfade"),
        }
    }
}

/// What the settings before the styles existed meant: crossfade won over
/// gapless when both were on (the toggle row for gapless showed off then).
pub fn migrate(gapless: bool, crossfade: bool) -> TransitionStyle {
    match (gapless, crossfade) {
        (false, false) => TransitionStyle::Normal,
        (true, false) => TransitionStyle::Gapless,
        (_, true) => TransitionStyle::Crossfade,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip() {
        for s in [
            TransitionStyle::Normal,
            TransitionStyle::Gapless,
            TransitionStyle::Crossfade,
            TransitionStyle::SmartFade,
        ] {
            assert_eq!(TransitionStyle::from_key(s.key()), Some(s));
        }
        assert_eq!(TransitionStyle::from_key("sped_up"), None);
    }

    #[test]
    fn old_settings_map_to_their_style() {
        assert_eq!(migrate(false, false), TransitionStyle::Normal);
        assert_eq!(migrate(true, false), TransitionStyle::Gapless);
        assert_eq!(migrate(false, true), TransitionStyle::Crossfade);
        // Both on was the crossfade's doing: its toggle crowded the other off.
        assert_eq!(migrate(true, true), TransitionStyle::Crossfade);
    }

    #[test]
    fn the_styles_own_their_ends_and_skips() {
        assert!(!TransitionStyle::Normal.fades());
        assert!(TransitionStyle::Gapless.chains());
        assert!(!TransitionStyle::Crossfade.chains());
        assert!(TransitionStyle::Crossfade.fades());
        assert!(TransitionStyle::SmartFade.fades());
        assert!(TransitionStyle::SmartFade.sweeps());
        assert!(!TransitionStyle::Crossfade.sweeps());
        // The styles that don't fade are the ones that swap skips instead.
        assert!(!TransitionStyle::Normal.chains() && !TransitionStyle::Normal.fades());
    }
}
