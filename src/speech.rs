//! Splits streamed text into sentences and speaks them with the Kokoro neural
//! voice, or macOS `say` if that is unavailable.

use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::json;

use crate::audio::{self, Phone};
use crate::emotion::Feeling;
use crate::face;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voice {
    Female,
    Male,
}

impl Voice {
    fn neural_name(self) -> &'static str {
        match self {
            Voice::Female => "af_heart",
            Voice::Male => "am_michael",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Voice::Female => "Samantha",
            Voice::Male => "Daniel",
        }
    }
}

/// What the voice should say: the text without markdown marks, link addresses or emoji, which
/// it would otherwise read out ("asterisk asterisk"). Returns an empty string if nothing is left.
pub fn speakable(text: &str) -> String {
    // [words](address) -> words
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let link = rest[open..].find("](").and_then(|mid| {
            let close = rest[open + mid..].find(')')?;
            Some((open + mid, open + mid + close))
        });
        match link {
            Some((mid, close)) if !rest[open + 1..mid].contains('\n') => {
                plain.push_str(&rest[..open]);
                plain.push_str(&rest[open + 1..mid]);
                rest = &rest[close + 1..];
            }
            _ => {
                plain.push_str(&rest[..=open]);
                rest = &rest[open + 1..];
            }
        }
    }
    plain.push_str(rest);
    let is_emoji = |c: char| matches!(c, '\u{1F000}'..='\u{1FAFF}' | '\u{2600}'..='\u{27BF}' | '\u{FE0F}' | '\u{200D}');
    let marks: String = plain.chars().filter(|&c| !is_emoji(c) && !matches!(c, '*' | '`' | '~')).collect();
    // a heading or list mark at the start of a line
    let unmarked = marks
        .split('\n')
        .map(|line| {
            let line = line.trim_start();
            let line = line.trim_start_matches('#').trim_start();
            line.strip_prefix("- ").or_else(|| line.strip_prefix('\u{2022}')).unwrap_or(line)
        })
        .collect::<Vec<_>>()
        .join("\n");
    unmarked.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Removes and returns the first complete sentence in `buffer`, if any.
