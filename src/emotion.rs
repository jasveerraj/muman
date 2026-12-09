//! Picks a tone from the words you said. Simple word rules, not real emotion
//! recognition. Concern always wins, so muman never laughs at bad news.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feeling {
    Calm,
    Gentle,
    Excited,
    Playful,
}

const HARD: &[&str] = &[
    "sad", "stressed", "stress", "anxious", "anxiety", "tired", "worried", "scared", "fear",
    "lonely", "hurt", "angry", "upset", "depressed", "laid off", "layoff", "lost", "failed",
    "rejected", "died", "sick", "pain", "cry", "crying", "bad day",
];
const PLAYFUL: &[&str] = &["joke", "funny", "haha", "hilarious", "laugh", "lol"];
const EXCITED: &[&str] = &[
    "excited", "happiness", "glad", "enjoyed", "amazing", "awesome", "great news", "happy", "won", "got the job", "selected",
    "promoted", "passed", "celebrate", "fantastic",
];
const NEGATIONS: &[&str] = &["not", "no", "never", "don't", "didn't", "isn't", "can't"];

pub fn detect(text: &str) -> Feeling {
    let words: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' })
        .collect();
    // Padded with spaces so only whole words match.
    let padded = format!(" {} ", words.split_whitespace().collect::<Vec<_>>().join(" "));
    let has = |list: &[&str]| list.iter().any(|w| padded.contains(&format!(" {w} ")));
    let negated = has(NEGATIONS);

    if has(HARD) || (negated && (has(EXCITED) || padded.contains(" good ") || padded.contains(" great "))) {
        Feeling::Gentle
    } else if has(PLAYFUL) && !negated {
        Feeling::Playful
    } else if has(EXCITED) {
        Feeling::Excited
    } else {
        Feeling::Calm
    }
}

/// How many turns stay gentle after you mention something hard.
const LINGER: u8 = 3;

/// Remembers the mood, so a follow-up to bad news is still handled softly.
#[derive(Default)]
pub struct Mood {
    gentle_left: u8,
}

impl Mood {
    pub fn next(&mut self, text: &str) -> Feeling {
        match detect(text) {
            Feeling::Gentle => {
                self.gentle_left = LINGER;
                Feeling::Gentle
            }
            Feeling::Calm if self.gentle_left > 0 => {
                self.gentle_left -= 1;
                Feeling::Gentle
            }
            // You moved on yourself, with a joke or good news.
            other => {
                if other != Feeling::Calm {
                    self.gentle_left = 0;
                }
                other
            }
        }
    }
}

impl Feeling {
    pub fn name(self) -> &'static str {
        match self {
            Feeling::Calm => "calm",
            Feeling::Gentle => "gentle",
            Feeling::Excited => "excited",
            Feeling::Playful => "playful",
        }
    }

    /// How the model should word its reply.
    pub fn instruction(self) -> &'static str {
        match self {
            Feeling::Calm => "Be warm and relaxed.",
            Feeling::Gentle => "They are having a hard time. Be soft and kind, listen, and do not joke.",
            Feeling::Excited => "Share their excitement with energy.",
            Feeling::Playful => "Be light and playful.",
        }
    }

    /// Speaking speed for the neural voice, where 1.0 is normal.
    pub fn speed(self) -> f32 {
        match self {
            Feeling::Calm => 0.95,
            Feeling::Gentle => 0.85,
            Feeling::Excited => 1.12,
            Feeling::Playful => 1.05,
        }
    }

    /// Words per minute, pitch base and volume for macOS `say`.
    pub fn delivery(self) -> (u32, u32, f32) {
        match self {
            Feeling::Calm => (165, 46, 0.8),
            Feeling::Gentle => (145, 42, 0.6),
            Feeling::Excited => (190, 52, 0.9),
            Feeling::Playful => (180, 50, 0.85),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_gentle_for_follow_ups() {
        let mut mood = Mood::default();
        assert_eq!(mood.next("I am feeling stressed"), Feeling::Gentle);
        for _ in 0..3 {
            assert_eq!(mood.next("But people will not help me."), Feeling::Gentle);
        }
        assert_eq!(mood.next("Why is the sky blue?"), Feeling::Calm);
        mood.next("I am angry");
        assert_eq!(mood.next("Tell me a joke"), Feeling::Playful);
        assert_eq!(mood.next("Okay."), Feeling::Calm);
    }

    #[test]
    fn picks_tones() {
        assert_eq!(detect("I got laid off and I'm anxious"), Feeling::Gentle);
        assert_eq!(detect("I am not having a good day."), Feeling::Gentle);
        assert_eq!(detect("Haha, tell me a joke"), Feeling::Playful);
        assert_eq!(detect("Great news, I got the job!"), Feeling::Excited);
        assert_eq!(detect("What is a saddle?"), Feeling::Calm);
        assert_eq!(detect("It's funny how stressed I am"), Feeling::Gentle);
    }
}
