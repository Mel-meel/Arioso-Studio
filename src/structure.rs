// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module makes the changes that add something to a bank, take something out of a bank, or give something another name.
//! Each of them is a [`Change`] of the description of the bank, and the [`Change`] is made as a whole.
//! The [`Change`] also holds everything else that has to change, so that the description still describes a bank.
//! When a thing is renamed, everything that named the thing now names it by its new name.
//! When a thing is taken out, everything that led to the thing is taken out with it, or now leads to where the thing led.
//!
//! Everything is found by its place.
//! The bank is the description after it is read, so the bank has things in the same order as the description.
//!
//! [`NEW`] is the text of a description that is started here.

use std::path::{Component, Path, PathBuf};

use arioso::{Bank, BankTarget, Compressor, Delay, Description, Effect, Limiter, Reverb};

use crate::forms::{Change, Edit, Hop, Item, Then};
use crate::language::tr;
use crate::session::{MASTER, words};
use crate::{say, say_n};

/// The text of the description of a bank with nothing in it, for a description that is started here.
/// Each list of the bank is in the text, and each list is closed on its own line.
/// So a thing that is added to a list later also has its own line.
pub const NEW: &str = "\
// A sound bank, described. The files of its sounds are named from
// where this file is.
Bank(
    sounds: [
    ],
    buses: [
    ],
    events: [
    ],
    parameters: [
    ],
    bindings: [
    ],
)
";

/// Returns where the description that is started at `chosen` is written, and whether it may be written over a file that is already there.
/// Normally the description is written at `chosen`, and over the file that is there, because the user who chose an existing file was asked about it.
/// But a name that has nothing after a dot gets `.ron` added at its end, because descriptions are looked for with that ending.
/// Nobody was asked about a file that may already be there under that new name, so the description is not written over such a file.
pub fn description_at(chosen: &Path) -> (PathBuf, bool) {
    match (chosen.extension(), chosen.file_name()) {
        (None, Some(name)) => {
            let mut name = name.to_owned();
            name.push(".ron");
            (chosen.with_file_name(name), false)
        }
        _ => (chosen.to_owned(), true),
    }
}

/// The path to the item at that place in a list of the bank.
fn listed(list: &'static str, place: usize) -> Vec<Hop> {
    vec![Hop::Field(list), Hop::Index(place)]
}

/// The path `to` something, continued to a field of that thing.
fn field(mut to: Vec<Hop>, name: &'static str) -> Vec<Hop> {
    to.push(Hop::Field(name));
    to
}

/// The path `to` something, continued to the item at that place in that thing.
fn nth(mut to: Vec<Hop>, place: usize) -> Vec<Hop> {
    to.push(Hop::Index(place));
    to
}

/// Returns `base`, or `base_2`, or `base_3` and so on: the first of these names that is not in `taken`.
pub fn fresh(base: &str, taken: &[&str]) -> String {
    if !taken.contains(&base) {
        return base.to_owned();
    }
    (2..)
        .map(|count| format!("{base}_{count}"))
        .find(|name| !taken.contains(&name.as_str()))
        .expect("a free name always exists")
}

/// The note to show when something is taken out and more than the thing itself is taken out.
/// The note says what `went` with the thing, and what else there is to say (`besides`).
fn note(went: &[Option<String>], besides: Option<String>) -> Option<String> {
    let went: Vec<&str> = went.iter().flatten().map(String::as_str).collect();
    let mut said = Vec::new();
    match went.as_slice() {
        [] => {}
        [one] => said.push(say!("This also removed {what}.", what = one)),
        [most @ .., last] => said.push(say!(
            "This also removed {what} and {last}.",
            what = most.join(", "),
            last
        )),
    }
    said.extend(besides);
    if said.is_empty() {
        return None;
    }
    said.push(tr("Undo (Ctrl+Z) brings everything back.").to_owned());
    Some(said.join(" "))
}

/// The names of the buses of `bank`, and the name of the master with them.
fn bus_names(bank: &Bank) -> Vec<&str> {
    bank.buses
        .iter()
        .map(|bus| bus.name.as_str())
        .chain([MASTER])
        .collect()
}

/// Tells whether the output of the bus named `from` reaches the bus named `to`.
/// The output reaches it through what each bus between them plays into, or is sent to.
/// (A bus reaches itself.)
pub fn feeds(bank: &Bank, from: &str, to: &str) -> bool {
    let mut reached = vec![from];
    let mut next = 0;
    while let Some(&at) = reached.get(next) {
        if at == to {
            return true;
        }
        next += 1;
        let Some(bus) = bank.buses.iter().find(|bus| bus.name == at) else {
            continue;
        };
        let onwards = [bus.output.as_str()]
            .into_iter()
            .chain(bus.sends.iter().map(|(to, _)| to.as_str()));
        for onwards in onwards {
            if !reached.contains(&onwards) {
                reached.push(onwards);
            }
        }
    }
    false
}

/// The change that adds one more bus.
/// The new bus plays into the master, and has a name that no bus has.
pub fn new_bus(bank: &Bank) -> Change {
    let name = fresh("bus", &bus_names(bank));
    let written = format!("Bus(name: {})", Description::string(&name));
    Change::of(vec![Edit::Add(vec![Hop::Field("buses")], written)])
        .then(Then::Inspect(Item::Bus(name)))
}

/// The change that adds one more event.
/// The new event plays nothing yet.
pub fn new_event(bank: &Bank) -> Change {
    let taken: Vec<&str> = bank
        .events
        .iter()
        .map(|event| event.name.as_str())
        .collect();
    let name = fresh("event", &taken);
    let written = format!("Event(name: {}, sounds: [])", Description::string(&name));
    Change::of(vec![Edit::Add(vec![Hop::Field("events")], written)])
        .then(Then::Inspect(Item::Event(name)))
}

/// The change that adds one more parameter.
/// The new parameter drives nothing yet.
pub fn new_parameter(bank: &Bank) -> Change {
    let taken: Vec<&str> = bank
        .parameters
        .iter()
        .map(|parameter| parameter.name.as_str())
        .collect();
    let name = fresh("parameter", &taken);
    let written = format!(
        "Parameter(name: {}, value: 0.0)",
        Description::string(&name)
    );
    Change::of(vec![Edit::Add(vec![Hop::Field("parameters")], written)])
        .then(Then::Inspect(Item::Parameter(name)))
}

/// Returns how `file` is named from `folder`.
/// When `file` and `folder` have more in common than the root that both are under, the name is the relative path from `folder` to `file`.
/// Otherwise, the name is the whole path of `file`.
/// The parts of the name have `/` between them, whatever separator the machine uses.
/// Returns `None` for a path that is not text.
pub fn named_from(folder: &Path, file: &Path) -> Option<String> {
    // A path is made whole, and then it is read as it is written: `..` takes away the folder before it.
    let whole = |path: &Path| {
        let whole = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let mut read = PathBuf::new();
        for part in whole.components() {
            match part {
                Component::ParentDir => {
                    read.pop();
                }
                Component::CurDir => {}
                part => read.push(part),
            }
        }
        read
    };
    let (folder, file) = (whole(folder), whole(file));
    let from: Vec<Component> = folder.components().collect();
    let to: Vec<Component> = file.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let normal = |parts: &[Component]| {
        parts
            .iter()
            .all(|part| matches!(part, Component::Normal(_)))
    };
    // (A file is in a folder, so some part of the path of the file is always left.)
    if shared < 2 || shared == to.len() || !normal(&from[shared..]) || !normal(&to[shared..]) {
        return Some(file.to_str()?.replace('\\', "/"));
    }
    let mut parts: Vec<&str> = vec![".."; from.len() - shared];
    for part in &to[shared..] {
        parts.push(part.as_os_str().to_str()?);
    }
    Some(parts.join("/"))
}

/// Says that `file` has a name that cannot be written in a description.
fn not_text(file: &Path) -> String {
    say!(
        "{file} has a name that cannot be written in a description.",
        file = file.display().to_string()
    )
}

/// Returns the name of one more sound for `file`, and the edit that adds this sound to the description.
/// The sound is named after its file, or after its file and a number when that name is in `taken`.
/// The file is named from `folder`, which is the folder where the description is.
/// The name of the sound is then added to `taken`.
fn sound_for(
    file: &Path,
    folder: &Path,
    taken: &mut Vec<String>,
) -> Result<(String, Edit), String> {
    let stem = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .ok_or_else(|| not_text(file))?;
    let name = {
        let taken: Vec<&str> = taken.iter().map(String::as_str).collect();
        fresh(stem, &taken)
    };
    let from_here = named_from(folder, file).ok_or_else(|| not_text(file))?;
    let edit = Edit::Add(
        vec![Hop::Field("sounds")],
        format!(
            "Sound(name: {}, file: {})",
            Description::string(&name),
            Description::string(&from_here)
        ),
    );
    taken.push(name.clone());
    Ok((name, edit))
}

/// The change that adds one more sound for each of `files`.
/// Each sound is named after its file, or after its file and a number when that name is taken.
/// The file is named from `folder`, which is the folder where the description is.
pub fn new_sounds(bank: &Bank, folder: &Path, files: &[PathBuf]) -> Result<Change, String> {
    let mut taken: Vec<String> = bank.sounds.iter().map(|sound| sound.name.clone()).collect();
    let mut edits = Vec::new();
    for file in files {
        edits.push(sound_for(file, folder, &mut taken)?.1);
    }
    let then = match (files.len(), taken.pop()) {
        (1, Some(name)) => Then::Inspect(Item::Sound(name)),
        _ => Then::Stay,
    };
    Ok(Change::of(edits).then(then))
}

/// The place of the window where the user drops sound files (see [`dropped`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Onto {
    /// Anywhere that is not one of the other places: the files become sounds of the bank, and nothing more.
    Bank,
    /// The list of the events: the files become sounds, and one new event plays all of them.
    Events,
    /// The event with this name: the files become sounds, and this event plays them too.
    Event(String),
}

/// Returns the name of a new event that plays the sound of `file`, and maybe the sounds of files with names like it.
/// The name is the name of the file without its ending, and without the number that ends it: `step_3.wav` gives `step`.
fn event_name_for(file: &Path) -> String {
    let stem = file.file_stem().and_then(|stem| stem.to_str());
    let stem = stem.unwrap_or_default();
    let base = stem.trim_end_matches(|last: char| {
        last.is_ascii_digit() || matches!(last, '_' | '-' | ' ' | '.')
    });
    match (base.is_empty(), stem.is_empty()) {
        (false, _) => base.to_owned(),
        (true, false) => stem.to_owned(),
        (true, true) => "event".to_owned(),
    }
}

/// The change for sound files that the user drops onto the window, at the place `onto`.
///
/// `files` are the files, and `folder` is the folder where the description is.
/// `files_of` holds, for each sound of the bank, the name that the description gives to the file of the sound.
///
/// Dropped anywhere on the bank, the files become sounds, as with the button that adds sounds (see [`new_sounds`]).
/// Dropped onto the list of the events, they become sounds, and one new event plays all of them: such an event plays one of its sounds each time, so this is the way to make an event from several takes of the same sound.
/// Dropped onto an event, they become sounds, and this event plays them in addition to the sounds that it already plays.
/// In the last two cases, a file that is already the file of a sound does not become another sound: the event plays the sound that is there.
pub fn dropped(
    bank: &Bank,
    folder: &Path,
    files: &[PathBuf],
    files_of: &[String],
    onto: &Onto,
) -> Result<Change, String> {
    if *onto == Onto::Bank {
        return new_sounds(bank, folder, files);
    }
    let mut taken: Vec<String> = bank.sounds.iter().map(|sound| sound.name.clone()).collect();
    let mut edits = Vec::new();
    // The sounds that the event plays for these files, each one with the name of its file as the description writes it.
    let mut played: Vec<(String, String)> = Vec::new();
    for file in files {
        let from_here = named_from(folder, file).ok_or_else(|| not_text(file))?;
        if played.iter().any(|(_, named)| *named == from_here) {
            continue;
        }
        let there = files_of.iter().position(|named| *named == from_here);
        let name = match there.and_then(|place| bank.sounds.get(place)) {
            Some(sound) => sound.name.clone(),
            None => {
                let (name, edit) = sound_for(file, folder, &mut taken)?;
                edits.push(edit);
                name
            }
        };
        played.push((name, from_here));
    }
    let Some(first) = files.first() else {
        return Err(tr("No sound file was dropped.").to_owned());
    };
    let event = match onto {
        Onto::Event(event) => {
            let place = bank.events.iter().position(|given| given.name == *event);
            let place =
                place.ok_or_else(|| say!("This bank has no event named {event}.", event))?;
            let sounds = field(listed("events", place), "sounds");
            let new: Vec<&String> = played
                .iter()
                .map(|(name, _)| name)
                .filter(|name| !bank.events[place].sounds.contains(name))
                .collect();
            if new.is_empty() {
                return Err(say!("The event {event} already plays these sounds.", event));
            }
            for name in new {
                edits.push(Edit::Add(sounds.clone(), Description::string(name)));
            }
            event.clone()
        }
        _ => {
            let taken: Vec<&str> = bank
                .events
                .iter()
                .map(|event| event.name.as_str())
                .collect();
            let event = fresh(&event_name_for(first), &taken);
            let sounds: Vec<String> = played
                .iter()
                .map(|(name, _)| Description::string(name))
                .collect();
            edits.push(Edit::Add(
                vec![Hop::Field("events")],
                format!(
                    "Event(name: {}, sounds: [{}])",
                    Description::string(&event),
                    sounds.join(", ")
                ),
            ));
            event
        }
    };
    Ok(Change::of(edits).then(Then::Inspect(Item::Event(event))))
}

