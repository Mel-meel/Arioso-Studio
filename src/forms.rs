// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module says what can be changed in a bus, an effect, an event, a parameter or a sound.
//! The result is a [`Form`], which holds entries.
//! Each entry holds its current value, the values that it can take, and the place in the description where it is written.
//! For a new value of an entry, the module gives the [`Edit`] of the description that writes this new value.
//! Some changes are done immediately and as a whole: something is added, removed, or given another name.
//! For these changes, the module gives the [`Change`] that does it (see [`crate::structure`]).
//! This module holds numbers and names only.
//! The widgets belong to the window.

use arioso::{
    Attenuation, Bank, BankEvent, BankTarget, Description, DescriptionError, Effect, LoopRegion,
    Priority, Step,
};

use crate::language::tr;
use crate::session::{MASTER, driven, parameter_range, words};
use crate::structure;
use crate::{say, say_n};

/// The item that a form is about: one line of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Bus(String),
    /// The effect at this position among the effects of its bus.
    /// The positions start at 0.
    Effect {
        bus: String,
        index: usize,
    },
    Event(String),
    Parameter(String),
    Sound(String),
}

/// One step of the path to a value in the description (see [`Step`]).
/// This type owns its name.
#[derive(Debug, Clone, PartialEq)]
pub enum Hop {
    Field(&'static str),
    Named(String),
    Index(usize),
}

/// Returns the path that `hops` describe, in the form that a description accepts.
pub fn steps(hops: &[Hop]) -> Vec<Step<'_>> {
    hops.iter()
        .map(|hop| match hop {
            Hop::Field(name) => Step::Field(name),
            Hop::Named(name) => Step::Named(name),
            Hop::Index(index) => Step::Index(*index),
        })
        .collect()
}

/// The kind of an entry, and the current value of the entry.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// A number between two other numbers.
    /// The number moves by steps, and it is shown with a given number of decimals.
    Number {
        value: f32,
        low: f32,
        high: f32,
        step: f32,
        digits: u32,
    },
    /// A value that is yes or no.
    Flag(bool),
    /// One option among several options.
    /// Each option has a label and the text that is written in the description.
    /// An option can also have no text: in this case the field is left out of the description.
    Choice {
        options: Vec<(String, Option<String>)>,
        chosen: usize,
    },
    /// A maximum count, or no limit.
    Limit(Option<u32>),
    /// A part that is present or absent.
    /// The entry also holds the text that is written in the description when the part is added.
    Part { there: bool, written: String },
    /// The name of the item itself: the current name.
    /// (The changes that a new name causes are computed when the item gets the new name: see [`structure::renamed`].)
    Name(String),
    /// Something that the item has.
    /// The only information about this thing is that it is present.
    /// This thing can be removed, when removal is possible.
    Held,
    /// A sound that the event plays, which the user can hear as it is.
    /// The entry holds which sound it is: its line among the sounds of the bank.
    Sound { sound: usize },
    /// The head of a long list of sounds, with the number of the sounds.
    /// The [`Kind::Sound`] entries of the form are hidden until the user opens the list.
    Sounds(usize),
    /// An action to do on the item immediately.
    Action(Change),
    /// A thing to give to the item, chosen among several things.
    /// Each thing has a label.
    Pick(Vec<(String, Change)>),
    /// The curve by which a parameter controls a thing, to be shown as a drawing (see [`crate::curve`]).
    /// The path of the entry leads to the list of the points of the curve.
    /// Each point of the curve also has two number entries of its own in the form, one for each of its two numbers.
    Curve {
        /// The points as they are written, which is not always the order in which the curve reads them.
        points: Vec<(f32, f32)>,
        /// The range that the parameter moves over.
        moves: (f32, f32),
        /// The range of the values that the controlled thing usually takes.
        usual: (f32, f32),
        /// The lowest value that has a meaning for the controlled thing, if there is one.
        floor: Option<f32>,
    },
    /// The file that holds a sound.
    /// The label of the entry says the name of the file, and the path of the entry leads to this name in the description.
    /// The user can choose another file (see [`Entry::file`]).
    File,
    /// The shape of a sound, to be shown as a drawing, with what there is to know about the sound (see [`crate::shape`]).
    /// In the form of an event, the drawing also shows the part of the sound that the event repeats.
    /// The path of the entry leads to the event, and the number entries of the form hold the two ends of this part.
    /// The entry holds only which sound it is: its line among the sounds of the bank.
    /// The window asks the session for the rest, because the sound takes time to read.
    Shape { sound: usize },
}

/// The fields of an event that say which part of its sounds repeats.
pub const LOOP_START: &str = "loop_start";
pub const LOOP_END: &str = "loop_end";
/// The shortest part that the form asks for, and the furthest place in a sound, in seconds.
pub const SHORTEST_LOOP: f64 = 0.001;
const LONGEST_LOOP: f64 = 36_000.0;

/// The most sounds of an event that its form shows without being asked.
/// With more sounds than this, the other entries of the form would be far below them.
const MOST_SOUNDS_OPEN: usize = 6;

/// One thing that can be changed.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub label: String,
    /// The path to the place in the description where this entry is written.
    pub way: Vec<Hop>,
    pub kind: Kind,
    /// The change that removes this entry from the item.
    /// Only some things can be removed alone: a send, a sound of an event, a point of a curve.
    pub gone: Option<Change>,
}

/// Everything that can be changed in one item.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub title: String,
    pub entries: Vec<Entry>,
}

/// One change to the description.
/// An edit can write a value at a place, add a value to the list at a place, remove what is at a place, or put the items of the list at a place in a new order.
/// The new order is given as the old positions of the items, one after the other.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    Set(Vec<Hop>, String),
    Add(Vec<Hop>, String),
    Remove(Vec<Hop>),
    Order(Vec<Hop>, Vec<usize>),
}

impl Edit {
    /// Applies this edit to `description`.
    pub fn apply(&self, description: &mut Description) -> Result<(), DescriptionError> {
        match self {
            Edit::Set(way, value) => description.set(&steps(way), value),
            Edit::Add(way, value) => description.add(&steps(way), value),
            Edit::Remove(way) => description.remove(&steps(way)).map(|_| ()),
            Edit::Order(way, order) => description.reorder(&steps(way), order),
        }
    }

    /// The path to the place in the description where this edit is made.
    pub fn way(&self) -> &[Hop] {
        match self {
            Edit::Set(way, _) | Edit::Add(way, _) | Edit::Remove(way) | Edit::Order(way, _) => way,
        }
    }
}

/// The item that a form is about after a change is made.
#[derive(Debug, Clone, PartialEq)]
pub enum Then {
    /// The form is still about the same item.
    Stay,
    /// The form is about nothing, because the item is gone.
    Close,
    /// The form is about another item: the item that was added, or the same item under its new name.
    Inspect(Item),
}

/// Several edits of the description that form one change.
/// The edits are all made together, or none of them is made.
/// The edits are also undone together.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// The edits, in the order in which they are made.
    /// The order matters when one edit removes an item from a list and another edit has a path through the same list.
    pub edits: Vec<Edit>,
    pub then: Then,
    /// A message to show after the change is made.
    /// The message says which other things were removed together with the thing that was removed.
    pub note: Option<String>,
    /// The item that this change renames, as the item was before the change, and the new name.
    /// So the information that was linked to the item by its old name stays linked to the item.
    pub renamed: Option<(Item, String)>,
}

impl Change {
    /// Makes a change from these edits.
    /// After this change, the form is still about the same item.
    pub fn of(edits: Vec<Edit>) -> Self {
        Change {
            edits,
            then: Then::Stay,
            note: None,
            renamed: None,
        }
    }

    /// Returns the same change, but the form is about something else after the change.
    pub fn then(self, then: Then) -> Self {
        Change { then, ..self }
    }

    /// Applies the change to `description`.
    /// When there is no error, all the edits are applied.
    /// When there is an error, only the edits before the edit that failed are applied.
    /// In this case the caller must throw away the result.
    pub fn apply(&self, description: &mut Description) -> Result<(), DescriptionError> {
        self.edits
            .iter()
            .try_for_each(|edit| edit.apply(description))
    }
}

impl Entry {
    /// Returns the edit that sets this entry to `value`.
    /// Returns no edit when the value is not a number, or when the entry is not a number entry.
    pub fn number(&self, value: f32) -> Option<Edit> {
        match self.kind {
            Kind::Number { digits, .. } if value.is_finite() => {
                // Round the value as it is shown, with no more decimals than the entry shows.
                let scale = 10f64.powi(digits as i32);
                let shown = ((f64::from(value) * scale).round() / scale) as f32;
                Some(Edit::Set(self.way.clone(), Description::number(shown)))
            }
            _ => None,
        }
    }

    /// Returns the edit that sets this entry to yes, or to no.
    pub fn flag(&self, on: bool) -> Option<Edit> {
        matches!(self.kind, Kind::Flag(_)).then(|| Edit::Set(self.way.clone(), on.to_string()))
    }

    /// Returns the edit that sets this entry to the option at this position.
    pub fn choice(&self, chosen: usize) -> Option<Edit> {
        let Kind::Choice { options, .. } = &self.kind else {
            return None;
        };
        Some(match &options.get(chosen)?.1 {
            Some(written) => Edit::Set(self.way.clone(), written.clone()),
            None => Edit::Remove(self.way.clone()),
        })
    }

    /// Returns the edit that sets this entry to this limit, or to no limit.
    pub fn limit(&self, limit: Option<u32>) -> Option<Edit> {
        matches!(self.kind, Kind::Limit(_)).then(|| match limit {
            Some(limit) => Edit::Set(self.way.clone(), limit.to_string()),
            None => Edit::Remove(self.way.clone()),
        })
    }

    /// Returns the edit that adds the part of this entry, or removes the part.
    pub fn part(&self, there: bool) -> Option<Edit> {
        match &self.kind {
            Kind::Part { written, .. } if there => {
                Some(Edit::Set(self.way.clone(), written.clone()))
            }
            Kind::Part { .. } => Some(Edit::Remove(self.way.clone())),
            _ => None,
        }
    }

    /// Tells whether another entry is the same thing to change.
    /// The current values of the two entries do not matter.
    /// In other words, it tells whether a form made for one entry can serve for the other entry.
    pub fn is_like(&self, other: &Entry) -> bool {
        let same_kind = match (&self.kind, &other.kind) {
            (Kind::Number { .. }, Kind::Number { .. })
            | (Kind::Flag(_), Kind::Flag(_))
            | (Kind::Limit(_), Kind::Limit(_))
            // (A part that is present adds its own entries.
            // The forms differ by these entries.)
            | (Kind::Part { .. }, Kind::Part { .. })
            // (What these entries do is asked from the form at the moment when the action is done.
            // It is not asked from the thing that shows the entries.)
            | (Kind::Held, Kind::Held)
            // (The label says how many sounds there are.)
            | (Kind::Sounds(_), Kind::Sounds(_))
            | (Kind::Action(_), Kind::Action(_))
            // (A drawing shows the points that the number entries of the form hold at the moment.)
            | (Kind::Curve { .. }, Kind::Curve { .. })
            // (The label says which file it is.)
            | (Kind::File, Kind::File) => true,
            (Kind::Shape { sound: a }, Kind::Shape { sound: b })
            | (Kind::Sound { sound: a }, Kind::Sound { sound: b }) => a == b,
            (Kind::Choice { options: a, .. }, Kind::Choice { options: b, .. }) => a == b,
            (Kind::Name(a), Kind::Name(b)) => a == b,
            (Kind::Pick(a), Kind::Pick(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.0 == b.0)
            }
            _ => false,
        };
        same_kind
            && self.label == other.label
            && self.way == other.way
            && self.gone.is_some() == other.gone.is_some()
    }

