// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module finds what a running game has at another value than the description of a bank.
//! The studio changes a game while the game plays: the gain of a bus, and what an effect is set to.
//! When a value sounds right in the game, this module gives the change that writes this value into the description.
//! So what was tuned in the game is kept in the bank.
//!
//! A bus of the game is compared with the bus of the description that has the same name.
//! An effect of the game is compared with the effect at the same place on that bus, when it is of the same kind.
//! A value that a parameter of the bank controls is left out: the game changes it all the time, and the description says a curve for it, not one value.
//! The values of the parameters are left out too, because they come from the game and no description holds them.
//! This module holds names and numbers only.
//! The window shows the list.

use arioso::{Bank, BankTarget, Description, Effect, EffectKind, Setting};

use crate::forms::{Change, Edit, Hop};
use crate::language::decimal;
use crate::say;
use crate::watch::{self, Game};

/// The number of decimals that the gain of a bus is compared with, and written with.
const GAIN_DECIMALS: u32 = 3;

/// One thing that the game has at another value than the description.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// What the thing is, in words.
    pub what: String,
    /// The value that the game has, and the value that the description says, each as it is written.
    pub game: String,
    pub described: String,
    /// The change that writes the value of the game into the description.
    pub change: Change,
}

impl Difference {
    /// Returns the difference in one sentence.
    pub fn said(&self) -> String {
        say!(
            "{what}: {game} in the game, {described} in the description",
            what = self.what,
            game = self.game,
            described = self.described
        )
    }
}

/// Returns `value` with no more than `decimals` decimals.
fn rounded(value: f32, decimals: u32) -> f32 {
    let scale = 10f64.powi(decimals as i32);
    ((f64::from(value) * scale).round() / scale) as f32
}

/// Returns `value` as it is shown: with no more than `decimals` decimals, and without the zeros at the end.
fn written(value: f32, decimals: u32) -> String {
    let decimals = decimals as usize;
    let text = format!("{value:.decimals$}");
    let text = match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.'),
        false => text.as_str(),
    };
    match text {
        "-0" => "0".to_owned(),
        text => decimal(text.to_owned()),
    }
}