/// Tells whether a parameter that drives `target` drives something of the bus with that name.
fn of_bus(target: &BankTarget, name: &str) -> bool {
    match target {
        BankTarget::BusGain(bus) | BankTarget::Effect { bus, .. } => bus == name,
        _ => false,
    }
}

/// Tells whether a parameter that drives `target` drives something of the event with that name.
fn of_event(target: &BankTarget, name: &str) -> bool {
    match target {
        BankTarget::EventGain(event) | BankTarget::EventPitch(event) => event == name,
        _ => false,
    }
}

/// The edits that take out of `bank` the bindings that `gone` selects.
/// The last binding comes first, so that the places of the other bindings stay the same.
/// Also returns the number of these bindings.
fn without_bindings(bank: &Bank, gone: impl Fn(usize) -> bool) -> (Vec<Edit>, usize) {
    let edits: Vec<Edit> = (0..bank.bindings.len())
        .rev()
        .filter(|place| gone(*place))
        .map(|place| Edit::Remove(listed("bindings", place)))
        .collect();
    let count = edits.len();
    (edits, count)
}

/// Returns the number of bindings that are removed with a thing that they control, in words, if there are such bindings.
fn bindings_gone(count: usize) -> Option<String> {
    (count > 0).then(|| {
        say_n!(
            "{n} binding of a parameter",
            "{n} bindings of parameters",
            n = count
        )
    })
}

/// The change that gives the bank without the bus with that name.
/// Everything that played into the bus now plays into what the bus played into.
/// Everything that was sent to the bus is no longer sent to it.
/// The parameters no longer drive what they drove of the bus.
/// Returns `None` if there is no bus with that name.
pub fn without_bus(bank: &Bank, name: &str) -> Option<Change> {
    let place = bank.buses.iter().position(|bus| bus.name == name)?;
    let output = &bank.buses[place].output;
    let into = |way: Vec<Hop>| {
        if output.is_empty() {
            // The output is the master, and the description says the master by writing nothing.
            Edit::Remove(way)
        } else {
            Edit::Set(way, Description::string(output))
        }
    };
    let mut edits = Vec::new();
    let (mut moved, mut sends) = (0, 0);
    for (other, bus) in bank.buses.iter().enumerate() {
        if bus.output == name {
            edits.push(into(field(listed("buses", other), "output")));
            moved += 1;
        }
    }
    for (event, given) in bank.events.iter().enumerate() {
        if given.bus == name {
            edits.push(into(field(listed("events", event), "bus")));
            moved += 1;
        }
        if given.send.as_ref().is_some_and(|(to, _)| to == name) {
            edits.push(Edit::Remove(field(listed("events", event), "send")));
            sends += 1;
        }
    }
    // Take things out of a list from the last to the first, so that the places of the other things stay the same.
    for (other, bus) in bank.buses.iter().enumerate() {
        for send in (0..bus.sends.len()).rev() {
            if other != place && bus.sends[send].0 == name {
                let all = field(listed("buses", other), "sends");
                edits.push(Edit::Remove(nth(all, send)));
                sends += 1;
            }
        }
    }
    let (bindings, driven) =
        without_bindings(bank, |binding| of_bus(&bank.bindings[binding].target, name));
    edits.extend(bindings);
    edits.push(Edit::Remove(listed("buses", place)));
    let now = if output.is_empty() { MASTER } else { output };
    Some(Change {
        note: note(
            &[
                (sends > 0)
                    .then(|| say_n!("{n} send to this bus", "{n} sends to this bus", n = sends)),
                bindings_gone(driven),
            ],
            (moved > 0).then(|| {
                say!(
                    "The buses and the events that played into this bus now play into {now}.",
                    now
                )
            }),
        ),
        ..Change::of(edits).then(Then::Close)
    })
}

/// The change that gives the bank without the effect at that place among the effects of the bus with that name.
/// The parameters no longer drive what they drove of that effect.
/// The parameters still drive what they drive of the effects after it, and each of those effects is now one place earlier.
/// Returns `None` if there is no such effect.
pub fn without_effect(bank: &Bank, bus: &str, index: usize) -> Option<Change> {
    let place = bank.buses.iter().position(|given| given.name == bus)?;
    bank.buses[place].effects.get(index)?;
    let mut edits = Vec::new();
    let mut driven = 0;
    for (binding, given) in bank.bindings.iter().enumerate().rev() {
        let BankTarget::Effect {
            bus: of, index: at, ..
        } = &given.target
        else {
            continue;
        };
        let at = usize::from(*at);
        if of != bus || at < index {
            continue;
        }
        let bound = listed("bindings", binding);
        if at == index {
            edits.push(Edit::Remove(bound));
            driven += 1;
        } else {
            let effect = field(field(bound, "target"), "effect");
            edits.push(Edit::Set(effect, (at - 1).to_string()));
        }
    }
    let effects = field(listed("buses", place), "effects");
    edits.push(Edit::Remove(nth(effects, index)));
    Some(Change {
        note: note(&[bindings_gone(driven)], None),
        ..Change::of(edits).then(Then::Close)
    })
}

/// The change that moves the effect at the place `index`, among the effects of the bus with that name, to the place `to`.
/// The other effects stay in the order they were in.
/// The parameters still drive what they drive of each effect, because each effect is found at the place where it now is.
/// Returns `None` if there is no such effect or no such place, or if the effect is already at that place.
pub fn effect_moved(bank: &Bank, bus: &str, index: usize, to: usize) -> Option<Change> {
    let place = bank.buses.iter().position(|given| given.name == bus)?;
    let count = bank.buses[place].effects.len();
    if index >= count || to >= count || index == to {
        return None;
    }
    // For each place after the move, the place where that effect is now.
    let mut order: Vec<usize> = (0..count).collect();
    let moved = order.remove(index);
    order.insert(to, moved);
    let effects = field(listed("buses", place), "effects");
    let mut edits = vec![Edit::Order(effects, order.clone())];
    for (binding, given) in bank.bindings.iter().enumerate() {
        let BankTarget::Effect {
            bus: of, index: at, ..
        } = &given.target
        else {
            continue;
        };
        let at = usize::from(*at);
        let now = order.iter().position(|&was| was == at);
        if let Some(now) = now.filter(|&now| of == bus && now != at) {
            let effect = field(field(listed("bindings", binding), "target"), "effect");
            edits.push(Edit::Set(effect, now.to_string()));
        }
    }
    let moved = Item::Effect {
        bus: bus.to_owned(),
        index: to,
    };
    Some(Change::of(edits).then(Then::Inspect(moved)))
}

/// The change that moves a bus, an event, a parameter or a sound one place up or one place down in its list.
/// The thing moves in the description with its lines, and with the comments that are written just above it.
/// Nothing else changes, because everything in a bank finds the other things by their names.
///
/// An event, a parameter or a sound changes places with the one before it, or with the one after it.
/// A bus changes places with the bus before it or after it among the buses that play into the same bus, because this is the order that the tree of the buses shows.
/// Returns `None` if there is no such thing, if the thing is already the first or the last, and for an effect, which has its own way to move (see [`effect_moved`]).
pub fn moved(bank: &Bank, item: &Item, up: bool) -> Option<Change> {
    // The list of the thing, the place of the thing in it, and the places of the things that it can change places with, in the order of the list.
    let (list, at, among): (&'static str, usize, Vec<usize>) = match item {
        Item::Bus(name) => {
            let at = bank.buses.iter().position(|bus| bus.name == *name)?;
            let output = &bank.buses[at].output;
            let beside = bank.buses.iter().enumerate();
            let beside = beside.filter(|(_, bus)| bus.output == *output);
            ("buses", at, beside.map(|(place, _)| place).collect())
        }
        Item::Event(name) => {
            let at = bank.events.iter().position(|event| event.name == *name)?;
            ("events", at, (0..bank.events.len()).collect())
        }
        Item::Parameter(name) => {
            let found = bank.parameters.iter().position(|given| given.name == *name);
            ("parameters", found?, (0..bank.parameters.len()).collect())
        }
        Item::Sound(name) => {
            let at = bank.sounds.iter().position(|sound| sound.name == *name)?;
            ("sounds", at, (0..bank.sounds.len()).collect())
        }
        Item::Effect { .. } => return None,
    };
    let among_them = among.iter().position(|&place| place == at)?;
    let other = if up {
        *among.get(among_them.checked_sub(1)?)?
    } else {
        *among.get(among_them + 1)?
    };
    let count = match list {
        "buses" => bank.buses.len(),
        "events" => bank.events.len(),
        "parameters" => bank.parameters.len(),
        _ => bank.sounds.len(),
    };
    // For each place after the move, the place where that thing is now.
    let mut order: Vec<usize> = (0..count).collect();
    order.swap(at, other);
    Some(Change::of(vec![Edit::Order(vec![Hop::Field(list)], order)]))
}

/// The lowest gain that is written to bring a sound to the level of the others.
/// A gain of 0 would leave nothing of the sound.
const LOWEST_GAIN: f32 = 0.01;

/// The change that brings the sound on that line of the bank to the level of other sounds, when it is now `far` decibels above them.
/// `far` is below 0 for a sound that is quieter than the others.
/// Returns `None` if there is no such sound, or if no gain can do this because nothing of the sound is heard.
pub fn levelled(bank: &Bank, sound: usize, far: f32) -> Option<Change> {
    let sound = bank.sounds.get(sound)?;
    let gain = sound.gain * 10_f32.powf(-far / 20.0);
    if !gain.is_finite() || gain <= 0.0 {
        return None;
    }
    // The gain has as many decimals as its field in the form of the sound shows.
    let gain = ((gain * 100.0).round() / 100.0).max(LOWEST_GAIN);
    let to = vec![
        Hop::Field("sounds"),
        Hop::Named(sound.name.clone()),
        Hop::Field("gain"),
    ];
    Some(Change {
        note: Some(say!(
            "The gain of {sound} is now {gain:.2}.",
            sound = sound.name,
            gain
        )),
        ..Change::of(vec![Edit::Set(to, Description::number(gain))])
    })
}

/// The change that gives the bank without the event with that name, and without what the parameters drove of that event.
/// Returns `None` if there is no such event.
pub fn without_event(bank: &Bank, name: &str) -> Option<Change> {
    let place = bank.events.iter().position(|event| event.name == name)?;
    let (mut edits, driven) = without_bindings(bank, |binding| {
        of_event(&bank.bindings[binding].target, name)
    });
    edits.push(Edit::Remove(listed("events", place)));
    Some(Change {
        note: note(&[bindings_gone(driven)], None),
        ..Change::of(edits).then(Then::Close)
    })
}

/// The change that gives the bank without the parameter with that name, and without what that parameter drove.
/// Returns `None` if there is no such parameter.
pub fn without_parameter(bank: &Bank, name: &str) -> Option<Change> {
    let place = bank
        .parameters
        .iter()
        .position(|parameter| parameter.name == name)?;
    let (mut edits, driven) =
        without_bindings(bank, |binding| bank.bindings[binding].parameter == name);
    edits.push(Edit::Remove(listed("parameters", place)));
    Some(Change {
        note: note(
            &[(driven > 0).then(|| {
                say_n!(
                    "{n} binding of this parameter",
                    "{n} bindings of this parameter",
                    n = driven
                )
            })],
            None,
        ),
        ..Change::of(edits).then(Then::Close)
    })
}

/// The change that gives the bank without the sound with that name.
/// The events that played the sound no longer play it.
/// Returns `None` if there is no such sound.
pub fn without_sound(bank: &Bank, name: &str) -> Option<Change> {
    let place = bank.sounds.iter().position(|sound| sound.name == name)?;
    let mut edits = Vec::new();
    let mut events = 0;
    for (event, given) in bank.events.iter().enumerate() {
        let before = edits.len();
        for sound in (0..given.sounds.len()).rev() {
            if given.sounds[sound] == name {
                let all = field(listed("events", event), "sounds");
                edits.push(Edit::Remove(nth(all, sound)));
            }
        }
        events += usize::from(edits.len() > before);
    }
    edits.push(Edit::Remove(listed("sounds", place)));
    Some(Change {
        note: note(
            &[(events > 0)
                .then(|| say_n!("its use in {n} event", "its use in {n} events", n = events))],
            None,
        ),
        ..Change::of(edits).then(Then::Close)
    })
}

