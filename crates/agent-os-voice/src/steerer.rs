use std::sync::atomic::{AtomicU64, Ordering};

pub fn next_session() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Incremental ~3-word mid-flight steerer shared by BOTH local streaming voice and live notch text input.
///
/// Example:
/// - User speaks `"open youtube and"` (3 words) -> immediately fires `SteerDecision::StartOrSteer`
///   so the agent starts opening YouTube while the user is still talking!
/// - User continues `"... go to mrbeast"` (6 words) -> fires `SteerDecision::StartOrSteer`
///   with `delta = "go to mrbeast"`, `full = "open youtube and go to mrbeast"`.
/// - On VAD silence / Enter -> fires `SteerDecision::Finalize` with the complete utterance.
#[derive(Debug, Clone)]
pub struct IncrementalWordSteerer {
    stride: usize,
    last_steered_words: Vec<String>,
    has_started: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteerDecision {
    None,
    /// Fired every `stride` (~3) new words while speaking/typing
    EmitPartial {
        full: String,
        delta: String,
        word_count: usize,
        is_initial: bool,
    },
    /// Fired on VAD silence or Enter
    Finalize {
        full: String,
        delta: Option<String>,
        word_count: usize,
        is_initial: bool,
    },
}

impl IncrementalWordSteerer {
    pub fn new(stride: usize) -> Self {
        Self {
            stride: stride.max(1),
            last_steered_words: Vec::new(),
            has_started: false,
        }
    }

    pub fn reset(&mut self) {
        self.last_steered_words.clear();
        self.has_started = false;
    }

    pub fn has_started(&self) -> bool {
        self.has_started
    }

    /// Feed a live streaming partial transcript or live text-box buffer (with `trailing_space` true when
    /// a word boundary was just completed, or `is_voice = true` for STT output).
    pub fn on_partial(&mut self, raw_text: &str, require_word_boundary: bool) -> SteerDecision {
        let trimmed = raw_text.trim();
        if trimmed.is_empty() {
            return SteerDecision::None;
        }
        // "Don't do the ..." can refer to a paused task. Route control phrases once,
        // after the target is known, so a partial cannot discard multiple goals.
        let lower = trimmed.to_ascii_lowercase().replace('’', "'");
        let command = lower.strip_prefix("please ").unwrap_or(&lower);
        if ["scratch ", "cancel ", "forget ", "drop ", "skip ", "don't ", "do not ",
            "never mind", "nevermind", "stop "].iter().any(|p| command.starts_with(p)) {
            return SteerDecision::None;
        }
        let all_words: Vec<String> = trimmed.split_whitespace().map(|s| s.to_string()).collect();

        // Exclude the trailing potentially-incomplete token when typing without trailing space
        // OR when streaming subword ASR partials (e.g. "Open Google Do" -> wait until "Docs" completes!).
        let hold_trailing = !raw_text.ends_with(char::is_whitespace)
            && !raw_text.ends_with(['.', '!', '?', ',']);
        let complete_words: &[String] = if hold_trailing {
            if all_words.len() <= 1 {
                return SteerDecision::None;
            }
            &all_words[..all_words.len() - 1]
        } else {
            &all_words
        };

        let prev_len = self.last_steered_words.len();
        if complete_words.len() < prev_len + self.stride {
            return SteerDecision::None;
        }

        // Nemotron often releases 2–5 words at once. Keep the stride anchored
        // to the utterance, even when one decoder update crosses two boundaries.
        let complete_words = if require_word_boundary {
            complete_words
        } else if !self.has_started && !has_actionable_starter(&complete_words[..prev_len + self.stride]) {
            // Skip pure conversational filler ("Uh, can you") AND bare objectless verbs
            // ("Can you open", "Can you draw") so Turn 1 always fires with the first real target!
            if !has_actionable_starter(complete_words) {
                return SteerDecision::None;
            }
            complete_words
        } else {
            &complete_words[..prev_len + self.stride]
        };
        let delta_words = &complete_words[prev_len..];
        let delta = delta_words.join(" ");
        let full = complete_words.join(" ");
        let is_initial = !self.has_started;

        self.last_steered_words = complete_words.to_vec();
        self.has_started = true;

        SteerDecision::EmitPartial {
            full,
            delta,
            word_count: complete_words.len(),
            is_initial,
        }
    }

