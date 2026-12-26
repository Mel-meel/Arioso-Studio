// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! Watching a game that is running.
//! The engine of the game says things about itself to any program that connects to it (see `arioso::AudioEngine::serve_profile`).
//! This module takes what the engine says as it arrives, and arranges it so that it can be shown.
//! Some games also accept tuning (see `arioso::AudioEngine::serve_tuning`).
//! For such a game, this module also holds what can be changed in the game from the studio while the game plays: the gain of a bus, whether an effect is on and what the effect is set to, and the value of a parameter.
//! A game that only serves what it says of itself is only watched, and never changed.
//!
//! A [`Watch`] keeps asking at the address where it was told that the game is.
//! So a game that is not started yet is found when it starts, and a game that went away is found again when it comes back.
//!
//! The last ten minutes of what the game said are kept, so that the user can look back at them.
//! This includes a game that has stopped answering, because this is when the last things that the game said matter most.
//! What the game said can also be written to a file, and the file is looked at in the same way later or in another place (see [`Watch::kept`]).
//! Nothing in this module knows about a window.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufReader, BufWriter};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use arioso::{
    BusId, EffectId, EffectKind, ParameterId, Profile, ProfileClient, ProfileHistory, Setting,
    Tuner,
};

use crate::language::tr;
use crate::levels::{LoadHistory, Meter};
use crate::say;

/// The address where a game serves what it says of itself, unless the game is told another address.
/// The studio also looks for a game at this address, unless another address is given.
/// This address is on this machine.
pub const DEFAULT_ADDRESS: &str = arioso::DEFAULT_PROFILE_ADDRESS;

/// The time before the studio looks again for a game that was not there.
const AGAIN: Duration = Duration::from_secs(1);

/// The time that the waiting thread sleeps at one time.
/// This time is short so that the thread stops soon after it is told to stop.
const NAP: Duration = Duration::from_millis(50);

/// The number of loads that are kept.
/// A game says what it does four times per second, so this number is half a minute of loads.
const LOADS: usize = 120;

/// The number of things that a game said that are kept, to be looked back at.
/// This number is ten minutes of them, at four per second.
const KEPT: usize = 2400;

/// The number of things that are read from a file that holds what a game said.
/// This number is one hour of them.
const KEPT_IN_A_FILE: usize = 14_400;

/// The ending of the name, after the dot, of a file that holds what a game said.
pub const KEPT_AS: &str = "profiles";

/// Whether `path` has the name ending of a file that holds what a game said.
pub fn is_named_as_kept(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(KEPT_AS))
}

/// The duration of `seconds`, written as text: "45 s", "2 min 05 s", "1 h 02 min".
pub fn lasted(seconds: f64) -> String {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0).round() as u64
    } else {
        0
    };
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => say!("{seconds} s", seconds),
        (0, minutes, seconds) => say!("{minutes} min {seconds:02} s", minutes, seconds),
        (hours, minutes, _) => say!("{hours} h {minutes:02} min", hours, minutes),
    }
}

/// The time, in seconds, that a game that is there can say nothing before the studio says so.
/// A game sends four times per second.
const QUIET: f32 = 2.0;

/// The longest time, in seconds, that the studio counts between two things that a game said, to compute how much the meters of the game fall.
/// The reason is that a game that was held up is not a game that went silent.
const LONGEST: f32 = 1.0;

/// The address where a game can be, taken from `given`.
/// The address is a machine and a port with a colon between them, and the text around them is left out.
/// Returns nothing if `given` is not such an address.
/// (The studio learns whether such a machine exists only when it looks there.)
pub fn address(given: &str) -> Option<String> {
    let given = given.trim();
    let (machine, port) = given.rsplit_once(':')?;
    let known = !machine.is_empty() && !machine.contains(char::is_whitespace);
    (known && port.parse::<u16>().is_ok_and(|port| port > 0)).then(|| given.to_owned())
}

/// The message to show for a text that is not an address where a game can be.
pub fn not_an_address(given: &str) -> String {
    say!(
        "{given} is not the address of a game: give a machine and a port, for example \
         {example}",
        given,
        example = DEFAULT_ADDRESS
    )
}

/// The state of the game that the studio watches.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// The studio looks for the game, and knows nothing yet.
    Looking,
    /// The game is not there, or is no longer there.
    /// The value says what was wrong at the last try.
    /// The studio tries again, for as long as it looks for the game.
    Away(String),
    /// The game is there, and says what it does.
    There,
    /// This is not a game that runs.
    /// This is what a game said, kept in a file.
    Kept,
}

/// One effect of a bus of the game.
#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    pub id: EffectId,
    /// The kind of the effect, in one word.
    pub name: String,
    /// The part of the available time that the effect takes.
    /// There is no value if the effect is off.
    pub load: Option<f32>,
    /// The values that the effect is set to, one for each of its settings, in order.
    /// Only a game that accepts tuning says these values.
    pub settings: Vec<(Setting, f32)>,
}

/// The values that each effect of a game is set to, as the game said them together with the last thing that it said of itself.
pub type Settings = HashMap<EffectId, Vec<(Setting, f32)>>;

/// Returns the name of a kind of effect, in the language of the studio.
pub fn effect_said(kind: EffectKind) -> &'static str {
    match kind {
        EffectKind::Filter => tr("filter"),
        EffectKind::Delay => tr("delay"),
        EffectKind::Reverb => tr("reverb"),
        EffectKind::Compressor => tr("compressor"),
        EffectKind::Limiter => tr("limiter"),
        EffectKind::Custom => tr("custom"),
    }
}

/// The name of a setting of an effect in the studio, the step by which the setting is moved, and the number of decimals that the setting is shown with.
pub fn setting_shown(setting: Setting) -> (&'static str, f64, u32) {
    match setting {
        Setting::FilterFrequency => (tr("frequency (Hz)"), 1.0, 0),
        Setting::FilterQ => (tr("q"), 0.01, 2),
        Setting::FilterGainDb => (tr("gain (dB)"), 0.1, 1),
        Setting::DelayTime => (tr("time (s)"), 0.001, 3),
        Setting::DelayFeedback => (tr("feedback"), 0.01, 2),
        Setting::DelayDry | Setting::ReverbDry => (tr("dry"), 0.01, 2),
        Setting::DelayWet | Setting::ReverbWet => (tr("wet"), 0.01, 2),
        Setting::ReverbDecay => (tr("decay (s)"), 0.01, 2),
        Setting::ReverbDamping => (tr("damping"), 0.01, 2),
        Setting::CompressorThresholdDb => (tr("threshold (dB)"), 0.1, 1),
        Setting::CompressorRatio => (tr("ratio"), 0.1, 1),
        Setting::CompressorKneeDb => (tr("knee (dB)"), 0.1, 1),
        Setting::CompressorAttack => (tr("attack (s)"), 0.0001, 4),
        Setting::CompressorRelease | Setting::LimiterRelease => (tr("release (s)"), 0.001, 3),
        Setting::CompressorMakeupDb => (tr("makeup (dB)"), 0.1, 1),
        Setting::LimiterCeilingDb => (tr("ceiling (dB)"), 0.1, 1),
    }
}

/// One bus of the game, as the game last said.
#[derive(Debug, Clone, PartialEq)]
pub struct Bus {
    pub id: BusId,
    /// The number of buses between this bus and the master.
    pub depth: usize,
    /// The name of the bus, or the name that the studio uses when the bus has no name.
    pub name: String,
    pub gain: f32,
    /// Whether the bus itself was told to wait.
    pub paused: bool,
    /// Whether the bus waits, which is true when the bus was told to wait, and also when a bus that it plays into was told to wait.
    pub waits: bool,
    pub voices: usize,
    pub heard: usize,
    /// The loudest level that the bus reached since the game last said, for left and for right.
    pub peak: (f32, f32),
    /// The effects of the bus, in the order in which they run.
    pub effects: Vec<Effect>,
}

/// One parameter of the game, as the game last said.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub id: ParameterId,
    /// The name of the parameter, or the name that the studio uses when the parameter has no name.
    pub name: String,
    /// The current value of the parameter.
    pub value: f32,
}

/// What a game said of itself, arranged to be shown.
/// The buses are a tree, and each bus comes after the bus that it plays into.
/// Every item has a name.
#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    /// The rate at which the device of the game is played.
    /// There is no value before the device has played.
    pub sample_rate: Option<u32>,
    pub buffer_frames: usize,
    /// The part of the available time that mixing takes, and the part that the worst buffer took since the game last said.
    pub load: f32,
    pub peak_load: f32,
    pub voices: usize,
    pub heard: usize,
    pub streams: usize,
    /// The number of commands that the audio thread of the game has not taken yet.
    pub waiting: usize,
    pub buses: Vec<Bus>,
    /// The events that are playing, with the number of instances of each event.
    pub events: Vec<(String, usize)>,
    /// The parameters, with the value of each parameter.
    pub parameters: Vec<Parameter>,
}

