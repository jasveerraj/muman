//! The slow part: speech to text, the language model, then the voice. Runs on
//! its own threads so the mind and the window never wait, and can be cancelled.

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::emotion::{Feeling, Mood};
use crate::face;
use crate::mind::State;
use crate::speech::{self, Clip, Voice};
use crate::stt::{self, Transcriber};

const OLLAMA: &str = "http://127.0.0.1:11434/api/chat";
/// How long to wait for the rest of an unfinished sentence.
const PATIENCE: Duration = Duration::from_secs(4);
const SYSTEM: &str = "You are muman, a friendly computer program chatting aloud with a person. \
    Reply to what they said, warmly and directly, in one or two short sentences of everyday \
    speech with no lists, markdown or emoji. You are software, so you have not done anything \
    today and have no stories about yourself; never make any up. If asked how you are, just say \
    you are good, in plain words, and ask about them. When asked for a joke, happily tell one. \
    Do not end every reply with a question. If you do not know something, say so.";
const HISTORY: usize = 24;
const MAX_SENTENCES: usize = 2;
/// A joke needs room for its punchline.
const MAX_JOKE_SENTENCES: usize = 5;

static MODEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The model chosen at start-up (see `setup`).
pub fn set_model(name: String) {
    let _ = MODEL.set(name);
}

fn model() -> String {
    MODEL
        .get()
        .cloned()
        .or_else(|| std::env::var("MUMAN_MODEL").ok())
        .unwrap_or_else(|| "llama3.2:3b".into())
}

fn log_path() -> Option<PathBuf> {
    let off = cfg!(test) || std::env::var("MUMAN_LOG").is_ok_and(|v| v == "off");
    (!off).then(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("logs/conversation.log"))
}

