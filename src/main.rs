mod emotion;
mod expression;
mod mind;
mod senses;
mod speech;
mod stt;
mod thought;

use std::sync::mpsc::Receiver;
use std::time::Duration;

use eframe::egui::{self, Align2, Color32, FontId, Sense, vec2};

struct Muman {
    _stream: Option<cpal::Stream>,
    ears: Option<Receiver<senses::Hearing>>,
    recorder: thought::Recorder,
    brain: thought::Brain,
    heard: String,
    said: String,
    timing: String,
    error: Option<String>,
    mind: mind::Mind,
    shape: expression::Shape,
    level: f32,
    heard_anything: bool,
    age: f32,
}

impl Muman {
    fn new(options: speech::Options) -> Self {
        let (stream, rate, ears, error) = match senses::listen() {
            Ok((stream, rate, ears)) => (Some(stream), rate, Some(ears), None),
            Err(e) => (None, 16_000, None, Some(e)),
        };
        Self {
            _stream: stream,
            ears,
            error,
            recorder: thought::Recorder::new(rate),
            brain: thought::Brain::start(options.voice),
            heard: String::new(),
            said: String::new(),
            timing: String::new(),
            mind: mind::Mind::new(options.interrupt),
            shape: Default::default(),
            level: 0.0,
            heard_anything: false,
            age: 0.0,
        }
    }
}

impl eframe::App for Muman {
    // Runs even when the window is hidden, so the mind keeps listening.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        // Time is counted in audio frames, so no speech is skipped between redraws.
        if let Some(ears) = &self.ears {
            for hearing in ears.try_iter() {
                self.level = hearing.level;
                self.heard_anything |= hearing.level > 0.0;
                if self.mind.tick(hearing.voice, senses::FRAME_MS) {
                    self.brain.interrupt();
                }
                self.recorder.push(&hearing.samples, self.mind.state);
                if self.mind.state == mind::State::YourTurnDone {
                    if let Some(audio) = self.recorder.take() {
                        self.mind.thinking();
                        self.brain.respond(audio);
                    }
                }
            }
        }
        for event in self.brain.events() {
            match event {
                thought::Event::Heard(text) => {
                    self.heard = text;
                    self.said.clear();
                    self.error = None;
                }
                thought::Event::Said(sentence) => {
                    self.mind.speaking();
                    self.said.push_str(&sentence);
                    self.said.push(' ');
                }
                thought::Event::Timing(timing) => self.timing = timing,
                thought::Event::Failed(e) => self.error = Some(e),
                thought::Event::Done if self.mind.busy() => self.mind.finished(),
                thought::Event::Waiting if self.mind.busy() => self.mind.waiting(),
                thought::Event::Done | thought::Event::Waiting => {}
            }
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        self.age += dt;
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::hover());
        let rect = response.rect;
        painter.rect_filled(rect, 0.0, Color32::from_rgb(16, 18, 26));
        self.shape.draw(&painter, rect.center(), self.mind.state, self.mind.attention, self.level, dt);

        let status = match (&self.error, self.mind.state) {
            (Some(e), _) => format!("Problem: {e}"),
            _ if !self.heard_anything && self.age > 2.0 => {
                "No sound. Check microphone permission in System Settings.".into()
            }
            (_, mind::State::Idle) => "idle".into(),
            (_, mind::State::Listening) => "listening".into(),
            (_, mind::State::Waiting) => "take your time".into(),
            (_, mind::State::YourTurnDone) => "my turn".into(),
            (_, mind::State::Thinking) => "thinking".into(),
            (_, mind::State::Speaking) => "speaking".into(),
        };
        painter.text(
            rect.center_bottom() - vec2(0.0, 40.0),
            Align2::CENTER_CENTER,
            status,
            FontId::proportional(16.0),
            Color32::LIGHT_GRAY,
        );
        let mut y = rect.top() + 36.0;
        for (who, text, color) in [("you", &self.heard, Color32::GRAY), ("muman", &self.said, Color32::WHITE)] {
            if text.is_empty() {
                continue;
            }
            let galley = painter.layout(
                format!("{who}: {text}"),
                FontId::proportional(14.0),
                color,
                rect.width() - 24.0,
            );
            let height = galley.size().y;
            painter.galley(egui::pos2(rect.left() + 12.0, y), galley, color);
            y += height + 6.0;
        }
        painter.text(
            rect.center_bottom() - vec2(0.0, 18.0),
            Align2::CENTER_CENTER,
            &self.timing,
            FontId::monospace(11.0),
            Color32::GRAY,
        );
        painter.text(
            rect.left_top() + vec2(12.0, 12.0),
            Align2::LEFT_TOP,
            format!("level {:.3}   attention {:.2}", self.level, self.mind.attention),
            FontId::monospace(12.0),
            Color32::GRAY,
        );
    }
}

fn main() -> eframe::Result {
    let flags = speech::Options::from_args(std::env::args().skip(1)).unwrap_or_else(|usage| {
        eprintln!("{usage}");
        std::process::exit(2);
    });
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([520.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native("muman", options, Box::new(move |_| Ok(Box::new(Muman::new(flags)))))
}
