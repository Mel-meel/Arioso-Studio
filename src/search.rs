// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module says which lines of the lists of a bank the user is looking for.
//! The user types a few words, and a line is kept when what the line says holds every one of these words.
//! A line says more than its name: an event says its sounds and its bus, a sound says its file and the events that play it, and a parameter says what it controls.
//! So the name of a bus finds the events that play into the bus, and the name of an event finds its sounds.
//! The user can also ask for what plays at this moment only.
//! This module holds words only.
//! The window shows and hides the lines.

use crate::session::{EventRow, Model, ParameterRow, SoundRow};

/// What the user typed to find lines.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Query {
    /// The words, in small letters.
    words: Vec<String>,
}

impl Query {
    /// Makes a query from what the user typed.
    /// The words are the parts between spaces, and capital letters do not count.
    pub fn new(typed: &str) -> Self {
        Query {
            words: typed.split_whitespace().map(str::to_lowercase).collect(),
        }
    }

    /// Tells whether the user typed no word at all.
    /// Such a query finds every line.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Tells whether a line that says `said` is a line that the user looks for.
    /// It is when `said` holds every word of the query, in any order, as a whole word or as a part of a word.
    pub fn finds(&self, said: &str) -> bool {
        let said = said.to_lowercase();
        self.words.iter().all(|word| said.contains(word.as_str()))
    }
}

/// Returns what the line of an event says: its name, its sounds with the bus that they play into, and its other information.
/// Every sound counts, also the sounds that the line does not name because there are many.
pub fn event_says(event: &EventRow) -> String {
    format!(
        "{} {} {} {}",
        event.name,
        event.sounds,
        event.plays.join(" "),
        event.traits
    )
}

/// Returns what the line of a parameter says: its name, and the things that it controls.
pub fn parameter_says(parameter: &ParameterRow) -> String {
    format!("{} {}", parameter.name, parameter.drives.join(" "))
}

/// Returns what the line of a sound says: its name, its file, and the events that play it.
pub fn sound_says(sound: &SoundRow) -> String {
    format!(
        "{} {} {}",
        sound.name,
        sound.file,
        sound.played_by.join(" ")
    )
}

/// The lines of the three lists of a bank that are shown: one answer for each event, each parameter and each sound of the model, in the order of the model.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shown {
    pub events: Vec<bool>,
    pub parameters: Vec<bool>,
    pub sounds: Vec<bool>,
}