impl Game {
    /// Arranges what a game said, so that it can be shown.
    pub fn of(profile: &Profile) -> Self {
        // The buses as a tree.
        // What the game says comes from another program, so the studio does not trust it.
        // A bus is shown one time only, whatever the buses say about each other.
        // A bus that plays into no bus that is there is still shown.
        let mut order: Vec<(usize, usize)> = Vec::with_capacity(profile.buses.len());
        let mut placed = vec![false; profile.buses.len()];
        let mut next: Vec<(usize, usize)> = (0..profile.buses.len())
            .rev()
            .filter(|&at| profile.buses[at].output.is_none())
            .map(|at| (0, at))
            .collect();
        while let Some((depth, at)) = next.pop() {
            if std::mem::replace(&mut placed[at], true) {
                continue;
            }
            order.push((depth, at));
            let id = profile.buses[at].id;
            let into_it = (0..profile.buses.len())
                .rev()
                .filter(|&other| profile.buses[other].output == Some(id));
            next.extend(into_it.map(|other| (depth + 1, other)));
        }
        order.extend(
            (0..placed.len())
                .filter(|&at| !placed[at])
                .map(|at| (0, at)),
        );

        let buses = order
            .into_iter()
            .map(|(depth, at)| {
                let bus = &profile.buses[at];
                Bus {
                    id: bus.id,
                    depth,
                    name: match &bus.name {
                        Some(name) => name.clone(),
                        None if bus.id == BusId::MASTER => "master".to_owned(),
                        None => say!("bus {at}", at),
                    },
                    gain: bus.gain,
                    paused: bus.paused,
                    waits: bus.waits,
                    voices: bus.voices,
                    heard: bus.heard,
                    peak: bus.peak,
                    effects: bus
                        .effects
                        .iter()
                        .map(|effect| Effect {
                            id: effect.id,
                            name: effect_said(effect.kind).to_owned(),
                            load: effect.enabled.then_some(effect.load),
                            settings: Vec::new(),
                        })
                        .collect(),
                }
            })
            .collect();

        Game {
            sample_rate: profile.sample_rate,
            buffer_frames: profile.buffer_frames,
            load: profile.load,
            peak_load: profile.peak_load,
            voices: profile.voices,
            heard: profile.heard,
            streams: profile.streams,
            waiting: profile.pending_commands,
            buses,
            events: profile
                .events
                .iter()
                .enumerate()
                .map(|(at, event)| {
                    let unnamed = || say!("event {number}", number = at + 1);
                    (event.name.clone().unwrap_or_else(unnamed), event.instances)
                })
                .collect(),
            parameters: profile
                .parameters
                .iter()
                .enumerate()
                .map(|(at, parameter)| Parameter {
                    id: parameter.id,
                    name: (parameter.name.clone())
                        .unwrap_or_else(|| say!("parameter {number}", number = at + 1)),
                    value: parameter.value,
                })
                .collect(),
        }
    }

    /// The same game, with the values that each of its effects is set to, taken from `settings`.
    pub fn set_to(mut self, settings: &Settings) -> Self {
        for effect in self.buses.iter_mut().flat_map(|bus| &mut bus.effects) {
            effect.settings = settings.get(&effect.id).cloned().unwrap_or_default();
        }
        self
    }

    /// Whether the buses of this game are arranged like the buses of `other`.
    /// This means the same number of buses, at the same depths, with the same names, and with the same effects that have the same settings.
    /// What each bus or effect is doing, and the values that the settings have, do not count.
    pub fn has_the_buses_of(&self, other: &Game) -> bool {
        self.buses.len() == other.buses.len()
            && self.buses.iter().zip(&other.buses).all(|(one, two)| {
                one.depth == two.depth
                    && one.name == two.name
                    && one.effects.len() == two.effects.len()
                    && one.effects.iter().zip(&two.effects).all(|(one, two)| {
                        let settings = |effect: &Effect| -> Vec<Setting> {
                            effect.settings.iter().map(|set| set.0).collect()
                        };
                        one.name == two.name && settings(one) == settings(two)
                    })
            })
    }

    /// Tells whether the events that play are the same events as in `other`.
    /// The number of times that each event plays does not count.
    pub fn has_the_events_of(&self, other: &Game) -> bool {
        self.events.len() == other.events.len()
            && self
                .events
                .iter()
                .zip(&other.events)
                .all(|(one, two)| one.0 == two.0)
    }

    /// Tells whether the parameters are the same parameters as in `other`.
    /// The value of each parameter does not count.
    pub fn has_the_parameters_of(&self, other: &Game) -> bool {
        self.parameters.len() == other.parameters.len()
            && self
                .parameters
                .iter()
                .zip(&other.parameters)
                .all(|(one, two)| one.name == two.name)
    }
}

/// Returns the buses of `game` that are marked, and all the buses that play through one of them.
fn under(game: &Game, marked: impl Fn(&Bus) -> bool) -> HashSet<BusId> {
    // The answer for each bus that the present bus plays through, from the master down.
    let mut above: Vec<bool> = Vec::new();
    let mut found = HashSet::new();
    for bus in &game.buses {
        above.truncate(bus.depth);
        let counts = marked(bus) || above.last().copied().unwrap_or(false);
        above.push(counts);
        if counts {
            found.insert(bus.id);
        }
    }
    found
}

/// What the thread that listens to the game tells the thread that shows the game.
enum Told {
    /// Something answered, and the thing that answered is an engine.
    /// This message holds what the studio tunes the engine with, for the case where the engine accepts tuning.
    There(Option<Tuner>),
    /// The engine accepts tuning from the studio.
    Tunes,
    /// What the engine does, and what the effects of the engine are set to.
    Said(Box<Profile>, Settings),
    /// Nothing answers, or the thing that answered has stopped.
    /// The text gives the reason.
    Away(String),
}

/// The gain that a bus of the game gets for a short time before it gets no gain at all.
/// It is 80 dB below full scale, so nobody hears it.
/// What the game says of this gain tells how much the parameters of the game change the gain of the bus.
const PROBE: f32 = 1.0e-4;
/// A gain that is not above this one can come from [`PROBE`], and a higher gain cannot.
const PROBED: f32 = PROBE * 100.0;
/// The longest time that the game needs to receive a gain and to say it, with much room.
/// After this time, another gain than the one that was asked for comes from the game itself.
const SETTLE: Duration = Duration::from_secs(1);
/// The longest time that the end of a watch waits for the game to say that it has its gains again.
const GIVE_BACK: Duration = Duration::from_millis(1500);

/// A bus of the game to which the studio gave no gain, so that nobody hears it, and what is needed to give its gain back.
#[derive(Debug)]
struct Held {
    /// The gain that the game said before, which the studio still shows.
    shown: f32,
    /// The gain to give back.
    /// It differs from `shown` when a parameter of the game also changes the gain of the bus, because what the game says includes the parameter.
    given: f32,
    step: Step,
    /// The moment when the last gain was asked for.
    asked: Instant,
}

/// Where the studio is with a [`Held`] bus.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    /// The bus got [`PROBE`], and the game has not said yet what came of it.
    Probing,
    /// The bus has no gain.
    Silent,
    /// The bus got its gain back, and the game has not said it yet.
    Back,
}

/// A game that the studio watches.
/// The watch lasts for as long as this value is kept.
pub struct Watch {
    address: String,
    state: State,
    game: Option<Game>,
    /// What each bus of the game shows of its level, for the left side and for the right side.
    meters: HashMap<BusId, [Meter; 2]>,
    loads: LoadHistory,
    /// The moment when the game last said something.
    heard_at: Option<Instant>,
    /// The most recent things that the game said, up to a limit.
    /// Each thing is kept with the time when the game said it.
    /// The time is in seconds, counted from the moment when the studio first looked for the game.
    history: ProfileHistory,
    since: Instant,
    /// What the studio tunes the game with, and whether the game has said that it can be tuned.
    tuner: Option<Tuner>,
    tunes: bool,
    /// The buses that are muted from the studio, and the buses that are heard alone.
    /// Each bus is kept with its name, because another game can use the same id for another bus.
    muted: HashMap<BusId, String>,
    solo: HashMap<BusId, String>,
    /// The buses that have no gain because of this, or that just got their gain back.
    held: HashMap<BusId, Held>,
    told: Receiver<Told>,
    /// Tells the thread that listens to stop.
    stop: Arc<AtomicBool>,
}

impl Watch {
    /// Starts to watch the game that serves what it says about itself at `address`.
    /// The address is a machine and a port, as in [`DEFAULT_ADDRESS`].
    /// The watch starts now, whether the game is already there or not.
    pub fn start(address: &str) -> Self {
        // The channel has room for a few seconds of what a game says.
        // When the window is blocked, the thread is blocked too, so the window misses nothing.
        let (tell, told) = sync_channel(32);
        let watch = Self::told_by(address, told);
        let (address, stop) = (address.to_owned(), watch.stop.clone());
        // Nothing waits for this thread.
        // The thread ends when it finds that it was told to stop, or that nobody listens to it any more.
        let listening = thread::Builder::new()
            .name("arioso-studio-watch".to_owned())
            .spawn({
                let tell = tell.clone();
                move || listen(&address, &tell, &stop)
            });
        if let Err(error) = listening {
            let _ = tell.send(Told::Away(say!(
                "cannot start the thread that watches the game: {error}",
                error = error.to_string()
            )));
        }
        watch
    }