/// Every place where the name of `item` is written in the description of `bank`.
/// The first place is where the name is given, and the other places are where something else names the item.
/// Returns no place for an item that has no name of its own, or that is not in the bank.
pub fn written_at(bank: &Bank, item: &Item) -> Vec<Vec<Hop>> {
    let mut places = Vec::new();
    // The things that a parameter drives, when the thing has this name.
    let driven = |places: &mut Vec<Vec<Hop>>, of: &dyn Fn(&BankTarget) -> bool| {
        for (binding, given) in bank.bindings.iter().enumerate() {
            if !of(&given.target) {
                continue;
            }
            let target = field(listed("bindings", binding), "target");
            places.push(match given.target {
                // `EffectSetting(bus: "name", ...)`
                BankTarget::Effect { .. } => field(target, "bus"),
                // `BusGain("name")` and the targets like it: the name is the only thing inside the brackets.
                _ => nth(target, 0),
            });
        }
    };
    match item {
        Item::Bus(name) => {
            let Some(place) = bank.buses.iter().position(|bus| bus.name == *name) else {
                return places;
            };
            places.push(field(listed("buses", place), "name"));
            for (other, bus) in bank.buses.iter().enumerate() {
                if bus.output == *name {
                    places.push(field(listed("buses", other), "output"));
                }
                for (send, (to, _)) in bus.sends.iter().enumerate() {
                    if to == name {
                        let all = field(listed("buses", other), "sends");
                        places.push(field(nth(all, send), "to"));
                    }
                }
            }
            for (event, given) in bank.events.iter().enumerate() {
                if given.bus == *name {
                    places.push(field(listed("events", event), "bus"));
                }
                if given.send.as_ref().is_some_and(|(to, _)| to == name) {
                    places.push(field(field(listed("events", event), "send"), "to"));
                }
            }
            driven(&mut places, &|target| of_bus(target, name));
        }
        Item::Event(name) => {
            let Some(place) = bank.events.iter().position(|event| event.name == *name) else {
                return places;
            };
            places.push(field(listed("events", place), "name"));
            driven(&mut places, &|target| of_event(target, name));
        }
        Item::Parameter(name) => {
            let Some(place) = bank
                .parameters
                .iter()
                .position(|parameter| parameter.name == *name)
            else {
                return places;
            };
            places.push(field(listed("parameters", place), "name"));
            for (binding, given) in bank.bindings.iter().enumerate() {
                if given.parameter == *name {
                    places.push(field(listed("bindings", binding), "parameter"));
                }
            }
        }
        Item::Sound(name) => {
            let Some(place) = bank.sounds.iter().position(|sound| sound.name == *name) else {
                return places;
            };
            places.push(field(listed("sounds", place), "name"));
            for (event, given) in bank.events.iter().enumerate() {
                for (sound, played) in given.sounds.iter().enumerate() {
                    if played == name {
                        let all = field(listed("events", event), "sounds");
                        places.push(nth(all, sound));
                    }
                }
            }
        }
        Item::Effect { .. } => {}
    }
    places
}

/// The change that gives `item` the name `to`, in the bank and in everything that named `item`.
/// Returns `None`, because there is nothing to change, when `item` already has that name.
/// Refuses a name that `item` cannot have, with a message in words for the user who asked.
pub fn renamed(bank: &Bank, item: &Item, to: &str) -> Result<Option<Change>, String> {
    let to = to.trim();
    let (name, taken, now): (_, Vec<&str>, fn(String) -> Item) = match item {
        Item::Bus(name) => (name, bus_names(bank), Item::Bus),
        Item::Event(name) => (
            name,
            bank.events
                .iter()
                .map(|event| event.name.as_str())
                .collect(),
            Item::Event,
        ),
        Item::Parameter(name) => (
            name,
            bank.parameters
                .iter()
                .map(|parameter| parameter.name.as_str())
                .collect(),
            Item::Parameter,
        ),
        Item::Sound(name) => (
            name,
            bank.sounds
                .iter()
                .map(|sound| sound.name.as_str())
                .collect(),
            Item::Sound,
        ),
        Item::Effect { .. } => return Ok(None),
    };
    if to == name {
        return Ok(None);
    }
    if to.is_empty() {
        let says = match item {
            Item::Event(_) => tr("An event needs a name."),
            Item::Parameter(_) => tr("A parameter needs a name."),
            Item::Sound(_) => tr("A sound needs a name."),
            _ => tr("A bus needs a name."),
        };
        return Err(says.to_owned());
    }
    if taken.contains(&to) {
        return Err(match item {
            Item::Event(_) => say!("There is already an event named {to}.", to),
            Item::Parameter(_) => say!("There is already a parameter named {to}.", to),
            Item::Sound(_) => say!("There is already a sound named {to}.", to),
            _ => say!("There is already a bus named {to}.", to),
        });
    }
    let places = written_at(bank, item);
    if places.is_empty() {
        return Ok(None);
    }
    let written = Description::string(to);
    let edits = places
        .into_iter()
        .map(|place| Edit::Set(place, written.clone()))
        .collect();
    Ok(Some(Change {
        renamed: Some((item.clone(), to.to_owned())),
        ..Change::of(edits).then(Then::Inspect(now(to.to_owned())))
    }))
}

