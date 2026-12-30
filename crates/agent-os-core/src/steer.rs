use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, Notify};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SteerSource {
    VoicePartial,
    VoiceFinal,
    TextPartial,
    TextFinal,
    DomChange,
    SystemRecovery,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteerEvent {
    pub source: SteerSource,
    #[serde(default)]
    pub session: Option<u64>,
    /// A mic session can contain several independent utterances.
    #[serde(default)]
    pub utterance: Option<u64>,
    /// Full cumulative user utterance (for voice/text) or concise DOM diff summary
    pub text: String,
    /// Incremental words newly added since last steer (if any)
    pub delta: Option<String>,
    pub word_count: usize,
    pub is_final: bool,
    pub timestamp: DateTime<Utc>,
}

impl SteerEvent {
    pub fn voice_partial(full: impl Into<String>, delta: impl Into<String>, words: usize) -> Self {
        Self {
            session: None,
            utterance: None,
            source: SteerSource::VoicePartial,
            text: full.into(),
            delta: Some(delta.into()),
            word_count: words,
            is_final: false,
            timestamp: Utc::now(),
        }
    }

    pub fn voice_final(full: impl Into<String>, words: usize) -> Self {
        Self {
            session: None,
            utterance: None,
            source: SteerSource::VoiceFinal,
            text: full.into(),
            delta: None,
            word_count: words,
            is_final: true,
            timestamp: Utc::now(),
        }
    }

    pub fn text_partial(full: impl Into<String>, delta: impl Into<String>, words: usize) -> Self {
        Self {
            session: None,
            utterance: None,
            source: SteerSource::TextPartial,
            text: full.into(),
            delta: Some(delta.into()),
            word_count: words,
            is_final: false,
            timestamp: Utc::now(),
        }
    }

    pub fn text_final(full: impl Into<String>, words: usize) -> Self {
        Self {
            session: None,
            utterance: None,
            source: SteerSource::TextFinal,
            text: full.into(),
            delta: None,
            word_count: words,
            is_final: true,
            timestamp: Utc::now(),
        }
    }

    pub fn dom_change(diff: impl Into<String>) -> Self {
        let text = diff.into();
        let word_count = text.split_whitespace().count();
        Self {
            session: None,
            utterance: None,
            source: SteerSource::DomChange,
            text,
            delta: None,
            word_count,
            is_final: false,
            timestamp: Utc::now(),
        }
    }

    pub fn in_session(mut self, session: u64) -> Self {
        self.session = Some(session);
        self.utterance = Some(session);
        self
    }

    pub fn in_utterance(mut self, id: u64) -> Self {
        self.utterance = Some(id);
        self
    }

    pub fn extends(&self, earlier: &Self) -> bool {
        !earlier.is_final && self.utterance.is_some()
            && self.utterance == earlier.utterance && self.session == earlier.session
            && self.word_count > earlier.word_count
            && earlier.text.split_whitespace().zip(self.text.split_whitespace())
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    }

    pub fn is_user_intent(&self) -> bool {
        matches!(
            self.source,
            SteerSource::VoicePartial
                | SteerSource::VoiceFinal
                | SteerSource::TextPartial
                | SteerSource::TextFinal
        )
    }
}

/// Coordinates real-time mid-flight steers and instant emergency abort across UI, Voice, UIA, and Agent.
#[derive(Clone)]
pub struct SteeringHub {
    tx: broadcast::Sender<SteerEvent>,
    cancel_flag: Arc<AtomicBool>,
    cancel_epoch: Arc<AtomicU64>,
    cancel_notify: Arc<Notify>,
    paused_flag: Arc<AtomicBool>,
}

impl Default for SteeringHub {
    fn default() -> Self {
        Self::new()
    }
}

impl SteeringHub {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(256);
        Self {
            tx,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            cancel_epoch: Arc::new(AtomicU64::new(0)),
            cancel_notify: Arc::new(Notify::new()),
            paused_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SteerEvent> {
        self.tx.subscribe()
    }

    pub fn send(&self, event: SteerEvent) {
        let _ = self.tx.send(event);
    }

    pub fn reset_for_run(&self) {
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.paused_flag.store(false, Ordering::SeqCst);
    }

    pub fn cancel_epoch(&self) -> u64 {
        self.cancel_epoch.load(Ordering::SeqCst)
    }

    pub fn request_cancel(&self) {
        self.cancel_epoch.fetch_add(1, Ordering::SeqCst);
        self.cancel_flag.store(true, Ordering::SeqCst);
        // ALWAYS wake all async waiters and broadcast receivers — even on repeated Stop clicks!
        self.cancel_notify.notify_waiters();
        let mut wake = SteerEvent::dom_change("");
        wake.source = SteerSource::SystemRecovery;
        self.send(wake);
    }

    /// Resolves immediately if already cancelled, or the instant `request_cancel()` is called.
    pub async fn cancelled(&self) {
        loop {
            if self.is_cancelled() {
                return;
            }
            let notified = self.cancel_notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::SeqCst)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused_flag.store(paused, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.paused_flag.load(Ordering::SeqCst)
    }

    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel_flag)
    }
}

#[test]
fn stop_wakes_waiters_and_invalidates_older_speech() {
    let hub = SteeringHub::new();
    let mut rx = hub.subscribe();
    let before = hub.cancel_epoch();
    hub.request_cancel();
    assert!(!rx.try_recv().unwrap().is_user_intent());
    hub.reset_for_run();
    assert!(!hub.is_cancelled());
    assert_ne!(before, hub.cancel_epoch());
}


#[test]
fn continuations_exclude_corrections_and_fresh_utterances() {
    let first = SteerEvent::voice_partial("Open YouTube and", "Open YouTube and", 3)
        .in_session(1).in_utterance(2);
    let more = SteerEvent::voice_final("open youtube and search", 4).in_session(1).in_utterance(2);
    assert!(more.extends(&first));
    assert!(!more.in_utterance(3).extends(&first));
    assert!(!SteerEvent::voice_final("Open Spotify and search", 4)
        .in_session(1).in_utterance(2).extends(&first));
}
