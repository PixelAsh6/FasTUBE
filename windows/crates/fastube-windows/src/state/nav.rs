//! Routes and the back/forward stacks (ported from TubeFast's nav state,
//! trimmed to the M4 route set).

/// The main navigation routes. The page routes carry the browse id their
/// content fetches with; every page click pushes onto the back/forward
/// stacks through [`Nav::go`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Home,
    Explore,
    Search,
    Settings,
    /// A playlist page by playlist id (`PL...` / `RD...`); clicking a
    /// sidebar playlist opens it (and drives the sidebar's highlight).
    Collection(String),
    /// An album release page by browse id (`MPREb...`).
    Album(String),
    /// An artist page by channel id (`UC...`).
    Artist(String),
    /// One mood's playlist list: the mood's browse params plus its tile
    /// title. Not restorable from settings (params are opaque one-time
    /// strings), so a restart lands on Home instead.
    Mood(String, String),
}

impl Route {
    /// The settings key the last page persists under. Id-carrying
    /// routes persist only their kind, and [`Self::from_key`] falls
    /// back to Home for them: the browse ids are session state, so a
    /// restart reopens the app on Home instead of a phantom page.
    pub fn key(&self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Explore => "explore",
            Self::Search => "search",
            Self::Settings => "settings",
            Self::Collection(_) => "collection",
            Self::Album(_) => "album",
            Self::Artist(_) => "artist",
            Self::Mood(_, _) => "mood",
        }
    }

    /// The route a settings key names; unknown or id-carrying keys fall
    /// back to Home.
    pub fn from_key(key: &str) -> Self {
        match key {
            "explore" => Self::Explore,
            "search" => Self::Search,
            "settings" => Self::Settings,
            _ => Self::Home,
        }
    }
}

pub struct Nav {
    pub route: Route,
    back: Vec<Route>,
    forward: Vec<Route>,
    /// What the user typed in the top search field; survives navigation.
    pub search_text: String,
}

impl Nav {
    pub fn new() -> Self {
        Self {
            route: Route::Home,
            back: Vec::new(),
            forward: Vec::new(),
            search_text: String::new(),
        }
    }

    /// Navigates to `route`, pushing the current one onto the back stack
    /// and clearing the forward stack (a new branch of history).
    pub fn go(&mut self, route: Route) {
        if route != self.route {
            self.back.push(self.route.clone());
            self.forward.clear();
            self.route = route;
        }
    }

    /// Steps back; answers whether there was anywhere to go.
    pub fn back(&mut self) -> bool {
        match self.back.pop() {
            Some(route) => {
                self.forward.push(self.route.clone());
                self.route = route;
                true
            }
            None => false,
        }
    }

    /// Steps forward after a back step; answers whether there was anywhere.
    pub fn forward(&mut self) -> bool {
        match self.forward.pop() {
            Some(route) => {
                self.back.push(self.route.clone());
                self.route = route;
                true
            }
            None => false,
        }
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

impl Default for Nav {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_and_forward_round_trip() {
        let mut nav = Nav::new();
        nav.go(Route::Explore);
        nav.go(Route::Search);
        assert!(nav.can_go_back());
        assert!(!nav.can_go_forward());
        assert!(nav.back());
        assert_eq!(nav.route, Route::Explore);
        assert!(nav.forward());
        assert_eq!(nav.route, Route::Search);
    }

    #[test]
    fn a_new_navigation_clears_forward() {
        let mut nav = Nav::new();
        nav.go(Route::Explore);
        nav.back();
        nav.go(Route::Settings);
        assert!(!nav.can_go_forward());
        assert_eq!(nav.route, Route::Settings);
    }

    #[test]
    fn keys_round_trip() {
        assert_eq!(Route::from_key(Route::Explore.key()), Route::Explore);
        assert_eq!(Route::from_key("nonsense"), Route::Home);
        // Id-carrying routes persist only their kind; the restore lands
        // on Home rather than a phantom page.
        assert_eq!(
            Route::from_key(Route::Collection("PLx".into()).key()),
            Route::Home
        );
        assert_eq!(
            Route::from_key(Route::Album("MPREbx".into()).key()),
            Route::Home
        );
        assert_eq!(
            Route::from_key(Route::Artist("UCx".into()).key()),
            Route::Home
        );
    }

    /// Every page click branches history: back walks the chain, forward
    /// replays it, and a page carrying an id compares by the id.
    #[test]
    fn page_routes_push_and_rewind() {
        let mut nav = Nav::new();
        nav.go(Route::Home);
        nav.go(Route::Album("MPREbdisco".into()));
        nav.go(Route::Artist("UCpunk".into()));
        assert_eq!(nav.route, Route::Artist("UCpunk".into()));
        assert!(nav.back());
        assert_eq!(nav.route, Route::Album("MPREbdisco".into()));
        nav.go(Route::Collection("PLdrive".into()));
        assert!(!nav.can_go_forward());
        // A fresh go branches history: nothing to forward into.
        assert!(!nav.forward());
        assert!(nav.back());
        assert_eq!(nav.route, Route::Album("MPREbdisco".into()));
        // Mood routes carry params + title; equality covers both.
        nav.go(Route::Mood("AAgB".into(), "Chill".into()));
        assert_eq!(nav.route, Route::Mood("AAgB".into(), "Chill".into()));
    }
}
