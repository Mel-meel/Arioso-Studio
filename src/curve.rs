// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module says how the curve of a parameter is drawn, and what a place on the drawing means.
//! A curve is given by its points.
//! Each point holds a value of the parameter, and the value that the controlled thing has at that value of the parameter.
//! The first value is the input of the point, and the second value is the output of the point.
//! The points are given in the order in which they are written, and this is not always the order in which the curve reads them.
//! This module holds numbers only.
//! The window does the drawing.

use arioso::Curve;

use crate::language::decimal;

/// The part of the frame that is added on each side of what must be shown, so that a point can be dragged a little further than the other points.
const MARGIN: f32 = 0.1;

/// The distance, in pixels, between the edge of the drawing and the frame.
/// So a point that is at the edge of the frame is drawn whole.
pub const INSET: f64 = 12.0;

/// The distance, in pixels, between two places where the drawing asks the curve for its value, when the curve is not made of straight lines on the drawing.
const SAMPLE: f64 = 3.0;

/// How the outputs are spaced along the height of the drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// Two outputs that differ by the same amount are the same distance apart.
    Even,
    /// Two outputs of which one is the same number of times the other are the same distance apart.
    /// This is the way to show a frequency, or a time that goes from very short to long.
    Ratio,
}

/// The part of all the values that the drawing of one curve shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// The lowest input and the highest input that the drawing shows.
    pub input: (f32, f32),
    /// The lowest output and the highest output that the drawing shows.
    pub output: (f32, f32),
    pub scale: Scale,
}

/// Returns the two numbers with the lower number first, or `None` if one of them is not a number.
fn ordered(pair: (f32, f32)) -> Option<(f32, f32)> {
    (pair.0.is_finite() && pair.1.is_finite()).then(|| (pair.0.min(pair.1), pair.0.max(pair.1)))
}

impl Frame {
    /// Returns the frame that shows the curve through `points`.
    ///
    /// The frame shows all the points that hold two numbers.
    /// The frame also shows `moves`, which is the range that the parameter moves over.
    /// The frame also shows `usual`, which is the range of the values that the controlled thing usually takes.
    /// The frame is a little larger than all of this, so that the user can drag a point a little further.
    /// The frame does not go below `floor`, if `floor` is given and no point is below it: `floor` is the lowest output that has a meaning.
    ///
    /// The outputs are spaced by their ratio when `usual` covers a thousand times its lowest value or more, and no output is zero or less.
    pub fn around(
        points: &[(f32, f32)],
        moves: (f32, f32),
        usual: (f32, f32),
        floor: Option<f32>,
    ) -> Frame {
        let mut input = ordered(moves).unwrap_or((0.0, 1.0));
        let mut output = ordered(usual).unwrap_or((0.0, 1.0));
        let by_ratio = output.0 > 0.0 && output.1 / output.0 >= 1000.0;
        let whole = points
            .iter()
            .filter(|(at, gives)| at.is_finite() && gives.is_finite());
        for &(at, gives) in whole {
            input = (input.0.min(at), input.1.max(at));
            output = (output.0.min(gives), output.1.max(gives));
        }
        // A range of no width cannot be drawn, so it gets a width.
        if input.1 <= input.0 {
            input = (input.0 - 0.5, input.0 + 0.5);
        }
        if output.1 <= output.0 {
            output = (output.0 - 0.5, output.0 + 0.5);
        }
        let more = (input.1 - input.0) * MARGIN;
        let input = (input.0 - more, input.1 + more);
        if by_ratio && output.0 > 0.0 {
            let more = (output.1 / output.0).powf(MARGIN);
            return Frame {
                input,
                output: (output.0 / more, output.1 * more),
                scale: Scale::Ratio,
            };
        }
        let more = (output.1 - output.0) * MARGIN;
        let low = output.0 - more;
        let low = match floor {
            Some(floor) if floor <= output.0 => low.max(floor),
            _ => low,
        };
        Frame {
            input,
            output: (low, output.1 + more),
            scale: Scale::Even,
        }
    }

    /// Returns how far along the height of the frame an output is: 0 at the lowest output, and 1 at the highest output.
    fn up(&self, gives: f32) -> f64 {
        let (low, high) = (f64::from(self.output.0), f64::from(self.output.1));
        let gives = f64::from(gives);
        match self.scale {
            Scale::Even => (gives - low) / (high - low),
            Scale::Ratio => (gives.max(low) / low).ln() / (high / low).ln(),
        }
    }

