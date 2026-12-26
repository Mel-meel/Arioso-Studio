// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module says how levels are shown.
//! It holds a meter that jumps up and falls back slowly.
//! It holds the position of a level along the meter.
//! It holds the load of the engine as a curve of the last half minute.
//! This module holds numbers only.
//! The window does the drawing.

use std::collections::VecDeque;

use crate::language::{decimal, tr};
use crate::say_n;

/// The quietest level and the loudest level that a meter shows, in decibels relative to full scale.
pub const FLOOR_DB: f32 = -60.0;
pub const TOP_DB: f32 = 6.0;

/// The speed at which the level shown by a meter falls back, in decibels per second.
const FALL: f32 = 24.0;
/// The time that the loudest level stays marked before the mark also falls, and the time that a level over full scale stays flagged.
/// Both times are in seconds.
const HOLD: f32 = 1.5;
const OVER: f32 = 2.0;

/// Returns a level in decibels relative to full scale.
/// The result is 0 for a level of 1, and about -6 for a level of one half.
/// For silence, the result is lower than every number.
/// The result is the same for a value that is not a level at all.
pub fn decibels(level: f32) -> f32 {
    if level > 0.0 {
        20.0 * level.log10()
    } else {
        f32::NEG_INFINITY
    }
}

/// Returns the position of a level in decibels along a meter.
/// The position is 0 at the quiet end of the meter and below it.
/// The position is 1 at the loud end of the meter and above it.
pub fn place(db: f32) -> f32 {
    if db.is_nan() {
        return 0.0;
    }
    ((db - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0)
}

/// Returns a level as it is written next to a meter, for example `-7.3 dB`.
/// For a level that is below the whole meter, the result is a dash.
pub fn written(db: f32) -> String {
    if db > FLOOR_DB {
        decimal(format!("{db:.1} dB"))
    } else {
        "\u{2013}".to_owned()
    }
}

/// The difference from which a sound stands apart from the other sounds of its event, in decibels.
/// This is twice the height of the wave, and it is heard at once when the sounds come one after the other.
const APART_DB: f32 = 6.0;

/// Returns, for each of these levels in decibels, how far it is from the level in the middle of all, when it is so far that it stands apart.
/// The result is above zero for a level that is higher than the others.
/// With fewer than three levels, there is no way to say which one is not like the others, so none stands apart.
pub fn apart(levels: &[f32]) -> Vec<Option<f32>> {
    if levels.len() < 3 {
        return vec![None; levels.len()];
    }
    // Everything below the whole meter is silence.
    let heard: Vec<f32> = levels.iter().map(|level| level.max(FLOOR_DB)).collect();
    let mut sorted = heard.clone();
    sorted.sort_by(f32::total_cmp);
    let half = sorted.len() / 2;
    let middle = if sorted.len() % 2 == 1 {
        sorted[half]
    } else {
        (sorted[half - 1] + sorted[half]) / 2.0
    };
    let far = heard.iter().map(|level| level - middle);
    far.map(|far| (far.abs() >= APART_DB).then_some(far))
        .collect()
}

/// Returns how many voices are heard, in words, for example `2 heard`.
pub fn heard_of_them(count: usize) -> String {
    // Translators: this is a number of voices.
    say_n!("{n} heard", "{n} heard", n = count)
}

/// Returns a number of voices in words, for example `1 voice` or `3 voices`.
pub fn voices_said(count: usize) -> String {
    say_n!("{n} voice", "{n} voices", n = count)
}

/// The part of a meter that a level is in.
/// The zone decides the colour of the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// Up to 12 dB below full scale.
    Calm,
    /// From 12 dB below full scale to 3 dB below full scale.
    Loud,
    /// From 3 dB below full scale and above.
    Hot,
}

/// The zones of a meter.
/// Each zone comes with the level where it starts.
pub const ZONES: [(f32, Zone); 3] = [
    (FLOOR_DB, Zone::Calm),
    (-12.0, Zone::Loud),
    (-3.0, Zone::Hot),
];

/// Returns the zone that a level is in.
pub fn zone(db: f32) -> Zone {
    ZONES
        .iter()
        .rev()
        .find(|(from, _)| db >= *from)
        .map_or(Zone::Calm, |(_, zone)| *zone)
}

