//! fastube-signin: the sign-in child process.
//!
//! Owns the only event loop in this process (tao + wry would otherwise
//! fight the app's loop), opens a small resizable WebView2 window on
//! Google's real login page, and watches for the session cookie:
//!
//! - once `music.youtube.com` sees a `SAPISID` cookie, the full cookie
//!   header is printed and the process exits;
//! - closing the window cancels;
//! - anything that breaks before that reports a failure.
//!
//! stdout contract (the parent parses the LAST stdout line, so nothing
//! else may be printed to stdout):
//!
//! ```text
//! cookie <name=value; name=value; ...>   exit 0
//! cancelled                              exit 0
//! failed <reason>                        exit 1
//! ```
//!
//! The captured header is secrets - it goes to stdout exactly once, is
//! never logged again, and the parent stores it in the vault (see
//! examples/session.rs). Diagnostics ride stderr.
//!
//! Device-bound sessions (DBSC): the opt-out switch lives in WebView2
//! interfaces that webview2-com 0.39.1 (wry 0.57's binding) does not
//! generate - no `DeviceBound*`/`DBSC` symbols exist in the crate - so
//! there is nothing to disable from here yet. Google does not enforce
//! DBSC on YouTube Music sessions today; revisit when the bindings gain
//! the interfaces (see HANDOVER M3 notes).

use std::cell::{Cell, RefCell};
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{PageLoadEvent, WebContext, WebView, WebViewBuilder};

/// Google's real login page, landing back on YouTube Music.
const LOGIN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube\
     &continue=https%3A%2F%2Fmusic.youtube.com%2F";
/// The URL whose cookies decide success (the continue target).
const CHECK_URL: &str = "https://music.youtube.com/";
const WINDOW_TITLE: &str = "Sign in with Google - FasTUBE";
/// Fallback cookie-poll cadence between page loads (a finished page load
/// always triggers an immediate check).
const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// Hard cap on the whole run: generous for 2FA and Google's risk checks,
/// short enough not to leave a zombie webview behind. Timeout reports
/// `failed` - `cancelled` stays reserved for the user closing the window.
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// The cookie whose presence marks a usable YouTube Music session.
const SESSION_COOKIE: &str = "SAPISID";

/// User event waking the loop the moment the page-load handler saw
/// something worth checking.
enum Wake {
    Poll,
}

/// Where the run stands. `Cookie`/`Printed` mean the last stdout line is
/// already out, so no other path may print.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Pending,
    Cookie,
    Printed,
}

/// Shared between the WebView2 page-load callback and the tao event loop;
/// both run on this thread, hence the Rc + RefCell.
struct Shared {
    webview: RefCell<Option<WebView>>,
    outcome: Cell<Outcome>,
    /// True between a page's Started and Finished: cookie polling skips
    /// then, the synchronous WebView2 IPC would only contend with the load.
    loading: Cell<bool>,
    load_started: Cell<Option<Instant>>,
    /// When this run began; the timeout is measured from here.
    started: Instant,
}

