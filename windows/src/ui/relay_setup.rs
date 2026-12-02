//! The Cloudflare relay's setup, drawn inside its Account settings card: the
//! instructions, a pasted API token, and the deploy running itself. Ends collapsed,
//! with the relay's workers.dev address as the row's description. The Remove pill
//! opens the same card in its removing mode, which deletes the worker instead.

use egui::{Align2, Color32, RichText, Ui, pos2};

use super::theme;
use super::widgets::{loader, pill, ui_text};
use crate::relay;
use futures_util::FutureExt;

/// Where the setup stands.
pub enum Step {
    /// The token field, waiting for Deploy.
    Idle,
    /// Listing the accounts the token sees.
    Listing,
    /// The token sees several accounts: one picked, Deploy on the right.
    Picking,
    /// A deploy running.
    Deploying,
    /// The worker being deleted from the account.
    Removing,
    /// A deploy finished: the relay's address (the card collapses on the next frame).
    Done,
    /// Something failed; the words the API answered with.
    Failed(String),
}

/// The expanded card's state, held by the app while it's open.
pub struct Setup {
    pub token: String,
    pub step: Step,
    pub accounts: Vec<relay::Account>,
    /// The account the deploy targets, when there are several to pick from.
    pub picked: usize,
    /// Delete the worker instead of deploying it (the Remove pill's card).
    pub removing: bool,
    /// The Cloudflare account the relay was deployed into, when known.
    pub account: Option<String>,
    /// A workers.dev subdomain to set on the account before the address is read
    /// (one per account: it moves every worker's address with it).
    pub subdomain: String,
    /// Answers from the backend task, pumped by the app's update loop.
    pub inbox: Option<std::sync::mpsc::Receiver<Result<Answer, String>>>,
    /// Where relay-panic.log lives, once a task is in flight (the Drop note uses it).
    log: Option<std::path::PathBuf>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            token: String::new(),
            step: Step::Idle,
            accounts: Vec::new(),
            picked: 0,
            removing: false,
            account: None,
            subdomain: String::new(),
            inbox: None,
            log: None,
        }
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        // A card the app let go of while a task was still answering is the one way
        // its answer could go missing; the log says if that ever happened.
        if self.inbox.is_some()
            && let Some(dir) = &self.log
        {
            note(dir, "setup dropped with a task still in flight");
        }
    }
}

/// The one question the token answers: whose account(s) to deploy into.
#[derive(Debug)]
pub(crate) enum Answer {
    Accounts(Vec<relay::Account>),
    Live { url: String, account: String },
    Gone,
}

impl Setup {
    /// The card's opening state: `removing` deletes the worker instead of deploying
    /// it, into the `account` it lives in.
    pub fn open(removing: bool, account: Option<String>) -> Self {
        Self {
            token: String::new(),
            step: Step::Idle,
            accounts: Vec::new(),
            picked: 0,
            removing,
            account,
            subdomain: String::new(),
            inbox: None,
            log: None,
        }
    }
}

/// A line for `relay-panic.log` beside the app's data: the app has no console, so
/// panics and lost answers land in the file where the user can find them.
fn note(dir: &std::path::Path, line: &str) {
    use std::io::Write as _;
    let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir)
    else {
        return;
    };
    let _ = writeln!(
        f,
        "[{}] {line}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    );
}

impl Setup {
    /// Ask for the accounts the token sees; the first step of every deploy. The
    /// Remove card goes straight at the account the relay lives in instead.
    pub fn start(&mut self, backend: &crate::backend::Backend) {
        let token = self.token.trim().to_owned();
        if token.is_empty() {
            // Nothing to send Cloudflare: say so instead of a request that always
            // answers with an authentication error.
            self.step = Step::Failed(crate::tr!("relay-token-hint").to_owned());
            return;
        }
        let log = backend.data_dir().join("relay-panic.log");
        note(&log, "listing accounts begins");
        let (tx, rx) = std::sync::mpsc::channel::<Result<Answer, String>>();
        self.inbox = Some(rx);
        self.log = Some(log.clone());
        if self.removing {
            let Some(account) = self.account.clone() else {
                self.step = Step::Failed(crate::tr!("relay-remove-no-account").to_owned());
                return;
            };
            log::info!("relay: remove begins");
            self.step = Step::Removing;
            backend.spawn(async move {
                let out = catch("remove", async {
                    relay::remove(&token, &account).await.map(|_| Answer::Gone)
                })
                .await;
                note(&log, &format!("remove answered: {out:?}"));
                let _ = tx.send(out);
            });
            return;
        }
        log::info!("relay: start begins");
        self.step = Step::Listing;
        backend.spawn(async move {
            let out = catch("list", async {
                relay::list_accounts(&token).await.map(Answer::Accounts)
            })
            .await;
            note(&log, &format!("list answered: {out:?}"));
            let _ = tx.send(out);
        });
    }

