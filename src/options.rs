// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! The options that the studio starts with: what its command line says.

use std::path::PathBuf;

use crate::forms::Item;
use crate::language::{self, tr};
use crate::say;
use crate::session::{FASTEST_PASS, FASTEST_SOUND, SLOWEST_SOUND};
use crate::watch;

/// Returns the text that explains how to use the studio.
/// The studio shows this text to a user who asks for it, or who makes a mistake on the command line.
pub fn usage() -> String {
    // Translators: in the texts of the options, the words start at column 24 and no line is longer than 72 letters.
    // The names of the options stay as they are.
    [
        tr("\
usage: arioso-studio [options] [file]

The file is the description of a sound bank (.ron).
The studio shows the buses, the events, the parameters and the sounds of the bank.
You can play the events, move the parameters and change the bank.
The studio shows what the audio engine does with the bank.
When another program changes the file, the studio reads the file again.

The file can also be the history of a game (.profiles).
The studio writes such a file, and `arioso-profile --record` also writes one.
The studio then shows the game as it was at each moment of the history.
"),
        "\n",
        tr("options:"),
        "\n",
        tr(
            "  --new                create a new bank with nothing in it, and write
                       the bank to the file; the file must not exist yet",
        ),
        "\n",
        tr("  --volume <0 to 1>    the volume at the start (1 if not given)"),
        "\n",
        tr(
            "  --silent             use no output device: you hear nothing, and the
                       studio shows everything in the same way",
        ),
        "\n",
        tr("  --light              use a light window, and not the dark window"),
        "\n",
        tr(
            "  --language <code>    the language of the studio: en for English, or fr for
                       French; without this option, it is the language of
                       the system",
        ),
        "\n",
        tr(
            "  --play <event>       play this event at the start; this option can be
                       given many times",
        ),
        "\n",
        tr(
            "  --hear <sound>       play this sound alone at the start, without an
                       event; this option can be given many times",
        ),
        "\n",
        tr(
            "  --pause <bus>        make this bus wait at the start, with the sounds
                       that play into it (master for the master); this
                       option can be given many times",
        ),
        "\n",
        tr(
            "  --mute <bus>         mute this bus at the start (master for the
                       master); this option can be given many times",
        ),
        "\n",
        tr(
            "  --solo <bus>         hear only the sounds of this bus at the start;
                       this option can be given many times",
        ),
        "\n",
        tr(
            "  --find <words>       show only the events, the parameters and the
                       sounds that say these words, at the start",
        ),
        "\n",
        tr(
            "  --at <right>,<ahead> the place of the source at the start: the
                       distance to the right of the middle of the plan,
                       then the distance toward the top of the plan",
        ),
        "\n",
        tr("  --source <right>,<ahead>
                       one more source at this place, in addition to the
                       first source; this option can be given many times"),
        "\n",
        tr("  --listener <right>,<ahead>
                       the place of the listener at the start, given in
                       the same way; without this option, the listener
                       is in the middle of the plan"),
        "\n",
        tr(
            "  --facing <degrees>   the direction that the listener faces at the
                       start: 0 is the top of the plan, 90 is the right
                       of the plan, and -90 is the left of the plan",
        ),
        "\n",
        tr(
            "  --zoom <distance>    show the plan up to this distance from its
                       middle only, to see better what is there",
        ),
        "\n",
        tr(
            "  --passing <speed>    the source moves past the listener by itself, at
                       this speed in units of the bank per second (1 to
                       1000); a sound from the source has a higher pitch
                       when the source comes nearer, and a lower pitch
                       when the source goes away",
        ),
        "\n",
        tr("  --speed-of-sound <speed>
                       the speed of sound, in units of the bank per
                       second (1 to 1000000); without this option, it
                       is 343, as in an engine that was told nothing"),
        "\n",
        tr(
            "  --edit <what>        open this item at the start, ready to be changed:
                       bus:world, event:call, parameter:depth,
                       sound:step_1, or effect:world:0 for the first
                       effect of a bus",
        ),
        "\n",
        tr(
            "  --watch <address>    watch a running game at this address; a game uses
                       127.0.0.1:7979 if it was not given another
                       address",
        ),
        "\n",
        tr(
            "  --record <wav>       record what the studio plays from its start, write
                       it to this file after a short time, then quit",
        ),
        "\n",
        tr(
            "  --screenshot <png>   write a picture of the window to this file after
                       a short time, then quit",
        ),
        "\n",
        tr("  --after <seconds>    the length of this short time (1.5 if not given)"),
        "\n",
        tr("  --help               show this text"),
        "\n",
    ]
    .concat()
}

/// The options that the studio starts with.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// The description to open, if the studio starts with a description.
    pub description: Option<PathBuf>,
    /// Tells whether this description is a new description to start, and not a description that already exists.
    pub new: bool,
    /// The volume at the start: the gain of the master, from 0 to 1.
    pub volume: f32,
    /// Tells whether the studio runs without an output device.
    pub silent: bool,
    /// Tells whether the window is light.
    /// The window is dark unless this option is given.
    pub light: bool,
    /// The names of the events to play when the description is open.
    pub play: Vec<String>,
    /// The names of the sounds to play as they are when the description is open.
    pub hear: Vec<String>,
    /// The names of the buses that wait when the description is open.
    pub pause: Vec<String>,
    /// The names of the buses that are muted when the description is open.
    pub mute: Vec<String>,
    /// The names of the buses that are heard alone when the description is open.
    pub solo: Vec<String>,
    /// The words that the lists of the bank are searched for when the description is open, if there are such words.
    pub find: Option<String>,
    /// The place where the source starts, if this place is not the place of the listener.
    /// The two numbers say how far the source is to the right of the listener, and how far ahead.
    pub at: Option<(f32, f32)>,
    /// The speed at which the source moves past the listener by itself, if the source does this.
    pub passing: Option<f32>,
    /// The speed of sound, if it was given.
    pub speed_of_sound: Option<f32>,
    /// The distance from the middle of the plan up to which the plan is shown, if it was given.
    pub zoom: Option<f32>,
    /// The places of the sources that the plan has at the start in addition to its first source.
    pub sources: Vec<(f32, f32)>,
    /// The place of the listener at the start, if it was given: to the right of the middle of the plan, and toward its top.
    pub listener: Option<(f32, f32)>,
    /// The direction that the listener faces at the start, in degrees, if it was given.
    pub facing: Option<f32>,
    /// The item that is open for changes at the start, if there is one.
    pub edit: Option<Item>,
    /// The place where the studio can look into a game that is running, if there is such a game.
    pub watch: Option<String>,
    /// The path where the studio writes what it played from its start, as a WAV file, before it exits.
    /// With this option, the studio does not stay open.
    pub record: Option<PathBuf>,
    /// The path where the studio draws the window before it exits.
    /// With this option, the studio does not stay open.
    pub screenshot: Option<PathBuf>,
    /// The time that the studio runs by itself before it draws the window, in seconds.
    pub after: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            description: None,
            new: false,
            volume: 1.0,
            silent: false,
            light: false,
            play: Vec::new(),
            hear: Vec::new(),
            pause: Vec::new(),
            mute: Vec::new(),
            solo: Vec::new(),
            find: None,
            at: None,
            passing: None,
            speed_of_sound: None,
            zoom: None,
            sources: Vec::new(),
            listener: None,
            facing: None,
            edit: None,
            watch: None,
            record: None,
            screenshot: None,
            after: 1.5,
        }
    }
}

