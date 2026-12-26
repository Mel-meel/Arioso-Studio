// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module says where the source and the listener are.
//! It holds a place on the plan, and the same place as the listener sees it.
//! It holds the plan on which the source and the listener are shown and moved.
//! The plan is seen from above.
//! At the start, the listener is in the middle of the plan and faces the top.
//! It holds the path of the source when the source moves by itself, past the listener.
//! It holds the distances up to which the plan can be shown, to look at the middle of the plan from nearer.
//! This module holds numbers only.
//! The window does the drawing.

use crate::language::{decimal, tr};
use crate::say;

/// A place on the plan.
/// The place says how far it is to the right of the middle of the plan, and how far it is toward the top of the plan.
/// For a listener that is in the middle and faces the top, this is how far the place is to the right and how far it is ahead.
/// The same two numbers also say a place as a listener sees it, wherever this listener is (see [`Place::seen_from`]).
/// The unit is the unit of the distances of the bank.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Place {
    pub right: f32,
    pub ahead: f32,
}

impl Place {
    /// The middle of the plan, where the listener is at the start.
    pub const MIDDLE: Place = Place {
        right: 0.0,
        ahead: 0.0,
    };

    pub fn new(right: f32, ahead: f32) -> Self {
        Self { right, ahead }
    }

    /// Tells whether this value is a place at all.
    /// It is a place when both of its values are numbers.
    pub fn is_one(self) -> bool {
        self.right.is_finite() && self.ahead.is_finite()
    }

    /// Returns the distance from the listener to the place.
    pub fn distance(self) -> f32 {
        self.right.hypot(self.ahead)
    }

    /// Returns the direction of the place from the listener, in degrees.
    /// 0 is straight ahead, 90 is to the right, -90 is to the left, and 180 is behind.
    pub fn bearing(self) -> f32 {
        self.right.atan2(self.ahead).to_degrees()
    }

    /// Returns the place itself if it is not further than `reach`.
    /// Otherwise, returns the place that is in the same direction and at this distance.
    pub fn within(self, reach: f32) -> Place {
        let distance = self.distance();
        if distance <= reach || distance == 0.0 {
            return self;
        }
        // Compute the direction first, then the distance.
        // A place can be too far to square its numbers, but it is still in some direction from the listener.
        let largest = self.right.abs().max(self.ahead.abs());
        let (right, ahead) = (self.right / largest, self.ahead / largest);
        let length = right.hypot(ahead);
        Place::new(right / length * reach, ahead / length * reach)
    }

    /// Returns this place of the plan as a listener sees it: how far to its right, and how far ahead of it.
    /// The listener is at the place `listener` of the plan.
    /// It faces the direction `facing`, in degrees: 0 is the top of the plan, and 90 is the right of the plan.
    pub fn seen_from(self, listener: Place, facing: f32) -> Place {
        if listener == Place::MIDDLE && facing == 0.0 {
            return self;
        }
        let (sin, cos) = facing.to_radians().sin_cos();
        let (right, ahead) = (self.right - listener.right, self.ahead - listener.ahead);
        Place::new(right * cos - ahead * sin, right * sin + ahead * cos)
    }

    /// Returns the direction that a listener at this place faces when it looks at `place`, in degrees.
    /// The result is nothing when `place` is this place, or when one of the two is not a place.
    pub fn facing_to(self, place: Place) -> Option<f32> {
        let to = Place::new(place.right - self.right, place.ahead - self.ahead);
        (to.is_one() && to.distance() > 0.0).then(|| to.bearing())
    }

    /// Returns the place in words: the distance and the direction.
    /// The place is a place as the listener sees it.
    pub fn written(self) -> String {
        let distance = self.distance();
        if distance < 0.05 {
            return tr("at the place of the listener").to_owned();
        }
        let bearing = self.bearing();
        let way = if bearing.abs() < 0.5 {
            tr("directly in front").to_owned()
        } else if bearing.abs() > 179.5 {
            tr("directly behind").to_owned()
        } else {
            let degrees = bearing.abs();
            if bearing > 0.0 {
                say!("{degrees:.0}\u{b0} to the right", degrees)
            } else {
                say!("{degrees:.0}\u{b0} to the left", degrees)
            }
        };
        say!("at a distance of {distance:.1}, {way}", distance, way)
    }
}

/// The path of a source that moves by itself.
/// The source goes straight past the listener, from one edge of the plan to the other edge and back.
/// The source continues for as long as it is allowed to.
///
/// The path goes through the place where the source is when the path is made.
/// The path is at a right angle to the direction from the listener to this place.
/// The source goes to the right, as seen from the listener when the listener looks at this place.
/// When the path goes through the listener itself, the source goes from the left of the plan to the right of the plan.
///
/// `nearest` is the place of the path that is nearest to the middle of the plan: the path goes as far on one side of this place as on the other side.
/// For a listener in the middle of the plan, this is also the place where the source is nearest to the listener.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pass {
    pub nearest: Place,
    /// The direction in which the source goes forward (see [`Pass::way`]).
    way: (f32, f32),
    /// The distance of the source from `nearest` along the path.
    /// The source can be before this place, where the value is below zero, or past this place.
    pub along: f32,
    /// Tells whether the source is going forward, or coming back.
    pub onwards: bool,
}