    /// Deploy into the picked account; the last step.
    fn deploy(&mut self, backend: &crate::backend::Backend) {
        log::info!(
            "relay: deploy begins for picked={} of {}",
            self.picked,
            self.accounts.len()
        );
        let Some(account) = self
            .accounts
            .get(self.picked.min(self.accounts.len().saturating_sub(1)))
        else {
            // Never a silent no-op: deploy without a listed account is a bug upstream
            // of this call (the pill only offers it once accounts are in).
            self.step = Step::Failed(
                "no account to deploy into - the token's accounts were never listed".to_owned(),
            );
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel::<Result<Answer, String>>();
        self.inbox = Some(rx);
        self.step = Step::Deploying;
        let token = self.token.trim().to_owned();
        let account = account.id.clone();
        let account_id = account.clone();
        let subdomain = self.subdomain.trim().to_owned();
        let subdomain = (!subdomain.is_empty()).then_some(subdomain);
        let log = match &self.log {
            Some(l) => l.clone(),
            None => backend.data_dir().join("relay-panic.log"),
        };
        note(&log, "deploy begins");
        backend.spawn(async move {
            let out = catch("deploy", async {
                relay::deploy(&token, &account, subdomain.as_deref())
                    .await
                    .map(|url| Answer::Live {
                        url,
                        account: account_id,
                    })
            })
            .await;
            note(&log, &format!("deploy answered: {out:?}"));
            let _ = tx.send(out);
        });
    }

    /// Consume the task's answer, if it came in this frame.
    fn answer(&mut self) -> Option<Answer> {
        match self.inbox.as_ref()?.try_recv() {
            Ok(Ok(a)) => Some(a),
            Ok(Err(e)) => {
                self.step = Step::Failed(e);
                None
            }
            // The task died without answering: say so once, never hang, never spam.
            // A panic it caught lands in relay-panic.log (the app has no console).
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                if let Some(l) = self.log.clone() {
                    note(&l, "the task ended without an answer");
                }
                self.inbox = None;
                self.step = Step::Failed(
                    "the task died without an answer. relay-panic.log in the app data folder has the details, if any.".to_owned(),
                );
                log::warn!("relay: the task ended without an answer");
                None
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
        }
    }
}

/// Run one of the relay calls, catching its panics into an error answer: a task
/// that dies silently would otherwise leave the setup screen hanging forever.
async fn catch(
    what: &str,
    fut: impl std::future::Future<Output = Result<Answer, String>>,
) -> Result<Answer, String> {
    match std::panic::AssertUnwindSafe(fut).catch_unwind().await {
        Ok(out) => out,
        Err(p) => {
            let msg = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_else(|| "unknown panic".to_owned());
            log::error!("relay: the {what} task panicked: {msg}");
            Err(format!("the {what} task panicked: {msg}"))
        }
    }
}

/// The blue the app's helper links render in.
fn link_color() -> Color32 {
    if theme::light() {
        Color32::from_rgb(0, 102, 204)
    } else {
        Color32::from_rgb(62, 166, 255)
    }
}

/// The expanded card, on the General page: the ListenBrainz anatomy - a row, a mini
/// label over a rounded field, a blue helper link, and the pills.
pub fn card(app: &mut super::App, setup: &mut Setup, ui: &mut Ui) {
    // An answer that came in settles the state before anything draws.
    match setup.answer() {
        Some(Answer::Accounts(accounts)) => {
            log::info!("relay: listing answered, {} account(s)", accounts.len());
            let alone = accounts.len() == 1;
            setup.accounts = accounts;
            setup.picked = 0;
            if alone {
                setup.deploy(&app.backend);
            } else {
                setup.step = Step::Picking;
            }
        }
        Some(Answer::Live { url, account }) => {
            log::info!("relay: deploy answered live: {url}");
            app.relay_url = Some(url.clone());
            app.relay_account = Some(account);
            crate::jam::set_relay(Some(url.clone()));
            app.toast(crate::tr!("relay-live-toast", url = url.as_str()));
            setup.step = Step::Done;
        }
        Some(Answer::Gone) => {
            log::info!("relay: the worker is deleted from the account");
            app.relay_url = None;
            app.relay_account = None;
            crate::jam::set_relay(None);
            app.toast(crate::tr!("relay-gone-toast"));
            setup.step = Step::Done;
        }
        None => {}
    }
    // Live collapses the card: the row above shows the address from here on.
    if matches!(setup.step, Step::Done) {
        app.relay_setup = None;
        return;
    }

    let mut start = false;
    let mut deploy = false;
    let mut cancel = false;

    let title = if setup.removing {
        crate::tr!("relay-remove-card-title")
    } else {
        crate::tr!("relay-deploy-title")
    };
    ui.label(
        RichText::new(title)
            .font(theme::semibold(14.5))
            .color(theme::text()),
    );
    ui.add_space(16.0);
    if setup.removing {
        dim(ui, crate::tr!("relay-remove-instructions"));
    } else {
        dim(ui, crate::tr!("relay-instructions-1"));
        dim(ui, crate::tr!("relay-instructions-2"));
        dim(ui, crate::tr!("relay-instructions-3"));
    }
    ui.add_space(10.0);

    let resp = super::text_field(
        ui,
        crate::tr!("relay-token-label"),
        &mut setup.token,
        false,
        crate::tr!("relay-token-hint"),
    );
    ui.horizontal(|ui| {
        ui.hyperlink_to(
            ui_text(
                crate::tr!("relay-token-link"),
                theme::regular(12.5),
                link_color(),
            ),
            "https://dash.cloudflare.com/profile/api-tokens",
        );
    });
    ui.add_space(8.0);
    // The workers.dev subdomain, for those who want the address their own: one per
    // account, and moving it moves every worker's address with it.
    super::text_field(
        ui,
        crate::tr!("relay-subdomain-label"),
        &mut setup.subdomain,
        false,
        crate::tr!("relay-subdomain-hint"),
    );
    ui.add_space(8.0);

    match &setup.step {
        Step::Failed(e) => {
            ui.label(
                RichText::new(e)
                    .font(theme::regular(13.0))
                    .color(theme::RED),
            );
            ui.add_space(8.0);
        }
        Step::Listing | Step::Deploying | Step::Removing => {
            loader(ui);
            ui.add_space(6.0);
            let phrase = if matches!(setup.step, Step::Listing) {
                crate::tr!("relay-working-listing")
            } else if matches!(setup.step, Step::Removing) {
                crate::tr!("relay-working-removing")
            } else {
                crate::tr!("relay-working-deploying")
            };
            dim(ui, phrase);
        }
        Step::Picking => {
            ui.add_space(6.0);
            dim(ui, crate::tr!("relay-pick-account"));
            let mut new_pick = setup.picked;
            for (i, name) in setup.accounts.iter().map(|a| &a.name).enumerate() {
                let (r, resp) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 26.0),
                    egui::Sense::click(),
                );
                let mark = if setup.picked == i {
                    theme::icon::CHECK
                } else {
                    ' '
                };
                ui.painter().text(
                    pos2(r.left() + 12.0, r.center().y),
                    Align2::LEFT_CENTER,
                    format!("{mark} {name}"),
                    theme::regular(13.5),
                    theme::text(),
                );
                if resp.clicked() {
                    new_pick = i;
                }
            }
            setup.picked = new_pick;
        }
        _ => {}
    }

    ui.horizontal(|ui| {
        ui.add_space(4.0);
        // Idle and Failed have no accounts yet: Deploy means list them first.
        // Only Picking holds accounts, so only there does Deploy mean upload.
        if matches!(setup.step, Step::Idle | Step::Failed(_)) {
            let (label, icon) = if setup.removing {
                (crate::tr!("relay-remove"), theme::icon::TRASH_2)
            } else {
                (crate::tr!("relay-deploy"), theme::icon::UPLOAD)
            };
            start |= pill(ui, label, Some(icon), true).clicked();
        } else if matches!(setup.step, Step::Picking) {
            deploy |= pill(
                ui,
                crate::tr!("relay-deploy"),
                Some(theme::icon::UPLOAD),
                true,
            )
            .clicked();
        }
        ui.add_space(10.0);
        cancel |= pill(ui, crate::tr!("relay-cancel"), None, false).clicked();
    });
    // Enter in the token field deploys too, like the ListenBrainz token's Enter.
    if resp.lost_focus()
        && ui.input(|i| i.key_pressed(egui::Key::Enter))
        && !setup.token.trim().is_empty()
        && matches!(setup.step, Step::Idle | Step::Failed(_))
    {
        start = true;
    }

    if start {
        if setup.removing {
            log::info!("relay: start() removing the worker");
        } else {
            log::info!("relay: start() listing accounts");
        }
        setup.start(&app.backend);
    }
    if deploy {
        log::info!("relay: deploy() uploading");
        setup.deploy(&app.backend);
    }
    if cancel {
        app.relay_setup = None;
    }
}

fn dim(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::regular(13.5))
            .color(theme::text_dim()),
    );
}