/// A setting of an effect of a bank: the setting, the name of its field in a description, and its value.
type Field = (Setting, &'static str, f32);

/// Returns the kind of an effect of a bank, and each of its settings that a game says.
fn described(effect: &Effect) -> Option<(EffectKind, Vec<Field>)> {
    Some(match effect {
        Effect::Filter(filter) => (
            EffectKind::Filter,
            vec![
                (Setting::FilterFrequency, "frequency", filter.frequency),
                (Setting::FilterQ, "q", filter.q),
                (Setting::FilterGainDb, "gain_db", filter.gain_db),
            ],
        ),
        Effect::Delay(delay) => (
            EffectKind::Delay,
            vec![
                (Setting::DelayTime, "time", delay.time),
                (Setting::DelayFeedback, "feedback", delay.feedback),
                (Setting::DelayDry, "dry", delay.dry),
                (Setting::DelayWet, "wet", delay.wet),
            ],
        ),
        Effect::Reverb(reverb) => (
            EffectKind::Reverb,
            vec![
                (Setting::ReverbDecay, "decay", reverb.decay),
                (Setting::ReverbDamping, "damping", reverb.damping),
                (Setting::ReverbDry, "dry", reverb.dry),
                (Setting::ReverbWet, "wet", reverb.wet),
            ],
        ),
        Effect::Compressor(compressor) => (
            EffectKind::Compressor,
            vec![
                (
                    Setting::CompressorThresholdDb,
                    "threshold_db",
                    compressor.threshold_db,
                ),
                (Setting::CompressorRatio, "ratio", compressor.ratio),
                (Setting::CompressorKneeDb, "knee_db", compressor.knee_db),
                (Setting::CompressorAttack, "attack", compressor.attack),
                (Setting::CompressorRelease, "release", compressor.release),
                (
                    Setting::CompressorMakeupDb,
                    "makeup_db",
                    compressor.makeup_db,
                ),
            ],
        ),
        Effect::Limiter(limiter) => (
            EffectKind::Limiter,
            vec![
                (Setting::LimiterCeilingDb, "ceiling_db", limiter.ceiling_db),
                (Setting::LimiterRelease, "release", limiter.release),
            ],
        ),
        // An effect that the engine got later.
        _ => return None,
    })
}

/// Returns what `game` has at another value than `bank`, in the order of the buses of the bank.
/// For each bus, the gain comes first, and then the settings of each effect, in order.
///
/// Two values are the same when they are written the same, with the decimals that the studio shows for this kind of value.
/// So a difference that nobody can see is not a difference.
pub fn differences(bank: &Bank, game: &Game) -> Vec<Difference> {
    // What a parameter of the bank controls.
    let controls = |target: &dyn Fn(&BankTarget) -> bool| {
        let mut targets = bank.bindings.iter().map(|binding| &binding.target);
        targets.any(target)
    };
    let mut found = Vec::new();
    for (place, bus) in bank.buses.iter().enumerate() {
        // The master of the game is not a bus of a bank, and no description says its gain.
        let playing = game.buses.iter().filter(|playing| playing.depth > 0);
        let Some(playing) = playing.into_iter().find(|playing| playing.name == bus.name) else {
            continue;
        };
        let to_bus = vec![Hop::Field("buses"), Hop::Index(place)];
        let driven =
            controls(&|target| matches!(target, BankTarget::BusGain(name) if *name == bus.name));
        let (theirs, ours) = (
            written(playing.gain, GAIN_DECIMALS),
            written(bus.gain, GAIN_DECIMALS),
        );
        if !driven && theirs != ours && playing.gain.is_finite() {
            let mut to = to_bus.clone();
            to.push(Hop::Field("gain"));
            let value = Description::number(rounded(playing.gain, GAIN_DECIMALS));
            found.push(Difference {
                what: say!("gain of {bus}", bus = bus.name),
                game: theirs,
                described: ours,
                change: Change::of(vec![Edit::Set(to, value)]),
            });
        }
        for (index, (effect, theirs)) in bus.effects.iter().zip(&playing.effects).enumerate() {
            let Some((kind, fields)) = described(effect) else {
                continue;
            };
            // The effect of the game at this place is another effect: the description is not the description of this game.
            if watch::effect_said(kind) != theirs.name {
                continue;
            }
            for (setting, field, ours) in fields {
                let said = theirs.settings.iter().find(|(said, _)| *said == setting);
                let Some(&(_, theirs)) = said.filter(|(_, value)| value.is_finite()) else {
                    continue;
                };
                let driven = controls(&|target| {
                    matches!(
                        target,
                        BankTarget::Effect { bus: name, index: at, setting: driven }
                            if *name == bus.name && usize::from(*at) == index && *driven == setting
                    )
                });
                let (label, _, decimals) = watch::setting_shown(setting);
                let (game, described) = (written(theirs, decimals), written(ours, decimals));
                if driven || game == described {
                    continue;
                }
                let mut to = to_bus.clone();
                to.extend([Hop::Field("effects"), Hop::Index(index), Hop::Field(field)]);
                let value = Description::number(rounded(theirs, decimals));
                found.push(Difference {
                    what: say!(
                        "{setting} of the {effect} of {bus} (effect {number})",
                        setting = label,
                        effect = watch::effect_said(kind),
                        bus = bus.name,
                        number = index + 1
                    ),
                    game,
                    described,
                    change: Change::of(vec![Edit::Set(to, value)]),
                });
            }
        }
    }
    found
}

/// Returns one change that writes into the description every value of the game that `differences` holds.
pub fn all(differences: &[Difference]) -> Change {
    let edits = differences.iter().flat_map(|one| one.change.edits.clone());
    Change::of(edits.collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::{Bus, Effect as Playing};
    use arioso::{AudioEngine, Profile};

    const TEXT: &str = r#"Bank(
    buses: [
        Bus(
            name: "world",
            gain: 0.8,
            effects: [Filter(kind: LowPass, frequency: 20000.0), Limiter(ceiling_db: -1.0)],
        ),
        Bus(name: "creatures", output: "world"),
        Bus(
            name: "room",
            effects: [
                Reverb(decay: 2.5, dry: 0.0, wet: 1.0),
                Delay(time: 0.25),
                Reverb(decay: 1.0, wet: 0.2),
            ],
        ),
    ],
    parameters: [Parameter(name: "depth")],
    bindings: [
        Binding(parameter: "depth", target: BusGain("creatures"), curve: [(0.0, 1.0), (1.0, 0.5)]),
        Binding(
            parameter: "depth",
            target: EffectSetting(bus: "room", effect: 0, setting: ReverbWet),
            curve: [(0.0, 1.0), (1.0, 0.5)],
        ),
    ],
)"#;

    fn bank(text: &str) -> Bank {
        Bank::from_description(text, |_| Ok(Vec::new())).unwrap()
    }

    /// A game that plays `bank`, as it says itself, with every setting of every effect at the value that the bank says.
    fn game(bank: &Bank) -> Game {
        let engine = AudioEngine::offline(48_000);
        engine.load_bank(bank).unwrap();
        engine.render(&mut [0.0; 256]);
        let profile: Profile = engine.profile();
        let mut game = Game::of(&profile);
        for described_bus in &bank.buses {
            let playing = game.buses.iter_mut();
            let playing = playing
                .into_iter()
                .find(|bus| bus.name == described_bus.name);
            let playing: &mut Bus = playing.unwrap();
            for (effect, playing) in described_bus.effects.iter().zip(&mut playing.effects) {
                let (_, fields) = described(effect).unwrap();
                playing.settings = fields
                    .iter()
                    .map(|(setting, _, value)| (*setting, *value))
                    .collect();
            }
        }
        game
    }

    fn bus<'a>(game: &'a mut Game, name: &str) -> &'a mut Bus {
        game.buses.iter_mut().find(|bus| bus.name == name).unwrap()
    }

    fn set(effect: &mut Playing, setting: Setting, value: f32) {
        let said = effect
            .settings
            .iter_mut()
            .find(|(said, _)| *said == setting);
        said.unwrap().1 = value;
    }

    #[test]
    fn a_game_that_plays_the_bank_as_it_is_described_differs_in_nothing() {
        let bank = bank(TEXT);
        let game = game(&bank);
        assert_eq!(game.buses.len(), 4);
        assert_eq!(differences(&bank, &game), []);
        assert_eq!(all(&[]).edits, []);
    }

    #[test]
    fn what_was_tuned_in_the_game_is_found_and_written_into_the_description() {
        let bank = bank(TEXT);
        let mut game = game(&bank);
        // The game was tuned: a gain, the frequency of a filter, the ceiling of a limiter, and two things of a reverb.
        bus(&mut game, "world").gain = 0.6504;
        set(
            &mut bus(&mut game, "world").effects[0],
            Setting::FilterFrequency,
            800.4,
        );
        set(
            &mut bus(&mut game, "world").effects[1],
            Setting::LimiterCeilingDb,
            -3.0,
        );
        set(
            &mut bus(&mut game, "room").effects[0],
            Setting::ReverbDecay,
            1.2,
        );
        set(
            &mut bus(&mut game, "room").effects[1],
            Setting::DelayFeedback,
            0.456,
        );
        // What a parameter of the bank controls is left out: the gain of creatures, and how wet the reverb is.
        bus(&mut game, "creatures").gain = 0.4;
        set(
            &mut bus(&mut game, "room").effects[0],
            Setting::ReverbWet,
            0.3,
        );
        // Only the first reverb of the room is under a parameter: the second reverb is tuned as any effect.
        set(
            &mut bus(&mut game, "room").effects[2],
            Setting::ReverbWet,
            0.7,
        );
        // The master is not a bus of the bank.
        game.buses[0].gain = 0.5;
        // A difference that is too small to be seen is not a difference.
        set(
            &mut bus(&mut game, "room").effects[0],
            Setting::ReverbDry,
            0.004,
        );
        set(
            &mut bus(&mut game, "world").effects[0],
            Setting::FilterQ,
            std::f32::consts::FRAC_1_SQRT_2 + 0.004,
        );

        let found = differences(&bank, &game);
        let said: Vec<String> = found.iter().map(Difference::said).collect();
        assert_eq!(
            said,
            [
                "gain of world: 0.65 in the game, 0.8 in the description",
                "frequency (Hz) of the filter of world (effect 1): 800 in the game, 20000 in the description",
                "ceiling (dB) of the limiter of world (effect 2): -3 in the game, -1 in the description",
                "decay (s) of the reverb of room (effect 1): 1.2 in the game, 2.5 in the description",
                "feedback of the delay of room (effect 2): 0.46 in the game, 0.4 in the description",
                "wet of the reverb of room (effect 3): 0.7 in the game, 0.2 in the description",
            ]
        );

        // One value is written into the description, as a change like any other change.
        let mut description = Description::new(TEXT).unwrap();
        found[1].change.apply(&mut description).unwrap();
        let text = description.into_text();
        assert!(
            text.contains("Filter(kind: LowPass, frequency: 800.0)"),
            "{text}"
        );
        let left = differences(&self::bank(&text), &game);
        assert_eq!(left.len(), 5);
        assert_eq!(left[0], found[0]);
        assert_eq!(left[1..], found[2..]);

        // All the values are written with one change, and then the game differs from the description in nothing.
        let mut description = Description::new(TEXT).unwrap();
        all(&found).apply(&mut description).unwrap();
        let text = description.into_text();
        for written in [
            "gain: 0.65,",
            "frequency: 800.0)",
            "ceiling_db: -3.0)",
            "decay: 1.2,",
            "feedback: 0.46)",
            "Reverb(decay: 1.0, wet: 0.7)",
        ] {
            assert!(text.contains(written), "{written}: {text}");
        }
        // What was left out is as it was.
        assert!(
            text.contains("Bus(name: \"creatures\", output: \"world\")"),
            "{text}"
        );
        assert!(text.contains("wet: 1.0"), "{text}");
        assert_eq!(differences(&self::bank(&text), &game), []);
    }

    #[test]
    fn only_what_has_the_same_name_and_the_same_kind_is_compared() {
        let bank = bank(TEXT);
        let mut game = game(&bank);
        // A bus of the game that the bank does not have, and a bus of the bank that the game does not have.
        bus(&mut game, "creatures").name = "monsters".to_owned();
        bus(&mut game, "monsters").gain = 0.2;
        // An effect of another kind at the same place.
        bus(&mut game, "world").effects[0].name = "delay".to_owned();
        set(
            &mut bus(&mut game, "world").effects[0],
            Setting::FilterFrequency,
            500.0,
        );
        // A game that does not say what its effects are set to, because it does not accept tuning.
        bus(&mut game, "room").effects[0].settings.clear();
        // A game with fewer effects on a bus than the bank.
        bus(&mut game, "room").effects.truncate(1);
        // A value that is not a number.
        bus(&mut game, "room").gain = f32::NAN;
        set(
            &mut bus(&mut game, "world").effects[1],
            Setting::LimiterCeilingDb,
            f32::NAN,
        );
        assert_eq!(differences(&bank, &game), []);
        // A bus of the bank that has the name that the studio gives to the master of a game is not the master.
        let named = self::bank("Bank(buses: [Bus(name: \"master\", gain: 0.5)])");
        let mut playing = self::game(&named);
        assert_eq!(playing.buses[0].depth, 0);
        assert_eq!(playing.buses[0].name, playing.buses[1].name);
        playing.buses[0].gain = 0.25;
        assert_eq!(differences(&named, &playing), []);
        playing.buses[1].gain = 0.75;
        assert_eq!(differences(&named, &playing).len(), 1);
        // A game that says nothing at all.
        game.buses.clear();
        assert_eq!(differences(&bank, &game), []);
    }

    #[test]
    fn a_value_is_written_with_the_decimals_that_the_studio_shows() {
        assert_eq!(written(0.8, 3), "0.8");
        assert_eq!(written(0.8004, 3), "0.8");
        assert_eq!(written(0.8006, 3), "0.801");
        assert_eq!(written(20000.0, 0), "20000");
        assert_eq!(written(-3.0, 1), "-3");
        assert_eq!(written(-0.0001, 2), "0");
        assert_eq!(written(1.0, 2), "1");
        assert_eq!(rounded(0.8004, 3), 0.8);
        assert_eq!(rounded(800.4, 0), 800.0);
        assert_eq!(rounded(-3.04, 1), -3.0);
    }
}