pub fn next_sentence(buffer: &mut String) -> Option<String> {
    const CLOSERS: [char; 6] = ['"', '\'', ')', ']', '\u{201d}', '\u{2019}'];
    let end = buffer.char_indices().find_map(|(i, c)| {
        let stop = i + c.len_utf8();
        if c == '\n' {
            return Some(stop);
        }
        if !".!?".contains(c) {
            return None;
        }
        // Punctuation counts only when followed by space, so "3.5" stays whole. A closing quote or
        // bracket may sit in between, and belongs to this sentence: He said "hi." Then left.
        let rest = &buffer[stop..];
        let closers = rest.len() - rest.trim_start_matches(CLOSERS).len();
        rest[closers..].starts_with(char::is_whitespace).then_some(stop + closers)
    })?;
    let sentence: String = buffer.drain(..end).collect();
    Some(sentence.trim().to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub voice: Voice,
    /// False with `--speakers`: do not listen while talking.
    pub interrupt: bool,
    /// True with `--camera`: notice where you are.
    pub camera: bool,
    /// True unless `--speakers` or `--headphones` was given: decide from the sound output.
    pub detect_output: bool,
}

impl Options {
    pub fn from_args(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Options { voice: Voice::Female, interrupt: true, camera: false, detect_output: true };
        while let Some(flag) = args.next() {
            match flag.as_str() {
                "--speakers" => (options.interrupt, options.detect_output) = (false, false),
                "--headphones" => (options.interrupt, options.detect_output) = (true, false),
                "--camera" => options.camera = true,
                "--voice" => match args.next().as_deref() {
                    Some("female") => options.voice = Voice::Female,
                    Some("male") => options.voice = Voice::Male,
                    _ => return Err(USAGE.into()),
                },
                _ => return Err(USAGE.into()),
            }
        }
        Ok(options)
    }
}

const USAGE: &str = "usage: muman [--voice female|male] [--speakers|--headphones] [--camera]";

/// The running `tts.py` process that holds the neural voice model.
struct Neural {
    child: Child,
    replies: BufReader<ChildStdout>,
}

impl Neural {
    fn start() -> io::Result<Self> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut child = Command::new(root.join(".venv/bin/python"))
            .arg(root.join("tts.py"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let replies = BufReader::new(child.stdout.take().expect("stdout is piped"));
        Ok(Self { child, replies })
    }

    fn synthesise(&mut self, request: &str) -> io::Result<Vec<Phone>> {
        let stdin = self.child.stdin.as_mut().expect("stdin is piped");
        writeln!(stdin, "{request}")?;
        let mut answer = String::new();
        self.replies.read_line(&mut answer)?;
        match answer.strip_prefix("ok ") {
            Some(sounds) => Ok(serde_json::from_str(sounds)?),
            None => Err(io::Error::other(format!("neural voice: {}", answer.trim()))),
        }
    }
}

static NEURAL: Mutex<Option<Neural>> = Mutex::new(None);

/// One sentence, ready to be played.
pub enum Clip {
    /// A sound file and when each sound in it is spoken, for the lips.
    Neural(PathBuf, Vec<Phone>),
    /// The neural voice failed, so `say` will speak the text directly.
    System(String),
}

/// Used by tests so they make no sound.
pub static MUTED: AtomicBool = AtomicBool::new(false);
static CLIPS: AtomicU64 = AtomicU64::new(0);

fn synthesise_neural(text: &str, voice: Voice, feeling: Feeling) -> io::Result<(PathBuf, Vec<Phone>)> {
    let name = format!(
        "muman-voice-{}-{}.wav",
        std::process::id(),
        CLIPS.fetch_add(1, Ordering::Relaxed)
    );
    let out = std::env::temp_dir().join(name);
    let request = json!({ "text": text, "voice": voice.neural_name(),
        "speed": feeling.speed(), "out": out });

    let mut worker = NEURAL.lock().unwrap_or_else(|e| e.into_inner());
    if worker.is_none() {
        *worker = Some(Neural::start()?);
    }
    let made = worker.as_mut().expect("just started").synthesise(&request.to_string());
    if made.is_err() {
        *worker = None; // start afresh next time
    }
    made.map(|phones| (out, phones))
}

/// Turns text into a clip. Runs ahead of playback to avoid gaps.
pub fn synthesise(text: &str, voice: Voice, feeling: Feeling) -> Clip {
    synthesise_neural(text, voice, feeling)
        .map(|(path, phones)| Clip::Neural(path, phones))
        .unwrap_or_else(|e| {
        eprintln!("{e}; using `say`");
        Clip::System(text.to_string())
    })
}

impl Clip {
    pub fn engine(&self) -> &'static str {
        match self {
            Clip::Neural(..) => "neural",
            Clip::System(_) => "say",
        }
    }

    /// Plays until finished, or stops as soon as `cancelled` returns true.
    /// Returns false if it was stopped.
    pub fn play(
        &self,
        voice: Voice,
        feeling: Feeling,
        cancelled: impl Fn() -> bool,
    ) -> io::Result<bool> {
        if cancelled() {
            return Ok(false);
        }
        if MUTED.load(Ordering::Relaxed) {
            return Ok(true);
        }
        let (rate, pitch, volume) = feeling.delivery();
        match self {
            Clip::Neural(path, phones) => {
                let wav = audio::read(path)?;
                face::load(audio::visemes(&wav, phones));
                let finished = audio::play(wav, volume, cancelled, face::at);
                face::hush();
                finished
            }
            Clip::System(text) => {
                // "[[" starts a command to `say`, so remove any the model produced.
                let text =
                    format!("[[pbas {pitch}]] [[volm {volume}]] {}", text.replace("[[", ""));
                // Text goes through stdin so it can never be read as an option.
                let mut child = Command::new("say")
                    .args(["-v", voice.name(), "-r", &rate.to_string()])
                    .stdin(Stdio::piped())
                    .spawn()?;
                child.stdin.take().expect("stdin is piped").write_all(text.as_bytes())?;
                face::babble();
                let finished = wait_or_stop(child, cancelled);
                face::hush();
                finished
            }
        }
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        if let Clip::Neural(path, _) = self {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn wait_or_stop(mut child: Child, cancelled: impl Fn() -> bool) -> io::Result<bool> {
    while child.try_wait()?.is_none() {
        if cancelled() {
            child.kill()?;
            child.wait()?;
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(15));
    }
    Ok(true)
}

/// Loads the neural voice early so the first reply is not delayed.
pub fn warm_up() {
    let mut worker = NEURAL.lock().unwrap_or_else(|e| e.into_inner());
    match Neural::start() {
        Ok(neural) => *worker = Some(neural),
        Err(e) => eprintln!("neural voice unavailable, using `say`: {e}"),
    }
}

/// Removes the first clause (up to a comma) if it is long enough to say alone.
/// Used for the opening of a reply, so sound starts sooner.
pub fn next_clause(buffer: &mut String) -> Option<String> {
    const MIN: usize = 25;
    let end = buffer.match_indices(", ").map(|(i, _)| i + 1).find(|&end| end >= MIN)?;
    // A sentence that ends before the comma is handled by `next_sentence`.
    if buffer[..end].contains(['.', '!', '?', '\n']) {
        return None;
    }
    let clause: String = buffer.drain(..end).collect();
    Some(clause.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs `.venv` and the Kokoro model files. Writes audio but plays nothing.
    #[test]
    #[ignore]
    fn neural_voice_synthesises() {
        let mut neural = Neural::start().unwrap();
        let out = std::env::temp_dir().join("muman-voice-test.wav");
        for voice in [Voice::Female, Voice::Male] {
            let request = json!({ "text": "Hello there.", "voice": voice.neural_name(),
                "speed": Feeling::Gentle.speed(), "out": out });
            let phones = neural.synthesise(&request.to_string()).unwrap();
            assert!(phones.iter().any(|p| p.0 == 'h') && phones.last().unwrap().2 > 0.3);
            assert!(std::fs::metadata(&out).unwrap().len() > 10_000);
            std::fs::remove_file(&out).unwrap();
        }
    }

    #[test]
    fn playback_stops_when_cancelled() {
        let child = Command::new("sleep").arg("5").spawn().unwrap();
        let start = std::time::Instant::now();
        assert!(!wait_or_stop(child, || true).unwrap());
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn flags() {
        let parse = |a: &[&str]| Options::from_args(a.iter().map(|s| s.to_string()));
        assert_eq!(parse(&[]), Ok(Options { voice: Voice::Female, interrupt: true, camera: false, detect_output: true }));
        assert_eq!(
            parse(&["--speakers", "--voice", "male", "--camera"]),
            Ok(Options { voice: Voice::Male, interrupt: false, camera: true, detect_output: false })
        );
        assert_eq!(parse(&["--headphones"]), Ok(Options { voice: Voice::Female, interrupt: true, camera: false, detect_output: false }));
        assert!(parse(&["--voice", "robot"]).is_err());
    }

    #[test]
    fn opening_clause_must_be_long_enough() {
        let mut short = String::from("Well, ");
        assert_eq!(next_clause(&mut short), None);
        let mut long = String::from("Water freezes when it gets very cold, usually at");
        assert_eq!(next_clause(&mut long).unwrap(), "Water freezes when it gets very cold,");
        assert_eq!(long.trim(), "usually at");
    }

    #[test]
    fn markdown_and_emoji_are_not_read_aloud() {
        assert_eq!(speakable("This is **really** good, and `cargo` works."), "This is really good, and cargo works.");
        assert_eq!(speakable("See [the guide](https://example.com/x) now."), "See the guide now.");
        assert_eq!(speakable("## Plan"), "Plan");
        assert_eq!(speakable("- first item"), "first item");
        assert_eq!(speakable("Great job \u{1F389}\u{2728}!"), "Great job !");
        assert_eq!(speakable("\u{1F642}"), "");
        assert_eq!(speakable("***"), "");
        // ordinary speech is left alone
        for plain in ["Version 3.5 is out, really.", "Use a [bracket] sometimes.", "Tom's 2 + 2 is 4; (ok)?"] {
            assert_eq!(speakable(plain), plain);
        }
    }

    #[test]
    fn a_closing_quote_stays_with_its_sentence() {
        let mut text = String::from("He said \"go home.\" Then he left (quietly.) Fine");
        assert_eq!(next_sentence(&mut text).unwrap(), "He said \"go home.\"");
        assert_eq!(next_sentence(&mut text).unwrap(), "Then he left (quietly.)");
        assert_eq!(next_sentence(&mut text), None);
        // the closing quote may not have arrived yet: wait for it
        let mut partial = String::from("He said \"go home.");
        assert_eq!(next_sentence(&mut partial), None);
        partial.push_str("\" ");
        assert_eq!(next_sentence(&mut partial).unwrap(), "He said \"go home.\"");
    }

    #[test]
    fn splits_on_sentence_ends_only() {
        let mut text = String::from("Version 3.5 is out. Really? Yes");
        assert_eq!(next_sentence(&mut text).unwrap(), "Version 3.5 is out.");
        assert_eq!(next_sentence(&mut text).unwrap(), "Really?");
        assert_eq!(next_sentence(&mut text), None);
        assert_eq!(text.trim(), "Yes");
    }
}