    /// Returns the output that is that far along the height of the frame.
    fn output_at(&self, up: f64) -> f32 {
        let (low, high) = (f64::from(self.output.0), f64::from(self.output.1));
        (match self.scale {
            Scale::Even => low + (high - low) * up,
            Scale::Ratio => low * (high / low).powf(up),
        }) as f32
    }

    /// Returns the place of a point on a drawing of that width and that height, in pixels from the top left corner.
    pub fn place(&self, point: (f32, f32), width: f64, height: f64) -> (f64, f64) {
        let (low, high) = (f64::from(self.input.0), f64::from(self.input.1));
        let along = (f64::from(point.0) - low) / (high - low);
        let (wide, tall) = (
            (width - 2.0 * INSET).max(1.0),
            (height - 2.0 * INSET).max(1.0),
        );
        (
            INSET + along * wide,
            height - INSET - self.up(point.1) * tall,
        )
    }

    /// Returns the point that is at that place of a drawing of that width and that height.
    /// A place that is outside the frame gives the nearest point of the frame.
    pub fn point(&self, x: f64, y: f64, width: f64, height: f64) -> (f32, f32) {
        let (wide, tall) = (
            (width - 2.0 * INSET).max(1.0),
            (height - 2.0 * INSET).max(1.0),
        );
        let along = ((x - INSET) / wide).clamp(0.0, 1.0);
        let up = ((height - INSET - y) / tall).clamp(0.0, 1.0);
        let (low, high) = (f64::from(self.input.0), f64::from(self.input.1));
        ((low + (high - low) * along) as f32, self.output_at(up))
    }

    /// Returns the line of the curve through `points`, as places on a drawing of that width and that height.
    /// The line goes from the left edge of the frame to the right edge of the frame.
    /// The curve is flat before its first point and after its last point.
    /// Returns no place when no point holds two numbers.
    pub fn line(&self, points: &[(f32, f32)], width: f64, height: f64) -> Vec<(f64, f64)> {
        let curve = Curve::new(points.iter().copied());
        let (Some(first), Some(last)) = (curve.points().first(), curve.points().last()) else {
            return Vec::new();
        };
        // The corners of the line: the two edges of the frame, and the points between them.
        let mut corners = vec![(self.input.0.min(first.0), first.1)];
        corners.extend(curve.points());
        corners.push((self.input.1.max(last.0), last.1));
        let mut line: Vec<(f64, f64)> = Vec::new();
        for pair in corners.windows(2) {
            let (from, to) = (
                self.place(pair[0], width, height),
                self.place(pair[1], width, height),
            );
            line.push(from);
            // Between two points, the curve is a straight line when the outputs are evenly spaced.
            // Otherwise the drawing asks the curve for more values, at places that are near enough to each other.
            if self.scale == Scale::Ratio && pair[0].1 != pair[1].1 {
                let pieces = ((to.0 - from.0) / SAMPLE).floor() as usize;
                for piece in 1..pieces {
                    let along = piece as f32 / pieces as f32;
                    let at = pair[0].0 + (pair[1].0 - pair[0].0) * along;
                    let gives = pair[0].1 + (pair[1].1 - pair[0].1) * along;
                    line.push(self.place((at, gives), width, height));
                }
            }
            line.push(to);
        }
        line.dedup();
        line
    }

    /// Returns which of `points` is the nearest to that place of a drawing of that width and that height.
    /// Returns `None` when no point is within `reach` pixels of the place.
    /// When two points are equally near, the function returns the point that is written last, because this point is drawn over the other point.
    pub fn nearest(
        &self,
        points: &[(f32, f32)],
        (x, y): (f64, f64),
        (width, height): (f64, f64),
        reach: f64,
    ) -> Option<usize> {
        let mut nearest: Option<(usize, f64)> = None;
        for (index, &point) in points.iter().enumerate() {
            if !point.0.is_finite() || !point.1.is_finite() {
                continue;
            }
            let (at_x, at_y) = self.place(point, width, height);
            let away = (at_x - x).hypot(at_y - y);
            if away <= reach && nearest.is_none_or(|(_, least)| away <= least) {
                nearest = Some((index, away));
            }
        }
        nearest.map(|(index, _)| index)
    }