/// Returns the lit part of a meter that shows `db`, as segments of one colour.
/// Each segment has its start and its end along the meter, from 0 to 1.
pub fn lit(db: f32) -> Vec<(f32, f32, Zone)> {
    let end = place(db);
    ZONES
        .iter()
        .enumerate()
        .filter_map(|(index, &(from, zone))| {
            let to = ZONES.get(index + 1).map_or(TOP_DB, |(next, _)| *next);
            let (from, to) = (place(from), place(to).min(end));
            (to > from).then_some((from, to, zone))
        })
        .collect()
}

/// One channel of a meter.
/// It holds what the meter shows from the peaks that it receives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meter {
    shown: f32,
    held: f32,
    held_for: f32,
    over_for: f32,
}

impl Default for Meter {
    fn default() -> Self {
        Self::new()
    }
}

impl Meter {
    /// Makes a meter that has received nothing yet.
    pub fn new() -> Self {
        Self {
            shown: f32::NEG_INFINITY,
            held: f32::NEG_INFINITY,
            held_for: 0.0,
            over_for: 0.0,
        }
    }

    /// Takes the loudest level of the last `seconds`.
    /// The shown level goes up to this level immediately, or falls back towards it.
    /// The loudest shown level stays marked for some time, then the mark also falls.
    pub fn update(&mut self, peak: f32, seconds: f32) {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        let peak_db = decibels(if peak.is_finite() { peak } else { 0.0 });
        self.shown = peak_db.max(self.shown - FALL * seconds);
        if self.shown < FLOOR_DB {
            self.shown = f32::NEG_INFINITY;
        }
        if self.shown >= self.held {
            self.held = self.shown;
            self.held_for = 0.0;
        } else {
            self.held_for += seconds;
            if self.held_for > HOLD {
                self.held = (self.held - FALL * seconds).max(self.shown);
            }
            if self.held < FLOOR_DB {
                self.held = f32::NEG_INFINITY;
            }
        }
        if peak_db > 0.0 {
            self.over_for = OVER;
        } else {
            self.over_for = (self.over_for - seconds).max(0.0);
        }
    }

    /// Returns the level that is shown, in decibels.
    pub fn shown(&self) -> f32 {
        self.shown
    }

    /// Returns the loudest recent level, in decibels.
    pub fn held(&self) -> f32 {
        self.held
    }

    /// Tells whether the level went over full scale recently.
    pub fn over(&self) -> bool {
        self.over_for > 0.0
    }
}

/// Returns the message to show when the thing that plays starts to be heard, or stops being heard.
/// `was` tells whether it was heard at the last check, if there was a check.
/// `is` tells whether it is heard now.
/// The function returns nothing while the state stays the same.
/// The function also returns nothing the first time, because another part of the code says it.
pub fn heard_said(was: Option<bool>, is: bool) -> Option<&'static str> {
    match (was, is) {
        (Some(false), true) => Some(tr(
            "An output device is available again. You can hear the sounds from now on.",
        )),
        (Some(true), false) => Some(tr("The output device is not available any more. \
             The sounds continue to play, but you cannot hear them until a device is available \
             again.")),
        _ => None,
    }
}

/// Returns the gain that a volume slider at position `slider`, from 0 to 1, stands for.
/// The gain is the square of the slider position.
/// The square is nearer to how loud a gain sounds than the gain itself is.
pub fn gain_of(slider: f32) -> f32 {
    let slider = if slider.is_nan() {
        0.0
    } else {
        slider.clamp(0.0, 1.0)
    };
    slider * slider
}

/// Returns the position of a volume slider for this gain.
/// This is the reverse calculation.
pub fn slider_of(gain: f32) -> f32 {
    if gain.is_nan() {
        0.0
    } else {
        gain.clamp(0.0, 1.0).sqrt()
    }
}

/// The load of the engine over the recent past.
/// Each load is a part of the available time, taken each time the load was asked.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadHistory {
    capacity: usize,
    loads: VecDeque<f32>,
}

impl LoadHistory {
    /// The smallest value that the top of a load curve stands for.
    /// This value is 2 % of the available time, so that a very small load is drawn as a very small curve.
    pub const LEAST_TOP: f32 = 0.02;

