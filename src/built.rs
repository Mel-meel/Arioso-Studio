// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module puts a bank into an audio engine in the way that the studio needs.
//!
//! `AudioEngine::load_bank` decodes every sound of a bank each time it loads the bank.
//! A game loads a bank one time, so this is right for a game.
//! The studio loads the bank again after every change, and a change is most often a number in an event or a point of a curve.
//! To decode every sound again for this takes a long time for a large bank, and the window waits for all of this time.
//!
//! So this module decodes each sound file one time, and keeps the result (see [`Sounds`]).
//! It gives the buses, the parameters and the curves of the bank to the engine as banks with no sound in them, which the engine loads at once.
//! It makes the events itself, from the sounds that it keeps, in the same way as the engine makes them for a bank.
//! The engine also knows a sound by the place where the sound is kept, so it does not convert the sound to the rate of the device again either.
//!
//! A test of this module plays the same bank through `AudioEngine::load_bank` and through this module, and checks that the two give the same sound.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use arioso::{
    AudioEngine, Bank, BankError, BankEvent, BankId, BusId, Clip, Event, EventId, EventSound,
    NameError, StreamSound, VoiceSend, VorbisDecoder,
};

/// What tells the file of one sound from the file of another sound: its size, and a number that is computed from all of its bytes.
pub type FileKey = (usize, u64);

/// Returns what tells a file with these bytes from other files.
pub fn file_key(data: &[u8]) -> FileKey {
    let mut all = DefaultHasher::new();
    data.hash(&mut all);
    (data.len(), all.finish())
}

/// A sound file that was decoded, or opened.
pub enum Decoded {
    /// A sound that is decoded as a whole.
    Clip(Arc<Clip>),
    /// A sound that is decoded while it plays: the file is opened, and each time the sound plays, it is decoded from its start.
    Stream(VorbisDecoder),
}

impl Decoded {
    /// Reads the file of the sound with that name.
    /// `streamed` says whether the sound is decoded while it plays.
    /// The errors are the errors that `AudioEngine::load_bank` gives for the same file.
    pub fn of(name: &str, data: &[u8], streamed: bool) -> Result<Decoded, BankError> {
        let failed = |error| BankError::Sound {
            name: name.to_owned(),
            error,
        };
        let ogg = data.starts_with(b"OggS");
        if streamed {
            // Only an Ogg Vorbis file can be decoded while it plays.
            if !ogg {
                return Err(BankError::UnknownSoundFormat(name.to_owned()));
            }
            arioso::open_ogg_vorbis(data)
                .map(Decoded::Stream)
                .map_err(failed)
        } else if ogg {
            let clip = arioso::parse_ogg_vorbis(data).map_err(failed)?;
            Ok(Decoded::Clip(Arc::new(clip)))
        } else if data.starts_with(b"RIFF") {
            let clip = arioso::parse_wav(data).map_err(failed)?;
            Ok(Decoded::Clip(Arc::new(clip)))
        } else {
            Err(BankError::UnknownSoundFormat(name.to_owned()))
        }
    }

    /// Returns the sound as an event plays it.
    fn played(&self) -> EventSound {
        match self {
            Decoded::Clip(clip) => clip.clone().into(),
            Decoded::Stream(decoder) => StreamSound::from(decoder.from_start()).into(),
        }
    }
}

/// The sound files that were decoded, each one kept under what tells its file from other files, and under whether it is decoded while it plays.
/// A file is decoded one time for as long as it is kept here.
#[derive(Default)]
pub struct Sounds {
    kept: HashMap<(FileKey, bool), Decoded>,
    /// The number of files that were decoded since the start.
    decoded: usize,
}

impl Sounds {
    /// Returns the same decoded sounds for another session to use, so that this other session decodes nothing.
    /// The sounds themselves are not copied: the two sessions share them.
    pub fn copy(&self) -> Sounds {
        let kept = self.kept.iter().map(|(key, decoded)| {
            let decoded = match decoded {
                Decoded::Clip(clip) => Decoded::Clip(clip.clone()),
                Decoded::Stream(decoder) => Decoded::Stream(decoder.from_start()),
            };
            (*key, decoded)
        });
        Sounds {
            kept: kept.collect(),
            decoded: 0,
        }
    }