impl Pass {
    /// Makes the path through `place`, past a listener that is in the middle of the plan.
    /// The source is at this place and is going forward.
    pub fn through(place: Place) -> Self {
        Self {
            nearest: place,
            way: Self::way_past(place),
            along: 0.0,
            onwards: true,
        }
    }

    /// Makes the path through `place`, past a listener that is at the place `listener`.
    /// The source is at this place and is going forward.
    pub fn past(listener: Place, place: Place) -> Self {
        if listener == Place::MIDDLE {
            return Self::through(place);
        }
        let way = Self::way_past(Place::new(
            place.right - listener.right,
            place.ahead - listener.ahead,
        ));
        // The place of the path that is nearest to the middle, and how far along the path the source is from this place.
        let (right, ahead) = (f64::from(place.right), f64::from(place.ahead));
        let (to_right, to_ahead) = (f64::from(way.0), f64::from(way.1));
        let along = right * to_right + ahead * to_ahead;
        Self {
            nearest: Place::new(
                (right - along * to_right) as f32,
                (ahead - along * to_ahead) as f32,
            ),
            way,
            along: along as f32,
            onwards: true,
        }
    }

    /// Returns the direction in which a source goes forward when it passes a listener that sees the source at the place `seen`.
    fn way_past(seen: Place) -> (f32, f32) {
        let Place { right, ahead } = seen;
        // As for a place that is brought within reach: compute the direction first, then the length.
        let largest = right.abs().max(ahead.abs());
        if largest == 0.0 || !seen.is_one() {
            return (1.0, 0.0);
        }
        let (right, ahead) = (right / largest, ahead / largest);
        let length = right.hypot(ahead);
        (ahead / length, -right / length)
    }

    /// Returns the direction in which the source goes forward.
    /// The direction is a step of length one, given as an amount to the right of the plan and an amount toward its top.
    pub fn way(&self) -> (f32, f32) {
        self.way
    }

    /// Returns how far the path goes on each side of `nearest`, on a plan that reaches `reach`.
    /// The path goes to the edge of the plan.
    pub fn half(&self, reach: f32) -> f32 {
        // (A reach that is not a valid reach reaches nowhere.)
        let (reach, off) = (
            f64::from(reach.max(0.0)),
            f64::from(self.nearest.distance()),
        );
        // (For a place that is off the plan, the result is not a number.
        // The path then goes nowhere.)
        let half = (reach * reach - off * off).sqrt() as f32;
        if half.is_finite() { half } else { 0.0 }
    }

    /// Returns the place at this distance from `nearest` along the path.
    fn at(&self, along: f32) -> Place {
        let (right, ahead) = self.way();
        Place::new(
            self.nearest.right + along * right,
            self.nearest.ahead + along * ahead,
        )
    }

    /// Returns the place of the source, on a plan that reaches `reach`.
    pub fn place(&self, reach: f32) -> Place {
        let half = self.half(reach);
        self.at(self.along.clamp(-half, half))
    }

    /// Returns the place where the source starts and the place where the source turns back, on a plan that reaches `reach`.
    pub fn ends(&self, reach: f32) -> (Place, Place) {
        let half = self.half(reach);
        (self.at(-half), self.at(half))
    }

    /// Returns how the source moves at the moment, at `speed`, on a plan that reaches `reach`.
    /// The result is the movement to the right and the movement ahead, per second.
    /// The source does not move at all when there is nowhere to go, which is the case at the edge of the plan.
    pub fn velocity(&self, speed: f32, reach: f32) -> (f32, f32) {
        if self.half(reach) <= 0.0 || !speed.is_finite() {
            return (0.0, 0.0);
        }
        let speed = if self.onwards { speed } else { -speed };
        let (right, ahead) = self.way();
        (speed * right, speed * ahead)
    }

    /// Moves the source forward for `seconds` at `speed`, on a plan that reaches `reach`.
    /// The source turns back at each end, every time it reaches an end.
    pub fn advance(&mut self, speed: f32, seconds: f32, reach: f32) {
        let half = self.half(reach);
        let travelled = speed * seconds;
        if half <= 0.0 {
            self.along = 0.0;
            return;
        }
        if !travelled.is_finite() || travelled <= 0.0 {
            return;
        }
        // Going to the other end and back is one round.
        // One round is four halves long: two halves forward from the first end, and two halves back.
        let along = f64::from(self.along.clamp(-half, half));
        let half = f64::from(half);
        let round = if self.onwards {
            along + half
        } else {
            3.0 * half - along
        };
        let round = (round + f64::from(travelled)) % (4.0 * half);
        self.onwards = round < 2.0 * half;
        self.along = if self.onwards {
            round - half
        } else {
            3.0 * half - round
        } as f32;
    }
}

/// Returns, in words, how much higher or lower a thing is heard when it is heard `times` as high.
/// The result is a number of semitones.
/// The result is nothing when the thing is heard as it is, or very nearly as it is.
pub fn shift_written(times: f32) -> Option<String> {
    let semitones = 12.0 * times.log2();
    if !semitones.is_finite() || semitones.abs() < 0.05 {
        return None;
    }
    let count = semitones.abs();
    Some(if semitones > 0.0 {
        say!("{count:.1} semitones higher", count)
    } else {
        say!("{count:.1} semitones lower", count)
    })
}