/// What a command line asks for.
// (The two cases differ much in size, and this costs nothing, because a program makes only one of these values.)
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// To run the studio with these options.
    Run(Options),
    /// To show how the studio is used.
    Help,
}

impl Options {
    /// Returns what `arguments` ask for, or a message that says what is wrong with them.
    /// The arguments are the command line without the name of the program.
    pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Asked, String> {
        let mut options = Options::default();
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            let mut value = |of: &str| {
                arguments
                    .next()
                    .ok_or_else(|| say!("{of} needs a value after it", of))
            };
            match argument.as_str() {
                "--help" | "-h" => return Ok(Asked::Help),
                // The language is chosen before the other options are read, so that it is also the language of what is said about them (see `language_asked`).
                "--language" => {
                    let given = value("--language")?;
                    if language::known(&given).is_none() {
                        let codes: Vec<&str> = language::all().collect();
                        return Err(say!(
                            "{given} is not a language that the studio speaks: give {codes}",
                            given,
                            codes = codes.join(", ")
                        ));
                    }
                }
                "--silent" => options.silent = true,
                "--light" => options.light = true,
                "--new" => options.new = true,
                "--volume" => {
                    let given = value("--volume")?;
                    options.volume = given
                        .parse()
                        .ok()
                        .filter(|volume| (0.0..=1.0).contains(volume))
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid volume: give a number from 0 to 1",
                                given
                            )
                        })?;
                }
                "--play" => options.play.push(value("--play")?),
                "--hear" => options.hear.push(value("--hear")?),
                "--pause" => options.pause.push(value("--pause")?),
                "--mute" => options.mute.push(value("--mute")?),
                "--solo" => options.solo.push(value("--solo")?),
                "--find" => options.find = Some(value("--find")?),
                "--at" => {
                    let given = value("--at")?;
                    let number =
                        |text: &str| text.trim().parse().ok().filter(|n: &f32| n.is_finite());
                    options.at = given
                        .split_once(',')
                        .and_then(|(right, ahead)| Some((number(right)?, number(ahead)?)))
                        .map(Some)
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid place: give two numbers, for example \
                                  3,-1.5",
                                given
                            )
                        })?;
                }
                "--source" => {
                    let given = value("--source")?;
                    let number =
                        |text: &str| text.trim().parse().ok().filter(|n: &f32| n.is_finite());
                    let place = given
                        .split_once(',')
                        .and_then(|(right, ahead)| Some((number(right)?, number(ahead)?)))
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid place: give two numbers, for example \
                                  3,-1.5",
                                given
                            )
                        })?;
                    options.sources.push(place);
                }
                "--listener" => {
                    let given = value("--listener")?;
                    let number =
                        |text: &str| text.trim().parse().ok().filter(|n: &f32| n.is_finite());
                    options.listener = given
                        .split_once(',')
                        .and_then(|(right, ahead)| Some((number(right)?, number(ahead)?)))
                        .map(Some)
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid place: give two numbers, for example \
                                  3,-1.5",
                                given
                            )
                        })?;
                }
                "--facing" => {
                    let given = value("--facing")?;
                    options.facing = given
                        .trim()
                        .parse()
                        .ok()
                        .filter(|degrees: &f32| degrees.is_finite())
                        .map(Some)
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid direction: give a number of degrees, for \
                                 example 90",
                                given
                            )
                        })?;
                }
                "--zoom" => {
                    let given = value("--zoom")?;
                    options.zoom = given
                        .parse()
                        .ok()
                        .filter(|distance: &f32| distance.is_finite() && *distance > 0.0)
                        .map(Some)
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid distance: give a number above 0",
                                given
                            )
                        })?;
                }
                "--speed-of-sound" => {
                    let given = value("--speed-of-sound")?;
                    options.speed_of_sound = given
                        .parse()
                        .ok()
                        .filter(|speed| (SLOWEST_SOUND..=FASTEST_SOUND).contains(speed))
                        .map(Some)
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid speed of sound: give a number from 1 to \
                                 1000000",
                                given
                            )
                        })?;
                }
                "--passing" => {
                    let given = value("--passing")?;
                    options.passing = given
                        .parse()
                        .ok()
                        .filter(|speed| (1.0..=FASTEST_PASS).contains(speed))
                        .map(Some)
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid speed: give a number from 1 to 1000",
                                given
                            )
                        })?;
                }
                "--edit" => {
                    let given = value("--edit")?;
                    options.edit = Some(item(&given).ok_or_else(|| {
                        say!(
                            "{given} does not name an item to change: give bus:<name>, \
                             event:<name>, parameter:<name>, sound:<name> or \
                             effect:<bus>:<number>",
                            given
                        )
                    })?);
                }
                "--watch" => {
                    let given = value("--watch")?;
                    options.watch =
                        Some(watch::address(&given).ok_or_else(|| watch::not_an_address(&given))?);
                }
                "--record" => options.record = Some(value("--record")?.into()),
                "--screenshot" => options.screenshot = Some(value("--screenshot")?.into()),
                "--after" => {
                    let given = value("--after")?;
                    options.after = given
                        .parse()
                        .ok()
                        .filter(|seconds| (0.0..=3600.0).contains(seconds))
                        .ok_or_else(|| {
                            say!(
                                "{given} is not a valid time to wait: give a number of seconds, \
                                 at most 3600",
                                given
                            )
                        })?;
                }
                other if other.starts_with('-') && other.len() > 1 => {
                    return Err(say!("{other} is not a known option", other));
                }
                _ if options.description.is_some() => {
                    return Err(tr("give only one description file").to_owned());
                }
                _ => options.description = Some(argument.into()),
            }
        }
        if options.description.is_none() && options.new {
            return Err(tr("--new needs the name of the file to create").to_owned());
        }
        if options.description.is_none() && !options.play.is_empty() {
            return Err(needs_a_file("--play"));
        }
        if options.description.is_none() && !options.hear.is_empty() {
            return Err(needs_a_file("--hear"));
        }
        for (option, buses) in [
            ("--pause", &options.pause),
            ("--mute", &options.mute),
            ("--solo", &options.solo),
        ] {
            if options.description.is_none() && !buses.is_empty() {
                return Err(needs_a_file(option));
            }
        }
        if options.description.is_none() && options.find.is_some() {
            return Err(needs_a_file("--find"));
        }
        if options.description.is_none() && options.edit.is_some() {
            return Err(needs_a_file("--edit"));
        }
        Ok(Asked::Run(options))
    }
}

