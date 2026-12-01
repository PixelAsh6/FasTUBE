//! Song-recognition state: one chip click, one 15 s capture window, one
//! fingerprint-and-ask, one verdict. The UI polls every frame for the
//! live bars and the phase; a match surfaces as a [`Signal::Found`]
//! that the app turns into a search. Nothing persists - no history,
//! and the network only runs after the click that started the window.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;
use std::time::Duration;

use fastube_core::recognize as engine;

use crate::recognize::{self, meter};

/// The capture window (one try per click).
pub const WINDOW: Duration = Duration::from_secs(15);

/// Audio shorter than this is not worth a request (a silent loopback
/// window: WASAPI hands out no frames at all while nothing plays).
const MIN_AUDIO_SECS: u32 = 1;

/// What the strip paints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// No run; the chips sit quiet in the search pill.
    #[default]
    Idle,
    /// Recording. `hearing` flips once real audio arrived (WASAPI
    /// loopback sends nothing at all while silence plays, so it also
    /// says "we have data" versus "still waiting for the device").
    Listening {
        hearing: bool,
        loopback: bool,
    },
    /// The window closed; the fingerprint and the ask are running.
    Identifying,
    /// The window ended without a match; the strip shows flat bars
    /// until the chip click dismisses it.
    NotFound,
}

/// What the app does in response to a poll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signal {
    /// A match: the query for the search field ("St. Anger Metallica").
    Found(String),
    /// A loopback window reached its end: resume what was paused.
    WindowEnded,
}

/// The messages the worker thread sends the UI thread.
enum Event {
    Identifying,
    Verdict(engine::Outcome),
}

#[derive(Default)]
pub struct Recognizer {
    phase: Phase,
    bars: [f32; meter::BARS],
    /// The live run's early-stop flag (the same flag its capture
    /// thread watches).
    stop: Arc<AtomicBool>,
    events: Option<Receiver<Event>>,
    capture: Option<recognize::Capture>,
    /// The run's source, for the strip's icon.
    source: Option<recognize::Source>,
    meter: meter::Meter,
    /// How much of the shared buffer the meter already saw.
    metered: usize,
}

impl Recognizer {
    /// Starts a run. False unless the state is idle (a "Nothing found"
    /// strip answers to dismiss, not to a restart).
    pub fn start(
        &mut self,
        source: recognize::Source,
        http: Arc<reqwest::blocking::Client>,
        audd_key: Option<String>,
    ) -> bool {
        if self.phase != Phase::Idle {
            return false;
        }
        self.metered = 0;
        self.bars = [0.0; meter::BARS];
        // The run's stop flag IS the capture's flag: a dismiss ends the
        // device wait the same way the window end does.
        let capture = recognize::Capture::new();
        self.stop = capture.stop.clone();
        self.capture = Some(capture.clone());
        let loopback = source.is_loopback();
        self.source = Some(source.clone());
        self.phase = Phase::Listening {
            hearing: false,
            loopback,
        };
        let (tx, rx) = channel::<Event>();
        self.events = Some(rx);
        let capture = self.capture.clone().expect("just set");
        let stop = self.stop.clone();

        // The worker: capture the window, then fingerprint what was
        // heard and ask. A dismissed run (the stop flag) skips the ask
        // entirely.
        std::thread::Builder::new()
            .name("recognize".into())
            .spawn(move || {
                let captured = match recognize::spawn(source, WINDOW, &capture).recv() {
                    Ok(Ok(())) if !stop.load(Ordering::Relaxed) => capture.since(0),
                    Ok(Err(e)) if !stop.load(Ordering::Relaxed) => {
                        let _ = tx.send(Event::Verdict(engine::Outcome::Failed(e)));
                        return;
                    }
                    // Dismissed mid-window, or the app shut down.
                    _ => return,
                };
                let enough = captured
                    .as_ref()
                    .is_some_and(|s| s.samples.len() >= s.rate as usize * MIN_AUDIO_SECS as usize);
                let verdict = match captured {
                    Some(snapshot) if enough => {
                        let _ = tx.send(Event::Identifying);
                        engine::listen_once(
                            &http,
                            &snapshot.samples,
                            snapshot.rate,
                            audd_key.as_deref(),
                        )
                    }
                    _ => {
                        tracing::info!("recognize: under a second of audio, nothing to ask about");
                        engine::Outcome::Nothing
                    }
                };
                let _ = tx.send(Event::Verdict(verdict));
            })
            .expect("spawn the recognition worker");
        true
    }

    /// Cancels a live run (the chip click while listening). True when a
    /// run actually stopped, so the app can resume what it paused.
    pub fn cancel(&mut self) -> bool {
        if !matches!(self.phase, Phase::Listening { .. } | Phase::Identifying) {
            return false;
        }
        self.stop.store(true, Ordering::Relaxed);
        self.finish(Phase::Idle);
        true
    }

    /// Puts away the "Nothing found" strip.
    pub fn dismiss(&mut self) {
        if self.phase == Phase::NotFound {
            self.finish(Phase::Idle);
        }
    }

