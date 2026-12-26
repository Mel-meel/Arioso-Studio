// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! What the studio has open: an engine, and the description of a bank that is loaded into the engine.
//! The session also holds what there is to show of this bank (a [`Model`]).
//! The session also holds what the engine does with the bank at the moment ([`Levels`]).
//! Nothing in this module knows about a window: the window asks this module.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use arioso::{
    Attenuation, AudioEngine, Bank, BankBus, BankError, BankEvent, BankParameter, BankTarget,
    BusId, Curve, DEFAULT_SPEED_OF_SOUND, Description, DescriptionError, Direction, Effect,
    EmitterId, EventId, Listener, LoopRegion, ParameterId, Position, Priority, Step, Target,
    Velocity, VoiceId, VoicePosition, VoiceProgress,
};

use crate::built::{self, Built, FileKey, Sounds, Wanted, Warming};
use crate::checks::{self, Problem};
use crate::forms::{self, Change, Edit, Form, Item};
use crate::language::{decimal, tr, tr_in};
use crate::plan::{self, Pass, Place};
use crate::shape::Shape;
use crate::structure;
use crate::take::Take;
use crate::{say, say_n};

/// The name that is used for the master in the places where buses are shown.
pub const MASTER: &str = "master";

/// The reach of the plan of a bank when no event of the bank says how far it is heard.
pub const DEFAULT_REACH: f32 = 100.0;

/// A bus, as it is shown: one line of the tree of buses.
#[derive(Debug, Clone, PartialEq)]
pub struct BusRow {
    pub name: String,
    /// The distance of the bus from the master: 0 for the master itself, 1 for a bus that plays into the master, and so on for each level below.
    pub depth: usize,
    /// The effects of the bus, in the order in which they run.
    /// Each effect is described in a few words.
    pub effects: Vec<String>,
    /// The other information about the bus: its limit, and where it sends.
    pub notes: Vec<String>,
}

/// An event, as it is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct EventRow {
    pub name: String,
    /// The sounds of the event, and the bus that they play into.
    /// When the event has many sounds, only the first ones are named, with the number of the others.
    pub sounds: String,
    /// The name of every sound of the event.
    pub plays: Vec<String>,
    /// The other information about the event, if there is any.
    pub traits: String,
    /// Tells whether the event continues until it is stopped.
    pub looping: bool,
    /// Tells whether the event is played from the place of the source, unless something says otherwise.
    /// This is true for every event, with one exception.
    /// The exception is an event that says nothing about distance and that is decoded while it plays.
    /// Such an event is music, and music has no place.
    pub placed: bool,
}

/// A game parameter, as it is shown.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterRow {
    pub name: String,
    /// The value that the parameter starts at.
    pub value: f32,
    /// The two values between which the parameter can be moved.
    /// This is the range over which the curves of the parameter are drawn, or 0 to 1 when the parameter has no curve.
    pub range: (f32, f32),
    /// The things that the parameter drives, each one written in a few words.
    pub drives: Vec<String>,
}

impl ParameterRow {
    /// Returns `value` as the text that the studio writes next to the parameter.
    /// When the range of the parameter is narrower, the text has more decimals.
    pub fn written(&self, value: f32) -> String {
        let span = self.range.1 - self.range.0;
        decimal(if span >= 1000.0 {
            format!("{value:.0}")
        } else if span >= 10.0 {
            format!("{value:.1}")
        } else {
            format!("{value:.2}")
        })
    }
}

/// A sound, as the studio shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundRow {
    pub name: String,
    /// The file that holds the sound, with the name that the description gives to the file.
    /// This text is empty when there is no description to give the name.
    pub file: String,
    /// Whether the sound is decoded while it plays.
    pub streamed: bool,
    /// The gain of the sound itself.
    pub gain: f32,
    /// The events that play the sound.
    pub played_by: Vec<String>,
}

impl SoundRow {
    /// Returns the facts about the sound, in one line of text.
    pub fn said(&self) -> String {
        let mut said = Vec::new();
        if !self.file.is_empty() {
            said.push(self.file.clone());
        }
        if self.streamed {
            said.push(tr("streamed").to_owned());
        }
        if self.gain != 1.0 {
            said.push(say!("gain {gain}", gain = self.gain));
        }
        said.push(if self.played_by.is_empty() {
            tr("played by no event").to_owned()
        } else {
            say!("played by {events}", events = self.played_by.join(", "))
        });
        said.join(" \u{b7} ")
    }
}

/// The things that the studio shows for a bank.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Model {
    /// The buses as a tree.
    /// Each bus comes after the bus that it plays into.
    /// The master comes first.
    pub buses: Vec<BusRow>,
    pub events: Vec<EventRow>,
    pub parameters: Vec<ParameterRow>,
    pub sounds: Vec<SoundRow>,
    /// The largest distance from the listener at which the source can be put.
    /// This distance is equal to the largest distance at which an event of the bank is heard.
    /// This distance is [`DEFAULT_REACH`] when no event gives a distance.
    pub reach: f32,
}

impl Model {
    /// Returns the things that the studio shows for `bank`.
    pub fn of(bank: &Bank) -> Self {
        let furthest = bank
            .events
            .iter()
            .filter_map(|event| event.attenuation)
            .map(|attenuation| attenuation.max_distance)
            .filter(|reach| reach.is_finite() && *reach > 0.0)
            .fold(0.0, f32::max);
        Model {
            reach: if furthest > 0.0 {
                furthest
            } else {
                DEFAULT_REACH
            },
            buses: bus_rows(&bank.buses),
            events: bank
                .events
                .iter()
                .map(|event| event_row(event, bank))
                .collect(),
            parameters: bank
                .parameters
                .iter()
                .map(|parameter| ParameterRow {
                    name: parameter.name.clone(),
                    value: started_at(parameter),
                    range: parameter_range(bank, parameter),
                    drives: bank
                        .bindings
                        .iter()
                        .filter(|binding| binding.parameter == parameter.name)
                        .map(|binding| driven(&binding.target))
                        .collect(),
                })
                .collect(),
            sounds: bank
                .sounds
                .iter()
                .map(|sound| SoundRow {
                    name: sound.name.clone(),
                    file: String::new(),
                    streamed: sound.streamed,
                    gain: sound.gain,
                    played_by: bank
                        .events
                        .iter()
                        .filter(|event| event.sounds.contains(&sound.name))
                        .map(|event| event.name.clone())
                        .collect(),
                })
                .collect(),
        }
    }

    /// Returns the things that the studio shows for `bank`, where `bank` is the bank that `description` describes.
    /// The result also has the file that holds each sound.
    /// Only the description gives the file of a sound.
    pub fn described(bank: &Bank, description: &Description) -> Self {
        let mut model = Self::of(bank);
        for (place, sound) in model.sounds.iter_mut().enumerate() {
            let file = [
                Step::Field("sounds"),
                Step::Index(place),
                Step::Field("file"),
            ];
            sound.file = description.string_at(&file).unwrap_or_default();
        }
        model
    }
}

/// Returns the value that a parameter starts at, as a value that is really a number.
fn started_at(parameter: &BankParameter) -> f32 {
    if parameter.value.is_finite() {
        parameter.value
    } else {
        0.0
    }
}

/// Returns the two limits between which `parameter` can be moved, in `bank`.
/// The two limits cover everything that the curves of the parameter are drawn over (see [`range`]).
pub(crate) fn parameter_range(bank: &Bank, parameter: &BankParameter) -> (f32, f32) {
    range(
        started_at(parameter),
        bank.bindings
            .iter()
            .filter(|binding| binding.parameter == parameter.name)
            .flat_map(|binding| binding.curve.points())
            .map(|&(at, _)| at),
    )
}

/// Returns the two limits between which a parameter that starts at `value` can be moved.
/// The function uses the positions of the points of the curves of the parameter.
/// The range goes from the lowest point to the highest point.
/// The range is 0 to 1 when the points do not make a range.
/// In both cases, the function widens the range so that the range holds `value`.
fn range(value: f32, points: impl Iterator<Item = f32>) -> (f32, f32) {
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    for at in points.filter(|at| at.is_finite()) {
        low = low.min(at);
        high = high.max(at);
    }
    if low >= high {
        (low, high) = (0.0, 1.0);
    }
    (low.min(value), high.max(value))
}

/// Returns the buses as the lines of a tree, with the master first.
fn bus_rows(buses: &[BankBus]) -> Vec<BusRow> {
    let mut rows = vec![BusRow {
        name: MASTER.to_owned(),
        depth: 0,
        effects: Vec::new(),
        notes: Vec::new(),
    }];
    let mut placed = vec![false; buses.len()];
    place_under("", 1, buses, &mut placed, &mut rows);
    // These buses play into a bus that this bank does not have.
    // Such a bank does not load, but the user can still look at the bank.
    for index in 0..buses.len() {
        if !placed[index] {
            placed[index] = true;
            rows.push(bus_row(&buses[index], 1));
            place_under(&buses[index].name, 2, buses, &mut placed, &mut rows);
        }
    }
    rows
}

/// Adds to `rows` the buses that play into `output`.
/// After each bus come the buses that play into that bus.
fn place_under(
    output: &str,
    depth: usize,
    buses: &[BankBus],
    placed: &mut [bool],
    rows: &mut Vec<BusRow>,
) {
    for (index, bus) in buses.iter().enumerate() {
        if !placed[index] && bus.output == output {
            placed[index] = true;
            rows.push(bus_row(bus, depth));
            place_under(&bus.name, depth + 1, buses, placed, rows);
        }
    }
}

fn bus_row(bus: &BankBus, depth: usize) -> BusRow {
    let mut notes = Vec::new();
    if let Some(limit) = bus.voice_limit {
        notes.push(say_n!(
            "at most {n} voice heard",
            "at most {n} voices heard",
            n = limit
        ));
    }
    for (to, gain) in &bus.sends {
        notes.push(say!("sends to {to} at {gain}", to, gain));
    }
    BusRow {
        name: bus.name.clone(),
        depth,
        effects: bus.effects.iter().map(effect_label).collect(),
        notes,
    }
}

/// Returns an effect in a few words: the kind of the effect, and the setting that tells the most about the effect.
fn effect_label(effect: &Effect) -> String {
    match effect {
        Effect::Filter(filter) => say!(
            "{kind} filter at {frequency} Hz",
            kind = words(&format!("{:?}", filter.kind)),
            frequency = filter.frequency
        ),
        Effect::Delay(delay) => say!("delay of {time} s", time = delay.time),
        Effect::Reverb(reverb) => say!("reverb of {time} s", time = reverb.decay),
        Effect::Compressor(compressor) => say!(
            "compressor above {level} dB, {ratio}:1",
            level = compressor.threshold_db,
            ratio = compressor.ratio
        ),
        Effect::Limiter(limiter) => say!("limiter at {level} dB", level = limiter.ceiling_db),
        // An effect that the engine has learned after this code was written.
        _ => tr("effect").to_owned(),
    }
}

/// Returns the words for a name that is written `LikeThis` in a description, in the language of the studio.
/// A name that the studio does not know is only written `like this`.
pub(crate) fn words(name: &str) -> String {
    let known = match name {
        // Translators: this is a kind of filter, as are the six texts after it.
        "LowPass" => tr("low pass"),
        "HighPass" => tr("high pass"),
        "BandPass" => tr("band pass"),
        "Notch" => tr("notch"),
        "Peak" => tr("peak"),
        "LowShelf" => tr("low shelf"),
        "HighShelf" => tr("high shelf"),
        // Translators: this is how the volume goes down with the distance, as are the two texts after it.
        "Linear" => tr("linear"),
        "Squared" => tr("squared"),
        "Inverse" => tr("inverse"),
        "Lowest" => tr_in("priority", "lowest"),
        "Low" => tr_in("priority", "low"),
        "Normal" => tr_in("priority", "normal"),
        "High" => tr_in("priority", "high"),
        "Highest" => tr_in("priority", "highest"),
        "FilterFrequency" => tr("filter frequency"),
        "FilterQ" => tr("filter q"),
        "FilterGainDb" => tr("filter gain db"),
        "DelayTime" => tr("delay time"),
        "DelayFeedback" => tr("delay feedback"),
        "DelayDry" => tr("delay dry"),
        "DelayWet" => tr("delay wet"),
        "ReverbDecay" => tr("reverb decay"),
        "ReverbDamping" => tr("reverb damping"),
        "ReverbDry" => tr("reverb dry"),
        "ReverbWet" => tr("reverb wet"),
        "CompressorThresholdDb" => tr("compressor threshold db"),
        "CompressorRatio" => tr("compressor ratio"),
        "CompressorKneeDb" => tr("compressor knee db"),
        "CompressorAttack" => tr("compressor attack"),
        "CompressorRelease" => tr("compressor release"),
        "CompressorMakeupDb" => tr("compressor makeup db"),
        "LimiterCeilingDb" => tr("limiter ceiling db"),
        "LimiterRelease" => tr("limiter release"),
        _ => return spelled(name),
    };
    known.to_owned()
}

/// Returns a name that is written `LikeThis` as words: `like this`.
fn spelled(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// Returns these names as one short text: all of them when they are few, or the first two and the number of the others.
fn in_short(names: &[String]) -> String {
    match names {
        [first, second, others @ ..] if others.len() > 2 => {
            say!(
                "{first}, {second} and {count} others",
                first,
                second,
                count = others.len()
            )
        }
        few => few.join(", "),
    }
}

fn event_row(event: &BankEvent, bank: &Bank) -> EventRow {
    let bus = if event.bus.is_empty() {
        MASTER
    } else {
        &event.bus
    };
    let streamed = event.sounds.iter().any(|name| {
        bank.sounds
            .iter()
            .any(|sound| sound.streamed && sound.name == *name)
    });
    let mut traits = Vec::new();
    if event.looping {
        traits.push(match event.loop_region {
            None => tr("looping").to_owned(),
            Some(LoopRegion { start, end: None }) => say!("looping from {start} s", start),
            Some(LoopRegion {
                start,
                end: Some(end),
            }) => say!("looping from {start} s to {end} s", start, end),
        });
    }
    if streamed {
        traits.push(tr("streamed").to_owned());
    }
    if let Some(limit) = event.limit {
        traits.push(say!("at most {limit} at the same time", limit));
    }
    let priority = [
        (Priority::LOWEST, tr("lowest priority")),
        (Priority::LOW, tr("low priority")),
        (Priority::HIGH, tr("high priority")),
        (Priority::HIGHEST, tr("highest priority")),
    ];
    if let Some((_, said)) = priority.iter().find(|(is, _)| *is == event.priority) {
        traits.push((*said).to_owned());
    }
    if event.fade_in > 0.0 {
        traits.push(say!("fade-in {time} s", time = event.fade_in));
    }
    if event.fade_out > 0.0 {
        traits.push(say!("fade-out {time} s", time = event.fade_out));
    }
    if let Some(attenuation) = &event.attenuation {
        traits.push(say!(
            "heard up to distance {distance}",
            distance = attenuation.max_distance
        ));
    }
    if let Some((to, gain)) = &event.send {
        traits.push(say!("sends to {to} at {gain}", to, gain));
    }
    EventRow {
        name: event.name.clone(),
        sounds: format!("{} \u{2192} {bus}", in_short(&event.sounds)),
        plays: event.sounds.clone(),
        traits: traits.join(" \u{b7} "),
        looping: event.looping,
        placed: event.attenuation.is_some() || !streamed,
    }
}

/// Returns the thing that a parameter drives, in a few words.
pub(crate) fn driven(target: &BankTarget) -> String {
    match target {
        BankTarget::BusGain(bus) => say!("gain of {bus}", bus),
        BankTarget::EventGain(event) => say!("gain of {event}", event),
        BankTarget::EventPitch(event) => say!("pitch of {event}", event),
        BankTarget::Effect { bus, setting, .. } => {
            say!(
                "{setting} of {bus}",
                setting = words(&format!("{setting:?}")),
                bus
            )
        }
    }
}

/// The reason why a description could not be opened.
#[derive(Debug)]
pub enum OpenError {
    /// The text does not read as a description.
    Description(DescriptionError),
    /// The text reads as a description, but the bank that the description describes does not load.
    Bank(BankError),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::Description(error) => error.fmt(f),
            OpenError::Bank(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<DescriptionError> for OpenError {
    fn from(error: DescriptionError) -> Self {
        OpenError::Description(error)
    }
}

impl From<BankError> for OpenError {
    fn from(error: BankError) -> Self {
        OpenError::Bank(error)
    }
}

/// What the session wrote when it made the file of a bank (see [`Session::make_bank`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Made {
    /// The size of the file, in bytes.
    pub bytes: usize,
    pub sounds: usize,
    pub buses: usize,
    pub events: usize,
    pub parameters: usize,
    /// The number of things that the parameters control, each by its curve.
    pub curves: usize,
}

impl Made {
    /// Returns what was made in a few words: the size of the file, and how many things of each kind the bank holds.
    pub fn said(&self) -> String {
        [
            size_said(self.bytes),
            say_n!("{n} sound", "{n} sounds", n = self.sounds),
            say_n!("{n} bus", "{n} buses", n = self.buses),
            say_n!("{n} event", "{n} events", n = self.events),
            say_n!("{n} parameter", "{n} parameters", n = self.parameters),
            say_n!("{n} curve", "{n} curves", n = self.curves),
        ]
        .join(", ")
    }
}

/// Returns a size in bytes as it is said: in bytes, in kB or in MB, where 1 kB is 1000 bytes.
pub fn size_said(bytes: usize) -> String {
    match bytes {
        0..1000 => say_n!("{n} byte", "{n} bytes", n = bytes),
        1000..1_000_000 => say!("{size:.1} kB", size = bytes as f64 / 1.0e3),
        _ => say!("{size:.1} MB", size = bytes as f64 / 1.0e6),
    }
}

/// Returns the file that the studio offers for the bank of the description at `description`.
/// The file is beside the description, and it has the name of the description with `.bank` at the end in place of `.ron`.
/// So `game.bank.ron` and `game.ron` both give `game.bank`.
pub fn bank_file_for(description: &Path) -> PathBuf {
    let name = description
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_lowercase();
    let stem = if lower.ends_with(".ron") {
        &name[..name.len() - ".ron".len()]
    } else {
        name.as_str()
    };
    let stem = if stem.to_lowercase().ends_with(".bank") {
        &stem[..stem.len() - ".bank".len()]
    } else {
        stem
    };
    let stem = if stem.is_empty() { "bank" } else { stem };
    description.with_file_name(format!("{stem}.bank"))
}

/// The state of a bus in the engine at the present moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BusLevel {
    /// The highest level that the bus reached, left and right, since the last time this level was asked for.
    pub peak: (f32, f32),
    /// The number of voices that play directly into the bus, and the number of these voices that are heard.
    pub voices: usize,
    pub heard: usize,
    /// The part of the available time that each effect of the bus takes.
    /// This part is counted in the same way as the load of the engine.
    pub effects: Vec<f32>,
    /// Whether the bus itself was told to wait (see [`Session::set_bus_paused`]).
    pub paused: bool,
    /// Whether the bus waits, which is true when the bus was told to wait, and also when a bus that it plays into was told to wait.
    pub waits: bool,
    /// Whether the bus is muted (see [`Session::set_bus_muted`]).
    pub muted: bool,
    /// Whether the bus is one of the buses that are heard alone (see [`Session::set_bus_solo`]).
    pub solo: bool,
    /// Whether the sounds that play into the bus are not heard, because other buses are heard alone.
    pub apart: bool,
}

/// The state of the bank in the engine at the present moment.
/// There is one line for each line of the [`Model`], in the same order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Levels {
    /// Whether the sound that plays is heard, which means that a device plays the sound.
    pub heard_at_all: bool,
    pub sample_rate: Option<u32>,
    pub buffer_frames: usize,
    /// The part of the available time that mixing takes, and the largest part that mixing took for one buffer.
    pub load: f32,
    pub peak_load: f32,
    pub voices: usize,
    pub heard: usize,
    pub buses: Vec<BusLevel>,
    /// The number of instances of each event that are playing.
    pub events: Vec<usize>,
    /// The number of times that each sound is playing as it is, with no event of the bank to play the sound (see [`Session::hear`]).
    pub sounds: Vec<usize>,
}

/// What a voice was started for.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Played {
    /// The event on that line of the model.
    Event(usize),
    /// The sound on that line of the model, as it is.
    Alone(usize),
}

/// Returns the part of a sound of `seconds` that repeats, when an event asks for the part from `start` to `end`.
/// The engine stops the part at the end of the sound, and repeats the whole sound when nothing is left of the part.
pub fn repeated(start: f64, end: Option<f64>, seconds: f64) -> Option<(f64, f64)> {
    let end = end.unwrap_or(seconds).min(seconds);
    (start < end).then_some((start, end))
}

/// What the session knows about the shape of a sound at the present moment (see [`Session::shape`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Shaped {
    /// The session is reading the sound, away from the thread that asks.
    Reading,
    /// The sound is read.
    Ready(Arc<Shape>),
    /// The sound cannot be read, for this reason.
    Failed(String),
}

/// The shapes of the sounds that the session was asked about.
/// A shape belongs to the bytes of a file, so it is still right when the same file is loaded again, and under another name.
#[derive(Default)]
struct Shapes {
    known: HashMap<FileKey, Result<Arc<Shape>, String>>,
    /// The sounds that a thread is reading, each with the place where the thread puts its result.
    reading: HashMap<FileKey, Receiver<Result<Shape, String>>>,
}

/// The most sounds that are read at the same time for their shape.
/// An event can have many sounds, and one thread for each of them would leave nothing of the machine to the sound that plays.
const MOST_READ_AT_ONCE: usize = 4;

impl Shapes {
    /// Returns what is known about the shape of the sound with these bytes.
    /// The first time, a thread starts to read the sound, and the answer is that the sound is being read.
    fn ask(&mut self, key: FileKey, data: &[u8]) -> Shaped {
        // Every sound that is read makes room for another one, also when nobody asks about it any more.
        let known = &mut self.known;
        self.reading.retain(|key, reading| {
            let read = match reading.try_recv() {
                Ok(read) => read.map(Arc::new),
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => {
                    Err(tr("the sound could not be read to the end").to_owned())
                }
            };
            known.insert(*key, read);
            false
        });
        match self.known.get(&key) {
            Some(Ok(shape)) => Shaped::Ready(shape.clone()),
            Some(Err(why)) => Shaped::Failed(why.clone()),
            // The sound is being read, or it waits for its turn, and the caller asks again later.
            None if self.reading.contains_key(&key) || self.reading.len() >= MOST_READ_AT_ONCE => {
                Shaped::Reading
            }
            None => {
                let (send, receive) = channel();
                let data = data.to_vec();
                let reads = move || {
                    // (Nobody waits for the result when the session is gone, and this is not an error.)
                    let _ = send.send(Shape::of(&data));
                };
                let started = std::thread::Builder::new()
                    .name("arioso-studio-shape".to_owned())
                    .spawn(reads);
                match started {
                    Ok(_) => {
                        self.reading.insert(key, receive);
                        Shaped::Reading
                    }
                    Err(error) => Shaped::Failed(say!(
                        "cannot start to read the sound: {error}",
                        error = error.to_string()
                    )),
                }
            }
        }
    }
}

/// A description that is open, with the bank that was read from the description and loaded.
struct Open {
    path: PathBuf,
    /// First, the text of the description as it is here, which is the text that is loaded.
    /// Second, the text of the description as it is in its file.
    /// Then the texts that the description had here before and after, which the session uses to go back and to go forward again.
    text: String,
    saved: String,
    undone: Vec<String>,
    redone: Vec<String>,
    /// The file where the bank was last written as a bank that a game loads, if it was written (see [`Session::make_bank`]).
    made: Option<PathBuf>,
    bank: Bank,
    /// What the session put into the engine for this bank.
    built: Built,
    /// For each sound of the bank, what tells its file from other files.
    keys: Vec<FileKey>,
    model: Model,
    /// The identifier that the engine uses for each line of the model.
    buses: Vec<BusId>,
    events: Vec<EventId>,
    parameters: Vec<ParameterId>,
    /// The event that plays each sound as it is.
    /// This event belongs to the studio, and the description says nothing about it.
    auditions: Vec<Option<EventId>>,
    /// The present value of each parameter.
    values: Vec<f32>,
    /// The source that each event is played from, counted from zero, or nothing for an event that is played from no place.
    from: Vec<Option<usize>>,
    /// The things of the bank that are probably not wanted (see [`crate::checks`]).
    problems: Vec<Problem>,
    /// Whether the sound went over the full scale at the master since the bank was loaded.
    /// The session learns this when it is asked for the levels, and asking changes nothing else, so this value can change behind a shared reference.
    over: Cell<bool>,
    /// The voices that were started and that may still play, oldest first.
    /// To play an event changes nothing else in the session, so this list can change behind a shared reference.
    voices: RefCell<Vec<(VoiceId, Played)>>,
    /// Whether each bus of the model was told to wait.
    paused: Vec<bool>,
    /// Whether each bus of the model is muted.
    muted: Vec<bool>,
    /// Whether each bus of the model is to be heard alone.
    solo: Vec<bool>,
    /// For each event of the model, a parameter that belongs to the studio and that the description does not have.
    /// The parameter multiplies the gain of the event: by 1 when the event is heard, and by 0 when the event is not heard because some buses are heard alone.
    heard: Vec<Option<ParameterId>>,
}

/// Tells, for each bus of `model`, whether the bus is marked in `marked`, or plays through a bus that is marked.
/// So a mark on a bus counts for the bus and for all the buses under it.
fn under(model: &Model, marked: &[bool]) -> Vec<bool> {
    // The answer for each bus that the present bus plays through, from the master down.
    // This works because each bus comes after the bus that it plays into.
    let mut above: Vec<bool> = Vec::new();
    model
        .buses
        .iter()
        .zip(marked)
        .map(|(bus, &marked)| {
            above.truncate(bus.depth);
            let counts = marked || above.last().copied().unwrap_or(false);
            above.push(counts);
            counts
        })
        .collect()
}

/// Tells, for each bus of `open`, whether the sounds that play into the bus are heard.
/// They all are, unless some buses are to be heard alone.
/// In that case they are heard only for these buses and for the buses under these buses.
fn audible(open: &Open) -> Vec<bool> {
    if open.solo.contains(&true) {
        under(&open.model, &open.solo)
    } else {
        vec![true; open.solo.len()]
    }
}

/// Gives each bus of `open` the gain that it has now in `engine`.
/// A bus that is muted has no gain at all.
/// Another bus has the gain that the bank says, and the master has `volume`.
fn settle_gains(engine: &AudioEngine, volume: f32, open: &Open) {
    let buses = open.model.buses.iter().zip(&open.buses).zip(&open.muted);
    for ((row, &id), &muted) in buses {
        let gain = if row.depth == 0 {
            volume
        } else if id == BusId::MASTER {
            // (A bus that the engine does not have is kept under the identifier of the master, and the master is not that bus.)
            continue;
        } else {
            let said = open.bank.buses.iter().find(|bus| bus.name == row.name);
            said.map_or(1.0, |bus| bus.gain)
        };
        engine.set_bus_gain(id, if muted { 0.0 } else { gain });
    }
}

/// Tells `engine` which events of `open` are heard (see [`audible`]).
/// An event is heard or not with everything that it does: what it plays into its bus, and what it sends to another bus.
fn settle_heard(engine: &AudioEngine, open: &Open) {
    let audible = audible(open);
    for (event, parameter) in open.bank.events.iter().zip(&open.heard) {
        // An event that names no bus plays into the master.
        let mut rows = open.model.buses.iter();
        let row = rows
            .position(|row| row.depth > 0 && row.name == event.bus)
            .unwrap_or(0);
        let heard = audible.get(row).copied().unwrap_or(true);
        if let Some(parameter) = parameter {
            engine.set_parameter(*parameter, if heard { 1.0 } else { 0.0 });
        }
    }
}

/// Returns a place of the plan as a position for the engine.
/// A listener in the middle of the plan that faces the top is as an engine starts its listener: at the origin, facing along x, with z up.
/// So the top of the plan is along x, and the right of the plan is along y, in the negative direction.
fn position(place: Place) -> [f64; 3] {
    [f64::from(place.ahead), -f64::from(place.right), 0.0]
}

/// Returns a movement on the plan as a velocity for the engine.
/// The movement is given as a distance to the right and a distance ahead, for each second.
fn velocity(moving: (f32, f32)) -> Velocity {
    Velocity::new(moving.1, -moving.0, 0.0)
}

/// The lowest and the highest speed of sound that the studio gives to its engine.
/// The lowest keeps the Doppler effect on: an engine takes a speed of zero as no Doppler effect at all.
/// The highest is far above the speed of sound of any world, in any unit.
pub const SLOWEST_SOUND: f32 = 1.0;
pub const FASTEST_SOUND: f32 = 1_000_000.0;

/// What a session needs to record what it plays.
///
/// An engine gives no way to take what it sends to the output device.
/// So a session that records has a second session beside it, with an engine that has no device.
/// The second session is told everything that the first session is told, at the same moments, and what it plays is kept.
struct Recording {
    /// The second session.
    twin: Box<Session>,
    /// What the second session played since the recording started.
    take: Take,
}

impl Recording {
    /// Lets `seconds` pass for the second session, and keeps what it plays in that time.
    fn advance(&mut self, seconds: f32) {
        if self.take.is_full() {
            return;
        }
        self.twin.advance(seconds);
        if let Some(sound) = &self.twin.silent {
            self.take.add(sound);
        }
    }
}

/// The most sources that the plan can have.
pub const MOST_SOURCES: usize = 8;

/// One source: a place of the plan that sounds come from.
struct Source {
    /// The name that the engine has for the source.
    emitter: EmitterId,
    place: Place,
    /// The speed at which the source passes the listener by itself, and the position of the source on the line of its pass.
    /// This value is present only when the source passes by itself.
    passing: Option<(f32, Pass)>,
    /// How much the source is hidden from the listener, and how much the direct line between the two is blocked, from 0 to 1.
    occlusion: f32,
    obstruction: f32,
}

impl Source {
    /// Makes a source at this place, and tells the engine about it.
    fn at(engine: &AudioEngine, place: Place) -> Self {
        Self {
            emitter: engine.create_emitter(position(place)),
            place,
            passing: None,
            occlusion: 0.0,
            obstruction: 0.0,
        }
    }

    /// Returns the movement of the source on a plan that is shown up to `reach`: a distance to the right and a distance toward the top, for each second.
    fn moving_within(&self, reach: f32) -> (f32, f32) {
        match &self.passing {
            Some((speed, pass)) => pass.velocity(*speed, reach),
            None => (0.0, 0.0),
        }
    }

    /// Tells the engine where the source is and how the source moves, on a plan that is shown up to `reach`.
    fn show(&self, engine: &AudioEngine, reach: f32) {
        engine.set_emitter_position(self.emitter, position(self.place));
        engine.set_emitter_velocity(self.emitter, velocity(self.moving_within(reach)));
    }
}

/// The highest speed at which the studio makes the source pass.
/// This speed is three times the speed of sound.
/// This speed is far above the speeds at which the listener can hear any difference.
pub const FASTEST_PASS: f32 = 1000.0;

/// Returns an amount from 0 to 1, whatever value is given.
fn amount(given: f32) -> f32 {
    if given.is_nan() {
        0.0
    } else {
        given.clamp(0.0, 1.0)
    }
}

/// First, the sample rate of an engine that no device plays.
/// Second, the largest amount of sound, in seconds, that this engine makes at one time.
/// So after a pause, the engine does not make the sound that was not played during the pause.
const SILENT_RATE: u32 = 48_000;
const MOST_AT_ONCE: f32 = 0.25;

/// An engine, and the description that is open in the engine, if there is one.
pub struct Session {
    engine: AudioEngine,
    /// The buffer where the session makes the sound of an engine that no device plays.
    /// This buffer is present only when the engine is such an engine.
    silent: Option<Vec<f32>>,
    volume: f32,
    /// The sources, of which there is always at least one.
    /// The events that have a place are played from one of the sources.
    sources: Vec<Source>,
    /// The source that the caller moves and changes at the moment (see [`Session::choose`]).
    chosen: usize,
    /// The distance up to which the plan is shown, when the plan is not shown in full (see [`Session::set_shown`]).
    shown: Option<f32>,
    /// The speed of sound that the engine has (see [`Session::set_speed_of_sound`]).
    sound_speed: f32,
    /// The place of the listener on the plan, and the direction that the listener faces, in degrees (see [`Session::set_listener`] and [`Session::set_facing`]).
    listener: Place,
    facing: f32,
    /// What the session needs to record what it plays, while it records (see [`Session::start_recording`]).
    recording: Option<Recording>,
    /// The files that the description names, as the session read them.
    /// The session reads each file one time, and uses this reading for all the times that the description is loaded between two readings of the description from its own file.
    /// With each file is what tells it from other files, which the session computes one time, when it reads the file.
    files: HashMap<PathBuf, (FileKey, Arc<[u8]>)>,
    /// The sound files that the session decoded, so that a bank that is loaded again after a change needs no sound to be decoded again.
    sounds: Sounds,
    /// The description whose sound files were just read on other threads, if the session has not opened it since (see [`Session::open_warm`]).
    /// The session does not read these files again when it opens this description.
    warmed: Option<PathBuf>,
    shapes: Shapes,
    open: Option<Open>,
}