    /// Finalize the utterance on VAD end-of-speech or Enter press.
    pub fn on_final(&mut self, raw_text: &str) -> SteerDecision {
        let trimmed = raw_text.trim();
        if trimmed.is_empty() {
            self.reset();
            return SteerDecision::None;
        }
        let words: Vec<String> = trimmed.split_whitespace().map(|s| s.to_string()).collect();
        let prev_len = self.last_steered_words.len();
        // A confirmed partial is already in flight (or may even be complete).
        // Only ASR adds punctuation. Preserve case and symbols in typed commands.
        if words == self.last_steered_words {
            self.reset();
            return SteerDecision::None;
        }
        let delta = if words.len() > prev_len {
            Some(words[prev_len..].join(" "))
        } else if words != self.last_steered_words {
            Some(words.join(" "))
        } else {
            None
        };
        let is_initial = !self.has_started;
        let full = words.join(" ");
        let word_count = words.len();
        self.reset();

        SteerDecision::Finalize {
            full,
            delta,
            word_count,
            is_initial,
        }
    }
}

/// Initial partial starter check: in addition to skipping filler words, also waits 1 more word
/// if the ONLY non-filler token so far is a bare transitive verb with no target yet
/// (e.g. `"Can you open"` -> waits ~250ms for `"Can you open Paint"`!).
fn has_actionable_starter(words: &[String]) -> bool {
    let meaningful: Vec<String> = words
        .iter()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric())
                .collect::<String>()
                .to_ascii_lowercase()
        })
        .filter(|clean| !clean.is_empty() && !is_filler_word(clean))
        .collect();
    if meaningful.is_empty() {
        return false;
    }
    if meaningful.len() == 1
        && matches!(
            meaningful[0].as_str(),
            "open"
                | "launch"
                | "start"
                | "close"
                | "draw"
                | "click"
                | "press"
                | "type"
                | "write"
                | "search"
                | "find"
                | "play"
                | "watch"
                | "highlight"
                | "annotate"
                | "scroll"
                | "drag"
                | "drop"
                | "copy"
                | "paste"
                | "send"
                | "text"
                | "message"
                | "see"
                | "cant"
                | "dont"
                | "first"
        )
    {
        return false;
    }
    true
}

pub fn has_actionable_text(raw: &str) -> bool {
    let words: Vec<String> = raw.split_whitespace().map(|s| s.to_string()).collect();
    has_actionable_content(&words)
}

pub(crate) fn has_actionable_content(words: &[String]) -> bool {
    words.iter().any(|w| {
        let clean: String = w
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        !clean.is_empty() && !is_filler_word(&clean)
    })
}

