//! The backend owns the DJ cursor. Only one page may be in flight, and
//! only the load that requested it can change playback or save history.

use super::{Command, Event, RADIO_TIMEOUT, Worker};
use crate::account_cache::{self, Cache};
use crate::dj::{self, Answer, History, Programme};
use librespot_connect::StreamProgress;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub(super) struct Playback {
    account: String,
    programme: Programme,
    initial: bool,
    play: bool,
    stream: Option<mpsc::WeakUnboundedSender<StreamProgress>>,
    pending: Option<JoinHandle<()>>,
    jump: bool,
    can_jump: bool,
    failures: u8,
}

impl Playback {
    fn new(account: String, play: bool) -> Self {
        Self {
            account,
            programme: Programme::default(),
            initial: true,
            play,
            stream: None,
            pending: None,
            jump: false,
            can_jump: false,
            failures: 0,
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        if let Some(task) = self.pending.take() {
            task.abort();
        }
    }
}

impl Worker {
    pub(super) fn cancel_dj_request(&mut self) {
        if let Some(task) = self.dj_request.take() {
            task.abort();
        }
    }

    pub(super) fn dj_suggestions(&self, serial: u64) {
        let Some(engine) = self.engine.as_ref().filter(|engine| {
            super::same_account(&engine.session().username(), self.api.account().as_ref())
        }) else {
            return;
        };
        let session = engine.session().clone();
        let proxy = self.engine_config.proxy.clone();
        let events = self.events.clone();
        let waker = self.waker.clone();
        let current = engine.cluster().fresh();
        tokio::spawn(async move {
            let uri = current.as_ref().and_then(crate::connect_state::current_uri);
            let request = dj::interaction::suggestions(&session, &proxy, uri);
            if let Ok(Ok(prompts)) =
                tokio::time::timeout(std::time::Duration::from_secs(8), request).await
            {
                let _ = events.send(Event::DjSuggestions { serial, prompts });
                waker.wake();
            }
        });
    }

    /// An existing DJ programme can keep playing while a request is pending.
    /// A request is never retried, even when its acknowledgement is lost.
    pub(super) fn ask_dj(&mut self, prompt: String, serial: u64, suggested: bool) {
        self.cancel_dj_request();
        let Some(engine) = self.engine.as_ref().filter(|engine| {
            super::same_account(&engine.session().username(), self.api.account().as_ref())
        }) else {
            self.emit(Event::DjAnswer {
                serial,
                generation: self.load_generation,
                result: Err("Spotify DJ: reconnect the built-in player.".into()),
            });
            return;
        };
        let session = engine.session().clone();
        let mut active = engine.confirmed_dj();
        let replies = engine.dj_replies();
        // A prompt sent to ordinary playback can return OK without a reply.
        // Open DJ paused and wait for Spotify to confirm registration instead.
        if active.borrow().is_none() && self.dj.is_none() {
            self.start_dj(false);
        }
        let generation = self.load_generation;
        let proxy = self.engine_config.proxy.clone();
        let events = self.events.clone();
        let waker = self.waker.clone();
        self.dj_request = Some(tokio::spawn(async move {
            let result = async {
                let current = tokio::time::timeout(
                    std::time::Duration::from_secs(25),
                    active.wait_for(Option::is_some),
                )
                .await
                .map_err(|_| "Spotify DJ: player did not become ready.")?
                .map_err(|_| "Spotify DJ: player disconnected.")?
                .clone()
                .ok_or("Spotify DJ: no active device.")?;
                tokio::time::timeout(
                    std::time::Duration::from_secs(45),
                    dj::interaction::request(
                        &session, &proxy, &prompt, &current, replies, suggested,
                    ),
                )
                .await
                .map_err(|_| "Spotify DJ: request timed out.")?
                .map(Box::new)
                .map_err(|error| error.to_string())
            }
            .await;
            let _ = events.send(Event::DjAnswer {
                serial,
                generation,
                result,
            });
            waker.wake();
        }));
    }

    /// Never go through start_dj: that would switch to an unrelated set.
    pub(super) async fn play_requested_dj(&mut self, answer: Box<Answer>) {
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let account = engine.session().username();
        if !super::same_account(&account, self.api.account().as_ref()) {
            return;
        }
        let history = match &self.dj {
            Some(show) if show.account == account => Some(show.programme.history.clone()),
            _ => account_cache::read(&self.dirs.dj_cache_file(&account), &account).await,
        };
        self.cancel_context_load();
        self.resume = None;
        self.dj = Some(Playback::new(account, true));
        // Unlike an unsolicited page the requested set may deliberately repeat a song.
        self.dj_page(Ok(answer), None);
        if let (Some(show), Some(history)) = (&mut self.dj, history) {
            show.programme.history = history;
        }
    }