    /// Tells whether the file with this key is kept, decoded in this way.
    pub fn has(&self, key: FileKey, streamed: bool) -> bool {
        self.kept.contains_key(&(key, streamed))
    }

    /// Keeps a file that was decoded somewhere else.
    pub fn keep(&mut self, key: FileKey, streamed: bool, decoded: Decoded) {
        if self.kept.insert((key, streamed), decoded).is_none() {
            self.decoded += 1;
        }
    }

    /// Returns the sound of the file with this key, and decodes the file first if it is not kept yet.
    fn sound(
        &mut self,
        name: &str,
        key: FileKey,
        data: &[u8],
        streamed: bool,
    ) -> Result<EventSound, BankError> {
        if let Some(kept) = self.kept.get(&(key, streamed)) {
            return Ok(kept.played());
        }
        let decoded = Decoded::of(name, data, streamed)?;
        let played = decoded.played();
        self.keep(key, streamed, decoded);
        Ok(played)
    }

    /// Forgets every file that is not one of `used`.
    /// Each file of `used` is given with whether it is decoded while it plays.
    pub fn keep_only(&mut self, used: &[(FileKey, bool)]) {
        self.kept.retain(|kept, _| used.contains(kept));
    }

    /// Returns the number of files that were decoded since the start.
    /// A file that was found here is not counted again.
    pub fn decoded(&self) -> usize {
        self.decoded
    }

    /// Returns the files that are kept, each one with whether it is decoded while it plays.
    pub fn kept(&self) -> HashSet<(FileKey, bool)> {
        self.kept.keys().copied().collect()
    }
}

/// One sound file to read and to decode away from the caller.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wanted {
    pub file: PathBuf,
    /// The name of the sound that uses the file, for the message when the file cannot be decoded.
    pub name: String,
    /// Whether the sound is decoded while it plays.
    pub streamed: bool,
}

/// One sound file that a thread read.
pub struct Warmed {
    pub wanted: Wanted,
    pub key: FileKey,
    pub data: Vec<u8>,
    /// The sound, decoded, unless it was already kept or it cannot be decoded.
    /// A sound that cannot be decoded is left to the caller, who will find the reason when it loads the bank.
    pub decoded: Option<Decoded>,
}

/// The most threads that read sound files at the same time.
const MOST_THREADS: usize = 8;

/// The work of reading and decoding sound files on other threads, so that the caller does not wait.
/// The caller looks from time to time (see [`Warming::look`]), and takes the files when all of them are read.
pub struct Warming {
    total: usize,
    read: Vec<Warmed>,
    /// The number of files that the threads are done with, read or not.
    done: usize,
    results: Receiver<Option<Warmed>>,
}

