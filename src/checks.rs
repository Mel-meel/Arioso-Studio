// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module looks for the things of a bank that are probably not what the person who wrote the bank wants.
//! Such a bank loads, and it plays.
//! But it holds a thing that nothing uses, or a thing that does nothing, and this is often a name that was typed wrong or a thing that was forgotten.
//! The module says each of these things in one sentence, with the thing to open to change it.
//! This module holds names and words only.
//! The window shows the list.

use arioso::Bank;

use crate::forms::Item;
use crate::language::tr;
use crate::say;
use crate::session::driven;

/// One thing of a bank that is probably not wanted.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// What is wrong, in one sentence.
    pub says: String,
    /// The thing to open to change it, if the thing has a form.
    pub item: Option<Item>,
}

impl Problem {
    fn about(item: Item, says: String) -> Self {
        Problem {
            says,
            item: Some(item),
        }
    }

    /// The problem of a sound that went over the full scale at the master while it played.
    /// What goes over the full scale is cut off at the output, and this is heard as a harsh sound.
    /// The bank itself does not show this: it is known only from listening.
    pub fn over_full_scale() -> Self {
        Problem {
            says: tr(
                "The sound went over the full scale at the master: it is cut off at the output.",
            )
            .to_owned(),
            item: None,
        }
    }
}

