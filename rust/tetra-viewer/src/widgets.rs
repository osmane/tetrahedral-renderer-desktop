//! The panels' number field (docs/mimari/paneller.md "4."): a value with an arrow at each end, as Blender's fields have
//! them. A click on an arrow steps the value, a drag anywhere on the field changes it, and a click in its middle lets
//! it be typed. A slider may stand before the field and a name after it: the two then move one value.
//!
//! The field is egui's `DragValue` with room left at its ends; the arrows are drawn over it and take the clicks
//! there, while a drag that starts on an arrow is still the field's.

use std::ops::RangeInclusive;

use egui::emath::Numeric;

/// The width of an arrow's room at each end of a field, in points.
const ARROW: f32 = 11.0;
/// The points a drag over a field with a slider takes to cross its range.
const DRAG_SPAN: f64 = 300.0;

/// A number field of the panels.
#[must_use = "a number field is drawn by `ui.add`"]
pub struct Number<'a, N: Numeric> {
    value: &'a mut N,
    range: RangeInclusive<N>,
    step: f64,
    speed: Option<f64>,
    prefix: &'a str,
    suffix: String,
    decimals: Option<(usize, bool)>,
    grid: Option<f64>,
    keep: bool,
    slider: Option<Option<f64>>,
    text: &'a str,
}

impl<'a, N: Numeric> Number<'a, N> {
    /// A field of `value` within `range`: what is typed, dragged or stepped stays in it. An arrow steps by 1.
    pub fn new(value: &'a mut N, range: RangeInclusive<N>) -> Self {
        Self { value, range, step: 1.0, speed: None, prefix: "", suffix: String::new(), decimals: None, grid: None, keep: false, slider: None, text: "" }
    }

    /// What a click on an arrow adds or takes.
    pub fn step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    /// What a point of a drag over the field adds.
    pub fn speed(mut self, speed: f64) -> Self {
        self.speed = Some(speed);
        self
    }

    pub fn prefix(mut self, prefix: &'a str) -> Self {
        self.prefix = prefix;
        self
    }

    pub fn suffix(mut self, suffix: impl Into<String>) -> Self {
        self.suffix = suffix.into();
        self
    }

    /// The most decimals shown; the user's input is rounded to them.
    pub fn max_decimals(mut self, decimals: usize) -> Self {
        self.decimals = Some((decimals, false));
        self
    }

    /// As `max_decimals`, and as many are always shown.
    pub fn fixed_decimals(mut self, decimals: usize) -> Self {
        self.decimals = Some((decimals, true));
        self
    }

    /// The user's input is put on the multiples of `grid` from the range's start.
    pub fn grid(mut self, grid: f64) -> Self {
        self.grid = Some(grid);
        self
    }

    /// A value outside the range or between the grid's values is shown as it is: only the user's input is clamped
    /// and put on the grid.
    pub fn keep(mut self) -> Self {
        self.keep = true;
        self
    }

    /// A slider over the range stands before the field.
    pub fn slider(mut self) -> Self {
        self.slider = Some(None);
        self
    }

    /// As `slider`, on a logarithmic scale whose smallest value above zero is `smallest`.
    pub fn log_slider(mut self, smallest: f64) -> Self {
        self.slider = Some(Some(smallest));
        self
    }

    /// The name after the field.
    pub fn text(mut self, text: &'a str) -> Self {
        self.text = text;
        self
    }

    fn bounds(&self) -> (f64, f64) {
        (self.range.start().to_f64(), self.range.end().to_f64())
    }

    /// A value the user gave as it is stored: in the range, on the grid, rounded to the decimals shown.
    fn settled(&self, value: f64) -> f64 {
        let (low, high) = self.bounds();
        let mut value = if low <= high { value.clamp(low, high) } else { value };
        if let Some(grid) = self.grid.filter(|g| *g > 0.0) {
            value = low + ((value - low) / grid).round() * grid;
        }
        // Without decimals of its own a sum keeps nine: 0.1 + 0.2 is 0.3.
        egui::emath::round_to_decimals(value, self.decimals.map_or(9, |(decimals, _)| decimals))
    }

    /// The field with its arrows.
    fn field(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let (low, high) = self.bounds();
        let before = self.value.to_f64();
        let mut drag = egui::DragValue::new(&mut *self.value).range(self.range.clone()).clamp_existing_to_range(!self.keep).prefix(self.prefix).suffix(self.suffix.clone());
        // Beside a slider a drag crosses the range as the slider does.
        match (self.speed, self.slider) {
            (Some(speed), _) => drag = drag.speed(speed),
            (None, Some(_)) if high > low => drag = drag.speed((high - low) / DRAG_SPAN),
            _ => {}
        }
        drag = match self.decimals {
            Some((decimals, true)) => drag.fixed_decimals(decimals),
            Some((decimals, false)) => drag.max_decimals(decimals),
            None => drag,
        };
        // The text keeps clear of the arrows.
        let padding = ui.spacing().button_padding.x;
        ui.spacing_mut().button_padding.x = padding + ARROW;
        let mut response = ui.add(drag);
        ui.spacing_mut().button_padding.x = padding;
        // What was typed or dragged goes on the grid; a value only shown does not.
        if response.changed() && (self.grid.is_some() || self.decimals.is_some()) {
            let settled = self.settled(self.value.to_f64());
            *self.value = N::from_f64(settled);
        }
        // While the value is typed the field is a text field: no arrows.
        if !response.has_focus() {
            let clicked = arrows(ui, &response, padding + ARROW);
            if clicked != 0.0 {
                let stepped = self.settled(self.value.to_f64() + clicked * self.step);
                *self.value = N::from_f64(stepped);
            }
        }
        if self.value.to_f64() != before {
            response.mark_changed();
        }
        response
    }
}