impl Warming {
    /// Starts to read the files of `wanted`.
    /// A file that is in `kept`, decoded in the same way, is read and not decoded again.
    pub fn start(wanted: Vec<Wanted>, kept: HashSet<(FileKey, bool)>) -> Warming {
        let total = wanted.len();
        let (send, results) = channel();
        let queue = Arc::new(Mutex::new(VecDeque::from(wanted)));
        let kept = Arc::new(kept);
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get());
        for _ in 0..threads.min(MOST_THREADS).min(total) {
            let (queue, kept, send) = (queue.clone(), kept.clone(), send.clone());
            let reads = move || {
                loop {
                    let next = queue.lock().ok().and_then(|mut queue| queue.pop_front());
                    let Some(wanted) = next else { break };
                    let warmed = std::fs::read(&wanted.file).ok().map(|data| {
                        let key = file_key(&data);
                        let decoded = if kept.contains(&(key, wanted.streamed)) {
                            None
                        } else {
                            Decoded::of(&wanted.name, &data, wanted.streamed).ok()
                        };
                        Warmed {
                            wanted,
                            key,
                            data,
                            decoded,
                        }
                    });
                    // (Nobody waits for the result when the caller has given up, and this is not an error.)
                    if send.send(warmed).is_err() {
                        break;
                    }
                }
            };
            // If a thread cannot start, the other threads take its share of the files.
            let _ = std::thread::Builder::new()
                .name("arioso-studio-sounds".to_owned())
                .spawn(reads);
        }
        Warming {
            total,
            read: Vec::new(),
            done: 0,
            results,
        }
    }

    /// Takes in what the threads have read since the last look.
    /// Returns the number of files that are done, and the number of files in all.
    /// This function never waits.
    pub fn look(&mut self) -> (usize, usize) {
        loop {
            match self.results.try_recv() {
                Ok(warmed) => {
                    self.done += 1;
                    self.read.extend(warmed);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                // Every thread has ended: the files that are not done will never be.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.done = self.total;
                    break;
                }
            }
        }
        (self.done, self.total)
    }

    /// Tells whether the threads are done with every file.
    pub fn is_done(&mut self) -> bool {
        let (done, total) = self.look();
        done >= total
    }

    /// Waits until the threads are done with every file.
    /// This is for a caller that has nothing else to do in the meantime.
    pub fn wait(&mut self) {
        while !self.is_done() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Returns the files that were read.
    /// A file that could not be read is not among them.
    pub fn into_read(mut self) -> Vec<Warmed> {
        self.look();
        self.read
    }
}

/// What this module put into an engine for one bank.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    /// The bank that holds the buses and the parameters.
    structure: BankId,
    /// The bank that holds what the parameters control.
    bindings: BankId,
    /// The events of the bank, in the order of the bank.
    pub events: Vec<EventId>,
    /// For each sound of the bank, an event that plays the sound alone: one time, into the master, with the gain of the sound and nothing else.
    /// These events belong to the studio.
    /// They have no name in the engine, so no name of the bank can be the same as theirs.
    pub auditions: Vec<EventId>,
}

/// Returns the bus with that name in `engine`, where an empty name is the master.
fn bus_named(engine: &AudioEngine, name: &str) -> Result<BusId, BankError> {
    if name.is_empty() {
        return Ok(BusId::MASTER);
    }
    engine
        .find_bus(name)
        .ok_or_else(|| BankError::UnknownName(name.to_owned()))
}

/// Makes in `engine` the event that `event` describes, from the sounds of `sounds`, and gives the event its name.
/// This is what `AudioEngine::load_bank` does for an event of a bank.
fn make_event(
    engine: &AudioEngine,
    event: &BankEvent,
    sounds: &HashMap<&str, (EventSound, f32)>,
) -> Result<EventId, BankError> {
    if event.name.is_empty() {
        return Err(BankError::EmptyName);
    }
    if engine.find_event(&event.name).is_some() {
        return Err(BankError::DuplicateName(event.name.clone()));
    }
    let mut recordings = Vec::new();
    let mut sound_gains = Vec::new();
    for sound in &event.sounds {
        match sounds.get(sound.as_str()) {
            Some((sound, gain)) => {
                recordings.push(sound.clone());
                sound_gains.push(*gain);
            }
            None => return Err(BankError::UnknownName(sound.clone())),
        }
    }
    let made = Event {
        sound_gains,
        bus: bus_named(engine, &event.bus)?,
        gain: event.gain,
        gain_variation: event.gain_variation,
        pitch: event.pitch,
        pitch_variation: event.pitch_variation,
        looping: event.looping,
        loop_region: event.loop_region,
        priority: event.priority,
        limit: event.limit.map(|limit| limit as usize),
        fade_in: event.fade_in,
        fade_out: event.fade_out,
        attenuation: event.attenuation,
        send: match &event.send {
            Some((bus, gain)) => Some(VoiceSend::new(bus_named(engine, bus)?, *gain)),
            None => None,
        },
        ..Event::new(recordings)
    };
    let id = engine.create_event(made);
    match engine.name_event(id, event.name.as_str()) {
        Ok(()) => Ok(id),
        Err(error) => {
            engine.remove_event(id);
            Err(match error {
                NameError::Empty => BankError::EmptyName,
                _ => BankError::DuplicateName(event.name.clone()),
            })
        }
    }
}

