//! Microphone capture and voice activity detection.

use std::sync::mpsc::{Receiver, Sender, channel};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

/// Length of one analysed audio frame.
pub const FRAME_MS: u32 = 20;

/// What the detector concluded about one frame.
#[derive(Clone, Debug)]
pub struct Hearing {
    pub level: f32,
    pub voice: bool,
    /// The mono audio of this frame.
    pub samples: Vec<f32>,
}

/// Energy-based detector with an adaptive noise floor.
pub struct Vad {
    floor: f32,
    loud: u32,
    quiet: u32,
    voice: bool,
}

impl Vad {
    const MIN_LEVEL: f32 = 0.008;
    const ONSET_FRAMES: u32 = 3; // 60 ms, ignores clicks
    const HANGOVER_FRAMES: u32 = 10; // 200 ms, bridges gaps inside words

    pub fn new() -> Self {
        Self { floor: 0.003, loud: 0, quiet: 0, voice: false }
    }

    /// Takes the level of one frame and says whether someone is speaking.
    pub fn push(&mut self, level: f32) -> bool {
        let loud = level > (self.floor * 3.0).max(Self::MIN_LEVEL);
        if loud {
            self.loud += 1;
            self.quiet = 0;
        } else {
            self.quiet += 1;
            self.loud = 0;
        }
        // Follow quieter rooms quickly and noisier rooms slowly.
        let rate = if level < self.floor { 0.1 } else if !loud { 0.02 } else { 0.001 };
        self.floor += (level - self.floor) * rate;

        if self.loud >= Self::ONSET_FRAMES {
            self.voice = true;
        } else if self.quiet >= Self::HANGOVER_FRAMES {
            self.voice = false;
        }
        self.voice
    }
}

fn rms(frame: &[f32]) -> f32 {
    (frame.iter().map(|s| s * s).sum::<f32>() / frame.len().max(1) as f32).sqrt()
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    tx: Sender<Hearing>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let frame_len = (config.sample_rate * FRAME_MS / 1000) as usize;
    let mut frame = Vec::with_capacity(frame_len);
    let mut vad = Vad::new();
    device.build_input_stream(
        config,
        move |data: &[T], _: &_| {
            for sample in data.chunks(channels) {
                frame.push(f32::from_sample(sample[0]));
                if frame.len() == frame_len {
                    let level = rms(&frame);
                    let voice = vad.push(level);
                    let samples = std::mem::replace(&mut frame, Vec::with_capacity(frame_len));
                    let _ = tx.send(Hearing { level, voice, samples });
                }
            }
        },
        |err| eprintln!("microphone: {err}"),
        None,
    )
}

/// Opens the default microphone. Keep the stream alive to keep listening.
pub fn listen() -> Result<(cpal::Stream, u32, Receiver<Hearing>), String> {
    let device = cpal::default_host().default_input_device().ok_or("no microphone found")?;
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let (tx, rx) = channel();
    let rate = config.sample_rate;
    let stream = match format {
        SampleFormat::F32 => build::<f32>(&device, config, tx),
        SampleFormat::I16 => build::<i16>(&device, config, tx),
        SampleFormat::I32 => build::<i32>(&device, config, tx),
        other => return Err(format!("unsupported sample format {other}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, rate, rx))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(vad: &mut Vad, level: f32, frames: u32) -> bool {
        (0..frames).map(|_| vad.push(level)).last().unwrap()
    }

    #[test]
    fn ignores_a_click_and_hears_speech() {
        let mut vad = Vad::new();
        assert!(!run(&mut vad, 0.002, 50));
        assert!(!run(&mut vad, 0.2, 1));
        assert!(!run(&mut vad, 0.002, 5));
        assert!(run(&mut vad, 0.1, 10));
    }

    #[test]
    fn bridges_short_gaps_then_releases() {
        let mut vad = Vad::new();
        run(&mut vad, 0.1, 10);
        assert!(run(&mut vad, 0.002, 5));
        assert!(!run(&mut vad, 0.002, 10));
    }
}
