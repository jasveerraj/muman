//! Plays a voice clip ourselves, so the face knows exactly which moment is
//! being heard, and derives mouth shapes from the sound.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

/// Length of one mouth shape.
pub const STEP_MS: u64 = 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viseme {
    /// How far the jaw is open, 0..1.
    pub open: f32,
    /// Lip shape: -1 rounded ("oo"), 1 spread ("ee", "s").
    pub wide: f32,
}

pub struct Wav {
    pub rate: u32,
    pub samples: Vec<f32>,
}

/// Reads the 16-bit mono WAV files the voice model writes.
pub fn read(path: &Path) -> io::Result<Wav> {
    parse(&std::fs::read(path)?).ok_or_else(|| io::Error::other("not a WAV file"))
}

fn parse(bytes: &[u8]) -> Option<Wav> {
    let start = bytes.windows(4).position(|w| w == b"data")? + 8;
    let rate = u32::from_le_bytes(bytes.get(24..28)?.try_into().ok()?);
    let samples = bytes
        .get(start..)?
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect();
    (rate > 0).then_some(Wav { rate, samples })
}

/// One speech sound (IPA) and when it is spoken, in seconds.
pub type Phone = (char, f32, f32);

const CLOSED: Viseme = Viseme { open: 0.0, wide: 0.0 };

/// The mouth position for a sound. `None` for marks that have no shape of their
/// own (stress, length, spaces).
fn shape(phone: char) -> Option<Viseme> {
    let (open, wide) = match phone {
        'a' | 'ɑ' | 'æ' => (1.0, 0.1),
        'ɐ' | 'ʌ' => (0.75, 0.0),
        'ɛ' | 'e' => (0.65, 0.5),
        'ə' | 'ɜ' | 'ɚ' | 'ᵊ' => (0.45, 0.0),
        'ɪ' | 'ᵻ' => (0.4, 0.5),
        'i' => (0.3, 0.9),
        'ɔ' | 'ɒ' => (0.8, -0.6),
        'o' | 'O' => (0.6, -0.8),
        'u' | 'ʊ' => (0.35, -0.9),
        'w' => (0.2, -1.0),
        'm' | 'b' | 'p' => (0.0, 0.0),
        'f' | 'v' => (0.1, 0.3),
        's' | 'z' => (0.15, 0.7),
        'ʃ' | 'ʒ' | 'ʧ' | 'ʤ' => (0.25, -0.5),
        'ɹ' | 'r' => (0.3, -0.4),
        'j' => (0.25, 0.7),
        '.' | ',' | '!' | '?' | ';' | ':' | '—' | '…' => (0.0, 0.0),
        c if c.is_alphabetic() && !matches!(c, 'ˈ' | 'ˌ' | 'ː' | 'ʰ' | 'ʲ') => (0.25, 0.1),
        _ => return None,
    };
    Some(Viseme { open, wide })
}

/// The mouth for every step of a clip, from the sounds the voice model says it
/// is making at that moment.
pub fn visemes(wav: &Wav, phones: &[Phone]) -> Vec<Viseme> {
    let step = (wav.rate as u64 * STEP_MS / 1000).max(1) as usize;
    let seconds = STEP_MS as f32 / 1000.0;
    let mut held = CLOSED;
    let mut next = 0;
    let raw: Vec<Viseme> = wav
        .samples
        .chunks(step)
        .enumerate()
        .map(|(i, chunk)| {
            let now = (i as f32 + 0.5) * seconds;
            while next < phones.len() && phones[next].1 <= now {
                held = shape(phones[next].0).unwrap_or(held);
                next += 1;
            }
            // Silence is a resting mouth, whatever the timing says.
            let power = chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32;
            let ended = phones.last().is_none_or(|p| now > p.2);
            if power.sqrt() < 0.005 || ended { CLOSED } else { held }
        })
        .collect();
    smooth(&raw)
}

/// Mouths glide between shapes, but must still visibly close for m, b and p.
fn smooth(raw: &[Viseme]) -> Vec<Viseme> {
    const WEIGHTS: [f32; 5] = [1.0, 2.0, 3.0, 2.0, 1.0];
    (0..raw.len())
        .map(|i| {
            let (mut open, mut wide) = (0.0, 0.0);
            for (k, weight) in WEIGHTS.iter().enumerate() {
                let at = (i + k).checked_sub(2).and_then(|j| raw.get(j));
                open += weight * at.map_or(0.0, |v| v.open);
                wide += weight * at.map_or(0.0, |v| v.wide);
            }
            let open = open / 9.0;
            let meets = raw[i].open == 0.0;
            Viseme { open: if meets { open * 0.35 } else { open }, wide: wide / 9.0 }
        })
        .collect()
}