/// Removes these events from `engine`, with the sounds that they play.
fn remove_events(engine: &AudioEngine, events: &[EventId]) {
    for &event in events {
        engine.stop_event(event);
        engine.remove_event(event);
    }
}

/// Puts `bank` into `engine`.
///
/// `keys` holds, for each sound of the bank, what tells its file from other files (see [`file_key`]).
/// A file that `sounds` keeps is not decoded again.
/// The engine then has the buses, the parameters, the events and the curves of the bank, under their names, as after `AudioEngine::load_bank`.
/// The errors are the errors that `AudioEngine::load_bank` gives for the same bank.
/// On an error, the engine is as it was before.
pub fn build(
    engine: &AudioEngine,
    bank: &Bank,
    keys: &[FileKey],
    sounds: &mut Sounds,
) -> Result<Built, BankError> {
    // The sounds first, as the engine does: a bank with a sound that cannot be read is refused before anything is made.
    let mut played: HashMap<&str, (EventSound, f32)> = HashMap::new();
    let mut alone = Vec::new();
    for (place, sound) in bank.sounds.iter().enumerate() {
        if sound.name.is_empty() {
            return Err(BankError::EmptyName);
        }
        if played.contains_key(sound.name.as_str()) {
            return Err(BankError::DuplicateName(sound.name.clone()));
        }
        let key = match keys.get(place) {
            Some(key) => *key,
            None => file_key(&sound.data),
        };
        let one = sounds.sound(&sound.name, key, &sound.data, sound.streamed)?;
        alone.push((one.clone(), sound.gain));
        played.insert(sound.name.as_str(), (one, sound.gain));
    }

    let structure = engine.load_bank(&Bank {
        buses: bank.buses.clone(),
        parameters: bank.parameters.clone(),
        ..Bank::default()
    })?;
    let mut events = Vec::new();
    for event in &bank.events {
        match make_event(engine, event, &played) {
            Ok(id) => events.push(id),
            Err(error) => {
                remove_events(engine, &events);
                engine.unload_bank(structure);
                return Err(error);
            }
        }
    }
    let bindings = engine.load_bank(&Bank {
        bindings: bank.bindings.clone(),
        ..Bank::default()
    });
    let bindings = match bindings {
        Ok(bindings) => bindings,
        Err(error) => {
            remove_events(engine, &events);
            engine.unload_bank(structure);
            return Err(error);
        }
    };
    let auditions = alone
        .into_iter()
        .map(|(sound, gain)| {
            engine.create_event(Event {
                sound_gains: vec![gain],
                ..Event::new([sound])
            })
        })
        .collect();
    Ok(Built {
        structure,
        bindings,
        events,
        auditions,
    })
}

/// Removes from `engine` everything that [`build`] put there.
/// The sounds that play stop.
pub fn take_down(engine: &AudioEngine, built: &Built) {
    engine.unload_bank(built.bindings);
    remove_events(engine, &built.events);
    remove_events(engine, &built.auditions);
    engine.unload_bank(built.structure);
}

#[cfg(test)]
mod tests {
    use super::*;
    use arioso::{VoicePosition, encode_wav};

    const RATE: u32 = 48_000;