/// The free space around the plan, inside the box where the plan is drawn.
/// This space is for the things that are drawn at the edge of the plan.
const MARGIN: f64 = 12.0;

/// The plan as it is drawn.
/// The plan is a disc with the listener at its centre.
/// A thing that is `reach` away is at the edge of the disc.
/// The direction ahead is at the top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    pub reach: f32,
    pub centre: (f64, f64),
    pub radius: f64,
}

impl Plan {
    /// Makes the plan in a box with this width and this height.
    /// The disc is as large as the box allows, and it is in the middle of the box.
    pub fn in_box(reach: f32, width: f64, height: f64) -> Self {
        Self {
            reach,
            centre: (width / 2.0, height / 2.0),
            radius: (width.min(height) / 2.0 - MARGIN).max(1.0),
        }
    }

    /// Returns the point of the plan where a place is.
    /// The point is counted from the top left of the box, as is usual for drawing.
    pub fn point(&self, place: Place) -> (f64, f64) {
        let scale = self.radius / f64::from(self.reach);
        (
            self.centre.0 + f64::from(place.right) * scale,
            self.centre.1 - f64::from(place.ahead) * scale,
        )
    }

    /// Returns the place that a point of the box stands for.
    /// For a point that is off the plan, the result is the nearest place on the plan.
    pub fn place(&self, x: f64, y: f64) -> Place {
        let scale = f64::from(self.reach) / self.radius;
        Place::new(
            ((x - self.centre.0) * scale) as f32,
            ((self.centre.1 - y) * scale) as f32,
        )
        .within(self.reach)
    }

    /// Returns the distance that one step of the keys moves the source.
    /// This distance is one twentieth of the distance to the edge.
    pub fn step(&self) -> f32 {
        self.reach / 20.0
    }
}

/// Returns the distances at which to draw a ring, on a plan with this reach.
/// The distances are round numbers, and there are three to five of them.
pub fn rings(reach: f32) -> Vec<f32> {
    if !reach.is_finite() || reach <= 0.0 {
        return Vec::new();
    }
    // Take the first number of 1, 2, 5, 10, 20... that is one fifth of the reach.
    let fifth = reach / 5.0;
    let ten = 10f32.powf(fifth.log10().floor());
    let apart = [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|times| times * ten)
        .find(|apart| *apart >= fifth * 0.999)
        .unwrap_or(fifth);
    (1..=5)
        .map(|ring| ring as f32 * apart)
        .take_while(|at| *at <= reach * 1.001)
        .collect()
}

/// The plan is never shown from nearer than this part of the distance that the bank reaches.
const NEAREST_PART: f32 = 0.001;

/// Returns the round distances around `shown`: the numbers 1, 2, 5, 10, 20... times a power of ten, from below `shown` to above it.
fn round_around(shown: f32) -> [f32; 6] {
    let ten = 10f32.powf(shown.log10().floor());
    [0.5, 1.0, 2.0, 5.0, 10.0, 20.0].map(|times| times * ten)
}

/// Returns the distance up to which the plan is shown after one step nearer.
///
/// `shown` is the distance up to which the plan is shown now, and `reach` is the distance that the bank reaches.
/// The result is the next round distance below `shown`: 1, 2, 5, 10, 20 and so on.
/// The result is `shown` itself when the plan cannot be shown from nearer, which is the case at one thousandth of `reach`.
pub fn nearer(shown: f32, reach: f32) -> f32 {
    if !(shown.is_finite() && shown > 0.0 && reach.is_finite()) {
        return shown;
    }
    round_around(shown)
        .into_iter()
        .rev()
        .find(|round| *round < shown * 0.999)
        .filter(|round| *round >= reach * NEAREST_PART * 0.999)
        .unwrap_or(shown)
}

/// Returns the distance up to which the plan is shown after one step further away.
///
/// The result is the next round distance above `shown`, and it is never more than `reach`.
/// The result is `reach` when the plan is shown in full.
pub fn wider(shown: f32, reach: f32) -> f32 {
    if !(shown.is_finite() && shown > 0.0 && reach.is_finite()) {
        return reach;
    }
    round_around(shown)
        .into_iter()
        .find(|round| *round > shown * 1.001)
        .filter(|round| *round < reach * 0.999)
        .unwrap_or(reach)
}

/// Returns the distance `shown` as a distance up to which a plan of a bank that reaches `reach` can be shown.
/// The result is nothing when `shown` is not a distance, or when it shows the plan in full.
pub fn shown_within(shown: f32, reach: f32) -> Option<f32> {
    if !(shown.is_finite() && shown > 0.0) || shown >= reach {
        return None;
    }
    Some(shown.max(reach * NEAREST_PART))
}