fn main() {
    if let Err(reason) = run() {
        println!("failed {reason}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let profile = parse_profile_arg(std::env::args().skip(1))?;
    std::fs::create_dir_all(&profile).map_err(|e| format!("profile dir: {e}"))?;

    let event_loop = EventLoopBuilder::<Wake>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let shared = Rc::new(Shared {
        webview: RefCell::new(None),
        outcome: Cell::new(Outcome::Pending),
        loading: Cell::new(false),
        load_started: Cell::new(None),
        started: Instant::now(),
    });

    let window = WindowBuilder::new()
        .with_title(WINDOW_TITLE)
        .with_inner_size(LogicalSize::new(460.0, 640.0))
        .with_resizable(true)
        .build(&event_loop)
        .map_err(|e| format!("window: {e}"))?;

    // The context pins the WebView2 user-data folder to the given profile,
    // so cookies survive restarts of this child and stay out of the app's
    // own profile. Kept alive for the webview's lifetime.
    let mut web_context = WebContext::new(Some(profile));

    let poll_on_load = Rc::clone(&shared);
    let wake_on_load = proxy.clone();
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(LOGIN_URL)
        .with_on_page_load_handler(move |event, _url| match event {
            PageLoadEvent::Started => {
                poll_on_load.loading.set(true);
                poll_on_load.load_started.set(Some(Instant::now()));
            }
            PageLoadEvent::Finished => {
                let now = Instant::now();
                if let Some(t) = poll_on_load.load_started.get() {
                    // Diagnostics only, and stderr: stdout stays clean for
                    // the parent's contract.
                    eprintln!(
                        "[signin] page loaded in {:.1?} (total {:.0?})",
                        now - t,
                        now - poll_on_load.started
                    );
                }
                poll_on_load.loading.set(false);
                // Check right when a page lands; the wake makes the loop
                // exit immediately if that check found the session.
                poll(&poll_on_load);
                let _ = wake_on_load.send_event(Wake::Poll);
            }
        })
        .build(&window)
        .map_err(|e| format!("webview: {e}"))?;
    *shared.webview.borrow_mut() = Some(webview);

    event_loop.run(move |event, _target, control_flow| {
        match event {
            // Wake::Poll: the page-load handler wants a check now.
            // Init / ResumeTimeReached: the periodic fallback cadence,
            // covering cookies set without a fresh page-load event.
            Event::UserEvent(Wake::Poll)
            | Event::NewEvents(StartCause::Init)
            | Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if shared.started.elapsed() > TIMEOUT && shared.outcome.get() == Outcome::Pending {
                    println!("failed sign-in timed out after 10 minutes");
                    shared.outcome.set(Outcome::Printed);
                    *control_flow = ControlFlow::ExitWithCode(1);
                    return;
                }
                if !shared.loading.get() {
                    poll(&shared);
                }
                if shared.outcome.get() == Outcome::Cookie {
                    *control_flow = ControlFlow::ExitWithCode(0);
                } else if shared.outcome.get() == Outcome::Pending {
                    *control_flow = ControlFlow::WaitUntil(Instant::now() + POLL_INTERVAL);
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if shared.outcome.get() == Outcome::Pending {
                    println!("cancelled");
                    shared.outcome.set(Outcome::Printed);
                }
                *control_flow = ControlFlow::ExitWithCode(0);
            }
            Event::LoopDestroyed if shared.outcome.get() == Outcome::Pending => {
                println!("cancelled");
                shared.outcome.set(Outcome::Printed);
            }
            _ => {}
        }
    })
}

/// Reads `--profile <dir>` / `--profile=<dir>`; anything else on the
/// command line is ignored (stderr notes it).
fn parse_profile_arg(args: impl Iterator<Item = String>) -> Result<std::path::PathBuf, String> {
    let mut profile = None;
    let mut rest = args.peekable();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--profile" => profile = rest.next(),
            value if value.starts_with("--profile=") => {
                profile = Some(value.trim_start_matches("--profile=").to_owned());
            }
            other => eprintln!("fastube-signin: ignoring argument {other}"),
        }
    }
    profile
        .map(std::path::PathBuf::from)
        .ok_or_else(|| "missing --profile <dir>".to_owned())
}

/// One cookie check: when the session cookie is there, the full header is
/// printed as the last stdout line and the outcome flips to `Cookie`.
/// Poll errors are transient (mid-navigation) and just mean "not yet".
fn poll(shared: &Shared) {
    if shared.outcome.get() != Outcome::Pending {
        return;
    }
    let webview_ref = shared.webview.borrow();
    let Some(webview) = webview_ref.as_ref() else {
        return;
    };
    let Ok(cookies) = webview.cookies_for_url(CHECK_URL) else {
        return;
    };
    if !cookies.iter().any(|c| c.name() == SESSION_COOKIE) {
        return;
    }
    let header = cookies
        .iter()
        .map(|c| format!("{}={}", c.name(), c.value()))
        .collect::<Vec<_>>()
        .join("; ");
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "cookie {header}");
    let _ = out.flush();
    shared.outcome.set(Outcome::Cookie);
}