    /// Returns the change that this entry exists to make, if the entry exists to make a change.
    pub fn action(&self) -> Option<&Change> {
        match &self.kind {
            Kind::Action(change) => Some(change),
            _ => None,
        }
    }

    /// Returns the change that gives to the item the thing at this position, among the things that this entry can give.
    pub fn pick(&self, picked: usize) -> Option<&Change> {
        match &self.kind {
            Kind::Pick(things) => things.get(picked).map(|(_, change)| change),
            _ => None,
        }
    }

    /// Returns the change that adds a point with this input and this output to the curve of this entry.
    /// Returns no change when one of the two values is not a number, or when the entry is not a curve.
    pub fn point(&self, input: f32, output: f32) -> Option<Change> {
        if !matches!(self.kind, Kind::Curve { .. }) || !input.is_finite() || !output.is_finite() {
            return None;
        }
        let written = format!(
            "({}, {})",
            Description::number(input),
            Description::number(output)
        );
        Some(Change::of(vec![Edit::Add(self.way.clone(), written)]))
    }

    /// Returns the change that makes the sound of this entry use the file with this name.
    /// The name is the name of the file as the description writes it: from the folder of the description, with `/` between its parts.
    /// Returns no change when the entry is not the file of a sound.
    pub fn file(&self, named: &str) -> Option<Change> {
        matches!(self.kind, Kind::File).then(|| {
            Change::of(vec![Edit::Set(
                self.way.clone(),
                Description::string(named),
            )])
        })
    }

    /// Makes an entry for a thing that is only present, with these words as its label.
    fn held(label: &str, gone: Option<Change>) -> Entry {
        Entry {
            label: label.to_owned(),
            way: Vec::new(),
            kind: Kind::Held,
            gone,
        }
    }

    /// Makes an entry that does an action, with these words as its label.
    fn does(label: &str, change: Change) -> Entry {
        Entry {
            label: label.to_owned(),
            way: Vec::new(),
            kind: Kind::Action(change),
            gone: None,
        }
    }

    /// Makes an entry that gives one of `things`, if there is at least one thing to give.
    fn gives(label: &str, things: Vec<(String, Change)>) -> Option<Entry> {
        (!things.is_empty()).then(|| Entry {
            label: label.to_owned(),
            way: Vec::new(),
            kind: Kind::Pick(things),
            gone: None,
        })
    }

    /// Makes the entry for the name of the item.
    /// The current name is `name`.
    fn name(name: &str) -> Entry {
        Entry {
            label: tr("name").to_owned(),
            way: Vec::new(),
            kind: Kind::Name(name.to_owned()),
            gone: None,
        }
    }
}

impl Form {
    /// Tells whether another form asks for the same things.
    /// The current values in the two forms do not matter.
    pub fn is_like(&self, other: &Form) -> bool {
        self.title == other.title
            && self.entries.len() == other.entries.len()
            && self
                .entries
                .iter()
                .zip(&other.entries)
                .all(|(a, b)| a.is_like(b))
    }
}

/// Makes a number entry with `value` between `low` and `high`, moved by `step`.
/// A value that is already beyond these limits stays where it is.
fn number(label: &str, way: Vec<Hop>, value: f32, low: f32, high: f32, step: f32) -> Entry {
    let value = if value.is_finite() { value } else { low };
    // Use as many decimals as the step has.
    let digits = (0..6)
        .find(|&digits| {
            let scaled = f64::from(step) * 10f64.powi(digits);
            (scaled - scaled.round()).abs() < 1e-6
        })
        .unwrap_or(6) as u32;
    Entry {
        label: label.to_owned(),
        way,
        kind: Kind::Number {
            value,
            low: low.min(value),
            high: high.max(value),
            step,
            digits,
        },
        gone: None,
    }
}

/// Makes a choice entry among names.
/// The names are written as they are in the program, `LikeThis`.
/// `now` is the current name.
fn named(label: &str, way: Vec<Hop>, names: &[&str], now: &str) -> Entry {
    let mut options: Vec<(String, Option<String>)> = names
        .iter()
        .map(|name| (words(name), Some((*name).to_owned())))
        .collect();
    let chosen = names
        .iter()
        .position(|name| *name == now)
        .unwrap_or_else(|| {
            // A name that the studio does not know is kept as it is, and it is still one of the choices.
            options.push((words(now), Some(now.to_owned())));
            options.len() - 1
        });
    Entry {
        label: label.to_owned(),
        way,
        kind: Kind::Choice { options, chosen },
        gone: None,
    }
}

/// Makes a number entry for a time in a sound, in seconds.
/// The time moves by hundredths of a second, and it is shown finely enough to name one frame of a sound.
fn time(label: &str, way: Vec<Hop>, value: f64, low: f64, high: f64) -> Entry {
    Entry {
        label: label.to_owned(),
        way,
        kind: Kind::Number {
            value: value as f32,
            low: low.min(value) as f32,
            high: high.max(value) as f32,
            step: 0.01,
            digits: 5,
        },
        gone: None,
    }
}

/// The entries for the part of its sounds that the event repeats.
/// An event that does not loop repeats nothing, so the form asks for this part only when the event loops, or when the event already says a part.
fn repeated_part(bank: &Bank, event: &BankEvent, to: &[Hop]) -> Vec<Entry> {
    if !event.looping && event.loop_region.is_none() {
        return Vec::new();
    }
    let LoopRegion { start, end } = event.loop_region.unwrap_or_default();
    let mut entries = vec![
        Entry {
            // At zero, the whole sound repeats, and there is nothing to remove.
            gone: (start > 0.0).then(|| Change::of(vec![Edit::Remove(way(to, LOOP_START))])),
            ..time(
                tr("repeats from (s)"),
                way(to, LOOP_START),
                start,
                0.0,
                end.map_or(LONGEST_LOOP, |end| end - SHORTEST_LOOP),
            )
        },
        Entry {
            label: tr("goes back before the end").to_owned(),
            way: way(to, LOOP_END),
            kind: Kind::Part {
                there: end.is_some(),
                written: Description::number((start + 1.0) as f32),
            },
            gone: None,
        },
    ];
    if let Some(end) = end {
        entries.push(time(
            tr("goes back at (s)"),
            way(to, LOOP_END),
            end,
            start + SHORTEST_LOOP,
            LONGEST_LOOP,
        ));
    }
    // The part is shown on each sound of the event, one time for each sound.
    for (place, sound) in bank.sounds.iter().enumerate() {
        if event.sounds.contains(&sound.name) {
            entries.push(Entry {
                label: say!("what repeats of {sound}", sound = sound.name),
                way: to.to_vec(),
                kind: Kind::Shape { sound: place },
                gone: None,
            });
        }
    }
    entries
}

fn way(to: &[Hop], field: &'static str) -> Vec<Hop> {
    to.iter().cloned().chain([Hop::Field(field)]).collect()
}

/// Returns the names of the buses that a thing can play into or send to.
/// Each bus is written as a string.
/// `with_master` puts the master first.
/// The master is written by leaving the field out.
fn bus_options(bank: &Bank, with_master: bool) -> Vec<(String, Option<String>)> {
    with_master
        .then(|| (MASTER.to_owned(), None))
        .into_iter()
        .chain(
            bank.buses
                .iter()
                .map(|bus| (bus.name.clone(), Some(Description::string(&bus.name)))),
        )
        .collect()
}

const FILTERS: [&str; 7] = [
    "LowPass",
    "HighPass",
    "BandPass",
    "Notch",
    "Peak",
    "LowShelf",
    "HighShelf",
];
const ROLLOFFS: [&str; 3] = ["Linear", "Squared", "Inverse"];
const PRIORITIES: [(&str, Priority); 5] = [
    ("Lowest", Priority::LOWEST),
    ("Low", Priority::LOW),
    ("Normal", Priority::NORMAL),
    ("High", Priority::HIGH),
    ("Highest", Priority::HIGHEST),
];