    /// A bank that uses most of what a bank can say.
    const TEXT: &str = r#"Bank(
    sounds: [
        Sound(name: "tone", file: "tone.wav"),
        Sound(name: "low", file: "low.wav"),
        Sound(name: "song", file: "song.ogg", streamed: true),
        Sound(name: "chirp", file: "song.ogg"),
    ],
    buses: [
        Bus(
            name: "world",
            gain: 0.8,
            effects: [Filter(kind: LowPass, frequency: 4000.0), Limiter(ceiling_db: -1.0)],
            sends: [Send(to: "room", gain: 0.3)],
        ),
        Bus(name: "creatures", output: "world", voice_limit: 8),
        Bus(name: "room", effects: [Reverb(decay: 1.5, dry: 0.0, wet: 1.0)]),
    ],
    parameters: [Parameter(name: "depth", value: 0.5), Parameter(name: "fear", value: 1.0)],
    events: [
        Event(name: "call", sounds: ["tone"], bus: "creatures", gain: 0.6, pitch: 1.5, limit: 3, priority: Low),
        Event(name: "hum", sounds: ["low"], looping: true, loop_start: 0.1, loop_end: 0.25, fade_in: 0.05, fade_out: 0.1),
        Event(
            name: "far",
            sounds: ["tone"],
            bus: "world",
            attenuation: Attenuation(min_distance: 2.0, max_distance: 40.0),
            send: Send(to: "room", gain: 0.5),
        ),
        Event(name: "music", sounds: ["song"]),
        Event(name: "bird", sounds: ["chirp"], bus: "creatures"),
    ],
    bindings: [
        Binding(parameter: "depth", target: BusGain("world"), curve: [(0.0, 1.0), (1.0, 0.5)]),
        Binding(
            parameter: "depth",
            target: EffectSetting(bus: "world", effect: 0, setting: FilterFrequency),
            curve: [(0.0, 8000.0), (1.0, 500.0)],
        ),
        Binding(parameter: "fear", target: EventPitch("call"), curve: [(0.0, 1.0), (1.0, 1.2)]),
        Binding(parameter: "fear", target: EventGain("hum"), curve: [(0.0, 0.2), (1.0, 0.9)]),
    ],
)"#;

    fn wave(step: f32) -> Vec<u8> {
        encode_wav(&Clip {
            samples: (0..12_000).map(|i| (i as f32 * step).sin() * 0.5).collect(),
            sample_rate: 24_000,
            channels: 1,
        })
    }

    fn file(name: &str) -> Vec<u8> {
        match name {
            "tone.wav" => wave(0.11),
            "low.wav" => wave(0.02),
            _ => include_bytes!("../tests/fixtures/mono_8k_libvorbis_q2.ogg").to_vec(),
        }
    }

    fn bank(text: &str) -> Bank {
        Bank::from_description(text, |name| Ok(file(name))).unwrap()
    }

    fn keys(bank: &Bank) -> Vec<FileKey> {
        bank.sounds
            .iter()
            .map(|sound| file_key(&sound.data))
            .collect()
    }

    /// Plays the event with that name in `engine` from a place, and returns the sound of the next half second.
    fn heard(engine: &AudioEngine, name: &str) -> Vec<f32> {
        let event = engine.find_event(name).unwrap();
        engine.post_event(event, VoicePosition::Spatial([5.0, 3.0, 0.0].into()));
        let mut sound = vec![0.0; RATE as usize];
        engine.render(&mut sound);
        engine.stop_event(event);
        // The end of what was stopped, and of what the room still gives.
        let mut after = vec![0.0; 4 * RATE as usize];
        engine.render(&mut after);
        sound
    }

    #[test]
    fn a_bank_that_is_built_here_sounds_as_a_bank_that_the_engine_loads() {
        let bank = bank(TEXT);
        let loaded = AudioEngine::offline(RATE);
        loaded.load_bank(&bank).unwrap();
        let built = AudioEngine::offline(RATE);
        let mut sounds = Sounds::default();
        let made = build(&built, &bank, &keys(&bank), &mut sounds).unwrap();
        assert_eq!(made.events.len(), 5);
        assert_eq!(made.auditions.len(), 4);

        // The same things have the same names.
        for name in ["world", "creatures", "room"] {
            assert!(loaded.find_bus(name).is_some() && built.find_bus(name).is_some());
        }
        for name in ["depth", "fear"] {
            let (a, b) = (loaded.find_parameter(name), built.find_parameter(name));
            assert_eq!(
                loaded.parameter(a.unwrap()),
                built.parameter(b.unwrap()),
                "{name}"
            );
        }
        for (event, id) in bank.events.iter().zip(&made.events) {
            assert_eq!(built.find_event(&event.name), Some(*id));
        }
        // The two engines have the same buses, with the same gains and the same effects.
        let (a, b) = (loaded.profile(), built.profile());
        assert_eq!(a.buses.len(), b.buses.len());
        for (a, b) in a.buses.iter().zip(&b.buses) {
            assert_eq!((&a.name, a.gain), (&b.name, b.gain));
            let kinds = |bus: &arioso::BusProfile| -> Vec<String> {
                bus.effects
                    .iter()
                    .map(|effect| format!("{:?}", effect.kind))
                    .collect()
            };
            assert_eq!(kinds(a), kinds(b));
        }

        // Each event sounds the same, sample for sample, also after a parameter has moved what it controls.
        for round in 0..2 {
            for name in ["call", "hum", "far", "bird"] {
                let (a, b) = (heard(&loaded, name), heard(&built, name));
                assert!(
                    a.iter().any(|sample| sample.abs() > 0.01),
                    "{name} is silent"
                );
                assert!(a == b, "{name} differs in round {round}");
            }
            for engine in [&loaded, &built] {
                let depth = engine.find_parameter("depth").unwrap();
                engine.set_parameter(depth, 0.9);
                let fear = engine.find_parameter("fear").unwrap();
                engine.set_parameter(fear, 0.25);
            }
        }
        // An event of a sound that is decoded while it plays is there, and it plays.
        // (Such a sound is decoded on a thread of its own, so its samples do not arrive at the same moment in the two engines.)
        let music = built.find_event("music").unwrap();
        built.post_event(music, VoicePosition::Fixed);
        assert_eq!(
            built
                .profile()
                .events
                .iter()
                .filter(|event| event.instances > 0)
                .count(),
            1
        );
    }

    #[test]
    fn a_sound_file_is_decoded_one_time_for_as_long_as_it_is_kept() {
        let bank = bank(TEXT);
        let engine = AudioEngine::offline(RATE);
        let mut sounds = Sounds::default();
        let keys = keys(&bank);
        let first = build(&engine, &bank, &keys, &mut sounds).unwrap();
        // Four sounds, and three files: the song is decoded in two ways.
        assert_eq!(sounds.decoded(), 4);
        assert!(sounds.has(keys[0], false) && !sounds.has(keys[0], true));
        assert!(sounds.has(keys[2], true) && sounds.has(keys[3], false));
        assert_eq!(keys[2], keys[3]);

        // The bank is built again, after a change that is not a change of a sound: nothing is decoded.
        take_down(&engine, &first);
        assert!(engine.find_event("call").is_none() && engine.find_bus("world").is_none());
        assert_eq!(engine.profile().buses.len(), 1);
        let mut changed = bank.clone();
        changed.events[0].gain = 0.25;
        changed.bindings.pop();
        let second = build(&engine, &changed, &keys, &mut sounds).unwrap();
        assert_eq!(sounds.decoded(), 4);
        assert_ne!(first, second);
        assert!(
            heard(&engine, "call")
                .iter()
                .any(|sample| sample.abs() > 0.01)
        );

        // A file that is no longer used is forgotten, and decoded again if it comes back.
        take_down(&engine, &second);
        sounds.keep_only(&[(keys[0], false)]);
        assert!(sounds.has(keys[0], false) && !sounds.has(keys[1], false));
        build(&engine, &bank, &keys, &mut sounds).unwrap();
        assert_eq!(sounds.decoded(), 7);
        // Without the keys, the files are told apart by their bytes, with the same result.
        let other = AudioEngine::offline(RATE);
        build(&other, &bank, &[], &mut sounds).unwrap();
        assert_eq!(sounds.decoded(), 7);
    }

    #[test]
    fn sound_files_are_read_and_decoded_away_from_the_caller() {
        let folder =
            std::env::temp_dir().join(format!("arioso-studio-{}-warm", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["tone.wav", "low.wav", "song.ogg"] {
            std::fs::write(folder.join(name), file(name)).unwrap();
        }
        std::fs::write(folder.join("text.wav"), b"this is a text").unwrap();
        let wanted = |name: &str, streamed: bool| Wanted {
            file: folder.join(name),
            name: name.to_owned(),
            streamed,
        };
        // The low sound is already kept, so it is read and not decoded again.
        let low = file_key(&file("low.wav"));
        let kept = HashSet::from([(low, false)]);
        let all = vec![
            wanted("tone.wav", false),
            wanted("low.wav", false),
            wanted("song.ogg", true),
            wanted("song.ogg", false),
            wanted("text.wav", false),
            wanted("no such file.wav", false),
        ];
        let mut warming = Warming::start(all, kept);
        assert_eq!(warming.look().1, 6);
        warming.wait();
        assert_eq!(warming.look(), (6, 6));
        assert!(warming.is_done());
        let mut read = warming.into_read();
        read.sort_by_key(|warmed| (warmed.wanted.name.clone(), warmed.wanted.streamed));
        let said: Vec<(&str, bool, bool)> = read
            .iter()
            .map(|warmed| {
                (
                    warmed.wanted.name.as_str(),
                    warmed.wanted.streamed,
                    warmed.decoded.is_some(),
                )
            })
            .collect();
        // The file that is not there is not among them, and the file that is not a sound is read and not decoded.
        assert_eq!(
            said,
            [
                ("low.wav", false, false),
                ("song.ogg", false, true),
                ("song.ogg", true, true),
                ("text.wav", false, false),
                ("tone.wav", false, true),
            ]
        );
        for warmed in &read {
            let name = warmed.wanted.file.file_name().unwrap().to_str().unwrap();
            assert_eq!(warmed.data, std::fs::read(folder.join(name)).unwrap());
            assert_eq!(warmed.key, file_key(&warmed.data));
        }
        assert!(matches!(read[1].decoded, Some(Decoded::Clip(_))));
        assert!(matches!(read[2].decoded, Some(Decoded::Stream(_))));
        // No file to read is no work.
        let mut nothing = Warming::start(Vec::new(), HashSet::new());
        assert!(nothing.is_done());
        assert!(nothing.into_read().is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_sound_is_heard_with_its_own_gain_alone_and_in_an_event() {
        let quieter = r#"file: "tone.wav", gain: 0.5"#;
        let text = TEXT.replacen(r#"file: "tone.wav""#, quieter, 1);
        assert_ne!(text, TEXT);
        let mut bank = bank(&text);
        bank.events = vec![BankEvent::new("only", ["tone"])];
        bank.bindings.clear();
        let engine = AudioEngine::offline(RATE);
        let built = build(&engine, &bank, &keys(&bank), &mut Sounds::default()).unwrap();
        for event in [built.auditions[0], built.events[0]] {
            engine.post_event(event, VoicePosition::Fixed);
            let mut sound = vec![0.0; 9600];
            engine.render(&mut sound);
            let loudest = sound.iter().fold(0.0_f32, |most, s| most.max(s.abs()));
            // The recording goes up to a half.
            assert!((loudest - 0.25).abs() < 0.01, "{loudest}");
            engine.stop_event(event);
            engine.render(&mut vec![0.0; 9600]);
        }
    }

    #[test]
    fn a_bank_that_the_engine_would_refuse_is_refused_in_the_same_way() {
        let right = bank(TEXT);
        let wrong: [(&str, &str); 7] = [
            // A bus that is not there, for an event and for what an event sends.
            (
                r#"bus: "creatures", gain: 0.6"#,
                r#"bus: "cretures", gain: 0.6"#,
            ),
            (
                r#"send: Send(to: "room", gain: 0.5)"#,
                r#"send: Send(to: "rom", gain: 0.5)"#,
            ),
            // A sound that is not there.
            (r#"sounds: ["low"]"#, r#"sounds: ["lo"]"#),
            // Two events, and two sounds, with the same name.
            (r#"Event(name: "bird""#, r#"Event(name: "call""#),
            (r#"Sound(name: "low""#, r#"Sound(name: "tone""#),
            // A parameter that controls something that is not there.
            (r#"EventPitch("call")"#, r#"EventPitch("cal")"#),
            // A file that is not Ogg Vorbis cannot be decoded while it plays.
            (
                r#"file: "song.ogg", streamed: true"#,
                r#"file: "tone.wav", streamed: true"#,
            ),
        ];
        for (old, new) in wrong {
            assert_eq!(TEXT.matches(old).count(), 1, "{old}");
            let bank = bank(&TEXT.replace(old, new));
            let loaded = AudioEngine::offline(RATE).load_bank(&bank).unwrap_err();
            let engine = AudioEngine::offline(RATE);
            let mut sounds = Sounds::default();
            let built = build(&engine, &bank, &keys(&bank), &mut sounds).unwrap_err();
            assert_eq!(built, loaded, "{new}");
            // Nothing is left in the engine, and the right bank can be built after that.
            let profile = engine.profile();
            assert_eq!(
                (profile.buses.len(), profile.parameters.len()),
                (1, 0),
                "{new}"
            );
            assert!(engine.find_event("call").is_none() && engine.find_event("hum").is_none());
            build(&engine, &right, &keys(&right), &mut sounds).unwrap();
        }
        // A file that is not a sound, and an event with no name.
        let mut bad = right.clone();
        bad.sounds[1].data = b"this is a text".to_vec();
        let mut unnamed = right.clone();
        unnamed.events[2].name.clear();
        for bank in [bad, unnamed] {
            let loaded = AudioEngine::offline(RATE).load_bank(&bank).unwrap_err();
            let engine = AudioEngine::offline(RATE);
            let built = build(&engine, &bank, &keys(&bank), &mut Sounds::default()).unwrap_err();
            assert_eq!(built, loaded);
            assert_eq!(engine.profile().buses.len(), 1);
        }
    }

    #[test]
    fn the_events_that_play_a_sound_as_it_is_have_no_name() {
        // An event of the bank has the name of a sound, and another has a name that starts with a mark.
        let text = TEXT
            .replace(r#"Event(name: "bird""#, "Event(name: \"tone\"")
            .replace(r#"Event(name: "music""#, "Event(name: \"\u{1}tone\"");
        let bank = bank(&text);
        let engine = AudioEngine::offline(RATE);
        let built = build(&engine, &bank, &keys(&bank), &mut Sounds::default()).unwrap();
        // The events of the bank are found by their names, and they are not the events that play a sound as it is.
        for (event, id) in bank.events.iter().zip(&built.events) {
            assert_eq!(engine.find_event(&event.name), Some(*id));
            assert!(!built.auditions.contains(id));
        }
        // The first sound plays as it is: into the master, at full gain, wherever the bank puts the events of this sound.
        engine.post_event(built.auditions[0], VoicePosition::Fixed);
        let mut sound = vec![0.0; 9600];
        engine.render(&mut sound);
        let loudest = sound
            .iter()
            .fold(0.0_f32, |most, sample| most.max(sample.abs()));
        assert!((loudest - 0.5).abs() < 0.01, "{loudest}");
        assert_eq!(engine.active_voice_count(), 1);
        // Everything goes when the bank is taken down.
        take_down(&engine, &built);
        engine.render(&mut sound);
        assert_eq!(engine.active_voice_count(), 0);
        engine.post_event(built.auditions[0], VoicePosition::Fixed);
        engine.render(&mut sound);
        assert_eq!(engine.active_voice_count(), 0);
        assert!(sound.iter().all(|sample| *sample == 0.0));
    }
}