    /// Returns the steps by which a point that is dragged near `point` moves: the step of its input, and the step of its output.
    /// A dragged point stops only at whole numbers of these steps, so that the numbers that are written in the description stay short.
    /// A step is about one hundredth of what the frame shows.
    /// Where the outputs are spaced by their ratio, the step of the output keeps three digits of the output.
    pub fn steps(&self, point: (f32, f32)) -> (f32, f32) {
        let hundredth = |span: f32| {
            if span.is_finite() && span > 0.0 {
                10f32.powf(((span / 100.0).log10() + 1.0e-4).floor())
            } else {
                0.0
            }
        };
        let output = match self.scale {
            Scale::Even => hundredth(self.output.1 - self.output.0),
            Scale::Ratio => hundredth(point.1.abs()),
        };
        (hundredth(self.input.1 - self.input.0), output)
    }

    /// Returns the inputs at which the drawing has a vertical line, and the outputs at which the drawing has a horizontal line.
    /// These are round numbers.
    pub fn marks(&self) -> (Vec<f32>, Vec<f32>) {
        let outputs = match self.scale {
            Scale::Even => even_marks(self.output, 4),
            Scale::Ratio => ratio_marks(self.output),
        };
        (even_marks(self.input, 5), outputs)
    }
}

/// Returns round numbers between `low` and `high`, with the same distance from each number to the next number.
/// The distance is 1, 2 or 5 times a power of ten.
/// It is the smallest of these distances that cuts the range into no more than one and a half times `wanted` parts.
fn even_marks((low, high): (f32, f32), wanted: usize) -> Vec<f32> {
    let span = f64::from(high) - f64::from(low);
    if !span.is_finite() || span <= 0.0 || wanted == 0 {
        return Vec::new();
    }
    let rough = span / wanted as f64;
    let power = 10f64.powf(rough.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|times| times * power)
        .find(|step| span / step <= wanted as f64 * 1.5)
        .unwrap_or(10.0 * power);
    let first = (f64::from(low) / step).ceil() as i64;
    let last = (f64::from(high) / step).floor() as i64;
    (first..=last)
        .map(|count| (count as f64 * step) as f32)
        .collect()
}

/// Returns round numbers between `low` and `high` for outputs that are spaced by their ratio.
/// These are the powers of ten.
/// When fewer than two powers of ten are in the range, 2 times and 5 times each power of ten are also returned.
fn ratio_marks((low, high): (f32, f32)) -> Vec<f32> {
    if !(low > 0.0 && high > low && high.is_finite()) {
        return Vec::new();
    }
    let (first, last) = (
        f64::from(low).log10().floor() as i32,
        f64::from(high).log10().ceil() as i32,
    );
    let inside = |mark: &f32| *mark >= low && *mark <= high;
    let tens: Vec<f32> = (first..=last)
        .map(|power| 10f64.powi(power) as f32)
        .filter(inside)
        .collect();
    if tens.len() >= 2 {
        return tens;
    }
    (first..=last)
        .flat_map(|power| [1.0, 2.0, 5.0].map(|times| (times * 10f64.powi(power)) as f32))
        .filter(inside)
        .collect()
}

/// Returns the points in the order in which the curve reads them: by rising input.
/// Each point is given by its position among the points as they are written.
/// Two points with the same input stay in the order in which they are written.
/// A point that does not hold two numbers is left out, as the curve leaves it out.
pub fn order(points: &[(f32, f32)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..points.len())
        .filter(|&index| points[index].0.is_finite() && points[index].1.is_finite())
        .collect();
    order.sort_by(|&a, &b| points[a].0.total_cmp(&points[b].0));
    order
}

/// Returns the output that the curve through `points` gives for that input.
pub fn output(points: &[(f32, f32)], input: f32) -> f32 {
    Curve::new(points.iter().copied()).at(input)
}

/// Returns `value` as the nearest number that is a whole number of times `step`.
/// Returns `value` itself when `step` is not a number above zero.
pub fn snapped(value: f32, step: f32) -> f32 {
    if !step.is_finite() || step <= 0.0 || !value.is_finite() {
        return value;
    }
    ((f64::from(value) / f64::from(step)).round() * f64::from(step)) as f32
}