    /// True while a capture or an ask is in flight (the strip owns the
    /// pill; a chip click then means cancel).
    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Listening { .. } | Phase::Identifying)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// The source the live run listens through.
    pub fn source(&self) -> Option<&recognize::Source> {
        self.source.as_ref()
    }

    /// The latest bars, 0 to 1; flat when nothing updates them.
    pub fn bars(&self) -> [f32; meter::BARS] {
        self.bars
    }

    /// Drains worker messages and meters the live audio. Answers at
    /// most one signal per pass.
    pub fn poll(&mut self) -> Option<Signal> {
        if let (Some(capture), true) = (&self.capture, self.busy())
            && let Some(snapshot) = capture.since(self.metered)
        {
            self.metered += snapshot.samples.len();
            let rate = snapshot.rate;
            if let Some(bars) = self.meter.update(&snapshot.samples, rate) {
                self.bars = bars;
            }
            if !self.hearing() && snapshot.samples.iter().any(|s| s.abs() > 1e-4) {
                if let Phase::Listening { loopback, .. } = self.phase {
                    self.phase = Phase::Listening {
                        hearing: true,
                        loopback,
                    };
                }
            }
        }
        let mut signal = None;
        let mut events = self.events.take();
        if let Some(rx) = &mut events {
            while let Ok(event) = rx.try_recv() {
                match event {
                    Event::Identifying => self.phase = Phase::Identifying,
                    Event::Verdict(engine::Outcome::Found(m)) => {
                        signal = Some(Signal::Found(m.query()));
                        self.finish(Phase::Idle);
                        events = None;
                        break;
                    }
                    Event::Verdict(engine::Outcome::Nothing) => {
                        self.finish(Phase::NotFound);
                        return Some(Signal::WindowEnded);
                    }
                    Event::Verdict(engine::Outcome::Failed(e)) => {
                        tracing::warn!("recognize: {e}");
                        self.finish(Phase::NotFound);
                        return Some(Signal::WindowEnded);
                    }
                }
            }
        }
        self.events = events;
        signal
    }

    /// Ends a run in `phase`: the strip state moves on, the worker's
    /// handles drop.
    fn finish(&mut self, phase: Phase) {
        self.phase = phase;
        self.events = None;
        self.capture = None;
        self.source = None;
    }

    fn hearing(&self) -> bool {
        matches!(
            self.phase,
            Phase::Listening {
                hearing: true,
                ..
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worker(phase: Phase, event: Event) -> Recognizer {
        let (tx, rx) = channel();
        tx.send(event).unwrap();
        let mut r = Recognizer::default();
        r.phase = phase;
        r.events = Some(rx);
        r
    }

    #[test]
    fn a_found_verdict_becomes_a_query_and_closes_the_run() {
        let mut r = worker(
            Phase::Identifying,
            Event::Verdict(engine::Outcome::Found(engine::Match {
                title: "St. Anger".into(),
                artist: "Metallica".into(),
            })),
        );
        assert_eq!(
            r.poll(),
            Some(Signal::Found("St. Anger Metallica".into()))
        );
        assert_eq!(r.phase(), Phase::Idle, "the strip closes on a match");
        assert!(!r.busy());
        assert!(r.poll().is_none(), "the closed run sends nothing more");
    }

    #[test]
    fn a_clean_miss_lands_on_the_flat_strip_with_the_resume_signal() {
        let mut r = worker(
            Phase::Identifying,
            Event::Verdict(engine::Outcome::Nothing),
        );
        assert_eq!(r.poll(), Some(Signal::WindowEnded));
        assert_eq!(r.phase(), Phase::NotFound);
        r.dismiss();
        assert_eq!(r.phase(), Phase::Idle);
    }

    #[test]
    fn a_failed_ask_reads_the_same_way_but_logs() {
        let mut r = worker(
            Phase::Identifying,
            Event::Verdict(engine::Outcome::Failed("shazam: offline".into())),
        );
        assert_eq!(r.poll(), Some(Signal::WindowEnded));
        assert_eq!(r.phase(), Phase::NotFound);
    }

    #[test]
    fn identifying_moves_the_phase_and_then_waits() {
        let mut r = worker(
            Phase::Listening {
                hearing: true,
                loopback: true,
            },
            Event::Identifying,
        );
        assert_eq!(r.poll(), None);
        assert_eq!(r.phase(), Phase::Identifying);
    }

    #[test]
    fn cancel_stops_a_live_run_once() {
        let mut r = Recognizer::default();
        r.phase = Phase::Listening {
            hearing: false,
            loopback: true,
        };
        assert!(r.cancel());
        assert_eq!(r.phase(), Phase::Idle);
        assert!(!r.cancel(), "nothing left to cancel");
        assert_eq!(r.poll(), None);
    }

    #[test]
    fn start_refuses_when_not_idle() {
        let mut r = Recognizer::default();
        r.phase = Phase::Listening {
            hearing: false,
            loopback: false,
        };
        // The guard answers before any client or device is touched.
        assert!(!r.start(
            recognize::Source::Loopback {
                device: String::new()
            },
            std::sync::Arc::new(reqwest::blocking::Client::new()),
            None,
        ));
        assert_eq!(
            r.phase(),
            Phase::Listening {
                hearing: false,
                loopback: false,
            },
            "the refused start changed nothing"
        );
    }
}