/// Returns the distances from the listener at which to draw a ring, on a plan that is shown up to `shown` from its middle.
/// `off` is the distance of the listener from the middle of the plan.
/// The rings are as far apart as the rings of [`rings`].
/// The result holds every ring that crosses what the plan shows: a listener that is not in the middle is further than `shown` from one edge, and a listener that is off what the plan shows has only far rings on it.
pub fn rings_around(shown: f32, off: f32) -> Vec<f32> {
    let Some(apart) = rings(shown).first().copied() else {
        return Vec::new();
    };
    if !off.is_finite() || off < 0.0 {
        return Vec::new();
    }
    let first = ((off - shown) / apart).ceil().max(1.0);
    let last = ((off + shown) / apart * 1.001).floor();
    // (A listener cannot be so far that the rings have such numbers, so this is not a plan.)
    if last > 1e7 {
        return Vec::new();
    }
    (first as u32..=last as u32)
        .map(|ring| ring as f32 * apart)
        .collect()
}

/// Returns a direction in degrees as the same direction from -180 to 180, where -180 itself becomes 180.
/// A value that is not a number gives 0, which is the top of the plan.
pub fn turned(degrees: f32) -> f32 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let degrees = degrees % 360.0;
    if degrees > 180.0 {
        degrees - 360.0
    } else if degrees <= -180.0 {
        degrees + 360.0
    } else {
        degrees
    }
}