/// The two arrows of a field, each in `room` points at an end of it: -1 or 1 when one was clicked, else 0.
fn arrows(ui: &egui::Ui, field: &egui::Response, room: f32) -> f64 {
    let rect = field.rect;
    let mut clicked = 0.0;
    for (k, sign) in [-1.0f32, 1.0].into_iter().enumerate() {
        let x = if sign < 0.0 { rect.left()..=rect.left() + room } else { rect.right() - room..=rect.right() };
        let zone = egui::Rect::from_x_y_ranges(x, rect.y_range());
        let arrow = ui.interact(zone, field.id.with(("arrow", k)), egui::Sense::click());
        if arrow.clicked() {
            clicked = sign as f64;
        }
        let color = if arrow.hovered() { ui.visuals().strong_text_color() } else { ui.visuals().weak_text_color() };
        chevron(ui.painter(), zone.center(), sign, color);
    }
    clicked
}

/// An arrow head at `centre` that points left (`sign` below zero) or right.
pub fn chevron(painter: &egui::Painter, centre: egui::Pos2, sign: f32, color: egui::Color32) {
    let (half_width, half_height) = (2.0, 3.5);
    let stroke = egui::Stroke::new(1.3, color);
    let tip = egui::pos2(centre.x + sign * half_width, centre.y);
    for dy in [-half_height, half_height] {
        painter.line_segment([egui::pos2(centre.x - sign * half_width, centre.y + dy), tip], stroke);
    }
}

impl<N: Numeric> egui::Widget for Number<'_, N> {
    fn ui(mut self, ui: &mut egui::Ui) -> egui::Response {
        let Some(scale) = self.slider else { return self.field(ui) };
        ui.horizontal(|ui| {
            let mut slider = egui::Slider::new(&mut *self.value, self.range.clone()).show_value(false);
            slider = slider.clamping(if self.keep { egui::SliderClamping::Edits } else { egui::SliderClamping::Always });
            if let Some(grid) = self.grid {
                slider = slider.step_by(grid);
            }
            if let Some((decimals, _)) = self.decimals {
                slider = slider.max_decimals(decimals);
            }
            if let Some(smallest) = scale {
                slider = slider.logarithmic(true).smallest_positive(smallest);
            }
            let slider = ui.add(slider);
            let field = self.field(ui);
            if !self.text.is_empty() {
                ui.label(self.text);
            }
            slider.union(field)
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The value after `frames` frames of a field drawn without input, and whether it ever changed.
    fn shown<N: Numeric>(mut value: N, field: impl Fn(&mut N) -> Number<'_, N>) -> (N, bool) {
        let ctx = egui::Context::default();
        let mut changed = false;
        for _ in 0..3 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| changed |= ui.add(field(&mut value)).changed());
            output.textures_delta.clear();
        }
        (value, changed)
    }

    #[test]
    fn a_value_shown_is_not_changed() {
        // Kept, a value outside the range and off the grid stays as it is, with a slider too: nothing is sent.
        assert_eq!(shown(118.512_782f64, |v| Number::new(v, -90.0..=90.0).grid(0.1).fixed_decimals(1).keep()), (118.512_782, false));
        assert_eq!(shown(118.512_782f64, |v| Number::new(v, -90.0..=90.0).grid(0.1).fixed_decimals(1).keep().slider().text("x")), (118.512_782, false));
        assert_eq!(shown(0.394_599_7f32, |v| Number::new(v, 0.0..=1.0).step(0.01).keep().log_slider(1e-4)), (0.394_599_7, false));
        // Not kept, it is brought into the range.
        assert_eq!(shown(700u32, |v| Number::new(v, 1..=512)), (512, true));
        assert_eq!(shown(37u32, |v| Number::new(v, 0..=100).slider().suffix(" / 100")), (37, false));
    }

    #[test]
    fn the_users_input_is_settled() {
        let mut v = 0.0;
        assert_eq!(Number::new(&mut v, -180.0..=180.0).grid(0.5).fixed_decimals(1).settled(12.34), 12.5);
        assert_eq!(Number::new(&mut v, -180.0..=180.0).grid(0.5).fixed_decimals(1).settled(500.0), 180.0);
        // A sum of steps keeps no float noise.
        let mut w = 0.0;
        assert_eq!(Number::new(&mut w, 0.0..=10.0).step(0.1).settled(0.1 + 0.2), 0.3);
        // An empty range (a scene without objects) clamps nothing.
        let (mut n, low, high) = (3u32, 1, 0);
        assert_eq!(Number::new(&mut n, low..=high).settled(7.0), 7.0);
    }
}