/// Returns the form of what can be changed in `item`, in the bank that `description` describes.
/// Returns `None` if the bank has no such item.
pub fn form(bank: &Bank, description: &Description, item: &Item) -> Option<Form> {
    match item {
        Item::Bus(name) => {
            let place = bank.buses.iter().position(|bus| bus.name == *name)?;
            let bus = &bank.buses[place];
            let to = vec![Hop::Field("buses"), Hop::Named(name.clone())];
            // A bus can play into the master or into another bus.
            // A bus cannot play into itself, and it cannot play into a bus from which it would receive its own sound.
            let outputs: Vec<(String, Option<String>)> = bus_options(bank, true)
                .into_iter()
                .filter(|(other, written)| {
                    written.is_none() || !structure::feeds(bank, other, name)
                })
                .collect();
            let into = outputs
                .iter()
                .position(|(other, written)| written.is_some() && *other == bus.output)
                .unwrap_or(0);
            let mut entries = vec![
                Entry::name(name),
                Entry {
                    label: tr("plays into").to_owned(),
                    way: way(&to, "output"),
                    kind: Kind::Choice {
                        options: outputs,
                        chosen: into,
                    },
                    gone: None,
                },
                number(tr("gain"), way(&to, "gain"), bus.gain, 0.0, 4.0, 0.01),
                Entry {
                    label: tr("maximum voices heard").to_owned(),
                    way: way(&to, "voice_limit"),
                    kind: Kind::Limit(bus.voice_limit),
                    gone: None,
                },
            ];
            for (index, (sent_to, gain)) in bus.sends.iter().enumerate() {
                let mut send = way(&to, "sends");
                send.push(Hop::Index(index));
                entries.push(Entry {
                    gone: Some(Change::of(vec![Edit::Remove(send.clone())])),
                    ..number(
                        &say!("gain of the send to {sent_to}", sent_to),
                        way(&send, "gain"),
                        *gain,
                        0.0,
                        4.0,
                        0.01,
                    )
                });
            }
            entries.extend(Entry::gives(
                tr("Add a send to"),
                structure::sends_to_add(bank, place),
            ));
            entries.extend(Entry::gives(
                tr("Add an effect"),
                structure::effects_to_add(bank, place),
            ));
            entries.extend(moves(bank, item));
            entries.push(Entry::does(
                tr("Remove this bus"),
                structure::without_bus(bank, name)?,
            ));
            Some(Form {
                title: say!("Bus {name}", name),
                entries,
            })
        }
        Item::Effect { bus, index } => {
            let effects = &bank.buses.iter().find(|given| given.name == *bus)?.effects;
            let effect = effects.get(*index)?;
            let to = vec![
                Hop::Field("buses"),
                Hop::Named(bus.clone()),
                Hop::Field("effects"),
                Hop::Index(*index),
            ];
            let (title, mut entries) = effect_entries(effect, bus, &to)?;
            // The position of the effect among the effects of its bus, which run one after the other, and the changes that move the effect to another position.
            if effects.len() > 1 {
                entries.push(Entry::held(
                    &say!(
                        "effect {number} of {count}",
                        number = index + 1,
                        count = effects.len()
                    ),
                    None,
                ));
            }
            let moves = [
                (tr("Move this effect up"), index.checked_sub(1)),
                (tr("Move this effect down"), Some(index + 1)),
            ];
            for (label, to) in moves {
                let moved = to.and_then(|to| structure::effect_moved(bank, bus, *index, to));
                entries.extend(moved.map(|moved| Entry::does(label, moved)));
            }
            entries.push(Entry::does(
                tr("Remove this effect"),
                structure::without_effect(bank, bus, *index)?,
            ));
            Some(Form { title, entries })
        }
        Item::Event(name) => {
            let place = bank.events.iter().position(|event| event.name == *name)?;
            let mut entries = vec![Entry::name(name)];
            // The sounds that the event plays.
            // The event plays one of these sounds each time, as the sounds come.
            let sounds = &bank.events[place].sounds;
            if sounds.len() > MOST_SOUNDS_OPEN {
                entries.push(Entry {
                    kind: Kind::Sounds(sounds.len()),
                    ..Entry::held(&say_n!("{n} sound", "{n} sounds", n = sounds.len()), None)
                });
            }
            for (index, sound) in sounds.iter().enumerate() {
                let listed = vec![
                    Hop::Field("events"),
                    Hop::Index(place),
                    Hop::Field("sounds"),
                    Hop::Index(index),
                ];
                let held = Entry::held(
                    &say!("plays {sound}", sound),
                    Some(Change::of(vec![Edit::Remove(listed)])),
                );
                let line = bank.sounds.iter().position(|of| of.name == *sound);
                entries.push(Entry {
                    kind: line.map_or(Kind::Held, |sound| Kind::Sound { sound }),
                    ..held
                });
            }
            entries.extend(Entry::gives(
                tr("Add a sound"),
                structure::sounds_to_add(bank, place),
            ));
            entries.extend(event_entries(bank, &bank.events[place]));
            entries.extend(moves(bank, item));
            entries.push(Entry::does(
                tr("Remove this event"),
                structure::without_event(bank, name)?,
            ));
            Some(Form {
                title: say!("Event {name}", name),
                entries,
            })
        }
        Item::Parameter(name) => {
            let parameter = bank.parameters.iter().find(|given| given.name == *name)?;
            let to = vec![Hop::Field("parameters"), Hop::Named(name.clone())];
            let (low, high) = parameter_range(bank, parameter);
            let mut entries = vec![
                Entry::name(name),
                number(
                    tr("value at the start"),
                    way(&to, "value"),
                    parameter.value,
                    low,
                    high,
                    fine(high - low),
                ),
            ];
            for (index, binding) in bank.bindings.iter().enumerate() {
                if binding.parameter != *name {
                    continue;
                }
                let what = driven(&binding.target);
                let bound = vec![Hop::Field("bindings"), Hop::Index(index)];
                entries.push(Entry::held(
                    &say!("controls the {what}", what),
                    Some(Change::of(vec![Edit::Remove(bound.clone())])),
                ));
                // The points of the curve, as they are written.
                // The points are shown in the order in which they are written.
                // This is not always the order in which they are read.
                let curve = way(&bound, "curve");
                let point = |place: usize, part: usize| {
                    let mut to = curve.clone();
                    to.extend([Hop::Index(place), Hop::Index(part)]);
                    to
                };
                let written: Option<Vec<(f32, f32)>> =
                    (0..description.count(&steps(&curve)).unwrap_or(0))
                        .map(|place| {
                            let part = |part| {
                                description
                                    .number_at(&steps(&point(place, part)))
                                    .map(|number| number as f32)
                                    .filter(|number| number.is_finite())
                            };
                            Some((part(0)?, part(1)?))
                        })
                        .collect();
                // A curve with a point that has no valid position is left to the person who wrote the curve.
                let Some(points) = written else {
                    continue;
                };
                let (usual, floor) = usual(&binding.target);
                entries.push(Entry {
                    label: say!("curve of the {what}", what),
                    way: curve.clone(),
                    kind: Kind::Curve {
                        points: points.clone(),
                        moves: (low, high),
                        usual,
                        floor,
                    },
                    gone: None,
                });
                for (place, &(at, gives)) in points.iter().enumerate() {
                    let mut listed = curve.clone();
                    listed.push(Hop::Index(place));
                    entries.push(Entry {
                        // A curve always keeps at least one point.
                        gone: (points.len() > 1).then(|| Change::of(vec![Edit::Remove(listed)])),
                        ..number(
                            &say!("point {number}: input", number = place + 1),
                            point(place, 0),
                            at,
                            -1.0e6,
                            1.0e6,
                            fine(high - low),
                        )
                    });
                    entries.push(number(
                        &say!("point {number}: output", number = place + 1),
                        point(place, 1),
                        gives,
                        -1.0e6,
                        1.0e6,
                        fine(gives.abs().max(1.0)),
                    ));
                }
                entries.push(Entry::does(
                    tr("Add a point"),
                    structure::point_after(index, &points),
                ));
                // When the points are written in another order than the order in which the curve reads them, the points can be put in the order of the curve.
                let in_order = structure::points_in_order(index, &points);
                entries.extend(
                    in_order.map(|change| Entry::does(tr("Put the points in order"), change)),
                );
            }
            entries.extend(Entry::gives(
                tr("Add something to control"),
                structure::targets_to_add(bank, name, (low, high)),
            ));
            entries.extend(moves(bank, item));
            entries.push(Entry::does(
                tr("Remove this parameter"),
                structure::without_parameter(bank, name)?,
            ));
            Some(Form {
                title: say!("Parameter {name}", name),
                entries,
            })
        }
        Item::Sound(name) => {
            let place = bank.sounds.iter().position(|sound| sound.name == *name)?;
            let sound = &bank.sounds[place];
            let to = vec![Hop::Field("sounds"), Hop::Named(name.clone())];
            let mut entries = vec![Entry::name(name)];
            if let Some(file) = description.string_at(&steps(&way(&to, "file"))) {
                entries.push(Entry {
                    label: say!("file: {file}", file),
                    way: way(&to, "file"),
                    kind: Kind::File,
                    gone: None,
                });
            }
            entries.push(Entry {
                label: say!("shape of {name}", name),
                way: to.clone(),
                kind: Kind::Shape { sound: place },
                gone: None,
            });
            entries.push(number(
                tr("gain"),
                way(&to, "gain"),
                sound.gain,
                0.0,
                4.0,
                0.01,
            ));
            // A long sound can be decoded while it plays, and not all at once.
            // Only an Ogg Vorbis file can be decoded in this way.
            if sound.streamed || sound.data.starts_with(b"OggS") {
                entries.push(Entry {
                    label: tr("decoded while it plays").to_owned(),
                    way: way(&to, "streamed"),
                    kind: Kind::Flag(sound.streamed),
                    gone: None,
                });
            }
            let users: Vec<&str> = bank
                .events
                .iter()
                .filter(|event| event.sounds.contains(name))
                .map(|event| event.name.as_str())
                .collect();
            entries.push(Entry::held(
                &if users.is_empty() {
                    tr("played by no event").to_owned()
                } else {
                    say!("played by {events}", events = users.join(", "))
                },
                None,
            ));
            entries.extend(moves(bank, item));
            entries.push(Entry::does(
                tr("Remove this sound"),
                structure::without_sound(bank, name)?,
            ));
            Some(Form {
                title: say!("Sound {name}", name),
                entries,
            })
        }
    }
}

/// Returns a step that is small compared to `span`.
/// The step is at most one hundredth of `span`, and it is a round number.
fn fine(span: f32) -> f32 {
    if !span.is_finite() || span <= 0.0 {
        return 0.01;
    }
    // (The code adds a very small amount to the value.
    // This is for the case where the hundredth is computed as very slightly less than a hundredth.)
    10f32
        .powf(((span / 100.0).log10() + 1.0e-4).floor())
        .clamp(0.001, 100.0)
}

/// Returns the entries that move a bus, an event, a parameter or a sound one place up and one place down in its list.
/// There is no entry for a move that cannot be made: the first thing does not move up, and the last thing does not move down.
fn moves(bank: &Bank, item: &Item) -> Vec<Entry> {
    let (up, down) = match item {
        Item::Bus(_) => (tr("Move this bus up"), tr("Move this bus down")),
        Item::Event(_) => (tr("Move this event up"), tr("Move this event down")),
        Item::Parameter(_) => (tr("Move this parameter up"), tr("Move this parameter down")),
        Item::Sound(_) => (tr("Move this sound up"), tr("Move this sound down")),
        Item::Effect { .. } => (tr("Move this effect up"), tr("Move this effect down")),
    };
    [(up, true), (down, false)]
        .into_iter()
        .filter_map(|(label, up)| {
            let moved = structure::moved(bank, item, up)?;
            Some(Entry::does(label, moved))
        })
        .collect()
}

/// Returns the range of the values that the thing that a parameter controls usually takes, and the lowest value that has a meaning for this thing, if there is one.
/// The drawing of a curve shows at least this range.
fn usual(target: &BankTarget) -> ((f32, f32), Option<f32>) {
    match target {
        // A gain multiplies: 1 leaves the sound as it is, and 0 leaves nothing of it.
        BankTarget::BusGain(_) | BankTarget::EventGain(_) => ((0.0, 1.0), Some(0.0)),
        // A pitch multiplies the speed of the sound: 0.5 is one octave lower, and 2 is one octave higher.
        BankTarget::EventPitch(_) => ((0.5, 2.0), Some(0.0)),
        BankTarget::Effect { setting, .. } => (setting.range(), None),
    }
}

/// Returns the title of the form of an effect of this bus, and the entries for what can be changed in the effect.
/// Returns `None` for an effect that the studio does not know.
fn effect_entries(effect: &Effect, bus: &str, to: &[Hop]) -> Option<(String, Vec<Entry>)> {
    let seconds =
        |label: &str, field, value, high| number(label, way(to, field), value, 0.0, high, 0.001);
    let level = |label: &str, field, value| number(label, way(to, field), value, 0.0, 2.0, 0.01);
    let decibels =
        |label: &str, field, value, low, high| number(label, way(to, field), value, low, high, 0.1);
    Some(match effect {
        Effect::Filter(filter) => (
            say!("Filter of {bus}", bus),
            vec![
                named(
                    tr("kind"),
                    way(to, "kind"),
                    &FILTERS,
                    &format!("{:?}", filter.kind),
                ),
                number(
                    tr("frequency (Hz)"),
                    way(to, "frequency"),
                    filter.frequency,
                    10.0,
                    22_000.0,
                    1.0,
                ),
                number(tr("q"), way(to, "q"), filter.q, 0.1, 30.0, 0.01),
                decibels(tr("gain (dB)"), "gain_db", filter.gain_db, -24.0, 24.0),
            ],
        ),
        Effect::Delay(delay) => (
            say!("Delay of {bus}", bus),
            vec![
                seconds(tr("time (s)"), "time", delay.time, 5.0),
                number(
                    tr("feedback"),
                    way(to, "feedback"),
                    delay.feedback,
                    0.0,
                    0.99,
                    0.01,
                ),
                level(tr("dry"), "dry", delay.dry),
                level(tr("wet"), "wet", delay.wet),
            ],
        ),
        Effect::Reverb(reverb) => (
            say!("Reverb of {bus}", bus),
            vec![
                number(
                    tr("decay (s)"),
                    way(to, "decay"),
                    reverb.decay,
                    0.1,
                    30.0,
                    0.01,
                ),
                number(
                    tr("damping"),
                    way(to, "damping"),
                    reverb.damping,
                    0.0,
                    1.0,
                    0.01,
                ),
                level(tr("dry"), "dry", reverb.dry),
                level(tr("wet"), "wet", reverb.wet),
            ],
        ),
        Effect::Compressor(compressor) => (
            say!("Compressor of {bus}", bus),
            vec![
                decibels(
                    tr("threshold (dB)"),
                    "threshold_db",
                    compressor.threshold_db,
                    -60.0,
                    0.0,
                ),
                number(
                    tr("ratio"),
                    way(to, "ratio"),
                    compressor.ratio,
                    1.0,
                    20.0,
                    0.1,
                ),
                decibels(tr("knee (dB)"), "knee_db", compressor.knee_db, 0.0, 24.0),
                seconds(tr("attack (s)"), "attack", compressor.attack, 1.0),
                seconds(tr("release (s)"), "release", compressor.release, 5.0),
                decibels(
                    tr("makeup (dB)"),
                    "makeup_db",
                    compressor.makeup_db,
                    -24.0,
                    24.0,
                ),
            ],
        ),
        Effect::Limiter(limiter) => (
            say!("Limiter of {bus}", bus),
            vec![
                decibels(
                    tr("ceiling (dB)"),
                    "ceiling_db",
                    limiter.ceiling_db,
                    -24.0,
                    0.0,
                ),
                seconds(tr("release (s)"), "release", limiter.release, 5.0),
            ],
        ),
        _ => return None,
    })
}