fn date(format: &str) -> String {
    Command::new("date")
        .arg(format)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// The instructions plus the current date and time, which the model cannot know.
fn system_prompt() -> String {
    format!("{SYSTEM} It is now {}.", date("+%A %-d %B %Y, %-I:%M %p"))
}

/// Appends one timestamped line to the local log. Text only, never audio.
fn log(line: &str) {
    let Some(path) = log_path() else { return };
    let time = date("+%Y-%m-%d %H:%M:%S");
    if let Err(e) = append(&path, &format!("{time} {line}"), LOG_LIMIT) {
        eprintln!("log: {e}");
    }
}

/// The log is kept at about this size, plus one older copy of the same size.
const LOG_LIMIT: u64 = 1_000_000;

/// Adds a line. A log past `limit` bytes becomes `<name>.1` (replacing the older one) and a new
/// one starts, so what you said aloud does not pile up for ever.
fn append(path: &Path, line: &str, limit: u64) -> std::io::Result<()> {
    // Several threads log; two rolling over at once would throw away the older copy.
    static WRITING: Mutex<()> = Mutex::new(());
    let _turn = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(path.parent().expect("has a parent"))?;
    if std::fs::metadata(path).is_ok_and(|m| m.len() >= limit) {
        let mut older = path.as_os_str().to_owned();
        older.push(".1");
        std::fs::rename(path, older)?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

/// Keeps the audio of the current turn, plus a little from just before it.
pub struct Recorder {
    rate: u32,
    audio: VecDeque<f32>,
    active: bool,
}

impl Recorder {
    const PRE_ROLL_MS: u32 = 600;
    const MAX_SECONDS: u32 = 60;

    pub fn new(rate: u32) -> Self {
        Self { rate, audio: VecDeque::new(), active: false }
    }

    pub fn push(&mut self, samples: &[f32], state: State) {
        self.audio.extend(samples);
        self.active |= state == State::Listening;
        let keep = if self.active {
            self.rate * Self::MAX_SECONDS
        } else {
            self.rate * Self::PRE_ROLL_MS / 1000
        } as usize;
        let excess = self.audio.len().saturating_sub(keep);
        self.audio.drain(..excess);
    }

    pub fn clear(&mut self) {
        self.audio.clear();
        self.active = false;
    }

    /// The finished turn as 16 kHz audio, or None if nothing was said.
    pub fn take(&mut self) -> Option<Vec<f32>> {
        if !std::mem::take(&mut self.active) {
            return None;
        }
        let audio: Vec<f32> = self.audio.drain(..).collect();
        Some(resample(&audio, self.rate, stt::RATE))
    }
}

/// Averaging resampler. Rough, but enough for speech recognition.
fn resample(input: &[f32], from: u32, to: u32) -> Vec<f32> {
    let step = from as f64 / to as f64;
    let len = (input.len() as f64 / step) as usize;
    (0..len)
        .map(|i| {
            let start = (i as f64 * step) as usize;
            let end = (((i + 1) as f64 * step) as usize).clamp(start + 1, input.len());
            input[start..end].iter().sum::<f32>() / (end - start) as f32
        })
        .collect()
}

/// Whisper tends to invent these phrases from faint noise.
fn phantom(text: &str, peak: f32) -> bool {
    const STOCK: &[&str] = &["thank you", "thanks for watching", "you", "bye"];
    let plain = text.trim().trim_end_matches(['.', '!']).to_lowercase();
    peak < 0.1 && STOCK.contains(&plain.as_str())
}

/// Words that suggest you have more to say.
fn unfinished(text: &str) -> bool {
    const TRAILING: &[&str] = &[
        "and", "but", "or", "so", "because", "the", "a", "an", "to", "of", "with", "um", "uh",
        "like", "if", "that", "my",
    ];
    let trimmed = text.trim();
    // "..." and a trailing comma are how whisper writes a trailing-off voice.
    if trimmed.ends_with("...") || trimmed.ends_with(',') {
        return true;
    }
    // A question or exclamation is complete even if it ends in "so" or "that".
    if trimmed.ends_with(['?', '!']) {
        return false;
    }
    let last = trimmed.split_whitespace().last().unwrap_or("");
    let last = last.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    TRAILING.contains(&last.as_str())
}

/// Streams a reply, calling `on_text` for every piece.
/// Dropping the connection when cancelled also stops Ollama generating.
fn chat(
    messages: &[Value],
    cancelled: impl Fn() -> bool,
    mut on_text: impl FnMut(&str),
) -> Result<(), String> {
    let body = json!({
        "model": model(), "messages": messages, "stream": true,
        "think": false, "keep_alive": "10m",
        // a low temperature keeps it from improvising
        "options": { "num_predict": 120, "temperature": 0.4 }
    });
    let mut response = ureq::post(OLLAMA).send_json(body).map_err(|e| format!("Ollama: {e}"))?;
    for line in BufReader::new(response.body_mut().as_reader()).lines() {
        if cancelled() {
            break;
        }
        let line = line.map_err(|e| e.to_string())?;
        let value: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if let Some(error) = value["error"].as_str() {
            return Err(format!("Ollama: {error}"));
        }
        on_text(value["message"]["content"].as_str().unwrap_or(""));
    }
    Ok(())
}

pub enum Event {
    Heard(String),
    Said(String),
    Timing(String),
    Failed(String),
    /// You seemed to be mid-sentence, so muman waits for the rest.
    Waiting,
    Done,
}

enum Job {
    Hear(Vec<f32>),
    /// Say hello without being spoken to.
    Greet,
    /// Drop words still waiting for an answer.
    Forget,
}

pub struct Brain {
    turns: Sender<(u64, Job)>,
    events: Receiver<(u64, Event)>,
    /// The number of the latest turn. Raising it cancels older ones.
    current: Arc<AtomicU64>,
}

/// Sends events for one turn and knows whether that turn was cancelled.
#[derive(Clone)]
struct Reply {
    id: u64,
    current: Arc<AtomicU64>,
    out: Sender<(u64, Event)>,
}

impl Reply {
    fn cancelled(&self) -> bool {
        self.current.load(Ordering::Relaxed) != self.id
    }

    fn send(&self, event: Event) {
        let _ = self.out.send((self.id, event));
    }
}

#[derive(Default)]
struct Memory {
    history: Vec<Value>,
    mood: Mood,
    /// Words not yet answered: unfinished, or cut off before any reply.
    pending: String,
}

impl Brain {
    pub fn start(voice: Voice) -> Self {
        let (turns, inbox) = channel::<(u64, Job)>();
        let (outbox, events) = channel();
        let current = Arc::new(AtomicU64::new(0));
        let latest = current.clone();
        thread::spawn(move || {
            // Load the models now so the first reply is not slow.
            let warm = json!({ "model": model(), "messages": [], "keep_alive": "10m" });
            let _ = ureq::post(OLLAMA).send_json(warm);
            speech::warm_up();
            let ears = Transcriber::start();
            if let Some(path) = log_path() {
                eprintln!("logging the conversation to {}", path.display());
            }
            log(&format!(
                "--- started, model {}, speech {} ({})",
                model(),
                stt::model().display(),
                if ears.resident() { "kept loaded" } else { "loaded each turn" }
            ));

            let mut memory = Memory::default();
            let mut waiting_since = None;
            loop {
                let received = match waiting_since {
                    Some(_) => inbox.recv_timeout(PATIENCE),
                    None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                let (id, job) = match received {
                    Ok((id, job)) => (id, Some(job)),
                    // You did not go on, so answer what you did say.
                    Err(RecvTimeoutError::Timeout) => (waiting_since.expect("was waiting"), None),
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let reply = Reply { id, current: latest.clone(), out: outbox.clone() };
                waiting_since = None;
                let audio = match job {
                    Some(Job::Greet) => {
                        greet(voice, &mut memory, &reply);
                        reply.send(Event::Done);
                        continue;
                    }
                    Some(Job::Forget) => {
                        memory.pending.clear();
                        continue;
                    }
                    Some(Job::Hear(audio)) => Some(audio),
                    None => None,
                };
                // Still talking: wait for the new audio instead of answering.
                if audio.is_none() && reply.cancelled() {
                    continue;
                }
                match turn(audio.as_deref(), &ears, voice, &mut memory, &reply) {
                    Ok(true) => waiting_since = Some(id),
                    Ok(false) => reply.send(Event::Done),
                    Err(e) => {
                        log(&format!("error: {e}"));
                        reply.send(Event::Failed(e));
                        reply.send(Event::Done);
                    }
                }
            }
        });
        Self { turns, events, current }
    }

    pub fn respond(&self, audio: Vec<f32>) {
        let id = self.current.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.turns.send((id, Job::Hear(audio)));
    }

    /// Says hello without being spoken to (the camera saw you arrive).
    pub fn greet(&self) {
        let id = self.current.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.turns.send((id, Job::Greet));
    }

    /// Throws away a half-finished sentence, so it is never answered.
    pub fn forget(&self) {
        let id = self.current.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.turns.send((id, Job::Forget));
    }

    /// Stops the reply in progress.
    pub fn interrupt(&self) {
        self.current.fetch_add(1, Ordering::Relaxed);
        log("interrupted");
    }

    /// Events of the latest turn. What was heard is shown even if cancelled.
    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter().filter_map(|(id, event)| {
            let latest = id == self.current.load(Ordering::Relaxed);
            (latest || matches!(event, Event::Heard(_))).then_some(event)
        })
    }
}

/// A fixed hello: quick, and the model has no chance to invent anything.
fn greet(voice: Voice, memory: &mut Memory, reply: &Reply) {
    let text = if memory.history.is_empty() { "Hi! Good to see you." } else { "Welcome back." };
    face::feel(Feeling::Calm);
    let clip = speech::synthesise(text, voice, Feeling::Calm);
    if reply.cancelled() {
        return;
    }
    reply.send(Event::Said(text.to_string()));
    log(&format!("muman: {text} (you arrived)"));
    memory.history.push(json!({ "role": "assistant", "content": text }));
    if let Err(e) = clip.play(voice, Feeling::Calm, || reply.cancelled()) {
        reply.send(Event::Failed(format!("voice: {e}")));
    }
}

/// Handles one turn. `audio` is None when we stopped waiting for more words.
/// Returns true to wait for the rest of an unfinished sentence.
fn turn(
    audio: Option<&[f32]>,
    ears: &Transcriber,
    voice: Voice,
    memory: &mut Memory,
    reply: &Reply,
) -> Result<bool, String> {
    let start = Instant::now();
    let mut stt_seconds = 0.0;
    if let Some(audio) = audio {
        let seconds = audio.len() as f32 / stt::RATE as f32;
        let peak = audio.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
        log(&format!("turn: {seconds:.1}s of audio, peak {peak:.3}"));
        let mut heard = ears.transcribe(audio)?;
        if phantom(&heard, peak) {
            log(&format!("ignored \"{heard}\" from faint sound"));
            heard.clear();
        }
        stt_seconds = start.elapsed().as_secs_f32();
        if heard.is_empty() {
            log(&format!("nothing recognised (speech-to-text {stt_seconds:.1}s)"));
            // Noise must not throw away words we were holding.
            if memory.pending.is_empty() {
                return Ok(false);
            }
        } else {
            log(&format!("you: {heard}"));
            if !memory.pending.is_empty() {
                memory.pending.push(' ');
            }
            memory.pending.push_str(&heard);
            reply.send(Event::Heard(memory.pending.clone()));
            if unfinished(&heard) && !reply.cancelled() {
                log("sounds unfinished, waiting");
                reply.send(Event::Waiting);
                return Ok(true);
            }
        }
    }
    if reply.cancelled() || memory.pending.is_empty() {
        return Ok(false);
    }
    respond(voice, memory, reply, start, stt_seconds).map(|_| false)
}

fn respond(
    voice: Voice,
    memory: &mut Memory,
    reply: &Reply,
    start: Instant,
    stt_seconds: f32,
) -> Result<(), String> {
    let heard = memory.pending.clone();
    let feeling = memory.mood.next(&heard);
    face::feel(feeling);
    log(&format!("tone: {}", feeling.name()));
    let system = format!("{} {}", system_prompt(), feeling.instruction());
    let mut messages = vec![json!({ "role": "system", "content": system })];
    messages.extend(memory.history.iter().cloned());
    let user = json!({ "role": "user", "content": heard });
    messages.push(user.clone());

    // Three stages run at once: generate text, make audio, play it.
    let (sentences, to_synthesise) = channel::<String>();
    let (clips, to_play) = sync_channel::<(String, Clip)>(2);
    let synth_reply = reply.clone();
    let synthesiser = thread::spawn(move || {
        for sentence in to_synthesise {
            if synth_reply.cancelled() {
                break;
            }
            let clip = speech::synthesise(&sentence, voice, feeling);
            if clips.send((sentence, clip)).is_err() {
                break;
            }
        }
    });
    let play_reply = reply.clone();
    let player = thread::spawn(move || {
        let mut spoken = String::new();
        for (sentence, clip) in to_play {
            if play_reply.cancelled() {
                break;
            }
            if spoken.is_empty() {
                let timing = format!(
                    "speech-to-text {stt_seconds:.1}s   first sound {:.1}s after your turn ended ({} voice)",
                    start.elapsed().as_secs_f32(),
                    clip.engine()
                );
                log(&format!("timing: {timing}"));
                play_reply.send(Event::Timing(timing));
            }
            play_reply.send(Event::Said(sentence.clone()));
            spoken.push_str(&sentence);
            spoken.push(' ');
            if let Err(e) = clip.play(voice, feeling, || play_reply.cancelled()) {
                play_reply.send(Event::Failed(format!("voice: {e}")));
            }
        }
        spoken.trim().to_string()
    });

    let limit = if feeling == Feeling::Playful { MAX_JOKE_SENTENCES } else { MAX_SENTENCES };
    let mut buffer = String::new();
    // The model is asked to be brief but often is not, so enforce it here.
    let complete = Cell::new(0);
    let mut first = true;
    let mut queue = |sentence: String, ends: bool| {
        let sentence = speech::speakable(&sentence);
        if sentence.is_empty() || complete.get() >= limit {
            return;
        }
        complete.set(complete.get() + usize::from(ends));
        let laugh = std::mem::take(&mut first)
            && feeling == Feeling::Playful
            && !sentence.to_lowercase().starts_with("ha");
        let _ = sentences.send(if laugh { format!("Ha ha! {sentence}") } else { sentence });
    };
    let mut opened = false;
    let enough = || reply.cancelled() || complete.get() >= limit;
    let result = chat(&messages, enough, |piece| {
        buffer.push_str(piece);
        if !opened {
            if let Some(clause) = speech::next_clause(&mut buffer) {
                opened = true;
                queue(clause, false);
            }
        }
        while let Some(sentence) = speech::next_sentence(&mut buffer) {
            opened = true;
            queue(sentence, true);
        }
    });
    queue(buffer.trim().to_string(), true);
    drop(sentences);
    let spoken = player.join().unwrap_or_default();
    let _ = synthesiser.join();
    result?;

    // Remember only what you actually heard. If cut off before any sound, keep
    // your words so they are joined with what you say next.
    if !spoken.is_empty() {
        let cut = if reply.cancelled() { " (cut off)" } else { "" };
        log(&format!("muman: {spoken}{cut}"));
        memory.history.push(user);
        memory.history.push(json!({ "role": "assistant", "content": spoken }));
        let excess = memory.history.len().saturating_sub(HISTORY);
        memory.history.drain(..excess);
        memory.pending.clear();
    } else if !reply.cancelled() {
        memory.pending.clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_rolls_over_instead_of_growing_for_ever() {
        let dir = std::env::temp_dir().join(format!("muman-log-{}", std::process::id()));
        let log = dir.join("logs/conversation.log");
        let older = dir.join("logs/conversation.log.1");
        for i in 0..30 {
            append(&log, &format!("line {i:02} xxxxxxxxxx"), 100).unwrap();
        }
        let (now, before) = (std::fs::read_to_string(&log).unwrap(), std::fs::read_to_string(&older).unwrap());
        assert!(now.len() <= 100 + 20 && before.len() <= 100 + 20, "{} {}", now.len(), before.len());
        assert!(now.contains("line 29") && !before.contains("line 29"));
        assert!(!now.contains("line 00") && !before.contains("line 00")); // the oldest is gone
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn threads_writing_at_once_keep_a_full_older_copy() {
        let dir = std::env::temp_dir().join(format!("muman-log-threads-{}", std::process::id()));
        let log = dir.join("conversation.log");
        for _ in 0..20 {
            thread::scope(|s| {
                for _ in 0..8 {
                    s.spawn(|| {
                        for _ in 0..25 {
                            append(&log, "0123456789", 200).unwrap();
                        }
                    });
                }
            });
            let older = std::fs::metadata(dir.join("conversation.log.1")).unwrap().len();
            assert!((200..220).contains(&older), "older copy is {older} bytes");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recorder_keeps_only_pre_roll_until_you_speak() {
        let mut rec = Recorder::new(16_000);
        rec.push(&vec![0.0; 32_000], State::Idle);
        assert!(rec.take().is_none());
        rec.push(&vec![0.1; 16_000], State::Listening);
        assert_eq!(rec.take().unwrap().len(), 9_600 + 16_000);
    }

    #[test]
    fn resamples() {
        assert_eq!(resample(&[0.5; 480], 48_000, 16_000), vec![0.5; 160]);
    }

    #[test]
    fn ignores_phantom_words_only_when_faint() {
        assert!(phantom("Thank you.", 0.039));
        assert!(!phantom("Thank you.", 0.6));
        assert!(!phantom("Stop.", 0.05));
    }

    #[test]
    fn spots_unfinished_sentences() {
        assert!(unfinished("I went to the market and"));
        assert!(unfinished("I think that..."));
        assert!(unfinished("Well, because."));
        assert!(!unfinished("Why do you think that?"));
        assert!(!unfinished("It was a good day."));
    }

    fn synthetic_voice(text: &str) -> Vec<f32> {
        let file = std::env::temp_dir().join("muman-test.wav");
        let ok = Command::new("say")
            .arg("-o").arg(&file)
            .args(["--data-format=LEI16@16000", text])
            .status()
            .unwrap();
        assert!(ok.success());
        let bytes = std::fs::read(&file).unwrap();
        let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        bytes[data..]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
            .collect()
    }

    /// Needs whisper, the voice model and Ollama. No microphone, no sound.
    #[test]
    #[ignore]
    fn end_to_end_without_microphone() {
        speech::MUTED.store(true, Ordering::Relaxed);
        let audio = synthetic_voice("Why does water freeze in winter?");
        let brain = Brain::start(Voice::Female);

        let wait = |until: &dyn Fn(&Event) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(90);
            while Instant::now() < deadline {
                for event in brain.events() {
                    match &event {
                        Event::Heard(t) => println!("heard: {t}"),
                        Event::Said(t) => println!("said: {t}"),
                        Event::Timing(t) => println!("{t}"),
                        Event::Failed(e) => panic!("{e}"),
                        _ => {}
                    }
                    if until(&event) {
                        return;
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("timed out");
        };

        for _ in 0..3 {
            brain.respond(audio.clone());
            wait(&|e| matches!(e, Event::Done));
        }
        // Interrupt a reply, then check the next turn still works promptly.
        brain.respond(synthetic_voice("Tell me about the history of India."));
        wait(&|e| matches!(e, Event::Said(_)));
        brain.interrupt();
        let start = Instant::now();
        brain.respond(audio);
        wait(&|e| matches!(e, Event::Done));
        println!("turn after interrupting took {:.1}s", start.elapsed().as_secs_f32());
    }
}