/// Returns the things of `bank` that are probably not wanted, in the order in which the window shows the things of a bank: the buses, the events, the parameters, and the sounds.
///
/// - A bus that nothing plays into: no event, no other bus, and nothing is sent to it.
/// - An event that plays no sound.
/// - An event that says which part of its sounds repeats, but that does not loop.
/// - A parameter that controls nothing.
/// - A parameter that does not change a thing that it controls, because its curve gives the same value everywhere.
/// - A sound that no event plays.
pub fn of(bank: &Bank) -> Vec<Problem> {
    let mut problems = Vec::new();
    for bus in &bank.buses {
        let name = &bus.name;
        let from_an_event = bank.events.iter().any(|event| {
            event.bus == *name || event.send.as_ref().is_some_and(|(to, _)| to == name)
        });
        let from_a_bus = bank
            .buses
            .iter()
            .any(|other| other.output == *name || other.sends.iter().any(|(to, _)| to == name));
        if !from_an_event && !from_a_bus {
            problems.push(Problem::about(
                Item::Bus(name.clone()),
                say!("Nothing plays into the bus {name}.", name),
            ));
        }
    }
    for event in &bank.events {
        if event.sounds.is_empty() {
            problems.push(Problem::about(
                Item::Event(event.name.clone()),
                say!("The event {event} plays no sound.", event = event.name),
            ));
        }
        if event.loop_region.is_some() && !event.looping {
            problems.push(Problem::about(
                Item::Event(event.name.clone()),
                say!(
                    "The event {event} says which part of its sounds repeats, but it does not \
                      loop.",
                    event = event.name
                ),
            ));
        }
    }
    for parameter in &bank.parameters {
        let name = &parameter.name;
        let mut controls = bank
            .bindings
            .iter()
            .filter(|binding| binding.parameter == *name)
            .peekable();
        if controls.peek().is_none() {
            problems.push(Problem::about(
                Item::Parameter(name.clone()),
                say!("The parameter {name} controls nothing.", name),
            ));
        }
        for binding in controls {
            let points = binding.curve.points();
            let flat = points.windows(2).all(|pair| pair[0].1 == pair[1].1);
            if flat {
                problems.push(Problem::about(
                    Item::Parameter(name.clone()),
                    say!(
                        "The parameter {name} does not change the {what}: its curve gives the \
                          same value everywhere.",
                        name,
                        what = driven(&binding.target)
                    ),
                ));
            }
        }
    }
    for sound in &bank.sounds {
        let played = bank
            .events
            .iter()
            .any(|event| event.sounds.contains(&sound.name));
        if !played {
            problems.push(Problem::about(
                Item::Sound(sound.name.clone()),
                say!("No event plays the sound {sound}.", sound = sound.name),
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a bank from its description, with sounds that hold nothing.
    fn read(text: &str) -> Bank {
        Bank::from_description(text, |_| Ok(Vec::new())).unwrap()
    }

    fn said(bank: &Bank) -> Vec<String> {
        of(bank).into_iter().map(|problem| problem.says).collect()
    }

    /// A bank where everything is used and everything does something.
    const RIGHT: &str = r#"Bank(
    sounds: [Sound(name: "tone", file: "tone.wav"), Sound(name: "step", file: "step.wav")],
    buses: [
        Bus(name: "world", sends: [Send(to: "room", gain: 0.3)]),
        Bus(name: "creatures", output: "world"),
        Bus(name: "room"),
        Bus(name: "echo"),
    ],
    parameters: [Parameter(name: "depth")],
    events: [
        Event(name: "call", sounds: ["tone", "step"], bus: "creatures", send: Send(to: "echo", gain: 0.5)),
    ],
    bindings: [
        Binding(parameter: "depth", target: BusGain("world"), curve: [(0.0, 1.0), (2.0, 0.7)]),
    ],
)"#;

    #[test]
    fn a_bank_where_everything_is_used_has_no_problem() {
        assert_eq!(of(&read(RIGHT)), []);
        // A bank with nothing in it has nothing that is wrong.
        assert_eq!(of(&Bank::default()), []);
    }

    #[test]
    fn a_bus_is_used_when_anything_plays_into_it_or_sends_to_it() {
        // The world is used because another bus plays into it, the room because a bus sends to it, and the echo because an event sends to it.
        // Without the thing that uses it, each of them is a bus that nothing plays into.
        for (without, with, lost) in [
            (r#", output: "world""#, "", vec!["world"]),
            (
                r#", sends: [Send(to: "room", gain: 0.3)]"#,
                "",
                vec!["room"],
            ),
            (r#", send: Send(to: "echo", gain: 0.5)"#, "", vec!["echo"]),
            // The creatures still play into the world, so only the creatures are said: the sentence is true as it is written.
            (r#"bus: "creatures", "#, "", vec!["creatures"]),
        ] {
            assert!(RIGHT.contains(without), "{without}");
            let bank = read(&RIGHT.replace(without, with));
            let wanted: Vec<String> = lost
                .iter()
                .map(|bus| format!("Nothing plays into the bus {bus}."))
                .collect();
            assert_eq!(said(&bank), wanted, "{without}");
        }
        // The thing to open is the bus.
        let bank = read(&RIGHT.replace(r#", output: "world""#, ""));
        assert_eq!(of(&bank)[0].item, Some(Item::Bus("world".to_owned())));
    }

    #[test]
    fn what_nothing_uses_and_what_does_nothing_is_said() {
        let wrong = RIGHT
            // The event no longer plays the step.
            .replace(r#"["tone", "step"]"#, r#"["tone"]"#)
            // One more event, with no sound.
            .replace(
                "    events: [",
                "    events: [\n        Event(name: \"quiet\", sounds: []),",
            )
            // One more parameter, with nothing to control.
            .replace(
                r#"[Parameter(name: "depth")]"#,
                r#"[Parameter(name: "depth"), Parameter(name: "tension")]"#,
            );
        let bank = read(&wrong);
        let problems = of(&bank);
        let wanted = [
            (
                "The event quiet plays no sound.",
                Item::Event("quiet".to_owned()),
            ),
            (
                "The parameter tension controls nothing.",
                Item::Parameter("tension".to_owned()),
            ),
            (
                "No event plays the sound step.",
                Item::Sound("step".to_owned()),
            ),
        ];
        assert_eq!(problems.len(), wanted.len(), "{problems:?}");
        for (problem, (says, item)) in problems.iter().zip(wanted) {
            assert_eq!(problem.says, says);
            assert_eq!(problem.item, Some(item));
        }
    }

    #[test]
    fn a_part_that_repeats_does_nothing_in_an_event_that_does_not_loop() {
        let with = |fields: &str| {
            let sounds = r#"sounds: ["tone", "step"], "#;
            read(&RIGHT.replace(sounds, &format!("{sounds}{fields}")))
        };
        let bank = with("loop_start: 1.5, ");
        assert_eq!(
            said(&bank),
            ["The event call says which part of its sounds repeats, but it does not loop."]
        );
        assert_eq!(of(&bank)[0].item, Some(Item::Event("call".to_owned())));
        assert_eq!(said(&with("looping: true, loop_start: 1.5, ")), [""; 0]);
    }

    #[test]
    fn a_curve_that_gives_the_same_value_everywhere_changes_nothing() {
        let flat = "The parameter depth does not change the gain of world: its curve gives the same value everywhere.";
        // Two points with the same output, and one point alone.
        for curve in ["[(0.0, 0.7), (2.0, 0.7)]", "[(1.0, 0.7)]"] {
            let bank = read(&RIGHT.replace("[(0.0, 1.0), (2.0, 0.7)]", curve));
            assert_eq!(said(&bank), [flat], "{curve}");
            assert_eq!(of(&bank)[0].item, Some(Item::Parameter("depth".to_owned())));
        }
        // A curve that comes back to the value where it started still changes something on the way.
        let bank = read(&RIGHT.replace(
            "[(0.0, 1.0), (2.0, 0.7)]",
            "[(0.0, 1.0), (1.0, 0.2), (2.0, 1.0)]",
        ));
        assert_eq!(said(&bank), [""; 0]);
        // Each thing that the parameter controls is looked at by itself.
        let two = RIGHT.replace(
            "    bindings: [",
            "    bindings: [\n        Binding(parameter: \"depth\", target: EventPitch(\"call\"), curve: [(0.0, 1.0), (1.0, 1.0)]),",
        );
        assert_eq!(
            said(&read(&two)),
            [
                "The parameter depth does not change the pitch of call: its curve gives the same value everywhere."
            ]
        );
    }

    #[test]
    fn what_is_heard_too_loud_is_a_problem_with_nothing_to_open() {
        let problem = Problem::over_full_scale();
        assert!(problem.says.contains("over the full scale"));
        assert_eq!(problem.item, None);
    }
}