    pub(super) fn start_dj(&mut self, play: bool) {
        let Some(engine) = self.engine.as_ref() else {
            return;
        };
        let account = engine.session().username();
        if let Some(show) = &mut self.dj
            && show.account == account
            && let Some(sender) = show.stream.as_ref().and_then(|weak| weak.upgrade())
        {
            if show.can_jump {
                show.can_jump = false;
                if engine.dj_jump(&sender).is_err() {
                    self.emit(Event::Error("Could not change DJ segment.".into()));
                }
            } else {
                show.jump = true;
                self.read_dj_page();
            }
            return;
        }
        self.cancel_context_load();
        self.dj = Some(Playback::new(account, play));
        self.read_dj_page();
    }

    /// If registration was lost before the first page there is no Connect
    /// snapshot to resume. In-flight continuations resume on stream progress.
    pub(super) fn resume_dj_start(&mut self) {
        if self.dj.as_ref().is_some_and(|show| show.stream.is_none()) {
            self.read_dj_page();
        }
    }

    fn read_dj_page(&mut self) {
        let (Some(show), Some(engine)) = (&mut self.dj, &self.engine) else {
            return;
        };
        if show.pending.is_some() || show.account != engine.session().username() {
            return;
        }
        let session = engine.session().clone();
        let commands = self.commands.clone();
        let generation = self.load_generation;
        let cursor = show.programme.cursor.path();
        let history = show
            .initial
            .then(|| (self.dirs.dj_cache_file(&show.account), show.account.clone()));
        let retry = show.failures;
        show.pending = Some(tokio::spawn(async move {
            if retry > 0 {
                tokio::time::sleep(std::time::Duration::from_secs(2_u64.pow(retry.into()))).await;
            }
            let history = match history {
                Some((path, account)) => account_cache::read(&path, &account).await,
                None => None,
            };
            let result = tokio::time::timeout(RADIO_TIMEOUT, dj::read(&session, cursor))
                .await
                .map_err(anyhow::Error::from)
                .and_then(|read| read)
                .map(Box::new);
            let _ = commands.send(Command::DjPage {
                generation,
                result,
                history,
            });
        }));
    }

    pub(super) fn dj_page(
        &mut self,
        result: anyhow::Result<Box<Answer>>,
        history: Option<History>,
    ) {
        let Some(show) = &mut self.dj else { return };
        show.pending = None;
        let Some(engine) = &self.engine else { return };
        if show.account != engine.session().username() {
            return;
        }
        if let Some(history) = history {
            show.programme.history = history;
        }
        let answer = match result {
            Ok(answer) => *answer,
            Err(error) => {
                // A stale continuation can expire while paused. Reopen once,
                // never retry an account refusal or a rate limit in a loop.
                use librespot_core::error::ErrorKind;
                let kind = error
                    .downcast_ref::<librespot_core::Error>()
                    .map(|error| error.kind);
                let limited = matches!(
                    kind,
                    Some(
                        ErrorKind::ResourceExhausted
                            | ErrorKind::PermissionDenied
                            | ErrorKind::Unauthenticated
                    )
                );
                if !limited && show.failures < 2 {
                    show.failures += 1;
                    if show.failures == 2 {
                        show.programme.cursor = Default::default();
                    }
                    self.read_dj_page();
                } else {
                    log::warn!("DJ page unavailable ({kind:?})");
                    self.cancel_context_load();
                    self.emit(Event::Error(
                        "Spotify couldn't continue DJ. Try DJ again later.".into(),
                    ));
                }
                return;
            }
        };
        show.failures = 0;
        show.initial = false;
        let Ok(page) = show.programme.accept(answer) else {
            self.cancel_context_load();
            self.emit(Event::Error(
                "Spotify has no fresh DJ segment right now.".into(),
            ));
            return;
        };
        if page.tracks.is_empty() {
            self.read_dj_page();
            return;
        }
        let sent = if let Some(weak) = &show.stream {
            let Some(sender) = weak.upgrade() else {
                self.cancel_context_load();
                return;
            };
            engine.dj_append(&sender, page)
        } else {
            let (sender, mut progress) = mpsc::unbounded_channel();
            let commands = self.commands.clone();
            let generation = self.load_generation;
            show.stream = Some(sender.downgrade());
            tokio::spawn(async move {
                while let Some(update) = progress.recv().await {
                    if commands
                        .send(Command::DjProgress { generation, update })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            engine.dj_start(sender, page, show.play)
        };
        if sent.is_err() {
            self.cancel_context_load();
            self.emit(Event::Error("The local player couldn't load DJ.".into()));
        }
    }

    pub(super) async fn dj_progress(&mut self, update: StreamProgress) {
        let Some(show) = &mut self.dj else { return };
        if let Some(uri) = update.started
            && show.programme.started(uri)
        {
            let path = self.dirs.dj_cache_file(&show.account);
            let cache = Cache::new(show.account.clone(), show.programme.history.clone());
            if let Err(error) = account_cache::write(&path, &cache).await {
                log::warn!("could not save DJ history: {error}");
            }
        }
        show.can_jump = update.can_jump;
        if show.jump && show.can_jump {
            show.jump = false;
            self.start_dj(true);
        } else if update.remaining <= dj::LOW_WATER {
            self.read_dj_page();
        }
    }
}