/// The result of looking at the file of the description again (see [`Session::refresh`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refreshed {
    /// The file says the same as the open description, so there was nothing to read.
    Same,
    /// The file said something different, and the open description is now what the file said.
    Read,
    /// The file says something different, and the open description is also different because it was changed here and not saved.
    /// The session changed neither the file nor the open description.
    Apart,
}

impl Session {
    /// Makes a session with nothing open, which the output device plays.
    /// When there is no output device, no device plays the session, for as long as there is no device.
    /// The engine still runs, at the speed of the clock.
    /// The engine takes a device when one appears, or takes the next device when the device that it had is gone (see `AudioEngine::new`).
    /// [`Session::is_heard`] tells whether a device is playing at the present moment.
    pub fn with_device() -> Self {
        let engine = AudioEngine::new();
        // (An engine that could not even start mixes nothing.
        // In this case the studio plays an engine itself, as the studio does when it is told to.)
        if engine.device_sample_rate().is_some() {
            Self::of(engine, None)
        } else {
            Self::silent()
        }
    }

    /// Makes a session with nothing open that no device plays.
    /// Nothing is heard, but everything else happens as if the sound were heard.
    /// This is true only while the caller says that time passes (see [`Session::advance`]).
    pub fn silent() -> Self {
        Self::of(AudioEngine::offline(SILENT_RATE), Some(Vec::new()))
    }

    fn of(engine: AudioEngine, silent: Option<Vec<f32>>) -> Self {
        engine.set_profiling(true);
        let source = Source::at(&engine, Place::MIDDLE);
        Self {
            engine,
            silent,
            volume: 1.0,
            sources: vec![source],
            chosen: 0,
            shown: None,
            sound_speed: DEFAULT_SPEED_OF_SOUND,
            listener: Place::MIDDLE,
            facing: 0.0,
            recording: None,
            files: HashMap::new(),
            sounds: Sounds::default(),
            warmed: None,
            shapes: Shapes::default(),
            open: None,
        }
    }

    /// Tells whether the sound that plays is heard, which means that a device is playing the sound at the present moment.
    /// The answer can change soon, because a device can appear and can go away.
    pub fn is_heard(&self) -> bool {
        self.silent.is_none() && self.engine.has_output_device()
    }

    /// Tells the session that `seconds` have passed, with a limit of a quarter of a second.
    /// A source that passes by moves forward on the line of its pass for that time.
    /// An engine without a device makes that much of its sound, and nobody hears this sound.
    /// When there is a device, the device does this without being told.
    pub fn advance(&mut self, seconds: f32) {
        if seconds.is_nan() || seconds <= 0.0 {
            return;
        }
        let seconds = seconds.min(MOST_AT_ONCE);
        if let Some(recording) = &mut self.recording {
            recording.advance(seconds);
        }
        let shown = self.shown();
        for source in &mut self.sources {
            if let Some((speed, pass)) = &mut source.passing {
                pass.advance(*speed, seconds, shown);
                source.place = pass.place(shown);
                source.show(&self.engine, shown);
            }
        }
        let Some(sound) = &mut self.silent else {
            return;
        };
        let frames = (seconds * SILENT_RATE as f32) as usize;
        sound.resize(frames * 2, 0.0);
        self.engine.render(sound);
    }

    /// Opens the description at `path` in place of the description that is open, if there is one.
    /// The session reads the description from its file, and also reads the files that the description names.
    ///
    /// When the session reads the same description again, everything that can stay the same stays the same.
    /// A parameter keeps the value that it was moved to, unless the value that it starts at has changed.
    /// An event is still played from the source or from no place, as it was set before.
    /// An event that loops and was playing plays again.
    /// [`Session::undo`] goes back to what the description said before the session read it again, even if that text was changed here and not saved.
    ///
    /// On an error, the description that was open is still open, and it is as it was.
    pub fn open(&mut self, path: &Path) -> Result<(), OpenError> {
        let text = std::fs::read_to_string(path).map_err(|error| DescriptionError {
            line: 0,
            column: 0,
            message: say!(
                "cannot read \"{file}\": {error}",
                file = path.display().to_string(),
                error = error.to_string()
            ),
        })?;
        let before = self
            .open
            .as_ref()
            .filter(|open| open.path == path)
            .map(|open| open.text.clone());
        // The files are read again, unless other threads have just read them for this description.
        if self.warmed.take().as_deref() != Some(path) {
            self.files.clear();
        }
        self.load(path, text.clone(), None)?;
        if let Some(open) = &mut self.open {
            open.saved = text;
            if let Some(before) = before.filter(|before| *before != open.text) {
                open.undone.push(before);
                open.redone.clear();
            }
        }
        Ok(())
    }

    /// Starts a new description at `path`.
    /// The session writes there the text that describes a bank with nothing in it ([`structure::NEW`]).
    /// Then the session opens this description in place of the description that is open, if there is one.
    ///
    /// When a file is already at `path`, the session writes over the file if `over` says so.
    /// If `over` does not say so, this is an error, and the session writes nothing.
    /// When the session writes over the description that is open, [`Session::undo`] goes back to what that description said.
    pub fn create(&mut self, path: &Path, over: bool) -> Result<(), OpenError> {
        let mut file = std::fs::OpenOptions::new();
        file.write(true);
        if over {
            file.create(true).truncate(true);
        } else {
            file.create_new(true);
        }
        file.open(path)
            .and_then(|mut file| file.write_all(structure::NEW.as_bytes()))
            .map_err(|error| DescriptionError {
                line: 0,
                column: 0,
                message: if error.kind() == std::io::ErrorKind::AlreadyExists {
                    say!(
                        "cannot create \"{file}\": this file already exists",
                        file = path.display().to_string()
                    )
                } else {
                    say!(
                        "cannot write \"{file}\": {error}",
                        file = path.display().to_string(),
                        error = error.to_string()
                    )
                },
            })?;
        self.open(path)
    }

    /// Loads the bank that `text` describes in place of the bank that is open.
    /// `text` is what the description at `path` says, or what the session makes that description say here.
    /// If `renamed` says so, one item has a different name in `text` than it had before, and the item is still the same item.
    fn load(
        &mut self,
        path: &Path,
        text: String,
        renamed: Option<&(Item, String)>,
    ) -> Result<(), OpenError> {
        // While this session loads, it tells nothing to the session that records.
        // That session does the same load by itself after this one, and so it gets to the same state.
        let Some(mut recording) = self.recording.take() else {
            return self.load_alone(path, text, renamed);
        };
        let result = self.load_alone(path, text.clone(), renamed);
        // The other session gets the files that this session read and the sounds that this session decoded, so it reads no file and decodes no sound.
        recording.twin.files = self.files.clone();
        recording.twin.sounds = self.sounds.copy();
        let _ = recording.twin.load_alone(path, text, renamed);
        self.recording = Some(recording);
        result
    }

    /// Loads the description `text`, which is the description of the file at `path`, in place of the description that is open.
    fn load_alone(
        &mut self,
        path: &Path,
        text: String,
        renamed: Option<&(Item, String)>,
    ) -> Result<(), OpenError> {
        let folder = path.parent().unwrap_or(Path::new(""));
        let files = &mut self.files;
        // What tells each file from other files, in the order in which the description asks for the files.
        let mut keys: Vec<FileKey> = Vec::new();
        let bank = Bank::from_description(&text, |file| {
            let file = folder.join(file);
            if let Some((key, read)) = files.get(&file) {
                keys.push(*key);
                return Ok(read.to_vec());
            }
            let read = std::fs::read(&file)?;
            let key = built::file_key(&read);
            keys.push(key);
            files.insert(file, (key, Arc::from(read.as_slice())));
            Ok(read)
        })?;
        // A description asks for one file for each sound, in the order of its sounds.
        // If this is ever not so, each file is told apart by its bytes, which gives the same result and takes more time.
        if keys.len() != bank.sounds.len() {
            keys = bank
                .sounds
                .iter()
                .map(|sound| built::file_key(&sound.data))
                .collect();
        }
        let again = self.open.as_ref().is_some_and(|open| open.path == path);
        // What was happening before the load, so that the session can continue it after the load.
        let playing: Vec<String> = match &self.open {
            Some(open) => {
                let instances = self.instances(open);
                open.model
                    .events
                    .iter()
                    .zip(instances)
                    .filter(|(event, instances)| event.looping && *instances > 0)
                    .map(|(event, _)| event.name.clone())
                    .collect()
            }
            None => Vec::new(),
        };
        let moved: Vec<(String, f32, f32)> = match &self.open {
            Some(open) => open
                .model
                .parameters
                .iter()
                .zip(&open.values)
                .map(|(parameter, value)| (parameter.name.clone(), parameter.value, *value))
                .collect(),
            None => Vec::new(),
        };
        let said: Vec<(String, Option<usize>)> = match &self.open {
            Some(open) => open
                .model
                .events
                .iter()
                .zip(&open.from)
                .map(|(event, from)| (event.name.clone(), *from))
                .collect(),
            None => Vec::new(),
        };
        // The buses that were told to wait, the buses that are muted, and the buses that are heard alone.
        // Each bus is known by its name, and by whether it is the master.
        let marked = |marks: fn(&Open) -> &[bool]| -> Vec<(String, bool)> {
            match &self.open {
                Some(open) => open
                    .model
                    .buses
                    .iter()
                    .zip(marks(open))
                    .filter(|(_, marked)| **marked)
                    .map(|(bus, _)| (bus.name.clone(), bus.depth == 0))
                    .collect(),
                None => Vec::new(),
            }
        };
        let waited = marked(|open| &open.paused);
        let hushed = marked(|open| &open.muted);
        let alone = marked(|open| &open.solo);

        // Names belong to the whole engine, so the session takes the old bank out of the engine before it puts the new bank in.
        // The sounds are decoded one time and kept, so only what is light is made again (see [`crate::built`]).
        let previous = self.open.take();
        if let Some(previous) = &previous {
            built::take_down(&self.engine, &previous.built);
            // The parameters that let the events of the old bank be heard go after these events.
            // If they went first, an event that is not heard would be heard for a moment before it ends.
            for parameter in previous.heard.iter().flatten() {
                self.engine.remove_parameter(*parameter);
            }
        }
        // The facts about the text: where the text is, what its file says, and what the text was before.
        struct Told {
            path: PathBuf,
            text: String,
            saved: String,
            undone: Vec<String>,
            redone: Vec<String>,
            made: Option<PathBuf>,
        }
        let made = built::build(&self.engine, &bank, &keys, &mut self.sounds);
        let (result, bank, told) = match made {
            Ok(made) => {
                let told = match previous {
                    // This is the same description, and it now says something different.
                    Some(previous) if again => Told {
                        path: previous.path,
                        text,
                        saved: previous.saved,
                        undone: previous.undone,
                        redone: previous.redone,
                        made: previous.made,
                    },
                    _ => Told {
                        path: path.to_owned(),
                        saved: text.clone(),
                        text,
                        undone: Vec::new(),
                        redone: Vec::new(),
                        made: None,
                    },
                };
                (Ok(()), (bank, made, keys), told)
            }
            Err(error) => {
                // Go back to the description that was open before, which loaded one time already.
                let Some(previous) = previous else {
                    return Err(error.into());
                };
                let again = built::build(
                    &self.engine,
                    &previous.bank,
                    &previous.keys,
                    &mut self.sounds,
                );
                match again {
                    Ok(made) => {
                        let told = Told {
                            path: previous.path,
                            text: previous.text,
                            saved: previous.saved,
                            undone: previous.undone,
                            redone: previous.redone,
                            made: previous.made,
                        };
                        (
                            Err(error.into()),
                            (previous.bank, made, previous.keys),
                            told,
                        )
                    }
                    Err(_) => {
                        // Nothing is open now, so nothing shows that the master waits or is muted, and nothing can change this.
                        self.engine.set_bus_paused(BusId::MASTER, false);
                        self.engine.set_bus_gain(BusId::MASTER, self.volume);
                        return Err(error.into());
                    }
                }
            }
        };
        let (bank, made, keys) = bank;
        // The files that the bank no longer uses are forgotten.
        let used: Vec<(FileKey, bool)> = keys
            .iter()
            .zip(&bank.sounds)
            .map(|(key, sound)| (*key, sound.streamed))
            .collect();
        self.sounds.keep_only(&used);
        // Whether the description that is open now is the description that was open before, either read again or put back.
        // A different description starts with the state that it describes.
        let same = again || result.is_err();
        let (mut playing, mut moved, mut said, mut waited, mut hushed, mut alone) = if same {
            (playing, moved, said, waited, hushed, alone)
        } else {
            Default::default()
        };
        // What the session kept about an item under its old name, the session now keeps under the name that the item has now.
        if let (Ok(()), Some((item, to))) = (&result, renamed) {
            match item {
                Item::Event(from) => {
                    let events = playing
                        .iter_mut()
                        .chain(said.iter_mut().map(|(name, _)| name));
                    for name in events.filter(|name| *name == from) {
                        name.clone_from(to);
                    }
                }
                Item::Parameter(from) => {
                    for (name, ..) in moved.iter_mut().filter(|(name, ..)| name == from) {
                        name.clone_from(to);
                    }
                }
                Item::Bus(from) => {
                    let marks = waited.iter_mut().chain(&mut hushed).chain(&mut alone);
                    let buses = marks.filter(|(_, master)| !master);
                    for (name, _) in buses.filter(|(name, _)| name == from) {
                        name.clone_from(to);
                    }
                }
                _ => {}
            }
        }
        let model = match Description::new(told.text.as_str()) {
            Ok(description) => Model::described(&bank, &description),
            Err(_) => Model::of(&bank),
        };
        let mut open = Open {
            path: told.path,
            text: told.text,
            saved: told.saved,
            undone: told.undone,
            redone: told.redone,
            made: told.made,
            keys,
            buses: model
                .buses
                .iter()
                .map(|bus| {
                    self.engine
                        .find_bus(&bus.name)
                        .filter(|_| bus.depth > 0)
                        .unwrap_or(BusId::MASTER)
                })
                .collect(),
            events: made.events.clone(),
            parameters: model
                .parameters
                .iter()
                .filter_map(|parameter| self.engine.find_parameter(&parameter.name))
                .collect(),
            auditions: made.auditions.iter().copied().map(Some).collect(),
            built: made,
            values: model.parameters.iter().map(|row| row.value).collect(),
            problems: checks::of(&bank),
            over: Cell::new(false),
            voices: RefCell::default(),
            // An event that has a place is played from the first source, until the caller says another source.
            from: model
                .events
                .iter()
                .map(|event| {
                    said.iter()
                        .find(|(name, _)| *name == event.name)
                        .map_or(event.placed.then_some(0), |(_, from)| *from)
                })
                .collect(),
            paused: model
                .buses
                .iter()
                .map(|bus| waited.contains(&(bus.name.clone(), bus.depth == 0)))
                .collect(),
            muted: model
                .buses
                .iter()
                .map(|bus| hushed.contains(&(bus.name.clone(), bus.depth == 0)))
                .collect(),
            solo: model
                .buses
                .iter()
                .map(|bus| alone.contains(&(bus.name.clone(), bus.depth == 0)))
                .collect(),
            heard: Vec::new(),
            model,
            bank,
        };
        // Each event gets a parameter of the studio that lets the event be heard or not.
        // The curve gives the value of the parameter as it is: 1 leaves the gain of the event as it is, and 0 leaves nothing of it.
        open.heard = open
            .events
            .iter()
            .map(|&event| {
                let parameter = self.engine.create_parameter(1.0);
                let curve = Curve::linear((0.0, 0.0), (1.0, 1.0));
                let bound = self.engine.bind(parameter, Target::EventGain(event), curve);
                if bound.is_err() {
                    self.engine.remove_parameter(parameter);
                }
                bound.ok().map(|_| parameter)
            })
            .collect();
        // The buses of the bank are new in the engine, and so are the events.
        // So the session tells the engine again which buses are muted, and which events are heard.
        // The session does this before it plays anything.
        settle_gains(&self.engine, self.volume, &open);
        settle_heard(&self.engine, &open);
        // The buses of the bank are new in the engine, so the session tells the engine again which of them wait.
        // The master is the same bus as before, so the session tells the master in both cases.
        // The session does this before it plays anything, so that what plays into a bus that waits starts only when the bus continues.
        let buses = open.model.buses.iter().zip(&open.buses).zip(&open.paused);
        for ((bus, &id), &paused) in buses {
            if bus.depth == 0 || (paused && id != BusId::MASTER) {
                self.engine.set_bus_paused(id, paused);
            }
        }
        // An event that says nothing about distance fades evenly up to the edge of the plan.
        // In a game, such an event fades as the game says.
        // The sources stay on the plan.
        self.engine
            .set_attenuation(Attenuation::linear(open.model.reach));
        for source in &mut self.sources {
            source.place = source.place.within(open.model.reach);
        }
        // The listener stays on the plan too.
        if self.listener.distance() > open.model.reach {
            self.listener = self.listener.within(open.model.reach);
            self.show_listener();
        }
        // A different description is shown in full.
        // The same description is shown up to the same distance as before, if its plan still reaches further than that.
        self.shown = self
            .shown
            .filter(|_| same)
            .and_then(|shown| plan::shown_within(shown, open.model.reach));
        let shown = self.shown.unwrap_or(open.model.reach);
        for source in &mut self.sources {
            if let Some((_, pass)) = &mut source.passing {
                pass.nearest = pass.nearest.within(open.model.reach);
                source.place = pass.place(shown);
            }
            source.show(&self.engine, shown);
        }
        for (index, row) in open.model.parameters.iter().enumerate() {
            let kept = moved
                .iter()
                .find(|(name, started_at, _)| *name == row.name && *started_at == row.value);
            if let Some(&(_, _, value)) = kept {
                let value = value.clamp(row.range.0, row.range.1);
                open.values[index] = value;
                if let Some(&id) = open.parameters.get(index) {
                    self.engine.set_parameter(id, value);
                }
            }
        }
        self.open = Some(open);
        for name in playing {
            self.play_named(&name);
        }
        result
    }

    /// Reads the open description again, if a description is open.
    /// The session reads the file of the description and the files that the description names.
    /// The session does this even when the description was changed here.
    pub fn reload(&mut self) -> Result<(), OpenError> {
        match self.path().map(Path::to_owned) {
            Some(path) => self.open(&path),
            None => Ok(()),
        }
    }

    /// Looks at the file of the description again, because the file may have been written from somewhere else.
    /// If the file says something different from the open description, the session reads the file.
    /// There is one exception: when the open description was changed here and not saved, the session changes neither the file nor the open description.
    /// Then the person at the window must say which one stays ([`Session::save`], or [`Session::reload`]).
    pub fn refresh(&mut self) -> Result<Refreshed, OpenError> {
        match self.would_refresh()? {
            Refreshed::Read => {
                let path = self.path().map(Path::to_owned).unwrap_or_default();
                self.open(&path).map(|()| Refreshed::Read)
            }
            other => Ok(other),
        }
    }

    /// Tells what [`Session::refresh`] would do at this moment, and does not do it.
    /// The answer [`Refreshed::Read`] means that the session would read the description again.
    pub fn would_refresh(&self) -> Result<Refreshed, OpenError> {
        let Some(open) = &self.open else {
            return Ok(Refreshed::Same);
        };
        let path = &open.path;
        let there = std::fs::read_to_string(path).map_err(|error| DescriptionError {
            line: 0,
            column: 0,
            message: say!(
                "cannot read \"{file}\": {error}",
                file = path.display().to_string(),
                error = error.to_string()
            ),
        })?;
        Ok(if there == open.saved {
            Refreshed::Same
        } else if open.text != open.saved && there != open.text {
            Refreshed::Apart
        } else {
            Refreshed::Read
        })
    }

    /// Starts to read and to decode, on other threads, the sound files that the description at `path` names.
    /// To decode the sounds of a large bank takes time, and in this way the caller does not wait for it.
    /// The caller looks at the work from time to time, and opens the description when the work is done (see [`Session::open_warm`]).
    /// Nothing changes in the session during this time, so the bank that is open stays as it is and plays on.
    ///
    /// Returns nothing when there is nothing to read: the description cannot be read, or it names no sound.
    /// In that case the caller opens the description in the usual way, which also says what is wrong with it.
    pub fn warm(&self, path: &Path) -> Option<Warming> {
        let text = std::fs::read_to_string(path).ok()?;
        let folder = path.parent().unwrap_or(Path::new(""));
        // The description is read without its sound files, to know which files it names.
        let bank = Bank::from_description(&text, |_| Ok(Vec::new())).ok()?;
        let description = Description::new(text.as_str()).ok()?;
        let mut wanted: Vec<Wanted> = Vec::new();
        for (place, sound) in bank.sounds.iter().enumerate() {
            let named = [
                Step::Field("sounds"),
                Step::Index(place),
                Step::Field("file"),
            ];
            let Some(file) = description.string_at(&named) else {
                continue;
            };
            let file = folder.join(file);
            // Two sounds can use the same file, and the file is then read one time.
            let asked = |one: &Wanted| one.file == file && one.streamed == sound.streamed;
            if !wanted.iter().any(asked) {
                wanted.push(Wanted {
                    file,
                    name: sound.name.clone(),
                    streamed: sound.streamed,
                });
            }
        }
        (!wanted.is_empty()).then(|| Warming::start(wanted, self.sounds.kept()))
    }

    /// Takes the sound files that other threads read for the description at `path`.
    fn adopt(&mut self, path: &Path, warming: Warming) {
        self.files.clear();
        for warmed in warming.into_read() {
            if let Some(decoded) = warmed.decoded {
                self.sounds
                    .keep(warmed.key, warmed.wanted.streamed, decoded);
            }
            self.files
                .insert(warmed.wanted.file, (warmed.key, Arc::from(warmed.data)));
        }
        self.warmed = Some(path.to_owned());
    }

    /// Opens the description at `path`, with the sound files that `warming` read for it (see [`Session::warm`]).
    /// The result is the result of [`Session::open`], and the session does not read and decode these files again.
    /// A file that `warming` could not read or decode is read in the usual way, which gives the error to return.
    pub fn open_warm(&mut self, path: &Path, warming: Warming) -> Result<(), OpenError> {
        self.adopt(path, warming);
        let result = self.open(path);
        self.warmed = None;
        result
    }

    /// Looks at the file of the open description again, with the sound files that `warming` read for it.
    /// The result is the result of [`Session::refresh`].
    pub fn refresh_warm(&mut self, warming: Warming) -> Result<Refreshed, OpenError> {
        let Some(path) = self.path().map(Path::to_owned) else {
            return Ok(Refreshed::Same);
        };
        self.adopt(&path, warming);
        let result = self.refresh();
        self.warmed = None;
        result
    }

    /// Returns what the open description says, as it is here.
    pub fn text(&self) -> Option<&str> {
        self.open.as_ref().map(|open| open.text.as_str())
    }

    /// Returns the bank that the open description describes.
    pub fn bank(&self) -> Option<&Bank> {
        self.open.as_ref().map(|open| &open.bank)
    }