/// Returns the lines of `model` that the user looks for.
///
/// A line is shown when it says every word of `query`.
/// When `playing` is given, the user also asks for what plays at this moment only.
/// `playing` holds the number of instances of each event that play, and the number of times that each sound plays as it is.
/// An event is then shown only if it plays, and a sound only if it plays as it is or if an event that plays it is playing.
/// The parameters do not play, so this choice leaves them as they are.
pub fn shown(model: &Model, query: &Query, playing: Option<(&[usize], &[usize])>) -> Shown {
    let plays = |counts: &[usize], line: usize| counts.get(line).is_some_and(|count| *count > 0);
    let event_plays = |name: &str| {
        let line = model.events.iter().position(|event| event.name == name);
        playing.is_some_and(|(events, _)| line.is_some_and(|line| plays(events, line)))
    };
    Shown {
        events: model
            .events
            .iter()
            .enumerate()
            .map(|(line, event)| {
                query.finds(&event_says(event))
                    && playing.is_none_or(|(events, _)| plays(events, line))
            })
            .collect(),
        parameters: model
            .parameters
            .iter()
            .map(|parameter| query.finds(&parameter_says(parameter)))
            .collect(),
        sounds: model
            .sounds
            .iter()
            .enumerate()
            .map(|(line, sound)| {
                query.finds(&sound_says(sound))
                    && playing.is_none_or(|(_, sounds)| {
                        plays(sounds, line)
                            || sound.played_by.iter().any(|event| event_plays(event))
                    })
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arioso::{Bank, Description};

    const TEXT: &str = r#"Bank(
    sounds: [
        Sound(name: "roar", file: "beasts/Roar_01.wav"),
        Sound(name: "step", file: "steps/step.wav"),
        Sound(name: "wind", file: "wind.ogg", streamed: true),
    ],
    buses: [Bus(name: "world"), Bus(name: "creatures", output: "world"), Bus(name: "music")],
    parameters: [Parameter(name: "fear"), Parameter(name: "depth")],
    events: [
        Event(name: "call", sounds: ["roar"], bus: "creatures"),
        Event(name: "walk", sounds: ["step"], bus: "world", looping: true),
        Event(name: "storm", sounds: ["wind", "roar"], bus: "music"),
    ],
    bindings: [
        Binding(parameter: "fear", target: EventPitch("call"), curve: [(0.0, 1.0), (1.0, 2.0)]),
        Binding(parameter: "depth", target: BusGain("world"), curve: [(0.0, 1.0), (1.0, 0.5)]),
    ],
)"#;

    #[test]
    fn an_event_is_found_by_each_of_its_sounds_even_when_there_are_many() {
        let names: Vec<String> = (1..=43).map(|index| format!("swoosh_{index:02}")).collect();
        let event = EventRow {
            name: "swing".to_owned(),
            sounds: "swoosh_01, swoosh_02 and 41 others \u{2192} combat".to_owned(),
            plays: names,
            traits: String::new(),
            looping: false,
            placed: true,
        };
        assert!(Query::new("swoosh_30 combat").finds(&event_says(&event)));
        assert!(!Query::new("swoosh_44").finds(&event_says(&event)));
    }

    fn model() -> Model {
        let bank = Bank::from_description(TEXT, |_| Ok(Vec::new())).unwrap();
        Model::described(&bank, &Description::new(TEXT).unwrap())
    }

    /// The names of the lines that are shown, in three lists.
    fn names(model: &Model, shown: &Shown) -> [Vec<String>; 3] {
        let kept = |names: Vec<&String>, shown: &[bool]| -> Vec<String> {
            assert_eq!(names.len(), shown.len());
            let both = names.into_iter().zip(shown);
            both.filter(|(_, shown)| **shown)
                .map(|(name, _)| name.clone())
                .collect()
        };
        [
            kept(
                model.events.iter().map(|e| &e.name).collect(),
                &shown.events,
            ),
            kept(
                model.parameters.iter().map(|p| &p.name).collect(),
                &shown.parameters,
            ),
            kept(
                model.sounds.iter().map(|s| &s.name).collect(),
                &shown.sounds,
            ),
        ]
    }

    fn found(typed: &str) -> [Vec<String>; 3] {
        let model = model();
        names(&model, &shown(&model, &Query::new(typed), None))
    }

    fn list(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn nothing_typed_finds_every_line() {
        assert!(Query::new("").is_empty() && Query::new("  \t ").is_empty());
        assert!(!Query::new(" a ").is_empty());
        assert_eq!(Query::new(""), Query::default());
        let all = [
            list(&["call", "walk", "storm"]),
            list(&["fear", "depth"]),
            list(&["roar", "step", "wind"]),
        ];
        assert_eq!(found(""), all);
        assert_eq!(found("   "), all);
    }

    #[test]
    fn a_line_is_found_by_what_it_says_and_not_only_by_its_name() {
        // A name, or a part of a name.
        assert_eq!(found("wal"), [list(&["walk"]), list(&[]), list(&["step"])]);
        // A part of a name also finds the lines that name a thing with this part: the parameter that controls the call, and the sounds that the call and the walk play.
        assert_eq!(
            found("al"),
            [
                list(&["call", "walk"]),
                list(&["fear"]),
                list(&["roar", "step"])
            ]
        );
        // The name of a bus finds the events that play into the bus, and the parameter that controls the bus.
        assert_eq!(found("creatures"), [list(&["call"]), list(&[]), list(&[])]);
        assert_eq!(
            found("world"),
            [list(&["walk"]), list(&["depth"]), list(&[])]
        );
        // The name of a sound finds the sound, and the events that play it.
        assert_eq!(
            found("roar"),
            [list(&["call", "storm"]), list(&[]), list(&["roar"])]
        );
        // The name of an event finds the event, its sounds, and the parameter that controls it.
        assert_eq!(
            found("call"),
            [list(&["call"]), list(&["fear"]), list(&["roar"])]
        );
        // The file of a sound finds the sound.
        assert_eq!(found("beasts/"), [list(&[]), list(&[]), list(&["roar"])]);
        assert_eq!(found(".ogg"), [list(&[]), list(&[]), list(&["wind"])]);
        // What an event is finds the event.
        assert_eq!(found("looping"), [list(&["walk"]), list(&[]), list(&[])]);
        assert_eq!(found("no such thing"), [list(&[]), list(&[]), list(&[])]);
    }

    #[test]
    fn capital_letters_do_not_count_and_every_word_must_be_there() {
        assert_eq!(found("ROAR_01"), [list(&[]), list(&[]), list(&["roar"])]);
        assert_eq!(
            found("Storm"),
            [list(&["storm"]), list(&[]), list(&["roar", "wind"])]
        );
        // Two words, in any order: both must be in what the line says.
        assert_eq!(
            found("roar music"),
            [list(&["storm"]), list(&[]), list(&[])]
        );
        assert_eq!(
            found("music  roar"),
            [list(&["storm"]), list(&[]), list(&[])]
        );
        assert_eq!(found("roar walk"), [list(&[]), list(&[]), list(&[])]);
        let query = Query::new("Wind OGG");
        assert!(query.finds("wind wind.ogg storm"));
        assert!(query.finds("STORM — WIND.OGG"));
        assert!(!query.finds("wind wind.wav"));
    }

    #[test]
    fn the_user_can_ask_for_what_plays_at_this_moment_only() {
        let model = model();
        let all = Query::default();
        let playing = |events: [usize; 3], sounds: [usize; 3]| {
            names(&model, &shown(&model, &all, Some((&events, &sounds))))
        };
        let parameters = list(&["fear", "depth"]);
        // Nothing plays: no event and no sound is shown, and the parameters are as they were.
        assert_eq!(
            playing([0, 0, 0], [0, 0, 0]),
            [list(&[]), parameters.clone(), list(&[])]
        );
        // The storm plays, two times: it is shown, with the two sounds that it plays.
        assert_eq!(
            playing([0, 0, 2], [0, 0, 0]),
            [
                list(&["storm"]),
                parameters.clone(),
                list(&["roar", "wind"])
            ]
        );
        // The step plays as it is, with no event.
        assert_eq!(
            playing([0, 0, 0], [0, 1, 0]),
            [list(&[]), parameters.clone(), list(&["step"])]
        );
        // The words still count.
        let query = Query::new("roar");
        let both = shown(&model, &query, Some((&[1, 1, 0], &[0, 0, 0])));
        assert_eq!(
            names(&model, &both),
            [list(&["call"]), list(&[]), list(&["roar"])]
        );
        // Counts that are too short for the model say that nothing plays.
        let short = shown(&model, &all, Some((&[1], &[])));
        assert_eq!(
            names(&model, &short),
            [list(&["call"]), parameters, list(&["roar"])]
        );
    }
}