/// The effects that a bus can be given.
/// Each effect is as it is written when it is added: with every setting that it has, at the starting value of that setting.
fn effects() -> [(&'static str, String); 5] {
    let n = Description::number;
    let (delay, reverb) = (Delay::default(), Reverb::default());
    let (compressor, limiter) = (Compressor::default(), Limiter::default());
    [
        (
            tr("a filter"),
            "Filter(kind: LowPass, frequency: 1000.0)".to_owned(),
        ),
        (
            tr("a delay"),
            format!(
                "Delay(time: {}, feedback: {}, dry: {}, wet: {})",
                n(delay.time),
                n(delay.feedback),
                n(delay.dry),
                n(delay.wet)
            ),
        ),
        (
            tr("a reverb"),
            format!(
                "Reverb(decay: {}, damping: {}, dry: {}, wet: {})",
                n(reverb.decay),
                n(reverb.damping),
                n(reverb.dry),
                n(reverb.wet)
            ),
        ),
        (
            tr("a compressor"),
            format!(
                "Compressor(threshold_db: {}, ratio: {}, knee_db: {}, attack: {}, release: {}, \
                 makeup_db: {})",
                n(compressor.threshold_db),
                n(compressor.ratio),
                n(compressor.knee_db),
                n(compressor.attack),
                n(compressor.release),
                n(compressor.makeup_db)
            ),
        ),
        (
            tr("a limiter"),
            format!(
                "Limiter(ceiling_db: {}, release: {})",
                n(limiter.ceiling_db),
                n(limiter.release)
            ),
        ),
    ]
}

/// The effects that the bus at that place can be given.
/// Each effect is added after the effects that the bus already has.
/// Once the effect is added, the form shows that effect.
pub fn effects_to_add(bank: &Bank, place: usize) -> Vec<(String, Change)> {
    let Some(bus) = bank.buses.get(place) else {
        return Vec::new();
    };
    let all = field(listed("buses", place), "effects");
    effects()
        .into_iter()
        .map(|(called, written)| {
            let change = Change::of(vec![Edit::Add(all.clone(), written)]).then(Then::Inspect(
                Item::Effect {
                    bus: bus.name.clone(),
                    index: bus.effects.len(),
                },
            ));
            (called.to_owned(), change)
        })
        .collect()
}

/// The buses that the bus at that place can also be sent to.
/// These are the other buses, except the buses that it is already sent to, and except the buses from which it would hear itself.
pub fn sends_to_add(bank: &Bank, place: usize) -> Vec<(String, Change)> {
    let Some(bus) = bank.buses.get(place) else {
        return Vec::new();
    };
    let all = field(listed("buses", place), "sends");
    bank.buses
        .iter()
        .filter(|other| !feeds(bank, &other.name, &bus.name))
        .filter(|other| bus.sends.iter().all(|(to, _)| *to != other.name))
        .map(|other| {
            let written = format!("Send(to: {}, gain: 0.5)", Description::string(&other.name));
            (
                other.name.clone(),
                Change::of(vec![Edit::Add(all.clone(), written)]),
            )
        })
        .collect()
}

/// The sounds that the event at that place can be given to play.
/// These are all the sounds of the bank, including a sound that the event already plays.
/// The event then plays that sound more often.
pub fn sounds_to_add(bank: &Bank, place: usize) -> Vec<(String, Change)> {
    let all = field(listed("events", place), "sounds");
    bank.sounds
        .iter()
        .map(|sound| {
            (
                sound.name.clone(),
                Change::of(vec![Edit::Add(
                    all.clone(),
                    Description::string(&sound.name),
                )]),
            )
        })
        .collect()
}

/// The settings of `effect` that a parameter can drive.
/// Each setting comes with its name as it is written, and with its value.
fn settings(effect: &Effect) -> Vec<(&'static str, f32)> {
    match effect {
        Effect::Filter(filter) => vec![
            ("FilterFrequency", filter.frequency),
            ("FilterQ", filter.q),
            ("FilterGainDb", filter.gain_db),
        ],
        Effect::Delay(delay) => vec![
            ("DelayTime", delay.time),
            ("DelayFeedback", delay.feedback),
            ("DelayDry", delay.dry),
            ("DelayWet", delay.wet),
        ],
        Effect::Reverb(reverb) => vec![
            ("ReverbDecay", reverb.decay),
            ("ReverbDamping", reverb.damping),
            ("ReverbDry", reverb.dry),
            ("ReverbWet", reverb.wet),
        ],
        Effect::Compressor(compressor) => vec![
            ("CompressorThresholdDb", compressor.threshold_db),
            ("CompressorRatio", compressor.ratio),
            ("CompressorKneeDb", compressor.knee_db),
            ("CompressorAttack", compressor.attack),
            ("CompressorRelease", compressor.release),
            ("CompressorMakeupDb", compressor.makeup_db),
        ],
        Effect::Limiter(limiter) => vec![
            ("LimiterCeilingDb", limiter.ceiling_db),
            ("LimiterRelease", limiter.release),
        ],
        // An effect that the engine got later.
        _ => Vec::new(),
    }
}

/// The things that the parameter with that name can be made to drive, and that it does not drive yet.
/// These are the gain of each bus, the gain and the pitch of each event, and each setting of each effect.
/// Each thing is driven by a curve drawn over `range`, which is the range that the parameter moves over.
/// The curve leaves the thing as it is, and the user then gives the curve the shape that is wanted.
pub fn targets_to_add(bank: &Bank, name: &str, range: (f32, f32)) -> Vec<(String, Change)> {
    let n = Description::number;
    let drives: Vec<&BankTarget> = bank
        .bindings
        .iter()
        .filter(|binding| binding.parameter == name)
        .map(|binding| &binding.target)
        .collect();
    let mut targets = Vec::new();
    let mut target = |called: String, written: String, is: f32| {
        let written = format!(
            "Binding(parameter: {}, target: {written}, curve: [({}, {}), ({}, {})])",
            Description::string(name),
            n(range.0),
            n(is),
            n(range.1),
            n(is)
        );
        targets.push((
            called,
            Change::of(vec![Edit::Add(vec![Hop::Field("bindings")], written)]),
        ));
    };
    for bus in &bank.buses {
        let quoted = Description::string(&bus.name);
        if !drives.contains(&&BankTarget::BusGain(bus.name.clone())) {
            target(
                say!("the gain of {bus}", bus = bus.name),
                format!("BusGain({quoted})"),
                1.0,
            );
        }
    }
    for event in &bank.events {
        let quoted = Description::string(&event.name);
        if !drives.contains(&&BankTarget::EventGain(event.name.clone())) {
            target(
                say!("the gain of {event}", event = event.name),
                format!("EventGain({quoted})"),
                1.0,
            );
        }
        if !drives.contains(&&BankTarget::EventPitch(event.name.clone())) {
            target(
                say!("the pitch of {event}", event = event.name),
                format!("EventPitch({quoted})"),
                1.0,
            );
        }
    }
    for bus in &bank.buses {
        let quoted = Description::string(&bus.name);
        for (index, effect) in bus.effects.iter().enumerate() {
            // Which effect of its bus it is, when the bus has more than one effect of the same kind and they must be distinguished.
            let alike = bus
                .effects
                .iter()
                .filter(|other| std::mem::discriminant(*other) == std::mem::discriminant(effect))
                .count();
            for (setting, is) in settings(effect) {
                let driven = drives.iter().any(|target| {
                    matches!(target, BankTarget::Effect { bus: of, index: at, setting: which }
                        if *of == bus.name
                            && usize::from(*at) == index
                            && format!("{which:?}") == setting)
                });
                if driven {
                    continue;
                }
                let setting_said = words(setting);
                let called = if alike > 1 {
                    say!(
                        "the {setting} of {bus}, effect {number}",
                        setting = setting_said,
                        bus = bus.name,
                        number = index + 1
                    )
                } else {
                    say!(
                        "the {setting} of {bus}",
                        setting = setting_said,
                        bus = bus.name
                    )
                };
                target(
                    called,
                    format!("EffectSetting(bus: {quoted}, effect: {index}, setting: {setting})"),
                    is,
                );
            }
        }
    }
    targets
}

/// A number with only the decimals that mean something.
fn tidy(number: f32) -> f32 {
    ((f64::from(number) * 1.0e4).round() / 1.0e4) as f32
}

/// The change that adds one more point to the curve of the binding at that place.
/// `points` are the points of the curve as they are written.
/// The new point comes after the point that is the furthest along.
/// The distance from that point to the new point is the same as the distance between the other points.
/// The new point gives the same value as that point, so the curve keeps the shape that it has.
pub fn point_after(binding: usize, points: &[(f32, f32)]) -> Change {
    let finite = || points.iter().filter(|(at, _)| at.is_finite());
    let last = finite().copied().max_by(|a, b| a.0.total_cmp(&b.0));
    let first = finite().map(|(at, _)| *at).min_by(f32::total_cmp);
    let (at, gives) = match (first, last) {
        (Some(first), Some((last, gives))) => {
            let apart = (last - first) / (points.len().max(2) - 1) as f32;
            (last + if apart > 0.0 { apart } else { 1.0 }, gives)
        }
        _ => (0.0, 1.0),
    };
    let gives = if gives.is_finite() { gives } else { 1.0 };
    let written = format!(
        "({}, {})",
        Description::number(tidy(at)),
        Description::number(gives)
    );
    let curve = field(listed("bindings", binding), "curve");
    Change::of(vec![Edit::Add(curve, written)])
}

/// The change that puts the points of the curve of the binding at that place in the order that the curve reads them in.
/// `points` are the points as they are written.
/// The points are ordered by their position, and the points that are at the same position stay in the order they were in.
/// Returns `None` if the points are already written in that order.
pub fn points_in_order(binding: usize, points: &[(f32, f32)]) -> Option<Change> {
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|&a, &b| points[a].0.total_cmp(&points[b].0));
    if order.iter().enumerate().all(|(place, &was)| place == was) {
        return None;
    }
    let curve = field(listed("bindings", binding), "curve");
    Some(Change::of(vec![Edit::Order(curve, order)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forms::{self, Kind};
    use arioso::{AudioEngine, Clip, Setting, encode_wav};

    #[test]
    fn a_sound_is_brought_to_the_level_of_the_others_by_its_gain() {
        let text = r#"Bank(sounds: [
            Sound(name: "loud", file: "a.wav"),
            Sound(name: "weak", file: "b.wav", gain: 0.5),
            Sound(name: "none", file: "c.wav", gain: 0.0),
        ])"#;
        let bank = Bank::from_description(text, |_| Ok(Vec::new())).unwrap();
        let gain = |sound: usize, far: f32| {
            let change = levelled(&bank, sound, far)?;
            let mut changed = Description::new(text).unwrap();
            for edit in &change.edits {
                edit.apply(&mut changed).unwrap();
            }
            let made = Bank::from_description(changed.text(), |_| Ok(Vec::new())).unwrap();
            Some((made.sounds[sound].gain, change.note.unwrap()))
        };
        let said = |name: &str, gain: &str| format!("The gain of {name} is now {gain}.");
        assert_eq!(gain(0, 11.5), Some((0.27, said("loud", "0.27"))));
        // The gain that the sound already has is counted.
        assert_eq!(gain(1, -12.0), Some((1.99, said("weak", "1.99"))));
        // The gain never becomes 0, because the sound would be gone.
        assert_eq!(gain(0, 70.0), Some((0.01, said("loud", "0.01"))));
        // Nothing can be done for a sound that is not heard at all, or that is not there.
        assert_eq!(gain(2, -20.0), None);
        assert_eq!(gain(1, f32::NEG_INFINITY), None);
        assert_eq!(gain(7, 1.0), None);
    }

    /// A bank where each thing is named by another thing.
    const TEXT: &str = r#"Bank(
    sounds: [
        Sound(name: "tone", file: "tone.wav"),
        Sound(name: "step", file: "steps/step.wav"),
    ],
    buses: [
        // Everything out of doors.
        Bus(
            name: "world",
            effects: [Filter(kind: LowPass, frequency: 20000.0), Delay(), Reverb(decay: 2.5)],
            sends: [Send(to: "room", gain: 0.3), Send(to: "hall")],
        ),
        Bus(name: "room"),
        Bus(name: "hall", output: "room"),
        Bus(name: "attic", output: "hall", sends: [Send(to: "world")]),
    ],
    parameters: [Parameter(name: "depth", value: 0.25), Parameter(name: "plain")],
    events: [
        Event(name: "call", sounds: ["tone", "step", "tone"], bus: "hall", send: Send(to: "room")),
        Event(name: "walk", sounds: ["step"], bus: "room", send: Send(to: "hall", gain: 0.2)),
        Event(name: "hum", sounds: ["tone"], looping: true),
    ],
    bindings: [
        Binding(parameter: "depth", target: BusGain("room"), curve: [(0.0, 1.0), (2.0, 0.7)]),
        Binding(parameter: "plain", target: EventGain("call"), curve: [(1.0, 0.5), (0.0, 1.0)]),
        Binding(
            parameter: "depth",
            target: EffectSetting(bus: "world", effect: 2, setting: ReverbWet),
            curve: [(0.0, 0.2), (2.0, 0.9)],
        ),
        Binding(parameter: "depth", target: EventPitch("call"), curve: [(0.0, 1.0)]),
        Binding(
            parameter: "plain",
            target: EffectSetting(bus: "world", effect: 0, setting: FilterFrequency),
            curve: [(0.0, 20000.0), (1.0, 300.0)],
        ),
        Binding(
            parameter: "plain",
            target: EffectSetting(bus: "world", effect: 1, setting: DelayWet),
            curve: [(0.0, 0.0), (1.0, 0.5)],
        ),
    ],
)
"#;

    fn tone() -> Vec<u8> {
        encode_wav(&Clip {
            samples: (0..800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect(),
            sample_rate: 8000,
            channels: 1,
        })
    }

    /// The bank that `text` describes.
    /// An engine loads this bank: each name in it leads to something, and what drives a setting drives a setting that its effect has.
    fn loaded(text: &str) -> Bank {
        let bank = Bank::from_description(text, |_| Ok(tone()))
            .unwrap_or_else(|error| panic!("{error} in:\n{text}"));
        AudioEngine::offline(48_000)
            .load_bank(&bank)
            .unwrap_or_else(|error| panic!("{error} in:\n{text}"));
        bank
    }

    fn bank() -> Bank {
        loaded(TEXT)
    }

    /// The text that `text` becomes after `change` is made to it, and the bank that this text describes.
    fn made_to(text: &str, change: &Change) -> (String, Bank) {
        let mut description = Description::new(text).unwrap();
        change
            .apply(&mut description)
            .unwrap_or_else(|error| panic!("{error} making {change:?}"));
        let bank = loaded(description.text());
        (description.into_text(), bank)
    }

    fn made(change: &Change) -> (String, Bank) {
        made_to(TEXT, change)
    }

    /// `TEXT` with `old` replaced by `new`.
    /// `old` is in `TEXT` exactly one time.
    fn with(old: &str, new: &str) -> String {
        assert_eq!(TEXT.matches(old).count(), 1, "{old}");
        TEXT.replace(old, new)
    }

    fn names<'a, T: 'a>(
        of: impl IntoIterator<Item = &'a T>,
        name: fn(&T) -> &String,
    ) -> Vec<&'a str> {
        of.into_iter().map(|one| name(one).as_str()).collect()
    }

    #[test]
    fn a_bank_that_is_started_has_nothing_in_it_and_a_line_for_each_thing_added() {
        let empty = loaded(NEW);
        assert!(empty.sounds.is_empty() && empty.buses.is_empty());
        assert!(empty.events.is_empty() && empty.parameters.is_empty());
        assert!(empty.bindings.is_empty());

        let (text, bank) = made_to(NEW, &new_bus(&empty));
        let (text, bank) = made_to(&text, &new_bus(&bank));
        let files = ["/games/owl/sounds/hoot.wav", "/games/owl/wind.ogg"].map(PathBuf::from);
        let sounds = new_sounds(&bank, Path::new("/games/owl"), &files).unwrap();
        let (text, bank) = made_to(&text, &sounds);
        let (text, bank) = made_to(&text, &new_event(&bank));
        let (text, bank) = made_to(&text, &new_parameter(&bank));
        let given = |things: Vec<(String, Change)>, which: &str| {
            let found = things.iter().find(|(name, _)| name == which);
            found
                .unwrap_or_else(|| panic!("no {which} in {:?}", names(&things, |thing| &thing.0)))
                .1
                .clone()
        };
        let (text, bank) = made_to(&text, &given(effects_to_add(&bank, 0), "a delay"));
        let (text, bank) = made_to(&text, &given(sends_to_add(&bank, 0), "bus_2"));
        let (text, bank) = made_to(&text, &given(sounds_to_add(&bank, 0), "hoot"));
        let (text, bank) = made_to(&text, &given(sounds_to_add(&bank, 0), "wind"));
        let drive = given(
            targets_to_add(&bank, "parameter", (0.0, 1.0)),
            "the gain of bus",
        );
        let (text, bank) = made_to(&text, &drive);
        assert_eq!(
            text,
            r#"// A sound bank, described. The files of its sounds are named from
// where this file is.
Bank(
    sounds: [
        Sound(name: "hoot", file: "sounds/hoot.wav"),
        Sound(name: "wind", file: "wind.ogg"),
    ],
    buses: [
        Bus(name: "bus", effects: [Delay(time: 0.25, feedback: 0.4, dry: 1.0, wet: 0.5)], sends: [Send(to: "bus_2", gain: 0.5)]),
        Bus(name: "bus_2"),
    ],
    events: [
        Event(name: "event", sounds: ["hoot", "wind"]),
    ],
    parameters: [
        Parameter(name: "parameter", value: 0.0),
    ],
    bindings: [
        Binding(parameter: "parameter", target: BusGain("bus"), curve: [(0.0, 1.0), (1.0, 1.0)]),
    ],
)
"#
        );

        // When these things are taken out again, the description is as it was at the start.
        // The lists are still there for the things that are added next.
        let (text, bank) = made_to(&text, &without_parameter(&bank, "parameter").unwrap());
        let (text, bank) = made_to(&text, &without_event(&bank, "event").unwrap());
        let (text, bank) = made_to(&text, &without_sound(&bank, "wind").unwrap());
        let (text, bank) = made_to(&text, &without_sound(&bank, "hoot").unwrap());
        let (text, bank) = made_to(&text, &without_bus(&bank, "bus").unwrap());
        let (text, _) = made_to(&text, &without_bus(&bank, "bus_2").unwrap());
        assert_eq!(text, NEW);
    }

    #[test]
    fn a_description_is_started_under_the_name_that_was_chosen() {
        let at = |chosen: &str| description_at(Path::new(chosen));
        let is = |path: &str, over: bool| (PathBuf::from(path), over);
        // The description is written at the chosen place, over the file that is there, because the user was asked about that.
        assert_eq!(at("/games/owl/bank.ron"), is("/games/owl/bank.ron", true));
        assert_eq!(at("owl.bank.txt"), is("owl.bank.txt", true));
        // When the name does not say what kind of file it is, the description gets the name that descriptions are looked for with.
        // The description is then written over nothing.
        assert_eq!(at("/games/owl/bank"), is("/games/owl/bank.ron", false));
        assert_eq!(at("bank"), is("bank.ron", false));
        assert_eq!(at("/games/owl.d/bank"), is("/games/owl.d/bank.ron", false));
        assert_eq!(at(".owl"), is(".owl.ron", false));
        // A path with no name at all is not turned into a name.
        assert_eq!(at("/"), is("/", true));
        assert_eq!(at(".."), is("..", true));
    }

    #[test]
    fn a_name_that_is_taken_is_given_a_number() {
        assert_eq!(fresh("bus", &[]), "bus");
        assert_eq!(fresh("bus", &["world", "bus_2"]), "bus");
        assert_eq!(fresh("bus", &["bus"]), "bus_2");
        assert_eq!(fresh("bus", &["bus_3", "bus", "bus_2"]), "bus_4");
        assert_eq!(fresh("", &[""]), "_2");
    }

    #[test]
    fn a_bus_feeds_those_it_plays_into_or_is_sent_to() {
        let bank = bank();
        // A bus reaches another bus through the bus that it plays into, through a bus that it is sent to, and through both, one after the other.
        // A bus always reaches itself.
        for (from, to) in [
            ("hall", "room"),
            ("attic", "hall"),
            ("attic", "room"),
            ("world", "room"),
            ("world", "hall"),
            ("attic", "world"),
            ("room", "room"),
            ("moon", "moon"),
            // Every bus reaches the master.
            ("room", ""),
            ("attic", ""),
        ] {
            assert!(feeds(&bank, from, to), "{from} to {to}");
        }
        for (from, to) in [
            ("room", "hall"),
            ("room", "world"),
            ("hall", "attic"),
            ("world", "attic"),
            ("hall", "world"),
            ("moon", "room"),
            ("room", "moon"),
        ] {
            assert!(!feeds(&bank, from, to), "{from} to {to}");
        }
        // Buses that feed one another are in a bank that would not load.
        // The function goes around such a loop only one time.
        let round = Bank::from_description(
            r#"Bank(buses: [Bus(name: "a", output: "b"), Bus(name: "b", sends: [Send(to: "a")])])"#,
            |_| Ok(Vec::new()),
        )
        .unwrap();
        assert!(feeds(&round, "a", "b") && feeds(&round, "b", "a"));
        assert!(!feeds(&round, "a", "c"));
    }

    #[test]
    fn something_new_is_added_under_a_name_of_its_own() {
        let bank = bank();
        let bus = new_bus(&bank);
        assert_eq!(bus.then, Then::Inspect(Item::Bus("bus".to_owned())));
        assert_eq!((&bus.note, &bus.renamed), (&None, &None));
        let (text, added) = made(&bus);
        // The new one is after the others, on its own line, like the others.
        assert_eq!(
            text,
            with(
                "sends: [Send(to: \"world\")]),\n",
                "sends: [Send(to: \"world\")]),\n        Bus(name: \"bus\"),\n"
            )
        );
        assert_eq!(added.buses.len(), 5);
        assert_eq!(
            (added.buses[4].name.as_str(), added.buses[4].output.as_str()),
            ("bus", "")
        );
        // And one more bus, with another name.
        let second = new_bus(&added);
        assert_eq!(second.then, Then::Inspect(Item::Bus("bus_2".to_owned())));
        let (_, added) = made_to(&text, &second);
        assert_eq!(
            names(&added.buses, |bus| &bus.name),
            ["world", "room", "hall", "attic", "bus", "bus_2"]
        );

        let event = new_event(&bank);
        assert_eq!(event.then, Then::Inspect(Item::Event("event".to_owned())));
        let (text, added) = made(&event);
        assert_eq!(
            text,
            with(
                "looping: true),\n",
                "looping: true),\n        Event(name: \"event\", sounds: []),\n"
            )
        );
        assert_eq!(added.events[3].name, "event");
        assert!(added.events[3].sounds.is_empty());
        assert_eq!(
            new_event(&added).then,
            Then::Inspect(Item::Event("event_2".to_owned()))
        );

        let parameter = new_parameter(&bank);
        assert_eq!(
            parameter.then,
            Then::Inspect(Item::Parameter("parameter".to_owned()))
        );
        let (text, added) = made(&parameter);
        assert_eq!(
            text,
            with(
                "Parameter(name: \"plain\")]",
                "Parameter(name: \"plain\"), Parameter(name: \"parameter\", value: 0.0)]"
            )
        );
        assert_eq!(added.parameters[2].value, 0.0);
        assert_eq!(
            new_parameter(&added).then,
            Then::Inspect(Item::Parameter("parameter_2".to_owned()))
        );

        // The name of the master counts as the name of a bus too.
        // When the bank has nothing of that kind yet, the bank has one after the change.
        let (_, alone) = made_to("Bank()", &new_bus(&loaded("Bank()")));
        assert_eq!(names(&alone.buses, |bus| &bus.name), ["bus"]);
        let (_, alone) = made_to("Bank()", &new_event(&loaded("Bank()")));
        assert_eq!(names(&alone.events, |event| &event.name), ["event"]);
        let (_, alone) = made_to("Bank()", &new_parameter(&loaded("Bank()")));
        assert_eq!(alone.parameters.len(), 1);
    }

    #[test]
    fn a_file_is_named_from_where_the_description_is() {
        for (folder, file, named) in [
            ("/games/demo", "/games/demo/tone.wav", "tone.wav"),
            (
                "/games/demo",
                "/games/demo/steps/a/step.wav",
                "steps/a/step.wav",
            ),
            ("/games/demo", "/games/tone.wav", "../tone.wav"),
            (
                "/games/demo/banks",
                "/games/shared/audio/tone.wav",
                "../../shared/audio/tone.wav",
            ),
            ("/games/demo/", "/games/demo/tone.wav", "tone.wav"),
            // When the two have nothing in common except the root, the file is named by its whole path.
            ("/games/demo", "/sounds/tone.wav", "/sounds/tone.wav"),
            ("/games", "/tone.wav", "/tone.wav"),
            ("/", "/games/tone.wav", "/games/tone.wav"),
            ("/games/demo", "/games/demo", "/games/demo"),
            ("/games/demo", "/games", "/games"),
            // A path can go up and down again on its way.
            (
                "/games/demo",
                "/games/demo/../audio/./tone.wav",
                "../audio/tone.wav",
            ),
            ("/games/old/../demo", "/games/demo/tone.wav", "tone.wav"),
            (
                "/games/demo",
                "/games/demo/a/../../../tone.wav",
                "/tone.wav",
            ),
        ] {
            assert_eq!(
                named_from(Path::new(folder), Path::new(file)).as_deref(),
                Some(named),
                "{file} from {folder}"
            );
        }
        // A path that is not given whole is made whole from the folder where the studio is.
        assert_eq!(
            named_from(Path::new("demo"), Path::new("demo/audio/tone.wav")).as_deref(),
            Some("audio/tone.wav")
        );
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let odd = Path::new("/games/demo").join(std::ffi::OsStr::from_bytes(b"t\xffne.wav"));
            assert_eq!(named_from(Path::new("/games/demo"), &odd), None);
            assert_eq!(named_from(Path::new("/sounds"), &odd), None);
            let error = new_sounds(&bank(), Path::new("/games/demo"), &[odd]).unwrap_err();
            assert!(
                error.ends_with("cannot be written in a description."),
                "{error}"
            );
        }
    }

    #[test]
    fn sounds_are_added_from_their_files() {
        let bank = bank();
        let folder = Path::new("/games/demo");
        let files = [
            folder.join("steps/step.wav"),
            folder.join("audio/Door \"Creak\".ogg"),
            PathBuf::from("/games/shared/tone.wav"),
            folder.join("other/step.WAV"),
        ];
        let sounds = new_sounds(&bank, folder, &files).unwrap();
        // Several sounds are added: the form stays where it is.
        assert_eq!(sounds.then, Then::Stay);
        let (text, added) = made(&sounds);
        assert_eq!(
            text,
            with(
                "file: \"steps/step.wav\"),\n",
                "file: \"steps/step.wav\"),\n        \
                 Sound(name: \"step_2\", file: \"steps/step.wav\"),\n        \
                 Sound(name: \"Door \\\"Creak\\\"\", file: \"audio/Door \\\"Creak\\\".ogg\"),\n        \
                 Sound(name: \"tone_2\", file: \"../shared/tone.wav\"),\n        \
                 Sound(name: \"step_3\", file: \"other/step.WAV\"),\n"
            )
        );
        assert_eq!(
            names(&added.sounds, |sound| &sound.name),
            [
                "tone",
                "step",
                "step_2",
                "Door \"Creak\"",
                "tone_2",
                "step_3"
            ]
        );
        assert!(added.sounds.iter().all(|sound| !sound.streamed));

        // One sound is added: the form shows that sound.
        let one = new_sounds(&bank, folder, &files[2..3]).unwrap();
        assert_eq!(one.then, Then::Inspect(Item::Sound("tone_2".to_owned())));
        assert_eq!(one.edits.len(), 1);
        let none = new_sounds(&bank, folder, &[]).unwrap();
        assert_eq!((none.edits.len(), &none.then), (0, &Then::Stay));
        // A file that has no name to give does not become a sound.
        let error = new_sounds(&bank, folder, &[PathBuf::from("/")]).unwrap_err();
        assert!(error.starts_with("/ has a name that cannot"), "{error}");
    }

    /// What each binding of `bank` is about, in a few words: its parameter and the thing that it drives.
    fn bound(bank: &Bank) -> Vec<String> {
        bank.bindings
            .iter()
            .map(|binding| match &binding.target {
                BankTarget::BusGain(bus) => format!("{} gain {bus}", binding.parameter),
                BankTarget::EventGain(event) => format!("{} gain {event}", binding.parameter),
                BankTarget::EventPitch(event) => format!("{} pitch {event}", binding.parameter),
                BankTarget::Effect {
                    bus,
                    index,
                    setting,
                } => format!("{} {setting:?} {bus} {index}", binding.parameter),
            })
            .collect()
    }

    const BOUND: [&str; 6] = [
        "depth gain room",
        "plain gain call",
        "depth ReverbWet world 2",
        "depth pitch call",
        "plain FilterFrequency world 0",
        "plain DelayWet world 1",
    ];

    #[test]
    fn a_bus_is_taken_out_with_what_led_to_it() {
        let bank = bank();
        assert_eq!(bound(&bank), BOUND);

        // A bus that plays into another bus: everything that played into the first bus now plays into the other bus, and what was sent to the first bus is no longer sent.
        let hall = without_bus(&bank, "hall").unwrap();
        assert_eq!(hall.then, Then::Close);
        assert_eq!(
            hall.note.as_deref(),
            Some(
                "This also removed 2 sends to this bus. \
                 The buses and the events that played into this bus now play into room. \
                 Undo (Ctrl+Z) brings everything back."
            )
        );
        let (text, left) = made(&hall);
        assert_eq!(
            names(&left.buses, |bus| &bus.name),
            ["world", "room", "attic"]
        );
        assert_eq!(left.buses[2].output, "room");
        assert_eq!(left.buses[0].sends, [("room".to_owned(), 0.3)]);
        assert_eq!(left.buses[2].sends, [("world".to_owned(), 1.0)]);
        assert_eq!(left.events[0].bus, "room");
        assert_eq!(left.events[0].send, Some(("room".to_owned(), 1.0)));
        assert_eq!(
            (left.events[1].bus.as_str(), &left.events[1].send),
            ("room", &None)
        );
        assert_eq!(bound(&left), BOUND);
        assert!(!text.contains("hall"), "{text}");
        // The rest of the text is as it was written.
        assert!(text.contains("// Everything out of doors."));
        assert!(text.contains("sends: [Send(to: \"room\", gain: 0.3)],\n"));
        assert!(text.contains("Event(name: \"walk\", sounds: [\"step\"], bus: \"room\"),\n"));

        // A bus that plays into the master: the description says the master by writing nothing.
        // And the parameters no longer drive what they drove of this bus.
        let room = without_bus(&bank, "room").unwrap();
        assert_eq!(
            room.note.as_deref(),
            Some(
                "This also removed 2 sends to this bus and 1 binding of a parameter. \
                 The buses and the events that played into this bus now play into master. \
                 Undo (Ctrl+Z) brings everything back."
            )
        );
        let (text, left) = made(&room);
        assert_eq!(
            names(&left.buses, |bus| &bus.name),
            ["world", "hall", "attic"]
        );
        assert_eq!(left.buses[1].output, "");
        assert_eq!(left.buses[0].sends, [("hall".to_owned(), 1.0)]);
        assert_eq!(
            (left.events[0].bus.as_str(), &left.events[0].send),
            ("hall", &None)
        );
        assert_eq!(left.events[1].bus, "");
        assert_eq!(left.events[1].send, Some(("hall".to_owned(), 0.2)));
        assert_eq!(bound(&left), BOUND[1..]);
        assert!(!text.contains("room"), "{text}");
        assert!(text.contains("        Bus(name: \"hall\"),\n"));

        // A bus with effects that parameters drive: nothing of that is left.
        // And nothing played into this bus.
        let world = without_bus(&bank, "world").unwrap();
        assert_eq!(
            world.note.as_deref(),
            Some(
                "This also removed 1 send to this bus and 3 bindings of parameters. \
                 Undo (Ctrl+Z) brings everything back."
            )
        );
        let (text, left) = made(&world);
        assert_eq!(
            names(&left.buses, |bus| &bus.name),
            ["room", "hall", "attic"]
        );
        assert!(left.buses[2].sends.is_empty());
        assert_eq!(bound(&left), [BOUND[0], BOUND[1], BOUND[3]]);
        assert!(
            !text.contains("world") && !text.contains("out of doors"),
            "{text}"
        );

        // A bus that nothing leads to is taken out alone, and there is no note.
        let attic = without_bus(&bank, "attic").unwrap();
        assert_eq!(attic.note, None);
        assert_eq!(attic.edits.len(), 1);
        let (text, _) = made(&attic);
        assert_eq!(
            text,
            with(
                "        Bus(name: \"attic\", output: \"hall\", sends: [Send(to: \"world\")]),\n",
                ""
            )
        );
        // A bus that another bus is sent to two times: after the change, neither of the two sends is left.
        // The second send says how much is sent, as the engine has it.
        let twice = TEXT.replace(
            "Send(to: \"hall\")],",
            "Send(to: \"hall\"), Send(to: \"room\", gain: 0.5), Send(to: \"hall\", gain: 0.1)],",
        );
        assert_ne!(twice, TEXT);
        let (_, left) = made_to(&twice, &without_bus(&loaded(&twice), "room").unwrap());
        assert_eq!(
            left.buses[0].sends,
            [("hall".to_owned(), 1.0), ("hall".to_owned(), 0.1)]
        );
        let (_, left) = made_to(&twice, &without_bus(&loaded(&twice), "hall").unwrap());
        assert_eq!(
            left.buses[0].sends,
            [("room".to_owned(), 0.3), ("room".to_owned(), 0.5)]
        );

        assert_eq!(without_bus(&bank, "moon"), None);
        assert_eq!(without_bus(&bank, "master"), None);
        assert_eq!(without_bus(&bank, "call"), None);
    }

    #[test]
    fn an_effect_is_taken_out_and_those_after_it_are_still_driven() {
        let bank = bank();
        // The first effect: what drove it is gone, and what drove the other effects drives them at the places where they are now.
        let filter = without_effect(&bank, "world", 0).unwrap();
        assert_eq!(filter.then, Then::Close);
        assert_eq!(
            filter.note.as_deref(),
            Some(
                "This also removed 1 binding of a parameter. Undo (Ctrl+Z) brings everything back."
            )
        );
        let (text, left) = made(&filter);
        assert_eq!(left.buses[0].effects.len(), 2);
        assert!(matches!(left.buses[0].effects[0], Effect::Delay(_)));
        assert_eq!(
            bound(&left),
            [
                BOUND[0],
                BOUND[1],
                "depth ReverbWet world 1",
                BOUND[3],
                "plain DelayWet world 0"
            ]
        );
        assert!(
            text.contains("effects: [Delay(), Reverb(decay: 2.5)],"),
            "{text}"
        );

        // The effect in the middle.
        let delay = without_effect(&bank, "world", 1).unwrap();
        let (_, left) = made(&delay);
        assert!(matches!(left.buses[0].effects[1], Effect::Reverb(_)));
        assert_eq!(
            bound(&left),
            [
                BOUND[0],
                BOUND[1],
                "depth ReverbWet world 1",
                BOUND[3],
                BOUND[4]
            ]
        );

        // The last effect: the other effects are where they were.
        let reverb = without_effect(&bank, "world", 2).unwrap();
        let (_, left) = made(&reverb);
        assert_eq!(
            bound(&left),
            [BOUND[0], BOUND[1], BOUND[3], BOUND[4], BOUND[5]]
        );

        // An effect that nothing drives.
        // And the effects of another bus are a separate case.
        let other = TEXT.replace(
            "Bus(name: \"room\")",
            "Bus(name: \"room\", effects: [Limiter(), Delay()])",
        );
        let limiter = without_effect(&loaded(&other), "room", 0).unwrap();
        assert_eq!(limiter.note, None);
        assert_eq!(limiter.edits.len(), 1);
        let (text, left) = made_to(&other, &limiter);
        assert!(
            text.contains("Bus(name: \"room\", effects: [Delay()]),"),
            "{text}"
        );
        assert_eq!(bound(&left), BOUND);

        assert_eq!(without_effect(&bank, "world", 3), None);
        assert_eq!(without_effect(&bank, "room", 0), None);
        assert_eq!(without_effect(&bank, "moon", 0), None);
    }

    #[test]
    fn an_event_a_parameter_or_a_sound_is_taken_out_with_what_led_to_it() {
        let bank = bank();
        let call = without_event(&bank, "call").unwrap();
        assert_eq!(call.then, Then::Close);
        assert_eq!(
            call.note.as_deref(),
            Some(
                "This also removed 2 bindings of parameters. Undo (Ctrl+Z) brings everything back."
            )
        );
        let (text, left) = made(&call);
        assert_eq!(names(&left.events, |event| &event.name), ["walk", "hum"]);
        assert_eq!(bound(&left), [BOUND[0], BOUND[2], BOUND[4], BOUND[5]]);
        assert!(!text.contains("call"), "{text}");
        let hum = without_event(&bank, "hum").unwrap();
        assert_eq!((hum.note.as_deref(), hum.edits.len()), (None, 1));
        assert_eq!(made(&hum).1.events.len(), 2);
        assert_eq!(without_event(&bank, "room"), None);

        let depth = without_parameter(&bank, "depth").unwrap();
        assert_eq!(depth.then, Then::Close);
        assert_eq!(
            depth.note.as_deref(),
            Some(
                "This also removed 3 bindings of this parameter. \
                 Undo (Ctrl+Z) brings everything back."
            )
        );
        let (text, left) = made(&depth);
        assert_eq!(
            names(&left.parameters, |parameter| &parameter.name),
            ["plain"]
        );
        assert_eq!(bound(&left), [BOUND[1], BOUND[4], BOUND[5]]);
        assert!(!text.contains("depth"), "{text}");
        assert_eq!(without_parameter(&bank, "call"), None);
        // A parameter that drives nothing.
        let idle = TEXT.replace(
            "Parameter(name: \"plain\")",
            "Parameter(name: \"plain\"), Parameter(name: \"idle\")",
        );
        let gone = without_parameter(&loaded(&idle), "idle").unwrap();
        assert_eq!((gone.note.as_deref(), gone.edits.len()), (None, 1));
        assert_eq!(made_to(&idle, &gone).0, TEXT);

        // A sound: the events that played the sound no longer play it, however many times each event played it.
        // An event can be left with nothing to play.
        let tone = without_sound(&bank, "tone").unwrap();
        assert_eq!(tone.then, Then::Close);
        assert_eq!(
            tone.note.as_deref(),
            Some("This also removed its use in 2 events. Undo (Ctrl+Z) brings everything back.")
        );
        let (text, left) = made(&tone);
        assert_eq!(names(&left.sounds, |sound| &sound.name), ["step"]);
        assert_eq!(left.events[0].sounds, ["step"]);
        assert_eq!(left.events[1].sounds, ["step"]);
        assert!(left.events[2].sounds.is_empty());
        assert!(!text.contains("tone"), "{text}");
        let step = without_sound(&bank, "step").unwrap();
        assert_eq!(
            step.note.as_deref(),
            Some("This also removed its use in 2 events. Undo (Ctrl+Z) brings everything back.")
        );
        let (_, left) = made(&step);
        assert_eq!(left.events[0].sounds, ["tone", "tone"]);
        assert!(left.events[1].sounds.is_empty());
        let unused = TEXT
            .replace("\"step\", \"tone\"]", "\"tone\"]")
            .replace("sounds: [\"step\"]", "sounds: [\"tone\"]");
        let step = without_sound(&loaded(&unused), "step").unwrap();
        assert_eq!((step.note.as_deref(), step.edits.len()), (None, 1));
        let once = TEXT.replace("sounds: [\"step\"]", "sounds: []");
        assert_eq!(
            without_sound(&loaded(&once), "step")
                .unwrap()
                .note
                .as_deref(),
            Some("This also removed its use in 1 event. Undo (Ctrl+Z) brings everything back.")
        );
        assert_eq!(without_sound(&bank, "call"), None);
    }

    /// Every item of the bank that has a name.
    fn named_items() -> Vec<Item> {
        let bank = bank();
        let mut items = Vec::new();
        items.extend(bank.buses.iter().map(|bus| Item::Bus(bus.name.clone())));
        items.extend(
            bank.events
                .iter()
                .map(|event| Item::Event(event.name.clone())),
        );
        items.extend(
            bank.parameters
                .iter()
                .map(|parameter| Item::Parameter(parameter.name.clone())),
        );
        items.extend(
            bank.sounds
                .iter()
                .map(|sound| Item::Sound(sound.name.clone())),
        );
        items
    }

    #[test]
    fn what_is_renamed_is_named_so_by_whatever_named_it() {
        let bank = bank();
        let items = named_items();
        assert_eq!(items.len(), 11);
        for item in &items {
            let (Item::Bus(name) | Item::Event(name) | Item::Parameter(name) | Item::Sound(name)) =
                item
            else {
                unreachable!();
            };
            let change = renamed(&bank, item, " zenith\t")
                .unwrap()
                .unwrap_or_else(|| panic!("{item:?} is not renamed"));
            assert_eq!(
                change.renamed,
                Some((item.clone(), "zenith".to_owned())),
                "{name}"
            );
            assert_eq!(change.note, None);
            let Then::Inspect(now) = &change.then else {
                panic!("{item:?} is not what the form is of");
            };
            assert_eq!(
                std::mem::discriminant(now),
                std::mem::discriminant(item),
                "{name}"
            );
            assert!(format!("{now:?}").contains("\"zenith\""), "{now:?}");

            let (text, called) = made(&change);
            // The old name is written nowhere, the new name is written wherever the old name was, and nothing else in the text has changed...
            let (old, new) = (format!("\"{name}\""), "\"zenith\"");
            assert!(TEXT.contains(&old), "{name}");
            assert_eq!(text, TEXT.replace(&old, new), "{name}");
            assert_eq!(change.edits.len(), TEXT.matches(&old).count(), "{name}");
            // ...and the bank is the same bank, except for the name.
            assert_eq!(
                format!("{called:?}").replace(new, &old),
                format!("{bank:?}"),
                "{name}"
            );
            // And the name is changed back.
            let back = renamed(&called, now, name).unwrap().unwrap();
            assert_eq!(made_to(&text, &back).0, TEXT, "{name}");
        }

        // A name that the item cannot have is refused, with a message in words.
        // The name that the item already has makes no change.
        let world = Item::Bus("world".to_owned());
        assert_eq!(renamed(&bank, &world, "world"), Ok(None));
        assert_eq!(renamed(&bank, &world, "  world "), Ok(None));
        for (item, to, why) in [
            (&world, "", "A bus needs a name."),
            (&world, " \t ", "A bus needs a name."),
            (&world, "room", "There is already a bus named room."),
            (&world, "master", "There is already a bus named master."),
            (
                &Item::Event("call".to_owned()),
                "hum",
                "There is already an event named hum.",
            ),
            (
                &Item::Event("call".to_owned()),
                "",
                "An event needs a name.",
            ),
            (
                &Item::Parameter("depth".to_owned()),
                "plain",
                "There is already a parameter named plain.",
            ),
            (
                &Item::Sound("tone".to_owned()),
                "step",
                "There is already a sound named step.",
            ),
        ] {
            assert_eq!(
                renamed(&bank, item, to),
                Err(why.to_owned()),
                "{item:?} {to:?}"
            );
        }
        // A name that a thing of another kind has is still free: each kind of thing has its own names.
        assert!(renamed(&bank, &world, "call").unwrap().is_some());
        assert!(
            renamed(&bank, &Item::Event("call".to_owned()), "master")
                .unwrap()
                .is_some()
        );
        // A thing that is not in the bank, or that has no name, is not renamed.
        assert_eq!(
            renamed(&bank, &Item::Bus("moon".to_owned()), "sun"),
            Ok(None)
        );
        assert_eq!(
            renamed(&bank, &Item::Sound("call".to_owned()), "cry"),
            Ok(None)
        );
        let effect = Item::Effect {
            bus: "world".to_owned(),
            index: 0,
        };
        assert_eq!(renamed(&bank, &effect, "sun"), Ok(None));
        assert!(written_at(&bank, &effect).is_empty());
        assert!(written_at(&bank, &Item::Event("moon".to_owned())).is_empty());
        assert!(written_at(&bank, &Item::Parameter("moon".to_owned())).is_empty());
    }

    #[test]
    fn a_bus_is_given_effects_and_sends_and_an_event_sounds() {
        let bank = bank();
        let effects = effects_to_add(&bank, 0);
        let called: Vec<&str> = effects.iter().map(|(called, _)| called.as_str()).collect();
        assert_eq!(
            called,
            [
                "a filter",
                "a delay",
                "a reverb",
                "a compressor",
                "a limiter"
            ]
        );
        for (place, (called, change)) in effects.iter().enumerate() {
            // The effect is added after the effects that the bus has, and the form shows the new effect.
            assert_eq!(
                change.then,
                Then::Inspect(Item::Effect {
                    bus: "world".to_owned(),
                    index: 3
                })
            );
            let (text, added) = made(change);
            assert_eq!(added.buses[0].effects.len(), 4, "{called}");
            let is = match added.buses[0].effects[3] {
                Effect::Filter(_) => 0,
                Effect::Delay(_) => 1,
                Effect::Reverb(_) => 2,
                Effect::Compressor(_) => 3,
                Effect::Limiter(_) => 4,
                _ => 5,
            };
            assert_eq!(is, place, "{called}");
            assert_eq!(bound(&added), BOUND);
            // The effect is written with its starting values.
            // These are the values that the effect has when nothing is written.
            let plain = [
                "Filter()",
                "Delay()",
                "Reverb()",
                "Compressor()",
                "Limiter()",
            ][place];
            let Edit::Add(_, written) = &change.edits[0] else {
                panic!("not an addition");
            };
            assert!(
                text.contains(&format!("Reverb(decay: 2.5), {written}],")),
                "{text}"
            );
            if place > 0 {
                let unwritten = loaded(&text.replace(written, plain));
                assert_eq!(
                    unwritten.buses[0].effects[3], added.buses[0].effects[3],
                    "{called}"
                );
            }
        }
        // Added to a bus that has no effect: the effect is the first effect of the bus.
        let (called, first) = &effects_to_add(&bank, 1)[2];
        assert_eq!(called, "a reverb");
        assert_eq!(
            first.then,
            Then::Inspect(Item::Effect {
                bus: "room".to_owned(),
                index: 0
            })
        );
        let (text, added) = made(first);
        assert!(matches!(added.buses[1].effects[..], [Effect::Reverb(_)]));
        assert!(
            text.contains("Bus(name: \"room\", effects: [Reverb(decay: "),
            "{text}"
        );
        assert!(effects_to_add(&bank, 4).is_empty());

        // A bus can be sent to the other buses, except the buses that it is already sent to.
        let to = |place| -> Vec<String> {
            sends_to_add(&bank, place)
                .into_iter()
                .map(|(to, _)| to)
                .collect()
        };
        // ...and except the buses from which it would hear itself: `world` is sent to `room`, `hall` plays into `room`, and `attic` plays into `hall`.
        assert!(to(0).is_empty());
        assert!(to(1).is_empty());
        assert_eq!(to(2), ["room"]);
        assert_eq!(to(3), ["room", "hall"]);
        assert!(to(4).is_empty());
        let apart = loaded(&TEXT.replace(", sends: [Send(to: \"world\")]", ""));
        let to = |place| -> Vec<String> {
            sends_to_add(&apart, place)
                .into_iter()
                .map(|(to, _)| to)
                .collect()
        };
        assert_eq!(to(0), ["attic"]);
        assert!(to(1).is_empty());
        assert_eq!(to(2), ["room"]);
        assert_eq!(to(3), ["world", "room", "hall"]);
        let (_, send) = &sends_to_add(&bank, 3)[0];
        assert_eq!(send.then, Then::Stay);
        let (text, added) = made(send);
        assert_eq!(
            added.buses[3].sends,
            [("world".to_owned(), 1.0), ("room".to_owned(), 0.5)]
        );
        assert!(
            text.contains("sends: [Send(to: \"world\"), Send(to: \"room\", gain: 0.5)]),"),
            "{text}"
        );
        let (_, first) = &sends_to_add(&bank, 2)[0];
        assert_eq!(made(first).1.buses[2].sends, [("room".to_owned(), 0.5)]);

        // Any sound of the bank, including a sound that the event already plays.
        let sounds = sounds_to_add(&bank, 1);
        let called: Vec<&str> = sounds.iter().map(|(called, _)| called.as_str()).collect();
        assert_eq!(called, ["tone", "step"]);
        assert_eq!(made(&sounds[0].1).1.events[1].sounds, ["step", "tone"]);
        assert_eq!(made(&sounds[1].1).1.events[1].sounds, ["step", "step"]);
        assert_eq!(sounds[1].1.then, Then::Stay);
        assert_eq!(
            made(&sounds_to_add(&bank, 0)[1].1).1.events[0].sounds,
            ["tone", "step", "tone", "step"]
        );
    }

    #[test]
    fn a_parameter_is_given_things_to_drive_that_it_leaves_as_they_are() {
        let bank = bank();
        let targets = targets_to_add(&bank, "plain", (0.0, 1.0));
        let called: Vec<&str> = targets.iter().map(|(called, _)| called.as_str()).collect();
        assert_eq!(
            called,
            [
                "the gain of world",
                "the gain of room",
                "the gain of hall",
                "the gain of attic",
                // (The parameter already drives that one for `call`.)
                "the pitch of call",
                "the gain of walk",
                "the pitch of walk",
                "the gain of hum",
                "the pitch of hum",
                "the filter q of world",
                "the filter gain db of world",
                "the delay time of world",
                "the delay feedback of world",
                "the delay dry of world",
                "the reverb decay of world",
                "the reverb damping of world",
                "the reverb dry of world",
                "the reverb wet of world",
            ]
        );
        for (called, change) in &targets {
            assert_eq!(change.then, Then::Stay);
            let (text, added) = made(change);
            assert_eq!(added.bindings.len(), 7, "{called}");
            assert_eq!(bound(&added)[..6], BOUND, "{called}");
            let binding = &added.bindings[6];
            assert_eq!(binding.parameter, "plain");
            // The curve goes over the range that the parameter moves over.
            // The curve is flat, at the value that the thing has without the curve.
            let points = binding.curve.points();
            assert_eq!(points.len(), 2, "{called}");
            assert_eq!((points[0].0, points[1].0), (0.0, 1.0), "{called}");
            assert_eq!(points[0].1, points[1].1, "{called}");
            let world = &bank.buses[0].effects;
            let is = match &binding.target {
                BankTarget::Effect {
                    index: 0, setting, ..
                } => {
                    let Effect::Filter(filter) = world[0] else {
                        panic!("not a filter");
                    };
                    match setting {
                        Setting::FilterQ => filter.q,
                        Setting::FilterGainDb => filter.gain_db,
                        _ => panic!("{setting:?} is no setting of a filter left to drive"),
                    }
                }
                BankTarget::Effect {
                    index: 2,
                    setting: Setting::ReverbDecay,
                    ..
                } => 2.5,
                BankTarget::Effect { index: 1 | 2, .. } => points[0].1,
                BankTarget::Effect { .. } => panic!("{called}: an effect there is not"),
                _ => 1.0,
            };
            assert_eq!(points[0].1, is, "{called}");
            // The new one is on its own line, after the others.
            assert!(
                text.ends_with(")])),\n    ],\n)\n") || text.ends_with("),\n    ],\n)\n"),
                "{text}"
            );
            assert!(
                text.contains("\n        Binding(parameter: \"plain\", target: "),
                "{text}"
            );
        }
        // The name that the choice has is what the parameter is then said to drive.
        let (_, added) = made(&targets[10].1);
        assert_eq!(
            format!("the {}", crate::session::driven(&added.bindings[6].target)),
            targets[10].0
        );

        // The curve goes over another range.
        // And two effects of the same kind are distinguished.
        let two = TEXT
            .replace(
                "Delay(), Reverb(decay: 2.5)]",
                "Delay(), Filter(kind: Peak)]",
            )
            .replace(
                "effect: 2, setting: ReverbWet",
                "effect: 2, setting: FilterQ",
            );
        let bank = loaded(&two);
        let targets = targets_to_add(&bank, "depth", (-2.0, 8.5));
        let called: Vec<&str> = targets.iter().map(|(called, _)| called.as_str()).collect();
        assert_eq!(
            called[8..],
            [
                "the filter frequency of world, effect 1",
                "the filter q of world, effect 1",
                "the filter gain db of world, effect 1",
                "the delay time of world",
                "the delay feedback of world",
                "the delay dry of world",
                "the delay wet of world",
                "the filter frequency of world, effect 3",
                "the filter gain db of world, effect 3",
            ]
        );
        let (_, added) = made_to(&two, &targets[15].1);
        let binding = &added.bindings[6];
        assert_eq!(
            binding.target,
            BankTarget::Effect {
                bus: "world".to_owned(),
                index: 2,
                setting: Setting::FilterFrequency
            }
        );
        assert_eq!(binding.curve.points(), [(-2.0, 1000.0), (8.5, 1000.0)]);
        // A parameter that is not in the bank can drive everything that there is.
        // A parameter in a bank with nothing in it can drive nothing.
        assert_eq!(targets_to_add(&bank, "moon", (0.0, 1.0)).len(), 20);
        assert!(targets_to_add(&loaded("Bank()"), "depth", (0.0, 1.0)).is_empty());
    }

    #[test]
    fn an_effect_is_put_elsewhere_and_each_is_still_driven() {
        let bank = bank();
        let kinds = |bank: &Bank| -> Vec<&'static str> {
            let said = |effect: &Effect| match effect {
                Effect::Filter(_) => "filter",
                Effect::Delay(_) => "delay",
                Effect::Reverb(_) => "reverb",
                _ => "other",
            };
            bank.buses[0].effects.iter().map(said).collect()
        };
        assert_eq!(kinds(&bank), ["filter", "delay", "reverb"]);
        let moved = |index: usize, to: usize| effect_moved(&bank, "world", index, to).unwrap();
        let at = |index: usize| {
            Then::Inspect(Item::Effect {
                bus: "world".to_owned(),
                index,
            })
        };

        // The first effect is moved to the last place.
        // The two other effects are each one place earlier.
        // What drove each of the three effects still drives it at the place where it now is.
        let last = moved(0, 2);
        assert_eq!(last.then, at(2));
        assert_eq!((&last.note, &last.renamed), (&None, &None));
        let (text, now) = made(&last);
        assert_eq!(kinds(&now), ["delay", "reverb", "filter"]);
        assert_eq!(
            bound(&now),
            [
                BOUND[0],
                BOUND[1],
                "depth ReverbWet world 1",
                BOUND[3],
                "plain FilterFrequency world 2",
                "plain DelayWet world 0"
            ]
        );
        assert_eq!(
            text,
            with(
                "[Filter(kind: LowPass, frequency: 20000.0), Delay(), Reverb(decay: 2.5)]",
                "[Delay(), Reverb(decay: 2.5), Filter(kind: LowPass, frequency: 20000.0)]"
            )
            .replace(
                "effect: 2, setting: ReverbWet",
                "effect: 1, setting: ReverbWet"
            )
            .replace(
                "effect: 0, setting: FilterFrequency",
                "effect: 2, setting: FilterFrequency"
            )
            .replace(
                "effect: 1, setting: DelayWet",
                "effect: 0, setting: DelayWet"
            )
        );
        // When the effect is put back, everything is as it was written.
        let back = effect_moved(&now, "world", 2, 0).unwrap();
        assert_eq!(back.then, at(0));
        assert_eq!(made_to(&text, &back).0, TEXT);

        // The last effect is moved to the first place.
        let (_, now) = made(&moved(2, 0));
        assert_eq!(kinds(&now), ["reverb", "filter", "delay"]);
        assert_eq!(
            bound(&now),
            [
                BOUND[0],
                BOUND[1],
                "depth ReverbWet world 0",
                BOUND[3],
                "plain FilterFrequency world 1",
                "plain DelayWet world 2"
            ]
        );

        // One place up, or one place down: only two effects have moved, and only what drives these two effects is written again.
        let down = moved(0, 1);
        assert_eq!(down.then, at(1));
        assert_eq!(down.edits.len(), 3);
        let (_, now) = made(&down);
        assert_eq!(kinds(&now), ["delay", "filter", "reverb"]);
        assert_eq!(
            bound(&now),
            [
                BOUND[0],
                BOUND[1],
                BOUND[2],
                BOUND[3],
                "plain FilterFrequency world 1",
                "plain DelayWet world 0"
            ]
        );
        let up = moved(2, 1);
        assert_eq!(up.edits.len(), 3);
        let (_, now) = made(&up);
        assert_eq!(kinds(&now), ["filter", "reverb", "delay"]);
        assert_eq!(
            bound(&now),
            [
                BOUND[0],
                BOUND[1],
                "depth ReverbWet world 1",
                BOUND[3],
                BOUND[4],
                "plain DelayWet world 2"
            ]
        );
        assert_eq!(made(&moved(1, 2)).0, made(&up).0);

        // The effects of another bus are a separate case.
        let other = TEXT.replace(
            "Bus(name: \"room\")",
            "Bus(name: \"room\", effects: [Limiter(), Delay()])",
        );
        let limiter = effect_moved(&loaded(&other), "room", 0, 1).unwrap();
        assert_eq!(limiter.edits.len(), 1);
        let (text, now) = made_to(&other, &limiter);
        assert!(
            text.contains("Bus(name: \"room\", effects: [Delay(), Limiter()]),"),
            "{text}"
        );
        assert_eq!(bound(&now), BOUND);

        // There is no place to put the effect, or there is no effect to put.
        for (bus, index, to) in [
            ("world", 1, 1),
            ("world", 0, 3),
            ("world", 3, 0),
            ("room", 0, 0),
            ("room", 0, 1),
            ("moon", 0, 1),
        ] {
            assert_eq!(
                effect_moved(&bank, bus, index, to),
                None,
                "{bus} {index} {to}"
            );
        }
    }

    #[test]
    fn the_points_of_a_curve_are_put_in_the_order_they_are_read_in() {
        let order = |points: &[(f32, f32)]| {
            let change = points_in_order(3, points)?;
            assert_eq!(change.then, Then::Stay);
            let [Edit::Order(way, order)] = &change.edits[..] else {
                panic!("not one order");
            };
            assert_eq!(
                way[..],
                [Hop::Field("bindings"), Hop::Index(3), Hop::Field("curve")]
            );
            Some(order.clone())
        };
        assert_eq!(order(&[(1.0, 0.5), (0.0, 1.0)]), Some(vec![1, 0]));
        assert_eq!(
            order(&[(2.0, 0.1), (-1.0, 0.2), (0.5, 0.3), (0.0, 0.4)]),
            Some(vec![1, 3, 2, 0])
        );
        // The points at the same position stay in the order they were in: the curve jumps from the first of them to the last of them.
        assert_eq!(
            order(&[(3.0, 1.0), (3.0, 0.0), (1.0, 5.0)]),
            Some(vec![2, 0, 1])
        );
        assert_eq!(order(&[(3.0, 1.0), (3.0, 0.0)]), None);
        // When the points are already in order, there is nothing to put in order.
        assert_eq!(order(&[(0.0, 1.0), (2.0, 0.7)]), None);
        assert_eq!(
            order(&[(-2.0, 1.0), (-1.0, 0.7), (-1.0, 0.2), (4.0, 0.0)]),
            None
        );
        assert_eq!(order(&[(0.5, 0.25)]), None);
        assert_eq!(order(&[]), None);

        // In the description, the points are written in the opposite order, and each point is written as it was.
        // The curve is the same curve as before.
        let bank = bank();
        let (text, now) = made(&points_in_order(1, &[(1.0, 0.5), (0.0, 1.0)]).unwrap());
        assert_eq!(
            text,
            with(
                "curve: [(1.0, 0.5), (0.0, 1.0)]",
                "curve: [(0.0, 1.0), (1.0, 0.5)]"
            )
        );
        assert_eq!(now.bindings, bank.bindings);
    }

    #[test]
    fn a_point_is_added_after_the_furthest_along() {
        let written = |points: &[(f32, f32)]| {
            let change = point_after(3, points);
            assert_eq!(change.then, Then::Stay);
            let [Edit::Add(way, written)] = &change.edits[..] else {
                panic!("not one addition");
            };
            assert_eq!(
                way[..],
                [Hop::Field("bindings"), Hop::Index(3), Hop::Field("curve")]
            );
            written.clone()
        };
        // The new point is as far from the last point as the other points are from one another, and it gives the value that the last point gives.
        assert_eq!(written(&[(0.0, 1.0), (2.0, 0.7)]), "(4.0, 0.7)");
        assert_eq!(
            written(&[(0.0, 1.0), (0.1, 0.5), (0.3, 2.0)]),
            "(0.45, 2.0)"
        );
        assert_eq!(written(&[(-4.0, 20000.0), (-1.0, 250.0)]), "(2.0, 250.0)");
        // This is true in any order that the points are written in.
        assert_eq!(written(&[(1.0, 0.5), (0.0, 1.0)]), "(2.0, 0.5)");
        // After one point alone, or after several points at the same position, the new point is one further along.
        assert_eq!(written(&[(0.5, 0.25)]), "(1.5, 0.25)");
        assert_eq!(written(&[(3.0, 1.0), (3.0, 0.0)]), "(4.0, 0.0)");
        // And when there is nothing to work from, the new point is put somewhere.
        assert_eq!(written(&[]), "(0.0, 1.0)");
        assert_eq!(written(&[(f32::NAN, 1.0)]), "(0.0, 1.0)");
        assert_eq!(written(&[(1.0, f32::INFINITY)]), "(2.0, 1.0)");
        assert_eq!(written(&[(0.0, 1.0), (f32::INFINITY, 3.0)]), "(1.0, 1.0)");

        // In the curve, the new point is the last point.
        let (text, added) = made(&point_after(0, &[(0.0, 1.0), (2.0, 0.7)]));
        assert!(
            text.contains("curve: [(0.0, 1.0), (2.0, 0.7), (4.0, 0.7)]),"),
            "{text}"
        );
        assert_eq!(
            added.bindings[0].curve.points(),
            [(0.0, 1.0), (2.0, 0.7), (4.0, 0.7)]
        );
    }

    #[test]
    fn a_thing_moves_one_place_up_or_down_in_its_list() {
        let bank = bank();
        let event = |name: &str| Item::Event(name.to_owned());
        let events = |bank: &Bank| -> Vec<String> {
            bank.events.iter().map(|event| event.name.clone()).collect()
        };
        // The events are the call, the walk and the hum, in this order.
        let (_, up) = made(&moved(&bank, &event("walk"), true).unwrap());
        assert_eq!(events(&up), ["walk", "call", "hum"]);
        let (_, down) = made(&moved(&bank, &event("walk"), false).unwrap());
        assert_eq!(events(&down), ["call", "hum", "walk"]);
        // The first does not move up, the last does not move down, and a thing that is not there does not move.
        assert_eq!(moved(&bank, &event("call"), true), None);
        assert_eq!(moved(&bank, &event("hum"), false), None);
        assert_eq!(moved(&bank, &event("no such event"), true), None);
        // The form stays on the thing that moved, and the move is one change.
        let change = moved(&bank, &event("walk"), true).unwrap();
        assert_eq!((change.then.clone(), change.edits.len()), (Then::Stay, 1));
        assert_eq!(
            change.edits[0],
            Edit::Order(vec![Hop::Field("events")], vec![1, 0, 2])
        );

        // A parameter and a sound move in the same way.
        let (_, changed) = made(&moved(&bank, &Item::Parameter("plain".to_owned()), true).unwrap());
        assert_eq!(changed.parameters[0].name, "plain");
        assert_eq!(
            moved(&bank, &Item::Parameter("plain".to_owned()), false),
            None
        );
        let (_, changed) = made(&moved(&bank, &Item::Sound("tone".to_owned()), false).unwrap());
        assert_eq!(
            (
                changed.sounds[0].name.as_str(),
                changed.sounds[1].name.as_str()
            ),
            ("step", "tone")
        );
        assert_eq!(moved(&bank, &Item::Sound("tone".to_owned()), true), None);

        // A bus moves with its lines, and with the comment that is written just above it.
        let bus = |name: &str| Item::Bus(name.to_owned());
        let (text, changed) = made(&moved(&bank, &bus("world"), false).unwrap());
        let buses: Vec<&str> = changed.buses.iter().map(|bus| bus.name.as_str()).collect();
        assert_eq!(buses, ["room", "world", "hall", "attic"]);
        assert!(
            text.contains(
                "        Bus(name: \"room\"),\n        // Everything out of doors.\n        Bus(\n            name: \"world\","
            ),
            "{text}"
        );
        // The same two buses change places when the other one moves up.
        assert_eq!(
            moved(&bank, &bus("room"), true),
            moved(&bank, &bus("world"), false)
        );
        // The hall and the attic each play into a bus that no other bus plays into, so they have no place to move to.
        for alone in ["hall", "attic"] {
            for up in [true, false] {
                assert_eq!(moved(&bank, &bus(alone), up), None, "{alone} {up}");
            }
        }
        // An effect has its own way to move.
        let effect = Item::Effect {
            bus: "world".to_owned(),
            index: 1,
        };
        assert_eq!(moved(&bank, &effect, true), None);
    }

    #[test]
    fn a_bus_changes_places_with_the_bus_beside_it_in_the_tree() {
        // In the list, the creatures are between the world and the music, and they play into the world, as the birds do.
        const TREE: &str = r#"Bank(
    buses: [
        Bus(name: "world"),
        Bus(name: "creatures", output: "world"),
        Bus(name: "music"),
        Bus(name: "birds", output: "world"),
    ],
)
"#;
        let bank = loaded(TREE);
        let bus = |name: &str| Item::Bus(name.to_owned());
        let after = |name: &str, up: bool| -> Vec<String> {
            let change = moved(&bank, &bus(name), up).unwrap();
            // The bank still loads, also when a bus is now written before the bus that it plays into.
            let (_, changed) = made_to(TREE, &change);
            changed.buses.iter().map(|bus| bus.name.clone()).collect()
        };
        // The music is beside the world in the tree, and not beside the creatures.
        assert_eq!(
            after("music", true),
            ["music", "creatures", "world", "birds"]
        );
        assert_eq!(
            after("world", false),
            ["music", "creatures", "world", "birds"]
        );
        // The birds are beside the creatures.
        assert_eq!(
            after("birds", true),
            ["world", "birds", "music", "creatures"]
        );
        assert_eq!(
            after("creatures", false),
            ["world", "birds", "music", "creatures"]
        );
        for (name, up) in [
            ("world", true),
            ("music", false),
            ("creatures", true),
            ("birds", false),
        ] {
            assert_eq!(moved(&bank, &bus(name), up), None, "{name} {up}");
        }
    }

    #[test]
    fn files_that_are_dropped_become_sounds_and_an_event_plays_them() {
        let bank = bank();
        let folder = Path::new("/games/demo");
        let files = |names: &[&str]| -> Vec<PathBuf> {
            names.iter().map(|name| folder.join(name)).collect()
        };
        // The files of the two sounds of the bank, as its description names them.
        let files_of = ["tone.wav".to_owned(), "steps/step.wav".to_owned()];
        let events = |bank: &Bank| -> Vec<(String, Vec<String>)> {
            let events = bank.events.iter();
            events
                .map(|event| (event.name.clone(), event.sounds.clone()))
                .collect()
        };
        let sounds = |bank: &Bank| -> Vec<String> {
            bank.sounds.iter().map(|sound| sound.name.clone()).collect()
        };

        // Anywhere on the bank: the files become sounds, as with the button that adds sounds.
        let roars = files(&["audio/roar_1.wav", "audio/roar_2.wav"]);
        let change = dropped(&bank, folder, &roars, &files_of, &Onto::Bank).unwrap();
        assert_eq!(change, new_sounds(&bank, folder, &roars).unwrap());
        let (_, changed) = made(&change);
        assert_eq!(sounds(&changed), ["tone", "step", "roar_1", "roar_2"]);
        assert_eq!(events(&changed), events(&bank));

        // Onto the list of the events: one new event plays all of them, and it is named after the first file without its number.
        let change = dropped(&bank, folder, &roars, &files_of, &Onto::Events).unwrap();
        assert_eq!(change.then, Then::Inspect(Item::Event("roar".to_owned())));
        let (text, changed) = made(&change);
        assert_eq!(sounds(&changed), ["tone", "step", "roar_1", "roar_2"]);
        assert_eq!(
            events(&changed).last().unwrap(),
            &(
                "roar".to_owned(),
                vec!["roar_1".to_owned(), "roar_2".to_owned()]
            )
        );
        assert!(
            text.contains("Sound(name: \"roar_2\", file: \"audio/roar_2.wav\")"),
            "{text}"
        );
        assert!(
            text.contains("Event(name: \"roar\", sounds: [\"roar_1\", \"roar_2\"])"),
            "{text}"
        );
        // A file that is already the file of a sound does not become another sound.
        let mixed = files(&["steps/step.wav", "audio/roar_1.wav", "steps/step.wav"]);
        let change = dropped(&bank, folder, &mixed, &files_of, &Onto::Events).unwrap();
        let (_, changed) = made(&change);
        assert_eq!(sounds(&changed), ["tone", "step", "roar_1"]);
        assert_eq!(
            events(&changed).last().unwrap(),
            &(
                "step".to_owned(),
                vec!["step".to_owned(), "roar_1".to_owned()]
            )
        );
        // An event with the name of an event that is there gets a number.
        let hum = files(&["hum.wav"]);
        let change = dropped(&bank, folder, &hum, &files_of, &Onto::Events).unwrap();
        assert_eq!(change.then, Then::Inspect(Item::Event("hum_2".to_owned())));

        // Onto an event: this event plays them too, after the sounds that it already plays.
        let onto_walk = Onto::Event("walk".to_owned());
        let change = dropped(&bank, folder, &mixed, &files_of, &onto_walk).unwrap();
        assert_eq!(change.then, Then::Inspect(Item::Event("walk".to_owned())));
        let (_, changed) = made(&change);
        assert_eq!(sounds(&changed), ["tone", "step", "roar_1"]);
        // (The walk already played the step, so the step is not added a second time.)
        assert_eq!(
            events(&changed)[1],
            (
                "walk".to_owned(),
                vec!["step".to_owned(), "roar_1".to_owned()]
            )
        );
        assert_eq!(events(&changed)[0], events(&bank)[0]);
        // When the event already plays all of them, there is nothing to change, and the function says so.
        let step = files(&["steps/step.wav"]);
        let said = dropped(&bank, folder, &step, &files_of, &onto_walk).unwrap_err();
        assert_eq!(said, "The event walk already plays these sounds.");
        // An event that is not there, and no file at all.
        let nobody = Onto::Event("nobody".to_owned());
        assert!(dropped(&bank, folder, &step, &files_of, &nobody).is_err());
        assert!(dropped(&bank, folder, &[], &files_of, &Onto::Events).is_err());
    }

    #[test]
    fn a_new_event_is_named_after_the_file_without_its_number() {
        for (file, name) in [
            ("step_3.wav", "step"),
            ("Roar 01.ogg", "Roar"),
            ("door-close.wav", "door-close"),
            ("take.2.wav", "take"),
            ("hum.wav", "hum"),
            ("2024.wav", "2024"),
            ("audio/wind_12.ogg", "wind"),
            ("", "event"),
        ] {
            assert_eq!(event_name_for(Path::new(file)), name, "{file}");
        }
    }

    #[test]
    fn everything_a_form_does_at_once_leaves_a_bank_that_loads() {
        let bank = bank();
        let description = Description::new(TEXT).unwrap();
        let mut items = named_items();
        items.extend((0..3).map(|index| Item::Effect {
            bus: "world".to_owned(),
            index,
        }));
        let (mut done, mut given, mut gone) = (0, 0, 0);
        for item in &items {
            let form = forms::form(&bank, &description, item)
                .unwrap_or_else(|| panic!("{item:?} has no form"));
            // The last entry of a form takes out the thing that the form shows.
            let last = form.entries.last().unwrap();
            assert!(last.label.starts_with("Remove this "), "{item:?}");
            assert_eq!(last.action().map(|change| &change.then), Some(&Then::Close));
            for entry in &form.entries {
                let mut changes: Vec<&Change> = Vec::new();
                changes.extend(&entry.gone);
                gone += usize::from(entry.gone.is_some());
                match &entry.kind {
                    Kind::Action(change) => {
                        changes.push(change);
                        done += 1;
                    }
                    Kind::Pick(things) => {
                        assert!(!things.is_empty(), "{item:?} {}", entry.label);
                        changes.extend(things.iter().map(|(_, change)| change));
                        given += things.len();
                    }
                    _ => {}
                }
                for change in changes {
                    let said = format!("{item:?}, {}, {change:?}", entry.label);
                    let (text, changed) = made(change);
                    assert_ne!(text, TEXT, "{said}");
                    // The thing that the form then shows exists.
                    match &change.then {
                        Then::Inspect(now) => {
                            let description = Description::new(text.as_str()).unwrap();
                            assert!(forms::form(&changed, &description, now).is_some(), "{said}");
                        }
                        // (Except for an effect, because the next effect takes its place.)
                        Then::Close if matches!(item, Item::Effect { .. }) => {
                            assert_eq!(changed.buses[0].effects.len(), 2, "{said}");
                        }
                        Then::Close => {
                            let description = Description::new(text.as_str()).unwrap();
                            assert_eq!(forms::form(&changed, &description, item), None, "{said}");
                        }
                        Then::Stay => {}
                    }
                }
            }
        }
        assert!(
            done == 35 && given > 60 && gone > 20,
            "{done} {given} {gone}"
        );
    }
}