    /// Makes a history of the last `capacity` loads.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            loads: VecDeque::new(),
        }
    }

    /// Adds a load.
    /// When there is no room, the history forgets the oldest load.
    /// A value that is not a load counts as no load.
    pub fn push(&mut self, load: f32) {
        if self.loads.len() >= self.capacity {
            self.loads.pop_front();
        }
        self.loads
            .push_back(if load.is_finite() { load.max(0.0) } else { 0.0 });
    }

    pub fn len(&self) -> usize {
        self.loads.len()
    }

    pub fn is_empty(&self) -> bool {
        self.loads.is_empty()
    }

    /// The highest load in the history, and the mean of all the loads.
    /// Both are zero when the history is empty.
    pub fn highest(&self) -> f32 {
        self.loads.iter().copied().fold(0.0, f32::max)
    }

    pub fn mean(&self) -> f32 {
        if self.loads.is_empty() {
            return 0.0;
        }
        (self.loads.iter().map(|&load| f64::from(load)).sum::<f64>() / self.loads.len() as f64)
            as f32
    }

    /// Returns the load that the top of the curve stands for.
    /// This is the highest load in the history, and at least [`Self::LEAST_TOP`].
    pub fn top(&self) -> f32 {
        self.highest().max(Self::LEAST_TOP)
    }

    /// Returns the curve, drawn in a box with this width and this height.
    /// The curve has one point for each load.
    /// The newest load is at the right edge.
    /// The other loads are to the left of it, at the same distance as in a full history.
    /// `y` is counted down from the top of the box, as is usual for drawing.
    pub fn curve(&self, width: f64, height: f64) -> Vec<(f64, f64)> {
        let top = f64::from(self.top());
        let step = width / (self.capacity.max(2) - 1) as f64;
        let first = self.capacity.saturating_sub(self.loads.len());
        self.loads
            .iter()
            .enumerate()
            .map(|(index, &load)| {
                // The part is never more than the whole, because the top is the highest load.
                let part = f64::from(load) / top;
                ((first + index) as f64 * step, height * (1.0 - part))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_stands_apart_when_it_is_far_from_the_middle_of_the_others() {
        assert_eq!(apart(&[]), []);
        // With two levels, nobody can say which one is wrong.
        assert_eq!(apart(&[-10.0, -40.0]), [None, None]);
        assert_eq!(
            apart(&[-20.0, -14.0, -22.0, -20.0, -26.5]),
            [None, Some(6.0), None, None, Some(-6.5)]
        );
        assert_eq!(apart(&[-20.0, -14.5, -21.0]), [None; 3]);
        // With an even number of levels, the middle is between two of them.
        assert_eq!(
            apart(&[-20.0, -22.0, -14.0, -23.0]),
            [None, None, Some(7.0), None]
        );
        // One very low level does not move the middle.
        let silent = apart(&[f32::NEG_INFINITY, -20.0, -20.0]);
        assert_eq!(silent, [Some(FLOOR_DB + 20.0), None, None]);
    }

    #[test]
    fn it_is_said_when_what_plays_starts_or_stops_being_heard_and_only_then() {
        // Nothing is said the first time the state is known, whether the sound is heard or not.
        assert_eq!(heard_said(None, true), None);
        assert_eq!(heard_said(None, false), None);
        // Nothing is said while the state stays the same.
        assert_eq!(heard_said(Some(true), true), None);
        assert_eq!(heard_said(Some(false), false), None);
        let back = heard_said(Some(false), true).unwrap();
        assert!(
            back.starts_with("An output device is available again"),
            "{back}"
        );
        let gone = heard_said(Some(true), false).unwrap();
        assert!(
            gone.starts_with("The output device is not available any more"),
            "{gone}"
        );
    }

    /// Tells whether two curves are the same, within the precision of floating-point numbers.
    fn same(curve: Vec<(f64, f64)>, expected: &[(f64, f64)]) -> bool {
        curve.len() == expected.len()
            && curve
                .iter()
                .zip(expected)
                .all(|(a, b)| (a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5)
    }

    #[test]
    fn a_level_is_placed_along_a_meter_by_its_decibels() {
        assert_eq!(decibels(1.0), 0.0);
        assert!((decibels(0.5) + 6.0206).abs() < 1e-3);
        assert!((decibels(2.0) - 6.0206).abs() < 1e-3);
        assert_eq!(decibels(0.0), f32::NEG_INFINITY);
        assert_eq!(decibels(-1.0), f32::NEG_INFINITY);
        assert_eq!(decibels(f32::NAN), f32::NEG_INFINITY);

        assert_eq!(place(FLOOR_DB), 0.0);
        assert_eq!(place(TOP_DB), 1.0);
        assert_eq!(place(f32::NEG_INFINITY), 0.0);
        assert_eq!(place(-200.0), 0.0);
        assert_eq!(place(40.0), 1.0);
        assert_eq!(place(f32::NAN), 0.0);
        assert!((place(-27.0) - 0.5).abs() < 1e-6);
        assert!((place(0.0) - 60.0 / 66.0).abs() < 1e-6);

        assert_eq!(written(-7.34), "-7.3 dB");
        assert_eq!(written(0.0), "0.0 dB");
        assert_eq!(written(3.52), "3.5 dB");
        assert_eq!(written(FLOOR_DB), "\u{2013}");
        assert_eq!(written(f32::NEG_INFINITY), "\u{2013}");
        assert_eq!(written(f32::NAN), "\u{2013}");

        assert_eq!(voices_said(0), "0 voices");
        assert_eq!(voices_said(1), "1 voice");
        assert_eq!(voices_said(2), "2 voices");
    }

    #[test]
    fn a_meter_is_lit_in_the_colours_of_its_zones() {
        assert_eq!(zone(-40.0), Zone::Calm);
        assert_eq!(zone(-12.1), Zone::Calm);
        assert_eq!(zone(-12.0), Zone::Loud);
        assert_eq!(zone(-3.1), Zone::Loud);
        assert_eq!(zone(-3.0), Zone::Hot);
        assert_eq!(zone(5.0), Zone::Hot);
        assert_eq!(zone(f32::NEG_INFINITY), Zone::Calm);
        assert_eq!(zone(f32::NAN), Zone::Calm);

        assert_eq!(lit(f32::NEG_INFINITY), []);
        assert_eq!(lit(FLOOR_DB), []);
        assert_eq!(lit(-30.0), [(0.0, place(-30.0), Zone::Calm)]);
        assert_eq!(
            lit(-6.0),
            [
                (0.0, place(-12.0), Zone::Calm),
                (place(-12.0), place(-6.0), Zone::Loud)
            ]
        );
        assert_eq!(
            lit(20.0),
            [
                (0.0, place(-12.0), Zone::Calm),
                (place(-12.0), place(-3.0), Zone::Loud),
                (place(-3.0), 1.0, Zone::Hot)
            ]
        );
        // Exactly at the level where a zone starts, no part of this zone is lit yet.
        assert_eq!(lit(-12.0), [(0.0, place(-12.0), Zone::Calm)]);
    }

    #[test]
    fn a_meter_jumps_up_and_falls_back_slowly() {
        let mut meter = Meter::new();
        assert_eq!(meter.shown(), f32::NEG_INFINITY);
        assert_eq!(meter.held(), f32::NEG_INFINITY);
        assert!(!meter.over());

        meter.update(0.5, 0.04);
        let half = decibels(0.5);
        assert_eq!(meter.shown(), half);
        assert_eq!(meter.held(), half);
        // Then silence: the shown level falls by 24 dB per second, and the mark stays.
        meter.update(0.0, 0.25);
        assert!((meter.shown() - (half - 6.0)).abs() < 1e-4);
        assert_eq!(meter.held(), half);
        // A level that is quieter than the shown level does not change the fall.
        // A level that is louder is shown immediately.
        meter.update(0.01, 0.25);
        assert!((meter.shown() - (half - 12.0)).abs() < 1e-4);
        meter.update(0.25, 0.25);
        assert_eq!(meter.shown(), decibels(0.25));
        assert_eq!(meter.held(), half);

        // The mark stays for one second and a half from the moment when it was set.
        // Then the mark falls at the same speed.
        // The mark never falls below the shown level.
        meter.update(0.0, 0.5);
        assert_eq!(meter.held(), half, "1.25 s after");
        meter.update(0.0, 0.5);
        assert!((meter.held() - (half - 12.0)).abs() < 1e-4, "1.75 s after");
        meter.update(0.25, 0.04);
        assert_eq!(meter.shown(), decibels(0.25));
        assert_eq!(meter.held(), decibels(0.25));
        meter.update(0.2, 3.0);
        assert_eq!(meter.shown(), decibels(0.2));
        assert_eq!(meter.held(), decibels(0.2));
        // A new loudest level becomes the mark immediately, and the mark is held from this moment.
        meter.update(0.9, 0.04);
        assert_eq!(meter.held(), decibels(0.9));
        meter.update(0.0, 1.4);
        assert_eq!(meter.held(), decibels(0.9));

        // When nothing more arrives, the meter goes back to showing nothing.
        meter.update(0.0, 10.0);
        assert_eq!(meter.shown(), f32::NEG_INFINITY);
        meter.update(0.0, 10.0);
        assert_eq!(meter.held(), f32::NEG_INFINITY);
    }

    #[test]
    fn a_meter_flags_what_went_over_full_scale_for_a_while() {
        let mut meter = Meter::new();
        meter.update(1.0, 0.04);
        assert!(!meter.over(), "full scale is not over it");
        meter.update(1.01, 0.04);
        assert!(meter.over());
        meter.update(0.1, 1.9);
        assert!(meter.over());
        meter.update(0.1, 0.2);
        assert!(!meter.over());
    }

    #[test]
    fn a_meter_makes_nothing_of_what_is_not_a_level_or_a_time() {
        let mut meter = Meter::new();
        meter.update(0.5, 0.04);
        let before = meter;
        for (peak, seconds) in [
            (f32::NAN, 0.0),
            (f32::INFINITY, 0.0),
            (-1.0, 0.0),
            (0.0, f32::NAN),
            (0.0, f32::INFINITY),
            (0.0, -3.0),
        ] {
            meter.update(peak, seconds);
            assert_eq!(meter, before, "{peak} over {seconds} s");
        }
    }

    #[test]
    fn a_volume_slider_stands_for_the_square_of_where_it_is() {
        assert_eq!(gain_of(0.0), 0.0);
        assert_eq!(gain_of(1.0), 1.0);
        assert_eq!(gain_of(0.5), 0.25);
        assert_eq!(gain_of(3.0), 1.0);
        assert_eq!(gain_of(-1.0), 0.0);
        assert_eq!(gain_of(f32::NAN), 0.0);
        assert_eq!(slider_of(0.25), 0.5);
        assert_eq!(slider_of(4.0), 1.0);
        assert_eq!(slider_of(-0.5), 0.0);
        assert_eq!(slider_of(f32::NAN), 0.0);
        for slider in [0.0, 0.1, 0.33, 0.8, 1.0] {
            assert!((slider_of(gain_of(slider)) - slider).abs() < 1e-6);
        }
    }

    #[test]
    fn a_load_history_keeps_the_last_loads_and_draws_them() {
        let mut history = LoadHistory::new(5);
        assert!(history.is_empty());
        assert_eq!(history.highest(), 0.0);
        assert_eq!(history.mean(), 0.0);
        assert_eq!(history.top(), LoadHistory::LEAST_TOP);
        assert_eq!(history.curve(100.0, 40.0), []);

        history.push(0.01);
        history.push(0.04);
        assert_eq!(history.len(), 2);
        assert_eq!(history.highest(), 0.04);
        assert!((history.mean() - 0.025).abs() < 1e-7);
        assert_eq!(history.top(), 0.04);
        // The newest load is at the right edge, and the load before it is one step to its left.
        // The highest load is at the top of the box.
        assert!(same(
            history.curve(100.0, 40.0),
            &[(75.0, 30.0), (100.0, 0.0)]
        ));

        for load in [0.02, 0.0, 0.01, 0.03] {
            history.push(load);
        }
        assert_eq!(history.len(), 5);
        // The oldest load is forgotten: 0.04 is now the first load.
        assert_eq!(history.highest(), 0.04);
        assert!(same(
            history.curve(100.0, 40.0),
            &[
                (0.0, 0.0),
                (25.0, 20.0),
                (50.0, 40.0),
                (75.0, 30.0),
                (100.0, 10.0)
            ]
        ));
        history.push(0.0);
        assert_eq!(history.highest(), 0.03);

        // A very small load is drawn as a very small curve.
        let mut idle = LoadHistory::new(4);
        idle.push(0.001);
        assert_eq!(idle.top(), 0.02);
        assert!(same(idle.curve(10.0, 40.0), &[(10.0, 38.0)]));
        // A value that is not a load counts as no load.
        for never in [f32::NAN, f32::INFINITY, -1.0] {
            idle.push(never);
            assert_eq!(idle.highest(), 0.001);
        }
        assert_eq!(idle.len(), 4);
        // A history of one load, or of no load, can still be drawn.
        let mut one = LoadHistory::new(1);
        one.push(0.5);
        one.push(0.25);
        assert!(same(one.curve(10.0, 40.0), &[(0.0, 0.0)]));
        let mut none = LoadHistory::new(0);
        none.push(0.5);
        assert_eq!(none.len(), 1);
    }
}