/// Returns a distance as it is written on a ring, with no more decimals than the distance has.
pub fn written(distance: f32) -> String {
    decimal(if distance >= 100.0 || distance.fract() == 0.0 {
        format!("{distance:.0}")
    } else if distance >= 1.0 {
        format!("{distance:.1}")
    } else {
        format!("{distance}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= 1e-4 * b.abs().max(1.0)
    }

    #[test]
    fn a_place_is_so_far_from_the_listener_and_that_way() {
        assert_eq!(Place::MIDDLE, Place::default());
        assert_eq!(Place::MIDDLE.distance(), 0.0);
        assert_eq!(Place::new(3.0, 4.0).distance(), 5.0);
        assert_eq!(Place::new(-3.0, -4.0).distance(), 5.0);
        for (place, bearing) in [
            (Place::new(0.0, 1.0), 0.0),
            (Place::new(1.0, 1.0), 45.0),
            (Place::new(1.0, 0.0), 90.0),
            (Place::new(1.0, -1.0), 135.0),
            (Place::new(0.0, -1.0), 180.0),
            (Place::new(-1.0, 0.0), -90.0),
            (Place::new(-1.0, 1.0), -45.0),
        ] {
            assert!(near(place.bearing(), bearing), "{place:?}");
        }
        assert!(Place::new(1.0, -2.0).is_one());
        for never in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(!Place::new(never, 0.0).is_one());
            assert!(!Place::new(0.0, never).is_one());
        }
    }

    #[test]
    fn a_place_is_said_in_words() {
        assert_eq!(Place::MIDDLE.written(), "at the place of the listener");
        assert_eq!(
            Place::new(0.01, -0.02).written(),
            "at the place of the listener"
        );
        assert_eq!(
            Place::new(0.0, 12.34).written(),
            "at a distance of 12.3, directly in front"
        );
        assert_eq!(
            Place::new(0.0, -60.0).written(),
            "at a distance of 60.0, directly behind"
        );
        assert_eq!(
            Place::new(5.0, 0.0).written(),
            "at a distance of 5.0, 90\u{b0} to the right"
        );
        assert_eq!(
            Place::new(-5.0, 0.0).written(),
            "at a distance of 5.0, 90\u{b0} to the left"
        );
        assert_eq!(
            Place::new(1.0, 1.0).written(),
            "at a distance of 1.4, 45\u{b0} to the right"
        );
        assert_eq!(
            Place::new(-1.0, -1.0).written(),
            "at a distance of 1.4, 135\u{b0} to the left"
        );
        assert_eq!(
            Place::new(-1.0, -50.0).written(),
            "at a distance of 50.0, 179\u{b0} to the left"
        );
        // A place that is almost straight ahead is not written as ahead.
        assert_eq!(
            Place::new(1.0, 50.0).written(),
            "at a distance of 50.0, 1\u{b0} to the right"
        );
    }

    #[test]
    fn a_place_too_far_is_brought_in_the_same_way() {
        let place = Place::new(3.0, 4.0);
        assert_eq!(place.within(5.0), place);
        assert_eq!(place.within(100.0), place);
        let brought = place.within(2.5);
        assert!(near(brought.right, 1.5) && near(brought.ahead, 2.0));
        let brought = Place::new(0.0, -80.0).within(60.0);
        assert_eq!(brought, Place::new(0.0, -60.0));
        assert_eq!(Place::MIDDLE.within(0.0), Place::MIDDLE);
        // The place of the listener is in no direction from the listener, so there is no direction along which to bring it within reach.
        assert_eq!(Place::MIDDLE.within(-1.0), Place::MIDDLE);
        // However far the place is, it is still in some direction.
        let brought = Place::new(-3e38, 3e38).within(10.0);
        assert!(near(brought.distance(), 10.0), "{brought:?}");
        assert!(near(brought.bearing(), -45.0), "{brought:?}");
    }

    fn close(a: Place, b: Place) -> bool {
        (a.right - b.right).abs() <= 1e-3 && (a.ahead - b.ahead).abs() <= 1e-3
    }

    #[test]
    fn a_source_passes_the_listener_at_right_angles_from_edge_to_edge() {
        // When the path is ahead of the listener, the source goes from the left of the listener to the right of the listener.
        let pass = Pass::through(Place::new(0.0, 30.0));
        assert_eq!((pass.along, pass.onwards), (0.0, true));
        assert_eq!(pass.way(), (1.0, 0.0));
        assert!(near(pass.half(50.0), 40.0));
        assert_eq!(pass.place(50.0), Place::new(0.0, 30.0));
        let (from, to) = pass.ends(50.0);
        assert!(close(from, Place::new(-40.0, 30.0)), "{from:?}");
        assert!(close(to, Place::new(40.0, 30.0)), "{to:?}");
        assert_eq!(pass.velocity(20.0, 50.0), (20.0, 0.0));
        // When the path is to the right of the listener, the source goes from ahead of the listener to behind the listener.
        // When the path is behind the listener, the source goes from the right of the listener to the left of the listener.
        // When the path is to the left of the listener, the source goes from behind the listener to ahead of the listener.
        // So the source goes around the listener in the direction of the hands of a clock.
        for (nearest, way) in [
            (Place::new(30.0, 0.0), (0.0, -1.0)),
            (Place::new(0.0, -30.0), (-1.0, 0.0)),
            (Place::new(-30.0, 0.0), (0.0, 1.0)),
            (Place::new(3.0, 4.0), (0.8, -0.6)),
            (Place::new(3e30, 4e30), (0.8, -0.6)),
            (Place::new(3e38, -3e38), (-0.70710677, -0.70710677)),
            (Place::new(3e-30, 4e-30), (0.8, -0.6)),
        ] {
            let found = Pass::through(nearest).way();
            assert!(
                near(found.0, way.0) && near(found.1, way.1),
                "{nearest:?}: {found:?}"
            );
        }
        // When the path goes through the listener itself, the source goes from left to right.
        // This is the direction that is used when no direction can be found.
        let through = Pass::through(Place::MIDDLE);
        assert_eq!(through.way(), (1.0, 0.0));
        assert_eq!(through.half(50.0), 50.0);
        assert_eq!(
            through.ends(50.0),
            (Place::new(-50.0, 0.0), Place::new(50.0, 0.0))
        );
        assert_eq!(Pass::through(Place::new(f32::NAN, 1.0)).way(), (1.0, 0.0));

        // At the edge of the plan or beyond it, there is nowhere to go, and the source does not move.
        for nearest in [Place::new(0.0, 50.0), Place::new(0.0, 80.0)] {
            let mut stuck = Pass::through(nearest);
            assert_eq!(stuck.half(50.0), 0.0);
            assert_eq!(stuck.velocity(20.0, 50.0), (0.0, 0.0));
            stuck.along = 3.0;
            stuck.advance(20.0, 1.0, 50.0);
            assert_eq!(stuck.along, 0.0);
            assert_eq!(stuck.place(50.0), nearest);
            assert_eq!(stuck.ends(50.0), (nearest, nearest));
        }
        for reach in [0.0, -1.0, f32::NAN] {
            assert_eq!(through.half(reach), 0.0, "{reach}");
        }
        assert!(Pass::through(Place::new(0.0, 3e30)).half(4e30) > 2e30);
    }

    #[test]
    fn a_source_that_passes_turns_back_at_each_end() {
        let mut pass = Pass::through(Place::new(0.0, 30.0));
        // The source goes forward at its speed, for the time that is given.
        pass.advance(20.0, 0.5, 50.0);
        assert!(near(pass.along, 10.0) && pass.onwards, "{pass:?}");
        assert!(close(pass.place(50.0), Place::new(10.0, 30.0)));
        pass.advance(20.0, 1.0, 50.0);
        assert!(near(pass.along, 30.0) && pass.onwards, "{pass:?}");
        // The source goes to the end, which is at forty along the path, and comes back.
        pass.advance(20.0, 1.0, 50.0);
        assert!(near(pass.along, 30.0) && !pass.onwards, "{pass:?}");
        assert_eq!(pass.velocity(20.0, 50.0), (-20.0, 0.0));
        pass.advance(20.0, 3.0, 50.0);
        assert!(near(pass.along, -30.0) && !pass.onwards, "{pass:?}");
        assert!(close(pass.place(50.0), Place::new(-30.0, 30.0)));
        // The source goes to the other end, and then goes forward again.
        pass.advance(20.0, 1.0, 50.0);
        assert!(near(pass.along, -30.0) && pass.onwards, "{pass:?}");
        assert_eq!(pass.velocity(20.0, 50.0), (20.0, 0.0));
        // One round, to the other end and back, is one hundred and sixty long.
        // After any number of rounds, the source is at the same place as before, and it goes in the same direction as before.
        pass.advance(20.0, 8.0, 50.0);
        assert!((pass.along + 30.0).abs() < 1e-3 && pass.onwards, "{pass:?}");
        pass.advance(160.0, 1000.0, 50.0);
        assert!((pass.along + 30.0).abs() < 0.1 && pass.onwards, "{pass:?}");
        pass.advance(20.0, 4.0 + 1.0, 50.0);
        assert!(near(pass.along, 10.0) && !pass.onwards, "{pass:?}");

        // With no time, with no speed, or with values that are not a valid time or a valid speed, the source stays where it is.
        let before = pass;
        for (speed, seconds) in [
            (20.0, 0.0),
            (0.0, 1.0),
            (20.0, -1.0),
            (-20.0, 1.0),
            (f32::NAN, 1.0),
            (20.0, f32::NAN),
            (f32::INFINITY, 1.0),
        ] {
            pass.advance(speed, seconds, 50.0);
            assert_eq!(pass, before, "{speed} {seconds}");
        }
        assert_eq!(pass.velocity(f32::NAN, 50.0), (0.0, 0.0));
        // On a plan that reaches less far than the source has gone, the source is at the end of the part of its path that is left.
        let mut far = Pass::through(Place::new(0.0, 30.0));
        far.along = 39.0;
        assert!(close(far.place(34.0), Place::new(16.0, 30.0)));
        far.advance(1.0, 1.0, 34.0);
        assert!(near(far.along, 15.0) && !far.onwards, "{far:?}");
    }

    #[test]
    fn what_is_heard_higher_or_lower_is_said_in_semitones() {
        assert_eq!(shift_written(1.0), None);
        assert_eq!(shift_written(1.002), None);
        assert_eq!(shift_written(0.998), None);
        assert_eq!(shift_written(2.0).as_deref(), Some("12.0 semitones higher"));
        assert_eq!(shift_written(0.5).as_deref(), Some("12.0 semitones lower"));
        assert_eq!(
            shift_written(1.0 / (1.0 - 30.0 / 343.0)).as_deref(),
            Some("1.6 semitones higher")
        );
        assert_eq!(
            shift_written(1.0 / (1.0 + 30.0 / 343.0)).as_deref(),
            Some("1.5 semitones lower")
        );
        assert_eq!(
            shift_written(1.003).as_deref(),
            Some("0.1 semitones higher")
        );
        for never in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(shift_written(never), None, "{never}");
        }
    }

    #[test]
    fn a_place_is_seen_from_where_the_listener_is_and_as_the_listener_faces() {
        let place = Place::new(3.0, 4.0);
        // A listener in the middle that faces the top sees the place as the plan says it.
        assert_eq!(place.seen_from(Place::MIDDLE, 0.0), place);
        // A listener that is somewhere else sees the place from there.
        assert_eq!(
            place.seen_from(Place::new(1.0, 1.0), 0.0),
            Place::new(2.0, 3.0)
        );
        assert_eq!(place.seen_from(place, 0.0), Place::MIDDLE);
        // A listener that faces the right of the plan has the top of the plan on its left.
        let seen = place.seen_from(Place::MIDDLE, 90.0);
        assert!(close(seen, Place::new(-4.0, 3.0)), "{seen:?}");
        // A listener that faces the bottom has everything the other way round.
        let seen = place.seen_from(Place::MIDDLE, 180.0);
        assert!(close(seen, Place::new(-3.0, -4.0)), "{seen:?}");
        let seen = place.seen_from(Place::MIDDLE, -90.0);
        assert!(close(seen, Place::new(4.0, -3.0)), "{seen:?}");
        // Both at the same time: the listener is below the place and looks at it, so the place is directly ahead.
        let seen = Place::new(5.0, 9.0).seen_from(Place::new(5.0, 2.0), 0.0);
        assert_eq!(seen, Place::new(0.0, 7.0));
        let seen = Place::new(9.0, 2.0).seen_from(Place::new(5.0, 2.0), 90.0);
        assert!(close(seen, Place::new(0.0, 4.0)), "{seen:?}");
        // The distance does not depend on the direction that the listener faces.
        let seen = place.seen_from(Place::new(-2.0, 1.0), 37.0);
        assert!(near(seen.distance(), 34f32.sqrt()), "{seen:?}");

        // The direction to face, to look at a place.
        let listener = Place::new(5.0, 2.0);
        assert_eq!(listener.facing_to(Place::new(5.0, 9.0)), Some(0.0));
        assert_eq!(listener.facing_to(Place::new(9.0, 2.0)), Some(90.0));
        assert_eq!(listener.facing_to(Place::new(1.0, 2.0)), Some(-90.0));
        assert_eq!(listener.facing_to(Place::new(5.0, -3.0)), Some(180.0));
        assert_eq!(listener.facing_to(Place::new(6.0, 3.0)), Some(45.0));
        assert_eq!(listener.facing_to(listener), None);
        assert_eq!(listener.facing_to(Place::new(f32::NAN, 0.0)), None);
        // A place that the listener looks at is directly ahead of the listener.
        let to = Place::new(-7.0, 11.0);
        let seen = to.seen_from(listener, listener.facing_to(to).unwrap());
        assert!(seen.right.abs() < 1e-3 && seen.ahead > 0.0, "{seen:?}");

        // A direction is kept from -180 to 180.
        for (given, kept) in [
            (0.0, 0.0),
            (90.0, 90.0),
            (180.0, 180.0),
            (-180.0, 180.0),
            (190.0, -170.0),
            (-190.0, 170.0),
            (360.0, 0.0),
            (725.0, 5.0),
            (-725.0, -5.0),
            (f32::NAN, 0.0),
            (f32::INFINITY, 0.0),
        ] {
            assert_eq!(turned(given), kept, "{given}");
        }
    }

    #[test]
    fn a_source_passes_a_listener_that_is_not_in_the_middle() {
        // The listener is on the right of the plan, and the source is above it.
        // The source goes to the right of the plan, at a right angle to the line between the two.
        let listener = Place::new(20.0, 0.0);
        let pass = Pass::past(listener, Place::new(20.0, 30.0));
        assert_eq!(pass.way(), (1.0, 0.0));
        // The path goes as far as the edge of the plan on both sides, and the source is on the path where it was put.
        assert_eq!(pass.nearest, Place::new(0.0, 30.0));
        assert_eq!((pass.along, pass.onwards), (20.0, true));
        assert_eq!(pass.place(50.0), Place::new(20.0, 30.0));
        let (from, to) = pass.ends(50.0);
        assert!(close(from, Place::new(-40.0, 30.0)), "{from:?}");
        assert!(close(to, Place::new(40.0, 30.0)), "{to:?}");
        // The source is to the left of the listener, as the plan shows the two: it goes up, around the listener in the direction of the hands of a clock.
        let pass = Pass::past(listener, Place::new(-10.0, 0.0));
        assert_eq!(pass.way(), (0.0, 1.0));
        assert_eq!(pass.nearest, Place::new(-10.0, 0.0));
        assert_eq!(pass.along, 0.0);
        // A path in any direction still goes through the place where the source was put.
        let put = Place::new(-12.0, 7.0);
        let mut pass = Pass::past(Place::new(9.0, -4.0), put);
        assert!(close(pass.place(50.0), put), "{:?}", pass.place(50.0));
        let (right, ahead) = pass.way();
        assert!(near(
            right * (put.right - 9.0) + ahead * (put.ahead + 4.0),
            0.0
        ));
        // The place that is called the nearest is the nearest to the middle: the line from the middle to it is at a right angle to the path.
        assert!(near(
            right * pass.nearest.right + ahead * pass.nearest.ahead,
            0.0
        ));
        let (from, to) = pass.ends(50.0);
        assert!(near(from.distance(), 50.0) && near(to.distance(), 50.0));
        // The source moves along this path as along any path.
        pass.advance(10.0, 1.0, 50.0);
        let now = pass.place(50.0);
        assert!(near(
            Place::new(now.right - put.right, now.ahead - put.ahead).distance(),
            10.0
        ));
        // With the source at the place of the listener, the source goes from the left of the plan to the right of the plan.
        let pass = Pass::past(listener, listener);
        assert_eq!(pass.way(), (1.0, 0.0));
        assert_eq!(pass.place(50.0), listener);
        // A listener in the middle gives the same path as before.
        let put = Place::new(3.0, 4.0);
        assert_eq!(Pass::past(Place::MIDDLE, put), Pass::through(put));
    }

    #[test]
    fn the_rings_are_around_the_listener_and_cover_what_the_plan_shows() {
        // With the listener in the middle, the rings are the rings of the plan.
        assert_eq!(rings_around(60.0, 0.0), rings(60.0));
        assert_eq!(rings_around(2000.0, 0.0), rings(2000.0));
        assert_eq!(rings_around(0.5, 0.0), rings(0.5));
        // A listener at the edge is twice as far from the other edge, so there are more rings, as far apart as before.
        assert_eq!(
            rings_around(60.0, 60.0),
            [20.0, 40.0, 60.0, 80.0, 100.0, 120.0]
        );
        assert_eq!(
            rings_around(50.0, 25.0),
            [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0]
        );
        // A listener that is off what the plan shows has only its far rings on the plan.
        assert_eq!(
            rings_around(100.0, 950.0),
            [
                860.0, 880.0, 900.0, 920.0, 940.0, 960.0, 980.0, 1000.0, 1020.0, 1040.0
            ]
        );
        assert_eq!(
            rings_around(10.0, 100.0),
            [
                90.0, 92.0, 94.0, 96.0, 98.0, 100.0, 102.0, 104.0, 106.0, 108.0, 110.0
            ]
        );
        // A value that is not a distance gives no ring.
        for never in [f32::NAN, 0.0, -5.0, f32::INFINITY] {
            assert!(rings_around(never, 60.0).is_empty(), "{never}");
        }
        for never in [f32::NAN, -5.0, f32::INFINITY, 1e30] {
            assert!(rings_around(60.0, never).is_empty(), "{never}");
        }
    }

    #[test]
    fn the_plan_is_shown_from_nearer_and_from_further_in_round_steps() {
        // From the whole plan of a bank that reaches 2000, down to one thousandth of that.
        let mut shown = 2000.0;
        let mut steps = Vec::new();
        loop {
            let next = nearer(shown, 2000.0);
            if next == shown {
                break;
            }
            steps.push(next);
            shown = next;
        }
        assert_eq!(
            steps,
            [1000.0, 500.0, 200.0, 100.0, 50.0, 20.0, 10.0, 5.0, 2.0]
        );
        // And back: the same distances, and then the whole plan, and no more than that.
        let mut back = Vec::new();
        while shown < 2000.0 {
            shown = wider(shown, 2000.0);
            back.push(shown);
        }
        assert_eq!(
            back,
            [5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0]
        );
        assert_eq!(wider(2000.0, 2000.0), 2000.0);

        // A reach that is not a round number: the steps are round, and the last step out is the reach itself.
        assert_eq!(nearer(60.0, 60.0), 50.0);
        assert_eq!(nearer(50.0, 60.0), 20.0);
        assert_eq!(wider(20.0, 60.0), 50.0);
        assert_eq!(wider(50.0, 60.0), 60.0);
        // A distance that is not round goes to the next round distance.
        assert_eq!(nearer(33.0, 60.0), 20.0);
        assert_eq!(wider(33.0, 60.0), 50.0);
        // Small distances are round too.
        assert_eq!(nearer(1.0, 60.0), 0.5);
        assert!((nearer(0.1, 60.0) - 0.1).abs() < 1e-6);
        assert!((nearer(0.2, 60.0) - 0.1).abs() < 1e-6);
        // A value that is not a distance changes nothing.
        for never in [f32::NAN, 0.0, -5.0, f32::INFINITY] {
            assert!(nearer(never, 60.0) == never || never.is_nan());
            assert_eq!(wider(never, 60.0), 60.0);
        }

        assert_eq!(shown_within(20.0, 60.0), Some(20.0));
        assert_eq!(shown_within(60.0, 60.0), None);
        assert_eq!(shown_within(90.0, 60.0), None);
        assert_eq!(shown_within(0.001, 60.0), Some(60.0 * 0.001));
        for never in [f32::NAN, 0.0, -5.0, f32::INFINITY] {
            assert_eq!(shown_within(never, 60.0), None);
        }
    }

    #[test]
    fn a_plan_puts_the_listener_in_the_middle_and_ahead_at_the_top() {
        let plan = Plan::in_box(60.0, 300.0, 224.0);
        assert_eq!(plan.centre, (150.0, 112.0));
        // The disc is as large as the box allows, minus the margin.
        assert_eq!(plan.radius, 100.0);
        assert_eq!(plan.point(Place::MIDDLE), (150.0, 112.0));
        assert_eq!(plan.point(Place::new(0.0, 60.0)), (150.0, 12.0));
        assert_eq!(plan.point(Place::new(0.0, -30.0)), (150.0, 162.0));
        assert_eq!(plan.point(Place::new(60.0, 0.0)), (250.0, 112.0));
        assert_eq!(plan.point(Place::new(-30.0, 0.0)), (100.0, 112.0));

        // And the reverse conversion.
        assert_eq!(plan.place(150.0, 112.0), Place::MIDDLE);
        assert_eq!(plan.place(250.0, 112.0), Place::new(60.0, 0.0));
        assert_eq!(plan.place(150.0, 62.0), Place::new(0.0, 30.0));
        assert_eq!(plan.place(100.0, 162.0), Place::new(-30.0, -30.0));
        for place in [Place::new(12.5, -7.25), Place::new(-41.0, 3.0)] {
            let (x, y) = plan.point(place);
            let back = plan.place(x, y);
            assert!(near(back.right, place.right) && near(back.ahead, place.ahead));
        }
        // A point that is off the plan gives the nearest place on the plan.
        let off = plan.place(150.0, -500.0);
        assert!(near(off.ahead, 60.0) && off.right == 0.0, "{off:?}");
        let off = plan.place(450.0, 412.0);
        assert!(near(off.distance(), 60.0), "{off:?}");
        assert!(near(off.bearing(), 135.0), "{off:?}");

        assert_eq!(plan.step(), 3.0);
        // In a box that is too small for the margin, there is still a plan.
        assert_eq!(Plan::in_box(60.0, 10.0, 400.0).radius, 1.0);
        assert_eq!(Plan::in_box(60.0, 0.0, 0.0).radius, 1.0);
    }

    #[test]
    fn rings_are_at_round_distances() {
        assert_eq!(rings(60.0), [20.0, 40.0, 60.0]);
        assert_eq!(rings(100.0), [20.0, 40.0, 60.0, 80.0, 100.0]);
        assert_eq!(rings(2000.0), [500.0, 1000.0, 1500.0, 2000.0]);
        assert_eq!(rings(7.0), [2.0, 4.0, 6.0]);
        assert_eq!(rings(20_000.0), [5000.0, 10_000.0, 15_000.0, 20_000.0]);
        let small = rings(1.0);
        assert_eq!(small.len(), 5);
        assert!(near(small[0], 0.2) && near(small[4], 1.0), "{small:?}");
        let small = rings(0.03);
        assert_eq!(small.len(), 3);
        assert!(near(small[0], 0.01) && near(small[2], 0.03), "{small:?}");
        // There are never zero rings and never many rings, for every possible reach.
        for reach in [1e-6, 0.37, 1.5, 9.99, 10.0, 49.0, 123.0, 99_999.0, 3e30] {
            let rings = rings(reach);
            assert!((2..=5).contains(&rings.len()), "{reach}: {rings:?}");
            assert!(rings.iter().all(|at| *at > 0.0 && *at <= reach * 1.001));
        }
        for never in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            assert_eq!(rings(never), [0.0; 0]);
        }

        assert_eq!(written(20.0), "20");
        assert_eq!(written(2000.0), "2000");
        assert_eq!(written(2.5), "2.5");
        assert_eq!(written(0.2), "0.2");
        assert_eq!(written(0.01), "0.01");
        assert_eq!(written(150.4), "150");
    }
}