    /// Tells whether the open description says something here that its file does not say.
    pub fn is_modified(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.text != open.saved)
    }

    /// Changes the open description, and loads what the description then says.
    /// On an error, nothing has changed.
    /// The error can come from the change, or from loading the result of the change.
    fn change(
        &mut self,
        change: impl FnOnce(&mut Description) -> Result<(), DescriptionError>,
        renamed: Option<&(Item, String)>,
    ) -> Result<(), OpenError> {
        let Some(open) = &self.open else {
            return Ok(());
        };
        let (path, before) = (open.path.clone(), open.text.clone());
        let mut description = Description::new(before.clone())?;
        change(&mut description)?;
        let after = description.into_text();
        if after == before {
            return Ok(());
        }
        self.load(&path, after, renamed)?;
        if let Some(open) = &mut self.open {
            open.undone.push(before);
            open.redone.clear();
        }
        Ok(())
    }

    /// Writes `value` at the end of `path` in the open description, as [`Description::set`] does, and loads what the description then says.
    /// If the description then no longer describes a bank that loads, the session leaves the description as it was.
    pub fn set(&mut self, path: &[Step], value: &str) -> Result<(), OpenError> {
        self.change(|description| description.set(path, value), None)
    }

    /// Removes what is at the end of `path` in the open description, as [`Description::remove`] does, and loads what the description then says.
    pub fn remove(&mut self, path: &[Step]) -> Result<(), OpenError> {
        self.change(|description| description.remove(path).map(|_| ()), None)
    }

    /// Makes a change to the open description that a form asked for (see [`crate::forms`]), and loads what the description then says.
    pub fn edit(&mut self, edit: &Edit) -> Result<(), OpenError> {
        self.change(|description| edit.apply(description), None)
    }

    /// Makes a change to the open description that is made of several edits (see [`crate::structure`]).
    /// The session makes all the edits or none of them.
    /// For going back, the edits count as one change.
    /// An item that the change gives a different name to is still the same item.
    /// An event that was playing continues to play under its new name, and a parameter stays at the value that it was moved to.
    pub fn make(&mut self, change: &Change) -> Result<(), OpenError> {
        self.change(
            |description| change.apply(description),
            change.renamed.as_ref(),
        )
    }

    /// Returns what can be changed for `item` in the open description.
    /// Returns `None` if the open description has no such item.
    pub fn form(&self, item: &Item) -> Option<Form> {
        let open = self.open.as_ref()?;
        let description = Description::new(open.text.as_str()).ok()?;
        forms::form(&open.bank, &description, item)
    }

    /// Tells whether there is something to go back to, and whether there is something to go forward to again.
    pub fn can_undo(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| !open.undone.is_empty())
    }

    pub fn can_redo(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| !open.redone.is_empty())
    }

    /// Goes back to what the description said before its last change.
    /// Returns whether there was something to go back to.
    pub fn undo(&mut self) -> Result<bool, OpenError> {
        self.step(|open| (&mut open.undone, &mut open.redone))
    }

    /// Goes forward again to what [`Session::undo`] went back from.
    pub fn redo(&mut self) -> Result<bool, OpenError> {
        self.step(|open| (&mut open.redone, &mut open.undone))
    }

    /// Makes the description say the last text that `from` holds, and keeps in `to` what the description said before.
    fn step(
        &mut self,
        ends: impl Fn(&mut Open) -> (&mut Vec<String>, &mut Vec<String>),
    ) -> Result<bool, OpenError> {
        let Some(open) = &mut self.open else {
            return Ok(false);
        };
        let (path, now) = (open.path.clone(), open.text.clone());
        let Some(then) = ends(open).0.pop() else {
            return Ok(false);
        };
        let result = self.load(&path, then.clone(), None);
        if let Some(open) = &mut self.open {
            match result {
                Ok(()) => ends(open).1.push(now),
                // This text loaded when it was the open text.
                // If this text no longer loads, because a file that it names is gone, the session keeps the text so that the user can still go to it.
                Err(_) => ends(open).0.push(then),
            }
        }
        result.map(|()| true)
    }

    /// Writes the open description to its file, as the description is here.
    pub fn save(&mut self) -> std::io::Result<()> {
        if let Some(open) = &mut self.open {
            std::fs::write(&open.path, &open.text)?;
            open.saved.clone_from(&open.text);
        }
        Ok(())
    }

    /// Writes the bank of the open description to `path`, as one file that a game loads (see `arioso::Bank::from_bytes`).
    /// This file holds the sounds themselves, and not the names of their files.
    /// The `arioso-bank` tool makes the same file from a description.
    ///
    /// The bank is the bank that is loaded here, so it holds the changes that were made here, saved or not.
    /// The session keeps `path`, and offers it the next time (see [`Session::bank_file`]).
    /// The session does not write over the description itself.
    pub fn make_bank(&mut self, path: &Path) -> std::io::Result<Made> {
        let no = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, why.to_owned());
        let Some(open) = &mut self.open else {
            return Err(no(tr("no description is open")));
        };
        let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => a == b,
        };
        if same(path, &open.path) {
            return Err(no(tr("this is the file of the description")));
        }
        let file = open.bank.to_bytes();
        std::fs::write(path, &file)?;
        open.made = Some(path.to_owned());
        Ok(Made {
            bytes: file.len(),
            sounds: open.bank.sounds.len(),
            buses: open.bank.buses.len(),
            events: open.bank.events.len(),
            parameters: open.bank.parameters.len(),
            curves: open.bank.bindings.len(),
        })
    }

    /// Returns the file where the bank of the open description was last made, if it was made since the description was opened.
    pub fn bank_file(&self) -> Option<&Path> {
        self.open.as_ref()?.made.as_deref()
    }

    /// Returns the file that the studio offers for the bank of the open description: the file where the bank was last made, or a file beside the description (see [`bank_file_for`]).
    pub fn bank_file_to_offer(&self) -> Option<PathBuf> {
        let open = self.open.as_ref()?;
        Some(match &open.made {
            Some(made) => made.clone(),
            None => bank_file_for(&open.path),
        })
    }

    /// Writes the open description to another file, and goes on with that file as the file of the description.
    /// The file that the description had before stays as it is.
    ///
    /// A description names the files of its sounds from its own folder.
    /// When the new file is in another folder, the session writes these names again, so that they lead to the same files from the new folder.
    /// The sound files themselves stay where they are.
    /// In that case the session also forgets the changes that could be undone, because their texts name the files from the old folder.
    ///
    /// The bank that is loaded does not change, so everything that plays continues to play.
    /// Returns whether the names of the sound files were written again.
    /// On an error, nothing has changed.
    pub fn save_as(&mut self, path: &Path) -> std::io::Result<bool> {
        let no = |why: String| std::io::Error::new(std::io::ErrorKind::InvalidInput, why);
        let Some(open) = &mut self.open else {
            return Err(no(tr("no description is open").to_owned()));
        };
        let folder_of = |file: &Path| {
            let whole = std::path::absolute(file).unwrap_or_else(|_| file.to_owned());
            whole.parent().map(Path::to_owned).unwrap_or_default()
        };
        let (from, to) = (folder_of(&open.path), folder_of(path));
        let moved = from != to;
        let text = if moved {
            let mut description =
                Description::new(open.text.as_str()).map_err(|error| no(error.to_string()))?;
            for sound in 0..open.bank.sounds.len() {
                let file = [
                    Step::Field("sounds"),
                    Step::Index(sound),
                    Step::Field("file"),
                ];
                let Some(named) = description.string_at(&file) else {
                    continue;
                };
                let from_there =
                    structure::named_from(&to, &from.join(&named)).ok_or_else(|| {
                        no(say!("{named} cannot be named from the new folder", named))
                    })?;
                description
                    .set(&file, &Description::string(&from_there))
                    .map_err(|error| no(error.to_string()))?;
            }
            description.into_text()
        } else {
            open.text.clone()
        };
        std::fs::write(path, &text)?;
        open.path = path.to_owned();
        open.saved.clone_from(&text);
        if moved {
            if let Ok(description) = Description::new(text.as_str()) {
                open.model = Model::described(&open.bank, &description);
            }
            open.text = text;
            open.undone.clear();
            open.redone.clear();
            // The files that the session read are kept under the names that they had from the old folder.
            self.files.clear();
        }
        // The session that records has the same description, so it has it under the same name and with the same text.
        let (path, text) = (open.path.clone(), open.text.clone());
        let twin = self.recording.as_mut();
        if let Some(twin) = twin.and_then(|recording| recording.twin.open.as_mut()) {
            twin.path = path;
            twin.text = text;
        }
        Ok(moved)
    }

    /// Returns where the open description is.
    pub fn path(&self) -> Option<&Path> {
        self.open.as_ref().map(|open| open.path.as_path())
    }

    /// Returns the things that the studio shows for the open description.
    pub fn model(&self) -> Option<&Model> {
        self.open.as_ref().map(|open| &open.model)
    }

    /// Starts to record what the session plays, and returns whether it did.
    /// The session does not start when no description is open, or when it records already.
    ///
    /// From then on, a second session beside this one is told everything that this session is told, and what it plays is kept (see [`Session::stop_recording`]).
    /// The second session starts as this session is: the same description, the same places, the same values of the parameters, and the same buses that wait, that are muted, and that are heard alone.
    /// An event that loops and that is playing plays in it from its start.
    /// A sound that is already playing and that does not loop is not in the recording.
    ///
    /// The recording is what the bank plays, at full volume: the volume of the session changes what is heard and not what is recorded.
    /// Where an event chooses by chance, for example one of several sounds, the second session chooses by itself, so the recording can differ there from what is heard.
    pub fn start_recording(&mut self) -> bool {
        if self.recording.is_some() {
            return false;
        }
        let Some(open) = &self.open else {
            return false;
        };
        // The recording has the rate of what is heard, so that it holds the same sound.
        let rate = self.engine.device_sample_rate().unwrap_or(SILENT_RATE);
        let mut twin = Session::of(AudioEngine::offline(rate), Some(Vec::new()));
        twin.files = self.files.clone();
        twin.sounds = self.sounds.copy();
        if twin
            .load_alone(&open.path, open.text.clone(), None)
            .is_err()
        {
            return false;
        }
        // The plan: the listener, and each source with what it has.
        twin.set_speed_of_sound(self.sound_speed);
        twin.set_listener(self.listener);
        twin.set_facing(self.facing);
        twin.shown = self.shown;
        let shown = twin.shown();
        for (index, source) in self.sources.iter().enumerate() {
            if index > 0 {
                twin.add_source();
            }
            let same = &mut twin.sources[index];
            same.place = source.place;
            same.occlusion = source.occlusion;
            same.obstruction = source.obstruction;
            twin.engine
                .set_emitter_occlusion(same.emitter, same.occlusion);
            twin.engine
                .set_emitter_obstruction(same.emitter, same.obstruction);
            same.show(&twin.engine, shown);
        }
        twin.chosen = self.chosen;
        // What was set for each event, each parameter and each bus.
        let model = &open.model;
        for event in 0..model.events.len() {
            twin.set_source_of(event, self.source_of(event).flatten());
        }
        for parameter in 0..model.parameters.len() {
            if let Some(value) = self.parameter(parameter) {
                twin.set_parameter(parameter, value);
            }
        }
        for bus in 0..model.buses.len() {
            if self.is_bus_muted(bus) == Some(true) {
                twin.set_bus_muted(bus, true);
            }
            if self.is_bus_solo(bus) == Some(true) {
                twin.set_bus_solo(bus, true);
            }
        }
        // An engine goes to a new value over a short time, so that nothing clicks.
        // The second session is given this time before anything plays, so that it starts at rest, as this session is.
        for _ in 0..2 {
            twin.advance(MOST_AT_ONCE);
        }
        // A bus that waits stops where it is, so the buses are told to wait only now, when they are at rest.
        for bus in 0..model.buses.len() {
            if self.is_bus_paused(bus) == Some(true) {
                twin.set_bus_paused(bus, true);
            }
        }
        // Then the sources that move start to move, from where they are in this session.
        for (same, source) in twin.sources.iter_mut().zip(&self.sources) {
            same.passing = source.passing;
            same.show(&twin.engine, shown);
        }
        // The events that loop and that are playing.
        let instances = self.instances(open);
        for (event, (row, instances)) in model.events.iter().zip(instances).enumerate() {
            if row.looping && instances > 0 {
                twin.play(event);
            }
        }
        self.recording = Some(Recording {
            twin: Box::new(twin),
            take: Take::new(rate),
        });
        true
    }

    /// Returns a file to offer for what was recorded.
    /// This is a WAV file beside the description, with the name of the description, and with a number after it when a file with this name is already there.
    /// So the file that is offered is never a file of the bank.
    pub fn take_file_to_offer(&self) -> Option<PathBuf> {
        let path = self.path()?;
        let stem = path.file_stem()?.to_string_lossy();
        let names = (1u32..).map(|count| match count {
            1 => format!("{stem}.wav"),
            count => format!("{stem}-{count}.wav"),
        });
        names
            .map(|name| path.with_file_name(name))
            .find(|file| !file.exists())
    }

    /// Makes the take that is being recorded a take that can be only `longest` seconds long, with nothing in it.
    #[cfg(test)]
    pub fn record_no_longer_than(&mut self, longest: u32) {
        if let Some(recording) = &mut self.recording {
            recording.take = Take::lasting(recording.take.rate(), longest);
        }
    }

    /// Stops to record, and returns what was recorded since [`Session::start_recording`].
    /// Returns nothing when the session does not record.
    pub fn stop_recording(&mut self) -> Option<Take> {
        self.recording.take().map(|recording| recording.take)
    }

    /// Returns the length of what was recorded up to now, in seconds, when the session records.
    pub fn recorded(&self) -> Option<f32> {
        Some(self.recording.as_ref()?.take.seconds())
    }

    /// Tells whether the session records, and what it recorded is as long as a take can be (see [`crate::take::LONGEST`]).
    /// Nothing more is recorded then, until the caller stops the recording and starts another.
    pub fn recording_is_full(&self) -> bool {
        let recording = self.recording.as_ref();
        recording.is_some_and(|recording| recording.take.is_full())
    }

    /// Plays an instance of the event on that line of the model.
    ///
    /// The session plays the event from the place of its source, or from no place, as the event was set (see [`Session::set_source_of`]).
    /// An event from no place is played as it is, the same in both ears, wherever the sources are and whatever they do.
    pub fn play(&self, event: usize) {
        if let Some(recording) = &self.recording {
            recording.twin.play(event);
        }
        let Some(open) = &self.open else { return };
        let (Some(&id), Some(&from)) = (open.events.get(event), open.from.get(event)) else {
            return;
        };
        let voice = match from.and_then(|source| self.sources.get(source)) {
            Some(source) => self.engine.post_event_on(source.emitter, id),
            None => self.engine.post_event(id, VoicePosition::Fixed),
        };
        self.started(voice, Played::Event(event));
    }

    /// Keeps a voice that was just started, and forgets the voices that have ended.
    fn started(&self, voice: VoiceId, played: Played) {
        if let Some(open) = &self.open {
            let mut voices = open.voices.borrow_mut();
            voices.retain(|(voice, _)| self.engine.is_voice_active(*voice));
            voices.push((voice, played));
        }
    }

    /// Returns the voices that play the sound on that line of the model, oldest first, with how far each one has come.
    /// With `event`, only the voices of the event on that line of the model are returned.
    fn voices_in(&self, sound: usize, event: Option<usize>) -> Vec<(VoiceId, VoiceProgress)> {
        let Some(open) = &self.open else {
            return Vec::new();
        };
        let voices = open.voices.borrow();
        let playing = voices.iter().filter_map(|&(voice, played)| {
            let plays_it = match played {
                Played::Alone(alone) => event.is_none() && alone == sound,
                Played::Event(from) => {
                    // The engine says which of its sounds the event chose for this voice.
                    let chosen = self.engine.voice_sound(voice)?;
                    let name = open.bank.events.get(from)?.sounds.get(chosen)?;
                    event.is_none_or(|event| event == from)
                        && open.bank.sounds.get(sound)?.name == *name
                }
            };
            if !plays_it {
                return None;
            }
            Some((voice, self.engine.voice_progress(voice)?))
        });
        playing.collect()
    }

    /// Returns the places that the sound on that line of the model has reached, in seconds from its start: one for each voice that plays the sound, with the voice that was started last at the end.
    ///
    /// With `event`, only the voices of the event on that line of the model are told.
    /// Without it, the voices of every event are told, and also the voices that play the sound as it is (see [`Session::hear`]).
    pub fn playheads(&self, sound: usize, event: Option<usize>) -> Vec<f64> {
        let voices = self.voices_in(sound, event).into_iter();
        voices.map(|(_, progress)| progress.position).collect()
    }

    /// Makes the voice that was started last, among the voices that [`Session::playheads`] tells for the same sound and event, go on from another place, in seconds from the start of the sound.
    /// A place after the end of what the voice plays is ignored, because the voice would end there, or go to a later lap of its loop.
    /// Returns whether there is such a voice.
    pub fn seek(&self, sound: usize, event: Option<usize>, seconds: f64) -> bool {
        if let Some(recording) = &self.recording {
            recording.twin.seek(sound, event, seconds);
        }
        let Some((voice, progress)) = self.voices_in(sound, event).pop() else {
            return false;
        };
        if progress.length.is_none_or(|length| seconds < length) {
            self.engine.seek(voice, seconds);
        }
        true
    }

    /// Sets whether the event on that line of the model is played from the place of a source.
    /// If it is, this source is the source that is chosen at the moment (see [`Session::choose`]).
    /// This changes what the event plays from then on, and does not change what is playing now.
    pub fn set_placed(&mut self, event: usize, placed: bool) {
        self.set_source_of(event, placed.then_some(self.chosen));
    }

    /// Tells whether the event on that line of the model is played from the place of a source.
    pub fn is_placed(&self, event: usize) -> Option<bool> {
        Some(self.source_of(event)?.is_some())
    }

    /// Sets the source that the event on that line of the model is played from.
    /// The sources are counted from zero, and nothing is for an event that is played from no place.
    /// A source that is not there changes nothing.
    /// This changes what the event plays from then on, and does not change what is playing now: so the same event can play from two sources at the same time.
    pub fn set_source_of(&mut self, event: usize, source: Option<usize>) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_source_of(event, source);
        }
        if source.is_some_and(|source| source >= self.sources.len()) {
            return;
        }
        if let Some(said) = self.open.as_mut().and_then(|open| open.from.get_mut(event)) {
            *said = source;
        }
    }

    /// Makes the event on that line of the model be played from the next source.
    /// This is the first source for an event that was played from no place, and no place for an event that was played from the last source.
    pub fn next_source_of(&mut self, event: usize) {
        let next = match self.source_of(event) {
            Some(None) => Some(0),
            Some(Some(source)) => (source + 1 < self.sources.len()).then_some(source + 1),
            None => return,
        };
        self.set_source_of(event, next);
    }

    /// Returns the source that the event on that line of the model is played from, counted from zero.
    /// The inner value is nothing for an event that is played from no place.
    pub fn source_of(&self, event: usize) -> Option<Option<usize>> {
        self.open.as_ref()?.from.get(event).copied()
    }

    /// Returns the source that the caller moves and changes at the moment.
    fn one(&self) -> &Source {
        &self.sources[self.chosen]
    }

    fn one_mut(&mut self) -> &mut Source {
        &mut self.sources[self.chosen]
    }

    /// Returns, for each source, its place on the plan and the two ends of the line on which it passes the listener, if it does pass.
    pub fn sources(&self) -> Vec<(Place, Option<(Place, Place)>)> {
        let shown = self.shown();
        let sources = self.sources.iter();
        sources
            .map(|source| {
                (
                    source.place,
                    source.passing.map(|(_, pass)| pass.ends(shown)),
                )
            })
            .collect()
    }

    /// Returns the number of the source that is chosen, counted from zero.
    pub fn chosen(&self) -> usize {
        self.chosen
    }

    /// Chooses the source with this number, counted from zero.
    /// From then on, the functions that move the source and that change the source do so with this source.
    /// These are [`Session::set_place`], [`Session::set_passing`], [`Session::set_occlusion`], [`Session::set_obstruction`], and the functions that return what these functions set.
    /// A source that is not there changes nothing.
    pub fn choose(&mut self, source: usize) {
        if let Some(recording) = &mut self.recording {
            recording.twin.choose(source);
        }
        if source < self.sources.len() {
            self.chosen = source;
        }
    }

    /// Adds one more source, at the place of the listener, and chooses it.
    /// The new source stays where it is, and nothing is between it and the listener.
    /// Returns whether a source was added: the plan has at most [`MOST_SOURCES`] sources.
    pub fn add_source(&mut self) -> bool {
        if let Some(recording) = &mut self.recording {
            recording.twin.add_source();
        }
        if self.sources.len() >= MOST_SOURCES {
            return false;
        }
        self.sources.push(Source::at(&self.engine, self.listener));
        self.chosen = self.sources.len() - 1;
        true
    }

    /// Removes the source that is chosen, and stops what plays from it.
    /// The events that were played from it are played from the first source from then on.
    /// The source that takes the number of the removed source is chosen in its place, or the last source when there is none.
    /// Returns whether a source was removed: the plan always keeps one source.
    pub fn remove_source(&mut self) -> bool {
        if let Some(recording) = &mut self.recording {
            recording.twin.remove_source();
        }
        if self.sources.len() < 2 {
            return false;
        }
        let gone = self.sources.remove(self.chosen);
        self.engine.stop_emitter(gone.emitter);
        self.engine.remove_emitter(gone.emitter);
        if let Some(open) = &mut self.open {
            for from in open.from.iter_mut().flatten() {
                if *from == self.chosen {
                    *from = 0;
                } else if *from > self.chosen {
                    *from -= 1;
                }
            }
        }
        self.chosen = self.chosen.min(self.sources.len() - 1);
        true
    }

    /// Tells the bus on that line of the model to wait, or to continue.
    ///
    /// A bus that waits stops where it is, with the sounds that play into it, with its effects, and with the buses that play into it.
    /// A sound that is played into a bus that waits starts when the bus continues.
    /// When the bus continues, everything continues from the place where it stopped.
    /// A bus that was told to wait still waits after the session loads the same description again, for example after a change.
    /// A different description starts with no bus that waits.
    pub fn set_bus_paused(&mut self, bus: usize, paused: bool) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_bus_paused(bus, paused);
        }
        let Some(open) = &mut self.open else { return };
        let (Some(row), Some(&id), Some(said)) = (
            open.model.buses.get(bus),
            open.buses.get(bus),
            open.paused.get_mut(bus),
        ) else {
            return;
        };
        *said = paused;
        // (A bus that the engine does not have is kept under the identifier of the master, and the master is not that bus.)
        if row.depth == 0 || id != BusId::MASTER {
            self.engine.set_bus_paused(id, paused);
        }
    }

    /// Tells whether the bus on that line of the model was told to wait.
    /// A bus can also wait because a bus that it plays into was told to wait (see [`BusLevel::waits`]).
    pub fn is_bus_paused(&self, bus: usize) -> Option<bool> {
        self.open.as_ref()?.paused.get(bus).copied()
    }

    /// Mutes the bus on that line of the model, or lets it be heard again.
    ///
    /// Nothing leaves a bus that is muted: the bus gives nothing to the bus that it plays into, and nothing to the buses that it sends to.
    /// Everything continues to play, and it is heard again from the place that it has reached when the bus is heard again.
    /// What an event sends to another bus by itself does not go through the bus of the event, so it is still heard.
    /// A bus that is muted is still muted after the session loads the same description again, for example after a change.
    /// A different description starts with no bus that is muted.
    pub fn set_bus_muted(&mut self, bus: usize, muted: bool) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_bus_muted(bus, muted);
        }
        let Some(open) = &mut self.open else { return };
        if let Some(said) = open.muted.get_mut(bus) {
            *said = muted;
            settle_gains(&self.engine, self.volume, open);
        }
    }

    /// Tells whether the bus on that line of the model is muted.
    pub fn is_bus_muted(&self, bus: usize) -> Option<bool> {
        self.open.as_ref()?.muted.get(bus).copied()
    }

    /// Makes the bus on that line of the model one of the buses that are heard alone, or takes it out of these buses.
    ///
    /// While some buses are heard alone, the only sounds that are heard are the sounds that play into one of these buses, or into a bus under one of these buses.
    /// These sounds are heard with everything that they do: what they send to another bus is heard too.
    /// The other sounds continue to play, and they are heard again from the place that they have reached when no bus is heard alone.
    /// A sound that the studio plays as it is, with no event, is always heard (see [`Session::hear`]).
    /// The master cannot be heard alone, because every sound plays into it or into a bus under it.
    /// A bus that is heard alone is still heard alone after the session loads the same description again.
    /// A different description starts with no bus that is heard alone.
    pub fn set_bus_solo(&mut self, bus: usize, solo: bool) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_bus_solo(bus, solo);
        }
        let Some(open) = &mut self.open else { return };
        let is_master = open.model.buses.get(bus).is_some_and(|row| row.depth == 0);
        if let Some(said) = open.solo.get_mut(bus).filter(|_| !is_master) {
            *said = solo;
            settle_heard(&self.engine, open);
        }
    }

    /// Tells whether the bus on that line of the model is one of the buses that are heard alone.
    pub fn is_bus_solo(&self, bus: usize) -> Option<bool> {
        self.open.as_ref()?.solo.get(bus).copied()
    }

    /// Puts the source at that place, and with the source everything that is playing from the source.
    /// The source stays on the plan, no further than the plan reaches.
    /// A value that is not a place moves nothing.
    ///
    /// A source that passes by passes through that place from then on, and the source is at that place at the start.
    pub fn set_place(&mut self, place: Place) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_place(place);
        }
        if !place.is_one() {
            return;
        }
        let (reach, listener) = (self.reach(), self.listener);
        let source = self.one_mut();
        source.place = place.within(reach);
        if let Some((_, pass)) = &mut source.passing {
            *pass = Pass::past(listener, source.place);
        }
        self.show_source();
    }

    /// Tells the engine where the chosen source is and how it moves.
    fn show_source(&self) {
        self.one().show(&self.engine, self.shown());
    }

    /// Makes the source pass the listener by itself at that speed, in units of the bank for each second.
    /// The source moves in a straight line through its present place, at a right angle to the line from the listener to the source.
    /// The source goes from one edge of what the plan shows to the other edge and back (see [`Pass`] and [`Session::set_shown`]).
    /// A source that is further than what the plan shows has no room to move, so it stays.
    /// With `None`, the source stays where it is.
    /// The source moves when the caller says that time passes (see [`Session::advance`]).
    /// The sound that plays from the source is heard higher when the source comes nearer, and lower when the source goes away.
    /// This is the Doppler effect, computed with the speed of sound of the session (see [`Session::set_speed_of_sound`]).
    ///
    /// A speed of zero, or less than zero, counts as a speed of zero.
    /// A speed above [`FASTEST_PASS`] becomes [`FASTEST_PASS`].
    pub fn set_passing(&mut self, speed: Option<f32>) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_passing(speed);
        }
        let listener = self.listener;
        let source = self.one_mut();
        let was = source.passing;
        source.passing = speed.map(|speed| {
            let speed = if speed.is_nan() {
                0.0
            } else {
                speed.clamp(0.0, FASTEST_PASS)
            };
            // The source stays on the line of the pass that it is on, if it is on one.
            let pass = was.map_or(Pass::past(listener, source.place), |(_, pass)| pass);
            (speed, pass)
        });
        self.show_source();
    }

    /// Returns the speed at which the source passes the listener by itself, if the source does pass.
    pub fn passing(&self) -> Option<f32> {
        self.one().passing.map(|(speed, _)| speed)
    }

    /// Returns the two ends of the line on which the source passes the listener, if the source does pass.
    pub fn pass(&self) -> Option<(Place, Place)> {
        let passing = self.one().passing;
        passing.map(|(_, pass)| pass.ends(self.shown()))
    }

    /// Returns how many times higher than it is the sound from the source is heard, because of the movement of the source.
    /// The result is more than 1 when the source comes nearer, less than 1 when the source goes away, and 1 when the source stays.
    pub fn shift(&self) -> f32 {
        arioso::doppler(
            &self.hearing(),
            Position::from(position(self.one().place)),
            velocity(self.one().moving_within(self.shown())),
            self.sound_speed,
        )
    }

    /// Sets the speed of sound, in units of the bank for each second.
    /// An engine starts with 343, which is the speed of sound in air when the unit is the metre.
    /// A game that counts in another unit, or that has another kind of world, gives another speed to its engine: give the same speed here, to hear a source that moves as the game makes it heard.
    /// With a lower speed of sound, a source that moves is heard still higher and still lower.
    ///
    /// A speed below [`SLOWEST_SOUND`] becomes [`SLOWEST_SOUND`], and a speed above [`FASTEST_SOUND`] becomes [`FASTEST_SOUND`].
    /// A value that is not a number changes nothing.
    /// The session keeps this speed when it opens another description: a description does not say a speed of sound.
    pub fn set_speed_of_sound(&mut self, speed: f32) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_speed_of_sound(speed);
        }
        if speed.is_nan() {
            return;
        }
        self.sound_speed = speed.clamp(SLOWEST_SOUND, FASTEST_SOUND);
        self.engine.set_speed_of_sound(self.sound_speed);
    }

    /// Returns the speed of sound, in units of the bank for each second.
    pub fn speed_of_sound(&self) -> f32 {
        self.sound_speed
    }

    /// Returns the place of the source on the plan.
    pub fn place(&self) -> Place {
        self.one().place
    }

    /// Returns the place of the source as the listener sees it: how far to the right of the listener, and how far ahead of the listener.
    pub fn seen(&self) -> Place {
        self.one().place.seen_from(self.listener, self.facing)
    }

    /// Puts the listener at this place of the plan.
    /// The listener stays on the plan, no further than the plan reaches.
    /// A value that is not a place changes nothing.
    ///
    /// At the start, the listener is in the middle of the plan.
    /// What plays from the source is heard from the place of the listener: nearer or further, and more to one side.
    /// A source that passes by stays on its line.
    /// The session keeps the place of the listener when it opens another description.
    pub fn set_listener(&mut self, place: Place) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_listener(place);
        }
        if !place.is_one() {
            return;
        }
        self.listener = place.within(self.reach());
        self.show_listener();
    }

    /// Returns the place of the listener on the plan.
    pub fn listener(&self) -> Place {
        self.listener
    }

    /// Turns the listener to face this direction, in degrees.
    /// 0 is the top of the plan, 90 is the right of the plan, -90 is the left of the plan, and 180 is the bottom of the plan.
    /// A direction outside of this range is the same direction inside of it: 270 is -90.
    /// A value that is not a number changes nothing.
    ///
    /// At the start, the listener faces the top of the plan.
    /// What is on the right of the plan is then heard on the right.
    /// For a listener that faces the bottom of the plan, it is heard on the left.
    pub fn set_facing(&mut self, degrees: f32) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_facing(degrees);
        }
        if !degrees.is_finite() {
            return;
        }
        self.facing = plan::turned(degrees);
        self.show_listener();
    }

    /// Returns the direction that the listener faces, in degrees, from -180 to 180.
    pub fn facing(&self) -> f32 {
        self.facing
    }

    /// Returns the listener as the engine knows it: its position, and the direction that it faces.
    fn hearing(&self) -> Listener {
        let (sin, cos) = f64::from(self.facing).to_radians().sin_cos();
        Listener {
            position: Position::from(position(self.listener)),
            // On the plan, this direction is `sin` to the right and `cos` toward the top (see `position`).
            forward: Direction::from([cos as f32, -sin as f32, 0.0]),
            ..Listener::default()
        }
    }

    /// Tells the engine where the listener is and which direction the listener faces.
    fn show_listener(&self) {
        self.engine.set_listener(self.hearing());
    }

    /// Returns the largest distance from the listener at which the source can be put.
    pub fn reach(&self) -> f32 {
        self.model().map_or(DEFAULT_REACH, |model| model.reach)
    }

    /// Returns the distance from the listener up to which the plan is shown.
    /// This is [`Session::reach`] when the plan is shown in full.
    pub fn shown(&self) -> f32 {
        // (What is kept here is always less than what the plan reaches.)
        self.shown.unwrap_or(self.reach())
    }

    /// Shows the plan up to `distance` from the listener only, to look at what is near the listener.
    /// With `None`, or with a distance that the plan does not reach, the plan is shown in full.
    /// A distance that is not above zero changes nothing.
    /// The plan is not shown from nearer than one thousandth of the distance that it reaches.
    ///
    /// The source stays where it is, and a source that stays is heard as before.
    /// The source can still be put anywhere on the plan (see [`Session::set_place`]).
    /// A source that passes the listener by itself goes from one edge of what the plan shows to the other edge, so its line changes.
    pub fn set_shown(&mut self, distance: Option<f32>) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_shown(distance);
        }
        if distance.is_some_and(|distance| distance.is_nan() || distance <= 0.0) {
            return;
        }
        self.shown = distance.and_then(|distance| plan::shown_within(distance, self.reach()));
        let shown = self.shown();
        for source in &mut self.sources {
            if let Some((_, pass)) = &source.passing {
                source.place = pass.place(shown);
            }
            source.show(&self.engine, shown);
        }
    }

    /// Shows the plan from one step nearer, or from one step further away.
    /// The steps are round distances (see [`plan::nearer`] and [`plan::wider`]).
    pub fn look(&mut self, nearer: bool) {
        let (shown, reach) = (self.shown(), self.reach());
        self.set_shown(Some(if nearer {
            plan::nearer(shown, reach)
        } else {
            plan::wider(shown, reach)
        }));
    }

    /// Tells whether [`Session::look`] would change what the plan shows.
    pub fn can_look(&self, nearer: bool) -> bool {
        let (shown, reach) = (self.shown(), self.reach());
        if nearer {
            plan::nearer(shown, reach) < shown
        } else {
            shown < reach
        }
    }

    /// Sets how much the source is hidden from the listener, from 0 to 1.
    /// A hidden source is like a source behind a wall: it is quieter and duller.
    /// The sound that the room makes from the source is also quieter and duller.
    pub fn set_occlusion(&mut self, hidden: f32) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_occlusion(hidden);
        }
        let source = self.one_mut();
        source.occlusion = amount(hidden);
        self.engine
            .set_emitter_occlusion(self.one().emitter, self.one().occlusion);
    }

    pub fn occlusion(&self) -> f32 {
        self.one().occlusion
    }

    /// Sets how much the direct line between the source and the listener is blocked, from 0 to 1.
    /// This cuts the sound that comes directly from the source, and does not cut what the source sends elsewhere.
    pub fn set_obstruction(&mut self, in_the_way: f32) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_obstruction(in_the_way);
        }
        let source = self.one_mut();
        source.obstruction = amount(in_the_way);
        self.engine
            .set_emitter_obstruction(self.one().emitter, self.one().obstruction);
    }

    pub fn obstruction(&self) -> f32 {
        self.one().obstruction
    }

    /// Plays an instance of the event of that name, if there is one.
    /// Returns whether there is such an event.
    pub fn play_named(&self, name: &str) -> bool {
        let line = self
            .model()
            .and_then(|model| model.events.iter().position(|event| event.name == name));
        if let Some(line) = line {
            self.play(line);
        }
        line.is_some()
    }

    /// Stops the instances of the event on that line of the model, in the way that the event says: at once, or with a fade out.
    pub fn stop(&self, event: usize) {
        if let Some(recording) = &self.recording {
            recording.twin.stop(event);
        }
        if let Some(&id) = self.open.as_ref().and_then(|open| open.events.get(event)) {
            self.engine.stop_event(id);
        }
    }

    /// Stops every event, and every sound that is playing as it is.
    pub fn stop_all(&self) {
        if let Some(recording) = &self.recording {
            recording.twin.stop_all();
        }
        if let Some(open) = &self.open {
            for &id in open.events.iter().chain(open.auditions.iter().flatten()) {
                self.engine.stop_event(id);
            }
        }
    }

    /// Returns the event that plays the sound on that line of the model as it is.
    fn audition(&self, sound: usize) -> Option<EventId> {
        *self.open.as_ref()?.auditions.get(sound)?
    }

    /// Plays the sound on that line of the model alone.
    /// The sound plays one time, into the master, the same in both ears wherever the source is.
    /// The sound has its own gain, and nothing that an event would do to the sound is applied.
    /// This works whether or not the bank has an event that plays the sound.
    pub fn hear(&mut self, sound: usize) {
        if let Some(recording) = &mut self.recording {
            recording.twin.hear(sound);
        }
        if let Some(id) = self.audition(sound) {
            let voice = self.engine.post_event(id, VoicePosition::Fixed);
            self.started(voice, Played::Alone(sound));
        }
    }

    /// Plays the sound of that name as it is, if there is one.
    /// Returns whether there is such a sound.
    pub fn hear_named(&mut self, name: &str) -> bool {
        let line = self
            .model()
            .and_then(|model| model.sounds.iter().position(|sound| sound.name == name));
        if let Some(line) = line {
            self.hear(line);
        }
        line.is_some()
    }

    /// Stops, at once, the sound on that line of the model that is playing as it is.
    /// The instances of the sound that events are playing continue.
    pub fn hush(&self, sound: usize) {
        if let Some(recording) = &self.recording {
            recording.twin.hush(sound);
        }
        if let Some(id) = self.audition(sound) {
            self.engine.stop_event(id);
        }
    }

    /// Returns the things of the open bank that are probably not wanted: what nothing uses, and what does nothing (see [`crate::checks`]).
    /// The list also says when the sound went over the full scale at the master since the bank was last loaded.
    /// The session knows this from the levels that it was asked for (see [`Session::levels`]), so a caller that never asks for the levels is never told.
    pub fn problems(&self) -> Vec<Problem> {
        let Some(open) = &self.open else {
            return Vec::new();
        };
        let heard = open.over.get().then(Problem::over_full_scale);
        open.problems.iter().cloned().chain(heard).collect()
    }

    /// Returns what the session knows about the shape of the sound on that line of the model, or nothing if the model has no such line.
    ///
    /// To know the shape, the session must decode the whole sound, and this takes time for a long sound.
    /// So the session does this on another thread, and this function never waits.
    /// The first answer is that the sound is being read, and a later call gives the shape.
    /// The session keeps the shape for as long as it lives, so a sound that is loaded again with the same file is not read again.
    pub fn shape(&mut self, sound: usize) -> Option<Shaped> {
        let open = self.open.as_ref()?;
        let data = &open.bank.sounds.get(sound)?.data;
        let key = *open.keys.get(sound)?;
        Some(self.shapes.ask(key, data))
    }

    /// Forgets the shape of every sound, as if no sound was read yet.
    #[cfg(test)]
    pub fn forget_shapes(&mut self) {
        self.shapes = Shapes::default();
    }

    /// Returns the shape of the sound on that line of the model, and waits for it if the sound is still being read.
    /// This is for a caller that has nothing else to do in the meantime.
    pub fn shape_when_read(&mut self, sound: usize) -> Option<Result<Arc<Shape>, String>> {
        loop {
            match self.shape(sound)? {
                Shaped::Reading => std::thread::sleep(std::time::Duration::from_millis(1)),
                Shaped::Ready(shape) => return Some(Ok(shape)),
                Shaped::Failed(why) => return Some(Err(why)),
            }
        }
    }

    /// Moves the parameter on that line of the model, within its range.
    /// A value that is not a number moves nothing.
    pub fn set_parameter(&mut self, parameter: usize, value: f32) {
        if let Some(recording) = &mut self.recording {
            recording.twin.set_parameter(parameter, value);
        }
        let Some(open) = &mut self.open else { return };
        let (Some(row), Some(&id)) = (
            open.model.parameters.get(parameter),
            open.parameters.get(parameter),
        ) else {
            return;
        };
        if value.is_nan() {
            return;
        }
        let value = value.clamp(row.range.0, row.range.1);
        open.values[parameter] = value;
        self.engine.set_parameter(id, value);
    }

    /// Returns the present value of the parameter on that line of the model.
    pub fn parameter(&self, parameter: usize) -> Option<f32> {
        self.open.as_ref()?.values.get(parameter).copied()
    }

    /// Sets the volume of everything: the gain of the master, from 0 to 1.
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = if volume.is_nan() {
            0.0
        } else {
            volume.clamp(0.0, 1.0)
        };
        // A master that is muted takes this volume when it is heard again.
        let muted = |open: &Open| open.muted.first() == Some(&true);
        if !self.open.as_ref().is_some_and(muted) {
            self.engine.set_bus_gain(BusId::MASTER, self.volume);
        }
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Returns the number of instances of each event of `open` that are playing.
    fn instances(&self, open: &Open) -> Vec<usize> {
        let profile = self.engine.profile();
        open.events
            .iter()
            .map(|id| {
                profile
                    .events
                    .iter()
                    .find(|event| event.id == *id)
                    .map_or(0, |event| event.instances)
            })
            .collect()
    }

    /// Returns the state of everything in the engine at the present moment.
    /// The highest level of each bus is counted from the last time this function was called.
    pub fn levels(&self) -> Levels {
        let profile = self.engine.profile();
        let (buses, events) = match &self.open {
            Some(open) => (
                open.buses
                    .iter()
                    .enumerate()
                    .zip(under(&open.model, &open.paused))
                    .zip(audible(open))
                    .map(|(((row, id), waits), audible)| {
                        let measured = profile.buses.iter().find(|bus| bus.id == *id);
                        let level = measured.map(|bus| BusLevel {
                            peak: bus.peak,
                            voices: bus.voices,
                            heard: bus.heard,
                            effects: bus.effects.iter().map(|effect| effect.load).collect(),
                            ..BusLevel::default()
                        });
                        BusLevel {
                            paused: open.paused[row],
                            waits,
                            muted: open.muted[row],
                            solo: open.solo[row],
                            apart: !audible,
                            ..level.unwrap_or_default()
                        }
                    })
                    .collect(),
                open.events
                    .iter()
                    .map(|id| {
                        profile
                            .events
                            .iter()
                            .find(|event| event.id == *id)
                            .map_or(0, |event| event.instances)
                    })
                    .collect(),
            ),
            None => (Vec::new(), Vec::new()),
        };
        let playing = |id: EventId| {
            let event = profile.events.iter().find(|event| event.id == id);
            event.map_or(0, |event| event.instances)
        };
        let sounds = self.open.iter().flat_map(|open| &open.auditions);
        let sounds: Vec<usize> = sounds.map(|id| id.map_or(0, playing)).collect();
        // What goes over the full scale at the master is cut off at the output.
        if let (Some(open), Some(master)) = (&self.open, buses.first()) {
            let master: &BusLevel = master;
            if master.peak.0 > 1.0 || master.peak.1 > 1.0 {
                open.over.set(true);
            }
        }
        Levels {
            heard_at_all: self.is_heard(),
            sample_rate: profile.sample_rate,
            buffer_frames: profile.buffer_frames,
            load: profile.load,
            peak_load: profile.peak_load,
            voices: profile.voices,
            heard: profile.heard,
            buses,
            events,
            sounds,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arioso::{BankParameter, Clip, encode_wav};
    use std::fs;

    const DESCRIPTION: &str = r#"Bank(
    sounds: [Sound(name: "tone", file: "tone.wav")],
    buses: [
        Bus(
            name: "world",
            effects: [Filter(kind: LowPass, frequency: 20000.0), Limiter(ceiling_db: -1.0)],
            sends: [Send(to: "room", gain: 0.3)],
        ),
        Bus(name: "creatures", output: "world", voice_limit: 8),
        Bus(name: "room", effects: [Reverb(decay: 2.5, dry: 0.0, wet: 1.0)]),
    ],
    parameters: [Parameter(name: "depth", value: 0.25), Parameter(name: "tension")],
    events: [
        Event(name: "call", sounds: ["tone"], bus: "creatures", limit: 3, priority: Low),
        Event(name: "hum", sounds: ["tone"], looping: true, fade_in: 2.0, fade_out: 4.0),
    ],
    bindings: [
        Binding(
            parameter: "depth",
            target: EffectSetting(bus: "world", effect: 0, setting: FilterFrequency),
            curve: [(0.0, 20000.0), (2.0, 250.0)],
        ),
        Binding(parameter: "depth", target: BusGain("world"), curve: [(0.5, 1.0), (4.0, 0.7)]),
        Binding(parameter: "depth", target: EventPitch("call"), curve: [(0.0, 1.0), (1.0, 0.8)]),
    ],
)"#;

    /// Makes a folder that belongs to this test only.
    /// The folder holds one second of a tone, and that description of a bank.
    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("arioso-studio-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("tone.wav"), tone()).unwrap();
        fs::write(folder.join("bank.ron"), DESCRIPTION).unwrap();
        folder
    }

    fn tone() -> Vec<u8> {
        encode_wav(&Clip {
            samples: (0..8000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect(),
            sample_rate: 8000,
            channels: 1,
        })
    }

    /// The same tone as [`tone`], as a WAV file with 24 bits for each sample.
    fn tone_of_24_bits() -> Vec<u8> {
        let mut samples = Vec::new();
        for i in 0..8000 {
            let level = ((i as f32 * 0.05).sin() * 0.5 * 8_388_607.0) as i32;
            samples.extend_from_slice(&level.to_le_bytes()[..3]);
        }
        let mut file = Vec::new();
        file.extend_from_slice(b"RIFF");
        file.extend_from_slice(&(36 + samples.len() as u32).to_le_bytes());
        file.extend_from_slice(b"WAVEfmt ");
        file.extend_from_slice(&16u32.to_le_bytes());
        // The format tag of PCM, then one channel.
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&8000u32.to_le_bytes());
        // The bytes of one second, then the bytes of one frame.
        file.extend_from_slice(&24_000u32.to_le_bytes());
        file.extend_from_slice(&3u16.to_le_bytes());
        file.extend_from_slice(&24u16.to_le_bytes());
        file.extend_from_slice(b"data");
        file.extend_from_slice(&(samples.len() as u32).to_le_bytes());
        file.extend_from_slice(&samples);
        file
    }

    fn described() -> Model {
        Model::described(
            &Bank::from_description(DESCRIPTION, |_| Ok(tone())).unwrap(),
            &Description::new(DESCRIPTION).unwrap(),
        )
    }

    fn session() -> Session {
        Session::silent()
    }

    /// Makes that much time pass, one hundredth of a second at a time.
    fn pass(session: &mut Session, seconds: f32) {
        for _ in 0..(seconds * 100.0).round() as usize {
            session.advance(0.01);
        }
    }

    #[test]
    fn a_sound_with_more_than_16_bits_is_opened_and_heard() {
        // The engine reads such a file from version 0.0.2 of `arioso`.
        let peak_with = |name: &str, sound: Vec<u8>| {
            let folder = folder(name);
            fs::write(folder.join("tone.wav"), sound).unwrap();
            let mut session = session();
            session.open(&folder.join("bank.ron")).unwrap();
            session.set_placed(0, false);
            session.play(0);
            pass(&mut session, 0.05);
            let levels = session.levels();
            assert_eq!(levels.events, [1, 0]);
            let _ = fs::remove_dir_all(&folder);
            levels.buses[2].peak.0
        };
        let with_24_bits = peak_with("deep", tone_of_24_bits());
        let with_16_bits = peak_with("usual", tone());
        // The sound is as loud as the same sound with 16 bits.
        assert!(
            with_24_bits > 0.4 && (with_24_bits - with_16_bits).abs() < 0.001,
            "{with_24_bits} {with_16_bits}"
        );
    }

    #[test]
    fn the_buses_are_shown_as_a_tree_under_the_master() {
        let model = described();
        let tree: Vec<(&str, usize)> = model
            .buses
            .iter()
            .map(|bus| (bus.name.as_str(), bus.depth))
            .collect();
        assert_eq!(
            tree,
            [("master", 0), ("world", 1), ("creatures", 2), ("room", 1)]
        );
        assert_eq!(model.buses[0].effects, [""; 0]);
        assert_eq!(
            model.buses[1].effects,
            ["low pass filter at 20000 Hz", "limiter at -1 dB"]
        );
        assert_eq!(model.buses[1].notes, ["sends to room at 0.3"]);
        assert_eq!(model.buses[2].notes, ["at most 8 voices heard"]);
        assert_eq!(model.buses[3].effects, ["reverb of 2.5 s"]);

        // Whatever the order in which the buses are written, each bus comes after the bus that it plays into.
        // The buses that play into the same bus keep the order in which they are written.
        let bus = |name: &str, output: &str| BankBus {
            output: output.to_owned(),
            ..BankBus::new(name)
        };
        let rows = bus_rows(&[
            bus("d", "c"),
            bus("b", "a"),
            bus("a", ""),
            bus("c", "a"),
            bus("e", ""),
            bus("f", "b"),
        ]);
        let tree: Vec<(&str, usize)> = rows
            .iter()
            .map(|bus| (bus.name.as_str(), bus.depth))
            .collect();
        assert_eq!(
            tree,
            [
                ("master", 0),
                ("a", 1),
                ("b", 2),
                ("f", 3),
                ("c", 2),
                ("d", 3),
                ("e", 1)
            ]
        );
        // A bus that plays into a bus that does not exist, or into itself, or into other buses in a ring, is still shown one time.
        let rows = bus_rows(&[
            bus("lost", "nowhere"),
            bus("under", "lost"),
            bus("self", "self"),
            bus("ring", "gnir"),
            bus("gnir", "ring"),
        ]);
        let tree: Vec<(&str, usize)> = rows
            .iter()
            .map(|bus| (bus.name.as_str(), bus.depth))
            .collect();
        assert_eq!(
            tree,
            [
                ("master", 0),
                ("lost", 1),
                ("under", 2),
                ("self", 1),
                ("ring", 1),
                ("gnir", 2)
            ]
        );
        assert_eq!(bus_rows(&[]).len(), 1);
    }

    #[test]
    fn the_part_that_an_event_repeats_is_said() {
        let said = |fields: &str| {
            let text = format!("Bank(events: [Event(name: \"music\", sounds: []{fields})])");
            let bank = Bank::from_description(&text, |_| Ok(Vec::new())).unwrap();
            Model::of(&bank).events[0].traits.clone()
        };
        assert_eq!(said(", looping: true"), "looping");
        assert_eq!(
            said(", looping: true, loop_start: 2.5"),
            "looping from 2.5 s"
        );
        assert_eq!(
            said(", looping: true, loop_end: 60"),
            "looping from 0 s to 60 s"
        );
        // An event that does not loop repeats nothing.
        assert_eq!(said(", loop_start: 2.5"), "");
    }

    #[test]
    fn the_effects_are_each_said_in_a_few_words() {
        use arioso::{Compressor, Delay};
        let delay = Delay {
            time: 0.25,
            ..Delay::default()
        };
        assert_eq!(effect_label(&delay.into()), "delay of 0.25 s");
        let compressor = Compressor {
            threshold_db: -18.0,
            ratio: 4.0,
            ..Compressor::default()
        };
        assert_eq!(
            effect_label(&compressor.into()),
            "compressor above -18 dB, 4:1"
        );
        assert_eq!(words("LowPass"), "low pass");
        assert_eq!(words("FilterGainDb"), "filter gain db");
        assert_eq!(words("notch"), "notch");
        assert_eq!(words(""), "");
    }

    #[test]
    fn many_sounds_are_named_in_short() {
        let short = |count: usize| {
            let names: Vec<String> = (1..=count).map(|index| format!("s{index}")).collect();
            in_short(&names)
        };
        assert_eq!(short(0), "");
        assert_eq!(short(1), "s1");
        assert_eq!(short(4), "s1, s2, s3, s4");
        assert_eq!(short(5), "s1, s2 and 3 others");
        assert_eq!(short(43), "s1, s2 and 41 others");
    }

    #[test]
    fn the_events_and_the_parameters_are_shown_with_what_they_do() {
        let model = described();
        assert_eq!(
            model.events,
            [
                EventRow {
                    name: "call".to_owned(),
                    sounds: "tone \u{2192} creatures".to_owned(),
                    plays: vec!["tone".to_owned()],
                    traits: "at most 3 at the same time \u{b7} low priority".to_owned(),
                    looping: false,
                    placed: true,
                },
                EventRow {
                    name: "hum".to_owned(),
                    sounds: "tone \u{2192} master".to_owned(),
                    plays: vec!["tone".to_owned()],
                    traits: "looping \u{b7} fade-in 2 s \u{b7} fade-out 4 s".to_owned(),
                    looping: true,
                    placed: true,
                },
            ]
        );
        assert_eq!(
            model.parameters,
            [
                ParameterRow {
                    name: "depth".to_owned(),
                    value: 0.25,
                    // The range covers everything that the curves of the parameter are drawn over.
                    range: (0.0, 4.0),
                    drives: vec![
                        "filter frequency of world".to_owned(),
                        "gain of world".to_owned(),
                        "pitch of call".to_owned(),
                    ],
                },
                ParameterRow {
                    name: "tension".to_owned(),
                    value: 0.0,
                    range: (0.0, 1.0),
                    drives: Vec::new(),
                },
            ]
        );

        // The other things that an event can say.
        let mut bank = Bank::from_description(
            r#"Bank(
                sounds: [Sound(name: "a", file: "a.wav"), Sound(name: "b", file: "b.ogg", streamed: true)],
                buses: [Bus(name: "room")],
                events: [Event(
                    name: "all",
                    sounds: ["a", "b"],
                    priority: Highest,
                    attenuation: Attenuation(min_distance: 2.0, max_distance: 60.0),
                    send: Send(to: "room", gain: 0.2),
                )],
            )"#,
            |_| Ok(Vec::new()),
        )
        .unwrap();
        assert_eq!(
            Model::of(&bank).events[0].traits,
            "streamed \u{b7} highest priority \u{b7} heard up to distance 60 \u{b7} sends to room \
             at 0.2"
        );
        // And an event that has nothing to say says nothing.
        bank.events[0] = BankEvent::new("plain", ["a"]);
        assert_eq!(Model::of(&bank).events[0].traits, "");
        assert_eq!(Model::of(&bank).events[0].sounds, "a \u{2192} master");
    }

    #[test]
    fn a_parameter_moves_over_what_its_curves_are_drawn_over() {
        let none = || std::iter::empty();
        assert_eq!(range(0.0, none()), (0.0, 1.0));
        assert_eq!(range(0.5, none()), (0.0, 1.0));
        // The range is widened to hold the value that the parameter starts at.
        assert_eq!(range(3.0, none()), (0.0, 3.0));
        assert_eq!(range(-2.0, none()), (-2.0, 1.0));
        assert_eq!(range(0.0, [10.0, -5.0, 2.0].into_iter()), (-5.0, 10.0));
        assert_eq!(range(20.0, [10.0, -5.0].into_iter()), (-5.0, 20.0));
        // A curve with one point does not make a range.
        assert_eq!(range(0.0, [7.0].into_iter()), (0.0, 1.0));
        assert_eq!(range(0.0, [7.0, 7.0].into_iter()), (0.0, 1.0));
        assert_eq!(
            range(0.0, [f32::NAN, 2.0, f32::INFINITY, 5.0].into_iter()),
            (0.0, 5.0)
        );

        // A value that is not a number is shown as nothing.
        let bank = Bank {
            parameters: vec![BankParameter::new("odd", f32::NAN)],
            ..Bank::default()
        };
        let row = &Model::of(&bank).parameters[0];
        assert_eq!((row.value, row.range), (0.0, (0.0, 1.0)));

        // The value is written with more decimals when the range is narrower.
        let row = |range| ParameterRow {
            name: String::new(),
            value: 0.0,
            range,
            drives: Vec::new(),
        };
        assert_eq!(row((0.0, 1.0)).written(0.12345), "0.12");
        assert_eq!(row((0.0, 9.99)).written(5.0), "5.00");
        assert_eq!(row((0.0, 10.0)).written(5.25), "5.2");
        assert_eq!(row((-100.0, 100.0)).written(-12.34), "-12.3");
        assert_eq!(row((20.0, 20000.0)).written(440.4), "440");
    }

    #[test]
    fn a_description_is_opened_played_and_measured() {
        let folder = folder("open");
        let mut session = session();
        assert_eq!(session.path(), None);
        assert!(session.model().is_none());
        assert_eq!(session.levels().buses, []);
        // With nothing open, there is nothing to play and nothing to move.
        session.play(0);
        session.stop(0);
        session.stop_all();
        session.set_parameter(0, 1.0);
        assert_eq!(session.parameter(0), None);
        assert!(!session.play_named("call"));

        let path = folder.join("bank.ron");
        session.open(&path).unwrap();
        assert_eq!(session.path(), Some(path.as_path()));
        assert_eq!(session.model(), Some(&described()));
        let levels = session.levels();
        assert!(!levels.heard_at_all);
        // The engine has made nothing from the bank yet.
        assert_eq!(levels.sample_rate, None);
        assert_eq!(levels.buses.len(), 4);
        // Each bus is listed with as many effects as it has.
        let effects: Vec<usize> = levels.buses.iter().map(|bus| bus.effects.len()).collect();
        assert_eq!(effects, [0, 2, 0, 1]);
        assert_eq!(levels.events, [0, 0]);

        // The events are played from no place, each one as it is.
        // An event that is played from the place of the source is a different case.
        session.set_placed(0, false);
        session.set_placed(1, false);
        session.play(0);
        session.play(1);
        session.play(1);
        assert!(session.play_named("call"));
        assert!(!session.play_named("nothing"));
        session.play(7);
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!(levels.events, [2, 2]);
        assert_eq!((levels.voices, levels.heard), (4, 4));
        assert_eq!(levels.sample_rate, Some(48_000));
        assert_eq!(levels.buffer_frames, 480);
        assert!(levels.load > 0.0 && levels.peak_load >= 0.0);
        // Where the voices are: the voices of `call` are on the bus of `call`, and the voices of `hum` are on the master.
        let voices: Vec<usize> = levels.buses.iter().map(|bus| bus.voices).collect();
        assert_eq!(voices, [2, 0, 2, 0]);
        // And where the voices are heard.
        // `call` is heard on its bus, and on the bus that its bus plays into, up to the level that the limiter of that bus allows, which is 1 dB under full scale.
        // From there, the sound is heard on the master and in the room.
        let peaks: Vec<(f32, f32)> = levels.buses.iter().map(|bus| bus.peak).collect();
        assert!(peaks[2].0 > 0.9 && peaks[2].0 < 1.1, "{peaks:?}");
        assert!(peaks[1].0 > 0.8 && peaks[1].0 < 0.8913, "{peaks:?}");
        assert!(peaks[0].0 > 0.8, "{peaks:?}");
        assert!(peaks[3].0 > 0.0 && peaks[3].1 > 0.0, "{peaks:?}");
        // The level is the same left and right, because the sounds have no place.
        assert_eq!(peaks[2].0, peaks[2].1);
        // The highest level of a bus is counted from the last time it was asked for.
        // When it is asked for again and no time has passed, it is zero.
        assert_eq!(session.levels().buses[2].peak, (0.0, 0.0));

        session.stop(0);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 2]);
        session.play(0);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [1, 2]);
        session.stop_all();
        // `call` stops at that moment, and `hum` fades out over four seconds.
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 2]);
        pass(&mut session, 3.5);
        assert_eq!(session.levels().events, [0, 2]);
        pass(&mut session, 1.0);
        assert_eq!(session.levels().events, [0, 0]);
        session.stop(7);
    }

    #[test]
    fn a_sound_is_heard_as_it_is_with_no_event_to_play_it() {
        let folder = folder("hear");
        let path = folder.join("sounds.ron");
        // A bank with sounds, and with nothing to play them.
        let sounds = r#"Bank(
    sounds: [Sound(name: "tone", file: "tone.wav"), Sound(name: "other", file: "tone.wav")],
)"#;
        fs::write(&path, sounds).unwrap();
        let mut session = session();
        // With nothing open, there is nothing to hear.
        session.hear(0);
        session.hush(0);
        assert!(!session.hear_named("tone"));
        assert_eq!(session.levels().sounds, []);

        session.open(&path).unwrap();
        // The events that play the sounds belong to the studio, so the bank is shown as the description says.
        let model = session.model().unwrap();
        assert!(model.events.is_empty());
        assert_eq!(model.sounds.len(), 2);
        assert_eq!(session.levels().events, []);
        assert_eq!(session.levels().sounds, [0, 0]);

        // The place of the source does not matter, because the sounds are not heard from that place.
        session.set_place(Place::new(60.0, 0.0));
        session.hear(1);
        session.hear(1);
        assert!(session.hear_named("tone"));
        assert!(!session.hear_named("nothing"));
        session.hear(7);
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!(levels.sounds, [1, 2]);
        assert_eq!(levels.events, []);
        assert_eq!((levels.voices, levels.heard), (3, 3));
        // The sounds play as they are: into the master, and the same in both ears.
        assert_eq!(levels.buses.len(), 1);
        assert_eq!(levels.buses[0].voices, 3);
        let (left, right) = levels.buses[0].peak;
        assert!(left > 0.5 && left == right, "{left}, {right}");

        // One of the sounds is told to stop: it stops at once, and only that sound stops.
        session.hush(1);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().sounds, [1, 0]);
        // The other one ends when the sound ends: the sound is one second long.
        pass(&mut session, 0.5);
        assert_eq!(session.levels().sounds, [1, 0]);
        pass(&mut session, 0.6);
        assert_eq!(session.levels().sounds, [0, 0]);
        assert_eq!(session.levels().voices, 0);

        // The function that stops everything also stops these sounds.
        session.hear(0);
        session.hear(1);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().sounds, [1, 1]);
        session.stop_all();
        pass(&mut session, 0.05);
        assert_eq!(session.levels().sounds, [0, 0]);

        // And after the description is read again, the sounds can still be heard.
        session.reload().unwrap();
        session.hear(1);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().sounds, [0, 1]);
    }

    #[test]
    fn hearing_a_sound_is_one_thing_and_playing_an_event_of_it_another() {
        let folder = folder("hear-and-play");
        let mut session = session();
        session.open(&folder.join("bank.ron")).unwrap();
        // The bank is shown as the description says, with nothing of the events that the studio uses to play the sounds of the bank.
        assert_eq!(session.model(), Some(&described()));
        assert_eq!(session.levels().sounds, [0]);

        // The sound plays as it is.
        // No event of the bank is playing, and nothing that an event would do to the sound is applied.
        // The sound is not on the bus of the event.
        session.hear(0);
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!(
            (levels.sounds.as_slice(), levels.events.as_slice()),
            (&[1][..], &[0, 0][..])
        );
        let voices: Vec<usize> = levels.buses.iter().map(|bus| bus.voices).collect();
        assert_eq!(voices, [1, 0, 0, 0]);

        // In addition, an event plays the same sound.
        // This instance is on the bus of the event, is counted as the event, and stops as the event stops.
        session.set_placed(0, false);
        session.play(0);
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!(
            (levels.sounds.as_slice(), levels.events.as_slice()),
            (&[1][..], &[1, 0][..])
        );
        let voices: Vec<usize> = levels.buses.iter().map(|bus| bus.voices).collect();
        assert_eq!(voices, [1, 0, 1, 0]);
        session.hush(0);
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!(
            (levels.sounds.as_slice(), levels.events.as_slice()),
            (&[0][..], &[1, 0][..])
        );
        session.hear(0);
        session.stop(0);
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!(
            (levels.sounds.as_slice(), levels.events.as_slice()),
            (&[1][..], &[0, 0][..])
        );
    }

    #[test]
    fn what_plays_a_sound_as_it_is_has_no_name_that_an_event_of_the_bank_could_have() {
        // The studio plays a sound as it is with an event of its own, which has no name in the engine.
        // So an event of the bank can have any name, also a name that starts with a mark.
        // A bank with such an event opens, and both events are played, each one as what it is.
        let folder = folder("hear-odd");
        let path = folder.join("odd.ron");
        let odd = "Bank(sounds: [Sound(name: \"tone\", file: \"tone.wav\")], \
                   events: [Event(name: \"\u{1}tone\", sounds: [\"tone\"])])";
        fs::write(&path, odd).unwrap();
        let mut session = session();
        session.open(&path).unwrap();
        assert_eq!(session.model().unwrap().events[0].name, "\u{1}tone");
        session.hear(0);
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!(
            (levels.sounds.as_slice(), levels.events.as_slice()),
            (&[1][..], &[0][..])
        );
        session.set_placed(0, false);
        session.play(0);
        session.play(0);
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!(
            (levels.sounds.as_slice(), levels.events.as_slice()),
            (&[1][..], &[2][..])
        );
    }

    #[test]
    fn a_description_is_started_where_there_is_none() {
        let folder = folder("new");
        let path = folder.join("new.ron");
        let on_disk = |path: &Path| fs::read_to_string(path).unwrap();
        let mut session = session();
        session.create(&path, false).unwrap();
        assert_eq!(on_disk(&path), structure::NEW);
        assert_eq!(session.path(), Some(path.as_path()));
        assert_eq!(session.text(), Some(structure::NEW));
        assert!(!session.is_modified() && !session.can_undo());
        // A bank with nothing in it still has the master.
        let model = session.model().unwrap();
        assert_eq!(model.buses.len(), 1);
        assert_eq!(model.buses[0].name, MASTER);
        assert!(model.events.is_empty() && model.parameters.is_empty());
        assert!(model.sounds.is_empty());
        assert_eq!(session.levels().buses.len(), 1);

        // An item that is added to the bank has its own line, and is saved like any other item.
        let bus = structure::new_bus(session.bank().unwrap());
        session.make(&bus).unwrap();
        let with_a_bus = structure::NEW.replace(
            "    buses: [\n",
            "    buses: [\n        Bus(name: \"bus\"),\n",
        );
        assert_eq!(session.text(), Some(with_a_bus.as_str()));
        assert!(session.is_modified());
        session.save().unwrap();
        assert_eq!(on_disk(&path), with_a_bus);

        // The session does not write over a file that is there, unless the caller asked for this.
        let error = session.create(&path, false).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "cannot create \"{}\": this file already exists",
                path.display()
            )
        );
        assert_eq!(on_disk(&path), with_a_bus);
        assert_eq!(session.text(), Some(with_a_bus.as_str()));
        let bank = folder.join("bank.ron");
        session.create(&bank, false).unwrap_err();
        assert_eq!(on_disk(&bank), DESCRIPTION);
        assert_eq!(session.path(), Some(path.as_path()));

        // When the session writes over the description that is open, the user can go back to what that description said.
        session.create(&path, true).unwrap();
        assert_eq!(on_disk(&path), structure::NEW);
        assert_eq!(session.text(), Some(structure::NEW));
        assert!(!session.is_modified() && session.can_undo());
        assert!(session.undo().unwrap());
        assert_eq!(session.text(), Some(with_a_bus.as_str()));
        assert!(session.is_modified());

        // When the session writes over a different description, there is nothing to go back to, because it is a different description.
        // The sound that was playing fades out as its event says for a stop, over four seconds.
        session.open(&bank).unwrap();
        session.play(1);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 1]);
        session.create(&bank, true).unwrap();
        assert_eq!(on_disk(&bank), structure::NEW);
        assert_eq!(session.path(), Some(bank.as_path()));
        assert!(session.can_undo());
        let other = folder.join("other.ron");
        session.create(&other, true).unwrap();
        assert_eq!(on_disk(&other), structure::NEW);
        assert_eq!(session.path(), Some(other.as_path()));
        assert!(!session.can_undo() && !session.can_redo());
        pass(&mut session, 0.05);
        let levels = session.levels();
        assert_eq!((levels.voices, levels.events.len()), (1, 0));
        pass(&mut session, 4.1);
        assert_eq!(session.levels().voices, 0);

        // When nothing can be written at the path, the session starts no description, and the description that was open is still open.
        let nowhere = folder.join("none").join("new.ron");
        for over in [false, true] {
            let error = session.create(&nowhere, over).unwrap_err();
            let said = error.to_string();
            assert!(
                said.starts_with(&format!("cannot write \"{}\": ", nowhere.display())),
                "{said}"
            );
            assert_eq!(session.path(), Some(other.as_path()));
        }
        assert!(!nowhere.exists());
    }

    #[test]
    fn time_passes_for_a_silent_session_as_it_is_said_to() {
        let folder = folder("time");
        let mut session = session();
        assert!(!session.is_heard());
        session.open(&folder.join("bank.ron")).unwrap();
        // `call` lasts one second.
        session.play(0);
        pass(&mut session, 0.9);
        assert_eq!(session.levels().events[0], 1);
        // A time of zero, a negative time, and a value that is not a time all count as no time.
        for never in [0.0, -1.0, f32::NAN, f32::NEG_INFINITY] {
            session.advance(never);
        }
        assert_eq!(session.levels().events[0], 1);
        assert_eq!(session.levels().buffer_frames, 480);
        pass(&mut session, 0.2);
        assert_eq!(session.levels().events[0], 0);
        // At most a quarter of a second passes at one time, however long the real time was.
        session.play(0);
        session.advance(0.2);
        assert_eq!(session.levels().buffer_frames, 9_600);
        for long in [0.25, 60.0, f32::INFINITY] {
            session.advance(long);
            assert_eq!(session.levels().buffer_frames, 12_000);
        }
        assert_eq!(session.levels().events[0], 1);
        session.advance(0.25);
        assert_eq!(session.levels().events[0], 0);
    }

    #[test]
    fn a_parameter_is_moved_within_its_range_and_the_volume_within_its_own() {
        let folder = folder("move");
        let mut session = session();
        session.open(&folder.join("bank.ron")).unwrap();
        let depth = session.engine.find_parameter("depth").unwrap();
        assert_eq!(session.parameter(0), Some(0.25));
        assert_eq!(session.parameter(1), Some(0.0));
        assert_eq!(session.parameter(2), None);
        assert_eq!(session.engine.parameter(depth), Some(0.25));

        for (to, is) in [(1.5, 1.5), (9.0, 4.0), (-3.0, 0.0), (f32::INFINITY, 4.0)] {
            session.set_parameter(0, to);
            assert_eq!(session.parameter(0), Some(is));
            assert_eq!(session.engine.parameter(depth), Some(is));
        }
        session.set_parameter(0, 2.0);
        session.set_parameter(0, f32::NAN);
        assert_eq!(session.parameter(0), Some(2.0));
        assert_eq!(session.engine.parameter(depth), Some(2.0));
        // The other parameter stays at the value that it had.
        // A parameter that does not exist cannot be moved.
        assert_eq!(session.parameter(1), Some(0.0));
        session.set_parameter(2, 1.0);

        assert_eq!(session.volume(), 1.0);
        for (to, is) in [(0.5, 0.5), (3.0, 1.0), (-1.0, 0.0), (f32::NAN, 0.0)] {
            session.set_volume(to);
            assert_eq!(session.volume(), is);
        }
    }

    #[test]
    fn a_description_read_again_keeps_what_was_going_on() {
        let folder = folder("again");
        let path = folder.join("bank.ron");
        let mut session = session();
        session.open(&path).unwrap();
        session.set_parameter(0, 1.5);
        session.set_parameter(1, 0.75);
        session.play(0);
        session.play(1);
        pass(&mut session, 0.05);

        // The changed description: one parameter starts at a different value, another parameter is new, and an event now comes before the other events.
        let changed = DESCRIPTION
            .replace(
                r#"Parameter(name: "tension")"#,
                r#"Parameter(name: "tension", value: 0.5), Parameter(name: "new")"#,
            )
            .replace(
                r#"Event(name: "call","#,
                r#"Event(name: "first", sounds: ["tone"]), Event(name: "call","#,
            );
        assert_ne!(changed, DESCRIPTION);
        fs::write(&path, changed).unwrap();
        session.reload().unwrap();
        let model = session.model().unwrap();
        let names: Vec<&str> = model.events.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["first", "call", "hum"]);
        // The parameter that was moved, and that starts at the same value as before, is at the value that it was moved to.
        // The parameter that starts at a different value is at that new start value.
        assert_eq!(session.parameter(0), Some(1.5));
        assert_eq!(session.parameter(1), Some(0.5));
        // Also, the value that the parameter was moved to is not given to another parameter that starts at the same value as that parameter did.
        assert_eq!(session.parameter(2), Some(0.0));
        let depth = session.engine.find_parameter("depth").unwrap();
        assert_eq!(session.engine.parameter(depth), Some(1.5));
        // An event that loops and was playing plays again.
        // An event that does not loop ends with the bank that it belonged to.
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 0, 1]);

        // A different description is a different case: nothing is kept.
        let other = folder.join("other.ron");
        fs::write(&other, DESCRIPTION).unwrap();
        session.open(&other).unwrap();
        assert_eq!(session.path(), Some(other.as_path()));
        assert_eq!(session.parameter(0), Some(0.25));
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 0]);

        // When a range has become narrower, the value that is kept stays inside the new range.
        session.set_parameter(0, 3.5);
        fs::write(&other, DESCRIPTION.replace("(4.0, 0.7)", "(1.0, 0.7)")).unwrap();
        session.reload().unwrap();
        assert_eq!(session.model().unwrap().parameters[0].range, (0.0, 2.0));
        assert_eq!(session.parameter(0), Some(2.0));
        // An event that loops and was not playing is still not playing.
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 0]);
    }

    #[test]
    fn voices_that_are_not_heard_are_counted_apart() {
        let folder = folder("limit");
        let path = folder.join("bank.ron");
        fs::write(
            &path,
            DESCRIPTION.replace("voice_limit: 8", "voice_limit: 1"),
        )
        .unwrap();
        let mut session = session();
        session.open(&path).unwrap();
        session.play(0);
        session.play(0);
        pass(&mut session, 0.2);
        let levels = session.levels();
        assert_eq!((levels.buses[2].voices, levels.buses[2].heard), (2, 1));
        assert_eq!((levels.voices, levels.heard), (2, 1));
        assert_eq!(levels.events, [2, 0]);
    }

    #[test]
    fn a_bus_that_is_named_master_is_not_the_master() {
        let folder = folder("master");
        let path = folder.join("bank.ron");
        fs::write(
            &path,
            r#"Bank(
                sounds: [Sound(name: "tone", file: "tone.wav")],
                buses: [Bus(name: "master")],
                events: [
                    Event(name: "out", sounds: ["tone"]),
                    Event(name: "in", sounds: ["tone"], bus: "master"),
                ],
            )"#,
        )
        .unwrap();
        let mut session = session();
        session.open(&path).unwrap();
        let tree: Vec<(&str, usize)> = session
            .model()
            .unwrap()
            .buses
            .iter()
            .map(|bus| (bus.name.as_str(), bus.depth))
            .collect();
        assert_eq!(tree, [("master", 0), ("master", 1)]);
        // The first line is the bus that everything comes out of, whatever name a bank gives to its own buses.
        session.play(0);
        pass(&mut session, 0.05);
        let voices: Vec<usize> = session.levels().buses.iter().map(|b| b.voices).collect();
        assert_eq!(voices, [1, 0]);
        session.play(1);
        session.play(1);
        pass(&mut session, 0.05);
        let voices: Vec<usize> = session.levels().buses.iter().map(|b| b.voices).collect();
        assert_eq!(voices, [1, 2]);
        // The bus of the bank is heard alone: the sounds that play into it are heard, and the sound that plays into the master is not.
        session.set_bus_solo(1, true);
        pass(&mut session, 0.05);
        let heard: Vec<usize> = session.levels().buses.iter().map(|b| b.heard).collect();
        assert_eq!(heard, [0, 2]);
        // The bus of the bank is muted, and the master is not.
        session.set_bus_muted(1, true);
        assert_eq!(gain_of(&session, Some("master")), 0.0);
        assert_eq!(gain_of(&session, None), 1.0);
    }

    #[test]
    fn a_description_that_cannot_be_opened_leaves_the_one_that_is() {
        let folder = folder("wrong");
        let path = folder.join("bank.ron");
        let mut session = session();
        // There is no file there, and nothing is open.
        let error = session.open(&folder.join("nothing.ron")).unwrap_err();
        assert!(matches!(error, OpenError::Description(_)), "{error}");
        assert!(session.model().is_none());

        session.open(&path).unwrap();
        session.set_parameter(0, 1.5);
        session.play(1);
        pass(&mut session, 0.05);
        let as_it_was = |session: &mut Session| {
            assert_eq!(session.path(), Some(path.as_path()));
            assert_eq!(session.model(), Some(&described()));
            assert_eq!(session.parameter(0), Some(1.5));
            pass(session, 0.05);
            assert_eq!(session.levels().events, [0, 1]);
            let depth = session.engine.find_parameter("depth").unwrap();
            assert_eq!(session.engine.parameter(depth), Some(1.5));
        };

        // A description that does not read: the error says this, and says where.
        fs::write(&path, DESCRIPTION.replace("buses:", "busses:")).unwrap();
        let error = session.reload().unwrap_err();
        assert!(matches!(error, OpenError::Description(_)), "{error}");
        assert!(error.to_string().contains("busses"), "{error}");
        as_it_was(&mut session);
        // A description that reads, and that describes a bank that does not load.
        fs::write(
            &path,
            DESCRIPTION.replace(r#"bus: "creatures""#, r#"bus: "cretures""#),
        )
        .unwrap();
        let error = session.reload().unwrap_err();
        assert!(matches!(error, OpenError::Bank(_)), "{error}");
        assert!(error.to_string().contains("cretures"), "{error}");
        as_it_was(&mut session);
        // A different description, in another file, that is wrong: the description that is open stays open.
        let other = folder.join("other.ron");
        fs::write(&other, "Bank(").unwrap();
        session.open(&other).unwrap_err();
        as_it_was(&mut session);
        // This is true even for a description that reads.
        // Such a description takes the place of the open description only for the time that is needed to find that its bank does not load.
        fs::write(
            &other,
            DESCRIPTION.replace(r#"bus: "creatures""#, r#"bus: "cretures""#),
        )
        .unwrap();
        let error = session.open(&other).unwrap_err();
        assert!(matches!(error, OpenError::Bank(_)), "{error}");
        as_it_was(&mut session);

        // When the description is corrected, the session reads it.
        fs::write(&path, DESCRIPTION.replace("0.25", "0.5")).unwrap();
        session.reload().unwrap();
        assert_eq!(session.parameter(0), Some(0.5));
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 1]);
    }

    #[test]
    fn a_bus_that_is_told_to_wait_stops_with_what_plays_into_it_and_continues_from_there() {
        let folder = folder("waits");
        let mut session = session();
        // Nothing is open, so there is no bus to tell.
        session.set_bus_paused(0, true);
        assert_eq!(session.is_bus_paused(0), None);
        assert!(!session.engine.is_bus_paused(BusId::MASTER));

        session.open(&folder.join("bank.ron")).unwrap();
        session.set_placed(0, false);
        // The call lasts one second, and it plays into the creatures, which play into the world.
        session.play(0);
        pass(&mut session, 0.1);
        let levels = session.levels();
        assert!(levels.buses[2].peak.0 > 0.3, "{:?}", levels.buses[2]);
        assert!(levels.buses.iter().all(|bus| !bus.paused && !bus.waits));

        // The world waits, and the creatures wait with it.
        // The master and the room do not wait.
        session.set_bus_paused(1, true);
        let told: Vec<Option<bool>> = (0..5).map(|bus| session.is_bus_paused(bus)).collect();
        let (yes, no) = (Some(true), Some(false));
        assert_eq!(told, [no, yes, no, no, None]);
        // A bus that does not wait is told to continue: nothing changes.
        session.set_bus_paused(3, false);
        assert_eq!(session.is_bus_paused(3), no);
        pass(&mut session, 0.05);
        let levels = session.levels();
        let said: Vec<(bool, bool)> = levels.buses.iter().map(|b| (b.paused, b.waits)).collect();
        assert_eq!(
            said,
            [(false, false), (true, true), (false, true), (false, false)]
        );
        // Two seconds pass, which is more time than the call lasts.
        // Nothing comes out of the two buses, and the call is still there.
        pass(&mut session, 2.0);
        let levels = session.levels();
        assert_eq!(levels.buses[1].peak, (0.0, 0.0));
        assert_eq!(levels.buses[2].peak, (0.0, 0.0));
        assert_eq!(levels.events, [1, 0]);
        // A sound that is played into a bus that waits also waits.
        session.play(0);
        pass(&mut session, 0.5);
        let levels = session.levels();
        assert_eq!(levels.buses[2].peak, (0.0, 0.0));
        assert_eq!(levels.events, [2, 0]);

        // The world continues: the first call continues from the place where it stopped, and the second call starts.
        session.set_bus_paused(1, false);
        assert_eq!(session.is_bus_paused(1), no);
        pass(&mut session, 0.5);
        let levels = session.levels();
        assert!(levels.buses[2].peak.0 > 0.3, "{:?}", levels.buses[2]);
        assert!(levels.buses.iter().all(|bus| !bus.paused && !bus.waits));
        assert_eq!(levels.events, [2, 0]);
        // The first call had a little less than nine tenths of a second left.
        pass(&mut session, 0.45);
        assert_eq!(session.levels().events, [1, 0]);
        pass(&mut session, 0.2);
        assert_eq!(session.levels().events, [0, 0]);

        // The master waits: everything waits.
        session.set_bus_paused(0, true);
        session.play(1);
        pass(&mut session, 0.05);
        session.levels();
        pass(&mut session, 0.2);
        let levels = session.levels();
        assert!(levels.buses.iter().all(|bus| bus.waits));
        assert!(levels.buses[0].paused && !levels.buses[3].paused);
        assert!(levels.buses.iter().all(|bus| bus.peak == (0.0, 0.0)));
        assert_eq!(levels.events, [0, 1]);
        assert!(session.engine.is_bus_paused(BusId::MASTER));
        // A line that the model does not have changes nothing.
        session.set_bus_paused(4, true);
        assert_eq!(session.is_bus_paused(4), None);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_bus_that_waits_still_waits_when_the_same_description_is_loaded_again() {
        let folder = folder("waits-again");
        let path = folder.join("bank.ron");
        let mut session = session();
        session.open(&path).unwrap();
        let paused = |session: &Session, name: &str| {
            let bus = session.engine.find_bus(name).unwrap();
            session.engine.is_bus_paused(bus)
        };
        // The master and the room wait, and the hum plays into the master.
        session.set_bus_paused(0, true);
        session.set_bus_paused(3, true);
        session.play(1);
        pass(&mut session, 0.05);

        // The changed description has one more bus, before the room.
        let changed = DESCRIPTION.replace(
            r#"Bus(name: "room","#,
            r#"Bus(name: "new"), Bus(name: "room","#,
        );
        assert_ne!(changed, DESCRIPTION);
        fs::write(&path, &changed).unwrap();
        session.reload().unwrap();
        let names: Vec<&str> = session
            .model()
            .unwrap()
            .buses
            .iter()
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, ["master", "world", "creatures", "new", "room"]);
        let told: Vec<Option<bool>> = (0..5).map(|bus| session.is_bus_paused(bus)).collect();
        let (yes, no) = (Some(true), Some(false));
        assert_eq!(told, [yes, no, no, no, yes]);
        assert!(session.engine.is_bus_paused(BusId::MASTER));
        assert!(paused(&session, "room") && !paused(&session, "new"));
        // The hum plays again, as an event that loops does, and it waits for the master.
        session.levels();
        pass(&mut session, 0.2);
        let levels = session.levels();
        assert_eq!(levels.events, [0, 1]);
        assert_eq!(levels.buses[0].peak, (0.0, 0.0));

        // A bus that gets another name is still the same bus.
        session.set_bus_paused(1, true);
        let world = Item::Bus("world".to_owned());
        let renamed = structure::renamed(session.bank().unwrap(), &world, "outside")
            .unwrap()
            .unwrap();
        session.make(&renamed).unwrap();
        assert_eq!(session.model().unwrap().buses[1].name, "outside");
        assert_eq!(session.is_bus_paused(1), yes);
        assert!(paused(&session, "outside"));
        // In the file, the room gets the name that the master is shown with.
        // The session reads this as another bus, and this bus does not wait because the master waits.
        let text = session.text().unwrap().replace("\"room\"", "\"master\"");
        fs::write(&path, text).unwrap();
        session.reload().unwrap();
        assert_eq!(session.model().unwrap().buses[4].name, MASTER);
        let told: Vec<Option<bool>> = (0..5).map(|bus| session.is_bus_paused(bus)).collect();
        assert_eq!(told, [yes, yes, no, no, no]);
        assert!(session.engine.is_bus_paused(BusId::MASTER));
        assert!(!paused(&session, MASTER));
        // In the same way, the master does not wait because that bus waits.
        session.set_bus_paused(0, false);
        session.set_bus_paused(4, true);
        session.reload().unwrap();
        let told: Vec<Option<bool>> = (0..5).map(|bus| session.is_bus_paused(bus)).collect();
        assert_eq!(told, [no, yes, no, no, yes]);
        assert!(!session.engine.is_bus_paused(BusId::MASTER));
        assert!(paused(&session, MASTER));
        // That bus gets another name while the master waits too.
        // The master still waits, and that bus still waits under its new name.
        session.set_bus_paused(0, true);
        let bus = Item::Bus(MASTER.to_owned());
        let renamed = structure::renamed(session.bank().unwrap(), &bus, "hall");
        session.make(&renamed.unwrap().unwrap()).unwrap();
        assert_eq!(session.model().unwrap().buses[4].name, "hall");
        let told: Vec<Option<bool>> = (0..5).map(|bus| session.is_bus_paused(bus)).collect();
        assert_eq!(told, [yes, yes, no, no, yes]);
        assert!(session.engine.is_bus_paused(BusId::MASTER));
        assert!(paused(&session, "hall"));
        session.set_bus_paused(0, false);
        // Now the master continues, so the hum is heard.
        session.levels();
        pass(&mut session, 0.2);
        assert!(session.levels().buses[0].peak.0 > 0.0);

        // A description that does not load leaves the open description as it was, with the buses that wait.
        session.set_bus_paused(0, true);
        let other = folder.join("other.ron");
        fs::write(
            &other,
            DESCRIPTION.replace(r#"bus: "creatures""#, r#"bus: "cretures""#),
        )
        .unwrap();
        session.open(&other).unwrap_err();
        let told: Vec<Option<bool>> = (0..5).map(|bus| session.is_bus_paused(bus)).collect();
        assert_eq!(told, [yes, yes, no, no, yes]);
        assert!(session.engine.is_bus_paused(BusId::MASTER));
        assert!(paused(&session, "outside") && paused(&session, "hall"));

        // A different description starts with no bus that waits, and this is true for the master too.
        fs::write(&other, DESCRIPTION).unwrap();
        session.open(&other).unwrap();
        let told: Vec<Option<bool>> = (0..5).map(|bus| session.is_bus_paused(bus)).collect();
        assert_eq!(told, [no, no, no, no, None]);
        assert!(!session.engine.is_bus_paused(BusId::MASTER));
        assert!(!paused(&session, "world") && !paused(&session, "room"));
        session.play(1);
        session.levels();
        pass(&mut session, 0.2);
        assert!(session.levels().buses[0].peak.0 > 0.0);
        let _ = fs::remove_dir_all(&folder);
    }

    /// A bank with something to place: a bus, a room that the bus is heard in, an event that says how far it is heard, and an event that does not say this.
    const SPACE: &str = r#"Bank(
    sounds: [Sound(name: "tone", file: "tone.wav")],
    buses: [Bus(name: "world"), Bus(name: "room")],
    events: [
        Event(
            name: "near",
            sounds: ["tone"],
            bus: "world",
            looping: true,
            attenuation: Attenuation(min_distance: 2.0, max_distance: 40.0),
            send: Send(to: "room", gain: 0.5),
        ),
        Event(name: "far", sounds: ["tone"], bus: "world", looping: true),
    ],
)"#;

    /// Makes a session with that bank open.
    fn in_space(name: &str) -> (Session, PathBuf) {
        let path = folder(name).join("space.ron");
        fs::write(&path, SPACE).unwrap();
        let mut session = session();
        session.open(&path).unwrap();
        (session, path)
    }

    /// Returns the highest level that the bus on that line reaches, left and right, after everything has become stable where it is now.
    fn loudest(session: &mut Session, bus: usize) -> (f32, f32) {
        pass(session, 0.3);
        session.levels();
        pass(session, 0.2);
        session.levels().buses[bus].peak
    }

    /// Returns the gain that the engine has for the bus of that name, or for the master.
    fn gain_of(session: &Session, name: Option<&str>) -> f32 {
        let id = match name {
            Some(name) => session.engine.find_bus(name).unwrap(),
            None => BusId::MASTER,
        };
        let profile = session.engine.profile();
        profile.buses.iter().find(|bus| bus.id == id).unwrap().gain
    }

    /// Returns one answer for each of the first five lines of the buses.
    fn lines(session: &Session, ask: fn(&Session, usize) -> Option<bool>) -> Vec<Option<bool>> {
        (0..5).map(|bus| ask(session, bus)).collect()
    }

    #[test]
    fn a_bus_that_is_muted_gives_nothing_and_everything_continues() {
        let folder = folder("muted");
        let mut session = session();
        let (yes, no) = (Some(true), Some(false));
        // Nothing is open, so there is no bus to mute.
        session.set_bus_muted(0, true);
        assert_eq!(session.is_bus_muted(0), None);
        assert_eq!(gain_of(&session, None), 1.0);

        session.open(&folder.join("bank.ron")).unwrap();
        session.set_placed(0, false);
        // The world is muted, and the call plays into the creatures, which play into the world.
        session.set_bus_muted(1, true);
        assert_eq!(
            lines(&session, Session::is_bus_muted),
            [no, yes, no, no, None]
        );
        session.play(0);
        pass(&mut session, 0.1);
        let levels = session.levels();
        let muted: Vec<bool> = levels.buses.iter().map(|bus| bus.muted).collect();
        assert_eq!(muted, [false, true, false, false]);
        // The creatures give their sound, and nothing leaves the world: not to the master, and not to the room that the world sends to.
        assert!(levels.buses[2].peak.0 > 0.3, "{:?}", levels.buses[2]);
        assert_eq!(levels.buses[1].peak, (0.0, 0.0));
        assert_eq!(levels.buses[3].peak, (0.0, 0.0));
        assert_eq!(levels.buses[0].peak, (0.0, 0.0));
        assert_eq!(gain_of(&session, Some("world")), 0.0);
        assert_eq!(gain_of(&session, Some("creatures")), 1.0);
        // The call continues, so it ends after its one second.
        assert_eq!(levels.events, [1, 0]);
        pass(&mut session, 1.0);
        assert_eq!(session.levels().events, [0, 0]);

        // The world is heard again.
        session.play(0);
        session.set_bus_muted(1, false);
        assert_eq!(session.is_bus_muted(1), no);
        pass(&mut session, 0.1);
        let levels = session.levels();
        assert!(levels.buses[1].peak.0 > 0.3 && levels.buses[0].peak.0 > 0.3);
        assert!(levels.buses.iter().all(|bus| !bus.muted));
        assert_eq!(gain_of(&session, Some("world")), 1.0);
        // A bus that is not muted is told to be heard again: nothing changes.
        session.set_bus_muted(3, false);
        assert_eq!(session.is_bus_muted(3), no);

        // The master is muted: nothing is heard, and the volume that is set during this time is the volume when the master is heard again.
        session.set_volume(0.5);
        assert_eq!(gain_of(&session, None), 0.5);
        session.set_bus_muted(0, true);
        assert_eq!(gain_of(&session, None), 0.0);
        session.set_volume(0.25);
        assert_eq!((session.volume(), gain_of(&session, None)), (0.25, 0.0));
        pass(&mut session, 0.05);
        session.levels();
        pass(&mut session, 0.1);
        let levels = session.levels();
        assert_eq!(levels.buses[0].peak, (0.0, 0.0));
        assert!(levels.buses[1].peak.0 > 0.3);
        session.set_bus_muted(0, false);
        assert_eq!(gain_of(&session, None), 0.25);
        // A line that the model does not have changes nothing.
        session.set_bus_muted(4, true);
        assert_eq!(session.is_bus_muted(4), None);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn what_an_event_sends_by_itself_does_not_go_through_its_bus() {
        let (mut session, path) = in_space("muted-send");
        // The world is muted, and an event that plays into the world also sends to the room by itself.
        session.set_bus_muted(1, true);
        session.play(0);
        pass(&mut session, 0.2);
        let levels = session.levels();
        assert_eq!(levels.buses[1].peak, (0.0, 0.0));
        assert!(levels.buses[2].peak.0 > 0.05, "{:?}", levels.buses[2]);
        assert!(levels.buses[0].peak.0 > 0.05, "{:?}", levels.buses[0]);
        // With the room muted too, nothing is heard.
        session.set_bus_muted(2, true);
        assert_eq!(loudest(&mut session, 0), (0.0, 0.0));
        session.set_bus_muted(1, false);
        session.set_bus_muted(2, false);

        // The world is heard alone: the event is heard with what it sends to the room.
        session.set_bus_solo(1, true);
        pass(&mut session, 0.2);
        session.levels();
        pass(&mut session, 0.2);
        let levels = session.levels();
        assert!(levels.buses[1].peak.0 > 0.05 && levels.buses[2].peak.0 > 0.05);
        let apart: Vec<bool> = levels.buses.iter().map(|bus| bus.apart).collect();
        assert_eq!(apart, [true, false, true]);
        // The room is heard alone, and no sound plays into the room: nothing is heard.
        // (What other sounds send to the room is not heard alone, because a sound is heard or not with everything that it does.)
        session.set_bus_solo(1, false);
        session.set_bus_solo(2, true);
        assert_eq!(loudest(&mut session, 0), (0.0, 0.0));
        assert_eq!(session.levels().events, [1, 0]);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_buses_that_are_heard_alone_are_the_only_ones_with_sounds_that_are_heard() {
        let folder = folder("alone");
        let mut session = session();
        let (yes, no) = (Some(true), Some(false));
        session.set_bus_solo(1, true);
        assert_eq!(session.is_bus_solo(1), None);
        session.open(&folder.join("bank.ron")).unwrap();
        session.set_placed(0, false);
        // The parameters of the engine are the two of the bank, and one of the studio for each of the two events.
        let parameters = |session: &Session| session.engine.profile().parameters.len();
        assert_eq!(parameters(&session), 4);

        // The creatures are heard alone, and the hum plays into the master.
        session.set_bus_solo(2, true);
        assert_eq!(
            lines(&session, Session::is_bus_solo),
            [no, no, yes, no, None]
        );
        session.play(1);
        pass(&mut session, 0.3);
        let levels = session.levels();
        assert_eq!(levels.buses[0].peak, (0.0, 0.0));
        assert_eq!(levels.events, [0, 1]);
        let said: Vec<(bool, bool)> = levels.buses.iter().map(|b| (b.solo, b.apart)).collect();
        assert_eq!(
            said,
            [(false, true), (false, true), (true, false), (false, true)]
        );
        // The call plays into the creatures, so it is heard, through the world and the master.
        session.play(0);
        pass(&mut session, 0.1);
        let levels = session.levels();
        assert!(levels.buses[2].peak.0 > 0.3 && levels.buses[0].peak.0 > 0.3);
        // The master cannot be heard alone, because this would change nothing.
        session.set_bus_solo(0, true);
        assert_eq!(session.is_bus_solo(0), no);

        // The world is heard alone too, and then the creatures are not: the creatures are under the world, so the call is still heard.
        session.set_bus_solo(1, true);
        session.set_bus_solo(2, false);
        assert_eq!(
            lines(&session, Session::is_bus_solo),
            [no, yes, no, no, None]
        );
        pass(&mut session, 0.05);
        session.levels();
        pass(&mut session, 0.1);
        let levels = session.levels();
        assert!(levels.buses[2].peak.0 > 0.3 && levels.buses[0].peak.0 > 0.3);
        let apart: Vec<bool> = levels.buses.iter().map(|bus| bus.apart).collect();
        assert_eq!(apart, [true, false, false, true]);
        // The call ends, and only the hum plays.
        // The room still gives the end of what the call sent to it through the world, because the call was heard with everything that it does.
        pass(&mut session, 1.0);
        session.levels();
        pass(&mut session, 0.2);
        let levels = session.levels();
        assert_eq!(levels.events, [0, 1]);
        assert!(levels.buses[3].peak.0 > 0.0 && levels.buses[0].peak.0 > 0.0);
        // With the room muted, nothing is heard: the hum is not heard.
        session.set_bus_muted(3, true);
        assert_eq!(loudest(&mut session, 0), (0.0, 0.0));
        session.set_bus_muted(3, false);
        // A sound that is played as it is, with no event, is always heard.
        session.hear(0);
        pass(&mut session, 0.1);
        assert!(session.levels().buses[0].peak.0 > 0.3);
        pass(&mut session, 1.0);
        session.levels();

        // No bus is heard alone: the hum is heard, from the place that it has reached.
        session.set_bus_solo(1, false);
        pass(&mut session, 0.2);
        let levels = session.levels();
        assert!(levels.buses[0].peak.0 > 0.1, "{:?}", levels.buses[0]);
        assert!(levels.buses.iter().all(|bus| !bus.solo && !bus.apart));
        // A line that the model does not have changes nothing.
        session.set_bus_solo(4, true);
        assert_eq!(session.is_bus_solo(4), None);
        assert_eq!(parameters(&session), 4);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn what_is_muted_or_heard_alone_stays_so_when_the_same_description_is_loaded_again() {
        let folder = folder("marked-again");
        let path = folder.join("bank.ron");
        let mut session = session();
        session.open(&path).unwrap();
        let (yes, no) = (Some(true), Some(false));
        let parameters = |session: &Session| session.engine.profile().parameters.len();
        // The room is muted, the creatures are heard alone, and the hum plays into the master.
        session.set_bus_muted(3, true);
        session.set_bus_solo(2, true);
        session.set_volume(0.5);
        session.play(1);
        pass(&mut session, 0.05);

        // The changed description has one more bus, before the room, and one more event.
        let changed = DESCRIPTION
            .replace(
                r#"Bus(name: "room","#,
                r#"Bus(name: "new", gain: 0.5), Bus(name: "room","#,
            )
            .replace(
                r#"Event(name: "call","#,
                r#"Event(name: "first", sounds: ["tone"], bus: "new"), Event(name: "call","#,
            );
        assert_eq!(changed.matches("new").count(), 2);
        fs::write(&path, &changed).unwrap();
        session.reload().unwrap();
        assert_eq!(
            lines(&session, Session::is_bus_muted),
            [no, no, no, no, yes]
        );
        assert_eq!(lines(&session, Session::is_bus_solo), [no, no, yes, no, no]);
        assert_eq!(gain_of(&session, Some("room")), 0.0);
        assert_eq!(gain_of(&session, Some("new")), 0.5);
        assert_eq!(gain_of(&session, None), 0.5);
        // The studio has one parameter for each event of the bank that is loaded now, and none for the events of the bank before.
        assert_eq!(parameters(&session), 2 + 3);
        // The hum plays again, as an event that loops does, and it is still not heard.
        session.levels();
        pass(&mut session, 0.3);
        let levels = session.levels();
        assert_eq!(levels.events, [0, 0, 1]);
        assert_eq!(levels.buses[0].peak, (0.0, 0.0));
        // The new event plays into the new bus, which is not heard alone either.
        session.set_placed(0, false);
        session.play(0);
        pass(&mut session, 0.2);
        assert_eq!(session.levels().buses[0].peak, (0.0, 0.0));
        // A bus that is muted goes back to the gain that the bank says.
        session.set_bus_muted(3, true);
        assert_eq!(gain_of(&session, Some("new")), 0.0);
        session.set_bus_muted(3, false);
        assert_eq!(gain_of(&session, Some("new")), 0.5);

        // A bus that gets another name is still the same bus.
        for (from, to) in [("creatures", "animals"), ("room", "hall")] {
            let bus = Item::Bus(from.to_owned());
            let renamed = structure::renamed(session.bank().unwrap(), &bus, to);
            session.make(&renamed.unwrap().unwrap()).unwrap();
        }
        let names: Vec<&str> = session
            .model()
            .unwrap()
            .buses
            .iter()
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, ["master", "world", "animals", "new", "hall"]);
        assert_eq!(
            lines(&session, Session::is_bus_muted),
            [no, no, no, no, yes]
        );
        assert_eq!(lines(&session, Session::is_bus_solo), [no, no, yes, no, no]);
        assert_eq!(gain_of(&session, Some("hall")), 0.0);
        assert_eq!(parameters(&session), 2 + 3);

        // A description that does not load leaves the open description as it was, with all of this.
        session.set_bus_muted(0, true);
        let other = folder.join("other.ron");
        fs::write(
            &other,
            DESCRIPTION.replace(r#"bus: "creatures""#, r#"bus: "cretures""#),
        )
        .unwrap();
        session.open(&other).unwrap_err();
        assert_eq!(
            lines(&session, Session::is_bus_muted),
            [yes, no, no, no, yes]
        );
        assert_eq!(lines(&session, Session::is_bus_solo), [no, no, yes, no, no]);
        assert_eq!(gain_of(&session, Some("hall")), 0.0);
        assert_eq!(gain_of(&session, None), 0.0);
        assert_eq!(parameters(&session), 2 + 3);
        session.levels();
        pass(&mut session, 0.3);
        assert_eq!(session.levels().buses[0].peak, (0.0, 0.0));

        // A different description starts with no bus that is muted, and with no bus that is heard alone.
        fs::write(&other, DESCRIPTION).unwrap();
        session.open(&other).unwrap();
        assert_eq!(
            lines(&session, Session::is_bus_muted),
            [no, no, no, no, None]
        );
        assert_eq!(
            lines(&session, Session::is_bus_solo),
            [no, no, no, no, None]
        );
        assert_eq!(gain_of(&session, None), 0.5);
        assert_eq!(gain_of(&session, Some("room")), 1.0);
        assert_eq!(parameters(&session), 2 + 2);
        session.play(1);
        session.levels();
        pass(&mut session, 0.3);
        assert!(session.levels().buses[0].peak.0 > 0.0);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_description_is_saved_under_another_name_and_goes_on_from_there() {
        let folder = folder("as");
        let path = folder.join("bank.ron");
        let mut session = session();
        // Nothing is open, so there is nothing to save.
        assert!(session.save_as(&folder.join("none.ron")).is_err());
        assert!(!folder.join("none.ron").exists());

        session.open(&path).unwrap();
        session
            .set(
                &of([Step::Field("events"), Step::Named("call")], "gain"),
                "0.5",
            )
            .unwrap();
        session.play(1);
        pass(&mut session, 0.05);
        let changed = session.text().unwrap().to_owned();
        assert!(session.is_modified() && session.can_undo());

        // In the same folder: the new file holds what is in the studio, and the old file is as it was.
        let copy = folder.join("copy.ron");
        assert!(!session.save_as(&copy).unwrap());
        assert_eq!(session.path(), Some(copy.as_path()));
        assert_eq!(fs::read_to_string(&copy).unwrap(), changed);
        assert_eq!(fs::read_to_string(&path).unwrap(), DESCRIPTION);
        assert!(!session.is_modified());
        // Nothing else has changed: the hum still plays, and the change can still be undone.
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 1]);
        assert!(session.undo().unwrap());
        assert_eq!(session.text(), Some(DESCRIPTION));
        assert!(session.is_modified());
        assert!(session.redo().unwrap());
        assert!(!session.is_modified());

        // In another folder: the description names the file of its sound from there.
        fs::create_dir_all(folder.join("deep/er")).unwrap();
        let far = folder.join("deep/er/far.ron");
        assert!(session.save_as(&far).unwrap());
        assert_eq!(session.path(), Some(far.as_path()));
        let written = fs::read_to_string(&far).unwrap();
        assert_eq!(session.text(), Some(written.as_str()));
        assert_eq!(
            written,
            changed.replace("file: \"tone.wav\"", "file: \"../../tone.wav\"")
        );
        assert_eq!(session.model().unwrap().sounds[0].file, "../../tone.wav");
        assert!(!session.is_modified());
        // The changes from before cannot be undone, because their texts name the file from the old folder.
        assert!(!session.can_undo() && !session.can_redo());
        // The hum still plays, and the description loads from its new place, here and from its file.
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 1]);
        session
            .set(
                &of([Step::Field("events"), Step::Named("call")], "gain"),
                "0.25",
            )
            .unwrap();
        session.save().unwrap();
        let mut other = Session::silent();
        other.open(&far).unwrap();
        assert_eq!(other.bank(), session.bank());
        assert_eq!(other.bank().unwrap().sounds[0].data, tone());
        // Back in the first folder, the file is named as it was.
        let back = folder.join("back.ron");
        assert!(session.save_as(&back).unwrap());
        assert!(
            fs::read_to_string(&back)
                .unwrap()
                .contains("file: \"tone.wav\"")
        );

        // A place where nothing can be written is an error, and nothing has changed.
        let nowhere = folder.join("no such folder/x.ron");
        assert!(session.save_as(&nowhere).is_err());
        assert_eq!(session.path(), Some(back.as_path()));
        assert!(session.text().unwrap().contains("file: \"tone.wav\""));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_bank_is_made_as_a_file_that_a_game_loads() {
        let folder = folder("made");
        let path = folder.join("bank.ron");
        let mut session = session();
        // Nothing is open, so there is no bank to make.
        assert!(session.make_bank(&folder.join("none.bank")).is_err());
        assert!(!folder.join("none.bank").exists());
        assert_eq!(session.bank_file_to_offer(), None);

        session.open(&path).unwrap();
        assert_eq!(session.bank_file(), None);
        assert_eq!(session.bank_file_to_offer(), Some(folder.join("bank.bank")));
        let to = folder.join("game.bank");
        let made = session.make_bank(&to).unwrap();
        let file = fs::read(&to).unwrap();
        assert_eq!(
            made,
            Made {
                bytes: file.len(),
                sounds: 1,
                buses: 3,
                events: 2,
                parameters: 2,
                curves: 3,
            }
        );
        // The file is the bank that is loaded here, with its sound in it, and an engine loads it.
        let read = Bank::from_bytes(&file).unwrap();
        assert_eq!(&read, session.bank().unwrap());
        assert_eq!(read.sounds[0].data, tone());
        let engine = AudioEngine::offline(48_000);
        engine.load_bank(&read).unwrap();
        assert!(engine.find_event("call").is_some());
        // The studio offers the same file the next time.
        assert_eq!(session.bank_file(), Some(to.as_path()));
        assert_eq!(session.bank_file_to_offer(), Some(to.clone()));

        // The bank holds what was changed here, saved or not.
        session
            .set(
                &of([Step::Field("events"), Step::Named("call")], "gain"),
                "0.5",
            )
            .unwrap();
        assert!(session.is_modified());
        session.make_bank(&to).unwrap();
        let read = Bank::from_bytes(&fs::read(&to).unwrap()).unwrap();
        assert_eq!(read.events[0].gain, 0.5);
        assert_eq!(fs::read_to_string(&path).unwrap(), DESCRIPTION);
        // The file is still the one to offer after the same description is loaded again.
        session.reload().unwrap();
        assert_eq!(session.bank_file(), Some(to.as_path()));

        // The session does not write over the description, and what cannot be written is an error.
        let error = session.make_bank(&path).unwrap_err();
        assert!(error.to_string().contains("description"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), DESCRIPTION);
        assert!(
            session
                .make_bank(&folder.join("no such folder/game.bank"))
                .is_err()
        );
        assert_eq!(session.bank_file(), Some(to.as_path()));

        // Another description starts with no file for its bank.
        let other = folder.join("other.bank.ron");
        fs::write(&other, DESCRIPTION).unwrap();
        session.open(&other).unwrap();
        assert_eq!(session.bank_file(), None);
        assert_eq!(
            session.bank_file_to_offer(),
            Some(folder.join("other.bank"))
        );
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_file_of_a_bank_is_named_from_its_description() {
        for (description, bank) in [
            ("game.ron", "game.bank"),
            ("game.bank.ron", "game.bank"),
            ("music/Game.Bank.RON", "music/Game.bank"),
            ("notes", "notes.bank"),
            ("notes.txt", "notes.txt.bank"),
            (".ron", "bank.bank"),
            ("/a/b/demo.ron", "/a/b/demo.bank"),
        ] {
            assert_eq!(
                bank_file_for(Path::new(description)),
                Path::new(bank),
                "{description}"
            );
        }
    }

    #[test]
    fn what_was_made_is_said_in_a_few_words() {
        let made = Made {
            bytes: 34_512,
            sounds: 1,
            buses: 3,
            events: 2,
            parameters: 0,
            curves: 1,
        };
        assert_eq!(
            made.said(),
            "34.5 kB, 1 sound, 3 buses, 2 events, 0 parameters, 1 curve"
        );
        for (bytes, said) in [
            (0, "0 bytes"),
            (1, "1 byte"),
            (999, "999 bytes"),
            (1000, "1.0 kB"),
            (999_949, "999.9 kB"),
            (1_000_000, "1.0 MB"),
            (12_345_678, "12.3 MB"),
        ] {
            assert_eq!(size_said(bytes), said);
        }
    }

    #[test]
    fn the_things_of_the_bank_that_are_probably_not_wanted_are_said() {
        let folder = folder("problems");
        let path = folder.join("bank.ron");
        let mut session = session();
        // Nothing is open, so there is nothing to say.
        assert_eq!(session.problems(), []);
        session.open(&path).unwrap();
        let said = |session: &Session| -> Vec<String> {
            let problems = session.problems();
            problems.into_iter().map(|problem| problem.says).collect()
        };
        // In this bank, one parameter controls nothing.
        assert_eq!(said(&session), ["The parameter tension controls nothing."]);
        assert_eq!(
            session.problems()[0].item,
            Some(Item::Parameter("tension".to_owned()))
        );
        // The list follows the description: without this parameter, there is nothing to say.
        let gone = structure::without_parameter(session.bank().unwrap(), "tension").unwrap();
        session.make(&gone).unwrap();
        assert_eq!(said(&session), [""; 0]);
        assert!(session.undo().unwrap());
        assert_eq!(said(&session).len(), 1);

        // The hum plays into the master, at half of the full scale.
        // One hum is not too loud.
        session.play(1);
        pass(&mut session, 3.0);
        assert!(session.levels().buses[0].peak.0 <= 1.0);
        assert_eq!(said(&session).len(), 1);
        // Three of them go over the full scale, and the session says so when it has seen the levels.
        session.play(1);
        session.play(1);
        pass(&mut session, 3.0);
        assert_eq!(said(&session).len(), 1);
        assert!(session.levels().buses[0].peak.0 > 1.0);
        assert_eq!(
            said(&session),
            [
                "The parameter tension controls nothing.",
                "The sound went over the full scale at the master: it is cut off at the output."
            ]
        );
        assert_eq!(session.problems()[1].item, None);
        // The session still says so after the sound has stopped.
        session.stop_all();
        pass(&mut session, 5.0);
        session.levels();
        assert_eq!(said(&session).len(), 2);
        // When the bank is loaded again, the session listens again from nothing.
        session.reload().unwrap();
        pass(&mut session, 1.0);
        session.levels();
        assert_eq!(said(&session), ["The parameter tension controls nothing."]);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn what_moves_in_its_list_is_still_what_it_was() {
        let folder = folder("moved");
        let mut session = session();
        session.open(&folder.join("bank.ron")).unwrap();
        // The room waits, the depth was moved, the call is played from no place, and the hum plays.
        session.set_bus_paused(3, true);
        session.set_parameter(0, 1.5);
        session.set_placed(0, false);
        session.play(1);
        pass(&mut session, 0.05);
        let moved = |session: &mut Session, item: Item, up: bool| {
            let change = structure::moved(session.bank().unwrap(), &item, up).unwrap();
            session.make(&change).unwrap();
        };
        // The room moves up: it is now before the world, and it still waits.
        moved(&mut session, Item::Bus("room".to_owned()), true);
        let names: Vec<&str> = session
            .model()
            .unwrap()
            .buses
            .iter()
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, ["master", "room", "world", "creatures"]);
        let waits: Vec<Option<bool>> = (0..4).map(|bus| session.is_bus_paused(bus)).collect();
        assert_eq!(waits, [Some(false), Some(true), Some(false), Some(false)]);
        // The depth moves down: it still has the value that it was moved to.
        moved(&mut session, Item::Parameter("depth".to_owned()), false);
        assert_eq!(session.model().unwrap().parameters[1].name, "depth");
        assert_eq!(
            (session.parameter(0), session.parameter(1)),
            (Some(0.0), Some(1.5))
        );
        // The hum moves up: it plays again, and the call is still played from no place.
        moved(&mut session, Item::Event("hum".to_owned()), true);
        assert_eq!(session.model().unwrap().events[0].name, "hum");
        assert_eq!(session.is_placed(1), Some(false));
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [1, 0]);
        // Each move is one change that can be undone.
        for _ in 0..3 {
            assert!(session.undo().unwrap());
        }
        assert_eq!(session.text(), Some(DESCRIPTION));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_sounds_of_a_description_are_read_on_other_threads_before_it_is_opened() {
        let folder = folder("warm");
        let path = folder.join("bank.ron");
        let mut session = session();
        // The threads read and decode the sound, and nothing changes in the session during this time.
        let mut warming = session.warm(&path).unwrap();
        warming.wait();
        assert_eq!(warming.look(), (1, 1));
        assert!(session.model().is_none());
        assert_eq!(session.sounds.decoded(), 0);
        session.open_warm(&path, warming).unwrap();
        assert_eq!(session.model(), Some(&described()));
        assert_eq!(session.sounds.decoded(), 1);
        session.play(1);
        pass(&mut session, 0.3);
        assert!(session.levels().buses[0].peak.0 > 0.0);

        // The same description again: the sound is read, and it is not decoded again.
        let mut warming = session.warm(&path).unwrap();
        warming.wait();
        session.open_warm(&path, warming).unwrap();
        assert_eq!(session.sounds.decoded(), 1);
        // The file of the sound has changed: the threads decode it, and the session uses what they decoded.
        let quieter = encode_wav(&Clip {
            samples: (0..8000).map(|i| (i as f32 * 0.05).sin() * 0.25).collect(),
            sample_rate: 8000,
            channels: 1,
        });
        fs::write(folder.join("tone.wav"), &quieter).unwrap();
        let mut warming = session.warm(&path).unwrap();
        warming.wait();
        session.open_warm(&path, warming).unwrap();
        assert_eq!(session.sounds.decoded(), 2);
        assert_eq!(session.bank().unwrap().sounds[0].data, quieter);

        // The file of the description is changed by another program: the session reads it with the sounds that the threads read.
        assert_eq!(session.would_refresh().unwrap(), Refreshed::Same);
        fs::write(&path, DESCRIPTION.replace("0.25", "0.5")).unwrap();
        assert_eq!(session.would_refresh().unwrap(), Refreshed::Read);
        let mut warming = session.warm(&path).unwrap();
        warming.wait();
        assert_eq!(session.refresh_warm(warming).unwrap(), Refreshed::Read);
        assert_eq!(session.parameter(0), Some(0.5));
        assert_eq!(session.sounds.decoded(), 2);
        // Nothing is left of this for the next time: the session reads the files again when it opens the description in the usual way.
        fs::write(folder.join("tone.wav"), tone()).unwrap();
        session.reload().unwrap();
        assert_eq!(session.bank().unwrap().sounds[0].data, tone());
        assert_eq!(session.sounds.decoded(), 3);
        // The same is true after a look that reads nothing.
        let mut warming = session.warm(&path).unwrap();
        warming.wait();
        assert_eq!(session.refresh_warm(warming).unwrap(), Refreshed::Same);
        fs::write(folder.join("tone.wav"), &quieter).unwrap();
        session.reload().unwrap();
        assert_eq!(session.bank().unwrap().sounds[0].data, quieter);

        // There is nothing to read for a description that is not there, that cannot be read, or that names no sound.
        assert!(session.warm(&folder.join("none.ron")).is_none());
        fs::write(folder.join("wrong.ron"), "Bank(").unwrap();
        assert!(session.warm(&folder.join("wrong.ron")).is_none());
        fs::write(folder.join("empty.ron"), structure::NEW).unwrap();
        assert!(session.warm(&folder.join("empty.ron")).is_none());
        // A sound file that is not there is found when the description is opened, with the usual error.
        fs::remove_file(folder.join("tone.wav")).unwrap();
        let mut warming = session.warm(&path).unwrap();
        warming.wait();
        assert_eq!(warming.look(), (1, 1));
        let error = session.open_warm(&path, warming).unwrap_err();
        assert!(error.to_string().contains("tone.wav"), "{error}");
        assert_eq!(session.parameter(0), Some(0.5));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_change_that_is_not_a_change_of_a_sound_decodes_no_sound_again() {
        let folder = folder("decoded");
        let path = folder.join("bank.ron");
        let mut session = session();
        session.open(&path).unwrap();
        // The bank has one sound, and the session decoded it when it opened the bank.
        assert_eq!(session.sounds.decoded(), 1);
        session.play(1);
        pass(&mut session, 0.05);
        // A number of an event, a point of a curve, one more bus, another name: the bank is loaded again each time, and nothing is decoded.
        let call = [Step::Field("events"), Step::Named("call")];
        session.set(&of(call, "gain"), "0.5").unwrap();
        let world = Item::Bus("world".to_owned());
        let renamed = structure::renamed(session.bank().unwrap(), &world, "outside");
        session.make(&renamed.unwrap().unwrap()).unwrap();
        session
            .make(&structure::new_bus(session.bank().unwrap()))
            .unwrap();
        session.undo().unwrap();
        session.reload().unwrap();
        assert_eq!(session.sounds.decoded(), 1);
        // The sound is still heard after all of this.
        pass(&mut session, 0.3);
        assert!(session.levels().buses[0].peak.0 > 0.0);
        // A change that does not load leaves the bank as it was, and decodes nothing either.
        let wrong = DESCRIPTION.replace(r#"bus: "creatures""#, r#"bus: "cretures""#);
        fs::write(&path, wrong).unwrap();
        session.reload().unwrap_err();
        assert_eq!(session.sounds.decoded(), 1);
        session.play(0);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events[0], 1);

        // A sound file that changes is decoded, and the file that it replaces is forgotten.
        let quieter = encode_wav(&Clip {
            samples: (0..8000).map(|i| (i as f32 * 0.05).sin() * 0.25).collect(),
            sample_rate: 8000,
            channels: 1,
        });
        fs::write(folder.join("tone.wav"), quieter).unwrap();
        fs::write(&path, DESCRIPTION).unwrap();
        session.reload().unwrap();
        assert_eq!(session.sounds.decoded(), 2);
        fs::write(folder.join("tone.wav"), tone()).unwrap();
        session.reload().unwrap();
        assert_eq!(session.sounds.decoded(), 3);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_shape_of_a_sound_is_read_away_from_the_caller() {
        let folder = folder("shape");
        let path = folder.join("bank.ron");
        let mut session = session();
        // Nothing is open, so there is no sound.
        assert_eq!(session.shape(0), None);
        session.open(&path).unwrap();
        // The first answer does not wait for the sound to be read.
        assert_eq!(session.shape(0), Some(Shaped::Reading));
        let shape = session.shape_when_read(0).unwrap().unwrap();
        assert_eq!(shape.said(), "WAV, 1.00 s, 1 channel, 8000 Hz, 16.0 kB");
        assert_eq!(shape.loudest_said(), "-6.0 dB");
        assert_eq!(session.shape(0), Some(Shaped::Ready(shape.clone())));
        // The bank has one sound.
        assert_eq!(session.shape(1), None);
        assert_eq!(session.shape_when_read(1), None);

        // The same file is not read again when the description is loaded again, here or from its file.
        session
            .set(
                &of([Step::Field("events"), Step::Named("call")], "gain"),
                "0.5",
            )
            .unwrap();
        let Some(Shaped::Ready(again)) = session.shape(0) else {
            panic!("the sound is read again");
        };
        assert!(Arc::ptr_eq(&again, &shape));
        session.reload().unwrap();
        let Some(Shaped::Ready(again)) = session.shape(0) else {
            panic!("the sound is read again");
        };
        assert!(Arc::ptr_eq(&again, &shape));

        // A file that has changed is another sound, even when it has the same size.
        let quieter = encode_wav(&Clip {
            samples: (0..8000).map(|i| (i as f32 * 0.05).sin() * 0.25).collect(),
            sample_rate: 8000,
            channels: 1,
        });
        assert_eq!(quieter.len(), tone().len());
        fs::write(folder.join("tone.wav"), quieter).unwrap();
        session.reload().unwrap();
        assert_eq!(session.shape(0), Some(Shaped::Reading));
        let changed = session.shape_when_read(0).unwrap().unwrap();
        assert_eq!(changed.said(), shape.said());
        assert_eq!(changed.loudest_said(), "-12.0 dB");
        let longer = encode_wav(&Clip {
            samples: (0..16_000)
                .map(|i| (i as f32 * 0.05).sin() * 0.25)
                .collect(),
            sample_rate: 8000,
            channels: 1,
        });
        fs::write(folder.join("tone.wav"), longer).unwrap();
        session.reload().unwrap();
        assert_eq!(session.shape(0), Some(Shaped::Reading));
        let changed = session.shape_when_read(0).unwrap().unwrap();
        assert_eq!(changed.said(), "WAV, 2.00 s, 1 channel, 8000 Hz, 32.0 kB");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_sound_that_is_decoded_while_it_plays_has_a_shape_too() {
        let folder = folder("shape-of-a-stream");
        let path = folder.join("music.ron");
        let song = include_bytes!("../tests/fixtures/mono_8k_libvorbis_q2.ogg");
        fs::write(folder.join("song.ogg"), song).unwrap();
        fs::write(
            &path,
            r#"Bank(
                sounds: [Sound(name: "song", file: "song.ogg", streamed: true)],
                events: [Event(name: "music", sounds: ["song"])],
            )"#,
        )
        .unwrap();
        let mut session = session();
        session.open(&path).unwrap();
        let shape = session.shape_when_read(0).unwrap().unwrap();
        assert!(shape.said().starts_with("Ogg Vorbis, "), "{}", shape.said());
        assert!(
            shape.said().ends_with("1 channel, 8000 Hz, 3.0 kB"),
            "{}",
            shape.said()
        );
        assert!(shape.frames > 1000 && !shape.parts.is_empty());
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_sound_that_cannot_be_read_says_why() {
        let mut shapes = Shapes::default();
        let not_a_sound = b"this is a text";
        let key = (not_a_sound.len(), 7);
        assert_eq!(shapes.ask(key, not_a_sound), Shaped::Reading);
        let said = loop {
            match shapes.ask(key, not_a_sound) {
                Shaped::Reading => std::thread::sleep(std::time::Duration::from_millis(1)),
                other => break other,
            }
        };
        let Shaped::Failed(why) = &said else {
            panic!("{said:?}");
        };
        assert!(why.contains("not a WAV file"), "{why}");
        // The answer is kept, and nothing is read again.
        assert_eq!(shapes.ask(key, not_a_sound), said);
        assert!(shapes.reading.is_empty());
    }

    /// The places that a sound has reached, in hundredths of a second.
    fn heads(session: &Session, sound: usize, event: Option<usize>) -> Vec<i32> {
        let heads = session.playheads(sound, event).into_iter();
        heads.map(|at| (at * 100.0).round() as i32).collect()
    }

    #[test]
    fn a_sound_that_plays_says_where_each_voice_is() {
        let folder = folder("playheads");
        let mut session = session();
        session.open(&folder.join("bank.ron")).unwrap();
        assert!(heads(&session, 0, None).is_empty());
        assert!(!session.seek(0, None, 0.5));
        // The sound lasts one second.
        session.hear(0);
        pass(&mut session, 0.25);
        assert_eq!(heads(&session, 0, None), [25]);
        // It does not move on while the master waits.
        session.set_bus_paused(0, true);
        pass(&mut session, 0.3);
        let waits = heads(&session, 0, None)[0];
        assert!((25..=27).contains(&waits), "{waits}");
        session.set_bus_paused(0, false);
        pass(&mut session, 0.1);
        // The event plays the same sound, a fifth slower because of its parameter, and each voice has its own place.
        let depth = session.parameter(0).unwrap();
        session.set_parameter(0, 1.0);
        pass(&mut session, 0.1);
        session.play(0);
        pass(&mut session, 0.1);
        let both = heads(&session, 0, None);
        assert_eq!((both.len(), both[1]), (2, 8), "{both:?}");
        assert!(both[0] > 40, "{both:?}");
        session.set_parameter(0, depth);
        // The form of the event is told about the voices of the event only.
        assert_eq!(heads(&session, 0, Some(0)), [8]);
        assert!(heads(&session, 0, Some(1)).is_empty());
        // The voice that was started last goes to another place, and the other voice does not.
        assert!(session.seek(0, None, 0.2));
        pass(&mut session, 0.05);
        let moved = heads(&session, 0, None);
        assert!((20..=25).contains(&moved[1]), "{moved:?}");
        assert!((55..=65).contains(&moved[0]), "{moved:?}");
        // A place after the end does not end the voice.
        assert!(session.seek(0, None, 3.0));
        pass(&mut session, 0.1);
        assert_eq!(heads(&session, 0, Some(0)).len(), 1);
        // What has ended, or was stopped, is at no place, and is forgotten.
        pass(&mut session, 1.2);
        assert!(heads(&session, 0, None).is_empty());
        session.hear(0);
        session.play(1);
        pass(&mut session, 0.1);
        assert_eq!(heads(&session, 0, None).len(), 2);
        assert_eq!(session.open.as_ref().unwrap().voices.borrow().len(), 2);
        session.hush(0);
        pass(&mut session, 0.05);
        assert_eq!(heads(&session, 0, None).len(), 1);
        // The event that loops goes back to its start.
        pass(&mut session, 0.95);
        assert_eq!(heads(&session, 0, Some(1)), [10]);
        session.hear(7);
        assert!(!session.seek(7, None, 0.1));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn each_voice_of_an_event_is_in_the_sound_that_the_event_chose() {
        let folder = folder("chosen");
        let lasting = |frames: usize| {
            encode_wav(&Clip {
                samples: vec![0.1; frames],
                sample_rate: 8000,
                channels: 1,
            })
        };
        for (name, frames) in [("a", 8000), ("b", 12000), ("c", 12000)] {
            fs::write(folder.join(format!("{name}.wav")), lasting(frames)).unwrap();
        }
        let sounds =
            ["a", "b", "c"].map(|name| format!("Sound(name: {name:?}, file: \"{name}.wav\")"));
        let of = |event: &str| {
            let text = format!(
                "Bank(sounds: [{}], events: [Event(name: \"e\", {event})])",
                sounds.join(", ")
            );
            fs::write(folder.join("bank.ron"), text).unwrap();
            let mut session = session();
            session.open(&folder.join("bank.ron")).unwrap();
            for _ in 0..8 {
                session.play(0);
            }
            pass(&mut session, 0.1);
            [0, 1, 2].map(|sound| heads(&session, sound, Some(0)))
        };
        // Each voice is in one of the two sounds.
        let [a, b, c] = of(r#"sounds: ["a", "b"]"#);
        assert_eq!((a.len() + b.len(), c.len()), (8, 0));
        assert!(!a.is_empty() && !b.is_empty(), "{a:?} {b:?}");
        // This is also true for two sounds with the same length, in any order.
        let [a, b, c] = of(r#"sounds: ["c", "b"]"#);
        assert_eq!((a.len(), b.len() + c.len()), (0, 8));
        assert!(!b.is_empty() && !c.is_empty(), "{b:?} {c:?}");
        // The same happens when the repeated part ends at the same place in both sounds.
        let [a, b, _] = of(r#"sounds: ["a", "b"], looping: true, loop_end: 0.5"#);
        assert_eq!(a.len() + b.len(), 8);
        assert!(!a.is_empty() && !b.is_empty(), "{a:?} {b:?}");
        // An event that plays another sound of the bank is not taken for the first one.
        let [a, b, c] = of(r#"sounds: ["c"]"#);
        assert_eq!((a.len(), b.len(), c.len()), (0, 0, 8));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn only_a_few_sounds_are_read_at_the_same_time() {
        let mut shapes = Shapes::default();
        let files: Vec<Vec<u8>> = (1..=12)
            .map(|index| {
                encode_wav(&Clip {
                    samples: vec![0.1; 100 * index],
                    sample_rate: 8000,
                    channels: 1,
                })
            })
            .collect();
        let start = std::time::Instant::now();
        loop {
            let ready = files.iter().filter(|data| {
                let shaped = shapes.ask(crate::built::file_key(data), data);
                assert!(shapes.reading.len() <= MOST_READ_AT_ONCE);
                matches!(shaped, Shaped::Ready(_))
            });
            if ready.count() == files.len() {
                break;
            }
            assert!(start.elapsed().as_secs() < 20, "the sounds are never read");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(shapes.reading.is_empty());
    }

    #[test]
    fn what_is_recorded_goes_to_the_same_place() {
        let folder = folder("seek-recorded");
        let mut session = session();
        session.open(&folder.join("bank.ron")).unwrap();
        assert!(session.start_recording());
        session.hear(0);
        pass(&mut session, 0.1);
        assert!(session.seek(0, None, 0.7));
        pass(&mut session, 0.1);
        let twin = &session.recording.as_ref().unwrap().twin;
        let there = heads(twin, 0, None);
        assert!((70..=80).contains(&there[0]), "{there:?}");
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_plan_reaches_as_far_as_the_event_heard_the_furthest() {
        assert_eq!(described().reach, DEFAULT_REACH);
        assert_eq!(DEFAULT_REACH, 100.0);
        let model = |events: &str| {
            let description = format!(
                r#"Bank(
                    sounds: [Sound(name: "a", file: "a.wav"), Sound(name: "b", file: "b.ogg", streamed: true)],
                    events: [{events}],
                )"#
            );
            Model::of(&Bank::from_description(&description, |_| Ok(Vec::new())).unwrap())
        };
        let heard =
            |to: f32| format!("attenuation: Attenuation(min_distance: 1.0, max_distance: {to:?})");
        let both = model(&format!(
            r#"Event(name: "x", sounds: ["a"], {}), Event(name: "y", sounds: ["a"]), Event(name: "z", sounds: ["a"], {})"#,
            heard(60.0),
            heard(2000.0)
        ));
        assert_eq!(both.reach, 2000.0);
        assert_eq!(
            model(&format!(
                r#"Event(name: "x", sounds: ["a"], {})"#,
                heard(0.5)
            ))
            .reach,
            0.5
        );
        assert_eq!(model("").reach, DEFAULT_REACH);

        // Every event has a place, except the event that is decoded while it plays and that says nothing about distance.
        let events = model(&format!(
            r#"Event(name: "plain", sounds: ["a"]),
               Event(name: "music", sounds: ["b"]),
               Event(name: "radio", sounds: ["b"], {}),
               Event(name: "either", sounds: ["a", "b"])"#,
            heard(30.0)
        ))
        .events;
        let placed: Vec<bool> = events.iter().map(|event| event.placed).collect();
        assert_eq!(placed, [true, false, true, false]);

        // A value that is not a distance gives no reach.
        let mut bank = Bank::from_description(SPACE, |_| Ok(tone())).unwrap();
        for never in [0.0, -3.0, f32::NAN, f32::INFINITY] {
            bank.events[0].attenuation = Some(Attenuation {
                max_distance: never,
                ..Attenuation::default()
            });
            assert_eq!(Model::of(&bank).reach, DEFAULT_REACH, "{never}");
        }
    }

    #[test]
    fn what_is_placed_is_heard_from_where_the_source_is() {
        let (mut session, _) = in_space("place");
        assert_eq!(session.reach(), 40.0);
        assert_eq!(session.place(), Place::MIDDLE);
        assert_eq!(session.is_placed(0), Some(true));
        assert_eq!(session.is_placed(1), Some(true));
        assert_eq!(session.is_placed(2), None);

        // `near` is at the place of the listener: it is heard as it is, the same in both ears.
        session.play(0);
        let (left, right) = loudest(&mut session, 1);
        assert!(left > 0.3 && (left - right).abs() < 1e-3, "{left} {right}");
        let there = left;
        // To the right, the event is heard in the right ear, and to the left, it is heard in the left ear.
        session.set_place(Place::new(1.5, 0.0));
        let (left, right) = loudest(&mut session, 1);
        assert!(right > 4.0 * left && right > 0.3, "{left} {right}");
        session.set_place(Place::new(-1.5, 0.0));
        let (left, right) = loudest(&mut session, 1);
        assert!(left > 4.0 * right && left > 0.3, "{left} {right}");
        // Ahead, the event is heard in both ears, and behind also.
        let mut close = 0.0;
        for ahead in [1.5, -1.5] {
            session.set_place(Place::new(0.0, ahead));
            let (left, right) = loudest(&mut session, 1);
            assert!((left - right).abs() < 1e-3 && left > 0.3, "{left} {right}");
            close = left;
        }
        // The event is not louder at the place of the listener than one step ahead of the listener.
        assert!((there / close - 1.0).abs() < 0.02, "{there} {close}");
        // The event is at its loudest up to a distance of 2.
        // Within this distance of 2, the listener is inside the source.
        // The nearer the listener is to the middle of the source, the less the listener hears the event to one side.
        // At half of this distance, the event is in both ears, half-way to the side.
        session.set_place(Place::new(1.0, 0.0));
        let (left, right) = loudest(&mut session, 1);
        let half_way = (1.5 * std::f32::consts::FRAC_PI_4).tan();
        assert!((right / left - half_way).abs() < 0.05, "{left} {right}");
        session.set_place(Place::new(-1.0, 0.0));
        let (left, right) = loudest(&mut session, 1);
        assert!((left / right - half_way).abs() < 0.05, "{left} {right}");
        // And from a distance of 2 and further, the event is in one ear only.
        session.set_place(Place::new(2.5, 0.0));
        let (left, right) = loudest(&mut session, 1);
        assert!(right > 0.3 && left < 0.01 * right, "{left} {right}");
        // When the source is given its own size, the source is that large, whatever the distance up to which the event is at its loudest.
        // Here the size is 8 in each direction, so the event is half-way to the side at 4.
        // Before, the event was all to one side at 4.
        session.set_place(Place::new(4.0, 0.0));
        let (left, right) = loudest(&mut session, 1);
        assert!(left < 0.01 * right, "{left} {right}");
        let size = [
            Step::Field("events"),
            Step::Named("near"),
            Step::Field("attenuation"),
            Step::Field("size"),
        ];
        session.set(&size, "8.0").unwrap();
        let (left, sized) = loudest(&mut session, 1);
        assert!((sized / left - half_way).abs() < 0.05, "{left} {sized}");
        // Still, the event is as loud as it was: the same amount of sound comes out in total.
        let loudness = (left * left + sized * sized).sqrt();
        assert!((loudness / right - 1.0).abs() < 0.02, "{loudness} {right}");
        assert!(session.undo().unwrap());
        let (left, right) = loudest(&mut session, 1);
        assert!(left < 0.01 * right, "{left} {right}");
        // The further the source is, the quieter the event is, as the event says: at its loudest up to a distance of 2, and silent at 40.
        session.set_place(Place::new(0.0, 10.0));
        let at_10 = loudest(&mut session, 1).0;
        session.set_place(Place::new(0.0, 30.0));
        let at_30 = loudest(&mut session, 1).0;
        assert!(at_10 < 0.9 * close && at_30 < 0.7 * at_10 && at_30 > 0.0);
        session.set_place(Place::new(0.0, 40.0));
        assert_eq!(loudest(&mut session, 1), (0.0, 0.0));

        // The source goes no further than the plan reaches, and does not go to a value that is not a place.
        session.set_place(Place::new(0.0, -500.0));
        assert_eq!(session.place(), Place::new(0.0, -40.0));
        session.set_place(Place::new(3.0, 4.0));
        for never in [f32::NAN, f32::INFINITY] {
            session.set_place(Place::new(never, 1.0));
            session.set_place(Place::new(1.0, never));
        }
        assert_eq!(session.place(), Place::new(3.0, 4.0));

        // `far` says nothing about distance, so it fades evenly up to the edge of the plan.
        session.stop_all();
        session.set_place(Place::new(0.0, 10.0));
        session.play(1);
        let at_10 = loudest(&mut session, 1).0;
        session.set_place(Place::new(0.0, 30.0));
        let at_30 = loudest(&mut session, 1).0;
        assert!(at_10 > 0.2, "{at_10}");
        // At a quarter of the distance to the edge, the level is three quarters of the full level.
        // At three quarters of the distance, the level is one quarter of the full level.
        assert!((at_30 / at_10 - 1.0 / 3.0).abs() < 0.02, "{at_30} {at_10}");
    }

    #[test]
    fn what_is_not_placed_is_heard_as_it_comes_wherever_the_source_is() {
        let (mut session, _) = in_space("nowhere");
        session.set_placed(1, false);
        assert_eq!(session.is_placed(1), Some(false));
        assert_eq!(session.is_placed(0), Some(true));
        // An event that does not exist cannot be set.
        session.set_placed(2, false);

        session.set_place(Place::new(30.0, 0.0));
        session.play(1);
        let (left, right) = loudest(&mut session, 1);
        assert!(left > 0.3 && (left - right).abs() < 1e-3, "{left} {right}");
        // When the event is set to be placed again, what is playing stays as it is.
        // What is played from then on is at the place of the source.
        session.set_placed(1, true);
        let (left, right) = loudest(&mut session, 1);
        assert!((left - right).abs() < 1e-3, "{left} {right}");
        session.stop_all();
        session.play(1);
        let (left, right) = loudest(&mut session, 1);
        assert!(right > 4.0 * left && right > 0.05, "{left} {right}");
    }

    #[test]
    fn a_source_that_is_hidden_is_quieter_and_one_with_something_in_the_way_only_itself() {
        let (mut session, _) = in_space("hidden");
        session.set_place(Place::new(0.0, 1.0));
        session.play(0);
        let direct = loudest(&mut session, 1).0;
        let sent = loudest(&mut session, 2).0;
        assert!(direct > 0.3 && sent > 0.1, "{direct} {sent}");

        // Hidden: this changes the source itself and what the source sends to the room.
        session.set_occlusion(1.0);
        assert_eq!(session.occlusion(), 1.0);
        let hidden = (loudest(&mut session, 1).0, loudest(&mut session, 2).0);
        assert!(
            hidden.0 < 0.5 * direct && hidden.1 < 0.5 * sent,
            "{hidden:?}"
        );
        session.set_occlusion(0.0);
        let back = loudest(&mut session, 1).0;
        assert!((back / direct - 1.0).abs() < 0.02, "{back} {direct}");

        // Blocked: this changes the source itself, and does not change what the room makes from the source.
        session.set_obstruction(1.0);
        assert_eq!(session.obstruction(), 1.0);
        let behind = (loudest(&mut session, 1).0, loudest(&mut session, 2).0);
        assert!(behind.0 < 0.7 * direct, "{behind:?} {direct}");
        assert!((behind.1 / sent - 1.0).abs() < 0.02, "{behind:?} {sent}");

        // The amount is from 0 to 1, whatever value is given.
        for (given, is) in [(0.25, 0.25), (7.0, 1.0), (-1.0, 0.0), (f32::NAN, 0.0)] {
            session.set_occlusion(given);
            session.set_obstruction(given);
            assert_eq!((session.occlusion(), session.obstruction()), (is, is));
        }
    }

    fn at(session: &Session, right: f32, ahead: f32) -> bool {
        let place = session.place();
        (place.right - right).abs() < 1e-2 && (place.ahead - ahead).abs() < 1e-2
    }

    #[test]
    fn a_source_that_passes_by_moves_as_time_is_said_to_pass() {
        let (mut session, path) = in_space("passing");
        assert_eq!(session.reach(), 40.0);
        assert_eq!((session.passing(), session.pass()), (None, None));
        assert_eq!(session.shift(), 1.0);
        // When nothing moves the source, the source stays.
        session.set_place(Place::new(0.0, 24.0));
        pass(&mut session, 0.5);
        assert_eq!(session.place(), Place::new(0.0, 24.0));

        // The source passes: through its present place, across the area ahead of the listener, from one edge of the plan to the other edge.
        session.set_passing(Some(16.0));
        assert_eq!(session.passing(), Some(16.0));
        let (from, to) = session.pass().unwrap();
        assert!(
            (from.right + 32.0).abs() < 1e-3 && from.ahead == 24.0,
            "{from:?}"
        );
        assert!((to.right - 32.0).abs() < 1e-3 && to.ahead == 24.0, "{to:?}");
        assert_eq!(session.place(), Place::new(0.0, 24.0));
        // When the source is at the point of its line that is nearest to the listener, the sound is heard as it is.
        // When the source continues, it goes away, and the sound is heard lower.
        assert_eq!(session.shift(), 1.0);
        pass(&mut session, 0.5);
        assert!(at(&session, 8.0, 24.0), "{:?}", session.place());
        let lower = session.shift();
        assert!(lower < 0.99 && lower > 0.97, "{lower}");
        // After the source turns back at the end of its line, it comes nearer, and the sound is heard higher.
        pass(&mut session, 2.0);
        assert!(at(&session, 24.0, 24.0), "{:?}", session.place());
        let higher = session.shift();
        assert!(higher > 1.02 && higher < 1.05, "{higher}");
        // A long time passes only one quarter of a second at a time.
        session.advance(10.0);
        assert!(at(&session, 20.0, 24.0), "{:?}", session.place());

        // A different speed gives the same line at a different speed.
        // A speed of zero or less counts as a speed of zero, and there is a highest speed.
        session.set_passing(Some(32.0));
        assert!(at(&session, 20.0, 24.0), "{:?}", session.place());
        pass(&mut session, 0.5);
        assert!(at(&session, 4.0, 24.0), "{:?}", session.place());
        for (given, taken) in [
            (0.0, 0.0),
            (-5.0, 0.0),
            (f32::NAN, 0.0),
            (5000.0, FASTEST_PASS),
            (f32::INFINITY, FASTEST_PASS),
        ] {
            session.set_passing(Some(given));
            assert_eq!(session.passing(), Some(taken), "{given}");
        }
        session.set_passing(Some(0.0));
        pass(&mut session, 0.5);
        assert!(at(&session, 4.0, 24.0), "{:?}", session.place());
        assert_eq!(session.shift(), 1.0);

        // When the source is put at another place, it passes through that place from then on.
        // Here the place is to the right of the listener, so the source passes from ahead of the listener to behind the listener.
        session.set_passing(Some(16.0));
        session.set_place(Place::new(24.0, 0.0));
        assert_eq!(session.place(), Place::new(24.0, 0.0));
        let (from, to) = session.pass().unwrap();
        assert!(
            from.right == 24.0 && (from.ahead - 32.0).abs() < 1e-3,
            "{from:?}"
        );
        assert!(to.right == 24.0 && (to.ahead + 32.0).abs() < 1e-3, "{to:?}");
        pass(&mut session, 1.0);
        assert!(at(&session, 24.0, -16.0), "{:?}", session.place());
        // By then the source is behind the listener and goes further away, so the sound is heard lower.
        let lower = session.shift();
        assert!(lower < 0.99 && lower > 0.96, "{lower}");
        session.set_place(Place::new(f32::NAN, 0.0));
        assert!(at(&session, 24.0, -16.0), "{:?}", session.place());

        // When the description is read again and the plan reaches less far, the line of the pass is brought in with the source.
        // The line is brought to the edge, where the source has no room to move.
        fs::write(&path, SPACE.replace("40.0", "20.0")).unwrap();
        session.reload().unwrap();
        assert_eq!(session.reach(), 20.0);
        assert_eq!(session.passing(), Some(16.0));
        let edge = Place::new(20.0, 0.0);
        assert_eq!(session.pass(), Some((edge, edge)));
        assert_eq!(session.place(), edge);
        pass(&mut session, 0.5);
        assert_eq!(session.place(), edge);
        assert_eq!(session.shift(), 1.0);

        // When the source is told to stay, it stays at the place that it has reached.
        session.set_place(Place::new(0.0, 12.0));
        pass(&mut session, 0.5);
        assert!(at(&session, 8.0, 12.0), "{:?}", session.place());
        assert!(session.shift() < 1.0);
        session.set_passing(None);
        assert_eq!((session.passing(), session.pass()), (None, None));
        assert_eq!(session.shift(), 1.0);
        pass(&mut session, 0.5);
        assert!(at(&session, 8.0, 12.0), "{:?}", session.place());
    }

    /// Returns how many times in each second the sound that the session makes during the next `seconds` goes from below zero to above zero.
    /// For a tone, this number tells how high the tone is heard.
    fn pitch(session: &mut Session, seconds: f32) -> f32 {
        let (mut before, mut rises) = (0.0, 0);
        for _ in 0..(seconds * 100.0).round() as usize {
            session.advance(0.01);
            for frame in session.silent.as_ref().unwrap().chunks_exact(2) {
                let now = frame[0] + frame[1];
                rises += usize::from(before < 0.0 && now >= 0.0);
                if now != 0.0 {
                    before = now;
                }
            }
        }
        rises as f32 / seconds
    }

    #[test]
    fn what_passes_by_is_heard_higher_as_it_comes_and_lower_as_it_goes() {
        // On a plan that reaches four hundred.
        let path = folder("doppler").join("space.ron");
        fs::write(&path, SPACE.replace("40.0", "400.0")).unwrap();
        let mut session = session();
        session.open(&path).unwrap();
        assert_eq!(session.reach(), 400.0);
        // The tone as it is: about sixty-four times in each second.
        let tone = 0.05 * 8000.0 / std::f32::consts::TAU;
        session.play(1);
        pass(&mut session, 0.2);
        let still = pitch(&mut session, 2.0);
        assert!((still - tone).abs() < 1.0, "{still} {tone}");

        // The source passes through the listener at a speed of fifty for each second, and the speed of sound is three hundred and forty-three.
        // The source goes away for eight seconds, then comes back for eight seconds.
        session.set_passing(Some(50.0));
        pass(&mut session, 0.3);
        let going = pitch(&mut session, 2.0);
        assert!(session.shift() < 1.0);
        pass(&mut session, 7.7);
        assert!(session.shift() > 1.0);
        let coming = pitch(&mut session, 2.0);
        let (lower, higher) = (tone / (1.0 + 50.0 / 343.0), tone / (1.0 - 50.0 / 343.0));
        assert!((going - lower).abs() < 1.0, "{going} {lower}");
        assert!((coming - higher).abs() < 1.0, "{coming} {higher}");

        // With a speed of sound that is half of that, the same source is heard still higher: the source is still coming for six more seconds.
        assert_eq!(session.speed_of_sound(), 343.0);
        let shift = session.shift();
        session.set_speed_of_sound(171.5);
        assert_eq!(session.speed_of_sound(), 171.5);
        assert!(session.shift() > 1.2 * shift, "{shift} {}", session.shift());
        pass(&mut session, 0.3);
        let in_slow_air = pitch(&mut session, 2.0);
        let still_higher = tone / (1.0 - 50.0 / 171.5);
        assert!(
            (in_slow_air - still_higher).abs() < 1.0,
            "{in_slow_air} {still_higher}"
        );
        // A speed that is too low or too high is brought to the nearest speed that the studio gives, and a value that is not a number changes nothing.
        session.set_speed_of_sound(0.0);
        assert_eq!(session.speed_of_sound(), SLOWEST_SOUND);
        session.set_speed_of_sound(f32::INFINITY);
        assert_eq!(session.speed_of_sound(), FASTEST_SOUND);
        session.set_speed_of_sound(f32::NAN);
        assert_eq!(session.speed_of_sound(), FASTEST_SOUND);
        // The speed of sound stays when the description is read again, and when another description is opened.
        session.set_speed_of_sound(686.0);
        session.reload().unwrap();
        let other = path.with_file_name("other.ron");
        fs::write(&other, SPACE.replace("40.0", "400.0")).unwrap();
        session.open(&other).unwrap();
        assert_eq!(session.speed_of_sound(), 686.0);
        // The source starts again from the listener, and it goes away.
        session.set_passing(Some(50.0));
        session.set_place(Place::MIDDLE);
        session.play(1);
        pass(&mut session, 0.3);
        let in_fast_air = pitch(&mut session, 2.0);
        let less_low = tone / (1.0 + 50.0 / 686.0);
        assert!(
            (in_fast_air - less_low).abs() < 1.0,
            "{in_fast_air} {less_low}"
        );
        session.set_speed_of_sound(343.0);

        // An event that is played from no place is heard as it is, whatever the source does.
        // Everything is also heard as it is when the source stays.
        session.stop_all();
        pass(&mut session, 0.1);
        session.set_placed(1, false);
        session.play(1);
        pass(&mut session, 0.2);
        let nowhere = pitch(&mut session, 2.0);
        assert!((nowhere - tone).abs() < 1.0, "{nowhere} {tone}");
        session.stop_all();
        pass(&mut session, 0.1);
        session.set_placed(1, true);
        session.set_passing(None);
        session.play(1);
        pass(&mut session, 0.2);
        let stayed = pitch(&mut session, 2.0);
        assert!((stayed - tone).abs() < 1.0, "{stayed} {tone}");
    }

    #[test]
    fn the_plan_is_shown_from_nearer_and_the_source_stays_where_it_is() {
        let (mut session, path) = in_space("shown");
        // The plan is shown in full at first: up to 40, as far as `near` is heard.
        assert_eq!((session.reach(), session.shown()), (40.0, 40.0));
        assert!(session.can_look(true) && !session.can_look(false));
        session.look(false);
        assert_eq!(session.shown(), 40.0);

        // The source is at 30, and `near` is heard from there.
        session.set_place(Place::new(0.0, 30.0));
        session.play(0);
        let before = loudest(&mut session, 1).0;
        assert!(before > 0.0);
        // The plan is shown from nearer, step by step: the source stays where it is, and it is heard as before.
        session.look(true);
        assert_eq!(session.shown(), 20.0);
        session.look(true);
        assert_eq!(session.shown(), 10.0);
        assert!(session.can_look(true) && session.can_look(false));
        assert_eq!(session.place(), Place::new(0.0, 30.0));
        let after = loudest(&mut session, 1).0;
        assert!((after / before - 1.0).abs() < 1e-3, "{before} {after}");
        // The source can still be put anywhere on the plan, and no further.
        session.set_place(Place::new(35.0, 0.0));
        assert_eq!(session.place(), Place::new(35.0, 0.0));
        session.set_place(Place::new(90.0, 0.0));
        assert_eq!(session.place(), Place::new(40.0, 0.0));

        // A source that passes by goes from one edge of what the plan shows to the other edge.
        session.set_place(Place::new(0.0, 6.0));
        session.set_passing(Some(16.0));
        let (from, to) = session.pass().unwrap();
        assert!(
            (from.right + 8.0).abs() < 1e-3 && from.ahead == 6.0,
            "{from:?}"
        );
        assert!((to.right - 8.0).abs() < 1e-3 && to.ahead == 6.0, "{to:?}");
        // After one second the source has reached the edge and has come back to the middle of its line.
        pass(&mut session, 1.0);
        assert!(at(&session, 0.0, 6.0), "{:?}", session.place());
        assert!(session.shift() != 1.0);
        // When the plan shows more, the line is longer, and the source continues from where it is.
        session.look(false);
        assert_eq!(session.shown(), 20.0);
        assert!(at(&session, 0.0, 6.0), "{:?}", session.place());
        let (from, _) = session.pass().unwrap();
        assert!((from.right + 364f32.sqrt()).abs() < 1e-3, "{from:?}");
        // When the plan shows less again, the source is brought to the end of its shorter line.
        // The source stays there when the description is read again.
        pass(&mut session, 0.75);
        assert!(at(&session, -12.0, 6.0), "{:?}", session.place());
        session.look(true);
        assert!(at(&session, -8.0, 6.0), "{:?}", session.place());
        fs::write(&path, SPACE.replace("0.5", "0.25")).unwrap();
        session.reload().unwrap();
        assert_eq!(session.shown(), 10.0);
        assert!(at(&session, -8.0, 6.0), "{:?}", session.place());
        session.set_place(Place::new(0.0, 6.0));
        // When the plan shows less than the place of the line, the source has no room to move, and it stays.
        session.set_shown(Some(5.0));
        assert_eq!(session.shown(), 5.0);
        let stays = Place::new(0.0, 6.0);
        assert_eq!(session.pass(), Some((stays, stays)));
        assert_eq!(session.place(), stays);
        pass(&mut session, 0.5);
        assert_eq!(session.place(), stays);
        assert_eq!(session.shift(), 1.0);
        session.set_passing(None);

        // A distance that is not a distance changes nothing.
        for never in [f32::NAN, 0.0, -3.0] {
            session.set_shown(Some(never));
            assert_eq!(session.shown(), 5.0);
        }
        // The plan is not shown from nearer than one thousandth of what it reaches.
        let least = 40.0_f32 * 0.001;
        session.set_shown(Some(0.001));
        assert_eq!(session.shown(), least);
        assert!(!session.can_look(true));
        session.look(true);
        assert_eq!(session.shown(), least);
        // A distance that the plan does not reach shows the plan in full, as no distance does.
        session.set_shown(Some(500.0));
        assert_eq!(session.shown(), 40.0);
        session.set_shown(Some(5.0));
        session.set_shown(None);
        assert_eq!(session.shown(), 40.0);

        // The same description, read again, is shown as before.
        session.set_shown(Some(10.0));
        fs::write(&path, SPACE.replace("0.5", "0.25")).unwrap();
        session.reload().unwrap();
        assert_eq!(session.shown(), 10.0);
        // When its plan reaches less far than what was shown, the plan is shown in full, and it stays so.
        fs::write(&path, SPACE.replace("40.0", "8.0")).unwrap();
        session.reload().unwrap();
        assert_eq!((session.reach(), session.shown()), (8.0, 8.0));
        fs::write(&path, SPACE).unwrap();
        session.reload().unwrap();
        assert_eq!(session.shown(), 40.0);
        // A different description is shown in full.
        session.set_shown(Some(10.0));
        let other = path.with_file_name("other.ron");
        fs::write(&other, SPACE).unwrap();
        session.open(&other).unwrap();
        assert_eq!(session.shown(), 40.0);
    }

    #[test]
    fn the_listener_moves_and_turns_and_hears_the_source_from_where_it_is() {
        let (mut session, path) = in_space("listener");
        let close = |a: Place, b: Place| {
            (a.right - b.right).abs() < 1e-3 && (a.ahead - b.ahead).abs() < 1e-3
        };
        assert_eq!((session.listener(), session.facing()), (Place::MIDDLE, 0.0));
        // The source is on the right of the plan, and `near` is heard on the right only.
        session.set_place(Place::new(10.0, 0.0));
        session.play(0);
        let (left, right) = loudest(&mut session, 1);
        assert!(right > 0.05 && left < 0.01 * right, "{left} {right}");
        assert_eq!(session.seen(), Place::new(10.0, 0.0));
        let at_10 = right;

        // The listener turns to face the bottom of the plan: the source is on its left, and it is as loud as before.
        session.set_facing(180.0);
        assert_eq!(session.facing(), 180.0);
        let (left, right) = loudest(&mut session, 1);
        assert!(right < 0.01 * left, "{left} {right}");
        assert!((left / at_10 - 1.0).abs() < 0.02, "{left} {at_10}");
        assert!(
            close(session.seen(), Place::new(-10.0, 0.0)),
            "{:?}",
            session.seen()
        );
        // The listener turns to look at the source: the source is heard as much in one ear as in the other ear.
        session.set_facing(90.0);
        let (left, right) = loudest(&mut session, 1);
        assert!(
            left > 0.05 && (left / right - 1.0).abs() < 0.02,
            "{left} {right}"
        );
        assert!(
            close(session.seen(), Place::new(0.0, 10.0)),
            "{:?}",
            session.seen()
        );
        // The source has not moved on the plan.
        assert_eq!(session.place(), Place::new(10.0, 0.0));
        // A listener that faces the right of the plan has the top of the plan on its left.
        session.set_place(Place::new(0.0, 10.0));
        let (left, right) = loudest(&mut session, 1);
        assert!(left > 0.05 && right < 0.01 * left, "{left} {right}");
        session.set_place(Place::new(10.0, 0.0));
        // A direction outside of the range is the same direction inside of it, and a value that is not a number changes nothing.
        session.set_facing(270.0);
        assert_eq!(session.facing(), -90.0);
        for never in [f32::NAN, f32::INFINITY] {
            session.set_facing(never);
            assert_eq!(session.facing(), -90.0);
        }
        session.set_facing(0.0);

        // The listener goes away from the source: the source is quieter, as much as when the source itself is put that far from a listener in the middle.
        session.set_listener(Place::new(-20.0, 0.0));
        assert_eq!(session.listener(), Place::new(-20.0, 0.0));
        assert_eq!(session.seen(), Place::new(30.0, 0.0));
        let moved = loudest(&mut session, 1).1;
        assert!(moved > 0.0 && moved < 0.7 * at_10, "{moved} {at_10}");
        session.set_listener(Place::MIDDLE);
        session.set_place(Place::new(30.0, 0.0));
        let put = loudest(&mut session, 1).1;
        assert!((moved / put - 1.0).abs() < 0.02, "{moved} {put}");
        // The listener goes past the source: the source is now on its left.
        session.set_place(Place::new(10.0, 0.0));
        session.set_listener(Place::new(20.0, 0.0));
        let (left, right) = loudest(&mut session, 1);
        assert!(left > 0.05 && right < 0.01 * left, "{left} {right}");
        assert_eq!(session.seen(), Place::new(-10.0, 0.0));
        // The listener goes no further than the plan reaches, and does not go to a value that is not a place.
        session.set_listener(Place::new(0.0, 500.0));
        assert_eq!(session.listener(), Place::new(0.0, 40.0));
        for never in [f32::NAN, f32::INFINITY] {
            session.set_listener(Place::new(never, 1.0));
            session.set_listener(Place::new(1.0, never));
        }
        assert_eq!(session.listener(), Place::new(0.0, 40.0));

        // A source that passes by goes at a right angle to the line from the listener to the source.
        // Here the listener is on the left of the plan and the source is above the listener, so the source goes to the right.
        session.set_listener(Place::new(-20.0, 0.0));
        session.set_passing(Some(16.0));
        session.set_place(Place::new(-20.0, 12.0));
        let (from, to) = session.pass().unwrap();
        let half = (1600f32 - 144.0).sqrt();
        assert!(
            close(from, Place::new(-half, 12.0)) && close(to, Place::new(half, 12.0)),
            "{from:?} {to:?}"
        );
        assert_eq!(session.shift(), 1.0);
        // After half a second, the source goes away from the listener, so it is heard lower.
        // (It comes nearer to the middle of the plan, where the listener is not.)
        pass(&mut session, 0.5);
        assert!(at(&session, -12.0, 12.0), "{:?}", session.place());
        assert!(session.shift() < 0.99, "{}", session.shift());
        // The line stays where it is when the listener moves, and the source is then heard from the new place of the listener.
        session.set_listener(Place::new(20.0, 0.0));
        assert_eq!(session.pass().unwrap().0.ahead, 12.0);
        assert!(session.shift() > 1.01, "{}", session.shift());
        // A source that is told to pass by when the listener is not in the middle also passes this listener.
        session.set_passing(None);
        session.set_place(Place::new(0.0, 0.0));
        session.set_passing(Some(16.0));
        let (from, to) = session.pass().unwrap();
        assert!(
            close(from, Place::new(0.0, -40.0)) && close(to, Place::new(0.0, 40.0)),
            "{from:?} {to:?}"
        );
        session.set_passing(None);

        // When the description is read again, the listener is where it was, and it faces as before.
        session.set_facing(45.0);
        session.set_listener(Place::new(30.0, 0.0));
        session.set_place(Place::new(10.0, 0.0));
        fs::write(&path, SPACE.replace("0.5", "0.25")).unwrap();
        session.reload().unwrap();
        assert_eq!(
            (session.listener(), session.facing()),
            (Place::new(30.0, 0.0), 45.0)
        );
        // When the plan reaches less far, the listener is brought in, and the engine hears from that place.
        // `near` is now silent at a distance of 20, which is where the listener was from the source.
        session.set_facing(0.0);
        fs::write(&path, SPACE.replace("40.0", "20.0")).unwrap();
        session.reload().unwrap();
        assert_eq!(session.listener(), Place::new(20.0, 0.0));
        let brought = loudest(&mut session, 1).0;
        session.set_listener(Place::new(20.0, 0.0));
        let put = loudest(&mut session, 1).0;
        assert!(
            put > 0.05 && (brought / put - 1.0).abs() < 0.02,
            "{brought} {put}"
        );
        // Another description is heard from the same place.
        let other = path.with_file_name("other.ron");
        fs::write(&other, SPACE).unwrap();
        session.open(&other).unwrap();
        assert_eq!(session.listener(), Place::new(20.0, 0.0));
    }

    #[test]
    fn several_sources_each_have_a_place_and_an_event_is_played_from_one_of_them() {
        let (mut session, path) = in_space("sources");
        let places = |session: &Session| -> Vec<Place> {
            session.sources().iter().map(|(place, _)| *place).collect()
        };
        let voices = |session: &mut Session| {
            pass(session, 0.3);
            session.levels().buses[1].voices
        };
        // A session starts with one source, which every event that has a place is played from.
        assert_eq!(session.sources(), [(Place::MIDDLE, None)]);
        assert_eq!(session.chosen(), 0);
        assert_eq!(session.source_of(0), Some(Some(0)));
        assert_eq!(session.source_of(1), Some(Some(0)));
        assert_eq!(session.source_of(2), None);
        // The plan always keeps one source.
        assert!(!session.remove_source());
        assert_eq!(session.sources().len(), 1);

        // The first source goes to the right.
        // A second source is added: it is at the place of the listener, and it is the chosen source.
        session.set_place(Place::new(10.0, 0.0));
        session.set_listener(Place::new(0.0, -5.0));
        assert!(session.add_source());
        assert_eq!(session.chosen(), 1);
        assert_eq!(
            places(&session),
            [Place::new(10.0, 0.0), Place::new(0.0, -5.0)]
        );
        session.set_listener(Place::MIDDLE);
        // The chosen source goes to the left, and the first source stays where it is.
        session.set_place(Place::new(-10.0, 0.0));
        assert_eq!(session.place(), Place::new(-10.0, 0.0));
        assert_eq!(
            places(&session),
            [Place::new(10.0, 0.0), Place::new(-10.0, 0.0)]
        );

        // `near` is played from the first source: it is heard on the right only.
        session.play(0);
        let (left, right) = loudest(&mut session, 1);
        assert!(right > 0.05 && left < 0.01 * right, "{left} {right}");
        // The same event is then played from the second source too: the two instances are heard, one on each side.
        session.set_source_of(0, Some(1));
        assert_eq!(session.source_of(0), Some(Some(1)));
        session.play(0);
        let (left, right) = loudest(&mut session, 1);
        assert!(
            left > 0.05 && (left / right - 1.0).abs() < 0.05,
            "{left} {right}"
        );
        assert_eq!(voices(&mut session), 2);
        // A source that is not there changes nothing.
        session.set_source_of(0, Some(2));
        assert_eq!(session.source_of(0), Some(Some(1)));
        session.choose(2);
        assert_eq!(session.chosen(), 1);

        // What is between a source and the listener is said for each source.
        // Something is in the way of the second source, so the left is quieter.
        // Then the second source is hidden, so the left is quieter, and the right is as before.
        session.set_obstruction(1.0);
        let (blocked, clear) = loudest(&mut session, 1);
        assert!(blocked < 0.8 * clear, "{blocked} {clear}");
        session.set_obstruction(0.0);
        session.set_occlusion(1.0);
        let (hidden, clear) = loudest(&mut session, 1);
        assert!(hidden < 0.8 * clear, "{hidden} {clear}");
        assert!((clear / right - 1.0).abs() < 0.05, "{clear} {right}");
        session.choose(0);
        assert_eq!((session.occlusion(), session.obstruction()), (0.0, 0.0));
        session.choose(7);
        assert_eq!(session.chosen(), 0);
        session.set_obstruction(0.5);
        session.choose(1);
        assert_eq!((session.occlusion(), session.obstruction()), (1.0, 0.0));
        session.set_occlusion(0.0);
        session.choose(0);
        assert_eq!(session.obstruction(), 0.5);
        session.set_obstruction(0.0);

        // An event that is told to have a place is played from the chosen source.
        session.set_placed(1, false);
        assert_eq!(session.source_of(1), Some(None));
        assert_eq!(session.is_placed(1), Some(false));
        session.choose(1);
        session.set_placed(1, true);
        assert_eq!(session.source_of(1), Some(Some(1)));
        assert_eq!(session.is_placed(1), Some(true));

        // An event goes from one source to the next source, then to no place, then to the first source again.
        session.next_source_of(1);
        assert_eq!(session.source_of(1), Some(None));
        session.next_source_of(1);
        assert_eq!(session.source_of(1), Some(Some(0)));
        session.next_source_of(1);
        assert_eq!(session.source_of(1), Some(Some(1)));
        session.next_source_of(7);

        // Each source passes by itself, or stays.
        // The second source is on the left of the listener, so it goes toward the top of the plan.
        session.set_passing(Some(10.0));
        pass(&mut session, 0.5);
        assert!(at(&session, -10.0, 5.0), "{:?}", session.place());
        let sources = session.sources();
        assert_eq!(sources[0], (Place::new(10.0, 0.0), None));
        assert!(sources[1].1.is_some());
        assert_eq!(session.passing(), Some(10.0));
        session.choose(0);
        assert_eq!((session.passing(), session.pass()), (None, None));
        assert_eq!(session.place(), Place::new(10.0, 0.0));
        session.choose(1);
        session.set_passing(None);
        session.set_place(Place::new(-10.0, 0.0));

        // When the description is read again, the sources are where they were, and each event has the source that it had.
        fs::write(&path, SPACE.replace("0.5", "0.25")).unwrap();
        session.reload().unwrap();
        assert_eq!(
            places(&session),
            [Place::new(10.0, 0.0), Place::new(-10.0, 0.0)]
        );
        assert_eq!(session.chosen(), 1);
        assert_eq!(session.source_of(0), Some(Some(1)));
        // When the plan reaches less far, every source is brought in, and the engine has every source at its new place.
        // `near` is played from the first source again: it is then silent at 8, and the first source is brought from 10 to 8.
        session.stop_all();
        pass(&mut session, 0.1);
        session.set_source_of(0, Some(0));
        fs::write(&path, SPACE.replace("40.0", "8.0")).unwrap();
        session.reload().unwrap();
        assert_eq!(
            places(&session),
            [Place::new(8.0, 0.0), Place::new(-8.0, 0.0)]
        );
        session.set_listener(Place::new(4.0, 0.0));
        session.play(0);
        let brought = loudest(&mut session, 1).1;
        session.choose(0);
        session.set_place(Place::new(8.0, 0.0));
        let put = loudest(&mut session, 1).1;
        assert!(
            put > 0.05 && (brought / put - 1.0).abs() < 0.02,
            "{brought} {put}"
        );
        session.set_listener(Place::MIDDLE);
        fs::write(&path, SPACE).unwrap();
        session.reload().unwrap();

        // A third source is added: `near` is played from the second source, and `far` is played from the third source.
        session.stop_all();
        pass(&mut session, 0.1);
        assert!(session.add_source());
        assert_eq!((session.chosen(), session.sources().len()), (2, 3));
        session.set_place(Place::new(0.0, 5.0));
        session.set_source_of(0, Some(1));
        session.set_source_of(1, Some(2));
        session.play(0);
        session.play(1);
        assert_eq!(voices(&mut session), 2);
        // The second source is removed: what plays from it stops, and what plays from the other sources continues.
        session.choose(1);
        assert!(session.remove_source());
        assert_eq!(voices(&mut session), 1);
        assert_eq!(
            places(&session),
            [Place::new(8.0, 0.0), Place::new(0.0, 5.0)]
        );
        // Its event is played from the first source from then on, and the event of the third source follows its source, which is now the second source.
        assert_eq!(session.source_of(0), Some(Some(0)));
        assert_eq!(session.source_of(1), Some(Some(1)));
        // The source that took its number is chosen.
        assert_eq!(session.chosen(), 1);
        assert_eq!(session.place(), Place::new(0.0, 5.0));
        // When the last source is removed, the source before it is chosen.
        assert!(session.remove_source());
        assert_eq!((session.chosen(), session.sources().len()), (0, 1));
        assert_eq!(session.source_of(1), Some(Some(0)));
        assert_eq!(voices(&mut session), 0);

        // The plan has a limit to the number of its sources.
        while session.add_source() {}
        assert_eq!(session.sources().len(), MOST_SOURCES);
        assert_eq!(session.chosen(), MOST_SOURCES - 1);
        // A different description keeps the sources, and every event that has a place is played from the first source.
        session.set_source_of(0, Some(3));
        let other = path.with_file_name("other.ron");
        fs::write(&other, SPACE).unwrap();
        session.open(&other).unwrap();
        assert_eq!(session.sources().len(), MOST_SOURCES);
        assert_eq!(session.source_of(0), Some(Some(0)));
    }

    /// Lets `seconds` pass for a session that makes no sound, and adds what it plays in that time to `heard`.
    fn listen(session: &mut Session, seconds: f32, heard: &mut Vec<f32>) {
        for _ in 0..(seconds * 100.0).round() as usize {
            session.advance(0.01);
            heard.extend(session.silent.as_ref().unwrap());
        }
    }

    /// Checks that `take` holds the sound `heard`, as the 16-bit file that `arioso` writes for this sound holds it.
    fn same_sound(take: &Take, heard: Vec<f32>) {
        assert_eq!(take.frames(), heard.len() / 2);
        let mut written = Vec::new();
        take.write_to(&mut written).unwrap();
        let played = encode_wav(&Clip {
            samples: heard,
            sample_rate: SILENT_RATE,
            channels: 2,
        });
        let first = written
            .iter()
            .zip(&played)
            .position(|(one, other)| one != other);
        let frame = first.map(|byte| byte.saturating_sub(44) / 4);
        assert!(
            written == played,
            "the take is not what was played: they differ from frame {frame:?} of {}",
            take.frames()
        );
    }

    #[test]
    fn what_is_recorded_is_what_the_session_plays() {
        let folder = folder("recorded");
        let path = folder.join("bank.ron");
        let mut session = session();
        // A session with no description records nothing, and a session that does not record has no take to give.
        assert!(!session.start_recording());
        session.open(&path).unwrap();
        assert!(session.stop_recording().is_none());
        assert_eq!(session.recorded(), None);
        assert!(!session.recording_is_full());
        // (An engine takes a short time to come to rest after a description is loaded, and a recording starts at rest.)
        pass(&mut session, 0.5);
        assert!(session.start_recording());
        assert!(!session.start_recording());
        assert_eq!(session.recorded(), Some(0.0));

        // From here, the test keeps what the session plays, and the session is told one thing after another.
        let mut heard = Vec::new();
        let heard = &mut heard;
        session.play(0);
        listen(&mut session, 0.1, heard);
        assert_eq!(session.recorded(), Some(0.1));
        session.set_place(Place::new(30.0, 10.0));
        listen(&mut session, 0.1, heard);
        session.set_parameter(0, 1.5);
        listen(&mut session, 0.1, heard);
        session.play(1);
        listen(&mut session, 0.2, heard);
        session.play(0);
        session.set_passing(Some(40.0));
        listen(&mut session, 0.3, heard);
        session.set_listener(Place::new(-10.0, 5.0));
        session.set_facing(70.0);
        listen(&mut session, 0.1, heard);
        session.set_occlusion(0.6);
        session.set_obstruction(0.3);
        listen(&mut session, 0.1, heard);
        session.set_speed_of_sound(100.0);
        listen(&mut session, 0.1, heard);
        session.set_shown(Some(20.0));
        listen(&mut session, 0.1, heard);
        // A second source, with an event that is played from it.
        assert!(session.add_source());
        session.set_place(Place::new(-5.0, -5.0));
        session.set_source_of(0, Some(1));
        session.play(0);
        listen(&mut session, 0.1, heard);
        session.choose(0);
        session.set_passing(None);
        listen(&mut session, 0.05, heard);
        // The buses: one is muted, one is heard alone, and one waits.
        session.set_bus_muted(2, true);
        listen(&mut session, 0.1, heard);
        session.set_bus_muted(2, false);
        session.set_bus_solo(3, true);
        listen(&mut session, 0.1, heard);
        session.set_bus_solo(3, false);
        session.set_bus_paused(1, true);
        listen(&mut session, 0.1, heard);
        session.set_bus_paused(1, false);
        listen(&mut session, 0.1, heard);
        // A sound alone, and an event that is stopped.
        session.hear(0);
        listen(&mut session, 0.1, heard);
        session.hush(0);
        listen(&mut session, 0.05, heard);
        session.stop(1);
        listen(&mut session, 0.1, heard);
        // The description is saved in another folder, and then it changes: the room is shorter.
        // What was set stays as it is in what is recorded too: the parameter, the places and the sources.
        fs::create_dir_all(folder.join("copy")).unwrap();
        let other = folder.join("copy/bank.ron");
        assert!(session.save_as(&other).unwrap());
        let shorter = session.text().unwrap().replace("decay: 2.5", "decay: 1.0");
        fs::write(&other, shorter).unwrap();
        session.reload().unwrap();
        assert_eq!(session.parameter(0), Some(1.5));
        listen(&mut session, 0.2, heard);
        session.play(0);
        session.play(1);
        listen(&mut session, 0.1, heard);
        // A description that does not load changes nothing.
        fs::write(&other, "Bank(").unwrap();
        assert!(session.reload().is_err());
        listen(&mut session, 0.1, heard);
        assert!(session.remove_source());
        listen(&mut session, 0.1, heard);
        session.stop_all();
        listen(&mut session, 0.2, heard);

        // What was recorded is what the session played, sample for sample.
        let take = session.stop_recording().unwrap();
        assert_eq!(session.recorded(), None);
        assert!(session.stop_recording().is_none());
        assert_eq!(take.rate(), SILENT_RATE);
        assert!(take.loudest() > 0.05, "{}", take.loudest());
        assert!((take.seconds() - 2.7).abs() < 0.01, "{}", take.seconds());
        same_sound(&take, std::mem::take(heard));
        // The file that is offered for a take is beside the description, and it is not a file that is there.
        assert_eq!(
            session.take_file_to_offer(),
            Some(folder.join("copy/bank.wav"))
        );
        take.write(&folder.join("copy/bank.wav")).unwrap();
        assert_eq!(
            session.take_file_to_offer(),
            Some(folder.join("copy/bank-2.wav"))
        );
        take.write(&folder.join("copy/bank-2.wav")).unwrap();
        assert_eq!(
            session.take_file_to_offer(),
            Some(folder.join("copy/bank-3.wav"))
        );
        assert_eq!(Session::silent().take_file_to_offer(), None);
        // After that, the session plays as before, and nothing more is recorded.
        session.play(0);
        pass(&mut session, 0.1);
        assert_eq!(session.recorded(), None);
    }

    #[test]
    fn a_recording_starts_as_the_session_is() {
        let folder = folder("recorded-from");
        let path = folder.join("bank.ron");
        let mut session = session();
        session.open(&path).unwrap();
        // The session is changed in every way that a recording must know, and time passes with nothing playing.
        session.set_parameter(0, 3.0);
        session.set_speed_of_sound(120.0);
        session.set_listener(Place::new(8.0, -4.0));
        session.set_facing(-50.0);
        session.set_place(Place::new(20.0, 15.0));
        session.set_occlusion(0.4);
        assert!(session.add_source());
        session.set_place(Place::new(-25.0, 5.0));
        session.set_obstruction(0.7);
        session.set_passing(Some(30.0));
        // (The plan shows so little that the source that moves comes to the end of its line, and turns back, while the session records.)
        session.set_shown(Some(30.0));
        session.set_source_of(0, Some(1));
        session.set_placed(1, true);
        session.set_bus_muted(3, true);
        session.set_bus_solo(1, true);
        pass(&mut session, 0.4);
        let moved = session.place();
        assert!(moved != Place::new(-25.0, 5.0));
        // The first source is the chosen source when the recording starts.
        session.choose(0);

        // The recording starts, and both events are played: the take is what the session plays.
        assert!(session.start_recording());
        let mut heard = Vec::new();
        session.set_occlusion(0.9);
        session.play(0);
        session.play(1);
        listen(&mut session, 0.4, &mut heard);
        session.choose(0);
        session.set_source_of(0, Some(0));
        session.play(0);
        session.set_bus_solo(1, false);
        listen(&mut session, 0.2, &mut heard);
        let take = session.stop_recording().unwrap();
        assert!(take.loudest() > 0.02, "{}", take.loudest());
        same_sound(&take, heard);

        // A bus that waits when the recording starts waits in the recording too.
        session.stop_all();
        pass(&mut session, 5.0);
        session.set_bus_paused(1, true);
        pass(&mut session, 0.3);
        assert!(session.start_recording());
        let mut heard = Vec::new();
        session.play(0);
        listen(&mut session, 0.2, &mut heard);
        session.set_bus_paused(1, false);
        listen(&mut session, 0.2, &mut heard);
        same_sound(&session.stop_recording().unwrap(), heard);

        // An event that loops and that is playing when the recording starts is in the recording, from its start.
        session.stop_all();
        pass(&mut session, 5.0);
        session.play(1);
        pass(&mut session, 0.5);
        assert!(session.start_recording());
        pass(&mut session, 0.5);
        let take = session.stop_recording().unwrap();
        assert!(take.loudest() > 0.001, "{}", take.loudest());
        // With nothing playing, the recording is silence.
        session.stop_all();
        pass(&mut session, 6.0);
        assert!(session.start_recording());
        pass(&mut session, 0.2);
        let take = session.stop_recording().unwrap();
        assert_eq!((take.seconds(), take.loudest()), (0.2, 0.0));
    }

    #[test]
    fn a_recording_does_not_follow_the_volume_and_has_a_longest_length() {
        // The same thing is recorded at two volumes: the takes are the same, and what is heard is not.
        let recorded_at = |volume: f32| {
            let folder = folder(&format!("recorded-at-{}", (volume * 10.0) as u32));
            let mut session = session();
            session.open(&folder.join("bank.ron")).unwrap();
            session.set_volume(volume);
            assert!(session.start_recording());
            session.set_volume(volume);
            session.play(0);
            let mut heard = Vec::new();
            listen(&mut session, 0.3, &mut heard);
            let loudest = heard
                .iter()
                .fold(0f32, |most, sample| most.max(sample.abs()));
            (session.stop_recording().unwrap(), loudest)
        };
        let (full, heard_full) = recorded_at(1.0);
        let (quiet, heard_quiet) = recorded_at(0.2);
        assert!(heard_quiet < 0.3 * heard_full, "{heard_quiet} {heard_full}");
        assert!(full.loudest() > 0.05);
        assert!(full == quiet);

        // A take that is as long as it can be takes nothing more, and the session says so.
        let folder = folder("recorded-long");
        let mut session = session();
        session.open(&folder.join("bank.ron")).unwrap();
        assert!(session.start_recording());
        session.record_no_longer_than(1);
        session.play(1);
        pass(&mut session, 0.5);
        assert!(!session.recording_is_full());
        pass(&mut session, 1.0);
        assert!(session.recording_is_full());
        assert_eq!(session.recorded(), Some(1.0));
        pass(&mut session, 0.5);
        assert_eq!(session.recorded(), Some(1.0));
        let take = session.stop_recording().unwrap();
        assert_eq!(take.seconds(), 1.0);
        assert!(!session.recording_is_full());
    }

    #[test]
    fn where_the_source_is_stays_when_the_description_is_read_again() {
        let (mut session, path) = in_space("stays");
        session.set_placed(1, false);
        session.set_place(Place::new(30.0, 0.0));
        session.set_occlusion(0.5);
        session.play(1);
        pass(&mut session, 0.05);

        // The description is read again, and the plan reaches less far.
        // The source is brought in, and what was set for each event is still the same.
        // `far`, which plays again, lets the test hear this.
        fs::write(&path, SPACE.replace("40.0", "20.0")).unwrap();
        session.reload().unwrap();
        assert_eq!(session.reach(), 20.0);
        assert_eq!(session.place(), Place::new(20.0, 0.0));
        assert_eq!(session.occlusion(), 0.5);
        assert_eq!(session.is_placed(0), Some(true));
        assert_eq!(session.is_placed(1), Some(false));
        let (left, right) = loudest(&mut session, 1);
        assert!(left > 0.3 && (left - right).abs() < 1e-3, "{left} {right}");
        // When the plan reaches as far as before again, the source stays at the place that it was brought in to.
        // The engine has the source at that same place: `near` is as loud from that place as when the source is put at that place.
        session.stop_all();
        pass(&mut session, 0.05);
        fs::write(&path, SPACE).unwrap();
        session.reload().unwrap();
        assert_eq!(session.place(), Place::new(20.0, 0.0));
        session.play(0);
        let brought = loudest(&mut session, 1).1;
        session.set_place(Place::new(20.0, 0.0));
        let put = loudest(&mut session, 1).1;
        assert!(
            put > 0.05 && (brought / put - 1.0).abs() < 0.02,
            "{brought} {put}"
        );
        // And `near`, when it is played from a near place on the right, is heard only on the right.
        session.stop_all();
        pass(&mut session, 0.05);
        session.set_occlusion(0.0);
        session.set_place(Place::new(1.5, 0.0));
        fs::write(&path, SPACE).unwrap();
        session.reload().unwrap();
        session.play(0);
        let (left, right) = loudest(&mut session, 1);
        assert!(right > 4.0 * left && right > 0.3, "{left} {right}");

        // A different description says by itself which events are placed.
        // The source stays at the place where it was put, if that place is on the plan of that description.
        session.set_place(Place::new(-30.0, 0.0));
        session.set_placed(0, false);
        let other = path.with_file_name("other.ron");
        fs::write(&other, SPACE).unwrap();
        session.open(&other).unwrap();
        assert_eq!(session.is_placed(0), Some(true));
        assert_eq!(session.place(), Place::new(-30.0, 0.0));
    }

    const NEAR: [Step; 2] = [Step::Field("events"), Step::Named("near")];

    fn of<'a>(item: [Step<'a>; 2], field: &'a str) -> [Step<'a>; 3] {
        [item[0], item[1], Step::Field(field)]
    }

    #[test]
    fn a_description_is_changed_here_and_what_it_then_says_is_what_plays() {
        let (mut session, path) = in_space("change");
        assert_eq!(session.text(), Some(SPACE));
        assert!(!session.is_modified());
        assert!(!session.can_undo() && !session.can_redo());
        session.set_place(Place::new(0.0, 1.0));
        session.play(0);
        let full = loudest(&mut session, 1).0;

        // A field that was not written is added: `near` gets half of its gain.
        // This is heard at once, and the event continues to play.
        session.set(&of(NEAR, "gain"), "0.5").unwrap();
        assert_eq!(session.bank().unwrap().events[0].gain, 0.5);
        let half = loudest(&mut session, 1).0;
        assert!((half / full - 0.5).abs() < 0.02, "{half} {full}");
        assert_eq!(session.levels().events, [1, 0]);
        // The text shows this change, and nothing else in the text has changed.
        let changed = SPACE.replace(
            "            send: Send(to: \"room\", gain: 0.5),\n",
            "            send: Send(to: \"room\", gain: 0.5),\n            gain: 0.5,\n",
        );
        assert_ne!(changed, SPACE);
        assert_eq!(session.text(), Some(changed.as_str()));
        // The change is here, and it is not in the file until the description is saved.
        assert!(session.is_modified());
        assert_eq!(fs::read_to_string(&path).unwrap(), SPACE);
        session.save().unwrap();
        assert!(!session.is_modified());
        assert_eq!(fs::read_to_string(&path).unwrap(), changed);
        // The place of the source has not moved during any of these changes.
        assert_eq!(session.place(), Place::new(0.0, 1.0));

        // A value is replaced, and a field is removed.
        session.set(&of(NEAR, "gain"), "0.25").unwrap();
        assert_eq!(session.bank().unwrap().events[0].gain, 0.25);
        session.remove(&of(NEAR, "gain")).unwrap();
        assert_eq!(session.bank().unwrap().events[0].gain, 1.0);
        assert_eq!(session.text(), Some(SPACE));
        assert!(session.is_modified(), "its file still says a half");
        // Removing something that is not there, or writing a value that is already written, is not a change.
        session.remove(&of(NEAR, "gain")).unwrap();
        session.set(&of(NEAR, "looping"), "true").unwrap();
        session.undo().unwrap();
        assert_eq!(session.bank().unwrap().events[0].gain, 0.25);
    }

    #[test]
    fn what_a_form_asks_for_is_changed_as_the_form_says() {
        let (mut session, _) = in_space("form");
        let near = Item::Event("near".to_owned());
        let form = session.form(&near).unwrap();
        assert_eq!(form.title, "Event near");
        let gain = form
            .entries
            .iter()
            .find(|entry| entry.label == "gain")
            .unwrap();
        session.edit(&gain.number(0.5).unwrap()).unwrap();
        assert_eq!(session.bank().unwrap().events[0].gain, 0.5);
        // The form of the item then shows what the description says now.
        let form = session.form(&near).unwrap();
        let gain = form
            .entries
            .iter()
            .find(|entry| entry.label == "gain")
            .unwrap();
        assert!(matches!(gain.kind, forms::Kind::Number { value: 0.5, .. }));
        // A change that leaves no bank is not made.
        // This is the same rule as for any other change.
        let into = form
            .entries
            .iter()
            .find(|entry| entry.label == "plays into")
            .unwrap();
        let nowhere = Edit::Set(into.way.clone(), "\"moon\"".to_owned());
        session.edit(&nowhere).unwrap_err();
        assert_eq!(session.form(&near), Some(form));
        session.undo().unwrap();
        assert_eq!(session.text(), Some(SPACE));

        assert_eq!(session.form(&Item::Event("moon".to_owned())), None);
        assert_eq!(self::session().form(&near), None);
    }

    #[test]
    fn a_change_that_leaves_no_bank_that_loads_is_no_change() {
        let (mut session, _) = in_space("unchanged");
        session.set(&of(NEAR, "gain"), "0.5").unwrap();
        let text = session.text().unwrap().to_owned();
        let as_it_was = |session: &Session| {
            assert_eq!(session.text(), Some(text.as_str()));
            assert_eq!(session.bank().unwrap().events[0].gain, 0.5);
            assert!(session.can_undo() && !session.can_redo());
        };

        // A text that is not a value at all.
        let error = session.set(&of(NEAR, "gain"), "0.5, limit: 2").unwrap_err();
        assert!(matches!(error, OpenError::Description(_)), "{error}");
        as_it_was(&session);
        // A text that is a value, but not a value that a gain can have.
        let error = session.set(&of(NEAR, "gain"), "\"loud\"").unwrap_err();
        assert!(matches!(error, OpenError::Description(_)), "{error}");
        assert!(
            error.to_string().starts_with("line 12, column 19: "),
            "{error}"
        );
        as_it_was(&session);
        // A field that does not exist.
        session.set(&of(NEAR, "loudness"), "0.5").unwrap_err();
        as_it_was(&session);
        // A text that reads as a description, but the description is of a bank that does not load.
        let error = session.set(&of(NEAR, "bus"), "\"moon\"").unwrap_err();
        assert!(matches!(error, OpenError::Bank(_)), "{error}");
        as_it_was(&session);
        // A path that leads nowhere.
        let nowhere = [
            Step::Field("events"),
            Step::Named("moon"),
            Step::Field("gain"),
        ];
        session.set(&nowhere, "0.5").unwrap_err();
        session.remove(&nowhere).unwrap_err();
        as_it_was(&session);

        // When nothing is open, there is nothing to change, to undo or to save.
        let mut session = self::session();
        session.set(&of(NEAR, "gain"), "0.5").unwrap();
        session.remove(&of(NEAR, "gain")).unwrap();
        assert!(!session.undo().unwrap());
        assert!(!session.redo().unwrap());
        session.save().unwrap();
        assert_eq!(session.refresh().unwrap(), Refreshed::Same);
        assert_eq!(session.text(), None);
        assert!(session.bank().is_none());
        assert!(!session.is_modified() && !session.can_undo() && !session.can_redo());
    }

    #[test]
    fn what_was_changed_is_gone_back_on_and_forward_to_again() {
        let (mut session, _) = in_space("undo");
        let gain = |session: &Session| session.bank().unwrap().events[0].gain;
        for to in ["0.5", "0.25", "0.125"] {
            session.set(&of(NEAR, "gain"), to).unwrap();
        }
        assert_eq!(gain(&session), 0.125);
        assert!(session.can_undo() && !session.can_redo());

        assert!(session.undo().unwrap());
        assert_eq!(gain(&session), 0.25);
        assert!(session.undo().unwrap());
        assert_eq!(gain(&session), 0.5);
        assert!(session.can_undo() && session.can_redo());
        assert!(session.redo().unwrap());
        assert_eq!(gain(&session), 0.25);
        // When the session undoes every change, the session has the text of the file.
        // The session cannot go back further.
        assert!(session.undo().unwrap());
        assert!(session.undo().unwrap());
        assert_eq!(session.text(), Some(SPACE));
        assert!(!session.is_modified());
        assert!(!session.can_undo() && session.can_redo());
        assert!(!session.undo().unwrap());
        assert_eq!(session.text(), Some(SPACE));
        // And the session can redo every change.
        for _ in 0..3 {
            assert!(session.redo().unwrap());
        }
        assert_eq!(gain(&session), 0.125);
        assert!(!session.redo().unwrap());

        // When a change is made after an undo, the session can no longer redo.
        session.undo().unwrap();
        session.set(&of(NEAR, "gain"), "2.0").unwrap();
        assert!(!session.can_redo());
        assert!(!session.redo().unwrap());
        assert_eq!(gain(&session), 2.0);
        session.undo().unwrap();
        assert_eq!(gain(&session), 0.25);

        // After a save, an undo gives a text that is different from the file again.
        session.save().unwrap();
        assert!(!session.is_modified());
        session.undo().unwrap();
        assert!(session.is_modified());
        session.redo().unwrap();
        assert!(!session.is_modified());
    }

    #[test]
    fn a_file_written_elsewhere_is_read_unless_it_was_changed_here_too() {
        let (mut session, path) = in_space("elsewhere");
        let gain = |session: &Session| session.bank().unwrap().events[0].gain;
        let written = |gain: &str| {
            SPACE.replace(
                "looping: true,\n            attenuation",
                &format!("looping: true, gain: {gain},\n            attenuation"),
            )
        };
        assert_ne!(written("0.5"), SPACE);
        // The file has not changed, so there is nothing to read.
        // When the session reads the file all the same, there is nothing to undo.
        assert_eq!(session.refresh().unwrap(), Refreshed::Same);
        assert!(!session.can_undo());
        session.reload().unwrap();
        assert!(!session.can_undo() && !session.is_modified());

        // The description changed in the file, and not in the session: the session reads the file.
        // The session can undo to the text that the description had before.
        fs::write(&path, written("0.5")).unwrap();
        assert_eq!(session.refresh().unwrap(), Refreshed::Read);
        assert_eq!(gain(&session), 0.5);
        assert!(!session.is_modified());
        assert_eq!(session.refresh().unwrap(), Refreshed::Same);
        session.undo().unwrap();
        assert_eq!(session.text(), Some(SPACE));
        assert!(session.is_modified());
        session.redo().unwrap();

        // The description changed in the session and in the file: the session changes neither of them.
        session.set(&of(NEAR, "gain"), "0.25").unwrap();
        fs::write(&path, written("0.75")).unwrap();
        assert_eq!(session.refresh().unwrap(), Refreshed::Apart);
        assert_eq!(gain(&session), 0.25);
        assert_eq!(fs::read_to_string(&path).unwrap(), written("0.75"));
        // After a save, the text of the session is the text that stays...
        session.save().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written("0.25"));
        assert_eq!(session.refresh().unwrap(), Refreshed::Same);
        // ...and after a reload, the text of the file is the text that stays, and the session can undo to the text that the session had.
        session.set(&of(NEAR, "gain"), "0.125").unwrap();
        fs::write(&path, written("0.75")).unwrap();
        session.reload().unwrap();
        assert_eq!(gain(&session), 0.75);
        assert!(!session.is_modified());
        session.undo().unwrap();
        assert_eq!(gain(&session), 0.125);
        assert!(session.is_modified());

        // The file changed to the same text as the session.
        // The session reads the file, and the session is no longer modified.
        fs::write(&path, written("0.125")).unwrap();
        assert_eq!(session.refresh().unwrap(), Refreshed::Read);
        assert!(!session.is_modified());
        assert_eq!(gain(&session), 0.125);

        // After an undo, the session can redo the change that was undone.
        // But once the file has another text, the session cannot redo that change any more.
        // The new text of the file is now what comes after.
        session.set(&of(NEAR, "gain"), "0.3").unwrap();
        session.undo().unwrap();
        assert!(session.can_redo() && !session.is_modified());
        fs::write(&path, written("0.9")).unwrap();
        assert_eq!(session.refresh().unwrap(), Refreshed::Read);
        assert_eq!(gain(&session), 0.9);
        assert!(!session.can_redo());

        // When the file is wrong, or is gone, the session reports an error.
        // What is open stays open.
        fs::write(&path, "Bank(").unwrap();
        assert!(session.refresh().is_err());
        assert_eq!(gain(&session), 0.9);
        fs::remove_file(&path).unwrap();
        let error = session.refresh().unwrap_err();
        assert!(error.to_string().starts_with("cannot read "), "{error}");
        assert_eq!(gain(&session), 0.9);
        // And the session can still save what is open to the same file.
        session.save().unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), written("0.9"));
    }

    #[test]
    fn the_files_a_description_names_are_read_when_it_is() {
        let (mut session, path) = in_space("files");
        // The sound file is gone since the session read it.
        // A change in the session still loads, because the session uses what it read before.
        let tone = path.with_file_name("tone.wav");
        fs::remove_file(&tone).unwrap();
        session.set(&of(NEAR, "gain"), "0.5").unwrap();
        session.undo().unwrap();
        session.redo().unwrap();
        assert_eq!(session.bank().unwrap().events[0].gain, 0.5);
        // At a reload, the session finds that the sound file is gone.
        // What was open stays as it was.
        let error = session.reload().unwrap_err();
        assert!(error.to_string().contains("tone.wav"), "{error}");
        assert_eq!(session.bank().unwrap().events[0].gain, 0.5);
        assert!(session.is_modified() && session.can_undo());
        session.play(0);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [1, 0]);
        // The session also cannot undo to the text from before, because that text names the same file.
        // That text stays in the history, and the session can undo to it later.
        let text = session.text().unwrap().to_owned();
        session.undo().unwrap_err();
        assert_eq!(session.text(), Some(text.as_str()));
        assert!(session.can_undo() && !session.can_redo());
        // Another sound file is now at the same place: the session reads the new file.
        fs::write(
            &tone,
            encode_wav(&Clip {
                samples: vec![0.0; 800],
                sample_rate: 8000,
                channels: 1,
            }),
        )
        .unwrap();
        session.reload().unwrap();
        assert_eq!(session.text(), Some(SPACE));
        session.play(0);
        assert_eq!(loudest(&mut session, 1), (0.0, 0.0));
    }

    #[test]
    fn the_sounds_are_shown_with_their_files_and_what_plays_them() {
        let description = r#"Bank(
            sounds: [
                Sound(name: "a", file: "audio/a.wav"),
                Sound(name: "b", file: "b.ogg", streamed: true),
                Sound(name: "c", file: "c.wav"),
            ],
            events: [Event(name: "one", sounds: ["a", "c", "a"]), Event(name: "two", sounds: ["a"])],
        )"#;
        let bank = Bank::from_description(description, |_| Ok(Vec::new())).unwrap();
        let model = Model::described(&bank, &Description::new(description).unwrap());
        let said: Vec<(&str, String)> = model
            .sounds
            .iter()
            .map(|sound| (sound.name.as_str(), sound.said()))
            .collect();
        assert_eq!(
            said,
            [
                ("a", "audio/a.wav \u{b7} played by one, two".to_owned()),
                (
                    "b",
                    "b.ogg \u{b7} streamed \u{b7} played by no event".to_owned()
                ),
                ("c", "c.wav \u{b7} played by one".to_owned()),
            ]
        );
        assert_eq!(model.sounds[0].played_by, ["one", "two"]);
        assert!(model.sounds[1].streamed && !model.sounds[0].streamed);
        // Without the description, the model says everything about the sounds except where the sounds are.
        let bare = Model::of(&bank);
        assert_eq!(bare.sounds[0].said(), "played by one, two");
        assert_eq!(bare.sounds[1].said(), "streamed \u{b7} played by no event");
        assert_eq!(
            Model {
                sounds: model.sounds.clone(),
                ..bare.clone()
            },
            model
        );
        // And what is open is shown with where the sounds are.
        let (session, _) = in_space("sounds");
        assert_eq!(
            session.model().unwrap().sounds[0].said(),
            "tone.wav \u{b7} played by near, far"
        );
    }

    #[test]
    fn several_edits_are_made_as_one_change_or_not_at_all() {
        use crate::forms::{Change, Hop};
        let (mut session, path) = in_space("whole");
        // A bus is taken out, with everything that led to the bus.
        // This is one change, and one undo takes all of it back.
        let room = structure::without_bus(session.bank().unwrap(), "room").unwrap();
        assert!(room.edits.len() > 1);
        session.make(&room).unwrap();
        let without = session.text().unwrap().to_owned();
        assert!(!without.contains("room"), "{without}");
        assert_eq!(session.model().unwrap().buses.len(), 2);
        assert_eq!(session.bank().unwrap().events[0].send, None);
        assert!(session.is_modified() && session.can_undo());
        assert_eq!(fs::read_to_string(&path).unwrap(), SPACE);
        assert!(session.undo().unwrap());
        assert_eq!(session.text(), Some(SPACE));
        assert!(!session.can_undo() && session.can_redo());
        assert!(session.redo().unwrap());
        assert_eq!(session.text(), Some(without.as_str()));
        session.undo().unwrap();

        // Something is added, and then more of the same thing is added.
        session
            .make(&structure::new_bus(session.bank().unwrap()))
            .unwrap();
        session
            .make(&structure::new_bus(session.bank().unwrap()))
            .unwrap();
        let names: Vec<&str> = session
            .model()
            .unwrap()
            .buses
            .iter()
            .map(|bus| bus.name.as_str())
            .collect();
        assert_eq!(names, ["master", "world", "room", "bus", "bus_2"]);
        assert!(session.engine.find_bus("bus_2").is_some());
        session.undo().unwrap();
        session.undo().unwrap();
        assert_eq!(session.text(), Some(SPACE));

        // A change is not made at all when one of its edits cannot be made, or when the change leaves no bank that loads.
        let add =
            |name: &str| Edit::Add(vec![Hop::Field("buses")], format!("Bus(name: \"{name}\")"));
        let nowhere = Change::of(vec![
            add("more"),
            Edit::Set(
                vec![Hop::Field("buses"), Hop::Index(7), Hop::Field("gain")],
                "1.0".into(),
            ),
        ]);
        assert!(matches!(
            session.make(&nowhere),
            Err(OpenError::Description(_))
        ));
        let twice = Change::of(vec![add("more"), add("world")]);
        assert!(matches!(
            session.make(&twice),
            Err(OpenError::Bank(BankError::DuplicateName(name))) if name == "world"
        ));
        assert_eq!(session.text(), Some(SPACE));
        assert!(!session.can_undo());
        assert_eq!(session.model().unwrap().buses.len(), 3);
        assert!(session.engine.find_bus("more").is_none());
        // And a change that changes nothing is not a change.
        session.make(&Change::of(Vec::new())).unwrap();
        assert!(!session.can_undo());
        // When nothing is open, there is nothing to change.
        let mut closed = self::session();
        closed.make(&twice).unwrap();
        assert_eq!(closed.text(), None);
    }

    #[test]
    fn what_is_renamed_is_still_what_it_was() {
        let folder = folder("renamed");
        let path = folder.join("bank.ron");
        let mut session = session();
        session.open(&path).unwrap();
        session.set_parameter(0, 1.5);
        session.set_parameter(1, 0.75);
        session.set_placed(0, false);
        session.set_placed(1, false);
        session.play(1);
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 1]);

        // An event: the event continues to play under its new name, from the place where it was told to play.
        let hum = Item::Event("hum".to_owned());
        let renamed = structure::renamed(session.bank().unwrap(), &hum, "drone")
            .unwrap()
            .unwrap();
        session.make(&renamed).unwrap();
        assert_eq!(session.model().unwrap().events[1].name, "drone");
        assert!(session.engine.find_event("hum").is_none());
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 1]);
        assert_eq!(session.is_placed(1), Some(false));
        assert_eq!(session.is_placed(0), Some(false));

        // A parameter: the parameter stays at the value that it was moved to, and the other parameters stay at their values too.
        let depth = Item::Parameter("depth".to_owned());
        let renamed = structure::renamed(session.bank().unwrap(), &depth, "deep")
            .unwrap()
            .unwrap();
        session.make(&renamed).unwrap();
        assert_eq!(session.model().unwrap().parameters[0].name, "deep");
        assert_eq!(session.model().unwrap().parameters[0].drives.len(), 3);
        assert_eq!(session.parameter(0), Some(1.5));
        assert_eq!(session.parameter(1), Some(0.75));
        let deep = session.engine.find_parameter("deep").unwrap();
        assert_eq!(session.engine.parameter(deep), Some(1.5));

        // A bus: everything that played into the bus still plays into the bus.
        let world = Item::Bus("world".to_owned());
        let renamed = structure::renamed(session.bank().unwrap(), &world, "outside")
            .unwrap()
            .unwrap();
        session.make(&renamed).unwrap();
        let model = session.model().unwrap();
        assert_eq!(
            (model.buses[1].name.as_str(), model.buses[2].depth),
            ("outside", 2)
        );
        assert_eq!(session.parameter(0), Some(1.5));
        pass(&mut session, 0.05);
        assert_eq!(session.levels().events, [0, 1]);
        // Three changes.
        // One undo takes back one change.
        for _ in 0..3 {
            assert!(session.undo().unwrap());
        }
        assert_eq!(session.text(), Some(DESCRIPTION));
        assert!(!session.can_undo());

        // A failed change would have given a new name to something.
        // That new name changes nothing in what the session keeps by name.
        session.set_parameter(0, 1.25);
        let mut clash = structure::renamed(session.bank().unwrap(), &depth, "deep")
            .unwrap()
            .unwrap();
        clash.edits.push(Edit::Set(
            vec![crate::forms::Hop::Field("events")],
            "[Event(name: \"x\", sounds: [\"none\"])]".to_owned(),
        ));
        assert!(session.make(&clash).is_err());
        assert_eq!(session.model().unwrap().parameters[0].name, "depth");
        assert_eq!(session.parameter(0), Some(1.25));
    }

    #[test]
    fn what_is_put_in_another_order_moves_with_its_lines_as_one_change() {
        const ORDER: &str = r#"Bank(
    buses: [
        Bus(
            name: "world",
            effects: [
                // Wide open until the listener dives.
                Filter(kind: LowPass, frequency: 20000.0),
                Delay(time: 0.25),
                Reverb(decay: 2.5)
            ],
        ),
    ],
    parameters: [Parameter(name: "depth", value: 0.0)],
    bindings: [
        Binding(
            parameter: "depth",
            target: EffectSetting(bus: "world", effect: 0, setting: FilterFrequency),
            curve: [(1.0, 250.0), (0.0, 20000.0), (0.15, 1500.0)],
        ),
    ],
)
"#;
        let path = folder("order").join("order.ron");
        fs::write(&path, ORDER).unwrap();
        let mut session = session();
        session.open(&path).unwrap();
        let labels = |session: &Session| -> Vec<String> {
            let effects = &session.model().unwrap().buses[1].effects;
            effects.iter().map(|effect| effect.to_string()).collect()
        };
        assert_eq!(
            labels(&session),
            [
                "low pass filter at 20000 Hz",
                "delay of 0.25 s",
                "reverb of 2.5 s"
            ]
        );

        // The filter is moved to the last place.
        // The filter moves with its line and with the comment above the line.
        // The commas stay where they were.
        // The filter is still what the parameter drives.
        let last = structure::effect_moved(session.bank().unwrap(), "world", 0, 2).unwrap();
        session.make(&last).unwrap();
        let moved = ORDER
            .replace(
                "                // Wide open until the listener dives.\n                \
                 Filter(kind: LowPass, frequency: 20000.0),\n",
                "",
            )
            .replace(
                "                Reverb(decay: 2.5)\n",
                "                Reverb(decay: 2.5),\n                \
                 // Wide open until the listener dives.\n                \
                 Filter(kind: LowPass, frequency: 20000.0)\n",
            )
            .replace("effect: 0,", "effect: 2,");
        assert_eq!(session.text(), Some(moved.as_str()));
        assert_eq!(
            labels(&session),
            [
                "delay of 0.25 s",
                "reverb of 2.5 s",
                "low pass filter at 20000 Hz"
            ]
        );
        assert_eq!(session.levels().buses[1].effects.len(), 3);
        let form = session.form(&Item::Parameter("depth".to_owned())).unwrap();
        assert!(
            form.entries
                .iter()
                .any(|entry| entry.label == "controls the filter frequency of world")
        );

        // The points of the curve are put in the order that the curve reads them in.
        // The parameter still moves over the same range as before.
        let range = session.model().unwrap().parameters[0].range;
        let in_order = form
            .entries
            .iter()
            .find(|entry| entry.label == "Put the points in order")
            .and_then(|entry| entry.action())
            .unwrap()
            .clone();
        session.make(&in_order).unwrap();
        let sorted = moved.replace(
            "[(1.0, 250.0), (0.0, 20000.0), (0.15, 1500.0)]",
            "[(0.0, 20000.0), (0.15, 1500.0), (1.0, 250.0)]",
        );
        assert_eq!(session.text(), Some(sorted.as_str()));
        assert_eq!(session.model().unwrap().parameters[0].range, range);

        // Each of them is one change, and one undo takes all of it back.
        assert!(session.undo().unwrap());
        assert_eq!(session.text(), Some(moved.as_str()));
        assert!(session.undo().unwrap());
        assert_eq!(session.text(), Some(ORDER));
        assert!(!session.can_undo());
    }

    #[test]
    fn sounds_are_added_from_files_that_are_sounds() {
        let (mut session, path) = in_space("added");
        let folder = path.parent().unwrap().to_owned();
        fs::create_dir_all(folder.join("steps")).unwrap();
        fs::write(folder.join("steps/step.wav"), tone()).unwrap();
        fs::write(folder.join("notes.txt"), "not a sound").unwrap();

        let files = [folder.join("steps/step.wav"), folder.join("tone.wav")];
        let sounds = structure::new_sounds(session.bank().unwrap(), &folder, &files).unwrap();
        session.make(&sounds).unwrap();
        let model = session.model().unwrap();
        let said: Vec<(&str, &str)> = model
            .sounds
            .iter()
            .map(|sound| (sound.name.as_str(), sound.file.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                ("tone", "tone.wav"),
                ("step", "steps/step.wav"),
                ("tone_2", "tone.wav")
            ]
        );
        assert!(session.text().unwrap().contains(
            "sounds: [Sound(name: \"tone\", file: \"tone.wav\"), \
             Sound(name: \"step\", file: \"steps/step.wav\"), \
             Sound(name: \"tone_2\", file: \"tone.wav\")],"
        ));
        // The added sound is a sound like any other sound: an event plays it.
        let play = structure::sounds_to_add(session.bank().unwrap(), 1).remove(1);
        assert_eq!(play.0, "step");
        session.make(&play.1).unwrap();
        assert_eq!(session.bank().unwrap().events[1].sounds, ["tone", "step"]);
        assert_eq!(session.model().unwrap().sounds[1].played_by, ["far"]);

        // A file that is not a sound, or a file that does not exist, is not added.
        let before = session.text().unwrap().to_owned();
        for (file, why) in [
            ("notes.txt", "sound \"notes\" is neither WAV nor Ogg Vorbis"),
            ("gone.wav", "cannot read \"gone.wav\""),
        ] {
            let sounds =
                structure::new_sounds(session.bank().unwrap(), &folder, &[folder.join(file)])
                    .unwrap();
            let error = session.make(&sounds).unwrap_err().to_string();
            assert!(error.contains(why), "{error}");
            assert_eq!(session.text(), Some(before.as_str()));
            assert_eq!(session.model().unwrap().sounds.len(), 3);
        }
    }
}