fn is_filler_word(clean: &str) -> bool {
    matches!(
        clean,
        "uh" | "um"
            | "erm"
            | "ah"
            | "oh"
            | "hmm"
            | "hm"
            | "like"
            | "can"
            | "could"
            | "would"
            | "you"
            | "please"
            | "hey"
            | "and"
            | "so"
            | "well"
            | "know"
            | "i"
            | "youre"
            | "were"
            | "just"
            | "want"
            | "to"
            | "what"
            | "whats"
            | "okay"
            | "ok"
            | "actually"
            | "the"
            | "a"
            | "an"
            | "on"
            | "in"
            | "at"
            | "of"
            | "as"
            | "is"
            | "it"
            | "have"
            | "my"
            | "this"
            | "that"
            | "thats"
            | "also"
            | "here"
            | "there"
            | "theres"
            | "but"
            | "if"
            | "or"
            | "for"
            | "with"
            | "nah"
            | "mean"
            | "meant"
            | "didnt"
            | "without"
            | "put"
            | "go"
            | "get"
            | "make"
            | "take"
            | "one"
            | "no"
            | "now"
            | "let"
            | "me"
            | "us"
            | "we"
            | "do"
            | "does"
            | "did"
            | "some"
            | "then"
            | "its"
            | "im"
            | "cool"
            | "nice"
            | "great"
            | "alright"
            | "all"
            | "right"
            | "yeah"
            | "yes"
            | "yep"
            | "yup"
            | "bro"
            | "man"
            | "yo"
            | "wait"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_for_the_target_before_discarding_a_task() {
        let mut s = IncrementalWordSteerer::new(3);
        for text in ["don't do the ", "don't do the previous task ", "scratch that and "] {
            assert_eq!(s.on_partial(text, true), SteerDecision::None);
        }
        assert!(matches!(s.on_final("don't do the previous task"), SteerDecision::Finalize { .. }));
    }

    #[test]
    fn skips_pure_filler_initial_partial_and_fires_on_first_real_word() {
        let mut s = IncrementalWordSteerer::new(3);
        assert_eq!(s.on_partial("Uh, can you", false), SteerDecision::None);
        assert_eq!(s.on_partial("And you know", false), SteerDecision::None);
        assert_eq!(s.on_partial("And put this ", false), SteerDecision::None);
        assert_eq!(s.on_partial("Can you go ", false), SteerDecision::None);
        assert_eq!(s.on_partial("No one or ", false), SteerDecision::None);
        // Bare objectless verb waits 1 word for target ("Can you open" -> waits for "Paint")!
        assert_eq!(s.on_partial("Can you open ", false), SteerDecision::None);
        assert_eq!(s.on_partial("But can you open ", false), SteerDecision::None);
        assert_eq!(s.on_partial("Cool so can ", false), SteerDecision::None);
        assert_eq!(s.on_partial("Oh, can you ", false), SteerDecision::None);
        assert_eq!(s.on_partial("Okay, cool, cool. ", false), SteerDecision::None);
        // Subword "Do" is held until the next word starts ("Docs and")!
        assert_eq!(s.on_partial("Open Google Do", false), SteerDecision::None);
        let d = s.on_partial("Uh, can you open YouTube and", false);
        assert!(matches!(
            d,
            SteerDecision::EmitPartial {
                is_initial: true,
                word_count: 5,
                ..
            }
        ));

        // Drawing command fires immediately once real shape word appears!
        let mut s2 = IncrementalWordSteerer::new(3);
        assert_eq!(s2.on_partial("And put this ", false), SteerDecision::None);
        let d2 = s2.on_partial("And put this inside a circle ", false);
        assert!(matches!(
            d2,
            SteerDecision::EmitPartial {
                is_initial: true,
                word_count: 6,
                ..
            }
        ));
    }

    #[test]
    fn uneven_decoder_bursts_keep_three_word_boundaries() {
        let mut s = IncrementalWordSteerer::new(3);
        let mut parts = Vec::new();
        for text in ["Open", "Open YouTube and go to", "Open YouTube and go to his channel and find music"] {
            while let SteerDecision::EmitPartial { word_count, delta, .. } = s.on_partial(text, false) {
                parts.push((word_count, delta));
            }
        }
        assert_eq!(parts, vec![(3,"Open YouTube and".into()),(6,"go to his".into()),(9,"channel and find".into())]);
        assert!(matches!(s.on_final("Open YouTube and go to his channel and find music"),
            SteerDecision::Finalize { delta: Some(tail), .. } if tail == "music"));
    }

    #[test]
    fn steers_every_three_words_like_open_youtube_and_go_to_mrbeast() {
        let mut s = IncrementalWordSteerer::new(3);
        assert_eq!(s.on_partial("open", false), SteerDecision::None);
        assert_eq!(s.on_partial("open youtube", false), SteerDecision::None);
        // Without trailing word/punctuation, "and" may still be a subword stem -> waits for next token
        assert_eq!(s.on_partial("open youtube and", false), SteerDecision::None);

        let d1 = s.on_partial("open youtube and go", false);
        assert_eq!(
            d1,
            SteerDecision::EmitPartial {
                full: "open youtube and".into(),
                delta: "open youtube and".into(),
                word_count: 3,
                is_initial: true,
            }
        );

        assert_eq!(s.on_partial("open youtube and go to", false), SteerDecision::None);
        assert_eq!(s.on_partial("open youtube and go to mrbeast", false), SteerDecision::None);

        let d2 = s.on_partial("open youtube and go to mrbeast videos", false);
        assert_eq!(
            d2,
            SteerDecision::EmitPartial {
                full: "open youtube and go to mrbeast".into(),
                delta: "go to mrbeast".into(),
                word_count: 6,
                is_initial: false,
            }
        );

        let fin = s.on_final("open youtube and go to mrbeast videos");
        assert_eq!(
            fin,
            SteerDecision::Finalize {
                full: "open youtube and go to mrbeast videos".into(),
                delta: Some("videos".into()),
                word_count: 7,
                is_initial: false,
            }
        );
    }

    #[test]
    fn enter_confirms_once_but_a_second_command_still_runs() {
        let mut s = IncrementalWordSteerer::new(3);
        s.on_partial("open the browser ", true);
        assert_eq!(s.on_final("open the browser"), SteerDecision::None);
        assert!(matches!(s.on_final("open the browser"), SteerDecision::Finalize { is_initial: true, .. }));
    }

    #[test]
    fn typing_mode_waits_for_word_boundary() {
        let mut s = IncrementalWordSteerer::new(3);
        // "open youtube an" has only 2 complete words until space is pressed
        assert_eq!(s.on_partial("open youtube an", true), SteerDecision::None);
        let d = s.on_partial("open youtube and ", true);
        assert!(matches!(d, SteerDecision::EmitPartial { word_count: 3, .. }));
    }
}