fn output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    wav: Arc<Wav>,
    volume: f32,
    position: Arc<AtomicUsize>,
    failed: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = config.channels as usize;
    let ratio = wav.rate as f64 / config.sample_rate as f64;
    let mut frame_number = 0usize;
    device.build_output_stream(
        config,
        move |data: &mut [T], _: &_| {
            for frame in data.chunks_mut(channels) {
                let at = frame_number as f64 * ratio;
                let (i, part) = (at as usize, at.fract() as f32);
                let a = wav.samples.get(i).copied().unwrap_or(0.0);
                let b = wav.samples.get(i + 1).copied().unwrap_or(a);
                frame.fill(T::from_sample((a + (b - a) * part) * volume));
                frame_number += 1;
            }
            position.store((frame_number as f64 * ratio) as usize, Ordering::Relaxed);
        },
        move |e: cpal::Error| {
            // Sound carries on after these two; anything else ends the clip.
            use cpal::ErrorKind::{DeviceChanged, RealtimeDenied};
            if !matches!(e.kind(), DeviceChanged | RealtimeDenied) {
                eprintln!("speaker: {e}");
                failed.store(true, Ordering::Relaxed);
            }
        },
        None,
    )
}

/// Plays a clip, reporting the position being heard in milliseconds. Stops at
/// once when `cancelled`; returns false in that case.
pub fn play(
    wav: Wav,
    volume: f32,
    cancelled: impl Fn() -> bool,
    mut heard: impl FnMut(u64),
) -> io::Result<bool> {
    let fail = |e: &dyn std::fmt::Display| io::Error::other(format!("speaker: {e}"));
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| io::Error::other("no speaker found"))?;
    let supported = device.default_output_config().map_err(|e| fail(&e))?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let wav = Arc::new(wav);
    let position = Arc::new(AtomicUsize::new(0));
    let failed = Arc::new(AtomicBool::new(false));
    let (w, p, f) = (wav.clone(), position.clone(), failed.clone());
    let stream = match format {
        SampleFormat::F32 => output::<f32>(&device, config, w, volume, p, f),
        SampleFormat::I16 => output::<i16>(&device, config, w, volume, p, f),
        SampleFormat::I32 => output::<i32>(&device, config, w, volume, p, f),
        other => return Err(fail(&format!("unsupported format {other}"))),
    }
    .map_err(|e| fail(&e))?;
    stream.play().map_err(|e| fail(&e))?;

    // What is handed to the sound system is heard a little later.
    const BUFFERED_MS: u64 = 40;
    let limit = Duration::from_millis(wav.samples.len() as u64 * 1000 / wav.rate as u64 + 3000);
    let started = std::time::Instant::now();
    loop {
        if cancelled() {
            return Ok(false);
        }
        if failed.load(Ordering::Relaxed) || started.elapsed() > limit {
            return Err(fail(&"playback stalled"));
        }
        let played = position.load(Ordering::Relaxed);
        let ms = (played as u64 * 1000 / wav.rate as u64).saturating_sub(BUFFERED_MS);
        heard(ms);
        if played >= wav.samples.len() + wav.rate as usize / 20 {
            return Ok(true);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// The name of the current sound output if it is a loudspeaker the microphone would hear.
pub fn loudspeaker() -> Option<String> {
    let device = cpal::default_host().default_output_device()?;
    let name = device.description().ok()?.name().to_string();
    is_loudspeaker(&name).then_some(name)
}

/// macOS names built-in outputs "MacBook Air Speakers", "Mac mini Speakers" and so on.
fn is_loudspeaker(name: &str) -> bool {
    name.to_lowercase().contains("speaker")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speakers_are_told_apart_from_headphones_by_name() {
        for name in ["MacBook Air Speakers", "Mac mini Speakers", "External Speaker"] {
            assert!(is_loudspeaker(name), "{name}");
        }
        for name in ["External Headphones", "AirPods Pro", "USB Audio Device", ""] {
            assert!(!is_loudspeaker(name), "{name}");
        }
    }

    /// Voice for 1 s, then 0.4 s of silence, then voice again.
    fn speech() -> Wav {
        let tone = |n: usize| (0..n).map(|i| (i as f32 * 0.09).sin() * 0.5).collect::<Vec<_>>();
        let mut samples = tone(24_000);
        samples.extend(vec![0.0; 9_600]);
        samples.extend(tone(24_000));
        Wav { rate: 24_000, samples }
    }

    #[test]
    fn mouth_follows_the_timed_sounds() {
        // "ma", a pause, then "oo"
        let phones =
            [('m', 0.0, 0.2), ('ˈ', 0.2, 0.3), ('ɑ', 0.3, 1.0), (' ', 1.0, 1.4), ('u', 1.4, 2.4)];
        let shapes = visemes(&speech(), &phones);
        let at = |t: f32| shapes[(t * 50.0) as usize];
        assert_eq!(at(0.1).open, 0.0); // lips together on m
        assert!(at(0.6).open > 0.9);
        assert_eq!(at(1.2).open, 0.0); // silent pause
        assert!(at(1.8).wide < -0.8); // rounded
    }

    /// Plays half a second of silence through the real speaker.
    #[test]
    #[ignore]
    fn reports_position_while_playing() {
        let wav = Wav { rate: 24_000, samples: vec![0.0; 12_000] };
        let mut last = 0;
        assert!(play(wav, 1.0, || false, |ms| last = ms).unwrap());
        assert!((450..700).contains(&last), "{last}");
    }
}