fn event_entries(bank: &Bank, event: &BankEvent) -> Vec<Entry> {
    let to = vec![Hop::Field("events"), Hop::Named(event.name.clone())];
    let buses = bus_options(bank, true);
    let into = buses
        .iter()
        .position(|(name, written)| written.is_some() && *name == event.bus)
        .unwrap_or(0);
    let mut priorities: Vec<(String, Option<String>)> = PRIORITIES
        .iter()
        .map(|(name, _)| (words(name), Some((*name).to_owned())))
        .collect();
    let priority = PRIORITIES
        .iter()
        .position(|(_, priority)| *priority == event.priority)
        .unwrap_or_else(|| {
            // The priority is a number of its own, between two of the listed priorities.
            let number = event.priority.0.to_string();
            priorities.push((number.clone(), Some(number)));
            priorities.len() - 1
        });
    let mut entries = vec![
        Entry {
            label: tr("plays into").to_owned(),
            way: way(&to, "bus"),
            kind: Kind::Choice {
                options: buses,
                chosen: into,
            },
            gone: None,
        },
        number(tr("gain"), way(&to, "gain"), event.gain, 0.0, 4.0, 0.01),
        number(
            tr("gain variation"),
            way(&to, "gain_variation"),
            event.gain_variation,
            0.0,
            1.0,
            0.01,
        ),
        number(tr("pitch"), way(&to, "pitch"), event.pitch, 0.25, 4.0, 0.01),
        number(
            tr("pitch variation (semitones)"),
            way(&to, "pitch_variation"),
            event.pitch_variation,
            0.0,
            24.0,
            0.1,
        ),
        Entry {
            label: tr("looping").to_owned(),
            way: way(&to, "looping"),
            kind: Kind::Flag(event.looping),
            gone: None,
        },
    ];
    entries.extend(repeated_part(bank, event, &to));
    entries.extend([
        Entry {
            label: tr("priority").to_owned(),
            way: way(&to, "priority"),
            kind: Kind::Choice {
                options: priorities,
                chosen: priority,
            },
            gone: None,
        },
        Entry {
            label: tr("maximum at the same time").to_owned(),
            way: way(&to, "limit"),
            kind: Kind::Limit(event.limit),
            gone: None,
        },
        number(
            tr("fade-in time (s)"),
            way(&to, "fade_in"),
            event.fade_in,
            0.0,
            60.0,
            0.01,
        ),
        number(
            tr("fade-out time (s)"),
            way(&to, "fade_out"),
            event.fade_out,
            0.0,
            60.0,
            0.01,
        ),
    ]);

    // The distance over which the event is heard, if the event says this distance itself.
    let distance = way(&to, "attenuation");
    entries.push(Entry {
        label: tr("own attenuation by distance").to_owned(),
        way: distance.clone(),
        kind: Kind::Part {
            there: event.attenuation.is_some(),
            written: "Attenuation(min_distance: 1.0, max_distance: 100.0)".to_owned(),
        },
        gone: None,
    });
    if let Some(Attenuation {
        min_distance,
        max_distance,
        rolloff,
        far_cutoff,
        size,
    }) = event.attenuation
    {
        entries.extend([
            number(
                tr("full volume up to distance"),
                way(&distance, "min_distance"),
                min_distance,
                0.0,
                100_000.0,
                0.1,
            ),
            number(
                tr("silent from distance"),
                way(&distance, "max_distance"),
                max_distance,
                0.0,
                100_000.0,
                0.1,
            ),
            named(
                tr("volume curve"),
                way(&distance, "rolloff"),
                &ROLLOFFS,
                &format!("{rolloff:?}"),
            ),
            number(
                tr("high-frequency limit when far (Hz)"),
                way(&distance, "far_cutoff"),
                far_cutoff,
                20.0,
                20_000.0,
                1.0,
            ),
            // The size of the thing that makes the sound.
            // This size equals the distance up to which the sound is at its loudest, unless the event says a size of its own.
            // When this own size is removed, the size equals that distance again.
            Entry {
                gone: size.map(|_| Change::of(vec![Edit::Remove(way(&distance, "size"))])),
                ..number(
                    tr("size of the source"),
                    way(&distance, "size"),
                    size.unwrap_or(min_distance).max(0.0),
                    0.0,
                    100_000.0,
                    0.1,
                )
            },
        ]);
    }

    // The bus that the instances of the event also send to, if there is one.
    // This needs a bus to send to.
    let buses = bus_options(bank, false);
    if let Some((first, _)) = buses.first() {
        let send = way(&to, "send");
        entries.push(Entry {
            label: tr("also sends to another bus").to_owned(),
            way: send.clone(),
            kind: Kind::Part {
                there: event.send.is_some(),
                written: format!("Send(to: {}, gain: 0.5)", Description::string(first)),
            },
            gone: None,
        });
        if let Some((sent_to, gain)) = &event.send {
            let chosen = buses
                .iter()
                .position(|(name, _)| name == sent_to)
                .unwrap_or(0);
            entries.push(Entry {
                label: tr("send to bus").to_owned(),
                way: way(&send, "to"),
                kind: Kind::Choice {
                    options: buses,
                    chosen,
                },
                gone: None,
            });
            entries.push(number(
                tr("gain of the send"),
                way(&send, "gain"),
                *gain,
                0.0,
                4.0,
                0.01,
            ));
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bank that has one of each thing that can be changed.
    /// These things are written in more than one way.
    const TEXT: &str = r#"Bank(
    sounds: [
        Sound(name: "tone", file: "tone.wav"),
        Sound(name: "song", file: "music/song.ogg", streamed: true),
    ],
    buses: [
        Bus(
            name: "world",
            gain: 0.8,
            voice_limit: 6,
            effects: [
                Filter(kind: LowPass, frequency: 20000.0),
                Delay(),
                Reverb(decay: 2.5),
                Compressor(ratio: 8.0),
                Limiter(),
            ],
            sends: [Send(to: "room", gain: 0.3), Send(to: "hall")],
        ),
        Bus(name: "room"),
        Bus(name: "hall", output: "room"),
    ],
    parameters: [Parameter(name: "depth", value: 0.25), Parameter(name: "plain")],
    events: [
        Event(
            name: "full",
            sounds: ["tone"],
            bus: "world",
            gain: 0.5,
            looping: true,
            loop_start: 0.5,
            loop_end: 2.0,
            priority: Low,
            limit: 3,
            attenuation: Attenuation(min_distance: 2.0, max_distance: 60.0, rolloff: Inverse),
            send: Send(to: "room", gain: 0.2),
        ),
        Event(name: "bare", sounds: ["tone"], priority: 77),
    ],
    bindings: [
        Binding(parameter: "depth", target: BusGain("world"), curve: [(0.0, 1.0), (2.0, 0.7)]),
        // Written the other way round from how it is read.
        Binding(parameter: "plain", target: EventGain("full"), curve: [(1.0, 0.5), (0.0, 1.0)]),
        Binding(
            parameter: "depth",
            target: EffectSetting(bus: "world", effect: 0, setting: FilterFrequency),
            curve: [(0.0, 20000.0), (2.0, 250.0)],
        ),
    ],
)"#;

    fn read(text: &str) -> (Bank, Description) {
        // (The data starts as an Ogg file starts.
        // Nothing here reads more of the data.)
        let file = |file: &str| {
            Ok(if file.ends_with(".ogg") {
                b"OggS".to_vec()
            } else {
                Vec::new()
            })
        };
        let bank = Bank::from_description(text, file).unwrap_or_else(|error| {
            panic!("{error} in:\n{text}");
        });
        (bank, Description::new(text).unwrap())
    }

    fn form_of(item: &Item) -> Form {
        let (bank, description) = read(TEXT);
        form(&bank, &description, item).unwrap()
    }

    fn every_item() -> Vec<Item> {
        let mut items = vec![
            Item::Bus("world".to_owned()),
            Item::Bus("room".to_owned()),
            Item::Bus("hall".to_owned()),
            Item::Event("full".to_owned()),
            Item::Event("bare".to_owned()),
            Item::Parameter("depth".to_owned()),
            Item::Parameter("plain".to_owned()),
            Item::Sound("tone".to_owned()),
            Item::Sound("song".to_owned()),
        ];
        items.extend((0..5).map(|index| Item::Effect {
            bus: "world".to_owned(),
            index,
        }));
        items
    }

    /// The language changes what is read, and it changes nothing of what is written to the description.
    #[test]
    fn a_form_in_another_language_makes_the_same_changes() {
        for item in every_item() {
            let english = form_of(&item);
            let french = crate::language::speaking("fr", || form_of(&item));
            assert_ne!(english.title, "", "{item:?}");
            assert_eq!(english.entries.len(), french.entries.len(), "{item:?}");
            for (english, french) in english.entries.iter().zip(&french.entries) {
                let edits = |change: &Option<Change>| change.clone().map(|change| change.edits);
                assert_eq!(english.way, french.way, "{item:?}");
                assert_eq!(edits(&english.gone), edits(&french.gone), "{item:?}");
                if let (
                    Kind::Choice { options, chosen },
                    Kind::Choice {
                        options: others,
                        chosen: other,
                    },
                ) = (&english.kind, &french.kind)
                {
                    let written = |options: &[(String, Option<String>)]| -> Vec<Option<String>> {
                        options.iter().map(|(_, written)| written.clone()).collect()
                    };
                    assert_eq!(chosen, other, "{item:?}");
                    assert_eq!(written(options), written(others), "{item:?}");
                }
            }
        }
        let filter = Item::Effect {
            bus: "world".to_owned(),
            index: 0,
        };
        let french = crate::language::speaking("fr", || form_of(&filter));
        assert_eq!(french.title, "Filtre de world");
        let Kind::Choice { options, .. } = &entry(&french, "type").kind else {
            panic!("not a choice");
        };
        let low_pass = ("passe-bas".to_owned(), Some("LowPass".to_owned()));
        assert_eq!(options[0], low_pass);
    }

    fn labels(form: &Form) -> Vec<&str> {
        form.entries
            .iter()
            .map(|entry| entry.label.as_str())
            .collect()
    }

    fn entry<'a>(form: &'a Form, label: &str) -> &'a Entry {
        form.entries
            .iter()
            .find(|entry| entry.label == label)
            .unwrap_or_else(|| panic!("no {label} in {:?}", labels(form)))
    }

    /// Returns the entry of `form` for the value that is written at the end of `way`.
    fn entry_at<'a>(form: &'a Form, way: &[Hop]) -> &'a Entry {
        form.entries
            .iter()
            .find(|entry| entry.way == way)
            .unwrap_or_else(|| panic!("nothing at {way:?} in {:?}", labels(form)))
    }

    #[test]
    fn a_form_asks_for_what_its_item_has() {
        let bus = form_of(&Item::Bus("world".to_owned()));
        assert_eq!(bus.title, "Bus world");
        assert_eq!(
            labels(&bus),
            [
                "name",
                "plays into",
                "gain",
                "maximum voices heard",
                "gain of the send to room",
                "gain of the send to hall",
                "Add an effect",
                "Move this bus down",
                "Remove this bus",
            ]
        );
        assert_eq!(entry(&bus, "name").kind, Kind::Name("world".to_owned()));
        assert_eq!(
            entry(&bus, "gain").kind,
            Kind::Number {
                value: 0.8,
                low: 0.0,
                high: 4.0,
                step: 0.01,
                digits: 2
            }
        );
        assert_eq!(
            entry(&bus, "maximum voices heard").kind,
            Kind::Limit(Some(6))
        );
        assert_eq!(
            entry(&bus, "gain of the send to room").way,
            [
                Hop::Field("buses"),
                Hop::Named("world".to_owned()),
                Hop::Field("sends"),
                Hop::Index(0),
                Hop::Field("gain")
            ]
        );
        // A send can be removed alone.
        // The other things that can be changed cannot be removed alone.
        for entry in &bus.entries {
            assert_eq!(
                entry.gone.is_some(),
                entry.label.starts_with("gain of the send to "),
                "{}",
                entry.label
            );
        }
        assert_eq!(
            entry(&bus, "gain of the send to hall").gone,
            Some(Change::of(vec![Edit::Remove(vec![
                Hop::Field("buses"),
                Hop::Named("world".to_owned()),
                Hop::Field("sends"),
                Hop::Index(1),
            ])]))
        );
        // A bus can play into the master or into another bus.
        // The exceptions are the bus itself and the buses from which it would receive its own sound.
        // These are the buses that play into it, and the buses that it is sent to.
        let outputs = |bus: &Form| {
            let Kind::Choice { options, chosen } = &entry(bus, "plays into").kind else {
                panic!("not a choice");
            };
            let names: Vec<String> = options.iter().map(|(name, _)| name.clone()).collect();
            (names, *chosen)
        };
        assert_eq!(
            outputs(&bus),
            (vec!["master".into(), "room".into(), "hall".into()], 0)
        );
        let room = form_of(&Item::Bus("room".to_owned()));
        assert_eq!(
            labels(&room),
            [
                "name",
                "plays into",
                "gain",
                "maximum voices heard",
                "Add an effect",
                "Move this bus up",
                "Remove this bus",
            ]
        );
        assert_eq!(entry(&room, "maximum voices heard").kind, Kind::Limit(None));
        assert_eq!(outputs(&room), (vec!["master".into()], 0));
        let hall = form_of(&Item::Bus("hall".to_owned()));
        assert_eq!(outputs(&hall), (vec!["master".into(), "room".into()], 1));
        // A bus can be sent to the other buses.
        // The exceptions are the buses that it is already sent to, and the buses from which it would receive its own sound.
        let Kind::Pick(sends) = &entry(&hall, "Add a send to").kind else {
            panic!("not a pick");
        };
        let names: Vec<&str> = sends.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["room"]);
        let Kind::Pick(effects) = &entry(&room, "Add an effect").kind else {
            panic!("not a pick");
        };
        assert_eq!(effects.len(), 5);
        assert!(matches!(
            entry(&room, "Remove this bus").kind,
            Kind::Action(Change {
                then: Then::Close,
                ..
            })
        ));

        let titles: Vec<String> = (0..5)
            .map(|index| {
                form_of(&Item::Effect {
                    bus: "world".to_owned(),
                    index,
                })
                .title
            })
            .collect();
        assert_eq!(
            titles,
            [
                "Filter of world",
                "Delay of world",
                "Reverb of world",
                "Compressor of world",
                "Limiter of world"
            ]
        );
        let filter = form_of(&Item::Effect {
            bus: "world".to_owned(),
            index: 0,
        });
        assert_eq!(
            labels(&filter),
            [
                "kind",
                "frequency (Hz)",
                "q",
                "gain (dB)",
                "effect 1 of 5",
                "Move this effect down",
                "Remove this effect"
            ]
        );
        // The position of the effect among the effects of its bus, and the change that moves the effect one position up or one position down, if such a position exists.
        let world = |index: usize| Item::Effect {
            bus: "world".to_owned(),
            index,
        };
        let ends = |index: usize| -> Vec<String> {
            let form = form_of(&world(index));
            let from = labels(&form)
                .iter()
                .position(|label| label.starts_with("effect "))
                .unwrap();
            labels(&form)[from..]
                .iter()
                .map(|&label| label.to_owned())
                .collect()
        };
        assert_eq!(
            ends(2),
            [
                "effect 3 of 5",
                "Move this effect up",
                "Move this effect down",
                "Remove this effect"
            ]
        );
        assert_eq!(
            ends(4),
            ["effect 5 of 5", "Move this effect up", "Remove this effect"]
        );
        let (bank, _) = read(TEXT);
        let third = form_of(&world(2));
        assert_eq!(entry(&third, "effect 3 of 5").kind, Kind::Held);
        assert_eq!(
            entry(&third, "Move this effect up").action(),
            structure::effect_moved(&bank, "world", 2, 1).as_ref()
        );
        assert_eq!(
            entry(&third, "Move this effect down").action(),
            structure::effect_moved(&bank, "world", 2, 3).as_ref()
        );
        assert_eq!(
            entry(&third, "Move this effect down")
                .action()
                .map(|change| &change.then),
            Some(&Then::Inspect(world(3)))
        );
        // An effect that is alone on its bus stays where it is.
        let alone = TEXT.replace(
            "Bus(name: \"room\")",
            "Bus(name: \"room\", effects: [Limiter()])",
        );
        let (bank, description) = read(&alone);
        let limiter = Item::Effect {
            bus: "room".to_owned(),
            index: 0,
        };
        let limiter = form(&bank, &description, &limiter).unwrap();
        assert!(
            labels(&limiter)
                .iter()
                .all(|label| !label.starts_with("effect ") && !label.starts_with("Move ")),
            "{:?}",
            labels(&limiter)
        );
        let Kind::Choice { options, chosen } = &entry(&filter, "kind").kind else {
            panic!("not a choice");
        };
        assert_eq!(options.len(), 7);
        assert_eq!(
            options[0],
            ("low pass".to_owned(), Some("LowPass".to_owned()))
        );
        assert_eq!(*chosen, 0);
        assert!(matches!(
            entry(&filter, "frequency (Hz)").kind,
            Kind::Number {
                value: 20000.0,
                digits: 0,
                ..
            }
        ));

        let full = form_of(&Item::Event("full".to_owned()));
        assert_eq!(full.title, "Event full");
        assert_eq!(
            labels(&full),
            [
                "name",
                "plays tone",
                "Add a sound",
                "plays into",
                "gain",
                "gain variation",
                "pitch",
                "pitch variation (semitones)",
                "looping",
                "repeats from (s)",
                "goes back before the end",
                "goes back at (s)",
                "what repeats of tone",
                "priority",
                "maximum at the same time",
                "fade-in time (s)",
                "fade-out time (s)",
                "own attenuation by distance",
                "full volume up to distance",
                "silent from distance",
                "volume curve",
                "high-frequency limit when far (Hz)",
                "size of the source",
                "also sends to another bus",
                "send to bus",
                "gain of the send",
                "Move this event down",
                "Remove this event",
            ]
        );
        assert_eq!(entry(&full, "plays tone").kind, Kind::Sound { sound: 0 });
        assert_eq!(
            entry(&full, "plays tone").gone,
            Some(Change::of(vec![Edit::Remove(vec![
                Hop::Field("events"),
                Hop::Index(0),
                Hop::Field("sounds"),
                Hop::Index(0),
            ])]))
        );
        let Kind::Pick(sounds) = &entry(&full, "Add a sound").kind else {
            panic!("not a pick");
        };
        let names: Vec<&str> = sounds.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["tone", "song"]);
        let Kind::Choice { options, chosen } = &entry(&full, "plays into").kind else {
            panic!("not a choice");
        };
        // The master is written by writing nothing.
        assert_eq!(options[0], ("master".to_owned(), None));
        assert_eq!(
            options[1],
            ("world".to_owned(), Some("\"world\"".to_owned()))
        );
        assert_eq!((options.len(), *chosen), (4, 1));
        assert_eq!(entry(&full, "looping").kind, Kind::Flag(true));
        assert_eq!(
            entry(&full, "maximum at the same time").kind,
            Kind::Limit(Some(3))
        );
        assert!(matches!(
            entry(&full, "own attenuation by distance").kind,
            Kind::Part { there: true, .. }
        ));
        let Kind::Choice { options, chosen } = &entry(&full, "send to bus").kind else {
            panic!("not a choice");
        };
        // A send goes to a bus, and never to the master.
        assert_eq!((options.len(), *chosen), (3, 1));
        assert!(options.iter().all(|(_, written)| written.is_some()));

        // The form does not ask about the things that an event does not have.
        // The form asks only whether the event should have them.
        let bare = form_of(&Item::Event("bare".to_owned()));
        assert_eq!(labels(&bare).len(), 17);
        // (The sound is removed from this event, not from the first event.)
        assert_eq!(
            entry(&bare, "plays tone").gone,
            Some(Change::of(vec![Edit::Remove(vec![
                Hop::Field("events"),
                Hop::Index(1),
                Hop::Field("sounds"),
                Hop::Index(0),
            ])]))
        );
        assert!(matches!(
            entry(&bare, "own attenuation by distance").kind,
            Kind::Part { there: false, .. }
        ));
        assert!(matches!(
            entry(&bare, "also sends to another bus").kind,
            Kind::Part { there: false, .. }
        ));
        assert!(matches!(
            entry(&bare, "plays into").kind,
            Kind::Choice { chosen: 0, .. }
        ));
        // A priority that is a number of its own is one more option to choose.
        let Kind::Choice { options, chosen } = &entry(&bare, "priority").kind else {
            panic!("not a choice");
        };
        assert_eq!(options.len(), 6);
        assert_eq!(options[*chosen], ("77".to_owned(), Some("77".to_owned())));
        let Kind::Choice { options, chosen } = &entry(&full, "priority").kind else {
            panic!("not a choice");
        };
        assert_eq!((options.len(), *chosen), (5, 1));

        // A parameter: the value where it starts, the range over which its curves are drawn, and the things that it drives.
        // Each thing that it drives comes with the points of its curve.
        let depth = form_of(&Item::Parameter("depth".to_owned()));
        assert_eq!(depth.title, "Parameter depth");
        assert_eq!(
            labels(&depth),
            [
                "name",
                "value at the start",
                "controls the gain of world",
                "curve of the gain of world",
                "point 1: input",
                "point 1: output",
                "point 2: input",
                "point 2: output",
                "Add a point",
                "controls the filter frequency of world",
                "curve of the filter frequency of world",
                "point 1: input",
                "point 1: output",
                "point 2: input",
                "point 2: output",
                "Add a point",
                "Add something to control",
                "Move this parameter down",
                "Remove this parameter",
            ]
        );
        assert_eq!(
            entry(&depth, "value at the start").kind,
            Kind::Number {
                value: 0.25,
                low: 0.0,
                high: 2.0,
                step: 0.01,
                digits: 2
            }
        );
        let point = |binding, place, part| {
            vec![
                Hop::Field("bindings"),
                Hop::Index(binding),
                Hop::Field("curve"),
                Hop::Index(place),
                Hop::Index(part),
            ]
        };
        let last = entry_at(&depth, &point(2, 1, 1));
        assert_eq!(last.label, "point 2: output");
        assert!(matches!(
            last.kind,
            Kind::Number {
                value: 250.0,
                step: 1.0,
                digits: 0,
                ..
            }
        ));
        // A thing that the parameter drives can be removed.
        // A point of a curve can also be removed, through the line that says where the point is.
        assert_eq!(
            entry(&depth, "controls the filter frequency of world").gone,
            Some(Change::of(vec![Edit::Remove(vec![
                Hop::Field("bindings"),
                Hop::Index(2)
            ])]))
        );
        assert_eq!(
            entry_at(&depth, &point(0, 1, 0)).gone,
            Some(Change::of(vec![Edit::Remove(vec![
                Hop::Field("bindings"),
                Hop::Index(0),
                Hop::Field("curve"),
                Hop::Index(1),
            ])]))
        );
        assert_eq!(entry_at(&depth, &point(0, 1, 1)).gone, None);
        // Each curve is also shown as a drawing.
        // The drawing gets the points as they are written, the range that the parameter moves over, and the values that the controlled thing usually takes.
        let curve = |binding| {
            vec![
                Hop::Field("bindings"),
                Hop::Index(binding),
                Hop::Field("curve"),
            ]
        };
        let gain = entry_at(&depth, &curve(0));
        assert_eq!(gain.label, "curve of the gain of world");
        assert_eq!(
            gain.kind,
            Kind::Curve {
                points: vec![(0.0, 1.0), (2.0, 0.7)],
                moves: (0.0, 2.0),
                usual: (0.0, 1.0),
                floor: Some(0.0),
            }
        );
        assert_eq!(gain.gone, None);
        assert_eq!(
            entry_at(&depth, &curve(2)).kind,
            Kind::Curve {
                points: vec![(0.0, 20000.0), (2.0, 250.0)],
                moves: (0.0, 2.0),
                usual: (10.0, 22000.0),
                floor: None,
            }
        );
        // A place on the drawing can become one more point of the curve.
        // The point is written after the other points.
        let added = gain.point(1.5, 0.25).unwrap();
        assert_eq!(
            added,
            Change::of(vec![Edit::Add(curve(0), "(1.5, 0.25)".to_owned())])
        );
        let mut changed = Description::new(TEXT).unwrap();
        added.apply(&mut changed).unwrap();
        assert!(
            changed
                .text()
                .contains("curve: [(0.0, 1.0), (2.0, 0.7), (1.5, 0.25)]"),
            "{}",
            changed.text()
        );
        let (bank, _) = read(changed.text());
        assert_eq!(bank.bindings[0].curve.at(1.5), 0.25);
        // Something that is not a point is not added, and only the drawing of a curve adds a point.
        assert_eq!(gain.point(f32::NAN, 0.25), None);
        assert_eq!(gain.point(1.5, f32::INFINITY), None);
        assert_eq!(entry(&depth, "value at the start").point(1.5, 0.25), None);
        // A form with one more point is another form, and a form with a point at another place is the same form.
        let more = super::form(&bank, &changed, &Item::Parameter("depth".to_owned())).unwrap();
        assert!(!depth.is_like(&more));
        let (bank, moved) = read(&TEXT.replace("(2.0, 0.7)", "(1.75, 0.5)"));
        let moved = super::form(&bank, &moved, &Item::Parameter("depth".to_owned())).unwrap();
        assert!(depth.is_like(&moved));
        // The form shows a curve point by point, as the curve is written.
        // The order in which the curve is read does not matter.
        let plain = form_of(&Item::Parameter("plain".to_owned()));
        assert_eq!(
            labels(&plain),
            [
                "name",
                "value at the start",
                "controls the gain of full",
                "curve of the gain of full",
                "point 1: input",
                "point 1: output",
                "point 2: input",
                "point 2: output",
                "Add a point",
                "Put the points in order",
                "Add something to control",
                "Move this parameter up",
                "Remove this parameter",
            ]
        );
        // The order in which the curve is read can become the order in which the curve is written, when the two orders are not already the same.
        assert_eq!(
            entry(&plain, "Put the points in order").action(),
            Some(&Change::of(vec![Edit::Order(
                vec![Hop::Field("bindings"), Hop::Index(1), Hop::Field("curve")],
                vec![1, 0]
            )]))
        );
        assert!(!labels(&depth).contains(&"Put the points in order"));
        assert!(matches!(
            entry_at(&plain, &point(1, 0, 0)).kind,
            Kind::Number { value: 1.0, .. }
        ));
        assert!(matches!(
            entry_at(&plain, &point(1, 0, 1)).kind,
            Kind::Number { value: 0.5, .. }
        ));
        assert!(matches!(
            entry_at(&plain, &point(1, 1, 0)).kind,
            Kind::Number { value: 0.0, .. }
        ));
        // A curve with a single point keeps this point.
        // A curve with a point that has no valid position is left to the person who wrote the curve.
        // The only thing that can be done with such a curve is to remove it as a whole.
        let (bank, description) = read(
            &TEXT
                .replace("[(0.0, 1.0), (2.0, 0.7)]", "[(0.5, 1.0)]")
                .replace("[(1.0, 0.5), (0.0, 1.0)]", "[(1.0, 0.5), (inf, 1.0)]"),
        );
        let depth = form(&bank, &description, &Item::Parameter("depth".to_owned())).unwrap();
        assert_eq!(entry_at(&depth, &point(0, 0, 0)).gone, None);
        assert_eq!(labels(&depth).len(), 17);
        let plain = form(&bank, &description, &Item::Parameter("plain".to_owned())).unwrap();
        assert_eq!(
            labels(&plain),
            [
                "name",
                "value at the start",
                "controls the gain of full",
                "Add something to control",
                "Move this parameter up",
                "Remove this parameter",
            ]
        );
        assert!(entry(&plain, "controls the gain of full").gone.is_some());

        // A sound: the file that holds it, whether it is decoded while it plays, and the things that play it.
        // Only an Ogg Vorbis file can be decoded while it plays.
        let tone = form_of(&Item::Sound("tone".to_owned()));
        assert_eq!(tone.title, "Sound tone");
        assert_eq!(
            labels(&tone),
            [
                "name",
                "file: tone.wav",
                "shape of tone",
                "gain",
                "played by full, bare",
                "Move this sound down",
                "Remove this sound"
            ]
        );
        assert_eq!(entry(&tone, "file: tone.wav").kind, Kind::File);
        // The user can choose another file for the sound: the name of the new file is written in the place of the old name.
        let other = entry(&tone, "file: tone.wav")
            .file("deep/other \"take\".wav")
            .unwrap();
        let mut changed = Description::new(TEXT).unwrap();
        other.apply(&mut changed).unwrap();
        assert!(
            changed
                .text()
                .contains(r#"Sound(name: "tone", file: "deep/other \"take\".wav"),"#),
            "{}",
            changed.text()
        );
        assert_eq!((other.edits.len(), other.then.clone()), (1, Then::Stay));
        // Only the file of a sound takes another file.
        assert_eq!(entry(&tone, "name").file("other.wav"), None);
        assert_eq!(entry(&tone, "shape of tone").file("other.wav"), None);
        // The form has a place for the shape of the sound, and says which sound of the bank it is.
        assert_eq!(entry(&tone, "shape of tone").kind, Kind::Shape { sound: 0 });
        assert_eq!(entry(&tone, "file: tone.wav").gone, None);
        // A sound that says nothing about its gain has a gain of 1, and the form writes another one.
        let Kind::Number { value, low, .. } = entry(&tone, "gain").kind else {
            panic!("the gain is not a number");
        };
        assert_eq!((value, low), (1.0, 0.0));
        let mut changed = Description::new(TEXT).unwrap();
        let quieter = entry(&tone, "gain").number(0.27).unwrap();
        quieter.apply(&mut changed).unwrap();
        assert!(
            changed
                .text()
                .contains(r#"Sound(name: "tone", file: "tone.wav", gain: 0.27),"#),
            "{}",
            changed.text()
        );
        let song = form_of(&Item::Sound("song".to_owned()));
        assert_eq!(
            labels(&song),
            [
                "name",
                "file: music/song.ogg",
                "shape of song",
                "gain",
                "decoded while it plays",
                "played by no event",
                "Move this sound up",
                "Remove this sound"
            ]
        );
        assert_eq!(
            entry(&song, "decoded while it plays").kind,
            Kind::Flag(true)
        );
        assert_eq!(
            entry(&song, "decoded while it plays").way,
            [
                Hop::Field("sounds"),
                Hop::Named("song".to_owned()),
                Hop::Field("streamed")
            ]
        );

        // An item that is not in the bank has no form.
        let (bank, description) = read(TEXT);
        for nothing in [
            Item::Bus("moon".to_owned()),
            Item::Bus("master".to_owned()),
            Item::Event("room".to_owned()),
            Item::Parameter("full".to_owned()),
            Item::Sound("full".to_owned()),
            Item::Effect {
                bus: "world".to_owned(),
                index: 5,
            },
            Item::Effect {
                bus: "room".to_owned(),
                index: 0,
            },
            Item::Effect {
                bus: "moon".to_owned(),
                index: 0,
            },
        ] {
            assert_eq!(form(&bank, &description, &nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn a_number_is_asked_for_within_what_it_can_be_or_already_is() {
        let entry = number("gain", Vec::new(), 0.5, 0.0, 4.0, 0.01);
        assert_eq!(
            entry.kind,
            Kind::Number {
                value: 0.5,
                low: 0.0,
                high: 4.0,
                step: 0.01,
                digits: 2
            }
        );
        // A value that is already beyond the limits is not moved back inside the limits only because the form shows it.
        assert!(matches!(
            number("gain", Vec::new(), 9.0, 0.0, 4.0, 0.01).kind,
            Kind::Number {
                value: 9.0,
                low: 0.0,
                high: 9.0,
                ..
            }
        ));
        assert!(matches!(
            number("gain", Vec::new(), -2.0, 0.0, 4.0, 0.01).kind,
            Kind::Number {
                value: -2.0,
                low: -2.0,
                high: 4.0,
                ..
            }
        ));
        assert!(matches!(
            number("gain", Vec::new(), f32::NAN, 1.0, 4.0, 0.01).kind,
            Kind::Number {
                value: 1.0,
                low: 1.0,
                high: 4.0,
                ..
            }
        ));
        // The entry has as many decimals as the step has.
        for (step, digits) in [
            (1.0, 0),
            (10.0, 0),
            (0.1, 1),
            (0.01, 2),
            (0.001, 3),
            (0.25, 2),
        ] {
            assert!(
                matches!(number("", Vec::new(), 0.0, 0.0, 1.0, step).kind, Kind::Number { digits: d, .. } if d == digits),
                "{step}"
            );
        }
        // The step is small compared to the range that it moves over.
        for (span, step) in [
            (1.0, 0.01),
            (2.0, 0.01),
            (4.0, 0.01),
            (60.0, 0.1),
            (99.0, 0.1),
            (100.0, 1.0),
            (20_000.0, 100.0),
            (1.0e9, 100.0),
            (0.05, 0.001),
            (1.0e-6, 0.001),
            (0.0, 0.01),
            (-3.0, 0.01),
            (f32::NAN, 0.01),
            (f32::INFINITY, 0.01),
        ] {
            assert_eq!(fine(span), step, "{span}");
        }
    }

    #[test]
    fn an_entry_says_what_changing_it_writes() {
        let gain = number("gain", vec![Hop::Field("gain")], 0.5, 0.0, 4.0, 0.01);
        let set = |written: &str| Some(Edit::Set(vec![Hop::Field("gain")], written.to_owned()));
        let remove = Some(Edit::Remove(vec![Hop::Field("gain")]));
        assert_eq!(gain.number(0.75), set("0.75"));
        // The value is written with the decimals that are shown, and no more.
        assert_eq!(gain.number(0.123_456), set("0.12"));
        assert_eq!(gain.number(2.0), set("2.0"));
        assert_eq!(gain.number(-0.004), set("-0.0"));
        for never in [f32::NAN, f32::INFINITY] {
            assert_eq!(gain.number(never), None);
        }
        let hertz = number("f", vec![Hop::Field("gain")], 440.0, 10.0, 22_000.0, 1.0);
        assert_eq!(hertz.number(1234.56), set("1235.0"));

        let flag = Entry {
            kind: Kind::Flag(false),
            ..gain.clone()
        };
        assert_eq!(flag.flag(true), set("true"));
        assert_eq!(flag.flag(false), set("false"));
        let limit = Entry {
            kind: Kind::Limit(None),
            ..gain.clone()
        };
        assert_eq!(limit.limit(Some(8)), set("8"));
        assert_eq!(limit.limit(Some(0)), set("0"));
        assert_eq!(limit.limit(None), remove);
        let choice = Entry {
            kind: Kind::Choice {
                options: vec![
                    ("master".to_owned(), None),
                    ("world".to_owned(), Some("\"world\"".to_owned())),
                ],
                chosen: 0,
            },
            ..gain.clone()
        };
        assert_eq!(choice.choice(1), set("\"world\""));
        assert_eq!(choice.choice(0), remove);
        assert_eq!(choice.choice(2), None);
        let part = Entry {
            kind: Kind::Part {
                there: false,
                written: "Send(to: \"room\")".to_owned(),
            },
            ..gain.clone()
        };
        assert_eq!(part.part(true), set("Send(to: \"room\")"));
        assert_eq!(part.part(false), remove);

        // An entry gives an edit only for its own kind.
        assert_eq!(gain.flag(true), None);
        assert_eq!(gain.limit(Some(1)), None);
        assert_eq!(gain.choice(0), None);
        assert_eq!(gain.part(true), None);
        assert_eq!(flag.number(1.0), None);
        assert_eq!(part.flag(true), None);
        assert_eq!(limit.part(false), None);

        // The path of an edit is the path to the value of the edit.
        let way = [
            Hop::Field("buses"),
            Hop::Named("room".to_owned()),
            Hop::Index(3),
        ];
        assert_eq!(
            steps(&way),
            [Step::Field("buses"), Step::Named("room"), Step::Index(3)]
        );
    }

    #[test]
    fn a_form_is_like_another_that_asks_for_the_same_things() {
        let full = form_of(&Item::Event("full".to_owned()));
        assert!(full.is_like(&full));
        // The current values in each form do not matter.
        let changed = TEXT
            .replace("gain: 0.5,", "gain: 0.9,")
            .replace("limit: 3,", "limit: 9,");
        let (bank, description) = read(&changed);
        let other = form(&bank, &description, &Item::Event("full".to_owned())).unwrap();
        assert_ne!(other, full);
        assert!(other.is_like(&full) && full.is_like(&other));

        // A form is not like a form that asks for more things or fewer things, a form with other options to choose among, or a form of another item.
        for different in [
            TEXT.replace("            send: Send(to: \"room\", gain: 0.2),\n", ""),
            TEXT.replace(
                "Bus(name: \"room\"),",
                "Bus(name: \"room\"), Bus(name: \"more\"),",
            ),
        ] {
            assert_ne!(different, TEXT);
            let (bank, description) = read(&different);
            let other = form(&bank, &description, &Item::Event("full".to_owned())).unwrap();
            assert!(!other.is_like(&full) && !full.is_like(&other));
        }
        let bare = form_of(&Item::Event("bare".to_owned()));
        assert!(!bare.is_like(&full));
        let world = form_of(&Item::Bus("world".to_owned()));
        let room = form_of(&Item::Bus("room".to_owned()));
        assert!(!world.is_like(&room) && !room.is_like(&world));
        let entry = &full.entries[4];
        assert_eq!(entry.label, "gain");
        assert!(entry.is_like(entry));
        assert!(!entry.is_like(&full.entries[5]));
        assert!(!entry.is_like(&full.entries[8]));

        // An entry that does an action immediately is like another entry that does an action under the same label, whatever each entry does.
        // A name entry is like an entry with the same name.
        // An entry that gives things is like an entry that gives the same things.
        // An entry that can be removed is like another entry that can be removed.
        let does = |label: &str, change: Change| Entry::does(label, change);
        let nothing = Change::of(Vec::new());
        let something = Change::of(vec![Edit::Remove(vec![Hop::Field("buses")])]);
        assert!(does("Remove", nothing.clone()).is_like(&does("Remove", something.clone())));
        assert!(!does("Remove", nothing.clone()).is_like(&does("Add", nothing.clone())));
        assert!(Entry::name("a").is_like(&Entry::name("a")));
        assert!(!Entry::name("a").is_like(&Entry::name("b")));
        assert!(!Entry::name("a").is_like(&Entry::held("name", None)));
        let gives = |names: &[&str], change: &Change| {
            let things = names
                .iter()
                .map(|name| ((*name).to_owned(), change.clone()))
                .collect();
            Entry::gives("Add", things).unwrap()
        };
        assert!(gives(&["a", "b"], &nothing).is_like(&gives(&["a", "b"], &something)));
        assert!(!gives(&["a", "b"], &nothing).is_like(&gives(&["a"], &nothing)));
        assert!(!gives(&["a", "b"], &nothing).is_like(&gives(&["a", "c"], &nothing)));
        assert_eq!(Entry::gives("Add", Vec::new()), None);
        let held = Entry::held("plays a", None);
        let taken_out = Entry::held("plays a", Some(nothing.clone()));
        assert!(held.is_like(&held) && taken_out.is_like(&taken_out));
        // The shape of a sound is the same thing to show only for the same sound of the bank.
        let shape = |sound: usize| Entry {
            kind: Kind::Shape { sound },
            ..Entry::held("shape of tone", None)
        };
        assert!(shape(1).is_like(&shape(1)) && !shape(1).is_like(&shape(2)));
        assert!(!shape(1).is_like(&Entry::held("shape of tone", None)));
        assert!(!held.is_like(&taken_out) && !taken_out.is_like(&held));
        assert!(!held.is_like(&Entry::held("plays b", None)));

        // Each entry also says what it does, when the caller asks what the entry is for.
        let remove = does("Remove", something.clone());
        assert_eq!(remove.action(), Some(&something));
        assert_eq!(remove.pick(0), None);
        let add = gives(&["a", "b"], &something);
        assert_eq!(add.pick(1), Some(&something));
        assert_eq!(add.pick(2), None);
        assert_eq!(add.action(), None);
        assert_eq!(held.action(), None);
        assert_eq!(something.clone().then(Then::Close).then, Then::Close);
        assert_eq!(something.edits[0].way(), [Hop::Field("buses")]);
    }

    /// Returns the entry of `form` that is the same thing to change as `like`.
    fn same<'a>(form: &'a Form, like: &Entry) -> Option<&'a Entry> {
        form.entries
            .iter()
            .find(|entry| entry.label == like.label && entry.way == like.way)
    }

    #[test]
    fn every_entry_of_every_form_changes_what_it_says_it_does() {
        let mut changes = 0;
        for item in every_item() {
            let form = form_of(&item);
            assert!(!form.entries.is_empty(), "{item:?}");
            for entry in &form.entries {
                // Each value that the entry can be changed to, with the result that the entry must show after the change.
                let mut to: Vec<(Edit, Kind)> = Vec::new();
                match &entry.kind {
                    Kind::Number {
                        value,
                        low,
                        high,
                        step,
                        digits,
                    } => {
                        let other = if value + step <= *high {
                            value + step
                        } else {
                            value - step
                        };
                        let kind = Kind::Number {
                            value: other,
                            low: *low,
                            high: *high,
                            step: *step,
                            digits: *digits,
                        };
                        to.push((entry.number(other).unwrap(), kind));
                    }
                    Kind::Flag(on) => to.push((entry.flag(!on).unwrap(), Kind::Flag(!on))),
                    Kind::Choice { options, chosen } => {
                        for other in (0..options.len()).filter(|other| other != chosen) {
                            let kind = Kind::Choice {
                                options: options.clone(),
                                chosen: other,
                            };
                            to.push((entry.choice(other).unwrap(), kind));
                        }
                        // (A bus that receives the sound of every other bus plays into the master, and into nothing else.)
                        if options.len() == 1 {
                            continue;
                        }
                    }
                    Kind::Limit(limit) => {
                        for other in [None, Some(1), Some(64)] {
                            if other != *limit {
                                to.push((entry.limit(other).unwrap(), Kind::Limit(other)));
                            }
                        }
                    }
                    Kind::Part { there, written } => {
                        let kind = Kind::Part {
                            there: !there,
                            written: written.clone(),
                        };
                        to.push((entry.part(!there).unwrap(), kind));
                    }
                    // The changes that are done immediately are a different subject (see `crate::structure`).
                    // The drawing of a curve changes the curve through the number entries of the points of the curve.
                    Kind::Name(_)
                    | Kind::Held
                    | Kind::Sound { .. }
                    | Kind::Sounds(_)
                    | Kind::Action(_)
                    | Kind::Pick(_)
                    | Kind::Curve { .. }
                    | Kind::Shape { .. }
                    // (Another file is chosen from the files of the machine, and the session tests this.)
                    | Kind::File => continue,
                }
                assert!(!to.is_empty(), "{item:?} {}", entry.label);
                for (edit, expected) in to {
                    let said = format!("{item:?}, {}, {edit:?}", entry.label);
                    let mut description = Description::new(TEXT).unwrap();
                    edit.apply(&mut description)
                        .unwrap_or_else(|error| panic!("{said}: {error}"));
                    assert_ne!(description.text(), TEXT, "{said}");
                    // After the edit, the text of the description is a bank.
                    // In this bank, the item has the value that was asked for.
                    let (bank, description) = read(description.text());
                    let changed = super::form(&bank, &description, &item)
                        .unwrap_or_else(|| panic!("{said}: no form left"));
                    let found =
                        same(&changed, entry).unwrap_or_else(|| panic!("{said}: no entry left"));
                    match (&found.kind, &expected) {
                        (
                            Kind::Number { value: is, .. },
                            Kind::Number {
                                value: asked,
                                digits,
                                ..
                            },
                        ) => {
                            let within = 0.6 * 10f32.powi(-(*digits as i32));
                            assert!((is - asked).abs() <= within, "{said}: {is} for {asked}");
                        }
                        // When the event leaves a priority that is a number of its own, this priority is no longer an option to choose.
                        (
                            Kind::Choice {
                                options: left,
                                chosen: is,
                            },
                            Kind::Choice { options, chosen },
                        ) => {
                            assert_eq!(left[*is], options[*chosen], "{said}");
                        }
                        (is, expected) => assert_eq!(is, expected, "{said}"),
                    }
                    // Nothing else in the item has changed.
                    // (This is about the current values only.
                    // The values that a number can take depend on the curves, and the curves may be the thing that changed.)
                    let is = |kind: &Kind| match kind {
                        Kind::Number { value, .. } => format!("{value}"),
                        // (What these entries do depends on what the item is.)
                        Kind::Action(_) | Kind::Pick(_) => String::new(),
                        // (What is written when the end of a part that repeats is added depends on where the part starts.)
                        Kind::Part { there, .. } => format!("{there}"),
                        // (The drawing of a curve shows the points of the curve, and a point may be the thing that changed.)
                        Kind::Curve { .. } => String::new(),
                        other => format!("{other:?}"),
                    };
                    for (before, after) in form
                        .entries
                        .iter()
                        .filter_map(|before| Some((before, same(&changed, before)?)))
                    {
                        // (The exception is the size, which equals the distance up to which the sound is at its loudest, unless the event says a size of its own.)
                        let follows = entry.label == "full volume up to distance"
                            && before.label == "size of the source";
                        if before.label != entry.label && !follows {
                            assert_eq!(
                                is(&after.kind),
                                is(&before.kind),
                                "{said}: {}",
                                before.label
                            );
                        }
                    }
                    changes += 1;
                }
            }
        }
        assert!(changes > 100, "{changes}");
    }

    #[test]
    fn a_sound_is_as_large_as_it_is_loudest_up_to_unless_it_says() {
        let full = Item::Event("full".to_owned());
        let size = vec![
            Hop::Field("events"),
            Hop::Named("full".to_owned()),
            Hop::Field("attenuation"),
            Hop::Field("size"),
        ];
        let large = |form: &Form| match entry(form, "size of the source").kind {
            Kind::Number { value, low, .. } => {
                assert_eq!(low, 0.0);
                value
            }
            _ => panic!("not a number"),
        };
        // The event has no size of its own.
        // The size is the minimum distance of the event, and the size follows this distance.
        // There is nothing to remove.
        let (bank, mut description) = read(TEXT);
        let before = form(&bank, &description, &full).unwrap();
        assert_eq!(large(&before), 2.0);
        assert_eq!(entry(&before, "size of the source").way, size);
        assert_eq!(entry(&before, "size of the source").gone, None);
        let nearer = entry(&before, "full volume up to distance")
            .number(3.0)
            .unwrap();
        let mut followed = description.clone();
        nearer.apply(&mut followed).unwrap();
        let (bank, followed) = read(followed.text());
        assert_eq!(large(&form(&bank, &followed, &full).unwrap()), 3.0);

        // When the event gets a size of its own, the size is written with the distances of the event.
        // The event then has this size, whatever the distances are.
        let given = entry(&before, "size of the source").number(7.5).unwrap();
        assert_eq!(given, Edit::Set(size.clone(), "7.5".to_owned()));
        given.apply(&mut description).unwrap();
        assert!(
            description.text().contains(
                "Attenuation(min_distance: 2.0, max_distance: 60.0, rolloff: Inverse, size: 7.5)"
            ),
            "{}",
            description.text()
        );
        let (bank, mut description) = read(description.text());
        assert_eq!(bank.events[0].attenuation.unwrap().size, Some(7.5));
        let sized = form(&bank, &description, &full).unwrap();
        assert_eq!(large(&sized), 7.5);
        // (The form must be laid out again, because there is now something to remove.)
        assert!(!sized.is_like(&before));
        let mut nearer_still = description.clone();
        entry(&sized, "full volume up to distance")
            .number(3.0)
            .unwrap()
            .apply(&mut nearer_still)
            .unwrap();
        let (moved, nearer_still) = read(nearer_still.text());
        assert_eq!(large(&form(&moved, &nearer_still, &full).unwrap()), 7.5);
        // A size of zero is also a size of its own: a point.
        let mut point = description.clone();
        entry(&sized, "size of the source")
            .number(0.0)
            .unwrap()
            .apply(&mut point)
            .unwrap();
        let (none, point) = read(point.text());
        assert_eq!(none.events[0].attenuation.unwrap().size, Some(0.0));
        assert_eq!(large(&form(&none, &point, &full).unwrap()), 0.0);

        // When the size of its own is removed, the size equals the minimum distance again.
        // The description is again what it was before.
        let gone = entry(&sized, "size of the source").gone.clone().unwrap();
        assert_eq!(gone, Change::of(vec![Edit::Remove(size)]));
        gone.apply(&mut description).unwrap();
        assert_eq!(description.text(), TEXT);
    }

    #[test]
    fn the_sounds_of_an_event_are_under_one_line_when_there_are_many() {
        let with = |count: usize| {
            let sounds: Vec<String> = (0..count)
                .map(|index| format!("Sound(name: \"s{index}\", file: \"s.wav\")"))
                .collect();
            // The event names the sounds from the last one to the first one.
            let named: Vec<String> = (0..count).rev().map(|i| format!("\"s{i}\"")).collect();
            let (bank, description) = read(&format!(
                "Bank(sounds: [{}], events: [Event(name: \"e\", sounds: [{}])])",
                sounds.join(", "),
                named.join(", ")
            ));
            form(&bank, &description, &Item::Event("e".to_owned())).unwrap()
        };
        let few = with(MOST_SOUNDS_OPEN);
        assert_eq!(labels(&few)[1], "plays s5");
        let many = with(MOST_SOUNDS_OPEN + 1);
        assert_eq!(labels(&many)[1..3], ["7 sounds", "plays s6"]);
        assert_eq!(many.entries[1].kind, Kind::Sounds(7));
        // Each entry knows which sound of the bank it is, and each sound can be removed.
        let sounds = &many.entries[2..9];
        for (entry, sound) in sounds.iter().zip((0..7).rev()) {
            assert_eq!(entry.kind, Kind::Sound { sound });
            assert!(entry.gone.is_some());
        }
        assert_eq!(many.entries[9].label, "Add a sound");
        assert!(many.is_like(&many) && !many.is_like(&with(8)));
    }

    #[test]
    fn the_part_that_repeats_is_asked_for_when_the_event_loops() {
        let item = Item::Event("e".to_owned());
        let with = |fields: &str| {
            read(&format!(
                "Bank(sounds: [Sound(name: \"a\", file: \"a.wav\"), Sound(name: \"b\", file: \"b.wav\")], \
                 events: [Event(name: \"e\", sounds: [\"b\", \"b\"]{fields})])"
            ))
        };
        let asked = |fields: &str| -> Vec<String> {
            let (bank, description) = with(fields);
            let form = form(&bank, &description, &item).unwrap();
            let from = labels(&form).iter().position(|label| *label == "looping");
            let to = labels(&form).iter().position(|label| *label == "priority");
            let between = &labels(&form)[from.unwrap() + 1..to.unwrap()];
            between.iter().map(|label| (*label).to_owned()).collect()
        };
        let (from, back, at, shape) = (
            "repeats from (s)",
            "goes back before the end",
            "goes back at (s)",
            "what repeats of b",
        );
        assert_eq!(asked(""), [""; 0]);
        // A sound that the event has two times is drawn one time.
        assert_eq!(asked(", looping: true"), [from, back, shape]);
        assert_eq!(
            asked(", looping: true, loop_end: 3"),
            [from, back, at, shape]
        );
        // An event that no longer loops still says its part, so the part can be removed.
        assert_eq!(asked(", loop_start: 1"), [from, back, shape]);

        let (bank, mut description) = with(", looping: true, loop_start: 2.5");
        let started = form(&bank, &description, &item).unwrap();
        // Going back before the end starts one second after the start, so that the part is one that can be.
        let edit = entry(&started, back).part(true).unwrap();
        edit.apply(&mut description).unwrap();
        assert!(
            description
                .text()
                .contains("loop_start: 2.5, loop_end: 3.5")
        );
        // A place is kept to the frame.
        let to_a_frame = entry(&started, from).number(1.234_56).unwrap();
        to_a_frame.apply(&mut description).unwrap();
        assert!(
            description
                .text()
                .contains("loop_start: 1.23456, loop_end: 3.5")
        );
        // Neither end goes past the other.
        let (bank, mut description) = read(description.text());
        let both = form(&bank, &description, &item).unwrap();
        let range = |label: &str| match entry(&both, label).kind {
            Kind::Number { low, high, .. } => (low, high),
            _ => panic!("not a number"),
        };
        assert_eq!(range(from), (0.0, 3.499));
        assert_eq!(range(at), (1.235_56, 36_000.0));
        // Without its start and its end, the whole sound repeats again.
        let gone = entry(&both, from).gone.clone().unwrap();
        gone.apply(&mut description).unwrap();
        let edit = entry(&both, back).part(false).unwrap();
        edit.apply(&mut description).unwrap();
        let (bank, description) = read(description.text());
        assert_eq!(
            (bank.events[0].looping, bank.events[0].loop_region),
            (true, None)
        );
        let whole = form(&bank, &description, &item).unwrap();
        assert_eq!(entry(&whole, from).gone, None);
    }

    #[test]
    fn a_part_put_there_brings_what_it_has_to_ask() {
        let (bank, description) = read(TEXT);
        let bare = Item::Event("bare".to_owned());
        let before = form(&bank, &description, &bare).unwrap();
        let mut description = description;
        entry(&before, "own attenuation by distance")
            .part(true)
            .unwrap()
            .apply(&mut description)
            .unwrap();
        entry(&before, "also sends to another bus")
            .part(true)
            .unwrap()
            .apply(&mut description)
            .unwrap();
        assert!(description.text().contains(
            "Event(name: \"bare\", sounds: [\"tone\"], priority: 77, \
             attenuation: Attenuation(min_distance: 1.0, max_distance: 100.0), \
             send: Send(to: \"world\", gain: 0.5)),"
        ));
        let (bank, description) = read(description.text());
        let after = form(&bank, &description, &bare).unwrap();
        assert_eq!(labels(&after).len(), 24);
        assert!(!after.is_like(&before));
        assert!(matches!(
            entry(&after, "silent from distance").kind,
            Kind::Number { value: 100.0, .. }
        ));
        assert!(matches!(
            entry(&after, "gain of the send").kind,
            Kind::Number { value: 0.5, .. }
        ));
        assert!(matches!(
            entry(&after, "send to bus").kind,
            Kind::Choice { chosen: 0, .. }
        ));

        // When there is no bus to send to, the form does not ask about sending.
        let (bank, description) = read(
            r#"Bank(sounds: [Sound(name: "a", file: "a.wav")], events: [Event(name: "e", sounds: ["a"])])"#,
        );
        let alone = form(&bank, &description, &Item::Event("e".to_owned())).unwrap();
        assert_eq!(labels(&alone).len(), 15);
        assert_eq!(
            labels(&alone)[13..],
            ["own attenuation by distance", "Remove this event"]
        );
        let Kind::Choice { options, chosen } = &entry(&alone, "plays into").kind else {
            panic!("not a choice");
        };
        assert_eq!((options.len(), *chosen), (1, 0));
    }
}