    /// Makes a watch that learns what the game says from the code that holds the other end of `told`.
    fn told_by(address: &str, told: Receiver<Told>) -> Self {
        Self {
            address: address.to_owned(),
            state: State::Looking,
            game: None,
            meters: HashMap::new(),
            loads: LoadHistory::new(LOADS),
            heard_at: None,
            history: ProfileHistory::new(KEPT),
            since: Instant::now(),
            tuner: None,
            tunes: false,
            muted: HashMap::new(),
            solo: HashMap::new(),
            held: HashMap::new(),
            told,
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Opens what a game said and that was kept in the file at `path`.
    /// The studio looks at it in the same way as at a game, at any moment of it, but nobody is at the other end.
    /// Returns an error if the file cannot be read, if the file is not a file of this kind, or if the file holds nothing that a game said.
    pub fn kept(path: &Path) -> io::Result<Self> {
        let file = BufReader::new(File::open(path)?);
        let history = ProfileHistory::read_from(file, KEPT_IN_A_FILE).map_err(|error| {
            // The file ends before it says what it is, so it is not a file of this kind.
            if error.kind() == io::ErrorKind::UnexpectedEof {
                let what =
                    tr("this is not a history of a game: the file ends before its first line");
                io::Error::new(io::ErrorKind::InvalidData, what)
            } else {
                error
            }
        })?;
        if history.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                tr("the file holds no history of a game"),
            ));
        }
        // Nobody is at the other end to tell this watch anything.
        let (_, told) = sync_channel(1);
        let name = path.file_name().unwrap_or(path.as_os_str());
        let mut kept = Self::told_by(&name.to_string_lossy(), told);
        kept.state = State::Kept;
        kept.history = history;
        Ok(kept)
    }

    /// Writes what the game said, as much of it as is kept, to the file at `path`.
    /// [`Watch::kept`] reads this file, and `arioso-profile` reads it too.
    pub fn keep(&self, path: &Path) -> io::Result<()> {
        self.history.write_to(BufWriter::new(File::create(path)?))
    }

    /// The most recent things that the game said, up to a limit.
    /// Each thing is kept with the time when the game said it.
    /// The time is in seconds, counted from the moment when the studio first looked for the game.
    /// If the history comes from a file, the time is counted from the starting point that the writer of the file used.
    pub fn history(&self) -> &ProfileHistory {
        &self.history
    }

    /// Returns the game as it was at the given moment, counted in the same way as the history counts.
    /// The result is the last thing that the game said before or at that moment, with the time when the game said it.
    /// For a moment before everything that is kept, the result is the first thing that the game said.
    /// (For a moment that is not a number, the result is the last thing that the game said.)
    /// Returns nothing if nothing is kept.
    pub fn as_it_was(&self, seconds: f64) -> Option<(f64, Game)> {
        let mut found = None;
        for (at, profile) in self.history.entries() {
            if found.is_some() && at > seconds {
                break;
            }
            found = Some((at, profile));
        }
        found.map(|(at, profile)| (at, Game::of(profile)))
    }

    /// The address where the studio looks for the game.
    /// For what a game said and that is kept in a file, this is the name of that file.
    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// What the game last said, if the game is there and has said something.
    pub fn game(&self) -> Option<&Game> {
        self.game.as_ref()
    }

    /// The part of the time of the game that mixing used, for each time that the game said something.
    pub fn loads(&self) -> &LoadHistory {
        &self.loads
    }

    /// What the meter of the given bus of the game shows, for the left side and for the right side.
    pub fn meters(&self, bus: BusId) -> [Meter; 2] {
        self.meters.get(&bus).copied().unwrap_or_default()
    }

    /// Takes what the game has said since the last call to this function.
    /// `now` is the moment of this call.
    /// Returns whether there was anything to take.
    pub fn take(&mut self, now: Instant) -> bool {
        let mut anything = false;
        while let Ok(told) = self.told.try_recv() {
            anything = true;
            match told {
                Told::There(tuner) => {
                    self.state = State::There;
                    self.heard_at = Some(now);
                    self.tuner = tuner;
                }
                Told::Tunes => self.tunes = true,
                Told::Said(profile, settings) => self.said(&profile, &settings, now),
                Told::Away(why) => {
                    // The game no longer does what it was doing.
                    self.state = State::Away(why);
                    self.game = None;
                    self.meters.clear();
                    self.loads = LoadHistory::new(LOADS);
                    self.heard_at = None;
                    self.tuner = None;
                    self.tunes = false;
                }
            }
        }
        anything
    }

    /// Takes one thing that the game said about itself.
    fn said(&mut self, profile: &Profile, settings: &Settings, now: Instant) {
        let mut game = Game::of(profile).set_to(settings);
        self.hold(&mut game, now);
        let seconds = self
            .heard_at
            .map_or(0.0, |before| now.duration_since(before).as_secs_f32())
            .min(LONGEST);
        // Keep one meter for each bus that exists, and no meter for a bus that is gone.
        self.meters
            .retain(|id, _| game.buses.iter().any(|bus| bus.id == *id));
        for bus in &game.buses {
            let meters = self.meters.entry(bus.id).or_default();
            meters[0].update(bus.peak.0, seconds);
            meters[1].update(bus.peak.1, seconds);
        }
        self.loads.push(game.load);
        let at = now.saturating_duration_since(self.since).as_secs_f64();
        self.history.push(at, profile.clone());
        self.state = State::There;
        self.game = Some(game);
        self.heard_at = Some(now);
    }

    /// Tells whether the studio can tune the game.
    /// This is true when the game is there and has said that it accepts tuning.
    pub fn tunes(&self) -> bool {
        self.tunes && self.tuner.is_some()
    }

    /// Sets a bus of the game to the given gain.
    /// The result is in what the game says next.
    /// Nothing happens in a game that does not accept tuning, because only the game says what the result is.
    /// (The thread that listens to the game finds out when the game can no longer be told anything.)
    ///
    /// A bus that is not heard because of [`Watch::set_bus_muted`] or [`Watch::set_bus_solo`] gets this gain when it is heard again.
    pub fn set_bus_gain(&mut self, bus: BusId, gain: f32) {
        if let Some(held) = self.held.get_mut(&bus) {
            (held.shown, held.given) = (gain, gain);
            if held.step != Step::Back {
                held.step = Step::Silent;
                self.ask_gain(bus, 0.0, Instant::now());
                return;
            }
        }
        self.ask_gain(bus, gain, Instant::now());
    }

    /// Asks the game to give this gain to a bus, and keeps the moment for a bus that is held.
    fn ask_gain(&mut self, bus: BusId, gain: f32, now: Instant) {
        if let Some(held) = self.held.get_mut(&bus) {
            held.asked = now;
        }
        if let Some(tuner) = self.tuner.as_mut() {
            let _ = tuner.set_bus_gain(bus, gain);
        }
    }

    /// Mutes a bus of the game, with everything that plays into it, or lets it be heard again.
    /// What plays continues to play.
    ///
    /// A game does not know what muting is: the studio gives no gain to the bus, and keeps the gain to give it back.
    /// The gain is given back when the watch ends, or before that with [`Watch::give_back`].
    /// If the game changes the gain of the bus itself during that time, the studio keeps the new gain, and mutes the bus again.
    pub fn set_bus_muted(&mut self, bus: BusId, muted: bool) {
        self.mark(bus, muted, |watch| &mut watch.muted);
    }

    /// Makes a bus of the game heard alone, with everything that plays into it, or takes this back.
    /// Several buses can be heard alone at the same time.
    ///
    /// The buses that are not above one of these buses, and not under one of them, get no gain, as in [`Watch::set_bus_muted`].
    /// So what the game plays directly into a bus above is still heard, because the studio cannot silence it without the rest.
    pub fn set_bus_solo(&mut self, bus: BusId, solo: bool) {
        self.mark(bus, solo, |watch| &mut watch.solo);
    }

    /// Whether the studio muted this bus of the game.
    pub fn is_bus_muted(&self, bus: BusId) -> bool {
        self.muted.contains_key(&bus)
    }

    /// Whether this bus of the game is one of the buses that are heard alone.
    pub fn is_bus_solo(&self, bus: BusId) -> bool {
        self.solo.contains_key(&bus)
    }

    /// Returns the buses of `game` that are not heard because of what is muted or heard alone: the buses that get no gain, and all the buses under them.
    pub fn unheard(&self, game: &Game) -> HashSet<BusId> {
        let silent = self.to_silence(game);
        under(game, |bus| silent.contains(&bus.id))
    }

    /// Puts a bus in one of the two lists of marks, or takes the bus out of it, if the game can be tuned.
    fn mark(
        &mut self,
        bus: BusId,
        on: bool,
        marks: impl Fn(&mut Self) -> &mut HashMap<BusId, String>,
    ) {
        let named = self.game.as_ref().filter(|_| self.tunes());
        let named = named.and_then(|game| game.buses.iter().find(|one| one.id == bus));
        let Some(name) = named.map(|one| one.name.clone()) else {
            return;
        };
        if on {
            marks(self).insert(bus, name);
        } else {
            marks(self).remove(&bus);
        }
        if let Some(game) = self.game.take() {
            self.silence(&game, Instant::now());
            self.game = Some(game);
        }
    }

    /// Returns the buses of `game` that must have no gain.
    fn to_silence(&self, game: &Game) -> HashSet<BusId> {
        let mut silent: HashSet<BusId> = self.muted.keys().copied().collect();
        if !self.solo.is_empty() {
            let mut heard = under(game, |bus| self.solo.contains_key(&bus.id));
            // The buses that a bus of the game plays through, from the master down.
            let mut above: Vec<BusId> = Vec::new();
            for bus in &game.buses {
                above.truncate(bus.depth);
                if self.solo.contains_key(&bus.id) {
                    heard.extend(&above);
                }
                above.push(bus.id);
            }
            // The first bus of a branch is enough: nothing under it is heard.
            let mut apart: Vec<bool> = Vec::new();
            for bus in &game.buses {
                apart.truncate(bus.depth);
                let below = apart.last().copied().unwrap_or(false);
                let is = !heard.contains(&bus.id);
                if is && !below {
                    silent.insert(bus.id);
                }
                apart.push(is);
            }
        }
        silent
    }

    /// Asks the game for the gains that make heard what must be heard, and nothing else.
    fn silence(&mut self, game: &Game, now: Instant) {
        let silent = self.to_silence(game);
        for bus in &game.buses {
            let wanted = silent.contains(&bus.id);
            match self.held.get_mut(&bus.id) {
                // A bus that has no gain is left alone: nobody hears it, and the studio could not tell which gain to give back.
                None if wanted && bus.gain > 0.0 => {
                    let held = Held {
                        shown: bus.gain,
                        given: bus.gain,
                        step: Step::Probing,
                        asked: now,
                    };
                    self.held.insert(bus.id, held);
                    self.ask_gain(bus.id, PROBE, now);
                }
                Some(held) if wanted && held.step == Step::Back => {
                    held.step = Step::Silent;
                    self.ask_gain(bus.id, 0.0, now);
                }
                Some(held) if !wanted && held.step == Step::Silent => {
                    held.step = Step::Back;
                    let gain = held.given;
                    self.ask_gain(bus.id, gain, now);
                }
                // (A bus that is being probed must be probed to the end, because only then is the gain to give back known.)
                _ => {}
            }
        }
    }

    /// Compares what the game says of its gains with what the studio asked for, and goes on from there.
    /// Then writes into `game` the gain that each held bus has when it is heard, because the gain that the game says is only there to silence the bus.
    fn hold(&mut self, game: &mut Game, now: Instant) {
        if !self.tunes() {
            return;
        }
        let there = |id: &BusId, name: Option<&String>| {
            let bus = game.buses.iter().find(|bus| bus.id == *id);
            bus.is_some_and(|bus| name.is_none_or(|name| *name == bus.name))
        };
        self.muted.retain(|id, name| there(id, Some(name)));
        self.solo.retain(|id, name| there(id, Some(name)));
        self.held.retain(|id, _| there(id, None));
        for bus in &game.buses {
            let Some(held) = self.held.get_mut(&bus.id) else {
                continue;
            };
            let late = now.saturating_duration_since(held.asked) >= SETTLE;
            let low = bus.gain <= PROBED;
            match held.step {
                Step::Probing if low && bus.gain != held.shown => {
                    let by_parameters = bus.gain / PROBE;
                    // (A very small difference comes from the way the numbers are kept.)
                    if by_parameters > 0.0 && (by_parameters - 1.0).abs() > 1.0e-4 {
                        held.given = held.shown / by_parameters;
                    }
                    held.step = Step::Silent;
                    self.ask_gain(bus.id, 0.0, now);
                }
                Step::Silent if low => {}
                Step::Probing | Step::Silent => {
                    // The game changed the gain itself, so this new gain is now the one to give back.
                    if late {
                        (held.shown, held.given) = (bus.gain, bus.gain);
                        held.step = Step::Probing;
                        self.ask_gain(bus.id, PROBE, now);
                    }
                }
                Step::Back => {
                    if !low || late {
                        self.held.remove(&bus.id);
                    }
                }
            }
        }
        self.silence(game, now);
        for bus in &mut game.buses {
            if let Some(held) = self.held.get(&bus.id) {
                bus.gain = held.shown;
            }
        }
    }

    /// Makes everything of the game heard again, as before the studio muted a bus or made a bus heard alone.
    /// Waits a short time until the game says that it has its gains again, and does not wait when nothing was changed.
    pub fn give_back(&mut self) {
        self.muted.clear();
        self.solo.clear();
        let Some(game) = self.game.take() else {
            return;
        };
        self.silence(&game, Instant::now());
        self.game = Some(game);
        let start = Instant::now();
        while !self.held.is_empty() && self.tunes() && start.elapsed() < GIVE_BACK {
            thread::sleep(Duration::from_millis(5));
            self.take(Instant::now());
        }
    }

    /// Tells a bus of the game to wait, or to continue from the place where it stopped, if the game accepts tuning.
    /// A game that uses an `arioso` older than 0.0.4 does not know this, and then nothing happens.
    pub fn set_bus_paused(&mut self, bus: BusId, paused: bool) {
        if let Some(tuner) = self.tuner.as_mut() {
            let _ = tuner.set_bus_paused(bus, paused);
        }
    }

    /// Turns an effect of the game on or off, if the game accepts tuning.
    pub fn set_effect_enabled(&mut self, effect: EffectId, enabled: bool) {
        if let Some(tuner) = self.tuner.as_mut() {
            let _ = tuner.set_effect_enabled(effect, enabled);
        }
    }

    /// Gives one setting of an effect of the game a new value, if the game accepts tuning.
    /// The value that the setting has after that is in what the game says next.
    pub fn set_effect_setting(&mut self, effect: EffectId, setting: Setting, value: f32) {
        if let Some(tuner) = self.tuner.as_mut() {
            let _ = tuner.set_effect_setting(effect, setting, value);
        }
    }

    /// Sets a parameter of the game to the given value, if the game accepts tuning.
    pub fn set_parameter(&mut self, parameter: ParameterId, value: f32) {
        if let Some(tuner) = self.tuner.as_mut() {
            let _ = tuner.set_parameter(parameter, value);
        }
    }

    /// Returns the number of seconds for which a game that is there has said nothing, measured at `now`.
    /// Returns a value only if this time is long enough to be worth reporting.
    pub fn quiet_for(&self, now: Instant) -> Option<f32> {
        // The watch does not keep the moment when a game that is away was last heard.
        let seconds = now.duration_since(self.heard_at?).as_secs_f32();
        (seconds >= QUIET).then_some(seconds)
    }

    /// The state of the game at `now`, written in words.
    pub fn written(&self, now: Instant) -> String {
        let address = &self.address;
        match &self.state {
            State::Looking => say!("Looking for a game at {address}\u{2026}", address),
            State::Away(why) => {
                say!(
                    "No game answers at {address}: {why}. The studio tries again\u{2026}",
                    address,
                    why
                )
            }
            State::There => match self.quiet_for(now) {
                Some(seconds) => say!(
                    "The game at {address} has sent nothing for {seconds:.0} s. \
                     The game is maybe blocked.",
                    address,
                    seconds
                ),
                None if self.tunes() => {
                    say!(
                        "Watching the game at {address}. This game can be changed from here.",
                        address
                    )
                }
                None => say!("Watching the game at {address}", address),
            },
            State::Kept => say!(
                "History of a game, {long} long, from the file {address}",
                long = lasted(self.history.seconds()),
                address
            ),
        }
    }
}