/// Returns a number as it is written on the drawing, which is a short form.
/// A number below 100 keeps three digits that count, and a larger number keeps no decimals.
/// The zeros at the end of the decimals are left out.
pub fn written(value: f32) -> String {
    if !value.is_finite() {
        return "\u{2013}".to_owned();
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    let size = f64::from(value.abs()).log10().floor() as i32;
    let decimals = (2 - size).clamp(0, 6) as usize;
    let text = format!("{value:.decimals$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    if text == "-0" {
        "0".to_owned()
    } else {
        decimal(text.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drawing that is 224 pixels wide and 124 pixels tall: the frame is 200 pixels wide and 100 pixels tall.
    const BOX: (f64, f64) = (200.0 + 2.0 * INSET, 100.0 + 2.0 * INSET);

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn a_frame_shows_the_points_the_range_of_the_parameter_and_the_usual_values() {
        // A gain that goes from 1 to 0.7, over a parameter that moves from 0 to 4.
        let points = [(0.5, 1.0), (4.0, 0.7)];
        let frame = Frame::around(&points, (0.0, 4.0), (0.0, 1.0), Some(0.0));
        assert_eq!(frame.scale, Scale::Even);
        // One tenth more on each side, and nothing below the lowest value that has a meaning.
        assert!((frame.input.0 + 0.4).abs() < 1e-6 && (frame.input.1 - 4.4).abs() < 1e-6);
        assert_eq!(frame.output.0, 0.0);
        assert!((frame.output.1 - 1.1).abs() < 1e-6);
        // A point that is outside all of this is shown too.
        let far = Frame::around(
            &[(-2.0, 3.0), (9.0, -1.0)],
            (0.0, 4.0),
            (0.0, 1.0),
            Some(0.0),
        );
        assert!(far.input.0 < -2.0 && far.input.1 > 9.0);
        assert!(far.output.0 < -1.0 && far.output.1 > 3.0);
        // Without a lowest value, the frame is larger at the bottom too.
        let free = Frame::around(&points, (0.0, 4.0), (0.0, 1.0), None);
        assert!((free.output.0 + 0.1).abs() < 1e-6);
        // A point that does not hold two numbers changes nothing.
        let holed = [
            (0.5, 1.0),
            (f32::NAN, 9.0),
            (50.0, f32::INFINITY),
            (4.0, 0.7),
        ];
        assert_eq!(
            Frame::around(&holed, (0.0, 4.0), (0.0, 1.0), Some(0.0)),
            frame
        );
        // The two ends of a range can be given in any order.
        assert_eq!(
            Frame::around(&points, (4.0, 0.0), (1.0, 0.0), Some(0.0)),
            frame
        );
    }

    #[test]
    fn a_frame_always_has_a_width_and_a_height() {
        // One point, on a parameter that does not move, for a thing that has one usual value.
        let frame = Frame::around(&[(2.0, 5.0)], (2.0, 2.0), (5.0, 5.0), None);
        assert!(frame.input.0 < 2.0 && frame.input.1 > 2.0);
        assert!(frame.output.0 < 5.0 && frame.output.1 > 5.0);
        let place = frame.place((2.0, 5.0), BOX.0, BOX.1);
        assert!(near(place, (BOX.0 / 2.0, BOX.1 / 2.0)), "{place:?}");
        // Ranges that are not numbers are replaced by the range from 0 to 1.
        let frame = Frame::around(&[], (f32::NAN, 1.0), (0.0, f32::INFINITY), None);
        assert!(frame.input.0 < 0.0 && frame.input.1 > 1.0);
        assert!(frame.output.0 < 0.0 && frame.output.1 > 1.0);
        // A drawing that is too small for its frame still gives places that are numbers.
        let small = frame.place((0.5, 0.5), 4.0, 4.0);
        assert!(small.0.is_finite() && small.1.is_finite());
        let back = frame.point(2.0, 2.0, 4.0, 4.0);
        assert!(back.0.is_finite() && back.1.is_finite());
    }

    #[test]
    fn a_place_on_the_drawing_is_a_point_and_a_point_is_a_place() {
        let frame = Frame {
            input: (0.0, 4.0),
            output: (0.0, 2.0),
            scale: Scale::Even,
        };
        // The lowest input is at the left, and the lowest output is at the bottom.
        assert!(near(
            frame.place((0.0, 0.0), BOX.0, BOX.1),
            (INSET, BOX.1 - INSET)
        ));
        assert!(near(
            frame.place((4.0, 2.0), BOX.0, BOX.1),
            (BOX.0 - INSET, INSET)
        ));
        assert!(near(
            frame.place((1.0, 0.5), BOX.0, BOX.1),
            (INSET + 50.0, INSET + 75.0)
        ));
        // And back.
        for point in [(0.0, 0.0), (4.0, 2.0), (1.0, 0.5), (3.3, 1.9)] {
            let (x, y) = frame.place(point, BOX.0, BOX.1);
            let back = frame.point(x, y, BOX.0, BOX.1);
            assert!(
                (back.0 - point.0).abs() < 1e-4 && (back.1 - point.1).abs() < 1e-4,
                "{point:?} {back:?}"
            );
        }
        // A place outside the frame is the nearest point of the frame.
        assert_eq!(frame.point(-50.0, 500.0, BOX.0, BOX.1), (0.0, 0.0));
        assert_eq!(frame.point(5000.0, -3.0, BOX.0, BOX.1), (4.0, 2.0));
    }

    #[test]
    fn a_frequency_is_spaced_by_its_ratio() {
        // The frequency of a filter, from 20000 Hz down to 250 Hz.
        let points = [(0.0, 20000.0), (2.0, 250.0)];
        let frame = Frame::around(&points, (0.0, 2.0), (10.0, 22000.0), None);
        assert_eq!(frame.scale, Scale::Ratio);
        assert!(frame.output.0 > 0.0 && frame.output.0 < 10.0 && frame.output.1 > 22000.0);
        // 100 Hz, 1000 Hz and 10000 Hz are the same distance apart.
        let y = |hertz: f32| frame.place((0.0, hertz), BOX.0, BOX.1).1;
        assert!((y(100.0) - y(1000.0) - (y(1000.0) - y(10000.0))).abs() < 1e-3);
        assert!(y(100.0) > y(1000.0));
        // And back.
        let (x, at) = frame.place((1.0, 440.0), BOX.0, BOX.1);
        let back = frame.point(x, at, BOX.0, BOX.1);
        assert!(
            (back.0 - 1.0).abs() < 1e-4 && (back.1 - 440.0).abs() < 0.05,
            "{back:?}"
        );
        // The powers of ten are marked.
        assert_eq!(frame.marks().1, [10.0, 100.0, 1000.0, 10000.0]);

        // A point at zero has no place on such a scale, so the outputs are then evenly spaced.
        let with_zero = [(0.0, 20000.0), (2.0, 0.0)];
        let frame = Frame::around(&with_zero, (0.0, 2.0), (10.0, 22000.0), None);
        assert_eq!(frame.scale, Scale::Even);
        // A range that covers less than a thousand times its lowest value is evenly spaced.
        let frame = Frame::around(&[(0.0, 1.0)], (0.0, 2.0), (0.2, 30.0), None);
        assert_eq!(frame.scale, Scale::Even);
    }

    #[test]
    fn the_line_of_a_curve_goes_through_its_points_and_is_flat_outside_them() {
        let frame = Frame {
            input: (0.0, 4.0),
            output: (0.0, 2.0),
            scale: Scale::Even,
        };
        // The points are written in another order than the order in which the curve reads them.
        let points = [(3.0, 2.0), (1.0, 0.0), (2.0, 1.0)];
        let line = frame.line(&points, BOX.0, BOX.1);
        let at = |point| frame.place(point, BOX.0, BOX.1);
        let wanted = [
            at((0.0, 0.0)),
            at((1.0, 0.0)),
            at((2.0, 1.0)),
            at((3.0, 2.0)),
            at((4.0, 2.0)),
        ];
        assert_eq!(line.len(), wanted.len(), "{line:?}");
        assert!(
            line.iter().zip(wanted).all(|(a, b)| near(*a, b)),
            "{line:?}"
        );
        // Two points at the same input make a step, from the point that is written first to the point that is written second.
        let step = [(1.0, 0.5), (2.0, 0.5), (2.0, 1.5), (3.0, 1.5)];
        let line = frame.line(&step, BOX.0, BOX.1);
        assert!(near(line[2], at((2.0, 0.5))) && near(line[3], at((2.0, 1.5))));
        // A curve with one point is flat.
        let line = frame.line(&[(2.0, 1.0)], BOX.0, BOX.1);
        assert!(near(line[0], at((0.0, 1.0))) && near(*line.last().unwrap(), at((4.0, 1.0))));
        // No point, no line.
        assert!(frame.line(&[], BOX.0, BOX.1).is_empty());
        assert!(frame.line(&[(f32::NAN, 1.0)], BOX.0, BOX.1).is_empty());
    }

    #[test]
    fn the_line_of_a_curve_is_bent_where_the_outputs_are_spaced_by_their_ratio() {
        let frame = Frame {
            input: (0.0, 2.0),
            output: (10.0, 100_000.0),
            scale: Scale::Ratio,
        };
        let points = [(0.0, 20000.0), (2.0, 200.0)];
        let line = frame.line(&points, BOX.0, BOX.1);
        // The line has many places, and each place is on the curve.
        assert!(line.len() > 50, "{}", line.len());
        for &(x, y) in &line {
            let (input, shown) = frame.point(x, y, BOX.0, BOX.1);
            let gives = output(&points, input);
            assert!(
                (shown / gives - 1.0).abs() < 1e-3,
                "{input} {shown} {gives}"
            );
        }
        // In the middle of the two points, the curve gives 10100 Hz.
        // On the drawing, this place is above the middle of the straight line between the two points.
        let middle = frame.place((1.0, 10100.0), BOX.0, BOX.1);
        let (from, to) = (
            frame.place(points[0], BOX.0, BOX.1),
            frame.place(points[1], BOX.0, BOX.1),
        );
        assert!(middle.1 < (from.1 + to.1) / 2.0 - 10.0);
        // A flat part needs no more places than its two ends.
        let flat = frame.line(&[(0.0, 500.0), (2.0, 500.0)], BOX.0, BOX.1);
        assert_eq!(flat.len(), 2, "{flat:?}");
    }

    #[test]
    fn the_point_under_the_pointer_is_the_nearest_point_that_is_near_enough() {
        let frame = Frame {
            input: (0.0, 4.0),
            output: (0.0, 2.0),
            scale: Scale::Even,
        };
        let points = [(3.0, 2.0), (1.0, 0.0), (f32::NAN, 1.0), (2.0, 1.0)];
        let at = |point| frame.place(point, BOX.0, BOX.1);
        let under = |place: (f64, f64)| frame.nearest(&points, place, BOX, 10.0);
        let (x, y) = at((1.0, 0.0));
        assert_eq!(under((x + 3.0, y - 4.0)), Some(1));
        assert_eq!(under((x + 9.0, y - 9.0)), None);
        let (x, y) = at((2.0, 1.0));
        assert_eq!(under((x, y)), Some(3));
        // Between two points that are both near enough, the nearest point is the one.
        let both = [(1.0, 1.0), (1.2, 1.0)];
        let (x, y) = at((1.0, 1.0));
        assert_eq!(frame.nearest(&both, (x + 2.0, y), BOX, 20.0), Some(0));
        assert_eq!(frame.nearest(&both, (x + 8.0, y), BOX, 20.0), Some(1));
        // Two points at the same place: the point that is written last is drawn over the other point.
        let same = [(1.0, 1.0), (1.0, 1.0)];
        assert_eq!(frame.nearest(&same, (x, y), BOX, 20.0), Some(1));
    }

    #[test]
    fn the_marks_are_round_numbers_inside_the_frame() {
        assert_eq!(even_marks((0.0, 1.0), 4), [0.0, 0.2, 0.4, 0.6, 0.8, 1.0]);
        assert_eq!(even_marks((-0.4, 4.4), 5), [0.0, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            even_marks((-88.0, 8.0), 4),
            [-80.0, -60.0, -40.0, -20.0, 0.0]
        );
        assert_eq!(even_marks((0.013, 0.027), 4), [0.015, 0.02, 0.025]);
        assert!(even_marks((1.0, 1.0), 4).is_empty());
        assert!(even_marks((0.0, f32::INFINITY), 4).is_empty());
        for (range, wanted) in [((0.0, 7.3), 4), ((3.0, 3.001), 5), ((-1e6, 1e6), 5)] {
            let marks = even_marks(range, wanted);
            assert!(
                marks.len() >= 2 && marks.len() <= 2 * wanted + 1,
                "{marks:?}"
            );
            assert!(
                marks
                    .iter()
                    .all(|mark| *mark >= range.0 && *mark <= range.1)
            );
        }
        assert_eq!(ratio_marks((5.0, 30000.0)), [10.0, 100.0, 1000.0, 10000.0]);
        // With one power of ten or none in the range, there are marks between the powers of ten.
        assert_eq!(ratio_marks((30.0, 300.0)), [50.0, 100.0, 200.0]);
        assert_eq!(ratio_marks((2.5, 8.0)), [5.0]);
        assert!(ratio_marks((0.0, 100.0)).is_empty());
        let frame = Frame::around(&[(0.0, 1.0), (4.0, 0.5)], (0.0, 4.0), (0.0, 1.0), Some(0.0));
        assert_eq!(
            frame.marks(),
            (
                vec![0.0, 1.0, 2.0, 3.0, 4.0],
                vec![0.0, 0.2, 0.4, 0.6, 0.8, 1.0]
            )
        );
    }

    #[test]
    fn the_points_are_read_by_rising_input() {
        let points = [
            (3.0, 2.0),
            (1.0, 0.0),
            (f32::NAN, 1.0),
            (1.0, 5.0),
            (2.0, 1.0),
        ];
        assert_eq!(order(&points), [1, 3, 4, 0]);
        assert!(order(&[]).is_empty());
        // The output is what the engine computes.
        assert_eq!(output(&points, 1.5), 3.0);
        assert_eq!(output(&points, -7.0), 0.0);
        assert_eq!(output(&points, 70.0), 2.0);
        assert_eq!(output(&[], 1.0), 0.0);
    }

    #[test]
    fn a_dragged_value_goes_to_the_nearest_step() {
        assert_eq!(snapped(0.1234, 0.01), 0.12);
        assert_eq!(snapped(0.126, 0.01), 0.13);
        assert_eq!(snapped(-7.4, 5.0), -5.0);
        assert_eq!(snapped(1234.0, 100.0), 1200.0);
        // Without a step, the value stays as it is.
        assert_eq!(snapped(0.1234, 0.0), 0.1234);
        assert_eq!(snapped(0.1234, f32::NAN), 0.1234);
        assert!(snapped(f32::NAN, 0.01).is_nan());
    }

    #[test]
    fn a_dragged_point_moves_by_steps_of_about_a_hundredth_of_the_frame() {
        let frame = Frame::around(&[(0.0, 1.0), (2.0, 0.7)], (0.0, 2.0), (0.0, 1.0), Some(0.0));
        let steps = frame.steps((1.0, 0.5));
        assert!(
            (steps.0 - 0.01).abs() < 1e-6 && (steps.1 - 0.01).abs() < 1e-6,
            "{steps:?}"
        );
        // A level in decibels, over a parameter that goes up to 100.
        let frame = Frame::around(&[(0.0, -20.0)], (0.0, 100.0), (-80.0, 0.0), None);
        let steps = frame.steps((50.0, -20.0));
        assert!(
            (steps.0 - 1.0).abs() < 1e-6 && (steps.1 - 0.1).abs() < 1e-6,
            "{steps:?}"
        );
        // A frequency keeps three digits, wherever it is.
        let frame = Frame::around(&[(0.0, 20000.0)], (0.0, 2.0), (10.0, 22000.0), None);
        assert_eq!(frame.scale, Scale::Ratio);
        assert!((frame.steps((1.0, 20000.0)).1 - 100.0).abs() < 1e-3);
        assert!((frame.steps((1.0, 251.3)).1 - 1.0).abs() < 1e-6);
        assert!((frame.steps((1.0, 31.5)).1 - 0.1).abs() < 1e-6);
        assert_eq!(snapped(251.3, frame.steps((1.0, 251.3)).1), 251.0);
    }

    #[test]
    fn a_number_is_written_short() {
        for (value, text) in [
            (0.0, "0"),
            (1.0, "1"),
            (0.25, "0.25"),
            (0.7, "0.7"),
            (1.2345, "1.23"),
            (12.345, "12.3"),
            (250.0, "250"),
            (20000.0, "20000"),
            (0.001234, "0.00123"),
            (-0.5, "-0.5"),
            (-0.0001, "-0.0001"),
            (1e-9, "0"),
        ] {
            assert_eq!(written(value), text, "{value}");
        }
        assert_eq!(written(f32::NAN), "\u{2013}");
    }
}
