//! The placeholder body: a shape that reacts to the mind.

use eframe::egui::{Color32, Painter, Pos2, Stroke, epaint::PathShape, pos2, vec2};

use crate::mind::State;

#[derive(Default)]
pub struct Shape {
    time: f32,
    level: f32,
    size: f32,
}

impl Shape {
    pub fn draw(&mut self, painter: &Painter, centre: Pos2, state: State, attention: f32, level: f32, dt: f32) {
        self.time += dt;
        // Rise fast, fall gently, so it feels alive instead of jittery.
        let loudness = (level * 8.0).min(1.0);
        let speed = if loudness > self.level { 20.0 } else { 6.0 };
        self.level += (loudness - self.level) * (speed * dt).min(1.0);

        let (color, size, breath) = match state {
            State::Idle => (Color32::from_rgb(90, 100, 130), 80.0, 0.8),
            State::Listening => (Color32::from_rgb(80, 200, 170), 110.0, 2.0),
            State::Waiting => (Color32::from_rgb(110, 170, 220), 104.0, 1.2),
            State::YourTurnDone => (Color32::from_rgb(230, 180, 90), 96.0, 3.0),
            State::Thinking => (Color32::from_rgb(170, 130, 230), 88.0, 5.0),
            State::Speaking => (Color32::from_rgb(240, 130, 120), 108.0, 8.0),
        };
        if self.size == 0.0 {
            self.size = size;
        }
        self.size += (size - self.size) * (5.0 * dt).min(1.0);

        let radius = self.size + (self.time * breath).sin() * 4.0 + attention * 12.0;
        let points = (0..96)
            .map(|i| {
                let a = i as f32 / 96.0 * std::f32::consts::TAU;
                let ripple = (a * 5.0 + self.time * 6.0).sin() * self.level * 22.0;
                let r = radius + ripple;
                pos2(centre.x + a.cos() * r, centre.y + a.sin() * r)
            })
            .collect();
        painter.add(PathShape::closed_line(points, Stroke::new(4.0, color)));
        painter.circle_filled(centre + vec2(0.0, -attention * 14.0), 14.0 + self.level * 14.0, color);
    }
}