impl Watch {
    /// The state of the game when the studio looks back at it, at the moment `at` of what the game said, written in words.
    /// The text tells how long this moment is before the last thing that the game said.
    pub fn written_as_it_was(&self, at: f64) -> String {
        let address = &self.address;
        let last = self.history.entries().last().map_or(at, |(last, _)| last);
        let before = lasted(last - at);
        match &self.state {
            State::Kept => say!(
                "History of a game, {long} long, from the file {address}: {before} before its end",
                long = lasted(self.history.seconds()),
                address,
                before
            ),
            State::There => say!(
                "The game at {address}, as it was {before} ago",
                address,
                before
            ),
            // The game is gone, or is not back yet, so the studio cannot say how long ago the moment was.
            State::Looking | State::Away(_) => {
                say!(
                    "The game at {address}, as it was {before} before its last message",
                    address,
                    before
                )
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // The game must not stay silent because of a studio that is gone.
        self.give_back();
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Listens to the game at `address` and reports what the game says.
/// Looks for the game again each time the game is not there.
/// Continues until it is told to stop, or until nobody takes what it reports.
fn listen(address: &str, tell: &SyncSender<Told>, stop: &AtomicBool) {
    let stopped = || stop.load(Ordering::Relaxed);
    while !stopped() {
        let why = match ProfileClient::connect(address) {
            Ok(mut game) => {
                // Ask the game whether the studio can tune it.
                // A game that can be tuned says so, and a game that cannot be tuned says nothing.
                let tuner = game.tuner().ok();
                if tell.send(Told::There(tuner)).is_err() {
                    return;
                }
                let mut tunes = false;
                loop {
                    match game.read() {
                        Ok(profile) => {
                            if game.can_tune() && !tunes {
                                tunes = true;
                                if tell.send(Told::Tunes).is_err() {
                                    return;
                                }
                            }
                            let effects = profile.buses.iter().flat_map(|bus| &bus.effects);
                            let settings = effects
                                .map(|effect| (effect.id, game.effect_settings(effect.id).to_vec()))
                                .collect();
                            if tell.send(Told::Said(Box::new(profile), settings)).is_err() {
                                return;
                            }
                        }
                        Err(error) => break error,
                    }
                }
            }
            Err(error) => error,
        };
        if stopped() || tell.send(Told::Away(why.to_string())).is_err() {
            return;
        }
        let tried = Instant::now();
        while tried.elapsed() < AGAIN {
            if stopped() {
                return;
            }
            thread::sleep(NAP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arioso::{AudioEngine, Clip, Delay, EffectProfile, Event, EventProfile, VoicePosition};
    use std::io::Write;
    use std::net::TcpListener;

    /// Makes an engine that nobody hears, and that `play` plays.
    /// The engine has a bus under the master with an effect, a second bus under that bus, and a tone that plays into the master.
    fn engine() -> (AudioEngine, BusId, BusId) {
        let engine = AudioEngine::offline(48_000);
        let world = engine.create_bus(BusId::MASTER).unwrap();
        engine.add_effect(world, Delay::default()).unwrap();
        let creatures = engine.create_bus(world).unwrap();
        let tone = Clip {
            samples: (0..4800)
                .map(|n| 0.5 * (n as f32 * std::f32::consts::TAU * 440.0 / 48_000.0).sin())
                .collect(),
            sample_rate: 48_000,
            channels: 1,
        };
        engine.play_looping(Arc::new(tone), VoicePosition::Fixed, 1.0);
        (engine, world, creatures)
    }

    /// Makes `engine` play a little.
    /// What the engine measures, the engine measures on what it plays here.
    fn play(engine: &AudioEngine) {
        engine.render(&mut [0.0; 2 * 480]);
    }

    /// Waits until `watch` is in the state that `wanted` asks for, while `engine` plays.
    /// Panics if this does not happen within ten seconds.
    fn wait_for(watch: &mut Watch, engine: Option<&AudioEngine>, wanted: impl Fn(&Watch) -> bool) {
        let started = Instant::now();
        loop {
            if let Some(engine) = engine {
                play(engine);
            }
            watch.take(Instant::now());
            if wanted(watch) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "still {:?} after ten seconds",
                watch.state()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Makes a watch that this test tells things to, and the sender that the test tells them with.
    fn told() -> (Watch, SyncSender<Told>) {
        let (tell, told) = sync_channel(32);
        (Watch::told_by("a game", told), tell)
    }

    fn say(tell: &SyncSender<Told>, profile: &Profile) {
        tell.send(Told::Said(Box::new(profile.clone()), Settings::new()))
            .unwrap();
    }

    #[test]
    fn where_a_game_may_be_is_a_machine_and_a_port() {
        assert_eq!(DEFAULT_ADDRESS, "127.0.0.1:7979");
        assert_eq!(address(DEFAULT_ADDRESS).as_deref(), Some(DEFAULT_ADDRESS));
        assert_eq!(address("  localhost:80\n").as_deref(), Some("localhost:80"));
        assert_eq!(address("[::1]:7979").as_deref(), Some("[::1]:7979"));
        assert_eq!(address("box:65535").as_deref(), Some("box:65535"));
        for wrong in [
            "",
            "localhost",
            "localhost:",
            ":7979",
            "localhost:0",
            "localhost:65536",
            "localhost:port",
            "local host:7979",
            "localhost:-1",
        ] {
            assert_eq!(address(wrong), None, "{wrong:?}");
        }
        assert_eq!(
            not_an_address("there"),
            "there is not the address of a game: give a machine and a port, for example \
             127.0.0.1:7979"
        );
    }

    #[test]
    fn what_a_game_says_is_laid_out_as_a_tree_of_buses_by_name() {
        let (engine, world, creatures) = engine();
        engine.set_profiling(true);
        play(&engine);
        let game = Game::of(&engine.profile());
        let buses: Vec<(BusId, usize, &str)> = game
            .buses
            .iter()
            .map(|bus| (bus.id, bus.depth, bus.name.as_str()))
            .collect();
        assert_eq!(
            buses,
            [
                (BusId::MASTER, 0, "master"),
                (world, 1, "bus 1"),
                (creatures, 2, "bus 2"),
            ]
        );
        assert_eq!(game.buses[1].effects.len(), 1);
        assert_eq!(game.buses[1].effects[0].name, "delay");
        assert!(game.buses[1].effects[0].load.is_some());
        assert_eq!((game.voices, game.heard), (1, 1));
        assert_eq!(game.sample_rate, Some(48_000));
        assert!(game.buses[0].peak.0 > 0.4, "{:?}", game.buses[0].peak);
    }

    #[test]
    fn what_the_engine_of_a_game_says_of_itself_as_a_whole_is_kept_as_said() {
        let (engine, _, _) = engine();
        engine.set_profiling(true);
        play(&engine);
        let mut profile = engine.profile();
        profile.sample_rate = Some(44_100);
        profile.buffer_frames = 512;
        profile.load = 0.125;
        profile.peak_load = 0.5;
        profile.voices = 9;
        profile.heard = 6;
        profile.streams = 2;
        profile.pending_commands = 7;
        let game = Game::of(&profile);
        assert_eq!(game.sample_rate, Some(44_100));
        assert_eq!(game.buffer_frames, 512);
        assert_eq!((game.load, game.peak_load), (0.125, 0.5));
        assert_eq!((game.voices, game.heard, game.streams), (9, 6, 2));
        assert_eq!(game.waiting, 7);
        // The load that is kept over time is the mean load, not the worst load.
        let (mut watch, tell) = told();
        say(&tell, &profile);
        watch.take(Instant::now());
        assert_eq!(watch.loads().highest(), 0.125);
    }

    #[test]
    fn an_effect_that_is_off_costs_nothing_to_show() {
        let engine = AudioEngine::offline(48_000);
        let effect = engine.add_effect(BusId::MASTER, Delay::default()).unwrap();
        engine.set_effect_enabled(effect, false).unwrap();
        engine.set_profiling(true);
        play(&engine);
        let game = Game::of(&engine.profile());
        assert_eq!(
            game.buses[0].effects,
            [Effect {
                id: effect,
                name: "delay".to_owned(),
                load: None,
                settings: Vec::new(),
            }]
        );
    }

    #[test]
    fn buses_that_say_odd_things_of_one_another_are_each_shown_once() {
        let (engine, world, creatures) = engine();
        engine.set_profiling(true);
        play(&engine);
        let mut profile = engine.profile();
        // Each bus plays into the other bus, so neither bus plays into anything that leads to the master.
        profile.buses[1].output = Some(creatures);
        profile.buses[2].output = Some(world);
        let game = Game::of(&profile);
        let buses: Vec<(BusId, usize)> = game.buses.iter().map(|bus| (bus.id, bus.depth)).collect();
        assert_eq!(buses, [(BusId::MASTER, 0), (world, 0), (creatures, 0)]);
        // Two buses say that they are the same bus, and one of them plays into that bus.
        // So this bus plays into the other bus and into itself.
        let mut twice = engine.profile();
        twice.buses[2].id = world;
        let game = Game::of(&twice);
        let buses: Vec<(BusId, usize)> = game.buses.iter().map(|bus| (bus.id, bus.depth)).collect();
        assert_eq!(buses, [(BusId::MASTER, 0), (world, 1), (world, 2)]);
        // One bus plays into itself, and one bus plays into a bus that is not there.
        profile.buses[1].output = Some(world);
        profile.buses[2].output = None;
        profile.buses.remove(0);
        let game = Game::of(&profile);
        let buses: Vec<(BusId, usize)> = game.buses.iter().map(|bus| (bus.id, bus.depth)).collect();
        assert_eq!(buses, [(creatures, 0), (world, 0)]);
        // Neither bus is the master, whatever the place of each bus among the buses.
        let names: Vec<&str> = game.buses.iter().map(|bus| bus.name.as_str()).collect();
        assert_eq!(names, ["bus 1", "bus 0"]);
    }

    #[test]
    fn what_is_laid_out_the_same_is_told_from_what_is_not() {
        let (engine, _, _) = engine();
        engine.set_profiling(true);
        play(&engine);
        let profile = engine.profile();
        let game = Game::of(&profile);

        // What each thing does is not part of how it is laid out.
        let mut louder = profile.clone();
        louder.buses[0].peak = (1.0, 1.0);
        louder.buses[1].effects[0].load = 0.5;
        louder.buses[1].effects[0].enabled = false;
        louder.load = 0.9;
        let louder = Game::of(&louder);
        assert_ne!(game, louder);
        assert!(game.has_the_buses_of(&louder));
        assert!(game.has_the_events_of(&louder) && game.has_the_parameters_of(&louder));

        let mut named = profile.clone();
        named.buses[1].name = Some("world".to_owned());
        assert!(!game.has_the_buses_of(&Game::of(&named)));
        let mut moved = profile.clone();
        moved.buses[2].output = Some(BusId::MASTER);
        assert!(!game.has_the_buses_of(&Game::of(&moved)));
        let mut bare = profile.clone();
        bare.buses[1].effects.clear();
        assert!(!game.has_the_buses_of(&Game::of(&bare)));
        let mut fewer = profile.clone();
        fewer.buses.pop();
        assert!(!game.has_the_buses_of(&Game::of(&fewer)));
        assert!(!Game::of(&fewer).has_the_buses_of(&game));
    }

    #[test]
    fn what_the_effects_of_a_game_are_set_to_is_laid_out_with_them() {
        let (engine, _, _) = engine();
        engine.set_profiling(true);
        play(&engine);
        let profile = engine.profile();
        let bare = Game::of(&profile);
        let delay = bare.buses[1].effects[0].id;
        assert!(bare.buses[1].effects[0].settings.is_empty());

        let mut settings = Settings::new();
        settings.insert(
            delay,
            vec![(Setting::DelayTime, 0.25), (Setting::DelayWet, 0.5)],
        );
        // (These are settings of an effect that is not there, so there is nothing to lay out.)
        settings.insert(
            EffectProfile::clone(&profile.buses[1].effects[0]).id,
            vec![(Setting::DelayTime, 0.25), (Setting::DelayWet, 0.5)],
        );
        let set = bare.clone().set_to(&settings);
        assert_eq!(
            set.buses[1].effects[0].settings,
            [(Setting::DelayTime, 0.25), (Setting::DelayWet, 0.5)]
        );
        // The studio lays the buses out again when the things that can be set are not the same.
        // The studio does not lay the buses out again when only the values that they are set to change.
        assert!(!bare.has_the_buses_of(&set) && !set.has_the_buses_of(&bare));
        settings.insert(
            delay,
            vec![(Setting::DelayTime, 1.5), (Setting::DelayWet, 0.0)],
        );
        let moved = bare.clone().set_to(&settings);
        assert!(set.has_the_buses_of(&moved));
        settings.insert(
            delay,
            vec![(Setting::DelayTime, 0.25), (Setting::DelayDry, 0.5)],
        );
        assert!(!set.has_the_buses_of(&bare.clone().set_to(&settings)));
        // When the game no longer says a setting, the setting is no longer there to set.
        assert_eq!(set.set_to(&Settings::new()), bare);
    }

    #[test]
    fn every_setting_has_a_name_and_steps_that_what_shows_it_can_show() {
        let settings = [
            (Setting::FilterFrequency, "frequency (Hz)"),
            (Setting::FilterQ, "q"),
            (Setting::FilterGainDb, "gain (dB)"),
            (Setting::DelayTime, "time (s)"),
            (Setting::DelayFeedback, "feedback"),
            (Setting::DelayDry, "dry"),
            (Setting::DelayWet, "wet"),
            (Setting::ReverbDecay, "decay (s)"),
            (Setting::ReverbDamping, "damping"),
            (Setting::ReverbDry, "dry"),
            (Setting::ReverbWet, "wet"),
            (Setting::CompressorThresholdDb, "threshold (dB)"),
            (Setting::CompressorRatio, "ratio"),
            (Setting::CompressorKneeDb, "knee (dB)"),
            (Setting::CompressorAttack, "attack (s)"),
            (Setting::CompressorRelease, "release (s)"),
            (Setting::CompressorMakeupDb, "makeup (dB)"),
            (Setting::LimiterCeilingDb, "ceiling (dB)"),
            (Setting::LimiterRelease, "release (s)"),
        ];
        for (setting, named) in settings {
            let (name, step, digits) = setting_shown(setting);
            assert_eq!(name, named);
            // One step can be seen in the value that is shown, and the range of the setting holds many steps.
            assert!(step >= 10f64.powi(-(digits as i32)) * 0.999, "{setting:?}");
            let (low, high) = setting.range();
            assert!(step * 20.0 <= f64::from(high - low), "{setting:?}");
            // The lowest value that the setting can have can be seen as different from zero.
            assert!(
                f64::from(low) == 0.0 || f64::from(low).abs() >= step * 0.999,
                "{setting:?}"
            );
        }
    }

    #[test]
    fn the_events_that_play_are_told_by_their_names_however_many_of_each() {
        let engine = AudioEngine::offline(48_000);
        engine.set_profiling(true);
        play(&engine);
        let mut profile = engine.profile();
        assert!(Game::of(&profile).events.is_empty());
        for (name, instances) in [(Some("step"), 2), (None, 1)] {
            profile.events.push(EventProfile {
                id: engine.create_event(Event::default()),
                name: name.map(str::to_owned),
                instances,
            });
        }
        let game = Game::of(&profile);
        assert_eq!(
            game.events,
            [("step".to_owned(), 2), ("event 2".to_owned(), 1)]
        );

        let mut more = game.clone();
        more.events[0].1 = 5;
        assert!(game.has_the_events_of(&more));
        let mut other = game.clone();
        other.events[1].0 = "hum".to_owned();
        assert!(!game.has_the_events_of(&other));
        let mut fewer = game.clone();
        fewer.events.pop();
        assert!(!game.has_the_events_of(&fewer) && !fewer.has_the_events_of(&game));
        let mut longer = game.clone();
        longer.parameters.push(Parameter {
            id: engine.create_parameter(0.0),
            name: "depth".to_owned(),
            value: 0.0,
        });
        assert!(!game.has_the_parameters_of(&longer) && !longer.has_the_parameters_of(&game));
        assert!(game.has_the_events_of(&longer));
    }

    #[test]
    fn events_and_parameters_go_by_their_names_or_by_their_places() {
        let engine = AudioEngine::offline(48_000);
        let depth = engine.create_parameter(0.25);
        let tension = engine.create_parameter(3.0);
        engine.set_profiling(true);
        play(&engine);
        let mut profile = engine.profile();
        profile.parameters[1].name = Some("tension".to_owned());
        let game = Game::of(&profile);
        let parameters: Vec<(ParameterId, &str, f32)> = game
            .parameters
            .iter()
            .map(|parameter| (parameter.id, parameter.name.as_str(), parameter.value))
            .collect();
        assert_eq!(
            parameters,
            [(depth, "parameter 1", 0.25), (tension, "tension", 3.0)]
        );
        assert!(game.events.is_empty());

        engine.set_parameter(depth, 0.5);
        play(&engine);
        let mut moved = engine.profile();
        moved.parameters[1].name = Some("tension".to_owned());
        let moved = Game::of(&moved);
        assert_eq!(moved.parameters[0].value, 0.5);
        assert!(game.has_the_parameters_of(&moved));
        let mut other = profile.clone();
        other.parameters[1].name = Some("depth".to_owned());
        assert!(!game.has_the_parameters_of(&Game::of(&other)));
        other.parameters.pop();
        assert!(!game.has_the_parameters_of(&Game::of(&other)));
    }

    #[test]
    fn a_watch_shows_what_it_is_told_and_forgets_it_when_the_game_is_away() {
        let (engine, world, _) = engine();
        engine.set_profiling(true);
        play(&engine);
        let profile = engine.profile();
        let (mut watch, tell) = told();
        let start = Instant::now();
        assert_eq!(watch.state(), &State::Looking);
        assert!(!watch.take(start));
        assert_eq!(watch.written(start), "Looking for a game at a game\u{2026}");
        assert!(watch.game().is_none() && watch.loads().is_empty());

        tell.send(Told::There(None)).unwrap();
        assert!(watch.take(start));
        assert_eq!(watch.state(), &State::There);
        assert!(watch.game().is_none());
        assert_eq!(watch.written(start), "Watching the game at a game");
        // When the watch has nothing to tune the game with, the game is not tuned, whatever the game says.
        // An attempt to tune the game does nothing.
        tell.send(Told::Tunes).unwrap();
        assert!(watch.take(start));
        assert!(!watch.tunes());
        watch.set_bus_gain(BusId::MASTER, 0.5);
        assert_eq!(watch.written(start), "Watching the game at a game");

        say(&tell, &profile);
        assert!(watch.take(start));
        assert_eq!(watch.game(), Some(&Game::of(&profile)));
        assert_eq!(watch.loads().len(), 1);
        // The meter shows about six decibels under full scale, because the tone is at half of full scale.
        let shown = watch.meters(BusId::MASTER)[0].shown();
        assert!((-7.0..-5.0).contains(&shown), "{shown}");
        assert_eq!(watch.meters(world)[0].shown(), f32::NEG_INFINITY);

        tell.send(Told::Away("it left".to_owned())).unwrap();
        assert!(watch.take(start));
        assert_eq!(watch.state(), &State::Away("it left".to_owned()));
        assert!(watch.game().is_none() && watch.loads().is_empty());
        assert_eq!(watch.meters(BusId::MASTER), [Meter::new(); 2]);
        assert_eq!(
            watch.written(start),
            "No game answers at a game: it left. The studio tries again\u{2026}"
        );
        assert_eq!(watch.quiet_for(start + Duration::from_secs(60)), None);
    }

    #[test]
    fn a_meter_falls_by_the_time_between_two_things_the_game_said() {
        let (engine, _, _) = engine();
        engine.set_profiling(true);
        play(&engine);
        let loud = engine.profile();
        let mut silent = loud.clone();
        for bus in &mut silent.buses {
            bus.peak = (0.0, 0.0);
        }
        let (mut watch, tell) = told();
        let start = Instant::now();
        // Each side shows what that side did.
        // The right side is at half of the left side, so it is six decibels under the left side.
        let mut uneven = loud.clone();
        uneven.buses[0].peak = (0.5, 0.25);
        say(&tell, &uneven);
        watch.take(start);
        let [left, right] = watch.meters(BusId::MASTER);
        assert!((left.shown() + 6.02).abs() < 0.01, "{}", left.shown());
        assert!((right.shown() + 12.04).abs() < 0.01, "{}", right.shown());
        say(&tell, &loud);
        watch.take(start);
        let at_first = watch.meters(BusId::MASTER)[0].shown();

        // A quarter of a second later, the meter has fallen by a quarter of what a meter falls by in one second.
        say(&tell, &silent);
        watch.take(start + Duration::from_millis(250));
        let fallen = at_first - watch.meters(BusId::MASTER)[0].shown();
        assert!((5.9..6.1).contains(&fallen), "{fallen}");
        // The meter still marks the loudest recent level.
        assert_eq!(watch.meters(BusId::MASTER)[0].held(), at_first);

        // One minute later, after the game was held up for that time, the meter has fallen by no more than what a meter falls by in one second.
        say(&tell, &silent);
        watch.take(start + Duration::from_secs(60));
        let fallen = at_first - watch.meters(BusId::MASTER)[0].shown();
        assert!((29.9..30.1).contains(&fallen), "{fallen}");

        // A bus that is gone has no meter any more.
        let mut fewer = loud.clone();
        fewer.buses.remove(0);
        say(&tell, &fewer);
        watch.take(start + Duration::from_secs(61));
        assert_eq!(watch.meters(BusId::MASTER), [Meter::new(); 2]);
    }

    #[test]
    fn how_long_something_lasted_is_said_in_a_few_words() {
        for (seconds, said) in [
            (0.0, "0 s"),
            (0.4, "0 s"),
            (0.6, "1 s"),
            (45.0, "45 s"),
            (59.4, "59 s"),
            (59.6, "1 min 00 s"),
            (125.0, "2 min 05 s"),
            (3599.0, "59 min 59 s"),
            (3600.0, "1 h 00 min"),
            (3725.0, "1 h 02 min"),
            (-3.0, "0 s"),
            (f64::NAN, "0 s"),
            (f64::INFINITY, "0 s"),
        ] {
            assert_eq!(lasted(seconds), said, "{seconds}");
        }
        assert!(is_named_as_kept(Path::new("a/session.profiles")));
        assert!(is_named_as_kept(Path::new("SESSION.PROFILES")));
        for other in [
            "bank.ron",
            "profiles",
            "session.profiles.ron",
            "session.profile",
            "",
        ] {
            assert!(!is_named_as_kept(Path::new(other)), "{other}");
        }
    }

    #[test]
    fn what_a_game_said_is_kept_to_be_looked_back_at_when_it_is_gone_too() {
        let (engine, _, _) = engine();
        engine.set_profiling(true);
        play(&engine);
        let profile = engine.profile();
        let with_voices = |voices: usize| Profile {
            voices,
            ..profile.clone()
        };
        let (mut watch, tell) = told();
        assert!(watch.history().is_empty());
        assert_eq!(watch.as_it_was(0.0), None);
        // The time is counted from the moment when the studio first looked for the game.
        let start = watch.since;
        for (seconds, voices) in [(1, 1), (2, 2), (5, 5)] {
            say(&tell, &with_voices(voices));
            watch.take(start + Duration::from_secs(seconds));
        }
        let times: Vec<f64> = watch.history().entries().map(|(at, _)| at).collect();
        assert_eq!(times, [1.0, 2.0, 5.0]);
        assert_eq!(watch.history().seconds(), 4.0);
        // The game as it was at a moment is what the game last said by then, or what the game first said.
        let voices_at = |watch: &Watch, seconds: f64| {
            let (at, game) = watch.as_it_was(seconds).unwrap();
            (at, game.voices)
        };
        for (seconds, was) in [
            (0.0, (1.0, 1)),
            (1.0, (1.0, 1)),
            (1.9, (1.0, 1)),
            (2.0, (2.0, 2)),
            (4.99, (2.0, 2)),
            (5.0, (5.0, 5)),
            (99.0, (5.0, 5)),
            (-1.0, (1.0, 1)),
            // This value is not a moment at all, so the result is the game as it last was.
            (f64::NAN, (5.0, 5)),
        ] {
            assert_eq!(voices_at(&watch, seconds), was, "{seconds}");
        }

        assert_eq!(
            watch.written_as_it_was(2.0),
            "The game at a game, as it was 3 s ago"
        );
        assert_eq!(
            watch.written_as_it_was(5.0),
            "The game at a game, as it was 0 s ago"
        );

        // When the game is gone, the watch no longer shows it.
        // What the game said is still there to look back at, and the watch adds to it when the game comes back.
        tell.send(Told::Away("it left".to_owned())).unwrap();
        watch.take(start + Duration::from_secs(6));
        assert!(watch.game().is_none());
        assert_eq!(
            watch.written_as_it_was(1.0),
            "The game at a game, as it was 4 s before its last message"
        );
        assert_eq!(watch.history().len(), 3);
        assert_eq!(voices_at(&watch, 99.0), (5.0, 5));
        tell.send(Told::There(None)).unwrap();
        say(&tell, &with_voices(9));
        watch.take(start + Duration::from_secs(60));
        assert_eq!(watch.history().len(), 4);
        assert_eq!(voices_at(&watch, 59.0), (5.0, 5));
        assert_eq!(voices_at(&watch, 60.0), (60.0, 9));
    }

    #[test]
    fn what_a_game_said_is_kept_in_a_file_and_looked_at_from_it() {
        let (engine, world, _) = engine();
        engine.set_profiling(true);
        play(&engine);
        let (mut watch, tell) = told();
        let start = watch.since;
        say(&tell, &engine.profile());
        watch.take(start + Duration::from_secs(10));
        engine.set_bus_gain(world, 0.5);
        say(&tell, &engine.profile());
        watch.take(start + Duration::from_secs(100));

        let folder =
            std::env::temp_dir().join(format!("arioso-studio-{}-kept", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("session.profiles");
        watch.keep(&path).unwrap();

        let mut kept = Watch::kept(&path).unwrap();
        assert_eq!(kept.state(), &State::Kept);
        assert_eq!(kept.address(), "session.profiles");
        let said = |watch: &Watch| -> Vec<(f64, Profile)> {
            let entries = watch.history().entries();
            entries.map(|(at, profile)| (at, profile.clone())).collect()
        };
        assert_eq!(said(&kept), said(&watch));
        assert_eq!(said(&kept).len(), 2);
        assert_eq!(
            kept.written(Instant::now()),
            "History of a game, 1 min 30 s long, from the file session.profiles"
        );
        // This watch has nothing of a game that runs.
        // Nobody says anything more, and there is nothing to tune.
        assert!(!kept.take(Instant::now()));
        assert!(kept.game().is_none() && !kept.tunes());
        assert_eq!(
            kept.quiet_for(Instant::now() + Duration::from_secs(60)),
            None
        );
        kept.set_bus_gain(world, 2.0);
        let gains = |seconds: f64| {
            let (at, game) = kept.as_it_was(seconds).unwrap();
            (at, game.buses[1].gain)
        };
        assert_eq!(gains(10.0), (10.0, 1.0));
        assert_eq!(gains(100.0), (100.0, 0.5));
        assert_eq!(
            kept.written_as_it_was(40.0),
            "History of a game, 1 min 30 s long, from the file session.profiles: 1 min 00 s \
             before its end"
        );

        // The cases of a file that is not of this kind, a file that is not there, and a file that holds nothing.
        let wrong = |path: &Path| Watch::kept(path).err().map(|error| error.kind());
        assert_eq!(
            wrong(&folder.join("none.profiles")),
            Some(io::ErrorKind::NotFound)
        );
        for other in ["Bank()", "Bank(\n)\n", ""] {
            std::fs::write(folder.join("other.profiles"), other).unwrap();
            assert_eq!(
                wrong(&folder.join("other.profiles")),
                Some(io::ErrorKind::InvalidData),
                "{other:?}"
            );
        }
        let (empty, _) = told();
        empty.keep(&folder.join("empty.profiles")).unwrap();
        let nothing = Watch::kept(&folder.join("empty.profiles")).err().unwrap();
        assert_eq!(nothing.kind(), io::ErrorKind::InvalidData);
        assert_eq!(nothing.to_string(), "the file holds no history of a game");
        assert!(watch.keep(&folder.join("no/such/folder.profiles")).is_err());
    }

    #[test]
    fn a_game_that_says_nothing_for_a_while_is_said_to() {
        let (engine, _, _) = engine();
        engine.set_profiling(true);
        play(&engine);
        let (mut watch, tell) = told();
        let start = Instant::now();
        say(&tell, &engine.profile());
        watch.take(start);
        let later = |seconds: f32| start + Duration::from_secs_f32(seconds);
        assert_eq!(watch.quiet_for(later(1.9)), None);
        assert_eq!(watch.written(later(1.9)), "Watching the game at a game");
        assert_eq!(watch.quiet_for(later(2.0)), Some(2.0));
        assert_eq!(
            watch.written(later(7.2)),
            "The game at a game has sent nothing for 7 s. The game is maybe blocked."
        );
        // What the watch showed is still shown.
        assert!(watch.game().is_some());
        say(&tell, &engine.profile());
        watch.take(later(8.0));
        assert_eq!(watch.quiet_for(later(9.0)), None);
    }

    #[test]
    fn a_game_is_found_when_it_starts_serving_lost_when_it_stops_and_found_again() {
        // This port is free, because the test asked for it and then let it go.
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = free.local_addr().unwrap().to_string();
        drop(free);

        let mut watch = Watch::start(&address);
        assert_eq!(watch.address(), address);
        wait_for(&mut watch, None, |watch| {
            matches!(watch.state(), State::Away(_))
        });
        assert!(watch.game().is_none());

        let (engine, world, _) = engine();
        engine.serve_profile(address.as_str()).unwrap();
        wait_for(&mut watch, Some(&engine), |watch| watch.game().is_some());
        assert_eq!(watch.state(), &State::There);
        let game = watch.game().unwrap();
        assert_eq!(game.buses.len(), 3);
        assert_eq!(game.buses[1].id, world);
        assert_eq!(game.voices, 1);

        engine.stop_serving_profile();
        wait_for(&mut watch, Some(&engine), |watch| {
            matches!(watch.state(), State::Away(_))
        });
        assert!(watch.game().is_none());

        engine.serve_profile(address.as_str()).unwrap();
        wait_for(&mut watch, Some(&engine), |watch| watch.game().is_some());
    }

    #[test]
    fn a_game_that_takes_tuning_is_tuned_from_here_and_one_that_does_not_is_not() {
        let (engine, world, _) = engine();
        let depth = engine.create_parameter(0.25);
        let address = engine.serve_tuning("127.0.0.1:0").unwrap().to_string();
        let mut watch = Watch::start(&address);
        assert!(!watch.tunes());
        wait_for(&mut watch, Some(&engine), |watch| {
            watch.tunes() && watch.game().is_some()
        });
        assert_eq!(
            watch.written(Instant::now()),
            format!("Watching the game at {address}. This game can be changed from here.")
        );

        // The game also says what its effects are set to, and the studio sets them from here.
        let delay = &watch.game().unwrap().buses[1].effects[0];
        assert_eq!(
            delay.settings,
            [
                (Setting::DelayTime, 0.25),
                (Setting::DelayFeedback, 0.4),
                (Setting::DelayDry, 1.0),
                (Setting::DelayWet, 0.5),
            ]
        );
        let delay = delay.id;
        watch.set_effect_setting(delay, Setting::DelayTime, 0.5);
        watch.set_effect_setting(delay, Setting::DelayWet, 100.0);
        wait_for(&mut watch, Some(&engine), |watch| {
            let settings = &watch.game().unwrap().buses[1].effects[0].settings;
            settings[0] == (Setting::DelayTime, 0.5) && settings[3] == (Setting::DelayWet, 4.0)
        });
        let settings = watch.game().unwrap().buses[1].effects[0].settings.clone();
        assert_eq!(settings[1], (Setting::DelayFeedback, 0.4));
        watch.set_bus_gain(world, 0.5);
        watch.set_effect_enabled(delay, false);
        watch.set_parameter(depth, 0.75);
        wait_for(&mut watch, Some(&engine), |watch| {
            let game = watch.game().unwrap();
            let world = &game.buses[1];
            world.gain == 0.5 && world.effects[0].load.is_none() && game.parameters[0].value == 0.75
        });
        assert_eq!(engine.parameter(depth), Some(0.75));
        assert_eq!(watch.game().unwrap().buses[0].gain, 1.0);

        // A bus is told to wait from here, and the bus that plays into it waits with it.
        let waiting = |watch: &Watch| -> Vec<(bool, bool)> {
            let buses = &watch.game().unwrap().buses;
            buses.iter().map(|bus| (bus.paused, bus.waits)).collect()
        };
        assert_eq!(waiting(&watch), [(false, false); 3]);
        watch.set_bus_paused(world, true);
        wait_for(&mut watch, Some(&engine), |watch| {
            waiting(watch) == [(false, false), (true, true), (false, true)]
        });
        assert!(engine.is_bus_paused(world));
        watch.set_bus_paused(world, false);
        wait_for(&mut watch, Some(&engine), |watch| {
            waiting(watch) == [(false, false); 3]
        });
        assert!(!engine.is_bus_paused(world));

        // The game goes back to only saying what it does.
        // The watch finds the game again, and the game is no longer tuned.
        // An attempt to tune the game does nothing.
        engine.serve_profile(address.as_str()).unwrap();
        wait_for(&mut watch, Some(&engine), |watch| watch.game().is_none());
        wait_for(&mut watch, Some(&engine), |watch| watch.loads().len() >= 2);
        assert!(!watch.tunes());
        watch.set_bus_gain(world, 0.125);
        wait_for(&mut watch, Some(&engine), |watch| watch.loads().len() >= 5);
        assert!(!watch.tunes());
        assert_eq!(watch.game().unwrap().buses[1].gain, 0.5);
        // The game also says nothing about what its effects are set to.
        assert!(
            watch.game().unwrap().buses[1].effects[0]
                .settings
                .is_empty()
        );
        assert_eq!(
            watch.written(Instant::now()),
            format!("Watching the game at {address}")
        );
    }

    /// Returns the gain that the engine itself has for each bus, in the order of `buses`.
    fn gains_of(engine: &AudioEngine, buses: &[BusId]) -> Vec<f32> {
        let profile = engine.profile();
        let gain = |id| profile.buses.iter().find(|bus| bus.id == id).unwrap().gain;
        buses.iter().map(|&id| gain(id)).collect()
    }

    /// Makes a watch of `engine`, which takes tuning, and waits until it can tune it.
    fn tuning(engine: &AudioEngine) -> Watch {
        let address = engine.serve_tuning("127.0.0.1:0").unwrap().to_string();
        let mut watch = Watch::start(&address);
        wait_for(&mut watch, Some(engine), |watch| {
            watch.tunes() && watch.game().is_some()
        });
        watch
    }

    #[test]
    fn a_bus_of_a_game_is_muted_and_gets_its_gain_back() {
        let (engine, world, creatures) = engine();
        engine.set_bus_gain(world, 0.8);
        let all = [BusId::MASTER, world, creatures];
        let mut watch = tuning(&engine);
        watch.set_bus_muted(world, true);
        assert!(watch.is_bus_muted(world) && !watch.is_bus_muted(creatures));
        wait_for(&mut watch, Some(&engine), |_| {
            gains_of(&engine, &all) == [1.0, 0.0, 1.0]
        });
        // The studio still shows the gain that the bus has when it is heard, also after the game said that the bus has none.
        let loads = watch.loads().len();
        wait_for(&mut watch, Some(&engine), |watch| {
            assert_eq!(watch.game().unwrap().buses[1].gain, 0.8);
            watch.loads().len() >= loads + 2
        });
        let unheard = watch.unheard(watch.game().unwrap());
        assert_eq!(unheard, HashSet::from([world, creatures]));

        // A gain that is set during that time is for later.
        watch.set_bus_gain(world, 0.6);
        let loads = watch.loads().len();
        wait_for(&mut watch, Some(&engine), |watch| {
            watch.loads().len() >= loads + 2
        });
        assert_eq!(gains_of(&engine, &all), [1.0, 0.0, 1.0]);
        assert_eq!(watch.game().unwrap().buses[1].gain, 0.6);

        // The game sets the gain itself: the bus is muted again, and this gain is the one that comes back.
        thread::sleep(SETTLE);
        engine.set_bus_gain(world, 0.3);
        wait_for(&mut watch, Some(&engine), |watch| {
            watch.game().unwrap().buses[1].gain == 0.3 && gains_of(&engine, &all)[1] == 0.0
        });
        watch.set_bus_muted(world, false);
        wait_for(&mut watch, Some(&engine), |watch| {
            assert_eq!(watch.game().unwrap().buses[1].gain, 0.3);
            watch.held.is_empty()
        });
        assert_eq!(gains_of(&engine, &all), [1.0, 0.3, 1.0]);
        assert!(watch.unheard(watch.game().unwrap()).is_empty());
    }

    /// What a game says of a gain includes what its parameters do, and giving back that number would count the parameters two times.
    #[test]
    fn a_bus_that_a_parameter_drives_gets_its_own_gain_back() {
        let (engine, world, _) = engine();
        let depth = engine.create_parameter(1.0);
        let curve = arioso::Curve::linear((0.0, 1.0), (1.0, 0.5));
        engine
            .bind(depth, arioso::Target::BusGain(world), curve)
            .unwrap();
        engine.set_bus_gain(world, 0.8);
        assert_eq!(gains_of(&engine, &[world]), [0.4]);
        let mut watch = tuning(&engine);
        watch.set_bus_muted(world, true);
        wait_for(&mut watch, Some(&engine), |_| {
            gains_of(&engine, &[world]) == [0.0]
        });
        // The parameter moves while the bus is muted.
        engine.set_parameter(depth, 0.0);
        watch.set_bus_muted(world, false);
        wait_for(&mut watch, Some(&engine), |watch| watch.held.is_empty());
        let gain = gains_of(&engine, &[world])[0];
        assert!((gain - 0.8).abs() < 1.0e-4, "{gain}");
        // To mute and to take it back at once, before the game answers, changes nothing either.
        watch.set_bus_muted(world, true);
        watch.set_bus_muted(world, false);
        wait_for(&mut watch, Some(&engine), |watch| watch.held.is_empty());
        let gain = gains_of(&engine, &[world])[0];
        assert!((gain - 0.8).abs() < 1.0e-4, "{gain}");
    }

    #[test]
    fn a_bus_of_a_game_is_heard_alone_and_the_end_of_the_watch_gives_everything_back() {
        let (engine, world, creatures) = engine();
        let rain = engine.create_bus(world).unwrap();
        let music = engine.create_bus(BusId::MASTER).unwrap();
        let strings = engine.create_bus(music).unwrap();
        engine.set_bus_gain(music, 0.7);
        engine.set_bus_gain(rain, 0.25);
        let all = [BusId::MASTER, world, creatures, rain, music, strings];
        let before = gains_of(&engine, &all);
        assert_eq!(before, [1.0, 1.0, 1.0, 0.25, 0.7, 1.0]);
        let mut watch = tuning(&engine);
        // Only the first bus of each other branch has no gain, and the buses above keep theirs.
        watch.set_bus_solo(creatures, true);
        assert!(watch.is_bus_solo(creatures));
        wait_for(&mut watch, Some(&engine), |_| {
            gains_of(&engine, &all) == [1.0, 1.0, 1.0, 0.0, 0.0, 1.0]
        });
        let unheard = watch.unheard(watch.game().unwrap());
        assert_eq!(unheard, HashSet::from([rain, music, strings]));
        // Two buses can be heard alone at the same time, and a bus that is muted stays muted.
        watch.set_bus_solo(strings, true);
        watch.set_bus_muted(creatures, true);
        wait_for(&mut watch, Some(&engine), |_| {
            gains_of(&engine, &all) == [1.0, 1.0, 0.0, 0.0, 0.7, 1.0]
        });
        // A bus that the game makes later is not one of them.
        let late = engine.create_bus(BusId::MASTER).unwrap();
        wait_for(&mut watch, Some(&engine), |_| {
            gains_of(&engine, &[late]) == [0.0]
        });
        drop(watch);
        assert_eq!(gains_of(&engine, &all), before);
        assert_eq!(gains_of(&engine, &[late]), [1.0]);
    }

    #[test]
    fn nothing_is_muted_in_a_game_that_only_says_what_it_does() {
        let (engine, world, _) = engine();
        let address = engine.serve_profile("127.0.0.1:0").unwrap().to_string();
        let mut watch = Watch::start(&address);
        wait_for(&mut watch, Some(&engine), |watch| watch.game().is_some());
        watch.set_bus_muted(world, true);
        watch.set_bus_solo(world, true);
        assert!(!watch.is_bus_muted(world) && !watch.is_bus_solo(world));
        assert!(watch.held.is_empty());
    }

    #[test]
    fn what_answers_and_is_not_an_engine_is_not_a_game() {
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = other.local_addr().unwrap().to_string();
        let answering = thread::spawn(move || {
            let (mut stream, _) = other.accept().unwrap();
            let _ = stream.write_all(b"hello\n");
        });
        let mut watch = Watch::start(&address);
        wait_for(&mut watch, None, |watch| {
            matches!(watch.state(), State::Away(_))
        });
        assert_eq!(
            watch.state(),
            &State::Away(
                "not a profile: what answers is not an engine of a version that this client knows"
                    .to_owned()
            )
        );
        answering.join().unwrap();
    }

    #[test]
    fn a_game_that_answers_and_says_nothing_more_is_there_and_said_to_be_held_up() {
        let game = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = game.local_addr().unwrap().to_string();
        let (let_go, held) = std::sync::mpsc::channel::<()>();
        let answering = thread::spawn(move || {
            let (mut stream, _) = game.accept().unwrap();
            stream.write_all(b"arioso-profile 1\n").unwrap();
            // The connection is kept, and nothing more is said, until the test is over.
            let _ = held.recv();
        });
        let mut watch = Watch::start(&address);
        wait_for(&mut watch, None, |watch| watch.state() == &State::There);
        assert!(watch.game().is_none());
        let now = Instant::now();
        assert_eq!(watch.quiet_for(now), None);
        assert!(watch.quiet_for(now + Duration::from_secs(3)).is_some());
        drop(let_go);
        answering.join().unwrap();
    }

    #[test]
    fn a_watch_that_is_dropped_lets_go_of_the_game() {
        let (engine, _, _) = engine();
        let address = engine.serve_profile("127.0.0.1:0").unwrap().to_string();
        let mut watch = Watch::start(&address);
        wait_for(&mut watch, Some(&engine), |watch| watch.game().is_some());
        let stop = watch.stop.clone();
        drop(watch);
        assert!(stop.load(Ordering::Relaxed));
        // The thread that listened is gone when only one holder is left of the value that told the thread to stop.
        let started = Instant::now();
        while Arc::strong_count(&stop) > 1 {
            play(&engine);
            assert!(started.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(10));
        }
    }
}