/// Returns the code of the language that these arguments ask for with `--language`, if the studio speaks this language.
pub fn language_asked(arguments: &[String]) -> Option<&'static str> {
    let place = arguments
        .iter()
        .position(|argument| argument == "--language")?;
    language::known(arguments.get(place + 1)?)
}

/// The message to show when `option` is given without the description that it needs.
fn needs_a_file(option: &str) -> String {
    say!("{option} needs a description file", option)
}

/// Returns the item that `given` names.
/// The text is a kind of thing, a colon, and the name of the thing.
/// An effect is named by its bus and its position among the effects of this bus.
fn item(given: &str) -> Option<Item> {
    let (kind, name) = given.split_once(':')?;
    if name.is_empty() {
        return None;
    }
    match kind {
        "bus" => Some(Item::Bus(name.to_owned())),
        "event" => Some(Item::Event(name.to_owned())),
        "parameter" => Some(Item::Parameter(name.to_owned())),
        "sound" => Some(Item::Sound(name.to_owned())),
        "effect" => {
            // Split at the last colon, because the name of a bus can contain a colon.
            let (bus, index) = name.rsplit_once(':')?;
            let index = index.parse().ok()?;
            (!bus.is_empty()).then(|| Item::Effect {
                bus: bus.to_owned(),
                index,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &[&str]) -> Result<Asked, String> {
        Options::parse(line.iter().map(|&argument| argument.to_owned()))
    }

    fn run(line: &[&str]) -> Options {
        match parse(line) {
            Ok(Asked::Run(options)) => options,
            other => panic!("{line:?}: {other:?}"),
        }
    }

    #[test]
    fn a_command_line_says_what_to_start_with() {
        assert_eq!(run(&[]), Options::default());
        assert_eq!(Options::default().volume, 1.0);
        assert_eq!(
            run(&["demo.ron"]).description,
            Some(PathBuf::from("demo.ron"))
        );
        let all = run(&[
            "--volume",
            "0.25",
            "--play",
            "music",
            "a bank.ron",
            "--silent",
            "--play",
            "call",
            "--screenshot",
            "window.png",
            "--record",
            "take.wav",
        ]);
        assert_eq!(
            all,
            Options {
                description: Some(PathBuf::from("a bank.ron")),
                new: false,
                volume: 0.25,
                silent: true,
                light: false,
                play: vec!["music".to_owned(), "call".to_owned()],
                hear: Vec::new(),
                pause: Vec::new(),
                mute: Vec::new(),
                solo: Vec::new(),
                find: None,
                at: None,
                passing: None,
                speed_of_sound: None,
                zoom: None,
                sources: Vec::new(),
                listener: None,
                facing: None,
                edit: None,
                watch: None,
                record: Some(PathBuf::from("take.wav")),
                screenshot: Some(PathBuf::from("window.png")),
                after: 1.5,
            }
        );
        for line in [&["--new", "a.ron"][..], &["a.ron", "--new"]] {
            let new = run(line);
            assert!(new.new, "{line:?}");
            assert_eq!(new.description, Some(PathBuf::from("a.ron")));
        }
        assert_eq!(run(&["--at", "3,-1.5"]).at, Some((3.0, -1.5)));
        assert_eq!(run(&["--at", " -20 , 0 "]).at, Some((-20.0, 0.0)));
        assert_eq!(run(&["--at", "1,2", "--at", "0,0"]).at, Some((0.0, 0.0)));
        assert!(run(&["--light"]).light && !run(&["--silent"]).light);
        assert_eq!(
            run(&["--source", "3,-1.5", "--at", "1,1", "--source", "0,9"]).sources,
            [(3.0, -1.5), (0.0, 9.0)]
        );
        assert!(run(&["--at", "1,1"]).sources.is_empty());
        assert_eq!(run(&["--listener", "3,-1.5"]).listener, Some((3.0, -1.5)));
        assert_eq!(run(&["--listener", " 0 , 9 "]).listener, Some((0.0, 9.0)));
        assert_eq!(run(&["--at", "3,-1.5"]).listener, None);
        assert_eq!(run(&["--facing", "90"]).facing, Some(90.0));
        assert_eq!(run(&["--facing", "-45.5"]).facing, Some(-45.5));
        assert_eq!(run(&["--facing", "270"]).facing, Some(270.0));
        assert_eq!(run(&["--listener", "3,-1.5"]).facing, None);
        assert_eq!(run(&["--zoom", "60"]).zoom, Some(60.0));
        assert_eq!(run(&["--zoom", "0.5", "--at", "0,9"]).zoom, Some(0.5));
        assert_eq!(run(&["--at", "0,9"]).zoom, None);
        assert_eq!(
            run(&["--speed-of-sound", "34300"]).speed_of_sound,
            Some(34300.0)
        );
        assert_eq!(run(&["--speed-of-sound", "1"]).speed_of_sound, Some(1.0));
        assert_eq!(
            run(&["--speed-of-sound", "1000000"]).speed_of_sound,
            Some(1e6)
        );
        assert_eq!(run(&["--passing", "30"]).speed_of_sound, None);
        assert_eq!(run(&["--passing", "30"]).passing, Some(30.0));
        assert_eq!(run(&["--passing", "1"]).passing, Some(1.0));
        assert_eq!(run(&["--passing", "1000"]).passing, Some(1000.0));
        assert_eq!(run(&["--passing", "2.5", "--at", "0,9"]).passing, Some(2.5));
        assert_eq!(FASTEST_PASS, 1000.0);
        for (given, is) in [
            ("bus:world", Item::Bus("world".to_owned())),
            ("event:call", Item::Event("call".to_owned())),
            ("parameter:depth", Item::Parameter("depth".to_owned())),
            ("sound:step_1", Item::Sound("step_1".to_owned())),
            ("event:a:b", Item::Event("a:b".to_owned())),
            (
                "effect:world:0",
                Item::Effect {
                    bus: "world".to_owned(),
                    index: 0,
                },
            ),
            (
                "effect:a:b:12",
                Item::Effect {
                    bus: "a:b".to_owned(),
                    index: 12,
                },
            ),
        ] {
            assert_eq!(
                run(&["demo.ron", "--edit", given]).edit,
                Some(is),
                "{given}"
            );
        }
        assert_eq!(
            run(&["--watch", "127.0.0.1:7979"]).watch.as_deref(),
            Some("127.0.0.1:7979")
        );
        let both = run(&["demo.ron", "--watch", " box:80 "]);
        assert_eq!(both.watch.as_deref(), Some("box:80"));
        assert_eq!(both.description, Some(PathBuf::from("demo.ron")));
        assert_eq!(
            run(&["demo.ron", "--hear", "step", "--hear", "hum"]).hear,
            ["step", "hum"]
        );
        assert_eq!(
            run(&["--pause", "world", "demo.ron", "--pause", "master"]).pause,
            ["world", "master"]
        );
        let marked = run(&[
            "demo.ron", "--mute", "room", "--solo", "world", "--solo", "ui",
        ]);
        assert_eq!(
            (marked.mute, marked.solo),
            (
                vec!["room".to_owned()],
                vec!["world".to_owned(), "ui".to_owned()]
            )
        );
        assert_eq!(
            run(&["demo.ron", "--find", "roar music"]).find.as_deref(),
            Some("roar music")
        );
        assert_eq!(run(&["demo.ron"]).find, None);
        assert_eq!(run(&["--after", "0"]).after, 0.0);
        assert_eq!(run(&["--after", "2.5"]).after, 2.5);
        assert_eq!(run(&["--after", "3600"]).after, 3600.0);
        assert_eq!(run(&["--volume", "0"]).volume, 0.0);
        assert_eq!(run(&["--volume", "1"]).volume, 1.0);
        // A single dash is a name like any other name.
        assert_eq!(run(&["-"]).description, Some(PathBuf::from("-")));

        assert_eq!(parse(&["--help"]), Ok(Asked::Help));
        assert_eq!(parse(&["-h"]), Ok(Asked::Help));
        assert_eq!(parse(&["demo.ron", "--help", "--what"]), Ok(Asked::Help));
    }

    #[test]
    fn a_command_line_that_makes_no_sense_is_said_to() {
        let wrong = |line: &[&str], why: &str| {
            assert_eq!(parse(line), Err(why.to_owned()), "{line:?}");
        };
        wrong(&["--what"], "--what is not a known option");
        wrong(&["-x", "demo.ron"], "-x is not a known option");
        wrong(&["a.ron", "b.ron"], "give only one description file");
        wrong(&["--new"], "--new needs the name of the file to create");
        wrong(
            &["--new", "a.ron", "b.ron"],
            "give only one description file",
        );
        wrong(&["--volume"], "--volume needs a value after it");
        wrong(&["a.ron", "--play"], "--play needs a value after it");
        wrong(&["a.ron", "--hear"], "--hear needs a value after it");
        wrong(&["--hear", "step"], "--hear needs a description file");
        wrong(&["a.ron", "--pause"], "--pause needs a value after it");
        wrong(&["--pause", "world"], "--pause needs a description file");
        wrong(&["a.ron", "--mute"], "--mute needs a value after it");
        wrong(&["--mute", "world"], "--mute needs a description file");
        wrong(&["a.ron", "--solo"], "--solo needs a value after it");
        wrong(&["a.ron", "--find"], "--find needs a value after it");
        wrong(&["--find", "roar"], "--find needs a description file");
        wrong(&["--solo", "world"], "--solo needs a description file");
        wrong(&["--screenshot"], "--screenshot needs a value after it");
        for volume in ["loud", "1.5", "-0.1", "NaN", "inf", ""] {
            wrong(
                &["--volume", volume],
                &format!("{volume} is not a valid volume: give a number from 0 to 1"),
            );
        }
        wrong(&["--at"], "--at needs a value after it");
        for place in [
            "here", "3", "3,", ",3", "1,2,3", "1;2", "NaN,0", "0,inf", "",
        ] {
            wrong(
                &["--at", place],
                &format!("{place} is not a valid place: give two numbers, for example 3,-1.5"),
            );
        }
        wrong(&["--passing"], "--passing needs a value after it");
        wrong(&["--zoom"], "--zoom needs a value after it");
        wrong(&["--record"], "--record needs a value after it");
        assert_eq!(run(&["--at", "1,1"]).record, None);
        wrong(&["--source"], "--source needs a value after it");
        wrong(
            &["--source", "3"],
            "3 is not a valid place: give two numbers, for example 3,-1.5",
        );
        wrong(&["--listener"], "--listener needs a value after it");
        for never in ["3", "3;4", "a,b", "3,inf", "NaN,1"] {
            wrong(
                &["--listener", never],
                &format!("{never} is not a valid place: give two numbers, for example 3,-1.5"),
            );
        }
        wrong(&["--facing"], "--facing needs a value after it");
        for never in ["north", "inf", "NaN", ""] {
            wrong(
                &["--facing", never],
                &format!(
                    "{never} is not a valid direction: give a number of degrees, for example 90"
                ),
            );
        }
        wrong(
            &["--speed-of-sound"],
            "--speed-of-sound needs a value after it",
        );
        for never in ["0", "0.5", "1000001", "fast", "NaN"] {
            wrong(
                &["--speed-of-sound", never],
                &format!("{never} is not a valid speed of sound: give a number from 1 to 1000000"),
            );
        }
        for never in ["0", "-2", "near", "inf", "NaN"] {
            wrong(
                &["--zoom", never],
                &format!("{never} is not a valid distance: give a number above 0"),
            );
        }
        for speed in ["fast", "0", "0.5", "-30", "1000.5", "NaN", "inf", ""] {
            wrong(
                &["--passing", speed],
                &format!("{speed} is not a valid speed: give a number from 1 to 1000"),
            );
        }
        wrong(&["--watch"], "--watch needs a value after it");
        for place in ["there", "box:", ":80", "box:0", "a box:80", ""] {
            wrong(&["--watch", place], &watch::not_an_address(place));
        }
        wrong(&["a.ron", "--edit"], "--edit needs a value after it");
        for what in [
            "world",
            "bus:",
            "bus",
            ":world",
            "binding:a",
            "effect:world",
            "effect:world:x",
            "effect::0",
            "effect:world:-1",
            "",
        ] {
            wrong(
                &["a.ron", "--edit", what],
                &format!(
                    "{what} does not name an item to change: give bus:<name>, event:<name>, \
                     parameter:<name>, sound:<name> or effect:<bus>:<number>"
                ),
            );
        }
        wrong(&["--edit", "bus:world"], "--edit needs a description file");
        wrong(&["--after"], "--after needs a value after it");
        for time in ["soon", "-1", "3600.5", "NaN", "inf"] {
            wrong(
                &["--after", time],
                &format!(
                    "{time} is not a valid time to wait: give a number of seconds, at most 3600"
                ),
            );
        }
        wrong(&["--play", "music"], "--play needs a description file");
    }
}
