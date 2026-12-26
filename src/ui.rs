// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! The window.
//! The window shows what a [`Session`] has open.
//! It shows the buses as a tree, with one meter for each bus.
//! It shows the plan on which the source of the sounds is moved.
//! It shows the events, with the controls that play them and stop them.
//! It shows the parameters, with one slider for each parameter.
//! It shows the sounds.
//! A few times each second, the window also shows what the engine does with all of this.
//! Beside all of this, the window shows the form of the thing that is being changed.
//! In the form of a parameter, each curve is also a drawing, and the user moves the points of the curve on the drawing.
//! In the form of a sound, a drawing shows the shape of the sound, with what there is to know about the sound.
//! When the studio looks into a game that is running, the window shows instead what the engine of that game says it is doing.
//!
//! Everything that can be computed without a window is computed in other modules (see [`crate::session`] and [`crate::levels`]).
//! This module holds the widgets, and what happens when the user uses them.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{cairo, gdk, gio, glib, pango};

use crate::built::Warming;
use crate::checks::Problem;
use crate::curve::{self, Frame};
use crate::forms::{self, Change, Edit, Entry, Form, Hop, Item, Kind, Then};
use crate::language::{decimal, tr};
use crate::levels::{self, LoadHistory, Meter, Zone};
use crate::options::Options;
use crate::plan::{self, Place, Plan};
use crate::search::{self, Query};
use crate::session::{
    DEFAULT_REACH, FASTEST_PASS, FASTEST_SOUND, MOST_SOURCES, Model, OpenError, Refreshed,
    SLOWEST_SOUND, Session, Shaped, repeated,
};
use crate::shape;
use crate::structure::{self, Onto};
use crate::take::{self, Take};
use crate::tuned::{self, Difference};
use crate::watch::{self, Game, Watch};
use crate::{say, say_n};

const APP_ID: &str = "org.arioso_audio.Studio";
const NAME: &str = "Arioso Studio";

/// How often the window asks the engine what the engine is doing.
const TICK: Duration = Duration::from_millis(40);
/// The number of loads of the engine that the curve of the loads shows: the loads of the last half minute.
const LOADS: usize = 750;
/// The time between a change of the description and the moment when the description is read again.
/// This wait lets the person or the program that writes the description finish.
const SETTLE: Duration = Duration::from_millis(200);
/// The time between a change in a form and the moment when the change is made.
/// This wait lets a user who is turning a number up finish turning.
const SETTLE_EDIT: Duration = Duration::from_millis(150);
/// The time, after the studio changes something of a game, during which the studio does not show what the game says in place of the change.
/// The game still says the old value until the game has received the change.
const TUNED: Duration = Duration::from_millis(600);

/// The highlight colour of the studio, used where the theme has its own colour for what is chosen, checked or turned on.
/// The colour is magenta, given as red, green and blue from 0 to 255.
/// The colour is dark enough for white text to be read on it.
const LIT: (u8, u8, u8) = (197, 49, 197);

/// The same colour for what is drawn on the plan.
/// This colour is lighter, so that it is easy to see on a dark background and on a light background.
const LIT_DRAWN: (f64, f64, f64) = (0.88, 0.25, 0.88);

/// The style of the studio, in addition to the theme.
/// The style holds what is the studio's own, and it changes the colour of the theme for what is chosen to [`LIT`].
/// The style is for a window that is `light`, or for a dark window.
/// (Each colour is written in full, because the functions that compute one colour from another colour are not the same in all versions of GTK.)
fn style(light: bool) -> String {
    let (red, green, blue) = LIT;
    let shade = |by: f32| {
        let darker = |part: u8| (f32::from(part) * by).round() as u8;
        format!(
            "#{:02x}{:02x}{:02x}",
            darker(red),
            darker(green),
            darker(blue)
        )
    };
    let faint = |alpha: f32| format!("rgba({red}, {green}, {blue}, {alpha})");
    let (lit, edge) = (shade(1.0), shade(0.6));
    // The colour of text that is written in the highlight colour, on the background of the window.
    let written = if light { "#a31fa3" } else { "#f58cf5" };
    format!(
        "
.problem {{ background-color: rgba(224, 27, 36, 0.16); padding: 8px 12px; }}
.note {{ background-color: {note}; padding: 8px 12px; }}
.status {{ padding: 4px 12px; }}
.pane {{ padding: 12px; }}
button.letter {{ min-width: 18px; padding-left: 8px; padding-right: 8px; font-weight: bold; }}

* {{ outline-color: {ring}; }}
.plan:focus-visible, .curve:focus-visible {{ outline: 2px solid {ring}; outline-offset: 2px; }}
selection {{ background-color: {chosen}; color: white; }}
row:selected, modelbutton.flat:selected, .view:selected, gridview > child:selected,
flowbox > flowboxchild:selected {{ background-color: {lit}; color: white; }}
link, button.link, entry > image:active, spinbutton > image:active {{ color: {written}; }}

button.suggested-action:not(:disabled) {{
  color: white; border-color: {edge}; background-image: image({lit});
  outline-color: rgba(255, 255, 255, 0.3);
}}
button.suggested-action:hover:not(:disabled) {{ background-image: image({hover}); }}
button.suggested-action:active:not(:disabled),
button.suggested-action:checked:not(:disabled) {{ background-image: image({pressed}); }}

button:checked:not(:disabled):not(.suggested-action):not(.destructive-action) {{
  border-color: {edge}; background-image: image({held});
}}
check:checked:not(:disabled), check:indeterminate:not(:disabled),
radio:checked:not(:disabled), radio:indeterminate:not(:disabled) {{
  color: white; border-color: {edge}; background-image: image({lit});
}}
switch:checked:not(:disabled) {{ border-color: {edge}; background-color: {lit}; }}
switch:checked:not(:disabled) > slider {{ border-color: {edge}; }}
scale > trough > highlight:not(:disabled), progressbar > trough > progress {{
  border-color: {lit}; background-color: {lit};
}}
scale > trough > slider:active {{ border-color: {edge}; }}
",
        note = faint(0.22),
        ring = faint(0.7),
        chosen = faint(0.8),
        hover = shade(0.9),
        pressed = shade(0.8),
        held = faint(0.45),
    )
}

/// Whether the studio could not do what it was started for.
/// The studio says this when it exits, to the program that started it.
static FAILED: AtomicBool = AtomicBool::new(false);

/// The colours of the zones of a meter, as red, green and blue.
fn zone_colour(zone: Zone) -> (f64, f64, f64) {
    match zone {
        Zone::Calm => (0.20, 0.82, 0.48),
        Zone::Loud => (0.96, 0.76, 0.07),
        Zone::Hot => (0.88, 0.11, 0.14),
    }
}

/// The widgets of a bus that change while the bus plays.
struct BusWidgets {
    /// Which bus this is: its name, and whether it is the master.
    bus: (String, bool),
    /// The name of the bus, which is faint while the sounds of the bus are not heard.
    name: gtk::Label,
    /// The button that tells the bus to wait, and to continue.
    pause: gtk::ToggleButton,
    /// The button that mutes the bus.
    mute: gtk::ToggleButton,
    /// The button that makes the bus one of the buses that are heard alone.
    /// The master has no such button.
    solo: Option<gtk::ToggleButton>,
    meters: Rc<RefCell<[Meter; 2]>>,
    level: gtk::DrawingArea,
    voices: gtk::Label,
    heard: gtk::Label,
    peak: gtk::Label,
    /// The cost of each effect of the bus.
    effects: Vec<gtk::Label>,
}

/// The widgets that change while the bank plays.
/// There is one for each line of the model.
#[derive(Default)]
struct Rows {
    buses: Vec<BusWidgets>,
    /// The number of instances of each event that are playing.
    events: Vec<gtk::Label>,
    /// The number of times that each sound is being heard at this moment.
    sounds: Vec<gtk::Label>,
}

/// The widgets of a bus of the game that the studio looks into.
struct GameBus {
    name: gtk::Label,
    meters: Rc<RefCell<[Meter; 2]>>,
    level: gtk::DrawingArea,
    gain: gtk::Label,
    /// The widget that sets the gain of the bus.
    /// It takes the place of the widget that shows the gain, when the game can be tuned.
    gain_set: Option<gtk::SpinButton>,
    /// The button that makes the bus wait, when the game can be tuned.
    pause: Option<gtk::ToggleButton>,
    /// The button that mutes the bus, and the button that makes it heard alone, when the game can be tuned.
    /// The master cannot be heard alone.
    mute: Option<gtk::ToggleButton>,
    solo: Option<gtk::ToggleButton>,
    voices: gtk::Label,
    heard: gtk::Label,
    peak: gtk::Label,
    /// The cost of each effect of the bus, and the widget that turns each effect on and off when the game can be tuned.
    effects: Vec<gtk::Label>,
    effects_on: Vec<gtk::CheckButton>,
    /// The widgets that set each setting of each effect of the bus, when the game says what the settings are set to.
    effects_set: Vec<Vec<gtk::SpinButton>>,
}

/// The widgets that change while the game that the studio looks into plays.
#[derive(Default)]
struct GameRows {
    /// What the game said when the widgets were last updated.
    /// The widgets are laid out for this.
    shown: Option<Game>,
    /// Whether the widgets show what there is to show.
    /// The widgets do not show it after the moment that is looked at was changed.
    fresh: bool,
    /// Whether the widgets are laid out for a game that can be tuned.
    tuned: bool,
    buses: Vec<GameBus>,
    /// The number of instances of each event that are playing.
    events: Vec<gtk::Label>,
    /// The value of each parameter, or the widget that sets the value when the game can be tuned.
    parameters: Vec<gtk::Label>,
    parameters_set: Vec<gtk::SpinButton>,
}

/// The data that the strip of the history of a game is drawn from.
/// It holds each thing that the game said and that is kept.
/// Each thing is kept as three values: when the game said it, how much the mixing took at that time, and the most that the mixing took for one buffer.
/// It also holds the moment that is looked at, if that moment is not the last one.
#[derive(Default)]
struct HistoryShown {
    said: Vec<(f64, f32, f32)>,
    moment: Option<f64>,
}

impl HistoryShown {
    /// The time of the first thing and the time of the last thing that it holds, if it holds anything.
    fn span(&self) -> Option<(f64, f64)> {
        Some((self.said.first()?.0, self.said.last()?.0))
    }
}

/// The things that can be added to a bank from the head of their part of the window.
#[derive(Debug, Clone, Copy)]
enum New {
    Bus,
    Event,
    Parameter,
}

/// What an entry of a form can be asked to do at once, other than to take a value.
#[derive(Debug, Clone)]
enum Act {
    /// To go away: the thing that the entry is about is taken out.
    Gone,
    /// To do the thing that the entry is there to do.
    Do,
    /// To give the thing at that place, among the things that the entry has to give.
    Pick(usize),
    /// To give the item that name.
    Name(String),
    /// To give the curve one more point, with that input and that output.
    Point(f32, f32),
}

/// The distance, in pixels, within which a press on the drawing of a curve is a press on a point of the curve.
const CURVE_REACH: f64 = 12.0;

/// The drawing of one curve in the form, and what the user is doing with the drawing.
struct CurveShown {
    area: gtk::DrawingArea,
    /// The line of the form that the curve is on.
    line: usize,
    /// The path to the list of the points of the curve in the description.
    way: Vec<Hop>,
    /// The point that the keys act on, if a point was chosen.
    /// A point is known by its position among the points as they are written.
    chosen: Cell<Option<usize>>,
    /// The drag of a point, if the user is dragging a point.
    dragged: Cell<Option<Drag>>,
    /// The place of the drawing where the user last pressed.
    pressed: Cell<(f64, f64)>,
}

/// The drag of a point on the drawing of a curve.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    /// The point that is dragged, known by its position among the points as they are written.
    place: usize,
    /// The frame of the drawing at the moment when the drag started.
    /// The frame stays the same during the whole drag, so that the point stays under the pointer.
    frame: Frame,
    /// The distance from the pointer to the point at the moment when the drag started.
    grip: (f64, f64),
}

/// The sound files of a description that other threads are reading, before the studio opens the description.
struct Reading {
    /// The description.
    path: PathBuf,
    warming: Warming,
    /// Whether the studio then looks at the file of the open description again, and does not open a description.
    refresh: bool,
    /// The number of files that were done, and the number of files in all, when the studio last said them.
    said: (usize, usize),
    /// What the options of the command line ask for when the description is open, if the studio was started with this description.
    then: Option<Options>,
}

/// How strong a sound of the event in the form is.
struct StrengthShown {
    /// The line of the sound among the sounds of the bank.
    sound: usize,
    label: gtk::Label,
    /// The button that brings the sound to the level of the others.
    /// It is there only for a sound that stands apart.
    level: gtk::Button,
    /// How far the sound is from the others, in decibels, if it stands apart.
    far: Cell<Option<f32>>,
}

/// The drawing of the shape of a sound in the form, with the line that says what there is to know about the sound.
struct ShapeShown {
    area: gtk::DrawingArea,
    facts: gtk::Label,
    /// The line of the sound among the sounds of the bank.
    sound: usize,
    /// What the session last said about the shape, if the studio has asked.
    shaped: RefCell<Option<Shaped>>,
    /// The places that the sound has reached, one for each voice that plays it, with the voice that was started last at the end.
    at: RefCell<Vec<f64>>,
    /// The path to the thing that the form is about: the sound itself, or an event that plays the sound.
    way: Vec<Hop>,
    /// The end of the repeated part that the user is dragging, as the field that holds it, with the distance from the pointer to this end.
    dragged: Cell<Option<(&'static str, f64)>>,
    /// The place of the drawing where the user last pressed.
    pressed: Cell<f64>,
}

impl ShapeShown {
    /// The length of the sound in seconds, when the sound has been read and has a length.
    fn seconds(&self) -> Option<f64> {
        match &*self.shaped.borrow() {
            Some(Shaped::Ready(shape)) => Some(shape.seconds()).filter(|seconds| *seconds > 0.0),
            _ => None,
        }
    }
}

/// Returns the path to a field of the thing at `way`.
fn field_way(way: &[Hop], field: &'static str) -> Vec<Hop> {
    way.iter().cloned().chain([Hop::Field(field)]).collect()
}

/// Returns the path to one of the two numbers of a point of a curve.
/// `curve` is the path to the list of the points, and `part` is 0 for the input and 1 for the output.
fn point_way(curve: &[Hop], place: usize, part: usize) -> Vec<Hop> {
    let mut way = curve.to_vec();
    way.extend([Hop::Index(place), Hop::Index(part)]);
    way
}

/// The data that the plan is drawn from.
#[derive(Debug, Clone, PartialEq)]
struct Space {
    /// For each source: where it is, and the two ends of the line on which it passes the listener, if it passes the listener.
    sources: Vec<(Place, Option<(Place, Place)>)>,
    /// The source that the user moves and changes, counted from zero.
    chosen: usize,
    /// Up to which distance from its middle the plan is shown.
    shown: f32,
    /// Where the listener is, and the direction that the listener faces, in degrees.
    listener: Place,
    facing: f32,
}

impl Space {
    /// Returns where the chosen source is.
    fn source(&self) -> Place {
        self.sources[self.chosen].0
    }

    /// Returns the two ends of the line on which the chosen source passes the listener, if it passes the listener.
    #[cfg(test)]
    fn pass(&self) -> Option<(Place, Place)> {
        self.sources[self.chosen].1
    }
}

/// What the page of the game shows about the values that the game has and that the description does not say.
#[derive(Debug, Clone, PartialEq, Default)]
enum Differs {
    /// Nothing is laid out yet.
    #[default]
    Unknown,
    /// The studio shows no game.
    NoGame,
    /// No description is open behind the game, so there is nothing to compare the game with.
    NoBank,
    /// What the game has at another value than the description, and the name of the file of the description.
    Found(Vec<Difference>, String),
}

/// What the user moves on the plan while a button of the mouse is held down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Held {
    #[default]
    Source,
    Listener,
}

/// How near to the listener the pointer must be to take the listener and not the source, in pixels.
const GRIP: f64 = 10.0;

/// How much one press of a key turns the listener, in degrees.
const TURN: f32 = 15.0;

/// The speed at which the source passes the listener, unless another speed is given.
/// This is the speed of a car, in a world where the unit is the metre.
const PASSING: f64 = 30.0;

struct Studio {
    window: gtk::ApplicationWindow,
    session: RefCell<Session>,
    title: gtk::Label,
    subtitle: gtk::Label,
    reload: gio::SimpleAction,
    save: gio::SimpleAction,
    undo: gio::SimpleAction,
    redo: gio::SimpleAction,
    stack: gtk::Stack,
    buses: gtk::Box,
    events: gtk::Box,
    parameters: gtk::Box,
    sounds: gtk::Box,
    /// The field where the user types words to find lines in the lists of the events, of the parameters and of the sounds.
    /// Also the button that keeps only what plays at this moment, and the three lines that say that a list has nothing to show.
    find: gtk::SearchEntry,
    find_playing: gtk::ToggleButton,
    /// The button that records what the studio plays, and the length of what is recorded, which the button shows.
    record: gtk::ToggleButton,
    recorded: gtk::Label,
    /// What was recorded, from the moment when the recording stops to the moment when it is written to a file.
    take: RefCell<Option<Take>>,
    nothing_found: [gtk::Label; 3],
    /// The number of instances of each event that play, and the number of times that each sound plays as it is, at the last look.
    playing_now: RefCell<(Vec<usize>, Vec<usize>)>,
    /// The things of the bank that are probably not wanted.
    /// A button at the top says how many there are, and opens their list.
    /// The button is hidden when there is nothing to say.
    /// The last value is the list that is shown now.
    problems_button: gtk::MenuButton,
    problems_count: gtk::Label,
    problems: gtk::Box,
    problems_shown: RefCell<Vec<Problem>>,
    /// The plan on which the source is moved, the label that says in words where the source is, and the data that the plan is drawn from: where the source is, and how far the plan reaches.
    plan: gtk::DrawingArea,
    place_text: gtk::Label,
    /// The button that shows the plan from nearer, and the button that shows more of the plan.
    nearer: gtk::Button,
    wider: gtk::Button,
    space: Rc<RefCell<Space>>,
    /// Whether the source passes the listener by itself, how fast it passes, and how much higher or lower the source is heard because of that.
    passes: gtk::CheckButton,
    speed: gtk::SpinButton,
    shift_text: gtk::Label,
    /// The speed of sound that the engine of the studio has.
    sound_speed: gtk::SpinButton,
    /// The direction that the listener faces, and what the user moves on the plan at the moment.
    facing: gtk::SpinButton,
    held: Cell<Held>,
    /// What is between the chosen source and the listener.
    occlusion: gtk::Scale,
    obstruction: gtk::Scale,
    /// The button that adds a source, and the button that removes the chosen source.
    add_source: gtk::Button,
    remove_source: gtk::Button,
    /// Whether the studio itself is writing in the controls what the session says.
    /// What the controls then say is not a choice of the user, so nothing is told to the session.
    syncing: Cell<bool>,
    /// For each event, in the order of the model: its name, the button that says which source the event is played from, and the number of this source on the button.
    places: RefCell<Vec<(String, gtk::ToggleButton, gtk::Label)>>,
    /// The place where something of the bank is changed: the pane, the label that says what is being changed, and the form of that thing.
    inspector: gtk::Box,
    inspector_title: gtk::Label,
    inspector_form: gtk::Box,
    /// The thing that is being changed, with its form as the form is shown.
    editing: RefCell<Option<(Item, Form)>>,
    /// The sounds of the event in the form, with how strong each one is.
    /// And the label that says how many of these sounds stand apart from the others, when the list of the sounds is long.
    strengths: RefCell<Vec<StrengthShown>>,
    strengths_apart: RefCell<Option<gtk::Label>>,
    /// The event whose long list of sounds the user opened in the form.
    /// The list stays open when the form is built again for the same event, for example after a sound was removed.
    unfolded: RefCell<Option<Item>>,
    /// The changes that were asked for in the form and that are not made yet, and the time when to make them.
    asked: RefCell<Vec<Edit>>,
    edit_due: Cell<Option<Instant>>,
    /// The number fields of the form, each with the path to the place in the description where its number is written.
    /// The drawing of a curve reads its points from these fields, and moves its points through these fields.
    numbers: RefCell<Vec<(Vec<Hop>, gtk::SpinButton)>>,
    /// The drawings of the curves in the form, and the value of the parameter that these drawings last marked.
    curves: RefCell<Vec<Rc<CurveShown>>>,
    curve_marked: Cell<Option<f32>>,
    /// The drawings of the shapes of sounds in the form.
    shapes: RefCell<Vec<Rc<ShapeShown>>>,
    /// Whether the window is being closed even if something was not saved.
    leaving: Cell<bool>,
    /// The message at the top of the window: something that went wrong, or something to know about what was just done.
    problem: gtk::Revealer,
    problem_bar: gtk::Box,
    problem_text: gtk::Label,
    state: gtk::Label,
    load_text: gtk::Label,
    load_curve: gtk::DrawingArea,
    loads: Rc<RefCell<LoadHistory>>,
    rows: RefCell<Rows>,
    /// The game that the studio looks into, if there is one.
    /// Also the widgets that ask where to look for a game, and the widget that stops looking.
    watch: RefCell<Option<Watch>>,
    watch_asked: gtk::MenuButton,
    watch_at: gtk::Entry,
    unwatch: gio::SimpleAction,
    /// What is shown of that game: its state, its engine as a whole, its buses, the events that it is playing and its parameters.
    game_state: gtk::Label,
    game_totals: [gtk::Label; 4],
    game_buses: gtk::Box,
    game_events: gtk::Box,
    /// The place of the list of what the game has at another value than the description, and what this list shows now.
    game_differs: gtk::Box,
    differs: RefCell<Differs>,
    game_parameters: gtk::Box,
    game_rows: RefCell<GameRows>,
    /// The loads of the game.
    /// While the studio looks into a game, the bar at the bottom shows these loads in place of the loads of the studio.
    game_loads: Rc<RefCell<Option<LoadHistory>>>,
    /// Whether the game is what moves the controls of the game at this moment, to say where things are, and not a user who changes them.
    /// Also the time when a user last changed them.
    game_setting: Cell<bool>,
    game_touched: Cell<Option<Instant>>,
    /// What the game said during the time that is kept.
    /// This is the strip that it is drawn on, the label that sums it up in words, and the moment of it that is looked at, if that moment is not the last one.
    /// There are also the widget that goes back to the last moment, and the widget that keeps all of it in a file.
    game_history: gtk::DrawingArea,
    game_history_shown: Rc<RefCell<HistoryShown>>,
    game_summary: gtk::Label,
    game_moment: Cell<Option<f64>>,
    game_now: gtk::Button,
    keep: gio::SimpleAction,
    /// The action that saves the description under another name.
    save_as: gio::SimpleAction,
    /// The two actions that make the file of the bank: in the file where it was made before, and in a file that the user chooses.
    make_bank: [gio::SimpleAction; 2],
    /// Whether what plays was heard at the last check, once there has been a check.
    /// A device can appear and disappear.
    heard: Cell<Option<bool>>,
    /// The monitor that tells when the description changes on disk.
    monitor: RefCell<Option<gio::FileMonitor>>,
    /// The time when to read the description again, if the description has changed.
    reload_due: Cell<Option<Instant>>,
    /// The sound files that other threads are reading at this moment, if there are such files.
    reading: RefCell<Option<Reading>>,
    ticked: Cell<Instant>,
    timer: RefCell<Option<glib::SourceId>>,
}

/// Runs the studio until its window is closed.
pub fn run(options: Options) -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        // Each studio that is started is separate: two can be open at the same time, side by side.
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        // The icon of the studio has the name of the application (see the `data` folder).
        // The desktop shows it when the icon is installed, and shows its own icon when it is not.
        // (This is said here and not earlier, because GTK must be started first.)
        gtk::Window::set_default_icon_name(APP_ID);
        let studio = Studio::new(app, &options);
        studio.start(&options);
    });
    let code = app.run_with_args::<&str>(&[]);
    if FAILED.load(Ordering::Relaxed) {
        glib::ExitCode::FAILURE
    } else {
        code
    }
}

/// A label for the head of a column or of a part of the window.
fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["heading"])
        .build()
}

/// A label that says less than the label that it goes with.
fn aside(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label", "caption"])
        .build()
}

/// A label for a number that changes.
/// All digits have the same width, and the text is aligned to the right.
fn figure(width_chars: i32) -> gtk::Label {
    gtk::Label::builder()
        .xalign(1.0)
        .width_chars(width_chars)
        .css_classes(["numeric"])
        .build()
}

/// A button that is an icon.
/// The button also says in words what it is, for users who cannot see the icon.
fn icon_button(icon: &str, says: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(says)
        .valign(gtk::Align::Center)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(says)]);
    button
}

/// Returns the two choices that a dialog gives for the files to show when it asks for a sound: the sound files, and all files.
fn sound_file_filters() -> [gtk::FileFilter; 2] {
    let sounds = gtk::FileFilter::new();
    sounds.set_name(Some(tr("Sound files (*.wav, *.ogg)")));
    for pattern in ["*.wav", "*.ogg", "*.WAV", "*.OGG"] {
        sounds.add_pattern(pattern);
    }
    let any = gtk::FileFilter::new();
    any.set_name(Some(tr("All files")));
    any.add_pattern("*");
    [sounds, any]
}

/// Returns the list that `holder` shows, with its frame and its lines, if `holder` shows a list.
fn list_in(holder: &gtk::Box) -> Option<(gtk::Frame, Vec<gtk::ListBoxRow>)> {
    let frame = holder.first_child()?.downcast::<gtk::Frame>().ok()?;
    let list = frame.child()?.downcast::<gtk::ListBox>().ok()?;
    let rows = (0..).map_while(|line| list.row_at_index(line)).collect();
    Some((frame, rows))
}

/// Takes out of `holder` everything that is in it.
fn clear(holder: &gtk::Box) {
    while let Some(child) = holder.first_child() {
        holder.remove(&child);
    }
}

impl Studio {
    fn new(app: &gtk::Application, options: &Options) -> Rc<Self> {
        let mut session = if options.silent {
            Session::silent()
        } else {
            Session::with_device()
        };
        session.set_volume(options.volume);

        // The window is dark, unless the user asks for a light window.
        // The studio is something that a user looks at for hours, beside what the user listens to.
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_application_prefer_dark_theme(!options.light);
        }
        if let Some(display) = gdk::Display::default() {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(&style(options.light));
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }

        let window = gtk::ApplicationWindow::builder()
            .application(app)
            .title(NAME)
            .default_width(1200)
            .default_height(720)
            .build();

        // The bar at the top: it shows what is open, and it holds what is done to all of it at once.
        let title = gtk::Label::builder()
            .label(NAME)
            .ellipsize(pango::EllipsizeMode::Middle)
            .css_classes(["title"])
            .build();
        let subtitle = gtk::Label::builder()
            .ellipsize(pango::EllipsizeMode::Middle)
            .css_classes(["subtitle"])
            .visible(false)
            .build();
        let titles = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .valign(gtk::Align::Center)
            .build();
        titles.append(&title);
        titles.append(&subtitle);
        let header = gtk::HeaderBar::new();
        header.set_title_widget(Some(&titles));
        let open = gtk::Button::builder()
            .label(tr("Open"))
            .tooltip_text(tr("Open the description of a bank (Ctrl+O)"))
            .action_name("win.open")
            .build();
        let new = icon_button("document-new-symbolic", tr("Create a new bank (Ctrl+N)"));
        new.set_action_name(Some("win.new"));
        let again = icon_button(
            "view-refresh-symbolic",
            tr("Read the description again from its file (Ctrl+R)"),
        );
        again.set_action_name(Some("win.reload"));
        let save = gtk::Button::builder()
            .label(tr("Save"))
            .tooltip_text(tr("Write the description to its file (Ctrl+S)"))
            .action_name("win.save")
            .build();
        let back = icon_button("edit-undo-symbolic", tr("Undo the last change (Ctrl+Z)"));
        back.set_action_name(Some("win.undo"));
        let forth = icon_button(
            "edit-redo-symbolic",
            tr("Redo the change that was undone (Ctrl+Shift+Z)"),
        );
        forth.set_action_name(Some("win.redo"));
        header.pack_start(&open);
        header.pack_start(&new);
        header.pack_start(&again);
        let make = icon_button(
            "package-x-generic-symbolic",
            tr(
                "Make the file of the bank, for a game to load (Ctrl+B, or Ctrl+Shift+B to \
                 choose another file)",
            ),
        );
        make.set_action_name(Some("win.make-bank"));
        header.pack_start(&save);
        header.pack_start(&make);
        header.pack_start(&back);
        header.pack_start(&forth);
        // The address where a game that is running is, so that the studio can look into the game.
        let watch_at = gtk::Entry::builder()
            .text(watch::DEFAULT_ADDRESS)
            .width_chars(22)
            .tooltip_text(tr("The address of the game: a machine and a port. \
                 A game uses 127.0.0.1:7979 if it was not given another address."))
            .build();
        watch_at.update_property(&[gtk::accessible::Property::Label(tr(
            "The address of the game",
        ))]);
        let look = gtk::Button::builder()
            .label(tr("Watch"))
            .css_classes(["suggested-action"])
            .build();
        let asking = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(6)
            .margin_end(6)
            .build();
        asking.append(&heading(tr("Watch a running game at")));
        asking.append(&watch_at);
        asking.append(&look);
        let watch_asked = gtk::MenuButton::builder()
            .icon_name("view-reveal-symbolic")
            .tooltip_text(tr("Watch a running game (Ctrl+G)"))
            .valign(gtk::Align::Center)
            .popover(&gtk::Popover::builder().child(&asking).build())
            .build();
        watch_asked.update_property(&[gtk::accessible::Property::Label(tr(
            "Watch a running game (Ctrl+G)",
        ))]);
        header.pack_start(&watch_asked);
        // The things of the bank that are probably not wanted: a button that says how many there are, and that opens their list.
        // The button is there only when there is something to say.
        let problems = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        let problems_count = gtk::Label::new(None);
        let counted = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        counted.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
        counted.append(&problems_count);
        let problems_listed = gtk::Popover::builder()
            .child(
                &gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::Never)
                    .propagate_natural_height(true)
                    .propagate_natural_width(true)
                    .max_content_height(420)
                    .child(&problems)
                    .build(),
            )
            .build();
        let problems_button = gtk::MenuButton::builder()
            .child(&counted)
            .popover(&problems_listed)
            .visible(false)
            .build();
        header.pack_start(&problems_button);
        let stop = icon_button(
            "media-playback-stop-symbolic",
            tr("Stop all sounds (Escape)"),
        );
        stop.set_action_name(Some("win.stop-all"));
        let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
        volume.set_width_request(120);
        volume.set_tooltip_text(Some(tr("Volume")));
        volume.update_property(&[gtk::accessible::Property::Label(tr("Volume"))]);
        volume.set_value(f64::from(levels::slider_of(options.volume)));
        header.pack_end(&stop);
        header.pack_end(&volume);
        header.pack_end(&gtk::Image::from_icon_name("audio-volume-high-symbolic"));
        // The button that records what the studio plays, with the length of what is recorded beside its picture.
        let recorded = gtk::Label::builder()
            .css_classes(["numeric"])
            .visible(false)
            .build();
        let record_face = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(6)
            .build();
        record_face.append(&gtk::Image::from_icon_name("media-record-symbolic"));
        record_face.append(&recorded);
        let record = gtk::ToggleButton::builder()
            .child(&record_face)
            .tooltip_text(tr("Record what the studio plays. \
                 Press again to stop, and to write what was recorded as a WAV file \
                 (Ctrl+Shift+R)."))
            .build();
        record.update_property(&[gtk::accessible::Property::Label(tr(
            "Record what the studio plays",
        ))]);
        header.pack_end(&record);
        window.set_titlebar(Some(&header));

        // The text that says what went wrong with the description, when something went wrong.
        let problem_text = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .hexpand(true)
            .selectable(true)
            .build();
        // The user can copy from this text with the mouse.
        // But this text must not be where the keys go when the window opens.
        problem_text.set_focusable(false);
        let dismiss = icon_button("window-close-symbolic", tr("Close this message"));
        dismiss.add_css_class("flat");
        let bar = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["problem"])
            .build();
        let problem_bar = bar.clone();
        bar.append(&problem_text);
        bar.append(&dismiss);
        let problem = gtk::Revealer::builder().child(&bar).build();
        dismiss.connect_clicked({
            let problem = problem.clone();
            move |_| problem.set_reveal_child(false)
        });

        // When nothing is open: the window says what the user can do about it.
        let empty = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .valign(gtk::Align::Center)
            .halign(gtk::Align::Center)
            .build();
        empty.append(
            &gtk::Image::builder()
                .icon_name("audio-x-generic-symbolic")
                .pixel_size(64)
                .css_classes(["dim-label"])
                .build(),
        );
        empty.append(
            &gtk::Label::builder()
                .label(tr("No bank is open"))
                .css_classes(["title-2"])
                .build(),
        );
        empty.append(
            &gtk::Label::builder()
                .label(tr(
                    "Open the description of a sound bank to play its events,\n\
                     to move its parameters and to see its buses.\n\
                     You can also create a new bank, or watch a running game.",
                ))
                .justify(gtk::Justification::Center)
                .css_classes(["dim-label"])
                .build(),
        );
        let ways = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .halign(gtk::Align::Center)
            .build();
        ways.append(
            &gtk::Button::builder()
                .label(tr("Open a description\u{2026}"))
                .css_classes(["suggested-action"])
                .action_name("win.open")
                .build(),
        );
        ways.append(
            &gtk::Button::builder()
                .label(tr("Create a new bank\u{2026}"))
                .action_name("win.new")
                .build(),
        );
        ways.append(
            &gtk::Button::builder()
                .label(tr("Watch a game\u{2026}"))
                .action_name("win.watch")
                .build(),
        );
        empty.append(&ways);

        // When a bank is open: its buses are on one side, and its events and its parameters are on the other side.
        let column = |parts: &[&gtk::Widget]| {
            let pane = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(12)
                .css_classes(["pane"])
                .build();
            for part in parts {
                pane.append(*part);
            }
            gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&pane)
                .build()
        };
        let holder = || gtk::Box::new(gtk::Orientation::Vertical, 0);
        let (buses, events, parameters, sounds) = (holder(), holder(), holder(), holder());
        // Each part is under its name, with the button that adds something to the part.
        let adder = |says: &str| {
            let add = icon_button("list-add-symbolic", says);
            add.add_css_class("flat");
            add
        };
        let add_bus = adder(tr("Add a bus"));
        let add_event = adder(tr("Add an event"));
        let add_parameter = adder(tr("Add a parameter"));
        let add_sounds = adder(tr("Add sounds from files"));
        let section = |title: &str, add: &gtk::Button| {
            let title = heading(title);
            title.set_hexpand(true);
            let head = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(8)
                .build();
            head.append(&title);
            head.append(add);
            head
        };

        // The place that the sounds come from: a plan seen from above, with the listener on it, and with what may be between the source and the listener.
        let space = Rc::new(RefCell::new(Space {
            sources: vec![(Place::MIDDLE, None)],
            chosen: 0,
            shown: DEFAULT_REACH,
            listener: Place::MIDDLE,
            facing: 0.0,
        }));
        let plan = gtk::DrawingArea::builder()
            .content_width(220)
            .content_height(220)
            .hexpand(true)
            .focusable(true)
            .css_classes(["plan"])
            .tooltip_text(
                tr("The place of the source of the sounds and the place of the listener, seen from \
                 above. \
                 At the start, the listener is in the middle and looks toward the top. \
                 Drag a source or the listener with the mouse. \
                 When there are several sources, a press on a source chooses it, and so does \
                 the key of its number. \
                 The arrow keys move the chosen source, and they move the listener when Shift is held \
                 down. \
                 To turn the listener toward a place, press the right button of the mouse on \
                 that place, or press Ctrl with the Left and Right keys. \
                 Turn the wheel of the mouse, or press + and -, to see the plan from nearer or \
                 from further away."),
            )
            .build();
        plan.update_property(&[gtk::accessible::Property::Label(tr(
            "The places of the source and of the listener",
        ))]);
        plan.set_draw_func({
            let space = space.clone();
            move |area, cr, width, height| {
                draw_plan(area, cr, width, height, &space.borrow());
            }
        });
        let place_text = gtk::Label::builder().xalign(0.0).hexpand(true).build();
        let home = icon_button(
            "go-home-symbolic",
            tr("Put the source back at the place of the listener (Home)"),
        );
        home.add_css_class("flat");
        let nearer = icon_button(
            "zoom-in-symbolic",
            tr("Show the plan from nearer, to see better what is near the listener (+)"),
        );
        nearer.add_css_class("flat");
        let wider = icon_button("zoom-out-symbolic", tr("Show more of the plan (-)"));
        wider.add_css_class("flat");
        let whereabouts = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(2)
            .build();
        whereabouts.append(&place_text);
        whereabouts.append(&nearer);
        whereabouts.append(&wider);
        whereabouts.append(&home);
        // Whether the source moves by itself, and what this movement does to what is heard from the source.
        let passes = gtk::CheckButton::builder()
            .label(tr("moves past at"))
            .tooltip_text(tr(
                "The source moves by itself in a straight line through its place, from one edge \
                 of the plan to the other edge and back. \
                 A sound from the source has a higher pitch when the source comes nearer, and a \
                 lower pitch when the source goes away.",
            ))
            .build();
        let speed = gtk::SpinButton::with_range(1.0, f64::from(FASTEST_PASS), 1.0);
        speed.set_value(PASSING);
        speed.set_tooltip_text(Some(tr(
            "The speed of the source, in units of the bank per second.",
        )));
        speed.update_property(&[gtk::accessible::Property::Label(tr(
            "The speed of the source",
        ))]);
        let shift_text = gtk::Label::builder()
            .xalign(1.0)
            .hexpand(true)
            .css_classes(["dim-label", "caption", "numeric"])
            .build();
        let moving = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();
        moving.append(&passes);
        moving.append(&speed);
        moving.append(
            &gtk::Label::builder()
                .label(tr("per second"))
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        moving.append(&shift_text);
        // The speed of sound, which says how much the movement of the source changes what is heard.
        let sound_speed =
            gtk::SpinButton::with_range(f64::from(SLOWEST_SOUND), f64::from(FASTEST_SOUND), 1.0);
        sound_speed.set_value(f64::from(arioso::DEFAULT_SPEED_OF_SOUND));
        sound_speed.set_tooltip_text(Some(tr(
            "The speed of sound, in units of the bank per second. \
             It is 343 in an engine that was told nothing: the speed of sound in air, when the \
             unit is the metre. \
             Give the speed that the game gives to its engine. \
             With a lower speed of sound, a source that moves is heard still higher and still \
             lower.",
        )));
        sound_speed.update_property(&[gtk::accessible::Property::Label(tr("The speed of sound"))]);
        let air = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();
        air.append(
            &gtk::Label::builder()
                .label(tr("speed of sound"))
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        air.append(&sound_speed);
        air.append(
            &gtk::Label::builder()
                .label(tr("per second"))
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        // The direction that the listener faces, and the way back to a listener as it is at the start.
        let facing = gtk::SpinButton::with_range(-180.0, 180.0, 5.0);
        facing.set_wrap(true);
        facing.set_value(0.0);
        facing.set_tooltip_text(Some(tr(
            "The direction that the listener faces, in degrees. \
             0 is the top of the plan, 90 is the right of the plan, -90 is the left of the plan, \
             and 180 is the bottom of the plan. \
             What is on the right of the listener is heard on the right.",
        )));
        facing.update_property(&[gtk::accessible::Property::Label(tr(
            "The direction that the listener faces",
        ))]);
        let listener_home = icon_button(
            "view-refresh-symbolic",
            tr("Put the listener back in the middle of the plan, facing the top (Shift+Home)"),
        );
        listener_home.add_css_class("flat");
        let turning = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();
        turning.append(
            &gtk::Label::builder()
                .label(tr("listener faces"))
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        turning.append(&facing);
        turning.append(
            &gtk::Label::builder()
                .label(tr("degrees"))
                .xalign(0.0)
                .hexpand(true)
                .css_classes(["dim-label", "caption"])
                .build(),
        );
        turning.append(&listener_home);
        let between = |name: &str, says: &str| {
            let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.05);
            slider.set_draw_value(false);
            slider.set_round_digits(-1);
            slider.set_hexpand(true);
            slider.set_tooltip_text(Some(says));
            slider.update_property(&[gtk::accessible::Property::Label(name)]);
            slider
        };
        let occlusion = between(
            tr("Occlusion"),
            tr("How much the source is hidden, for example behind a wall. \
             The sound is quieter and has fewer high frequencies. \
             The sound that the source sends to other buses changes in the same way."),
        );
        let obstruction = between(
            tr("Obstruction"),
            tr(
                "How much an object in the same room is between the source and the listener. \
             Only the direct sound is reduced. \
             The sound that the source sends to other buses does not change.",
            ),
        );
        let hidden = gtk::Grid::builder().column_spacing(12).build();
        hidden.attach(&aside(tr("occlusion")), 0, 0, 1, 1);
        hidden.attach(&occlusion, 1, 0, 1, 1);
        hidden.attach(&aside(tr("obstruction")), 2, 0, 1, 1);
        hidden.attach(&obstruction, 3, 0, 1, 1);
        let source = gtk::Box::new(gtk::Orientation::Vertical, 6);
        source.append(&plan);
        source.append(&whereabouts);
        source.append(&moving);
        source.append(&air);
        source.append(&turning);
        source.append(&hidden);

        let add_source = adder(tr("Add one more source, at the place of the listener"));
        let remove_source = icon_button(
            "list-remove-symbolic",
            tr("Remove the chosen source, and stop what plays from it"),
        );
        remove_source.add_css_class("flat");
        remove_source.set_sensitive(false);
        let sources_head = section(tr("Sources"), &add_source);
        sources_head.insert_child_after(&remove_source, sources_head.first_child().as_ref());
        let left = column(&[
            section(tr("Buses"), &add_bus).upcast_ref(),
            buses.upcast_ref(),
            sources_head.upcast_ref(),
            source.upcast_ref(),
        ]);
        // What the user types to find lines in the three lists, and the button that keeps only what plays at this moment.
        let find = gtk::SearchEntry::builder()
            .placeholder_text(tr("Find an event, a parameter or a sound (Ctrl+F)"))
            .hexpand(true)
            .build();
        find.update_property(&[gtk::accessible::Property::Label(tr(
            "Find an event, a parameter or a sound",
        ))]);
        let find_playing = gtk::ToggleButton::builder()
            .label(tr("playing"))
            .tooltip_text(tr(
                "Show only the events and the sounds that play at this moment",
            ))
            .build();
        let finding = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();
        finding.append(&find);
        finding.append(&find_playing);
        let nothing_found = [(); 3].map(|()| aside(""));
        let right = column(&[
            finding.upcast_ref(),
            section(tr("Events"), &add_event).upcast_ref(),
            events.upcast_ref(),
            section(tr("Parameters"), &add_parameter).upcast_ref(),
            parameters.upcast_ref(),
            section(tr("Sounds"), &add_sounds).upcast_ref(),
            sounds.upcast_ref(),
        ]);
        // Wide enough so that the user can read what an event has to say.
        right.set_width_request(320);
        let bank = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&left)
            .end_child(&right)
            .position(560)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .build();
        bank.set_hexpand(true);

        // Beside them, when something is being changed: the things of it that can be changed.
        let inspector_title = heading("");
        inspector_title.set_hexpand(true);
        inspector_title.set_wrap(true);
        let done = icon_button("window-close-symbolic", tr("Close"));
        done.add_css_class("flat");
        let inspector_head = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .build();
        inspector_head.append(&inspector_title);
        inspector_head.append(&done);
        let inspector_form = holder();
        let inspector_pane = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .css_classes(["pane"])
            .build();
        inspector_pane.append(&inspector_head);
        inspector_pane.append(&inspector_form);
        let inspector = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .visible(false)
            .build();
        inspector.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        inspector.append(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .width_request(340)
                .child(&inspector_pane)
                .build(),
        );
        let opened = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        opened.append(&bank);
        opened.append(&inspector);

        // When the studio looks into a game: first the state of the game, then its buses on one side, and on the other side its engine as a whole, the events that it is playing and its parameters.
        let game_state = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .build();
        let leave = gtk::Button::builder()
            .label(tr("Stop watching"))
            .tooltip_text(tr("Stop watching the game and go back to the bank"))
            .valign(gtk::Align::Center)
            .action_name("win.unwatch")
            .build();
        let game_head = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["pane"])
            .build();
        game_head.append(&game_state);
        game_head.append(&leave);
        let game_totals = [(); 4].map(|()| gtk::Label::builder().xalign(0.0).build());
        let totals = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(6)
            .build();
        for (line, (what, figure)) in [
            tr("mixing uses"),
            tr("voices"),
            tr("waiting commands"),
            tr("device"),
        ]
        .into_iter()
        .zip(&game_totals)
        .enumerate()
        {
            figure.add_css_class("numeric");
            totals.attach(&aside(what), 0, line as i32, 1, 1);
            totals.attach(figure, 1, line as i32, 1, 1);
        }
        let (game_buses, game_events, game_parameters) = (holder(), holder(), holder());
        // What the game has at another value than the description that is open behind it.
        let game_differs = holder();
        let game_left = column(&[
            heading(tr("Buses")).upcast_ref(),
            game_buses.upcast_ref(),
            heading(tr("Not as the description says")).upcast_ref(),
            game_differs.upcast_ref(),
        ]);
        let game_right = column(&[
            heading(tr("Engine")).upcast_ref(),
            totals.upcast_ref(),
            heading(tr("Events playing")).upcast_ref(),
            game_events.upcast_ref(),
            heading(tr("Parameters")).upcast_ref(),
            game_parameters.upcast_ref(),
        ]);
        game_right.set_width_request(320);
        let game_panes = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&game_left)
            .end_child(&game_right)
            .position(640)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .vexpand(true)
            .build();
        // What the game said during the last period of time, so that the user can look back at it.
        // The user chooses a moment of it on the strip, and the rest of the window shows that moment.
        let game_history_shown: Rc<RefCell<HistoryShown>> = Rc::default();
        let game_history = gtk::DrawingArea::builder()
            .content_height(48)
            .hexpand(true)
            .focusable(true)
            .css_classes(["plan"])
            .tooltip_text(tr(
                "The part of the time that mixing used, over all the history that is kept. \
                 Click or drag to see the game at an earlier moment, or use the arrow keys. \
                 The End key goes back to the present.",
            ))
            .build();
        game_history.update_property(&[gtk::accessible::Property::Label(tr(
            "The moment of the game that is shown",
        ))]);
        game_history.set_draw_func({
            let shown = game_history_shown.clone();
            move |area, cr, width, height| draw_history(area, cr, width, height, &shown.borrow())
        });
        let game_summary = aside("");
        game_summary.set_hexpand(true);
        let game_now = gtk::Button::builder()
            .label(tr("Now"))
            .tooltip_text(tr("Go back to the present (End)"))
            .visible(false)
            .build();
        let keep_it = gtk::Button::builder()
            .label(tr("Save the history\u{2026}"))
            .tooltip_text(tr("Write the history of the game to a file. \
                 You can open the file later, or on another machine."))
            .action_name("win.keep")
            .build();
        let game_over_time = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .build();
        game_over_time.append(&game_summary);
        game_over_time.append(&game_now);
        game_over_time.append(&keep_it);
        let game_past = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .css_classes(["pane"])
            .build();
        game_past.append(&game_history);
        game_past.append(&game_over_time);
        let game = gtk::Box::new(gtk::Orientation::Vertical, 0);
        game.append(&game_head);
        game.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        game.append(&game_past);
        game.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        game.append(&game_panes);

        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&opened, Some("bank"));
        stack.add_named(&game, Some("game"));

        // The bar at the bottom: the engine as a whole.
        let state = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let loads = Rc::new(RefCell::new(LoadHistory::new(LOADS)));
        let game_loads: Rc<RefCell<Option<LoadHistory>>> = Rc::default();
        let load_curve = gtk::DrawingArea::builder()
            .content_width(120)
            .content_height(22)
            .valign(gtk::Align::Center)
            .tooltip_text(tr(
                "The part of the time that mixing used, during the last 30 seconds",
            ))
            .build();
        load_curve.set_draw_func({
            let (loads, game_loads) = (loads.clone(), game_loads.clone());
            // The loads of the game, while the studio looks into a game.
            move |area, cr, width, height| match game_loads.borrow().as_ref() {
                Some(loads) => draw_load(area, cr, width, height, loads),
                None => draw_load(area, cr, width, height, &loads.borrow()),
            }
        });
        let load_text = figure(26);
        let status = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["status"])
            .build();
        status.append(&state);
        status.append(&load_curve);
        status.append(&load_text);

        let all = gtk::Box::new(gtk::Orientation::Vertical, 0);
        all.append(&problem);
        all.append(&stack);
        all.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        all.append(&status);
        window.set_child(Some(&all));

        let action = |name: &str| {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(false);
            window.add_action(&action);
            action
        };
        let reload = action("reload");
        let (save, undo, redo) = (action("save"), action("undo"), action("redo"));
        let unwatch = action("unwatch");
        let keep = action("keep");
        let make_bank = [action("make-bank"), action("make-bank-as")];
        let save_as = action("save-as");

        let studio = Rc::new(Studio {
            window,
            session: RefCell::new(session),
            title,
            subtitle,
            reload,
            save,
            undo,
            redo,
            stack,
            buses,
            events,
            parameters,
            sounds,
            problems_button,
            problems_count,
            problems,
            problems_shown: RefCell::default(),
            find,
            find_playing,
            record,
            recorded,
            take: RefCell::new(None),
            nothing_found,
            playing_now: RefCell::default(),
            plan,
            place_text,
            nearer,
            wider,
            space,
            passes,
            speed,
            sound_speed,
            facing,
            held: Cell::new(Held::Source),
            occlusion: occlusion.clone(),
            obstruction: obstruction.clone(),
            add_source,
            remove_source,
            syncing: Cell::new(false),
            places: RefCell::new(Vec::new()),
            shift_text,
            inspector,
            inspector_title,
            inspector_form,
            editing: RefCell::new(None),
            strengths: RefCell::default(),
            strengths_apart: RefCell::default(),
            unfolded: RefCell::new(None),
            asked: RefCell::default(),
            edit_due: Cell::new(None),
            numbers: RefCell::default(),
            curves: RefCell::default(),
            curve_marked: Cell::new(None),
            shapes: RefCell::default(),
            leaving: Cell::new(false),
            problem,
            problem_bar,
            problem_text,
            state,
            load_text,
            load_curve,
            loads,
            rows: RefCell::default(),
            watch: RefCell::new(None),
            watch_asked,
            watch_at,
            unwatch,
            game_state,
            game_totals,
            game_buses,
            game_events,
            game_differs,
            differs: RefCell::new(Differs::Unknown),
            game_parameters,
            game_rows: RefCell::default(),
            game_loads,
            game_setting: Cell::new(false),
            game_touched: Cell::new(None),
            game_history,
            game_history_shown,
            game_summary,
            game_moment: Cell::new(None),
            game_now,
            keep,
            make_bank,
            save_as,
            heard: Cell::new(None),
            monitor: RefCell::new(None),
            reload_due: Cell::new(None),
            reading: RefCell::new(None),
            ticked: Cell::new(Instant::now()),
            timer: RefCell::new(None),
        });

        // The actions that the user can ask of the studio, with a button or with a key.
        let weak = Rc::downgrade(&studio);
        studio.reload.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.read_again();
                }
            }
        });
        studio.save.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.save();
                }
            }
        });
        studio.save_as.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.choose_where_to_save();
                }
            }
        });
        for (action, asks) in studio.make_bank.iter().zip([false, true]) {
            action.connect_activate({
                let weak = weak.clone();
                move |_, _| {
                    if let Some(studio) = weak.upgrade() {
                        studio.make_bank(asks);
                    }
                }
            });
        }
        for (action, back) in [(&studio.undo, true), (&studio.redo, false)] {
            let weak = weak.clone();
            action.connect_activate(move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.go(back);
                }
            });
        }
        done.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.inspect(None);
                }
            }
        });
        for (add, what) in [
            (&add_bus, New::Bus),
            (&add_event, New::Event),
            (&add_parameter, New::Parameter),
        ] {
            let weak = weak.clone();
            add.connect_clicked(move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.add(what);
                }
            });
        }
        add_sounds.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.choose_sounds();
                }
            }
        });
        // The lists follow what is typed at once.
        // The field also empties itself when it is told that the search is over.
        studio.find.connect_changed({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.show_found();
                }
            }
        });
        studio.find.connect_stop_search(|find| find.set_text(""));
        studio.find_playing.connect_toggled({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.show_found();
                }
            }
        });
        studio.record.connect_toggled({
            let weak = weak.clone();
            move |button| {
                if let Some(studio) = weak.upgrade() {
                    studio.record_as_asked(button.is_active());
                }
            }
        });
        let record = gio::SimpleAction::new("record", None);
        record.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.record.set_active(!studio.record.is_active());
                }
            }
        });
        studio.window.add_action(&record);
        let find = gio::SimpleAction::new("find", None);
        find.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.find.grab_focus();
                }
            }
        });
        studio.window.add_action(&find);
        let open = gio::SimpleAction::new("open", None);
        open.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    // Do not replace what was changed and not saved, unless the user wants that.
                    studio.settle(|studio| studio.choose());
                }
            }
        });
        studio.window.add_action(&open);
        let new = gio::SimpleAction::new("new", None);
        new.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.settle(|studio| studio.choose_new());
                }
            }
        });
        studio.window.add_action(&new);
        // The studio looks for a game at the place that the entry says.
        // The user asks for this with the button under the entry, or with the key that ends a line.
        let watch = gio::SimpleAction::new("watch", None);
        watch.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.watch_asked.popup();
                    studio.watch_at.grab_focus();
                }
            }
        });
        studio.window.add_action(&watch);
        let look_where_it_says = {
            let weak = weak.clone();
            move || {
                if let Some(studio) = weak.upgrade() {
                    studio.watch_asked.popdown();
                    let address = studio.watch_at.text();
                    studio.look_into(&address);
                }
            }
        };
        look.connect_clicked({
            let look = look_where_it_says.clone();
            move |_| look()
        });
        studio
            .watch_at
            .connect_activate(move |_| look_where_it_says());
        studio.unwatch.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.look_away();
                }
            }
        });
        studio.keep.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.choose_where_to_keep();
                }
            }
        });
        // The user looks at a moment of what the game said: the moment where the strip is pressed, or where the strip is dragged to, or where the keys move it.
        let looking_back = gtk::GestureDrag::new();
        looking_back.connect_drag_begin({
            let weak = weak.clone();
            move |_, x, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.game_history.grab_focus();
                    studio.look_back_at(x);
                }
            }
        });
        looking_back.connect_drag_update({
            let weak = weak.clone();
            move |drag, by_x, _| {
                if let (Some(studio), Some((x, _))) = (weak.upgrade(), drag.start_point()) {
                    studio.look_back_at(x + by_x);
                }
            }
        });
        studio.game_history.add_controller(looking_back);
        let moments = gtk::EventControllerKey::new();
        moments.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, _, _| {
                let Some(studio) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let span = studio.game_history_shown.borrow().span();
                let Some((first, last)) = span else {
                    return glib::Propagation::Proceed;
                };
                let at = studio.game_moment.get().unwrap_or(last);
                let to = match key {
                    gdk::Key::Left => Some((at - 1.0).max(first)),
                    gdk::Key::Right => Some(at + 1.0).filter(|to| *to < last),
                    gdk::Key::Home => Some(first),
                    gdk::Key::End => None,
                    _ => return glib::Propagation::Proceed,
                };
                studio.look_back(to);
                glib::Propagation::Stop
            }
        });
        studio.game_history.add_controller(moments);
        studio.game_now.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.look_back(None);
                }
            }
        });
        // Files that are dropped onto the window become sounds of the bank.
        // Dropped onto the list of the events, they also get an event that plays them (see `Studio::dropped`).
        studio.window.add_controller(studio.drop_place(Onto::Bank));
        studio
            .events
            .add_controller(studio.drop_place(Onto::Events));
        let stop_all = gio::SimpleAction::new("stop-all", None);
        stop_all.connect_activate({
            let weak = weak.clone();
            move |_, _| {
                if let Some(studio) = weak.upgrade() {
                    studio.session.borrow().stop_all();
                }
            }
        });
        studio.window.add_action(&stop_all);
        app.set_accels_for_action("win.open", &["<Control>o"]);
        app.set_accels_for_action("win.new", &["<Control>n"]);
        app.set_accels_for_action("win.reload", &["<Control>r", "F5"]);
        app.set_accels_for_action("win.save", &["<Control>s"]);
        app.set_accels_for_action("win.save-as", &["<Control><Shift>s"]);
        app.set_accels_for_action("win.find", &["<Control>f"]);
        app.set_accels_for_action("win.record", &["<Control><Shift>r"]);
        app.set_accels_for_action("win.make-bank", &["<Control>b"]);
        app.set_accels_for_action("win.make-bank-as", &["<Control><Shift>b"]);
        app.set_accels_for_action("win.undo", &["<Control>z"]);
        app.set_accels_for_action("win.redo", &["<Control><Shift>z", "<Control>y"]);
        app.set_accels_for_action("win.watch", &["<Control>g"]);
        app.set_accels_for_action("win.stop-all", &["Escape"]);
        app.set_accels_for_action("window.close", &["<Control>w", "<Control>q"]);

        volume.connect_value_changed({
            let weak = weak.clone();
            move |volume| {
                if let Some(studio) = weak.upgrade() {
                    let gain = levels::gain_of(volume.value() as f32);
                    studio.session.borrow_mut().set_volume(gain);
                }
            }
        });

        // The source and the listener go where the user drags them, or where the keys move them.
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin({
            let weak = weak.clone();
            move |_, x, y| {
                if let Some(studio) = weak.upgrade() {
                    studio.plan.grab_focus();
                    studio.press_plan(x, y);
                }
            }
        });
        drag.connect_drag_update({
            let weak = weak.clone();
            move |drag, by_x, by_y| {
                if let (Some(studio), Some((x, y))) = (weak.upgrade(), drag.start_point()) {
                    studio.drag_plan(x + by_x, y + by_y);
                }
            }
        });
        studio.plan.add_controller(drag);
        // With the right button of the mouse, the listener turns toward the pointer.
        let turn = gtk::GestureDrag::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        turn.connect_drag_begin({
            let weak = weak.clone();
            move |_, x, y| {
                if let Some(studio) = weak.upgrade() {
                    studio.plan.grab_focus();
                    studio.face_point(x, y);
                }
            }
        });
        turn.connect_drag_update({
            let weak = weak.clone();
            move |turn, by_x, by_y| {
                if let (Some(studio), Some((x, y))) = (weak.upgrade(), turn.start_point()) {
                    studio.face_point(x + by_x, y + by_y);
                }
            }
        });
        studio.plan.add_controller(turn);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, _, held| {
                let Some(studio) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let space = studio.space();
                // With Ctrl, the Left and Right keys turn the listener.
                if held.contains(gdk::ModifierType::CONTROL_MASK) {
                    let by = match key {
                        gdk::Key::Left => -TURN,
                        gdk::Key::Right => TURN,
                        _ => return glib::Propagation::Proceed,
                    };
                    studio.turn_listener(space.facing + by);
                    return glib::Propagation::Stop;
                }
                // The key of a number chooses the source with this number.
                let number = key.to_unicode().and_then(|key| key.to_digit(10));
                if let Some(number) = number.map(|number| number as usize) {
                    if number == 0 || number > space.sources.len() {
                        return glib::Propagation::Proceed;
                    }
                    studio.choose_source(number - 1);
                    return glib::Propagation::Stop;
                }
                // With Shift, the keys move the listener and not the source.
                let listener = held.contains(gdk::ModifierType::SHIFT_MASK);
                let place = if listener {
                    space.listener
                } else {
                    space.source()
                };
                let step = Plan::in_box(space.shown, 0.0, 0.0).step();
                let to = match key {
                    gdk::Key::plus | gdk::Key::KP_Add | gdk::Key::equal => {
                        studio.look(true);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::minus | gdk::Key::KP_Subtract => {
                        studio.look(false);
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Left => Place::new(place.right - step, place.ahead),
                    gdk::Key::Right => Place::new(place.right + step, place.ahead),
                    gdk::Key::Up => Place::new(place.right, place.ahead + step),
                    gdk::Key::Down => Place::new(place.right, place.ahead - step),
                    gdk::Key::Home if listener => {
                        studio.listener_home();
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Home => space.listener,
                    _ => return glib::Propagation::Proceed,
                };
                if listener {
                    studio.put_listener(to);
                } else {
                    studio.put_source(to);
                }
                glib::Propagation::Stop
            }
        });
        studio.plan.add_controller(keys);
        // The wheel of the mouse shows the plan from nearer or from further away, one step for each notch.
        let wheel = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::DISCRETE,
        );
        wheel.connect_scroll({
            let weak = weak.clone();
            move |_, _, down| {
                if let Some(studio) = weak.upgrade().filter(|_| down != 0.0) {
                    studio.look(down < 0.0);
                }
                glib::Propagation::Stop
            }
        });
        studio.plan.add_controller(wheel);
        for (button, nearer) in [(&studio.nearer, true), (&studio.wider, false)] {
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.look(nearer);
                }
            });
        }
        home.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    let listener = studio.space().listener;
                    studio.put_source(listener);
                }
            }
        });
        studio.facing.connect_value_changed({
            let weak = weak.clone();
            move |field| {
                if let Some(studio) = weak.upgrade() {
                    studio.turn_listener(field.value() as f32);
                }
            }
        });
        listener_home.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.listener_home();
                }
            }
        });
        studio.passes.connect_toggled({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.set_passing();
                }
            }
        });
        studio.speed.connect_value_changed({
            let weak = weak.clone();
            move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.set_passing();
                }
            }
        });
        studio.sound_speed.connect_value_changed({
            let weak = weak.clone();
            move |field| {
                if let Some(studio) = weak.upgrade() {
                    let speed = field.value() as f32;
                    studio.session.borrow_mut().set_speed_of_sound(speed);
                    // What is written about how the source is heard depends on this speed.
                    studio.show_source();
                }
            }
        });
        for (button, add) in [(&studio.add_source, true), (&studio.remove_source, false)] {
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(studio) = weak.upgrade() {
                    let changed = if add {
                        studio.session.borrow_mut().add_source()
                    } else {
                        studio.session.borrow_mut().remove_source()
                    };
                    if changed {
                        studio.show_chosen();
                    }
                }
            });
        }
        occlusion.connect_value_changed({
            let weak = weak.clone();
            move |slider| {
                if let Some(studio) = weak.upgrade().filter(|studio| !studio.syncing.get()) {
                    let hidden = slider.value() as f32;
                    studio.session.borrow_mut().set_occlusion(hidden);
                }
            }
        });
        obstruction.connect_value_changed({
            let weak = weak.clone();
            move |slider| {
                if let Some(studio) = weak.upgrade().filter(|studio| !studio.syncing.get()) {
                    let in_the_way = slider.value() as f32;
                    studio.session.borrow_mut().set_obstruction(in_the_way);
                }
            }
        });
        studio.show_source();

        // When the window is closed, the studio stops asking the engine.
        // After that, nothing holds the studio any longer, and the engine goes away with the studio.
        studio.window.connect_close_request(move |_| {
            if let Some(studio) = weak.upgrade() {
                // Do not close when something was changed and not saved, unless the user wants that.
                studio.make_changes();
                if studio.session.borrow().is_modified() && !studio.leaving.get() {
                    studio.settle(|studio| {
                        studio.leaving.set(true);
                        studio.window.close();
                    });
                    return glib::Propagation::Stop;
                }
                if let Some(timer) = studio.timer.borrow_mut().take() {
                    timer.remove();
                }
                if let Some(watch) = studio.watch.borrow_mut().as_mut() {
                    watch.give_back();
                }
                if let Some(monitor) = studio.monitor.borrow_mut().take() {
                    monitor.cancel();
                }
            }
            glib::Propagation::Proceed
        });
        studio
    }

    /// Shows the window, with the things that the command line asked for in it.
    fn start(self: &Rc<Self>, options: &Options) {
        let opened = options.description.as_ref().is_some_and(|description| {
            if options.new {
                // Do not write over a file that is there, because nobody was asked.
                self.create(description, false)
            } else {
                self.open_later(description)
            }
        });
        // While other threads read the sounds of the bank, the window is already there, and the rest waits for the bank.
        let waits = match self.reading.borrow_mut().as_mut() {
            Some(reading) => {
                reading.then = Some(options.clone());
                true
            }
            None => false,
        };
        self.window.present();

        self.ticked.set(Instant::now());
        let studio = self.clone();
        let timer = glib::timeout_add_local(TICK, move || {
            studio.tick();
            glib::ControlFlow::Continue
        });
        *self.timer.borrow_mut() = Some(timer);
        // To show the window takes time, and the short time of the options must not start before it.
        if !waits {
            self.begin(options, opened);
        }
    }

    /// Does what the options ask for after the description is open: the plan, what plays, what is recorded, and the picture of the window.
    /// `opened` says whether the description could be opened.
    /// The short time of the options starts now.
    fn begin(self: &Rc<Self>, options: &Options, opened: bool) {
        if let Some((right, ahead)) = options.at {
            self.put_source(Place::new(right, ahead));
        }
        // The other sources, after which the first source is the chosen source again.
        if !options.sources.is_empty() {
            {
                let mut session = self.session.borrow_mut();
                for (right, ahead) in &options.sources {
                    if session.add_source() {
                        session.set_place(Place::new(*right, *ahead));
                    }
                }
                session.choose(0);
            }
            self.show_chosen();
        }
        if let Some((right, ahead)) = options.listener {
            self.put_listener(Place::new(right, ahead));
        }
        if let Some(facing) = options.facing {
            self.turn_listener(facing);
        }
        if let Some(distance) = options.zoom {
            self.session.borrow_mut().set_shown(Some(distance));
            self.show_source();
        }
        if let Some(speed) = options.speed_of_sound {
            self.sound_speed.set_value(f64::from(speed));
        }
        if let Some(speed) = options.passing {
            self.speed.set_value(f64::from(speed));
            self.passes.set_active(true);
        }
        if opened {
            // The buses are told before anything plays, so that what plays into these buses is as they say from its start.
            // For each of the three options, the names that were given and the button that the option presses.
            type Button = fn(&BusWidgets) -> Option<gtk::ToggleButton>;
            let told: [(&[String], Button); 3] = [
                (&options.pause, |row| Some(row.pause.clone())),
                (&options.mute, |row| Some(row.mute.clone())),
                (&options.solo, |row| row.solo.clone()),
            ];
            for (names, button) in told {
                for name in names {
                    // The master comes first, so a name that the master shares with a bus of the bank is the name of the master here.
                    let rows = self.rows.borrow();
                    let row = rows.buses.iter().find(|row| row.bus.0 == *name);
                    let found = row.map(button);
                    drop(rows);
                    match found {
                        Some(Some(button)) => button.set_active(true),
                        // Only the master has no button for this.
                        Some(None) => self.say(tr("The master cannot be heard alone.")),
                        None => self.say(&say!("This bank has no bus named {name}.", name)),
                    }
                }
            }
            if let Some(words) = &options.find {
                self.find.set_text(words);
            }
            // The recording starts before anything plays, so that it holds everything that the options play.
            if options.record.is_some() {
                self.record.set_active(true);
            }
            for name in &options.play {
                if !self.session.borrow().play_named(name) {
                    self.say(&say!("This bank has no event named {name}.", name));
                }
            }
            for name in &options.hear {
                if !self.session.borrow_mut().hear_named(name) {
                    self.say(&say!("This bank has no sound named {name}.", name));
                }
            }
            if let Some(item) = &options.edit {
                self.inspect(Some(item.clone()));
                if self.editing.borrow().is_none() {
                    self.say(tr("This bank does not have the item that --edit names."));
                }
            }
        }
        if let Some(address) = &options.watch {
            self.look_into(address);
        }

        // What was recorded is written after the short time, before the picture of the window is drawn.
        if let Some(file) = options.record.clone() {
            let weak = Rc::downgrade(self);
            let after = Duration::from_secs_f32(options.after);
            let leaves = options.screenshot.is_none();
            glib::timeout_add_local_once(after, move || {
                let Some(studio) = weak.upgrade() else { return };
                if studio.end_recording() {
                    studio.write_take_in(&file);
                }
                if leaves {
                    studio.window.close();
                }
            });
        }
        if let Some(file) = options.screenshot.clone() {
            let weak = Rc::downgrade(self);
            let after = Duration::from_secs_f32(options.after);
            glib::timeout_add_local_once(after, move || Self::draw_and_leave(weak, file, 0));
        }
    }

    /// Draws the window into `file` and closes the window.
    /// This is done once there is a window to draw, and there may be no window yet.
    /// So the function asks again a few times, with a tenth of a second between two tries, and then gives up.
    fn draw_and_leave(weak: std::rc::Weak<Self>, file: PathBuf, tried: u32) {
        let Some(studio) = weak.upgrade() else { return };
        match studio.draw_into(&file) {
            Ok(()) => {}
            Err(_) if tried < 50 => {
                glib::timeout_add_local_once(Duration::from_millis(100), move || {
                    Self::draw_and_leave(weak, file, tried + 1)
                });
                return;
            }
            Err(error) => {
                eprintln!(
                    "arioso-studio: {}",
                    say!(
                        "cannot write the picture to {file}: {error}",
                        file = file.display().to_string(),
                        error = error.to_string()
                    )
                );
                FAILED.store(true, Ordering::Relaxed);
            }
        }
        studio.window.close();
    }

    /// Says that something went wrong, at the top of the window and to the user who started the studio from a terminal.
    fn say(&self, what: &str) {
        eprintln!("arioso-studio: {what}");
        self.problem_bar.remove_css_class("note");
        self.problem_bar.add_css_class("problem");
        self.problem_text.set_label(what);
        self.problem.set_reveal_child(true);
    }

    /// Shows a message about the action that was just done, at the top of the window.
    /// This message is for an action that went well.
    fn tell(&self, what: &str) {
        self.problem_bar.remove_css_class("problem");
        self.problem_bar.add_css_class("note");
        self.problem_text.set_label(what);
        self.problem.set_reveal_child(true);
    }

    /// Asks the user which description to open, and opens this description.
    fn choose(self: &Rc<Self>) {
        let descriptions = gtk::FileFilter::new();
        descriptions.set_name(Some(tr("Bank descriptions (*.ron)")));
        descriptions.add_pattern("*.ron");
        let kept = gtk::FileFilter::new();
        kept.set_name(Some(tr("History of a game (*.profiles)")));
        kept.add_pattern(&format!("*.{}", watch::KEPT_AS));
        let any = gtk::FileFilter::new();
        any.set_name(Some(tr("All files")));
        any.add_pattern("*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&descriptions);
        filters.append(&kept);
        filters.append(&any);
        let dialog = gtk::FileDialog::builder()
            .title(tr(
                "Open the description of a bank, or the history of a game",
            ))
            .modal(true)
            .filters(&filters)
            .build();
        // The dialog starts in the folder of the description that is open.
        if let Some(folder) = self.session.borrow().path().and_then(Path::parent) {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            let path = chosen.ok().and_then(|file| file.path());
            if let (Some(studio), Some(path)) = (weak.upgrade(), path) {
                studio.open_later(&path);
            }
        });
    }

    /// Opens the description at `path`.
    /// The result says whether the studio could open the description.
    fn open(self: &Rc<Self>, path: &Path) -> bool {
        // Use the whole path of the file.
        // The studio watches the file by its whole path.
        // The studio also uses the whole path to know when a file is "the same description again".
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        // The name of the file shows that the file is not a description.
        // The file holds what a game said, kept in a file.
        if watch::is_named_as_kept(&path) {
            return self.look_at_kept(&path);
        }
        let result = self.session.borrow_mut().open(&path);
        self.opened(&path, result)
    }

    /// Opens the description at `path` when its sound files are read.
    /// Other threads read and decode these files, so the window does not wait for them, and the bank that is open plays on during this time.
    /// A description with nothing to read is opened at once.
    /// The result says whether the studio could already open it.
    fn open_later(self: &Rc<Self>, path: &Path) -> bool {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let warming = if watch::is_named_as_kept(&path) {
            None
        } else {
            self.session.borrow().warm(&path)
        };
        match warming {
            Some(warming) => {
                self.read_sounds(path, warming, false);
                false
            }
            None => self.open(&path),
        }
    }

    /// Keeps the work of the threads that read the sound files of the description at `path`, and says that they are being read.
    fn read_sounds(&self, path: PathBuf, warming: Warming, refresh: bool) {
        *self.reading.borrow_mut() = Some(Reading {
            path,
            warming,
            refresh,
            said: (usize::MAX, 0),
            then: None,
        });
    }

    /// Looks at the threads that read sound files, if there are such threads.
    /// The studio says how far they are.
    /// When they are done, the studio opens the description that the files belong to, or looks at its file again.
    fn read_on(self: &Rc<Self>) {
        let mut holder = self.reading.borrow_mut();
        let Some(reading) = holder.as_mut() else {
            return;
        };
        let (done, total) = reading.warming.look();
        if done < total {
            if reading.said != (done, total) {
                reading.said = (done, total);
                let name = reading.path.file_name().unwrap_or(reading.path.as_os_str());
                let name = name.to_string_lossy().into_owned();
                drop(holder);
                self.tell(&say!(
                    "Reading the sounds of {name}: {done} of {total}.",
                    name,
                    done,
                    total
                ));
            }
            return;
        }
        let Some(reading) = holder.take() else { return };
        drop(holder);
        // What the studio said about the reading is over.
        self.problem.set_reveal_child(false);
        if reading.refresh {
            let result = self.session.borrow_mut().refresh_warm(reading.warming);
            self.refreshed(result);
        } else {
            let result = self
                .session
                .borrow_mut()
                .open_warm(&reading.path, reading.warming);
            let opened = self.opened(&reading.path, result);
            if let Some(options) = reading.then {
                self.begin(&options, opened);
            }
        }
    }

    /// Shows what a game said, from the file at `path` where it was kept.
    /// The studio shows it in the same way as a game that the studio watches.
    /// The result says whether the studio could show it.
    fn look_at_kept(self: &Rc<Self>, path: &Path) -> bool {
        let name = path.file_name().unwrap_or(path.as_os_str());
        match Watch::kept(path) {
            Ok(kept) => {
                self.make_changes();
                self.forget_game();
                *self.game_loads.borrow_mut() = Some(kept.loads().clone());
                *self.watch.borrow_mut() = Some(kept);
                self.game_moment.set(None);
                self.problem.set_reveal_child(false);
                self.stack.set_visible_child_name("game");
                self.show_state();
                self.show_game(Instant::now());
                true
            }
            Err(error) => {
                self.say(&format!("{}: {error}", name.to_string_lossy()));
                false
            }
        }
    }

    /// Asks the user where to keep what the game said, and keeps it there.
    fn choose_where_to_keep(self: &Rc<Self>) {
        let kept = gtk::FileFilter::new();
        kept.set_name(Some(tr("History of a game (*.profiles)")));
        kept.add_pattern(&format!("*.{}", watch::KEPT_AS));
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&kept);
        let dialog = gtk::FileDialog::builder()
            .title(tr("Save the history of the game"))
            .modal(true)
            .filters(&filters)
            .initial_name(format!("game.{}", watch::KEPT_AS))
            .accept_label(tr("Save"))
            .build();
        let weak = Rc::downgrade(self);
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            let path = chosen.ok().and_then(|file| file.path());
            if let (Some(studio), Some(path)) = (weak.upgrade(), path) {
                studio.keep_in(&path);
            }
        });
    }

    /// Writes what the game said to the file at `path`, all that the studio still keeps of it.
    /// The studio gives the file the name ending that such a file has, whatever name was given.
    /// The result says whether the studio could write the file.
    fn keep_in(&self, path: &Path) -> bool {
        let path = if watch::is_named_as_kept(path) {
            path.to_owned()
        } else {
            let mut named = path.as_os_str().to_owned();
            named.push(format!(".{}", watch::KEPT_AS));
            PathBuf::from(named)
        };
        let watch = self.watch.borrow();
        let Some(watch) = watch.as_ref() else {
            return false;
        };
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy();
        match watch.keep(&path) {
            Ok(()) => {
                self.tell(&say!(
                    "The history of the game, {long} long, is saved in {name}.",
                    long = watch::lasted(watch.history().seconds()),
                    name
                ));
                true
            }
            Err(error) => {
                self.say(&say!(
                    "Cannot write {name}: {error}",
                    name,
                    error = error.to_string()
                ));
                false
            }
        }
    }

    /// Shows the game as it was at the moment that one point of the strip stands for.
    /// The point is given by its distance from the left edge of the strip.
    fn look_back_at(self: &Rc<Self>, x: f64) {
        let span = self.game_history_shown.borrow().span();
        let width = f64::from(self.game_history.width());
        if let Some((first, last)) = span.filter(|_| width > 0.0) {
            let along = (x / width).clamp(0.0, 1.0);
            self.look_back(Some(first + along * (last - first)));
        }
    }

    /// Shows the game as it was at the given moment.
    /// The moment is counted in the same way as the history of the game counts time.
    /// With no moment, the studio shows the game as it is now.
    fn look_back(self: &Rc<Self>, moment: Option<f64>) {
        self.game_moment
            .set(moment.filter(|moment| moment.is_finite()));
        self.game_rows.borrow_mut().fresh = false;
        self.show_game(Instant::now());
    }

    /// Asks the user where to create the new description of a bank, and creates it there.
    fn choose_new(self: &Rc<Self>) {
        let descriptions = gtk::FileFilter::new();
        descriptions.set_name(Some(tr("Bank descriptions (*.ron)")));
        descriptions.add_pattern("*.ron");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&descriptions);
        let dialog = gtk::FileDialog::builder()
            .title(tr("Create a new bank"))
            .modal(true)
            .filters(&filters)
            .initial_name("bank.ron")
            .accept_label(tr("Create"))
            .build();
        // The dialog starts in the folder of the description that is open.
        if let Some(folder) = self.session.borrow().path().and_then(Path::parent) {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let weak = Rc::downgrade(self);
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            let path = chosen.ok().and_then(|file| file.path());
            if let (Some(studio), Some(path)) = (weak.upgrade(), path) {
                let (path, over) = structure::description_at(&path);
                studio.create(&path, over);
            }
        });
    }

    /// Creates a new description at `path`, and opens it.
    /// If `over` is set, because this is what was asked, the new description replaces the file that is already there.
    /// The result says whether the studio could do it.
    fn create(self: &Rc<Self>, path: &Path, over: bool) -> bool {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let result = self.session.borrow_mut().create(&path, over);
        self.opened(&path, result)
    }

    /// Reads the open description again from its file, even if the description was changed in the studio.
    /// The user can undo this reading.
    fn read_again(self: &Rc<Self>) {
        self.make_changes();
        let path = self.session.borrow().path().map(Path::to_owned);
        if let Some(path) = path {
            self.open_later(&path);
        }
    }

    /// The name of the file that is open, to use in a message about this file.
    fn file_name(&self) -> String {
        let session = self.session.borrow();
        let name = session.path().and_then(Path::file_name);
        name.map_or_else(String::new, |name| name.to_string_lossy().into_owned())
    }

    /// Looks at the file of the description again, because something wrote to this file.
    /// The studio reads the file, unless this would replace changes that were made in the studio.
    fn look_again(self: &Rc<Self>) {
        self.make_changes();
        // The studio first finds out whether it would read the file, which takes no time.
        // Only then are the sound files read, on other threads.
        let would = self.session.borrow().would_refresh();
        let warming = match (&would, self.session.borrow().path()) {
            (Ok(Refreshed::Read), Some(path)) => {
                let warming = self.session.borrow().warm(path);
                warming.map(|warming| (path.to_owned(), warming))
            }
            _ => None,
        };
        match warming {
            Some((path, warming)) => self.read_sounds(path, warming, true),
            None => {
                let result = self.session.borrow_mut().refresh();
                self.refreshed(result);
            }
        }
    }

    /// Shows the result of looking at the file of the description again.
    fn refreshed(self: &Rc<Self>, result: Result<Refreshed, OpenError>) {
        match result {
            Ok(Refreshed::Same) => {}
            Ok(Refreshed::Read) => self.changed(false),
            Ok(Refreshed::Apart) => self.say(&say!(
                "Another program changed {file}, and the bank was also changed here. \
                 Save (Ctrl+S) to keep the changes made here, or read the file again (Ctrl+R) to \
                 take the changes of the other program.",
                file = self.file_name()
            )),
            Err(error) => self.say(&format!("{}: {error}", self.file_name())),
        }
    }

    /// Writes the description to its file.
    /// The result says whether the studio could write it.
    fn save(self: &Rc<Self>) -> bool {
        self.make_changes();
        let result = self.session.borrow_mut().save();
        match result {
            Ok(()) => {
                self.show_state();
                true
            }
            Err(error) => {
                self.say(&say!(
                    "Cannot save {file}: {error}",
                    file = self.file_name(),
                    error = error.to_string()
                ));
                false
            }
        }
    }

    /// Asks the user for another file for the description, and saves the description there.
    fn choose_where_to_save(self: &Rc<Self>) {
        self.make_changes();
        let Some(now) = self.session.borrow().path().map(Path::to_owned) else {
            return;
        };
        let descriptions = gtk::FileFilter::new();
        descriptions.set_name(Some(tr("Bank descriptions (*.ron)")));
        descriptions.add_pattern("*.ron");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&descriptions);
        let mut dialog = gtk::FileDialog::builder()
            .title(tr("Save the description under another name"))
            .modal(true)
            .filters(&filters)
            .accept_label(tr("Save"));
        if let Some(name) = now.file_name() {
            dialog = dialog.initial_name(name.to_string_lossy());
        }
        if let Some(folder) = now.parent().filter(|folder| folder.is_dir()) {
            dialog = dialog.initial_folder(&gio::File::for_path(folder));
        }
        let weak = Rc::downgrade(self);
        dialog
            .build()
            .save(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
                let path = chosen.ok().and_then(|file| file.path());
                if let (Some(studio), Some(path)) = (weak.upgrade(), path) {
                    // (A name with nothing after a dot gets the ending that descriptions have.)
                    let (path, _) = structure::description_at(&path);
                    studio.save_as_in(&path);
                }
            });
    }

    /// Saves the description in the file at `path`, and goes on with this file.
    /// The result says whether the studio could write the file.
    fn save_as_in(self: &Rc<Self>, path: &Path) -> bool {
        self.make_changes();
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let result = self.session.borrow_mut().save_as(&path);
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy();
        match result {
            Ok(moved) => {
                // The lists say the files of the sounds, and the studio now watches the new file.
                self.changed(false);
                self.tell(&if moved {
                    say!("The description is now in {name}, in another folder. \
                         It names the files of its sounds from there, and the changes from before can no longer be undone.", name)
                } else {
                    say!("The description is now in {name}.", name)
                });
                true
            }
            Err(error) => {
                self.say(&say!(
                    "Cannot save in {name}: {error}",
                    name,
                    error = error.to_string()
                ));
                false
            }
        }
    }

    /// Starts to record what the studio plays, or stops and asks where to write what was recorded, as the button says.
    fn record_as_asked(self: &Rc<Self>, on: bool) {
        if !on {
            if self.end_recording() {
                self.choose_where_to_write_take();
            }
            return;
        }
        let started = self.session.borrow_mut().start_recording();
        if !started {
            // (The button is put back as it was, which calls this function again, with nothing to stop.)
            self.record.set_active(false);
            self.say(tr(
                "Open a bank or create one, and then record what it plays.",
            ));
            return;
        }
        self.take.replace(None);
        self.recorded.set_label(&take::clock(0.0));
        self.recorded.set_visible(true);
        self.record.add_css_class("destructive-action");
    }

    /// Stops to record, and keeps what was recorded until it is written.
    /// The result says whether the studio was recording.
    fn end_recording(&self) -> bool {
        let Some(take) = self.session.borrow_mut().stop_recording() else {
            return false;
        };
        self.take.replace(Some(take));
        self.recorded.set_visible(false);
        self.record.remove_css_class("destructive-action");
        self.record.set_active(false);
        true
    }

    /// Asks the user where to write what was recorded, and writes it there.
    /// The studio offers a file beside the description, with a name that no file has yet.
    fn choose_where_to_write_take(self: &Rc<Self>) {
        let sounds = gtk::FileFilter::new();
        sounds.set_name(Some(tr("Sound (*.wav)")));
        sounds.add_pattern("*.wav");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&sounds);
        let mut dialog = gtk::FileDialog::builder()
            .title(tr("Write what was recorded"))
            .modal(true)
            .filters(&filters)
            .accept_label(tr("Write"));
        if let Some(offered) = self.session.borrow().take_file_to_offer() {
            if let Some(name) = offered.file_name() {
                dialog = dialog.initial_name(name.to_string_lossy());
            }
            if let Some(folder) = offered.parent().filter(|folder| folder.is_dir()) {
                dialog = dialog.initial_folder(&gio::File::for_path(folder));
            }
        }
        let weak = Rc::downgrade(self);
        dialog
            .build()
            .save(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
                let Some(studio) = weak.upgrade() else { return };
                match chosen.ok().and_then(|file| file.path()) {
                    Some(path) => {
                        studio.write_take_in(&path);
                    }
                    // The user closed the dialog and chose no file.
                    None => {
                        if studio.take.take().is_some() {
                            studio.tell(tr(
                                "What was recorded is not kept, because no file was chosen.",
                            ));
                        }
                    }
                }
            });
    }

    /// Writes what was recorded as a WAV file at `path`, and says what was written.
    /// A name with no ending gets the ending of a WAV file.
    /// The result says whether there was something to write, and the studio could write it.
    fn write_take_in(&self, path: &Path) -> bool {
        let Some(take) = self.take.take() else {
            return false;
        };
        let path = match path.extension() {
            Some(_) => path.to_owned(),
            None => path.with_extension("wav"),
        };
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy();
        match take.write(&path) {
            Ok(()) => {
                self.tell(&say!(
                    "{name} holds what was recorded: {what}.",
                    name,
                    what = take.said()
                ));
                true
            }
            Err(error) => {
                self.say(&say!(
                    "Cannot write {name}: {error}",
                    name,
                    error = error.to_string()
                ));
                false
            }
        }
    }

    /// Makes the file of the bank that is open, for a game to load.
    /// The file is the file where the bank was made the last time.
    /// The studio asks for the file when the bank was not made yet, and when `asks` says so.
    fn make_bank(self: &Rc<Self>, asks: bool) {
        self.make_changes();
        let made_in = self.session.borrow().bank_file().map(Path::to_owned);
        match made_in.filter(|_| !asks) {
            Some(path) => {
                self.make_bank_in(&path);
            }
            None => self.choose_where_to_make_bank(),
        }
    }

    /// Asks the user where to write the file of the bank, and writes it there.
    /// The studio offers the file where the bank was made the last time, or a file beside the description.
    fn choose_where_to_make_bank(self: &Rc<Self>) {
        let Some(offered) = self.session.borrow().bank_file_to_offer() else {
            return;
        };
        let banks = gtk::FileFilter::new();
        banks.set_name(Some(tr("Sound bank (*.bank)")));
        banks.add_pattern("*.bank");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&banks);
        let mut dialog = gtk::FileDialog::builder()
            .title(tr("Make the file of the bank"))
            .modal(true)
            .filters(&filters)
            .accept_label(tr("Make"));
        if let Some(name) = offered.file_name() {
            dialog = dialog.initial_name(name.to_string_lossy());
        }
        if let Some(folder) = offered.parent().filter(|folder| folder.is_dir()) {
            dialog = dialog.initial_folder(&gio::File::for_path(folder));
        }
        let weak = Rc::downgrade(self);
        dialog
            .build()
            .save(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
                let path = chosen.ok().and_then(|file| file.path());
                if let (Some(studio), Some(path)) = (weak.upgrade(), path) {
                    studio.make_bank_in(&path);
                }
            });
    }

    /// Writes the file of the bank at `path`, and says what was written.
    /// The result says whether the studio could write the file.
    fn make_bank_in(&self, path: &Path) -> bool {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy();
        let mut session = self.session.borrow_mut();
        let result = session.make_bank(path);
        let not_saved = session.is_modified();
        drop(session);
        match result {
            Ok(made) => {
                let what = made.said();
                self.tell(&if not_saved {
                    say!(
                        "The bank is in {name}: {what}. It holds the changes that are not saved \
                         yet.",
                        name,
                        what
                    )
                } else {
                    say!("The bank is in {name}: {what}.", name, what)
                });
                true
            }
            Err(error) => {
                self.say(&say!(
                    "Cannot make {name}: {error}",
                    name,
                    error = error.to_string()
                ));
                false
            }
        }
    }

    /// Undoes the last change, or makes this change again after it was undone.
    fn go(self: &Rc<Self>, back: bool) {
        self.make_changes();
        let result = {
            let mut session = self.session.borrow_mut();
            if back { session.undo() } else { session.redo() }
        };
        match result {
            Ok(_) => self.changed(false),
            Err(error) => self.say(&error.to_string()),
        }
    }

    /// Does `then`, but only after the changes that are not saved have been saved or given up, if there are such changes.
    /// The studio asks the user what to do with these changes.
    /// If the user does not want to continue, the studio does not do `then` at all.
    fn settle(self: &Rc<Self>, then: impl FnOnce(&Rc<Self>) + 'static) {
        self.make_changes();
        if !self.session.borrow().is_modified() {
            return then(self);
        }
        let question = gtk::AlertDialog::builder()
            .modal(true)
            .message(say!("Save the changes to {file}?", file = self.file_name()))
            .detail(tr("The changes are not written to the file yet."))
            .buttons([tr("Cancel"), tr("Do not save"), tr("Save")])
            .cancel_button(0)
            .default_button(2)
            .build();
        let weak = Rc::downgrade(self);
        question.choose(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            let Some(studio) = weak.upgrade() else { return };
            match chosen {
                Ok(2) if studio.save() => then(&studio),
                Ok(1) => then(&studio),
                _ => {}
            }
        });
    }

    /// Makes the changes that were asked for in the form, if any changes are waiting.
    fn make_changes(self: &Rc<Self>) {
        self.edit_due.set(None);
        let asked = std::mem::take(&mut *self.asked.borrow_mut());
        if asked.is_empty() {
            return;
        }
        let mut refused = None;
        for edit in &asked {
            let result = self.session.borrow_mut().edit(edit);
            if let Err(error) = result {
                refused = Some(error);
                break;
            }
        }
        match refused {
            None => self.changed(true),
            // The form shows again the values that are in the description, not the values that were asked for.
            Some(error) => {
                self.changed(false);
                self.say(&error.to_string());
            }
        }
    }

    /// Takes a change that the entry on the given line of the form asks for.
    /// The studio makes this change a short time later.
    fn ask(&self, line: usize, change: impl Fn(&Entry) -> Option<Edit>) {
        let edit = self
            .editing
            .borrow()
            .as_ref()
            .and_then(|(_, form)| form.entries.get(line))
            .and_then(change);
        let Some(edit) = edit else { return };
        let mut asked = self.asked.borrow_mut();
        // For one value, only the last change that was asked for counts.
        asked.retain(|waiting| waiting.way() != edit.way());
        asked.push(edit);
        self.edit_due.set(Some(Instant::now() + SETTLE_EDIT));
    }

    /// The entry on the given line of the form that is shown.
    fn entry(&self, line: usize) -> Option<Entry> {
        let editing = self.editing.borrow();
        let (_, form) = editing.as_ref()?;
        form.entries.get(line).cloned()
    }

    /// Does at once the action that the entry on the given line of the form is asked to do.
    /// The action adds something, removes something, or gives something another name.
    fn act(self: &Rc<Self>, line: usize, act: Act) {
        let Some(asked) = self.entry(line) else {
            return;
        };
        // The changes that were asked for before are made first.
        // If, after these changes, the form no longer has the same entry on this line, then the action was asked of another entry.
        self.make_changes();
        let Some(entry) = self.entry(line).filter(|entry| entry.is_like(&asked)) else {
            return;
        };
        let change = match act {
            Act::Gone => entry.gone,
            Act::Do => entry.action().cloned(),
            Act::Pick(picked) => entry.pick(picked).cloned(),
            Act::Point(input, output) => entry.point(input, output),
            Act::Name(name) => {
                let item = self.editing.borrow().as_ref().map(|(item, _)| item.clone());
                let renamed = match (self.session.borrow().bank(), item) {
                    (Some(bank), Some(item)) => structure::renamed(bank, &item, &name),
                    _ => Ok(None),
                };
                renamed.unwrap_or_else(|why| {
                    self.say(&why);
                    None
                })
            }
        };
        if let Some(change) = change {
            self.make(&change);
        }
    }

    /// Makes a change that is made at once and as one whole change, and shows the result.
    fn make(self: &Rc<Self>, change: &Change) {
        let result = self.session.borrow_mut().make(change);
        match result {
            Ok(()) => {
                let nothing_yet = || Form {
                    title: String::new(),
                    entries: Vec::new(),
                };
                match &change.then {
                    Then::Stay => {}
                    Then::Close => *self.editing.borrow_mut() = None,
                    Then::Inspect(item) => {
                        *self.editing.borrow_mut() = Some((item.clone(), nothing_yet()));
                    }
                }
                self.changed(false);
                if let Some(note) = &change.note {
                    self.tell(note);
                }
            }
            Err(error) => {
                self.changed(false);
                self.say(&error.to_string());
            }
        }
    }

    /// Adds a new item to the bank, with a name that no other item has, and opens the form of this item.
    fn add(self: &Rc<Self>, what: New) {
        self.make_changes();
        let change = self.session.borrow().bank().map(|bank| match what {
            New::Bus => structure::new_bus(bank),
            New::Event => structure::new_event(bank),
            New::Parameter => structure::new_parameter(bank),
        });
        if let Some(change) = change {
            self.make(&change);
        }
    }

    /// Asks the user which files to add as sounds, and adds these files.
    fn choose_sounds(self: &Rc<Self>) {
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        for filter in sound_file_filters() {
            filters.append(&filter);
        }
        let dialog = gtk::FileDialog::builder()
            .title(tr("Add sounds to the bank"))
            .modal(true)
            .filters(&filters)
            .build();
        // The dialog starts in the folder of the description.
        // The sounds of a description are most often in this folder, or near it.
        if let Some(folder) = self.session.borrow().path().and_then(Path::parent) {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let weak = Rc::downgrade(self);
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            let (Some(studio), Ok(chosen)) = (weak.upgrade(), chosen) else {
                return;
            };
            let files: Vec<PathBuf> = (0..chosen.n_items())
                .filter_map(|place| chosen.item(place).and_downcast::<gio::File>()?.path())
                .collect();
            studio.add_sounds(&files);
        });
    }

    /// Makes the thing that takes the files that the user drops onto one place of the window.
    /// What is done with the files is done a moment later, because it can build again the place where they were dropped.
    fn drop_place(self: &Rc<Self>, onto: Onto) -> gtk::DropTarget {
        let place = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let weak = Rc::downgrade(self);
        place.connect_drop(move |_, dropped, _, _| {
            let (Ok(list), Some(studio)) = (dropped.get::<gdk::FileList>(), weak.upgrade()) else {
                return false;
            };
            let files: Vec<PathBuf> = list.files().iter().filter_map(|file| file.path()).collect();
            let onto = onto.clone();
            glib::idle_add_local_once(move || studio.dropped(&files, &onto));
            true
        });
        place
    }

    /// Does what the user asks by dropping `files` onto the place `onto` of the window.
    ///
    /// One file that is a description, or the history of a game, is opened.
    /// Sound files become sounds of the bank, and an event plays them when they are dropped onto an event or onto the list of the events (see [`structure::dropped`]).
    /// The other files are left out, and the studio says so.
    fn dropped(self: &Rc<Self>, files: &[PathBuf], onto: &Onto) {
        let ends_with = |file: &Path, endings: &[&str]| {
            let ending = file.extension().and_then(|ending| ending.to_str());
            ending.is_some_and(|ending| endings.iter().any(|one| ending.eq_ignore_ascii_case(one)))
        };
        if let [one] = files
            && (ends_with(one, &["ron"]) || watch::is_named_as_kept(one))
        {
            let one = one.clone();
            // Do not replace what was changed and not saved, unless the user wants that.
            self.settle(move |studio| {
                studio.open_later(&one);
            });
            return;
        }
        let sounds: Vec<PathBuf> = files
            .iter()
            .filter(|file| ends_with(file, &["wav", "ogg"]))
            .cloned()
            .collect();
        if sounds.is_empty() {
            self.say(tr("None of these files is a sound file (.wav or .ogg)."));
            return;
        }
        self.make_changes();
        let change = {
            let session = self.session.borrow();
            let folder = session.path().and_then(Path::parent);
            match (session.bank(), session.model(), folder) {
                (Some(bank), Some(model), Some(folder)) => {
                    let files_of: Vec<String> = model
                        .sounds
                        .iter()
                        .map(|sound| sound.file.clone())
                        .collect();
                    structure::dropped(bank, folder, &sounds, &files_of, onto)
                }
                _ => Err(
                    tr("Open a bank or create one, and then drop sound files onto it.").to_owned(),
                ),
            }
        };
        match change {
            Ok(change) => {
                self.make(&change);
                let left_out = files.len() - sounds.len();
                // (A problem that the change met is said in place of this.)
                if left_out > 0 && !self.problem.reveals_child() {
                    self.tell(&say_n!(
                        "{n} file was left out, because it is not a sound file.",
                        "{n} files were left out, because they are not sound files.",
                        n = left_out
                    ));
                }
            }
            Err(why) => self.say(&why),
        }
    }

    /// Asks the user for the file that the sound on the given line of the form uses from now on.
    fn choose_sound_file(self: &Rc<Self>, line: usize) {
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        for filter in sound_file_filters() {
            filters.append(&filter);
        }
        let dialog = gtk::FileDialog::builder()
            .title(tr("Choose the file of the sound"))
            .modal(true)
            .filters(&filters)
            .build();
        // The dialog starts in the folder of the description, where the sounds of a description most often are.
        if let Some(folder) = self.session.borrow().path().and_then(Path::parent) {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            let file = chosen.ok().and_then(|file| file.path());
            if let (Some(studio), Some(file)) = (weak.upgrade(), file) {
                studio.set_sound_file(line, &file);
            }
        });
    }

    /// Makes the sound on the given line of the form use `file`.
    /// The description names the file from its own folder.
    /// The studio then loads the bank with this file, and if the file is not a sound that the engine reads, the studio says so and changes nothing.
    fn set_sound_file(self: &Rc<Self>, line: usize, file: &Path) {
        self.make_changes();
        let folder = self
            .session
            .borrow()
            .path()
            .and_then(Path::parent)
            .map(Path::to_owned);
        let (Some(entry), Some(folder)) = (self.entry(line), folder) else {
            return;
        };
        let Some(named) = structure::named_from(&folder, file) else {
            self.say(&say!(
                "{file} has a name that cannot be written in a description.",
                file = file.display().to_string()
            ));
            return;
        };
        if let Some(change) = entry.file(&named) {
            self.make(&change);
        }
    }

    /// Adds one sound to the bank for each file of `files`.
    fn add_sounds(self: &Rc<Self>, files: &[PathBuf]) {
        if files.is_empty() {
            return;
        }
        self.make_changes();
        let change = {
            let session = self.session.borrow();
            let folder = session.path().and_then(Path::parent);
            match (session.bank(), folder) {
                (Some(bank), Some(folder)) => structure::new_sounds(bank, folder, files),
                _ => return,
            }
        };
        match change {
            Ok(change) => self.make(&change),
            Err(why) => self.say(&why),
        }
    }

    /// Shows what the description says now, after the description was changed.
    /// `by_the_form` is true if the form made the change.
    /// In this case the form stays as it is, if the form still asks for the same things.
    fn changed(self: &Rc<Self>, by_the_form: bool) {
        self.problem.set_reveal_child(false);
        self.show();
        self.show_form(by_the_form);
    }

    /// Opens the form of `item` beside the bank, or closes the form that is open.
    fn inspect(self: &Rc<Self>, item: Option<Item>) {
        self.make_changes();
        *self.editing.borrow_mut() = item.map(|item| {
            let nothing_yet = Form {
                title: String::new(),
                entries: Vec::new(),
            };
            (item, nothing_yet)
        });
        self.show_form(false);
    }

    /// Shows the form of the item that is being changed, with the values that the description has now.
    /// `keep` leaves the widgets that are already there, if the form still asks for the same things.
    /// These widgets show what was asked for.
    fn show_form(self: &Rc<Self>, keep: bool) {
        let item = self.editing.borrow().as_ref().map(|(item, _)| item.clone());
        let form = item.and_then(|item| Some((self.session.borrow().form(&item)?, item)));
        let Some((form, item)) = form else {
            // No item is being changed, or the item that was being changed no longer exists.
            *self.editing.borrow_mut() = None;
            self.inspector.set_visible(false);
            return;
        };
        let as_shown = keep
            && self
                .editing
                .borrow()
                .as_ref()
                .is_some_and(|(_, shown)| shown.is_like(&form));
        if as_shown {
            self.move_loop_ranges(&form);
        } else {
            self.build_form(&form);
        }
        *self.editing.borrow_mut() = Some((item, form));
        self.inspector.set_visible(true);
    }

    /// Gives the two ends of the part that repeats the ranges that they have in `form`.
    /// Neither end goes past the other, so the range of one end changes when the other end moves.
    fn move_loop_ranges(&self, form: &Form) {
        for entry in &form.entries {
            let an_end = matches!(
                entry.way.last(),
                Some(Hop::Field(forms::LOOP_START | forms::LOOP_END))
            );
            if let (true, Kind::Number { low, high, .. }) = (an_end, &entry.kind)
                && let Some(field) = self.number_field(&entry.way)
            {
                field.set_range(f64::from(*low), f64::from(*high));
            }
        }
    }

    /// The place of the form that has the focus, as its column and its line, if the focus is in the form.
    fn focused_in_form(&self) -> Option<(i32, i32)> {
        let grid = self.inspector_form.first_child()?;
        let grid = grid.downcast::<gtk::Grid>().ok()?;
        let mut widget = gtk::prelude::RootExt::focus(&self.window)?;
        while widget.parent()? != *grid.upcast_ref::<gtk::Widget>() {
            widget = widget.parent()?;
        }
        let (column, row, ..) = grid.query_child(&widget);
        Some((column, row))
    }

    /// Shows the form from the height where it is now, after it was built again.
    /// The new widgets have no size until the window lays them out, and the view goes to the top meanwhile.
    /// So the height is given back after this layout, which comes with the first frame.
    fn stay_at_the_same_height(&self) {
        let view = self
            .inspector_form
            .ancestor(gtk::ScrolledWindow::static_type());
        let Some(view) = view.and_downcast::<gtk::ScrolledWindow>() else {
            return;
        };
        let height = view.vadjustment().value();
        let laid_out = Cell::new(false);
        view.add_tick_callback(move |view, _| {
            if !laid_out.replace(true) {
                return glib::ControlFlow::Continue;
            }
            view.vadjustment().set_value(height);
            glib::ControlFlow::Break
        });
    }

    /// Builds the layout of a form.
    /// The form has one line for each thing that it asks for, with the widget that changes this thing.
    fn build_form(self: &Rc<Self>, form: &Form) {
        // When the form is built again for the same thing, for example after a sound was removed, the user stays at the same place in it.
        let same = self.inspector_title.label() == form.title;
        let at = same.then(|| self.focused_in_form()).flatten();
        self.inspector_title.set_label(&form.title);
        clear(&self.inspector_form);
        self.numbers.borrow_mut().clear();
        self.curves.borrow_mut().clear();
        self.shapes.borrow_mut().clear();
        self.strengths.borrow_mut().clear();
        self.strengths_apart.borrow_mut().take();
        let grid = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(8)
            .build();
        // The widgets of a long list of sounds, which are hidden until the user opens the list.
        let folded: Rc<RefCell<Vec<gtk::Widget>>> = Rc::default();
        let long = form
            .entries
            .iter()
            .any(|entry| matches!(entry.kind, Kind::Sounds(_)));
        let open = {
            let editing = self.editing.borrow();
            let item = editing.as_ref().map(|(item, _)| item);
            item.is_some() && self.unfolded.borrow().as_ref() == item
        };
        for (line, entry) in form.entries.iter().enumerate() {
            let row = line as i32;
            let label = gtk::Label::builder()
                .label(&entry.label)
                .xalign(0.0)
                .hexpand(true)
                .wrap(true)
                .build();
            let weak = Rc::downgrade(self);
            let ask = move |change: &dyn Fn(&Entry) -> Option<Edit>| {
                if let Some(studio) = weak.upgrade() {
                    studio.ask(line, change);
                }
            };
            // An action that is done at once is done only after the widget that asked for it has finished asking.
            // The reason is that the action can remove the form, and with the form the widget that asked.
            let weak = Rc::downgrade(self);
            let act = Rc::new(move |act: Act| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    if let Some(studio) = weak.upgrade() {
                        studio.act(line, act);
                    }
                });
            });
            if entry.gone.is_some() {
                let gone = icon_button(
                    "list-remove-symbolic",
                    &say!("Remove: {what}", what = entry.label),
                );
                gone.add_css_class("flat");
                gone.connect_clicked({
                    let act = act.clone();
                    move |_| act(Act::Gone)
                });
                grid.attach(&gone, 2, row, 1, 1);
            }
            // Each widget gets its value before any handler listens to it.
            // Setting this value is not a change made by the user.
            let widget: gtk::Widget = match &entry.kind {
                Kind::Held => {
                    grid.attach(&label, 0, row, 2, 1);
                    continue;
                }
                Kind::Sound { sound } => {
                    let hear = icon_button(
                        "media-playback-start-symbolic",
                        &say!(
                            "Hear this sound alone, with its own gain ({what})",
                            what = entry.label
                        ),
                    );
                    hear.add_css_class("flat");
                    hear.connect_clicked({
                        let (weak, sound) = (Rc::downgrade(self), *sound);
                        move |_| {
                            if let Some(studio) = weak.upgrade() {
                                studio.session.borrow_mut().hear(sound);
                            }
                        }
                    });
                    // The two are in one box, so that the name can be wider than the labels of the fields.
                    let both = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    let strength = gtk::Label::builder()
                        .css_classes(["numeric", "caption", "dim-label"])
                        .build();
                    both.append(&label);
                    let level = gtk::Button::builder()
                        .label("=")
                        .css_classes(["flat"])
                        .visible(false)
                        .build();
                    level.connect_clicked({
                        let (weak, sound) = (Rc::downgrade(self), *sound);
                        move |_| {
                            // The change can build the form again, and with the form this button.
                            let weak = weak.clone();
                            glib::idle_add_local_once(move || {
                                if let Some(studio) = weak.upgrade() {
                                    studio.level(sound);
                                }
                            });
                        }
                    });
                    both.append(&strength);
                    both.append(&level);
                    both.append(&hear);
                    self.strengths.borrow_mut().push(StrengthShown {
                        sound: *sound,
                        label: strength,
                        level,
                        far: Cell::new(None),
                    });
                    grid.attach(&both, 0, row, 2, 1);
                    if long {
                        let line = [0, 2]
                            .into_iter()
                            .filter_map(|column| grid.child_at(column, row));
                        for widget in line {
                            widget.set_visible(open);
                            folded.borrow_mut().push(widget);
                        }
                    }
                    continue;
                }
                Kind::Sounds(_) => {
                    let arrow = |open| {
                        if open {
                            "pan-down-symbolic"
                        } else {
                            "pan-end-symbolic"
                        }
                    };
                    let image = gtk::Image::from_icon_name(arrow(open));
                    let both = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    let apart = gtk::Label::builder().css_classes(["caption"]).build();
                    both.append(&image);
                    both.append(&label);
                    both.append(&apart);
                    *self.strengths_apart.borrow_mut() = Some(apart);
                    let head = gtk::ToggleButton::builder()
                        .child(&both)
                        .active(open)
                        .css_classes(["flat"])
                        .tooltip_text(tr("Show or hide the sounds that this event plays"))
                        .build();
                    head.update_property(&[gtk::accessible::Property::Label(&entry.label)]);
                    head.connect_toggled({
                        let (weak, folded) = (Rc::downgrade(self), folded.clone());
                        move |head| {
                            let open = head.is_active();
                            image.set_icon_name(Some(arrow(open)));
                            for widget in folded.borrow().iter() {
                                widget.set_visible(open);
                            }
                            if let Some(studio) = weak.upgrade() {
                                let editing = studio.editing.borrow();
                                let item = editing.as_ref().map(|(item, _)| item.clone());
                                *studio.unfolded.borrow_mut() = item.filter(|_| open);
                            }
                        }
                    });
                    grid.attach(&head, 0, row, 3, 1);
                    continue;
                }
                Kind::File => {
                    // The name of the file, and a button that chooses another file for the sound.
                    let choose = icon_button(
                        "document-open-symbolic",
                        &say!(
                            "Choose another file in the place of this one ({what})",
                            what = entry.label
                        ),
                    );
                    choose.add_css_class("flat");
                    choose.connect_clicked({
                        let weak = Rc::downgrade(self);
                        move |_| {
                            if let Some(studio) = weak.upgrade() {
                                studio.choose_sound_file(line);
                            }
                        }
                    });
                    grid.attach(&label, 0, row, 2, 1);
                    grid.attach(&choose, 2, row, 1, 1);
                    continue;
                }
                Kind::Curve { .. } => {
                    let area = self.curve_area(line, entry, act.clone());
                    grid.attach(&area, 0, row, 3, 1);
                    continue;
                }
                Kind::Shape { sound } => {
                    let shown = self.shape_shown(*sound, entry);
                    grid.attach(&shown, 0, row, 3, 1);
                    continue;
                }
                Kind::Action(change) => {
                    let button = gtk::Button::builder().label(&entry.label).build();
                    // An action that ends with nothing left to show removes something for ever, or until the user undoes the action.
                    if change.then == Then::Close {
                        button.add_css_class("destructive-action");
                        button.set_margin_top(12);
                    }
                    button.connect_clicked(move |_| act(Act::Do));
                    grid.attach(&button, 0, row, 3, 1);
                    continue;
                }
                Kind::Pick(things) => {
                    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
                    let popover = gtk::Popover::new();
                    for (picked, (called, _)) in things.iter().enumerate() {
                        let thing = gtk::Button::builder()
                            .label(called)
                            .css_classes(["flat"])
                            .build();
                        if let Some(called) = thing.child().and_downcast::<gtk::Label>() {
                            called.set_xalign(0.0);
                        }
                        thing.connect_clicked({
                            let (popover, act) = (popover.downgrade(), act.clone());
                            move |_| {
                                if let Some(popover) = popover.upgrade() {
                                    popover.popdown();
                                }
                                act(Act::Pick(picked));
                            }
                        });
                        list.append(&thing);
                    }
                    popover.set_child(Some(
                        &gtk::ScrolledWindow::builder()
                            .hscrollbar_policy(gtk::PolicyType::Never)
                            .propagate_natural_height(true)
                            .propagate_natural_width(true)
                            .max_content_height(320)
                            .child(&list)
                            .build(),
                    ));
                    let menu = gtk::MenuButton::builder()
                        .label(format!("{}\u{2026}", entry.label))
                        .popover(&popover)
                        .build();
                    grid.attach(&menu, 0, row, 3, 1);
                    continue;
                }
                Kind::Name(name) => {
                    let field = gtk::Entry::builder()
                        .text(name)
                        .width_chars(12)
                        .tooltip_text(tr("Press Enter to use this name"))
                        .build();
                    // The user can press the button as soon as the field holds a name that is different from the current name.
                    field.connect_changed({
                        let name = name.clone();
                        move |field| {
                            let icon = (field.text() != name).then_some("object-select-symbolic");
                            field.set_icon_from_icon_name(gtk::EntryIconPosition::Secondary, icon);
                            field.set_icon_tooltip_text(
                                gtk::EntryIconPosition::Secondary,
                                Some(tr("Use this name (Enter)")),
                            );
                        }
                    });
                    field.connect_activate({
                        let act = act.clone();
                        move |field| act(Act::Name(field.text().to_string()))
                    });
                    field.connect_icon_release(move |field, _| {
                        act(Act::Name(field.text().to_string()));
                    });
                    field.upcast()
                }
                Kind::Number {
                    value,
                    low,
                    high,
                    step,
                    digits,
                } => {
                    let spin = gtk::SpinButton::with_range(
                        f64::from(*low),
                        f64::from(*high),
                        f64::from(*step),
                    );
                    spin.set_digits(*digits);
                    spin.set_width_chars(8);
                    spin.set_value(f64::from(*value));
                    let weak = Rc::downgrade(self);
                    spin.connect_value_changed(move |spin| {
                        let value = spin.value() as f32;
                        ask(&|entry| entry.number(value));
                        // The number can be one of the two numbers of a point of a curve.
                        if let Some(studio) = weak.upgrade() {
                            studio.redraw_curves();
                        }
                    });
                    self.numbers
                        .borrow_mut()
                        .push((entry.way.clone(), spin.clone()));
                    spin.upcast()
                }
                Kind::Flag(on) => {
                    let switch = gtk::Switch::builder().active(*on).build();
                    switch.connect_active_notify(move |switch| {
                        let on = switch.is_active();
                        ask(&|entry| entry.flag(on));
                    });
                    switch.upcast()
                }
                Kind::Part { there, .. } => {
                    let switch = gtk::Switch::builder().active(*there).build();
                    switch.connect_active_notify(move |switch| {
                        let there = switch.is_active();
                        ask(&|entry| entry.part(there));
                    });
                    switch.upcast()
                }
                Kind::Choice { options, chosen } => {
                    let names: Vec<&str> = options.iter().map(|(name, _)| name.as_str()).collect();
                    let choice = gtk::DropDown::from_strings(&names);
                    choice.set_selected(*chosen as u32);
                    choice.connect_selected_notify(move |choice| {
                        let chosen = choice.selected() as usize;
                        ask(&|entry| entry.choice(chosen));
                    });
                    choice.upcast()
                }
                Kind::Limit(limit) => {
                    let limited = gtk::CheckButton::builder()
                        .active(limit.is_some())
                        .tooltip_text(tr("Turn the limit on or off"))
                        .build();
                    let most = gtk::SpinButton::with_range(0.0, 4096.0, 1.0);
                    most.set_width_chars(5);
                    most.set_value(f64::from(limit.unwrap_or(8)));
                    most.set_sensitive(limit.is_some());
                    let ask = Rc::new(ask);
                    limited.connect_toggled({
                        let (most, ask) = (most.clone(), ask.clone());
                        move |limited| {
                            most.set_sensitive(limited.is_active());
                            let limit = limited.is_active().then(|| most.value() as u32);
                            ask(&|entry| entry.limit(limit));
                        }
                    });
                    most.connect_value_changed({
                        let limited = limited.clone();
                        move |most| {
                            if limited.is_active() {
                                let limit = Some(most.value() as u32);
                                ask(&|entry| entry.limit(limit));
                            }
                        }
                    });
                    most.update_property(&[gtk::accessible::Property::Label(&entry.label)]);
                    let both = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    both.append(&limited);
                    both.append(&most);
                    both.upcast()
                }
            };
            widget.set_halign(gtk::Align::End);
            widget.set_valign(gtk::Align::Center);
            widget.update_property(&[gtk::accessible::Property::Label(&entry.label)]);
            grid.attach(&label, 0, row, 1, 1);
            grid.attach(&widget, 1, row, 1, 1);
        }
        self.inspector_form.append(&grid);
        if let Some(widget) = at.and_then(|(column, row)| grid.child_at(column, row)) {
            // The place can now hold something that takes no key, and the focus then goes nowhere.
            if !widget.grab_focus() {
                widget.child_focus(gtk::DirectionType::TabForward);
            }
        }
        if same {
            self.stay_at_the_same_height();
        }
    }

    /// Makes the drawing of the shape of a sound, with the line under it that says what there is to know about the sound.
    /// The drawing is empty at first: the studio asks the session for the shape a few times each second, until the session has read the sound.
    fn shape_shown(self: &Rc<Self>, sound: usize, entry: &Entry) -> gtk::Box {
        let area = gtk::DrawingArea::builder()
            .content_height(72)
            .hexpand(true)
            .build();
        area.update_property(&[gtk::accessible::Property::Label(&entry.label)]);
        let facts = aside("");
        let shown = Rc::new(ShapeShown {
            area: area.clone(),
            facts: facts.clone(),
            sound,
            shaped: RefCell::new(None),
            at: RefCell::default(),
            way: entry.way.clone(),
            dragged: Cell::new(None),
            pressed: Cell::new(0.0),
        });
        // The drawing holds what it needs weakly, because the studio holds the drawing.
        let both = (Rc::downgrade(self), Rc::downgrade(&shown));
        let alive = move || Some((both.0.upgrade()?, both.1.upgrade()?));
        area.set_draw_func({
            let alive = alive.clone();
            move |area, cr, width, height| {
                if let Some((studio, shown)) = alive() {
                    let part = studio.repeated_part(&shown);
                    draw_shape(area, cr, width, height, &shown, part);
                }
            }
        });
        // In the form of an event, the user also drags the two ends of the part that repeats.
        area.set_tooltip_text(Some(
            if matches!(entry.way.first(), Some(Hop::Field("events"))) {
                tr("The part that repeats. \
             Drag its first line to move the place where it starts, or its last line to move \
             the place where the sound goes back. \
             While the event plays, press elsewhere to go on from there.")
            } else {
                tr("While the sound plays, press to go on from there.")
            },
        ));
        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin({
            let alive = alive.clone();
            move |_, x, _| {
                if let Some((studio, shown)) = alive() {
                    studio.shape_pressed(&shown, x);
                }
            }
        });
        drag.connect_drag_update({
            let alive = alive.clone();
            move |_, by, _| {
                if let Some((studio, shown)) = alive() {
                    studio.shape_dragged(&shown, shown.pressed.get() + by);
                }
            }
        });
        drag.connect_drag_end(move |_, _, _| {
            if let Some((_, shown)) = alive() {
                shown.dragged.set(None);
            }
        });
        area.add_controller(drag);
        self.shapes.borrow_mut().push(shown);
        let both = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .build();
        both.append(&area);
        both.append(&facts);
        both
    }

    /// The two ends of the part that the event repeats, in seconds, as the number fields of the form hold them.
    /// The second end is absent when the sound repeats from its end.
    /// The result is nothing for a drawing in the form of a sound.
    fn loop_ends(&self, shown: &ShapeShown) -> Option<(f64, Option<f64>)> {
        let of = |field: &'static str| {
            let field = self.number_field(&field_way(&shown.way, field))?;
            Some(field.value())
        };
        Some((of(forms::LOOP_START)?, of(forms::LOOP_END)))
    }

    /// The part of the sound of this drawing that repeats, in seconds.
    fn repeated_part(&self, shown: &ShapeShown) -> Option<(f64, f64)> {
        let (start, end) = self.loop_ends(shown)?;
        repeated(start, end, shown.seconds()?)
    }

    /// The line of the event that the form with this drawing is about, or nothing for a drawing in the form of a sound.
    fn event_of(&self, shown: &ShapeShown) -> Option<usize> {
        let [Hop::Field("events"), Hop::Named(name), ..] = shown.way.as_slice() else {
            return None;
        };
        let session = self.session.borrow();
        let events = &session.model()?.events;
        events.iter().position(|event| event.name == *name)
    }

    /// The user pressed on the drawing of a sound.
    /// The nearest end of the part that repeats is now the end that the user drags, if it is near enough.
    /// The end of the sound itself does not move.
    /// Away from these ends, the voice that was started last goes on from the place that was pressed.
    fn shape_pressed(&self, shown: &ShapeShown, x: f64) {
        shown.pressed.set(x);
        shown.dragged.set(None);
        let Some(seconds) = shown.seconds() else {
            return;
        };
        let ends = self.loop_ends(shown);
        let wide = f64::from(shown.area.width()).max(1.0);
        let grip = |at: f64| at.min(seconds) / seconds * wide - x;
        let end = ends.and_then(|(_, end)| end);
        let ends = [
            ends.map(|(start, _)| (forms::LOOP_START, grip(start))),
            end.map(|end| (forms::LOOP_END, grip(end))),
        ];
        // When the two ends are at the same place, a press after them takes the last one.
        let nearest = ends
            .into_iter()
            .flatten()
            .filter(|(_, grip)| grip.abs() <= CURVE_REACH)
            .min_by(|a, b| {
                let far = a.1.abs().total_cmp(&b.1.abs());
                far.then(if a.1 < 0.0 {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                })
            });
        shown.dragged.set(nearest);
        if nearest.is_none() {
            let event = self.event_of(shown);
            let at = (x / wide).clamp(0.0, 1.0) * seconds;
            if !self.session.borrow().seek(shown.sound, event, at) {
                self.say(tr(
                    "Nothing plays here now: play the sound first, then press where it must go on.",
                ));
            }
        }
    }

    /// The user dragged the pointer to that place of the drawing of a sound of an event.
    /// The number field of the end that is dragged takes the new time, and asks for the change, in the same way as when the user types the number.
    fn shape_dragged(&self, shown: &ShapeShown, x: f64) {
        let (Some((field, grip)), Some(seconds)) = (shown.dragged.get(), shown.seconds()) else {
            return;
        };
        let Some((start, end)) = self.loop_ends(shown) else {
            return;
        };
        let wide = f64::from(shown.area.width()).max(1.0);
        // The time goes by round steps that are not larger than one pixel.
        let step = 10f64.powf((seconds / wide).log10().floor()).max(1e-5);
        let at = ((x + grip) / wide).clamp(0.0, 1.0) * seconds;
        let at = (at / step).round() * step;
        let least = forms::SHORTEST_LOOP;
        let at = if field == forms::LOOP_START {
            at.min(end.unwrap_or(seconds).min(seconds) - least).max(0.0)
        } else {
            at.max(start + least)
        };
        if let Some(field) = self.number_field(&field_way(&shown.way, field)) {
            field.set_value(at);
        }
        shown.area.queue_draw();
    }

    /// Asks the session about the shapes that the form shows, and shows what has changed.
    fn show_shapes(&self) {
        for shown in self.shapes.borrow().iter() {
            let shaped = self.session.borrow_mut().shape(shown.sound);
            if *shown.shaped.borrow() != shaped {
                *shown.shaped.borrow_mut() = shaped;
                shown.area.queue_draw();
            }
            let facts = match &*shown.shaped.borrow() {
                Some(Shaped::Reading) => tr("The studio is reading this sound\u{2026}").to_owned(),
                Some(Shaped::Ready(shape)) => match self.loop_ends(shown) {
                    Some((start, end)) => {
                        let seconds = shape.seconds();
                        // The event can have several sounds, so each drawing says which sound it is.
                        let session = self.session.borrow();
                        let name = session
                            .bank()
                            .and_then(|bank| bank.sounds.get(shown.sound))
                            .map_or("", |sound| sound.name.as_str());
                        let long = format!("{name}: {}", shape::lasted(seconds));
                        match repeated(start, end, seconds) {
                            Some((start, end)) => {
                                say!(
                                    "{long} long, {part} repeats",
                                    long,
                                    part = shape::lasted(end - start)
                                )
                            }
                            None => say!(
                                "{long} long: the part starts after the end, so the whole sound \
                                 repeats",
                                long
                            ),
                        }
                    }
                    None => {
                        let gain = self.gain_of(shown.sound);
                        let loudest = shape.loudest_said();
                        let level = if gain == 1.0 {
                            say!("loudest level {loudest}", loudest)
                        } else {
                            let level = levels::written(levels::decibels(shape.loudest * gain));
                            say!(
                                "loudest level {loudest}, {level} with the gain",
                                loudest,
                                level
                            )
                        };
                        format!("{}\n{level}", shape.said())
                    }
                },
                Some(Shaped::Failed(why)) => say!("This sound cannot be read: {why}", why),
                None => String::new(),
            };
            if shown.facts.label() != facts {
                shown.facts.set_label(&facts);
            }
            let event = self.event_of(shown);
            // The drawing is about an event that is no longer there: the form is about to change.
            let gone = event.is_none() && self.loop_ends(shown).is_some();
            let at = if gone {
                Vec::new()
            } else {
                self.session.borrow().playheads(shown.sound, event)
            };
            if *shown.at.borrow() != at {
                *shown.at.borrow_mut() = at;
                shown.area.queue_draw();
            }
        }
    }

    /// Returns the gain of the sound on that line of the bank, as the engine takes it.
    fn gain_of(&self, sound: usize) -> f32 {
        let session = self.session.borrow();
        let sound = session.bank().and_then(|bank| bank.sounds.get(sound));
        let gain = sound.map_or(1.0, |sound| sound.gain);
        if gain.is_finite() { gain.max(0.0) } else { 0.0 }
    }

    /// Brings a sound of the event in the form to the level of the other sounds of this event, with the gain of the sound.
    fn level(self: &Rc<Self>, sound: usize) {
        // The changes that were asked for before are made first, and the sound may then be at another level.
        self.make_changes();
        self.show_strengths();
        let far = {
            let lines = self.strengths.borrow();
            let line = lines.iter().find(|line| line.sound == sound);
            line.and_then(|line| line.far.get())
        };
        let change = far.and_then(|far| {
            let session = self.session.borrow();
            structure::levelled(session.bank()?, sound, far)
        });
        if let Some(change) = change {
            self.make(&change);
            self.show_strengths();
        }
    }

    /// Shows how strong each sound of the event in the form is, and which sounds stand apart from the others.
    /// The sounds are compared when all of them are read.
    fn show_strengths(&self) {
        let lines = self.strengths.borrow();
        if lines.is_empty() {
            return;
        }
        let shaped: Vec<Option<Shaped>> = {
            let mut session = self.session.borrow_mut();
            lines.iter().map(|line| session.shape(line.sound)).collect()
        };
        let all_read = !shaped.contains(&Some(Shaped::Reading));
        // (A sound that cannot be read has no level, and it does not count.)
        // The gain of a sound counts, because it is heard each time the event plays the sound.
        let levels: Vec<Option<f32>> = shaped
            .iter()
            .zip(lines.iter())
            .map(|(shaped, line)| match shaped {
                Some(Shaped::Ready(shape)) => {
                    Some(levels::decibels(shape.strength * self.gain_of(line.sound)))
                }
                _ => None,
            })
            .collect();
        let known: Vec<f32> = levels.iter().copied().flatten().collect();
        let mut apart = levels::apart(&known).into_iter();
        let mut count = 0;
        for (line, level) in lines.iter().zip(&levels) {
            let label = &line.label;
            let Some(level) = *level else {
                label.set_label("");
                line.far.set(None);
                line.level.set_visible(false);
                continue;
            };
            let far = apart.next().flatten().filter(|_| all_read);
            line.far.set(far);
            // No gain brings back a sound that is silence.
            let can_level = far.is_some() && level > levels::FLOOR_DB;
            line.level.set_visible(can_level);
            if can_level && line.level.tooltip_text().is_none() {
                line.level.set_tooltip_text(Some(tr(
                    "Bring this sound to the level of the others, with its gain",
                )));
            }
            let written = levels::written(level);
            let (says, tip) = match far {
                Some(far) => {
                    count += 1;
                    let above = far > 0.0;
                    let far = far.abs();
                    let how = if above {
                        say!(
                            "{far:.1} dB stronger than the middle of the sounds of this event.",
                            far
                        )
                    } else {
                        say!(
                            "{far:.1} dB weaker than the middle of the sounds of this event.",
                            far
                        )
                    };
                    let sign = if above { "\u{25b2}" } else { "\u{25bc}" };
                    (format!("{sign} {written}"), how + " ")
                }
                None => (written, String::new()),
            };
            if label.label() != says {
                label.set_label(&says);
            }
            let tip = tip
                + tr(
                    "This is the power of the sound over its strongest tenth of a second, with \
                     the gain of the sound.",
                );
            if label.tooltip_text().as_deref() != Some(tip.as_str()) {
                label.set_tooltip_text(Some(&tip));
            }
            // A sound that stands apart is not faint.
            make_faint(label, far.is_none());
        }
        if let Some(label) = &*self.strengths_apart.borrow() {
            let says = match count {
                0 => String::new(),
                count => say_n!("{n} stands apart", "{n} stand apart", n = count),
            };
            if label.label() != says {
                label.set_label(&says);
            }
        }
    }

    /// Makes the drawing of the curve that is on the given line of the form.
    /// On the drawing, the user drags a point to move it, presses twice to add a point, and presses the other button on a point to remove it.
    /// The keys do the same for the point that is chosen: the arrows move it, the page keys choose the next point or the point before, and Delete removes it.
    /// `act` does at once what the entry of the curve is asked to do.
    fn curve_area(
        self: &Rc<Self>,
        line: usize,
        entry: &Entry,
        act: Rc<dyn Fn(Act)>,
    ) -> gtk::DrawingArea {
        let area = gtk::DrawingArea::builder()
            .content_height(170)
            .hexpand(true)
            .focusable(true)
            .css_classes(["curve"])
            .tooltip_text(
                tr("Drag a point to move it. Press twice to add a point. \
                 Press the other button on a point to remove it. \
                 With the keys: the page keys choose a point, the arrows move it, Delete removes it."),
            )
            .build();
        area.update_property(&[gtk::accessible::Property::Label(&entry.label)]);
        let shown = Rc::new(CurveShown {
            area: area.clone(),
            line,
            way: entry.way.clone(),
            chosen: Cell::new(None),
            dragged: Cell::new(None),
            pressed: Cell::new((0.0, 0.0)),
        });
        // The drawing holds what it needs weakly, because the studio holds the drawing.
        let both = (Rc::downgrade(self), Rc::downgrade(&shown));
        let alive = move || Some((both.0.upgrade()?, both.1.upgrade()?));
        area.set_draw_func({
            let alive = alive.clone();
            move |area, cr, width, height| {
                if let Some((studio, shown)) = alive() {
                    studio.draw_curve(&shown, area, cr, width, height);
                }
            }
        });

        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin({
            let alive = alive.clone();
            move |_, x, y| {
                if let Some((studio, shown)) = alive() {
                    studio.curve_pressed(&shown, x, y);
                }
            }
        });
        drag.connect_drag_update({
            let alive = alive.clone();
            move |_, by_x, by_y| {
                if let Some((studio, shown)) = alive() {
                    let (x, y) = shown.pressed.get();
                    studio.curve_dragged(&shown, x + by_x, y + by_y);
                }
            }
        });
        drag.connect_drag_end({
            let alive = alive.clone();
            move |_, _, _| {
                if let Some((_, shown)) = alive() {
                    shown.dragged.set(None);
                    shown.area.queue_draw();
                }
            }
        });
        area.add_controller(drag);

        // Two presses at a place where there is no point add a point there.
        let twice = gtk::GestureClick::new();
        twice.connect_pressed({
            let alive = alive.clone();
            move |_, presses, x, y| {
                let Some((studio, shown)) = alive().filter(|_| presses == 2) else {
                    return;
                };
                if let Some(point) = studio.curve_free_at(&shown, x, y) {
                    act(Act::Point(point.0, point.1));
                }
            }
        });
        area.add_controller(twice);

        // The other button of the mouse removes the point that it is pressed on.
        let other = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        other.connect_pressed({
            let alive = alive.clone();
            move |_, _, x, y| {
                if let Some((studio, shown)) = alive()
                    && let Some(place) = studio.curve_point_at(&shown, x, y)
                {
                    studio.remove_point(&shown, place);
                }
            }
        });
        area.add_controller(other);

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| match alive() {
            Some((studio, shown)) if studio.curve_key(&shown, key) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        area.add_controller(keys);

        self.curves.borrow_mut().push(shown);
        area
    }

    /// The number field of the form that holds the number written at `way`, if the form has such a field.
    fn number_field(&self, way: &[Hop]) -> Option<gtk::SpinButton> {
        let numbers = self.numbers.borrow();
        let found = numbers.iter().find(|(of, _)| of == way);
        found.map(|(_, field)| field.clone())
    }

    /// What the drawing of a curve shows at this moment: the points of the curve as they are written, and the frame.
    /// The points are the points that the number fields of the form hold.
    /// These are the points that the user asked for, and the description may not hold them yet.
    fn curve_now(&self, shown: &CurveShown) -> Option<(Vec<(f32, f32)>, Frame)> {
        let Kind::Curve {
            points,
            moves,
            usual,
            floor,
        } = self.entry(shown.line)?.kind
        else {
            return None;
        };
        let points: Vec<(f32, f32)> = points
            .iter()
            .enumerate()
            .map(|(place, &(input, output))| {
                let part = |part: usize, written: f32| {
                    self.number_field(&point_way(&shown.way, place, part))
                        .map_or(written, |field| field.value() as f32)
                };
                (part(0, input), part(1, output))
            })
            .collect();
        let frame = match shown.dragged.get() {
            Some(drag) => drag.frame,
            None => Frame::around(&points, moves, usual, floor),
        };
        Some((points, frame))
    }

    /// The value that the parameter of the form has now, if the form is the form of a parameter.
    fn parameter_now(&self) -> Option<f32> {
        let editing = self.editing.borrow();
        let (Item::Parameter(name), _) = editing.as_ref()? else {
            return None;
        };
        let session = self.session.try_borrow().ok()?;
        let parameters = &session.model()?.parameters;
        let line = parameters.iter().position(|shown| shown.name == *name)?;
        session.parameter(line)
    }

    /// Draws again the curves of the form, and the sounds with the part that repeats.
    fn redraw_curves(&self) {
        for shown in self.shapes.borrow().iter() {
            shown.area.queue_draw();
        }
        for shown in self.curves.borrow().iter() {
            shown.area.queue_draw();
        }
    }

    /// The point of the curve that is at that place of the drawing, if there is one.
    fn curve_point_at(&self, shown: &CurveShown, x: f64, y: f64) -> Option<usize> {
        let (points, frame) = self.curve_now(shown)?;
        let size = (
            f64::from(shown.area.width()),
            f64::from(shown.area.height()),
        );
        frame.nearest(&points, (x, y), size, CURVE_REACH)
    }

    /// The point that a press at that place of the drawing adds to the curve, if there is no point of the curve at that place already.
    fn curve_free_at(&self, shown: &CurveShown, x: f64, y: f64) -> Option<(f32, f32)> {
        let (points, frame) = self.curve_now(shown)?;
        let (width, height) = (
            f64::from(shown.area.width()),
            f64::from(shown.area.height()),
        );
        if frame
            .nearest(&points, (x, y), (width, height), CURVE_REACH)
            .is_some()
        {
            return None;
        }
        let point = frame.point(x, y, width, height);
        let steps = frame.steps(point);
        Some((
            curve::snapped(point.0, steps.0),
            curve::snapped(point.1, steps.1),
        ))
    }

    /// The user pressed on the drawing of a curve.
    /// The point that is there is now the point that is chosen, and the user can drag it.
    fn curve_pressed(&self, shown: &CurveShown, x: f64, y: f64) {
        shown.area.grab_focus();
        shown.pressed.set((x, y));
        let pressed = self.curve_now(shown).and_then(|(points, frame)| {
            let size = (
                f64::from(shown.area.width()),
                f64::from(shown.area.height()),
            );
            let place = frame.nearest(&points, (x, y), size, CURVE_REACH)?;
            let at = frame.place(points[place], size.0, size.1);
            Some(Drag {
                place,
                frame,
                grip: (at.0 - x, at.1 - y),
            })
        });
        shown.chosen.set(pressed.map(|drag| drag.place));
        shown.dragged.set(pressed);
        shown.area.queue_draw();
    }

    /// The user dragged the pointer to that place of the drawing of a curve.
    /// The point that is dragged goes there.
    fn curve_dragged(&self, shown: &CurveShown, x: f64, y: f64) {
        let Some(Drag { place, frame, grip }) = shown.dragged.get() else {
            return;
        };
        let (width, height) = (
            f64::from(shown.area.width()),
            f64::from(shown.area.height()),
        );
        let point = frame.point(x + grip.0, y + grip.1, width, height);
        let steps = frame.steps(point);
        let to = (
            curve::snapped(point.0, steps.0),
            curve::snapped(point.1, steps.1),
        );
        self.move_point(shown, place, to);
    }

    /// Moves a point of a curve to `to`.
    /// The two number fields of the point take the two numbers, and these fields ask for the change, in the same way as when the user types the numbers.
    fn move_point(&self, shown: &CurveShown, place: usize, to: (f32, f32)) {
        for (part, value) in [(0, to.0), (1, to.1)] {
            let field = self.number_field(&point_way(&shown.way, place, part));
            if let Some(field) = field.filter(|_| value.is_finite()) {
                field.set_value(f64::from(value));
            }
        }
        shown.area.queue_draw();
    }

    /// Removes a point of a curve, a moment later, in the same way as the button on the line of the point does.
    /// A curve keeps its last point.
    fn remove_point(self: &Rc<Self>, shown: &CurveShown, place: usize) {
        let way = point_way(&shown.way, place, 0);
        let editing = self.editing.borrow();
        let line = editing
            .as_ref()
            .and_then(|(_, form)| form.entries.iter().position(|entry| entry.way == way));
        let Some(line) = line else { return };
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(studio) = weak.upgrade() {
                studio.act(line, Act::Gone);
            }
        });
    }

    /// Does what a key asks of the drawing of a curve.
    /// Returns whether the key asked something.
    fn curve_key(self: &Rc<Self>, shown: &CurveShown, key: gdk::Key) -> bool {
        let Some((points, _)) = self.curve_now(shown) else {
            return false;
        };
        let order = curve::order(&points);
        let chosen = shown.chosen.get();
        let among = chosen.and_then(|chosen| order.iter().position(|&place| place == chosen));
        match key {
            // The next point, or the point before, in the order in which the curve reads its points.
            gdk::Key::Page_Down | gdk::Key::Page_Up => {
                let forward = key == gdk::Key::Page_Down;
                let to = match among {
                    Some(at) if forward => (at + 1).min(order.len().saturating_sub(1)),
                    Some(at) => at.saturating_sub(1),
                    None if forward => 0,
                    None => order.len().saturating_sub(1),
                };
                shown.chosen.set(order.get(to).copied());
            }
            gdk::Key::Left | gdk::Key::Right | gdk::Key::Up | gdk::Key::Down => {
                // With no point chosen, the first press of an arrow chooses the first point and moves nothing.
                let Some(place) = chosen.filter(|_| among.is_some()) else {
                    shown.chosen.set(order.first().copied());
                    shown.area.queue_draw();
                    return true;
                };
                let part = usize::from(matches!(key, gdk::Key::Up | gdk::Key::Down));
                let more = matches!(key, gdk::Key::Right | gdk::Key::Up);
                if let Some(field) = self.number_field(&point_way(&shown.way, place, part)) {
                    let step = field.increments().0;
                    field.set_value(field.value() + if more { step } else { -step });
                }
            }
            gdk::Key::Delete | gdk::Key::KP_Delete | gdk::Key::BackSpace => {
                if let Some(place) = chosen.filter(|_| among.is_some()) {
                    self.remove_point(shown, place);
                }
            }
            _ => return false,
        }
        shown.area.queue_draw();
        true
    }

    /// Draws a curve of the form.
    /// The drawing has lines at round numbers, the line of the curve, its points, and a mark at the value that the parameter has now.
    fn draw_curve(
        &self,
        shown: &CurveShown,
        area: &gtk::DrawingArea,
        cr: &cairo::Context,
        width: i32,
        height: i32,
    ) {
        use std::f64::consts::TAU;
        let Some((points, frame)) = self.curve_now(shown) else {
            return;
        };
        let (width, height) = (f64::from(width), f64::from(height));
        let ink = area.color();
        let ink = (
            f64::from(ink.red()),
            f64::from(ink.green()),
            f64::from(ink.blue()),
        );
        cr.rectangle(0.0, 0.0, width, height);
        cr.set_source_rgba(ink.0, ink.1, ink.2, 0.06);
        let _ = cr.fill();

        // The lines at round numbers, each with its number.
        cr.set_line_width(1.0);
        cr.set_font_size(10.0);
        let (inputs, outputs) = frame.marks();
        for input in inputs {
            let x = frame
                .place((input, frame.output.0), width, height)
                .0
                .round()
                + 0.5;
            cr.new_path();
            cr.move_to(x, 0.0);
            cr.line_to(x, height);
            cr.set_source_rgba(ink.0, ink.1, ink.2, 0.12);
            let _ = cr.stroke();
            cr.move_to(x + 3.0, height - 3.0);
            cr.set_source_rgba(ink.0, ink.1, ink.2, 0.55);
            let _ = cr.show_text(&curve::written(input));
        }
        for output in outputs {
            let y = frame
                .place((frame.input.0, output), width, height)
                .1
                .round()
                + 0.5;
            cr.new_path();
            cr.move_to(0.0, y);
            cr.line_to(width, y);
            cr.set_source_rgba(ink.0, ink.1, ink.2, 0.12);
            let _ = cr.stroke();
            // (The top of the drawing is kept for what is written about the parameter and about the point that is chosen.)
            if y > 26.0 && y < height - 14.0 {
                cr.move_to(3.0, y - 3.0);
                cr.set_source_rgba(ink.0, ink.1, ink.2, 0.55);
                let _ = cr.show_text(&curve::written(output));
            }
        }

        // The value that the parameter has now, and what the curve gives for this value.
        let now = self.parameter_now().filter(|now| now.is_finite());
        if let Some(now) = now {
            let gives = curve::output(&points, now);
            let (x, _) = frame.place((now, gives), width, height);
            cr.new_path();
            cr.move_to(x.round() + 0.5, 0.0);
            cr.line_to(x.round() + 0.5, height);
            cr.set_dash(&[3.0, 3.0], 0.0);
            cr.set_source_rgba(ink.0, ink.1, ink.2, 0.5);
            let _ = cr.stroke();
            cr.set_dash(&[], 0.0);
            cr.move_to(4.0, 12.0);
            cr.set_source_rgba(ink.0, ink.1, ink.2, 0.8);
            let said = say!(
                "at {input}: {output}",
                input = curve::written(now),
                output = curve::written(gives)
            );
            let _ = cr.show_text(&said);
        }

        // The line of the curve.
        cr.new_path();
        for (index, (x, y)) in frame.line(&points, width, height).into_iter().enumerate() {
            if index == 0 {
                cr.move_to(x, y);
            } else {
                cr.line_to(x, y);
            }
        }
        cr.set_line_width(2.0);
        cr.set_source_rgb(LIT_DRAWN.0, LIT_DRAWN.1, LIT_DRAWN.2);
        let _ = cr.stroke();

        // The place on the curve where the parameter is now, drawn over the line.
        if let Some(now) = now {
            let (x, y) = frame.place((now, curve::output(&points, now)), width, height);
            cr.new_path();
            cr.arc(x, y, 3.5, 0.0, TAU);
            cr.set_source_rgba(ink.0, ink.1, ink.2, 0.95);
            let _ = cr.fill();
        }

        // The points, with the point that is chosen larger than the other points.
        let chosen = shown.chosen.get();
        for (place, &point) in points.iter().enumerate() {
            if !point.0.is_finite() || !point.1.is_finite() {
                continue;
            }
            let (x, y) = frame.place(point, width, height);
            let radius = if chosen == Some(place) { 7.0 } else { 5.0 };
            cr.new_path();
            cr.arc(x, y, radius, 0.0, TAU);
            cr.set_source_rgb(LIT_DRAWN.0, LIT_DRAWN.1, LIT_DRAWN.2);
            let _ = cr.fill_preserve();
            cr.set_line_width(1.5);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
            let _ = cr.stroke();
        }
        // The point that is chosen, in words, with the number that it has in the form.
        if let Some((place, point)) = chosen.and_then(|place| Some((place, *points.get(place)?))) {
            let said = say!(
                "point {number}: {input}, {output}",
                number = place + 1,
                input = curve::written(point.0),
                output = curve::written(point.1)
            );
            if let Ok(size) = cr.text_extents(&said) {
                cr.move_to(width - size.width() - 6.0, 12.0);
                cr.set_source_rgba(ink.0, ink.1, ink.2, 0.8);
                let _ = cr.show_text(&said);
            }
        }
    }

    /// A button that opens the form of `item`.
    fn edit_button(self: &Rc<Self>, item: Item, says: &str) -> gtk::Button {
        let button = icon_button("document-edit-symbolic", says);
        button.add_css_class("flat");
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(studio) = weak.upgrade() {
                studio.inspect(Some(item.clone()));
            }
        });
        button
    }

    /// Shows what is open, and what the user can do with it.
    /// The studio shows the name of what is open.
    /// The name has a mark if the description in the studio says something that its file does not say.
    /// The studio also shows whether there is something to save, to undo, or to redo.
    fn show_state(&self) {
        let session = self.session.borrow();
        let watch = self.watch.borrow();
        // The game, while the studio watches one.
        // Otherwise, the description.
        let (title, under) = match (watch.as_ref(), session.path()) {
            (Some(watch), _) if *watch.state() == watch::State::Kept => (
                watch.address().to_owned(),
                Some(tr("history of a game").to_owned()),
            ),
            (Some(watch), _) => (tr("A game").to_owned(), Some(watch.address().to_owned())),
            (None, Some(path)) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                let mark = if session.is_modified() {
                    "\u{2022} "
                } else {
                    ""
                };
                let folder = path.parent().map(|folder| folder.to_string_lossy());
                (
                    format!("{mark}{}", name.to_string_lossy()),
                    folder.map(String::from),
                )
            }
            (None, None) => (String::new(), None),
        };
        if title.is_empty() {
            self.title.set_label(NAME);
            self.window.set_title(Some(NAME));
        } else {
            self.title.set_label(&title);
            self.window
                .set_title(Some(&format!("{title} \u{2013} {NAME}")));
        }
        self.subtitle.set_label(under.as_deref().unwrap_or(""));
        self.subtitle.set_visible(under.is_some());
        // The user cannot change what the user does not see.
        // A bank that is behind a game can be saved, and nothing more.
        let seen = watch.is_none();
        self.save.set_enabled(session.is_modified());
        self.undo.set_enabled(seen && session.can_undo());
        self.redo.set_enabled(seen && session.can_redo());
        self.reload.set_enabled(seen && session.path().is_some());
        // The file of a bank is made from the bank that is open, even when a game is shown in its place.
        for action in &self.make_bank {
            action.set_enabled(session.path().is_some());
        }
        self.save_as.set_enabled(session.path().is_some());
        self.unwatch.set_enabled(!seen);
        self.keep.set_enabled(
            watch
                .as_ref()
                .is_some_and(|watch| !watch.history().is_empty()),
        );
    }

    /// Shows the result of opening the description at `path`.
    fn opened(self: &Rc<Self>, path: &Path, result: Result<(), OpenError>) -> bool {
        match result {
            Ok(()) => {
                // From now on, the studio shows what was just opened.
                self.look_away();
                self.changed(false);
                true
            }
            // The description that was open before is still open, and the studio shows it as it was.
            Err(error) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                self.say(&format!("{}: {error}", name.to_string_lossy()));
                false
            }
        }
    }

    /// Builds the view of what is open.
    fn show(self: &Rc<Self>) {
        let session = self.session.borrow();
        let (Some(model), Some(path)) = (session.model(), session.path()) else {
            return;
        };
        let rows = Rows {
            buses: self.show_buses(model, &session),
            events: self.show_events(model, &session),
            sounds: self.show_sounds(model),
        };
        self.show_parameters(model, &session);
        self.show_source_of(&session);
        *self.rows.borrow_mut() = rows;
        // If the studio watches a game, the bank stays behind the game.
        // The studio still reads the bank again when the bank changes.
        // The user sees the bank when the studio stops watching the game.
        if self.watch.borrow().is_none() {
            self.stack.set_visible_child_name("bank");
        }
        self.watch(path);
        drop(session);
        self.show_found();
        self.show_problems();
        self.show_state();
    }

    /// Shows, in the lists of the events, of the parameters and of the sounds, only the lines that the user looks for (see [`crate::search`]).
    /// A list with lines that are all hidden says so.
    fn show_found(&self) {
        let session = self.session.borrow();
        let Some(model) = session.model() else {
            return;
        };
        let query = Query::new(&self.find.text());
        let playing = self.playing_now.borrow();
        let only_playing = self
            .find_playing
            .is_active()
            .then(|| (playing.0.as_slice(), playing.1.as_slice()));
        let shown = search::shown(model, &query, only_playing);
        let lists = [
            (&self.events, &shown.events),
            (&self.parameters, &shown.parameters),
            (&self.sounds, &shown.sounds),
        ];
        let says = if query.is_empty() {
            [
                tr("No event plays at this moment."),
                tr("No parameter plays at this moment."),
                tr("No sound plays at this moment."),
            ]
        } else {
            [
                tr("No event is found with these words."),
                tr("No parameter is found with these words."),
                tr("No sound is found with these words."),
            ]
        };
        for (((holder, lines), nothing), says) in
            lists.into_iter().zip(&self.nothing_found).zip(says)
        {
            // A list with nothing in it holds a sentence that says so, and no line.
            let Some((frame, rows)) = list_in(holder) else {
                continue;
            };
            for (row, shown) in rows.iter().zip(lines) {
                row.set_visible(*shown);
            }
            let any = lines.contains(&true);
            frame.set_visible(any);
            if nothing.parent().is_none() {
                holder.append(nothing);
            }
            nothing.set_visible(!any);
            // With no word typed, the lines are hidden because nothing plays.
            nothing.set_label(says);
        }
    }

    /// Shows the things of the bank that are probably not wanted, if the list has changed.
    /// The button at the top says how many there are.
    /// In the list, each line says one thing, and has a button that opens what there is to change.
    fn show_problems(self: &Rc<Self>) {
        let now = self.session.borrow().problems();
        if now == *self.problems_shown.borrow() {
            return;
        }
        clear(&self.problems);
        self.problems_button.set_visible(!now.is_empty());
        self.problems_count.set_label(&now.len().to_string());
        let says = say_n!(
            "{n} thing to check in this bank",
            "{n} things to check in this bank",
            n = now.len()
        );
        self.problems_button.set_tooltip_text(Some(&says));
        self.problems_button
            .update_property(&[gtk::accessible::Property::Label(&says)]);
        if now.is_empty() {
            self.problems_button.popdown();
        }
        for problem in &now {
            let says = gtk::Label::builder()
                .label(&problem.says)
                .xalign(0.0)
                .hexpand(true)
                .wrap(true)
                .max_width_chars(48)
                .build();
            let line = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(8)
                .build();
            line.append(&says);
            if let Some(item) = &problem.item {
                let open =
                    self.edit_button(item.clone(), &say!("Open: {what}", what = problem.says));
                // The list closes when the user goes to the thing.
                open.connect_clicked({
                    let button = self.problems_button.downgrade();
                    move |_| {
                        if let Some(button) = button.upgrade() {
                            button.popdown();
                        }
                    }
                });
                line.append(&open);
            }
            self.problems.append(&line);
        }
        *self.problems_shown.borrow_mut() = now;
    }

    /// The buses, shown as a tree.
    /// Each bus is shown with its voices, its meter and the loudest level that it reached.
    /// Each bus also has a button that tells the bus to wait, and to continue.
    /// Under each bus are its effects, each with its cost.
    fn show_buses(self: &Rc<Self>, model: &Model, session: &Session) -> Vec<BusWidgets> {
        clear(&self.buses);
        // A bus that was already shown continues from the value that its meter showed.
        let shown: Vec<((String, bool), [Meter; 2])> = self
            .rows
            .borrow()
            .buses
            .iter()
            .map(|row| (row.bus.clone(), *row.meters.borrow()))
            .collect();
        let grid = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(6)
            .build();
        for (column, head) in [
            tr("bus"),
            tr("voices"),
            tr("heard"),
            tr("level"),
            tr("loudest"),
        ]
        .into_iter()
        .enumerate()
        {
            let head = aside(head);
            head.set_xalign(if matches!(column, 1 | 2 | 4) {
                1.0
            } else {
                0.0
            });
            grid.attach(&head, column as i32, 0, 1, 1);
        }
        let mut widgets = Vec::new();
        let mut line = 1;
        for (at, bus) in model.buses.iter().enumerate() {
            let indent = 18 * bus.depth as i32;
            let name = gtk::Label::builder()
                .label(&bus.name)
                .xalign(0.0)
                .margin_start(indent)
                .build();
            let which = (bus.name.clone(), bus.depth == 0);
            let was = shown.iter().find(|(bus, _)| *bus == which);
            let meters = Rc::new(RefCell::new(
                was.map_or([Meter::new(); 2], |(_, meters)| *meters),
            ));
            let level = gtk::DrawingArea::builder()
                .content_width(100)
                .content_height(14)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build();
            level.update_property(&[gtk::accessible::Property::Label(&say!(
                "Level of {bus}",
                bus = bus.name
            ))]);
            level.set_draw_func({
                let meters = meters.clone();
                move |area, cr, width, height| {
                    draw_meters(area, cr, width, height, &meters.borrow())
                }
            });
            let (voices, heard, peak) = (figure(4), figure(4), figure(9));
            grid.attach(&name, 0, line, 1, 1);
            grid.attach(&voices, 1, line, 1, 1);
            grid.attach(&heard, 2, line, 1, 1);
            grid.attach(&level, 3, line, 1, 1);
            grid.attach(&peak, 4, line, 1, 1);
            // Each button gets its value before any handler listens.
            // This value is not a choice of the user at this moment: the bus was told this before the studio built this view again.
            let pause = self.bus_toggle(
                "media-playback-pause-symbolic",
                (
                    say!("Make {bus} wait", bus = bus.name),
                    say!("{bus} waits", bus = bus.name),
                ),
                session.is_bus_paused(at).unwrap_or(false),
                (at, Session::set_bus_paused),
            );
            grid.attach(&pause, 5, line, 1, 1);
            let mute = self.bus_toggle(
                "M",
                (
                    say!("Mute {bus}", bus = bus.name),
                    say!("{bus} is muted", bus = bus.name),
                ),
                session.is_bus_muted(at).unwrap_or(false),
                (at, Session::set_bus_muted),
            );
            grid.attach(&mute, 6, line, 1, 1);
            // Every sound plays into the master or into a bus under it, so the master is not heard alone.
            let solo = (bus.depth > 0).then(|| {
                self.bus_toggle(
                    "S",
                    (
                        say!("Hear only {bus}", bus = bus.name),
                        say!("{bus} is heard alone", bus = bus.name),
                    ),
                    session.is_bus_solo(at).unwrap_or(false),
                    (at, Session::set_bus_solo),
                )
            });
            if let Some(solo) = &solo {
                grid.attach(solo, 7, line, 1, 1);
            }
            if bus.depth > 0 {
                let edit = self.edit_button(
                    Item::Bus(bus.name.clone()),
                    &say!("Change {bus}", bus = bus.name),
                );
                grid.attach(&edit, 8, line, 1, 1);
            }
            line += 1;

            let mut effects = Vec::new();
            for (index, effect) in bus.effects.iter().enumerate() {
                let edit = self.edit_button(
                    Item::Effect {
                        bus: bus.name.clone(),
                        index,
                    },
                    &say!("Change this effect of {bus}", bus = bus.name),
                );
                grid.attach(&edit, 8, line, 1, 1);
                let label = aside(effect);
                label.set_margin_start(indent + 18);
                let cost = figure(13);
                cost.add_css_class("dim-label");
                cost.add_css_class("caption");
                cost.set_tooltip_text(Some(tr("The part of the time that this effect uses")));
                grid.attach(&label, 0, line, 3, 1);
                grid.attach(&cost, 3, line, 2, 1);
                effects.push(cost);
                line += 1;
            }
            for note in &bus.notes {
                let label = aside(note);
                label.set_margin_start(indent + 18);
                grid.attach(&label, 0, line, 5, 1);
                line += 1;
            }
            widgets.push(BusWidgets {
                bus: which,
                name,
                pause,
                mute,
                solo,
                meters,
                level,
                voices,
                heard,
                peak,
                effects,
            });
        }
        self.buses.append(&grid);
        widgets
    }

    /// Makes a button, for the line of a bus, that turns something of the bus on and off.
    /// The button shows `shown`: one letter, or the icon of that name.
    /// `says` holds what the button does, and what is true of the bus when the button is on.
    /// `on` says whether the button is on at the start.
    /// `set` holds the line of the bus, and the function that tells the session.
    fn bus_toggle(
        self: &Rc<Self>,
        shown: &str,
        says: (String, String),
        on: bool,
        set: (usize, fn(&mut Session, usize, bool)),
    ) -> gtk::ToggleButton {
        self.line_toggle(shown, says, on, move |studio, on| {
            let (at, set) = set;
            set(&mut studio.session.borrow_mut(), at, on);
        })
    }

    /// Makes a button as [`Studio::bus_toggle`] does, and the button calls `turned` each time it is turned on or off.
    fn line_toggle(
        self: &Rc<Self>,
        shown: &str,
        says: (String, String),
        on: bool,
        turned: impl Fn(&Studio, bool) + 'static,
    ) -> gtk::ToggleButton {
        let button = gtk::ToggleButton::builder()
            .tooltip_text(says.0)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .active(on)
            .build();
        if shown.chars().count() == 1 {
            button.set_label(shown);
            button.add_css_class("letter");
        } else {
            button.set_icon_name(shown);
        }
        button.update_property(&[gtk::accessible::Property::Label(&says.1)]);
        // The button is faint when it is not on, as the other buttons of this kind are.
        if !on {
            button.add_css_class("dim-label");
        }
        button.connect_toggled({
            let weak = Rc::downgrade(self);
            move |button| {
                if button.is_active() {
                    button.remove_css_class("dim-label");
                } else {
                    button.add_css_class("dim-label");
                }
                if let Some(studio) = weak.upgrade() {
                    turned(&studio, button.is_active());
                }
            }
        });
        button
    }

    /// Returns the data that the plan is drawn from at the moment.
    fn space(&self) -> Space {
        self.space.borrow().clone()
    }

    /// Chooses the source with this number, counted from zero, and shows what this source has in the controls under the plan.
    fn choose_source(&self, source: usize) {
        self.session.borrow_mut().choose(source);
        self.show_chosen();
    }

    /// Shows the chosen source: on the plan, and in the controls that say how it moves and what is between it and the listener.
    /// Also shows on the button of each event the source that the event is played from, because the numbers of the sources can be new.
    fn show_chosen(&self) {
        let session = self.session.borrow();
        let was = self.syncing.replace(true);
        let passing = session.passing();
        if let Some(speed) = passing {
            self.speed.set_value(f64::from(speed));
        }
        self.passes.set_active(passing.is_some());
        self.occlusion.set_value(f64::from(session.occlusion()));
        self.obstruction.set_value(f64::from(session.obstruction()));
        self.syncing.set(was);
        self.show_places(&session);
        self.show_source_of(&session);
    }

    /// Shows on the button of each event the source that the event is played from.
    fn show_places(&self, session: &Session) {
        let was = self.syncing.replace(true);
        let several = session.sources().len() > 1;
        for (line, (name, button, number)) in self.places.borrow().iter().enumerate() {
            let from = session.source_of(line).flatten();
            show_place(name, button, number, from, several);
        }
        self.syncing.set(was);
    }

    /// Returns the plan as it is drawn at the moment.
    fn plan_drawn(&self) -> Plan {
        Plan::in_box(
            self.space.borrow().shown,
            f64::from(self.plan.width()),
            f64::from(self.plan.height()),
        )
    }

    /// Takes what is under the given point of the drawing of the plan, and puts it at this point.
    /// This is a source when the point is on a source, and this source is then the chosen source.
    /// This is the listener when the point is on the listener and on no source.
    /// In every other case this is the chosen source, which goes to the point from wherever it is.
    fn press_plan(&self, x: f64, y: f64) {
        let (space, plan) = (self.space(), self.plan_drawn());
        let away = |place: Place| {
            let (at_x, at_y) = plan.point(place);
            (at_x - x).hypot(at_y - y)
        };
        // The chosen source if it is under the point, and if not the nearest source that is under the point.
        let under = if away(space.source()) <= GRIP {
            Some(space.chosen)
        } else {
            let sources = space.sources.iter().enumerate();
            sources
                .map(|(source, (place, _))| (source, away(*place)))
                .filter(|(_, away)| *away <= GRIP)
                .min_by(|one, other| one.1.total_cmp(&other.1))
                .map(|(source, _)| source)
        };
        self.held.set(match under {
            Some(source) => {
                if source != space.chosen {
                    self.choose_source(source);
                }
                Held::Source
            }
            None if away(space.listener) <= GRIP => Held::Listener,
            None => Held::Source,
        });
        self.drag_plan(x, y);
    }

    /// Puts what the user holds at the given point of the drawing of the plan.
    fn drag_plan(&self, x: f64, y: f64) {
        let place = self.plan_drawn().place(x, y);
        match self.held.get() {
            Held::Source => self.put_source(place),
            Held::Listener => self.put_listener(place),
        }
    }

    /// Turns the listener toward the given point of the drawing of the plan.
    fn face_point(&self, x: f64, y: f64) {
        let place = self.plan_drawn().place(x, y);
        if let Some(facing) = self.space().listener.facing_to(place) {
            self.turn_listener(facing);
        }
    }

    /// Puts the listener at the given place, and shows the listener there.
    fn put_listener(&self, place: Place) {
        self.session.borrow_mut().set_listener(place);
        self.show_source();
    }

    /// Turns the listener to face the given direction, in degrees, and shows the listener so.
    fn turn_listener(&self, facing: f32) {
        // The field of the direction also calls this when the studio itself writes in the field what the session says.
        // The session is in use at that moment, and it already faces this direction.
        let Ok(mut session) = self.session.try_borrow_mut() else {
            return;
        };
        session.set_facing(facing);
        drop(session);
        self.show_source();
    }

    /// Puts the listener back as it is at the start: in the middle of the plan, facing the top.
    fn listener_home(&self) {
        {
            let mut session = self.session.borrow_mut();
            session.set_listener(Place::MIDDLE);
            session.set_facing(0.0);
        }
        self.show_source();
    }

    /// Puts the source at the given place, and shows the source there.
    fn put_source(&self, place: Place) {
        self.session.borrow_mut().set_place(place);
        self.show_source();
    }

    /// Shows the plan from one step nearer, or from one step further away.
    fn look(&self, nearer: bool) {
        self.session.borrow_mut().look(nearer);
        self.show_source();
    }

    /// Makes the source pass the listener by itself, or makes the source stay, as the check box says.
    /// The source moves at the speed that is asked for.
    fn set_passing(&self) {
        if self.syncing.get() {
            return;
        }
        let speed = self.passes.is_active().then(|| self.speed.value() as f32);
        self.session.borrow_mut().set_passing(speed);
        self.show_source();
    }

    /// Shows the source at the place that the session has for it.
    fn show_source(&self) {
        self.show_source_of(&self.session.borrow());
    }

    fn show_source_of(&self, session: &Session) {
        let sources = session.sources();
        let (count, chosen) = (sources.len(), session.chosen());
        self.space.replace(Space {
            sources,
            chosen,
            shown: session.shown(),
            listener: session.listener(),
            facing: session.facing(),
        });
        self.add_source.set_sensitive(count < MOST_SOURCES);
        self.remove_source.set_sensitive(count > 1);
        self.nearer.set_sensitive(session.can_look(true));
        self.wider.set_sensitive(session.can_look(false));
        // The field keeps what the user wrote in it when this is the direction that the listener faces: -180 is the same direction as 180.
        if plan::turned(self.facing.value() as f32) != session.facing() {
            self.facing.set_value(f64::from(session.facing()));
        }
        // The place of the chosen source is written as the listener sees it.
        // When there are several sources, the number of the chosen source is written first.
        let seen = session.seen().written();
        self.place_text.set_label(&match count {
            1 => seen,
            _ => say!("source {number}: {seen}", number = chosen + 1, seen),
        });
        let shift = plan::shift_written(session.shift());
        self.shift_text.set_label(shift.as_deref().unwrap_or(""));
        self.plan.queue_draw();
    }

    /// The events.
    /// Each event is shown with the control that plays it and the control that stops it.
    /// Each event also shows whether it is played from the place of the source.
    fn show_events(self: &Rc<Self>, model: &Model, session: &Session) -> Vec<gtk::Label> {
        clear(&self.events);
        self.places.borrow_mut().clear();
        if model.events.is_empty() {
            self.events.append(&aside(tr("This bank has no events.")));
            return Vec::new();
        }
        let mut places = Vec::new();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["rich-list"])
            .build();
        let mut playing = Vec::new();
        for (line, event) in model.events.iter().enumerate() {
            let play = icon_button(
                "media-playback-start-symbolic",
                &say!("Play {event}", event = event.name),
            );
            let stop = icon_button(
                "media-playback-stop-symbolic",
                &say!("Stop {event}", event = event.name),
            );
            let weak = Rc::downgrade(self);
            play.connect_clicked({
                let weak = weak.clone();
                move |_| {
                    if let Some(studio) = weak.upgrade() {
                        studio.session.borrow().play(line);
                    }
                }
            });
            stop.connect_clicked(move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.session.borrow().stop(line);
                }
            });
            // The name of the event, with the number of instances of the event that are playing, is between the control that plays the event and the control that changes the event.
            // Under them is the text that describes the event, as wide as the row.
            let count = gtk::Label::builder()
                .xalign(1.0)
                .css_classes(["numeric", "dim-label"])
                .build();
            let name = gtk::Label::builder()
                .label(&event.name)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            let head = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(8)
                .build();
            // The button that says which source the event is played from, with the number of this source when there are several sources.
            let number = gtk::Label::builder()
                .css_classes(["caption", "numeric"])
                .build();
            let pin = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(2)
                .build();
            pin.append(&gtk::Image::from_icon_name("mark-location-symbolic"));
            pin.append(&number);
            let placed = gtk::ToggleButton::builder()
                .child(&pin)
                .tooltip_text(say!(
                    "Play {event} from the place of a source, and not without a place. \
                     When there are several sources, each press goes to the next source, and \
                     after the last source to no place.",
                    event = event.name
                ))
                .valign(gtk::Align::Center)
                .css_classes(["flat"])
                .build();
            // Set what the button shows before any handler listens.
            // This is not a choice of the user.
            // The button is faint when it is not on, so the user sees the difference quickly, whatever the theme does with a button that is pressed in.
            show_place(
                &event.name,
                &placed,
                &number,
                session.source_of(line).unwrap_or(event.placed.then_some(0)),
                session.sources().len() > 1,
            );
            placed.connect_toggled({
                let weak = Rc::downgrade(self);
                move |_| {
                    let Some(studio) = weak.upgrade().filter(|studio| !studio.syncing.get()) else {
                        return;
                    };
                    studio.session.borrow_mut().next_source_of(line);
                    studio.show_places(&studio.session.borrow());
                }
            });
            places.push((event.name.clone(), placed.clone(), number));
            head.append(&play);
            head.append(&stop);
            head.append(&name);
            head.append(&count);
            head.append(&placed);
            head.append(&self.edit_button(
                Item::Event(event.name.clone()),
                &say!("Change {event}", event = event.name),
            ));
            let row = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(4)
                .build();
            row.append(&head);
            let sounds = aside(&event.sounds);
            // The line can be short, so all the names are shown when the pointer rests on it.
            sounds.set_tooltip_text(Some(&event.plays.join(", ")));
            row.append(&sounds);
            if !event.traits.is_empty() {
                row.append(&aside(&event.traits));
            }
            let line = gtk::ListBoxRow::builder()
                .child(&row)
                .activatable(false)
                .build();
            // Sound files that are dropped onto the event are played by this event.
            line.add_controller(self.drop_place(Onto::Event(event.name.clone())));
            list.append(&line);
            playing.push(count);
        }
        self.places.replace(places);
        self.events
            .append(&gtk::Frame::builder().child(&list).build());
        playing
    }

    /// The parameters.
    /// Each parameter has a slider over its range, set to the value that the session has for it.
    fn show_parameters(self: &Rc<Self>, model: &Model, session: &Session) {
        clear(&self.parameters);
        if model.parameters.is_empty() {
            self.parameters
                .append(&aside(tr("This bank has no parameters.")));
            return;
        }
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["rich-list"])
            .build();
        for (line, parameter) in model.parameters.iter().enumerate() {
            let value = session.parameter(line).unwrap_or(parameter.value);
            let (low, high) = (f64::from(parameter.range.0), f64::from(parameter.range.1));
            let name = gtk::Label::builder()
                .label(&parameter.name)
                .xalign(0.0)
                .hexpand(true)
                .build();
            let written = figure(8);
            written.set_label(&parameter.written(value));
            let back = icon_button(
                "edit-clear-symbolic",
                &say!(
                    "Set back to {value}, the value at the start",
                    value = parameter.written(parameter.value)
                ),
            );
            back.add_css_class("flat");
            let slider = gtk::Scale::with_range(
                gtk::Orientation::Horizontal,
                low,
                high,
                (high - low) / 100.0,
            );
            slider.set_draw_value(false);
            // The slider goes to the exact place where the user puts it, not to the nearest step.
            slider.set_round_digits(-1);
            slider.set_hexpand(true);
            slider.update_property(&[gtk::accessible::Property::Label(&parameter.name)]);
            slider.add_mark(f64::from(parameter.value), gtk::PositionType::Bottom, None);
            // Set the value before any handler listens.
            // This value is not a move of the user.
            slider.set_value(f64::from(value));
            slider.connect_value_changed({
                let weak = Rc::downgrade(self);
                let (written, parameter) = (written.clone(), parameter.clone());
                move |slider| {
                    let value = slider.value() as f32;
                    written.set_label(&parameter.written(value));
                    if let Some(studio) = weak.upgrade() {
                        studio.session.borrow_mut().set_parameter(line, value);
                    }
                }
            });
            back.connect_clicked({
                let (slider, start) = (slider.clone(), f64::from(parameter.value));
                move |_| slider.set_value(start)
            });

            let head = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(8)
                .build();
            head.append(&name);
            head.append(&written);
            head.append(&back);
            head.append(&self.edit_button(
                Item::Parameter(parameter.name.clone()),
                &say!("Change {parameter}", parameter = parameter.name),
            ));
            let row = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .build();
            row.append(&head);
            row.append(&slider);
            row.append(&aside(&if parameter.drives.is_empty() {
                tr("controls nothing").to_owned()
            } else {
                // Translators: this is what comes between two things in "controls the gain of music, the pitch of rain".
                let between = tr(", the ");
                say!("controls the {what}", what = parameter.drives.join(between))
            }));
            list.append(
                &gtk::ListBoxRow::builder()
                    .child(&row)
                    .activatable(false)
                    .build(),
            );
        }
        self.parameters
            .append(&gtk::Frame::builder().child(&list).build());
    }

    /// The sounds.
    /// Each sound is shown with the file that holds it and the events that play it.
    fn show_sounds(self: &Rc<Self>, model: &Model) -> Vec<gtk::Label> {
        clear(&self.sounds);
        if model.sounds.is_empty() {
            self.sounds.append(&aside(tr("This bank has no sounds.")));
            return Vec::new();
        }
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["rich-list"])
            .build();
        let mut playing = Vec::new();
        for (line, sound) in model.sounds.iter().enumerate() {
            // The control that plays the sound as it is, whatever events exist to play the sound in another way.
            // And the control that stops this playing.
            let hear = icon_button(
                "media-playback-start-symbolic",
                &say!(
                    "Play {sound} alone: one time, without a place and without an event",
                    sound = sound.name
                ),
            );
            let hush = icon_button(
                "media-playback-stop-symbolic",
                &say!("Stop the sound {sound}", sound = sound.name),
            );
            let weak = Rc::downgrade(self);
            hear.connect_clicked({
                let weak = weak.clone();
                move |_| {
                    if let Some(studio) = weak.upgrade() {
                        studio.session.borrow_mut().hear(line);
                    }
                }
            });
            hush.connect_clicked(move |_| {
                if let Some(studio) = weak.upgrade() {
                    studio.session.borrow().hush(line);
                }
            });
            let count = gtk::Label::builder()
                .xalign(1.0)
                .valign(gtk::Align::Center)
                .css_classes(["numeric", "dim-label"])
                .build();
            let name = gtk::Label::builder()
                .label(&sound.name)
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            let said = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build();
            said.append(&name);
            said.append(&aside(&sound.said()));
            let row = gtk::Box::builder()
                .orientation(gtk::Orientation::Horizontal)
                .spacing(8)
                .build();
            row.append(&hear);
            row.append(&hush);
            row.append(&said);
            row.append(&count);
            playing.push(count);
            row.append(&self.edit_button(
                Item::Sound(sound.name.clone()),
                &say!("Change {sound}", sound = sound.name),
            ));
            list.append(
                &gtk::ListBoxRow::builder()
                    .child(&row)
                    .activatable(false)
                    .build(),
            );
        }
        self.sounds
            .append(&gtk::Frame::builder().child(&list).build());
        playing
    }

    /// Watches the file of the description at `path`, to read the description again when the file changes.
    /// The description is written in another program, and heard in the studio.
    fn watch(self: &Rc<Self>, path: &Path) {
        if let Some(monitor) = self.monitor.borrow_mut().take() {
            monitor.cancel();
        }
        let watched = gio::File::for_path(path)
            .monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE);
        // On a system where nothing can watch the file, the user still has the button.
        let Ok(monitor) = watched else { return };
        let weak = Rc::downgrade(self);
        monitor.connect_changed(move |_, _, _, event| {
            use gio::FileMonitorEvent::{Changed, ChangesDoneHint, Created, MovedIn, Renamed};
            let written = matches!(
                event,
                Changed | ChangesDoneHint | Created | MovedIn | Renamed
            );
            if let Some(studio) = weak.upgrade().filter(|_| written) {
                studio.reload_due.set(Some(Instant::now() + SETTLE));
            }
        });
        *self.monitor.borrow_mut() = Some(monitor);
    }

    /// Asks the engine what state it is in, and shows this state.
    fn tick(self: &Rc<Self>) {
        let now = Instant::now();
        let seconds = now.duration_since(self.ticked.replace(now)).as_secs_f32();
        if self.edit_due.get().is_some_and(|due| now >= due) {
            self.make_changes();
        }
        if self.reload_due.get().is_some_and(|due| now >= due) {
            self.reload_due.set(None);
            self.look_again();
        }
        let full;
        let levels = {
            let mut session = self.session.borrow_mut();
            session.advance(seconds);
            // A source that moves is shown at the place that it has reached.
            if session.passing().is_some() {
                self.show_source_of(&session);
            }
            // The button that records shows the length of what is recorded.
            if let Some(recorded) = session.recorded() {
                self.recorded.set_label(&take::clock(recorded));
            }
            full = session.recording_is_full();
            session.levels()
        };
        if full && self.end_recording() {
            self.tell(&say!(
                "The recording stopped by itself: it is {minutes} minutes long, and \
                             this is the longest.",
                minutes = take::LONGEST / 60
            ));
            self.choose_where_to_write_take();
        }

        let rows = self.rows.borrow();
        for (row, level) in rows.buses.iter().zip(&levels.buses) {
            let loudest = {
                let mut meters = row.meters.borrow_mut();
                let before = *meters;
                meters[0].update(level.peak.0, seconds);
                meters[1].update(level.peak.1, seconds);
                if *meters != before {
                    row.level.queue_draw();
                }
                meters[0].held().max(meters[1].held())
            };
            row.voices.set_label(&level.voices.to_string());
            row.heard.set_label(&level.heard.to_string());
            // A bus that waits or that is muted gives no sound, so the studio says why in the place of a level.
            // The words tell a bus that was told to wait from a bus that waits for a bus that it plays into.
            row.peak
                .set_label(&match (level.paused, level.waits, level.muted) {
                    (true, ..) => tr("paused").to_owned(),
                    (false, true, _) => tr("waits").to_owned(),
                    (false, false, true) => tr("muted").to_owned(),
                    (false, false, false) => levels::written(loudest),
                });
            // The name is faint while the sounds that play into the bus are not heard.
            make_faint(&row.name, level.waits || level.muted || level.apart);
            for (cost, load) in row.effects.iter().zip(&level.effects) {
                cost.set_label(&say!("uses {load:.2} %", load = load * 100.0));
            }
        }
        for (count, &instances) in rows.events.iter().zip(&levels.events) {
            count.set_label(&match instances {
                0 => String::new(),
                playing => say_n!("{n} playing", "{n} playing", n = playing),
            });
        }
        for (count, &instances) in rows.sounds.iter().zip(&levels.sounds) {
            count.set_label(&match instances {
                0 => String::new(),
                1 => tr("playing").to_owned(),
                times => say!("playing {times} times", times),
            });
        }

        // What follows can build the lists again, for example when a bank has just been read, so the lines are let go here.
        drop(rows);

        // A device has appeared, or a device has gone.
        // The studio says so, but only when the studio is not showing a message about a problem.
        let was = self.heard.replace(Some(levels.heard_at_all));
        if let Some(said) = levels::heard_said(was, levels.heard_at_all) {
            let wrong = self.problem.reveals_child() && self.problem_bar.has_css_class("problem");
            if !wrong {
                self.tell(said);
            }
        }
        self.loads.borrow_mut().push(levels.load);
        // The bar at the bottom shows the engine of the game, while the studio watches a game.
        // Otherwise the bar shows the engine of the studio.
        // What plays has changed, so the lines to show change too when the user asked for what plays only.
        let playing = (levels.events.clone(), levels.sounds.clone());
        if *self.playing_now.borrow() != playing {
            *self.playing_now.borrow_mut() = playing;
            if self.find_playing.is_active() {
                self.show_found();
            }
        }
        self.read_on();
        self.show_shapes();
        self.show_strengths();
        // The list of what to check can change while the bank plays: the sound can go over the full scale.
        self.show_problems();
        // The curves of the form mark the value of their parameter, and this value has moved.
        let marked = self.parameter_now();
        if self.curve_marked.replace(marked) != marked {
            self.redraw_curves();
        }
        let of_the_game = self.show_game(now);
        self.show_differences(match &of_the_game {
            Some(Some(game)) => Some(game),
            _ => None,
        });
        let (mut state, voices, heard, rate, mean, highest) = match of_the_game {
            Some(Some(game)) => {
                let loads = self.game_loads.borrow();
                // For a past moment that the user looks at, the bar shows the time that mixing took at that moment, not over the last half minute.
                let past = self.game_history_shown.borrow().moment.is_some();
                let (said, mean, highest) = if past {
                    (
                        tr("the game at an earlier moment"),
                        game.load,
                        game.peak_load,
                    )
                } else {
                    let (mean, highest) = loads
                        .as_ref()
                        .map_or((0.0, 0.0), |loads| (loads.mean(), loads.highest()));
                    (tr("the game"), mean, highest)
                };
                let state = vec![said.to_owned()];
                (
                    state,
                    game.voices,
                    game.heard,
                    game.sample_rate,
                    mean,
                    highest,
                )
            }
            Some(None) => {
                self.state.set_label(tr("no game"));
                self.load_text.set_label("");
                self.load_curve.queue_draw();
                return;
            }
            None => {
                let loads = self.loads.borrow();
                let mut state = Vec::new();
                if !levels.heard_at_all {
                    state.push(tr("no output device: you hear nothing").to_owned());
                }
                (
                    state,
                    levels.voices,
                    levels.heard,
                    levels.sample_rate,
                    loads.mean(),
                    loads.highest(),
                )
            }
        };
        self.load_curve.queue_draw();
        self.load_text.set_label(&say!(
            "load {mean:.1} %, highest {highest:.1} %",
            mean = mean * 100.0,
            highest = highest * 100.0
        ));
        state.push(format!(
            "{}, {}",
            levels::voices_said(voices),
            levels::heard_of_them(heard)
        ));
        if let Some(rate) = rate {
            state.push(say!("{rate} Hz", rate));
        }
        self.state.set_label(&state.join(" \u{b7} "));
    }

    /// Starts to watch the game that serves what it says of itself at `address`.
    /// This game replaces any game that the studio watched before.
    /// The studio shows the game in place of the bank.
    fn look_into(self: &Rc<Self>, address: &str) {
        let Some(address) = watch::address(address) else {
            self.say(&watch::not_an_address(address));
            return;
        };
        self.make_changes();
        self.watch_at.set_text(&address);
        let watch = Watch::start(&address);
        self.game_moment.set(None);
        self.forget_game();
        *self.game_loads.borrow_mut() = Some(watch.loads().clone());
        *self.watch.borrow_mut() = Some(watch);
        self.problem.set_reveal_child(false);
        self.stack.set_visible_child_name("game");
        self.show_state();
        self.show_game(Instant::now());
    }

    /// Stops watching the game, if the studio watches one, and shows what was behind the game.
    fn look_away(&self) {
        if self.watch.borrow_mut().take().is_none() {
            return;
        }
        self.game_moment.set(None);
        self.forget_game();
        let behind = if self.session.borrow().model().is_some() {
            "bank"
        } else {
            "empty"
        };
        self.stack.set_visible_child_name(behind);
        self.show_state();
    }

    /// Removes what was shown of a game.
    fn forget_game(&self) {
        *self.game_rows.borrow_mut() = GameRows::default();
        *self.game_loads.borrow_mut() = None;
        for holder in [&self.game_buses, &self.game_events, &self.game_parameters] {
            clear(holder);
        }
        for figure in &self.game_totals {
            figure.set_label("");
        }
    }

    /// Shows what the game said over the time that the studio keeps.
    /// The studio shows the strip, and a summary of what the strip holds.
    fn show_history(&self, watch: &Watch, moment: Option<f64>) {
        let history = watch.history();
        {
            let mut shown = self.game_history_shown.borrow_mut();
            shown.said = history
                .entries()
                .map(|(at, said)| (at, said.load, said.peak_load))
                .collect();
            shown.moment = moment;
        }
        self.game_history.queue_draw();
        self.game_summary.set_label(&if history.is_empty() {
            tr("No history of the game is kept yet.").to_owned()
        } else {
            let all = history.summary();
            let (fewest, most) = (all.voices.least as usize, all.voices.most as usize);
            let voices = if fewest == most {
                levels::voices_said(most)
            } else {
                say!("from {fewest} to {most} voices", fewest, most)
            };
            say!(
                "during {long}: mixing used {mean:.1} % of the time, highest {highest:.1} % \
                  \u{b7} {voices}",
                long = watch::lasted(all.seconds),
                mean = all.load.mean * 100.0,
                highest = all.worst_load * 100.0,
                voices
            )
        });
        self.keep.set_enabled(!history.is_empty());
    }

    /// Takes what the watched game has said since the last time, and shows it.
    /// Returns nothing if the studio watches no game.
    /// Otherwise returns the game as it last said, if the game is there and has said something.
    fn show_game(self: &Rc<Self>, now: Instant) -> Option<Option<Game>> {
        let mut watch = self.watch.borrow_mut();
        let watch = watch.as_mut()?;
        let anything = watch.take(now);
        let mut rows = self.game_rows.borrow_mut();
        if !anything && rows.fresh {
            // For a game that is shown as it is now, the studio writes the state text again each time.
            // The reason is that the state text says how long the game has said nothing, when the game has said nothing for some time.
            if self.game_history_shown.borrow().moment.is_none() {
                self.game_state.set_label(&watch.written(now));
            }
            return Some(rows.shown.clone());
        }
        // The game as it is now, or as it was at the moment that the user looks at.
        // For what was kept in a file, the studio uses the last moment, unless another moment was chosen.
        let kept = *watch.state() == watch::State::Kept;
        let last = watch.history().entries().last().map(|(at, _)| at);
        let moment = self.game_moment.get().or(last.filter(|_| kept));
        let was = moment.and_then(|moment| watch.as_it_was(moment));
        self.game_state.set_label(&match &was {
            Some((at, _)) => watch.written_as_it_was(*at),
            None => watch.written(now),
        });
        self.game_now.set_visible(self.game_moment.get().is_some());
        self.show_history(watch, was.as_ref().map(|(at, _)| *at));
        rows.fresh = true;
        let past = was.is_some();
        let game = match was {
            Some((_, game)) => Some(game),
            None => watch.game().cloned(),
        };
        // The loads of the game.
        // Where there is no game, the studio shows no loads at all, and does not show the loads of the studio.
        let Some(game) = game.as_ref() else {
            drop(rows);
            self.forget_game();
            self.game_rows.borrow_mut().fresh = true;
            *self.game_loads.borrow_mut() = Some(watch.loads().clone());
            return Some(None);
        };
        *self.game_loads.borrow_mut() = Some(watch.loads().clone());

        // The rows are built again when a game that the studio did not know as a game that can be tuned can now be tuned, or the opposite.
        // The rows are then built with the controls that change the game, or without these controls.
        // A past moment is not changed.
        let tuned = watch.tunes() && !past;
        let before = rows.shown.take().filter(|_| rows.tuned == tuned);
        let before = before.as_ref();
        rows.tuned = tuned;
        if !before.is_some_and(|before| before.has_the_buses_of(game)) {
            rows.buses = self.lay_game_buses(game, tuned);
        }
        if !before.is_some_and(|before| before.has_the_events_of(game)) {
            let names = game.events.iter().map(|(name, _)| name.as_str());
            rows.events = lay_named(&self.game_events, names, 12, tr("No event is playing."));
        }
        if !before.is_some_and(|before| before.has_the_parameters_of(game)) {
            let (shown, set) = self.lay_game_parameters(game, tuned);
            rows.parameters = shown;
            rows.parameters_set = set;
        }

        // The controls that change the game also show what the game says.
        // But a control does not follow the game just after a change that was made from the studio, because the game has not received this change yet.
        // And a control does not follow the game while someone is typing a number in it.
        let follows = !self
            .game_touched
            .get()
            .is_some_and(|touched| now.duration_since(touched) < TUNED);
        let follow = |spin: &gtk::SpinButton, value: f32| {
            let typing = spin.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN);
            if follows && !typing && (spin.value() - f64::from(value)).abs() > 1e-6 {
                spin.set_value(f64::from(value));
            }
        };
        let unheard = if past {
            Default::default()
        } else {
            watch.unheard(game)
        };
        self.game_setting.set(true);
        for (row, bus) in rows.buses.iter().zip(&game.buses) {
            // For a past moment, the meter shows the level that the bus had at that moment.
            let meters = if past {
                let mut then = [Meter::new(); 2];
                then[0].update(bus.peak.0, 0.0);
                then[1].update(bus.peak.1, 0.0);
                then
            } else {
                watch.meters(bus.id)
            };
            if row.meters.replace(meters) != meters {
                row.level.queue_draw();
            }
            row.gain.set_label(&decimal(format!("{:.2}", bus.gain)));
            if let Some(gain) = &row.gain_set {
                follow(gain, bus.gain);
            }
            row.voices.set_label(&bus.voices.to_string());
            row.heard.set_label(&bus.heard.to_string());
            // A bus that waits gives no sound, so the studio says why in the place of a level, as for a bus of the bank.
            // The marks belong to the studio, and not to the game, so they say nothing of a past moment.
            let muted = !past && watch.is_bus_muted(bus.id);
            row.peak.set_label(&match (bus.paused, bus.waits, muted) {
                (true, ..) => tr("paused").to_owned(),
                (false, true, _) => tr("waits").to_owned(),
                (false, false, true) => tr("muted").to_owned(),
                (false, false, false) => levels::written(meters[0].held().max(meters[1].held())),
            });
            make_faint(&row.name, bus.waits || unheard.contains(&bus.id));
            if let Some(mute) = &row.mute {
                mute.set_active(muted);
            }
            if let Some(solo) = &row.solo {
                solo.set_active(watch.is_bus_solo(bus.id));
            }
            if let Some(pause) = row.pause.as_ref().filter(|_| follows) {
                pause.set_active(bus.paused);
            }
            for (cost, effect) in row.effects.iter().zip(&bus.effects) {
                cost.set_label(&match effect.load {
                    Some(load) => say!("uses {load:.2} %", load = load * 100.0),
                    None => tr("off").to_owned(),
                });
            }
            for (on, effect) in row.effects_on.iter().zip(&bus.effects) {
                if follows {
                    on.set_active(effect.load.is_some());
                }
            }
            for (set, effect) in row.effects_set.iter().zip(&bus.effects) {
                for (set, (_, value)) in set.iter().zip(&effect.settings) {
                    follow(set, *value);
                }
            }
        }
        for (count, (_, instances)) in rows.events.iter().zip(&game.events) {
            count.set_label(&say_n!("{n} playing", "{n} playing", n = *instances));
        }
        for (value, parameter) in rows.parameters.iter().zip(&game.parameters) {
            value.set_label(&decimal(format!("{:.3}", parameter.value)));
        }
        for (value, parameter) in rows.parameters_set.iter().zip(&game.parameters) {
            follow(value, parameter.value);
        }
        self.game_setting.set(false);
        let [mixing, voices, waiting, device] = &self.game_totals;
        mixing.set_label(&say!(
            "{load:.1} % of the time, highest {highest:.1} %",
            load = game.load * 100.0,
            highest = game.peak_load * 100.0
        ));
        voices.set_label(&format!(
            "{}, {}, {}",
            game.voices,
            levels::heard_of_them(game.heard),
            // Translators: this is a number of voices that read their sound little by little from its file.
            say_n!("{n} streamed", "{n} streamed", n = game.streams)
        ));
        waiting.set_label(&game.waiting.to_string());
        device.set_label(&match game.sample_rate {
            Some(rate) => say!(
                "{rate} Hz, buffers of {frames} frames",
                rate,
                frames = game.buffer_frames
            ),
            None => tr("has not played yet").to_owned(),
        });
        rows.shown = Some(game.clone());
        Some(Some(game.clone()))
    }

    /// Shows what `game` has at another value than the description that is open behind it.
    /// Each line has a button that writes the value of the game into the description.
    /// The list is laid out again only when it changes, so that a button stays where it is while the user goes to it.
    fn show_differences(self: &Rc<Self>, game: Option<&Game>) {
        let now = {
            let session = self.session.borrow();
            match (game, session.bank(), session.path()) {
                (None, ..) => Differs::NoGame,
                (Some(game), Some(bank), Some(path)) => {
                    let name = path.file_name().unwrap_or(path.as_os_str());
                    let name = name.to_string_lossy().into_owned();
                    Differs::Found(tuned::differences(bank, game), name)
                }
                (Some(_), ..) => Differs::NoBank,
            }
        };
        if *self.differs.borrow() == now {
            return;
        }
        clear(&self.game_differs);
        match &now {
            Differs::Unknown | Differs::NoGame => {}
            Differs::NoBank => self.game_differs.append(&aside(tr(
                "Open the description of the bank that the game plays. \
                 The studio then shows here what the game has at another value, and it writes \
                 this value into the description when you ask.",
            ))),
            Differs::Found(found, name) if found.is_empty() => {
                self.game_differs.append(&aside(&say!(
                    "The buses of the game that {name} also names have the gains and the \
                     effects that {name} says.",
                    name
                )));
            }
            Differs::Found(found, name) => {
                let keep = |label: &str, says: &str, which: Option<usize>| {
                    let button = gtk::Button::builder()
                        .label(label)
                        .tooltip_text(says)
                        .valign(gtk::Align::Center)
                        .build();
                    let weak = Rc::downgrade(self);
                    button.connect_clicked(move |_| {
                        if let Some(studio) = weak.upgrade() {
                            studio.keep_tuned(which);
                        }
                    });
                    button
                };
                for (index, one) in found.iter().enumerate() {
                    let row = gtk::Box::builder()
                        .orientation(gtk::Orientation::Horizontal)
                        .spacing(8)
                        .build();
                    let says = gtk::Label::builder()
                        .label(one.said())
                        .xalign(0.0)
                        .wrap(true)
                        .hexpand(true)
                        .build();
                    row.append(&says);
                    row.append(&keep(
                        tr("Keep"),
                        &say!("Write this value of the game into {name}", name),
                        Some(index),
                    ));
                    self.game_differs.append(&row);
                }
                if found.len() > 1 {
                    let all = keep(
                        tr("Keep all"),
                        &say!("Write all these values of the game into {name}", name),
                        None,
                    );
                    all.set_halign(gtk::Align::End);
                    self.game_differs.append(&all);
                }
            }
        }
        self.differs.replace(now);
    }

    /// Writes into the description a value that the game has, or all the values that the game has at another value than the description.
    /// `which` is the line of the list, or nothing for all the lines.
    /// This is a change like any other change: it is in the file when the description is saved, and it can be undone when the bank is shown again.
    fn keep_tuned(self: &Rc<Self>, which: Option<usize>) {
        // The thing that the line is about, as the list said it when the user pressed the button.
        let wanted = match (&*self.differs.borrow(), which) {
            (Differs::Found(found, _), Some(line)) => match found.get(line) {
                Some(one) => Some(one.what.clone()),
                None => return,
            },
            (Differs::Found(..), None) => None,
            _ => return,
        };
        // What is being typed in a form is made first, and then the game is compared again with the description as it is now.
        self.make_changes();
        let Some(game) = self.game_rows.borrow().shown.clone() else {
            return;
        };
        let (found, name) = {
            let session = self.session.borrow();
            let (Some(bank), Some(path)) = (session.bank(), session.path()) else {
                return;
            };
            let name = path.file_name().unwrap_or(path.as_os_str());
            (
                tuned::differences(bank, &game),
                name.to_string_lossy().into_owned(),
            )
        };
        let change = match &wanted {
            Some(what) => found
                .iter()
                .find(|one| one.what == *what)
                .map(|one| one.change.clone()),
            None => (!found.is_empty()).then(|| tuned::all(&found)),
        };
        let Some(change) = change else { return };
        let count = change.edits.len();
        self.make(&change);
        // (A problem that the change met is said in place of this.)
        if !self.problem.reveals_child() {
            let written = say_n!(
                "The value of the game is written in {name}.",
                "{n} values of the game are written in {name}.",
                n = count,
                name
            );
            // (A bank that is behind a game can be saved, and a change to it is undone when the bank is shown again.)
            let next = tr("Save the description to keep this in its file (Ctrl+S). \
                 To undo this, stop watching the game first.");
            self.tell(&format!("{written} {next}"));
        }
        self.show_differences(Some(&game));
    }

    /// Does to the watched game what one of the controls of the game was used for.
    /// The studio does nothing if it is the game that moved the control, to show where things are.
    /// `change` receives the game as it last said, to find in it the thing that the control belongs to.
    fn tune(&self, change: impl FnOnce(&mut Watch, &Game)) {
        if self.game_setting.get() {
            return;
        }
        let rows = self.game_rows.borrow();
        let mut watch = self.watch.borrow_mut();
        if let (Some(game), Some(watch)) = (rows.shown.as_ref(), watch.as_mut()) {
            change(watch, game);
            self.game_touched.set(Some(Instant::now()));
        }
    }

    /// The parameters of the game.
    /// Each parameter is shown with its value or, if the game can be `tuned`, with the control that gives it another value.
    /// The result holds the widgets that show the value of each parameter, or the controls that change it: one kind or the other kind.
    fn lay_game_parameters(
        self: &Rc<Self>,
        game: &Game,
        tuned: bool,
    ) -> (Vec<gtk::Label>, Vec<gtk::SpinButton>) {
        let names = game
            .parameters
            .iter()
            .map(|parameter| parameter.name.as_str());
        let none = tr("The game has no parameters.");
        if !tuned || game.parameters.is_empty() {
            let shown = lay_named(&self.game_parameters, names, 10, none);
            return (shown, Vec::new());
        }
        clear(&self.game_parameters);
        let grid = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(6)
            .build();
        let mut set = Vec::new();
        for (at, name) in names.enumerate() {
            let label = gtk::Label::builder()
                .label(name)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            // The value can be anywhere that a game wants.
            // The game knows the range, and the game does not say how far the range goes.
            let value = gtk::SpinButton::with_range(-1e9, 1e9, 0.01);
            value.set_digits(3);
            value.set_width_chars(9);
            value.set_tooltip_text(Some(tr("The value of the parameter. \
                 A change here changes the value in the running game, until the game sets the \
                 value itself.")));
            value.update_property(&[gtk::accessible::Property::Label(&say!(
                "The value of {name} in the game",
                name
            ))]);
            let weak = Rc::downgrade(self);
            value.connect_value_changed(move |value| {
                if let Some(studio) = weak.upgrade() {
                    studio.tune(|watch, game| {
                        if let Some(parameter) = game.parameters.get(at) {
                            watch.set_parameter(parameter.id, value.value() as f32);
                        }
                    });
                }
            });
            grid.attach(&label, 0, at as i32, 1, 1);
            grid.attach(&value, 1, at as i32, 1, 1);
            set.push(value);
        }
        self.game_parameters.append(&grid);
        (Vec::new(), set)
    }

    /// The buses of the game, shown as a tree.
    /// Each bus is shown with its gain, its voices, its meter and the loudest level that it reached.
    /// Under each bus are its effects, each with its cost.
    /// If the game can be `tuned`, the gain, the effects and their settings are shown as controls that change the game, and each bus has the buttons that make it wait, mute it and make it heard alone.
    fn lay_game_buses(self: &Rc<Self>, game: &Game, tuned: bool) -> Vec<GameBus> {
        clear(&self.game_buses);
        let grid = gtk::Grid::builder()
            .column_spacing(12)
            .row_spacing(6)
            .build();
        for (column, head) in [
            tr("bus"),
            tr("gain"),
            tr("voices"),
            tr("heard"),
            tr("level"),
            tr("loudest"),
        ]
        .into_iter()
        .enumerate()
        {
            let head = aside(head);
            head.set_xalign(if column == 0 || column == 4 { 0.0 } else { 1.0 });
            grid.attach(&head, column as i32, 0, 1, 1);
        }
        let mut widgets = Vec::new();
        let mut line = 1;
        for (at, bus) in game.buses.iter().enumerate() {
            let indent = 18 * bus.depth.min(12) as i32;
            let name = gtk::Label::builder()
                .label(&bus.name)
                .xalign(0.0)
                .margin_start(indent)
                .ellipsize(pango::EllipsizeMode::End)
                // The controls of the line leave room for a name of a usual length.
                .width_chars(bus.name.chars().count().min(16) as i32)
                .max_width_chars(28)
                .build();
            let meters = Rc::new(RefCell::new([Meter::new(); 2]));
            let level = gtk::DrawingArea::builder()
                .content_width(100)
                .content_height(14)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .build();
            level.update_property(&[gtk::accessible::Property::Label(&say!(
                "Level of {bus}",
                bus = bus.name
            ))]);
            level.set_draw_func({
                let meters = meters.clone();
                move |area, cr, width, height| {
                    draw_meters(area, cr, width, height, &meters.borrow())
                }
            });
            let (gain, voices, heard, peak) = (figure(5), figure(4), figure(4), figure(9));
            // If the game can be tuned, the gain of the bus is set here, and not only shown.
            let gain_set = tuned.then(|| {
                let most = f64::from(arioso::MAX_TUNED_GAIN);
                let set = gtk::SpinButton::with_range(0.0, most, 0.01);
                set.set_digits(2);
                set.set_width_chars(5);
                set.set_valign(gtk::Align::Center);
                set.set_tooltip_text(Some(tr(
                    "The gain of the bus. A change here changes the gain in the running game.",
                )));
                set.update_property(&[gtk::accessible::Property::Label(&say!(
                    "Gain of {bus} in the game",
                    bus = bus.name
                ))]);
                let weak = Rc::downgrade(self);
                set.connect_value_changed(move |set| {
                    if let Some(studio) = weak.upgrade() {
                        studio.tune(|watch, game| {
                            if let Some(bus) = game.buses.get(at) {
                                watch.set_bus_gain(bus.id, set.value() as f32);
                            }
                        });
                    }
                });
                set
            });
            grid.attach(&name, 0, line, 1, 1);
            match &gain_set {
                Some(set) => grid.attach(set, 1, line, 1, 1),
                None => grid.attach(&gain, 1, line, 1, 1),
            }
            grid.attach(&voices, 2, line, 1, 1);
            grid.attach(&heard, 3, line, 1, 1);
            grid.attach(&level, 4, line, 1, 1);
            grid.attach(&peak, 5, line, 1, 1);
            // If the game can be tuned, the bus is told to wait here.
            let pause = tuned.then(|| {
                let says = (
                    say!("Make {bus} wait in the running game", bus = bus.name),
                    say!("{bus} waits in the game", bus = bus.name),
                );
                let icon = "media-playback-pause-symbolic";
                self.line_toggle(icon, says, bus.paused, move |studio, paused| {
                    studio.tune(|watch, game| {
                        if let Some(bus) = game.buses.get(at) {
                            watch.set_bus_paused(bus.id, paused);
                        }
                    });
                })
            });
            if let Some(pause) = &pause {
                grid.attach(pause, 6, line, 1, 1);
            }
            // And here it is muted, or heard alone.
            let mark =
                |letter: &str, says: (String, String), set: fn(&mut Watch, arioso::BusId, bool)| {
                    self.line_toggle(letter, says, false, move |studio, on| {
                        studio.tune(|watch, game| {
                            if let Some(bus) = game.buses.get(at) {
                                set(watch, bus.id, on);
                            }
                        });
                    })
                };
            let mute = tuned.then(|| {
                let says = (
                    say!("Mute {bus} in the running game", bus = bus.name),
                    say!("{bus} is muted in the game", bus = bus.name),
                );
                mark("M", says, Watch::set_bus_muted)
            });
            if let Some(mute) = &mute {
                grid.attach(mute, 7, line, 1, 1);
            }
            let solo = (tuned && bus.depth > 0).then(|| {
                let says = (
                    say!("Hear only {bus} in the running game", bus = bus.name),
                    say!("{bus} is heard alone in the game", bus = bus.name),
                );
                mark("S", says, Watch::set_bus_solo)
            });
            if let Some(solo) = &solo {
                grid.attach(solo, 8, line, 1, 1);
            }
            line += 1;
            let mut effects = Vec::new();
            let mut effects_on = Vec::new();
            let mut effects_set = Vec::new();
            for (place, effect) in bus.effects.iter().enumerate() {
                let label = aside(&effect.name);
                label.set_margin_start(indent + 18);
                let cost = figure(13);
                cost.add_css_class("dim-label");
                cost.add_css_class("caption");
                cost.set_tooltip_text(Some(tr("The part of the time that this effect uses")));
                grid.attach(&label, 0, line, 3, 1);
                grid.attach(&cost, 4, line, 2, 1);
                effects.push(cost);
                if tuned {
                    let on = gtk::CheckButton::builder()
                        .halign(gtk::Align::End)
                        .tooltip_text(tr("Tells whether the effect is on. \
                             A change here turns the effect on or off in the running game."))
                        .build();
                    on.update_property(&[gtk::accessible::Property::Label(&say!(
                        "The {effect} of {bus} is on in the game",
                        effect = effect.name,
                        bus = bus.name
                    ))]);
                    let weak = Rc::downgrade(self);
                    on.connect_toggled(move |on| {
                        if let Some(studio) = weak.upgrade() {
                            studio.tune(|watch, game| {
                                let effect =
                                    game.buses.get(at).and_then(|bus| bus.effects.get(place));
                                if let Some(effect) = effect {
                                    watch.set_effect_enabled(effect.id, on.is_active());
                                }
                            });
                        }
                    });
                    grid.attach(&on, 3, line, 1, 1);
                    effects_on.push(on);
                }
                line += 1;
                // The values that the effect is set to, when the game says them.
                // Each setting is shown under the effect, and can be set from here.
                let mut set = Vec::new();
                for (which, &(setting, _)) in effect.settings.iter().enumerate() {
                    let (named, step, digits) = watch::setting_shown(setting);
                    let (low, high) = setting.range();
                    let label = aside(named);
                    label.set_margin_start(indent + 36);
                    let value = gtk::SpinButton::with_range(f64::from(low), f64::from(high), step);
                    value.set_digits(digits);
                    value.set_width_chars(8);
                    value.set_halign(gtk::Align::End);
                    value.set_tooltip_text(Some(tr("The value of the setting. \
                         A change here changes the setting in the running game.")));
                    value.update_property(&[gtk::accessible::Property::Label(&say!(
                        "The {named} of the {effect} of {bus} in the game",
                        named,
                        effect = effect.name,
                        bus = bus.name
                    ))]);
                    let weak = Rc::downgrade(self);
                    value.connect_value_changed(move |value| {
                        if let Some(studio) = weak.upgrade() {
                            studio.tune(|watch, game| {
                                let effect =
                                    game.buses.get(at).and_then(|bus| bus.effects.get(place));
                                let setting = effect.and_then(|effect| effect.settings.get(which));
                                if let (Some(effect), Some(&(setting, _))) = (effect, setting) {
                                    let to = value.value() as f32;
                                    watch.set_effect_setting(effect.id, setting, to);
                                }
                            });
                        }
                    });
                    grid.attach(&label, 0, line, 3, 1);
                    grid.attach(&value, 4, line, 2, 1);
                    set.push(value);
                    line += 1;
                }
                effects_set.push(set);
            }
            widgets.push(GameBus {
                name,
                pause,
                mute,
                solo,
                meters,
                level,
                gain,
                gain_set,
                voices,
                heard,
                peak,
                effects,
                effects_on,
                effects_set,
            });
        }
        self.game_buses.append(&grid);
        widgets
    }

    /// Draws the window, as it is now, into a PNG file.
    fn draw_into(&self, file: &Path) -> Result<(), String> {
        let (width, height) = (self.window.width(), self.window.height());
        let paintable = gtk::WidgetPaintable::new(Some(&self.window));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
        let node = snapshot
            .to_node()
            .ok_or(tr("the window has nothing to draw"))?;
        let renderer = self
            .window
            .renderer()
            .ok_or(tr("the window is not shown"))?;
        let texture = renderer.render_texture(&node, None);
        texture.save_to_png(file).map_err(|error| error.to_string())
    }
}

/// Makes the text of `label` faint, or not.
fn make_faint(label: &gtk::Label, faint: bool) {
    if faint {
        label.add_css_class("dim-label");
    } else {
        label.remove_css_class("dim-label");
    }
}

/// Puts in `holder` one line for each name of `names`, in place of what `holder` held before.
/// Each line has a number beside the name, in a label that is the given number of characters wide.
/// If there are no names, `holder` shows `none`.
/// Returns the labels of the numbers, so that the caller can write in them.
fn lay_named<'a>(
    holder: &gtk::Box,
    names: impl Iterator<Item = &'a str>,
    width_chars: i32,
    none: &str,
) -> Vec<gtk::Label> {
    clear(holder);
    let grid = gtk::Grid::builder()
        .column_spacing(12)
        .row_spacing(6)
        .build();
    let mut figures = Vec::new();
    for (line, name) in names.enumerate() {
        let name = gtk::Label::builder()
            .label(name)
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        let written = figure(width_chars);
        grid.attach(&name, 0, line as i32, 1, 1);
        grid.attach(&written, 1, line as i32, 1, 1);
        figures.push(written);
    }
    if figures.is_empty() {
        holder.append(&aside(none));
    } else {
        holder.append(&grid);
    }
    figures
}

/// Draws the two channels of the meter of a bus, one above the other.
/// For each channel, the drawing has the level that the channel shows, in the colours of the zones that the level reaches.
/// The drawing also has a mark at the loudest recent level, and a line at full scale.
fn draw_meters(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    width: i32,
    height: i32,
    meters: &[Meter; 2],
) {
    let ink = area.color();
    let ink = (
        f64::from(ink.red()),
        f64::from(ink.green()),
        f64::from(ink.blue()),
    );
    let (width, height) = (f64::from(width), f64::from(height));
    let gap = 2.0;
    let bar = ((height - gap) / 2.0).floor().max(1.0);
    for (channel, meter) in meters.iter().enumerate() {
        let top = channel as f64 * (bar + gap);
        cr.set_source_rgba(ink.0, ink.1, ink.2, 0.12);
        cr.rectangle(0.0, top, width, bar);
        let _ = cr.fill();
        for (from, to, zone) in levels::lit(meter.shown()) {
            let (red, green, blue) = zone_colour(zone);
            cr.set_source_rgb(red, green, blue);
            let (from, to) = (f64::from(from) * width, f64::from(to) * width);
            cr.rectangle(from, top, to - from, bar);
            let _ = cr.fill();
        }
        if meter.held() > levels::FLOOR_DB {
            let zone = if meter.over() {
                Zone::Hot
            } else {
                levels::zone(meter.held())
            };
            let (red, green, blue) = zone_colour(zone);
            cr.set_source_rgb(red, green, blue);
            let at = (f64::from(levels::place(meter.held())) * width - 1.0).clamp(0.0, width - 2.0);
            cr.rectangle(at, top, 2.0, bar);
            let _ = cr.fill();
        }
    }
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.45);
    cr.rectangle(
        (f64::from(levels::place(0.0)) * width).round(),
        0.0,
        1.0,
        2.0 * bar + gap,
    );
    let _ = cr.fill();
}

/// Draws the load of the engine over the last period of time.
/// The drawing is a curve, with the filled area under the curve.
fn draw_load(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    width: i32,
    height: i32,
    loads: &LoadHistory,
) {
    let ink = area.color();
    let ink = (
        f64::from(ink.red()),
        f64::from(ink.green()),
        f64::from(ink.blue()),
    );
    let (width, height) = (f64::from(width), f64::from(height));
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.25);
    cr.rectangle(0.0, height - 1.0, width, 1.0);
    let _ = cr.fill();

    // Leave room of one line width above the highest point of the curve.
    let curve = loads.curve(width, height - 2.0);
    let (Some(first), Some(last)) = (curve.first(), curve.last()) else {
        return;
    };
    cr.move_to(first.0, height);
    for (x, y) in &curve {
        cr.line_to(*x, *y + 1.0);
    }
    cr.line_to(last.0, height);
    cr.close_path();
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.18);
    let _ = cr.fill();
    cr.move_to(first.0, first.1 + 1.0);
    for (x, y) in &curve {
        cr.line_to(*x, *y + 1.0);
    }
    cr.set_line_width(1.5);
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.8);
    let _ = cr.stroke();
}

/// Draws the part of the time of a game that mixing took, over the time for which the studio keeps what the game said.
/// The drawing is a curve, with the filled area under the curve.
/// Above the curve, a fainter line shows the most time that mixing took for one buffer.
/// The drawing has a gap where the game said nothing.
/// The drawing has a mark at the moment that the user looks at.
fn draw_history(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    width: i32,
    height: i32,
    shown: &HistoryShown,
) {
    let ink = area.color();
    let ink = (
        f64::from(ink.red()),
        f64::from(ink.green()),
        f64::from(ink.blue()),
    );
    let (width, height) = (f64::from(width), f64::from(height));
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.25);
    cr.rectangle(0.0, height - 1.0, width, 1.0);
    let _ = cr.fill();
    let Some((first, last)) = shown.span() else {
        return;
    };
    let across = |at: f64| {
        if last > first {
            (at - first) / (last - first) * width
        } else {
            width
        }
    };
    // The top of the drawing is as high as the worst value, and at least as high as 2 % of the time.
    let top = shown
        .said
        .iter()
        .map(|&(_, load, worst)| load.max(worst))
        .filter(|load| load.is_finite())
        .fold(LoadHistory::LEAST_TOP, f32::max);
    let up = |load: f32| {
        let part = if load.is_finite() {
            f64::from(load / top)
        } else {
            0.0
        };
        (height - 2.0) * (1.0 - part.clamp(0.0, 1.0)) + 1.0
    };
    // The things that the game said one after another are grouped in runs.
    // A run ends where the game said nothing for more than one second.
    let mut runs: Vec<&[(f64, f32, f32)]> = Vec::new();
    let mut from = 0;
    for at in 1..=shown.said.len() {
        if at == shown.said.len() || shown.said[at].0 - shown.said[at - 1].0 > 1.0 {
            runs.push(&shown.said[from..at]);
            from = at;
        }
    }
    for run in runs {
        let (Some(start), Some(end)) = (run.first(), run.last()) else {
            continue;
        };
        cr.move_to(across(start.0), height);
        for &(at, load, _) in run {
            cr.line_to(across(at), up(load));
        }
        cr.line_to(across(end.0), height);
        cr.close_path();
        cr.set_source_rgba(ink.0, ink.1, ink.2, 0.18);
        let _ = cr.fill();
        for (worst, alpha) in [(false, 0.8), (true, 0.35)] {
            for (place, &(at, load, most)) in run.iter().enumerate() {
                let y = up(if worst { most } else { load });
                if place == 0 {
                    cr.move_to(across(at), y);
                } else {
                    cr.line_to(across(at), y);
                }
            }
            cr.set_line_width(if worst { 1.0 } else { 1.5 });
            cr.set_source_rgba(ink.0, ink.1, ink.2, alpha);
            let _ = cr.stroke();
        }
    }
    if let Some(moment) = shown.moment {
        let (red, green, blue) = LIT_DRAWN;
        cr.set_source_rgb(red, green, blue);
        let x = across(moment).clamp(1.0, width - 1.0);
        cr.rectangle(x - 1.0, 0.0, 2.0, height);
        let _ = cr.fill();
    }
}

/// Draws the shape of a sound: how far the sound goes up and down, from its start at the left to its end at the right.
/// The whole height is the full scale.
/// A line marks the place that each voice has reached: the line of the voice that was started last is the strongest.
/// A line with holes is for a voice that may be playing another sound of its event.
/// `part` is the part of the sound that an event repeats, in seconds: it is lit, with a line at each of its ends.
fn draw_shape(
    area: &gtk::DrawingArea,
    cr: &cairo::Context,
    width: i32,
    height: i32,
    shown: &ShapeShown,
    part: Option<(f64, f64)>,
) {
    let ink = area.color();
    let ink = (
        f64::from(ink.red()),
        f64::from(ink.green()),
        f64::from(ink.blue()),
    );
    let (wide, tall) = (f64::from(width), f64::from(height));
    cr.rectangle(0.0, 0.0, wide, tall);
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.06);
    let _ = cr.fill();
    // The line of silence.
    let middle = (tall / 2.0).floor() + 0.5;
    cr.set_line_width(1.0);
    cr.move_to(0.0, middle);
    cr.line_to(wide, middle);
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.2);
    let _ = cr.stroke();
    let shaped = shown.shaped.borrow();
    let Some(Shaped::Ready(shape)) = shaped.as_ref() else {
        return;
    };
    // One line for each pixel of the width, from the lowest value to the highest value of the sound there.
    // A line is at least one pixel tall, so that a quiet part is still seen.
    let half = tall / 2.0;
    cr.new_path();
    for (column, (low, high)) in shape.columns(width.max(0) as usize).into_iter().enumerate() {
        let x = column as f64 + 0.5;
        let top = half - f64::from(high.clamp(-1.0, 1.0)) * half;
        let bottom = half - f64::from(low.clamp(-1.0, 1.0)) * half;
        cr.move_to(x, top.min(bottom - 1.0).max(0.0));
        cr.line_to(x, bottom.max(top + 1.0).min(tall));
    }
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.75);
    let _ = cr.stroke();
    let seconds = shape.seconds();
    if let Some((start, end)) = part.filter(|_| seconds > 0.0) {
        let (from, to) = (start / seconds * wide, end / seconds * wide);
        cr.rectangle(from, 0.0, to - from, tall);
        cr.set_source_rgba(LIT_DRAWN.0, LIT_DRAWN.1, LIT_DRAWN.2, 0.2);
        let _ = cr.fill();
        cr.new_path();
        for x in [from + 1.0, to - 1.0] {
            cr.move_to(x, 0.0);
            cr.line_to(x, tall);
        }
        cr.set_line_width(2.0);
        cr.set_source_rgb(LIT_DRAWN.0, LIT_DRAWN.1, LIT_DRAWN.2);
        let _ = cr.stroke();
    }
    // Where each voice is now.
    // This colour is not the colour of the part that repeats, so that the lines are not taken for its ends.
    let heads = shown.at.borrow();
    let (red, green, blue) = zone_colour(Zone::Loud);
    for (index, at) in heads.iter().enumerate().filter(|_| seconds > 0.0) {
        let x = ((at / seconds).min(1.0) * wide).round() + 0.5;
        cr.new_path();
        cr.move_to(x, 0.0);
        cr.line_to(x, tall);
        cr.set_line_width(2.0);
        let clear = if index + 1 == heads.len() { 1.0 } else { 0.5 };
        cr.set_source_rgba(red, green, blue, clear);
        let _ = cr.stroke();
    }
}

/// Draws the plan that the source is on, seen from above.
/// The drawing has rings at round distances, the listener in the middle facing the top, and the source at its place.
/// Shows on the button of the event `name` the source that the event is played from, counted from zero.
/// `several` says whether there is more than one source: the button then says the number of the source.
fn show_place(
    name: &str,
    button: &gtk::ToggleButton,
    number: &gtk::Label,
    from: Option<usize>,
    several: bool,
) {
    button.set_active(from.is_some());
    if from.is_some() {
        button.remove_css_class("dim-label");
    } else {
        button.add_css_class("dim-label");
    }
    let written = from.map(|source| (source + 1).to_string());
    number.set_label(written.as_deref().unwrap_or(""));
    number.set_visible(several && from.is_some());
    let says = match from {
        Some(source) if several => {
            say!(
                "{name} plays from the place of source {number}",
                name,
                number = source + 1
            )
        }
        Some(_) => say!("{name} plays from the place of the source", name),
        None => say!("{name} plays from no place", name),
    };
    button.update_property(&[gtk::accessible::Property::Label(&says)]);
}

fn draw_plan(area: &gtk::DrawingArea, cr: &cairo::Context, width: i32, height: i32, space: &Space) {
    use std::f64::consts::TAU;
    let (reach, listener, facing) = (space.shown, space.listener, space.facing);
    let place = space.source();
    let ink = area.color();
    let ink = (
        f64::from(ink.red()),
        f64::from(ink.green()),
        f64::from(ink.blue()),
    );
    let plan = Plan::in_box(reach, f64::from(width), f64::from(height));
    let (x, y) = plan.centre;

    // The ground, as far as a sound can be heard.
    cr.arc(x, y, plan.radius, 0.0, TAU);
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.06);
    let _ = cr.fill();
    cr.set_line_width(1.0);
    cr.set_font_size(10.0);
    // The rings say the distance from the listener, so they are around the listener, wherever it is.
    // Only the part of them that is on the ground is drawn.
    let _ = cr.save();
    cr.arc(x, y, plan.radius, 0.0, TAU);
    cr.clip();
    let (from_x, from_y) = plan.point(listener);
    for at in plan::rings_around(reach, listener.distance()) {
        let ring = f64::from(at / reach) * plan.radius;
        // (Start a new drawing path, because writing text leaves the pen where the text ends.)
        cr.new_path();
        cr.arc(from_x, from_y, ring, 0.0, TAU);
        cr.set_source_rgba(ink.0, ink.1, ink.2, 0.18);
        let _ = cr.stroke();
        // The distance of the ring, written just inside the ring, above the listener.
        cr.move_to(from_x + 4.0, from_y - ring + 11.0);
        cr.set_source_rgba(ink.0, ink.1, ink.2, 0.55);
        let _ = cr.show_text(&plan::written(at));
    }
    let _ = cr.restore();
    cr.new_path();
    cr.arc(x, y, plan.radius, 0.0, TAU);
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.45);
    let _ = cr.stroke();

    // The line along which each source passes the listener, if it passes.
    // The line of the chosen source is the clearest.
    for (source, (_, pass)) in space.sources.iter().enumerate() {
        let Some((from, to)) = pass else { continue };
        let (from, to) = (plan.point(*from), plan.point(*to));
        cr.move_to(from.0, from.1);
        cr.line_to(to.0, to.1);
        cr.set_dash(&[4.0, 4.0], 0.0);
        let clear = if source == space.chosen { 0.8 } else { 0.35 };
        cr.set_source_rgba(LIT_DRAWN.0, LIT_DRAWN.1, LIT_DRAWN.2, clear);
        let _ = cr.stroke();
        cr.set_dash(&[], 0.0);
    }

    // The line from the listener to the chosen source.
    // A source or a listener that is further than what the plan shows is drawn at the edge, in its direction.
    let (at_x, at_y) = plan.point(place.within(reach));
    let listener_off = listener.distance() > reach;
    let (x, y) = plan.point(listener.within(reach));
    cr.move_to(x, y);
    cr.line_to(at_x, at_y);
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.3);
    let _ = cr.stroke();

    // The listener: an arrow head that points in the direction that the listener faces.
    let _ = cr.save();
    cr.translate(x, y);
    cr.rotate(f64::from(facing).to_radians());
    cr.move_to(0.0, -8.0);
    cr.line_to(6.0, 6.0);
    cr.line_to(0.0, 3.0);
    cr.line_to(-6.0, 6.0);
    cr.close_path();
    let _ = cr.restore();
    cr.set_source_rgba(ink.0, ink.1, ink.2, 0.85);
    if listener_off {
        // Such a listener is an empty arrow head, to say that the listener is not at this place.
        cr.set_line_width(1.5);
        let _ = cr.stroke();
    } else {
        let _ = cr.fill();
    }

    // The sources: the chosen source is drawn last, on top of the others, and it alone has a white line around it.
    let several = space.sources.len() > 1;
    let others = (0..space.sources.len()).filter(|source| *source != space.chosen);
    for source in others.chain([space.chosen]) {
        let place = space.sources[source].0;
        let chosen = source == space.chosen;
        let (at_x, at_y) = plan.point(place.within(reach));
        cr.new_path();
        cr.arc(at_x, at_y, if chosen { 6.0 } else { 5.0 }, 0.0, TAU);
        let clear = if chosen { 1.0 } else { 0.55 };
        cr.set_source_rgba(LIT_DRAWN.0, LIT_DRAWN.1, LIT_DRAWN.2, clear);
        if place.distance() > reach {
            // Such a source is an empty ring, to say that the source is not at this place.
            cr.set_line_width(2.0);
            let _ = cr.stroke();
        } else if chosen {
            let _ = cr.fill_preserve();
            cr.set_line_width(1.5);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
            let _ = cr.stroke();
        } else {
            let _ = cr.fill();
        }
        // When there are several sources, each source has its number beside it.
        if several {
            cr.move_to(at_x + 8.0, at_y - 5.0);
            cr.set_source_rgba(ink.0, ink.1, ink.2, if chosen { 0.95 } else { 0.6 });
            let _ = cr.show_text(&(source + 1).to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arioso::{AudioEngine, BusId, Clip, Delay, VoicePosition, encode_wav};
    use std::sync::Arc;

    #[test]
    fn the_studio_is_lit_in_magenta_whether_dark_or_light() {
        let (dark, light) = (style(false), style(true));
        for sheet in [&dark, &light] {
            // What is chosen, checked or turned on is in the colour that it is lit in.
            // And the sheet has nothing left to fill in or to close.
            assert_eq!(LIT, (0xc5, 0x31, 0xc5));
            assert!(sheet.matches("#c531c5").count() >= 6, "{sheet}");
            assert!(sheet.contains("rgba(197, 49, 197, 0.7)"), "{sheet}");
            for of in [
                "button.suggested-action",
                "check:checked",
                "switch:checked",
                "highlight",
            ] {
                assert!(sheet.contains(of), "{of}");
            }
            assert!(!sheet.contains("{{") && !sheet.contains("}}"), "{sheet}");
            assert_eq!(sheet.matches('{').count(), sheet.matches('}').count());
            // The sheet has none of the blue colour that the theme has for this.
            for blue in ["#3584e4", "#15539e", "21, 83, 158"] {
                assert!(!sheet.contains(blue), "{blue}");
            }
        }
        // The two sheets differ by the colour of what is written in the lit colour on the background of the window.
        // This colour is lighter on a dark background.
        assert!(dark.contains("#f58cf5") && !dark.contains("#a31fa3"));
        assert!(light.contains("#a31fa3") && !light.contains("#f58cf5"));
        assert_eq!(dark.replace("#f58cf5", "#a31fa3"), light);
        // White text can be read on this colour.
        // White is four and a half times lighter than this colour, when lightness is counted in the way that is used for reading.
        let part = |part: u8| {
            let part = f64::from(part) / 255.0;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        };
        let lightness = 0.2126 * part(LIT.0) + 0.7152 * part(LIT.1) + 0.0722 * part(LIT.2);
        assert!(1.05 / (lightness + 0.05) >= 4.5, "{lightness}");
    }

    const BANK: &str = r#"Bank(
    sounds: [Sound(name: "tone", file: "tone.wav")],
    buses: [Bus(name: "world"), Bus(name: "room")],
    events: [
        // The one that is changed.
        Event(
            name: "near",
            sounds: ["tone"],
            bus: "world",
            attenuation: Attenuation(min_distance: 2.0, max_distance: 40.0),
        ),
    ],
)
"#;

    /// The line, in the form that is shown, that holds the entry with the given label.
    fn line(studio: &Studio, label: &str) -> usize {
        let editing = studio.editing.borrow();
        let (_, form) = editing.as_ref().expect("a form is shown");
        form.entries
            .iter()
            .position(|entry| entry.label == label)
            .unwrap_or_else(|| panic!("the form asks for no {label}"))
    }

    /// The widget in the given column, on the line with the given label, in the form that is shown.
    /// The columns hold the widget that names the entry, the widget that changes the entry, and the widget that removes the entry.
    fn widget_at(studio: &Studio, column: i32, label: &str) -> gtk::Widget {
        let grid = studio
            .inspector_form
            .first_child()
            .expect("a form is laid out");
        let grid = grid.downcast::<gtk::Grid>().expect("as a grid");
        grid.child_at(column, line(studio, label) as i32)
            .unwrap_or_else(|| panic!("nothing in column {column} for {label}"))
    }

    /// The widget that changes the entry with the given label.
    fn changer(studio: &Studio, label: &str) -> gtk::Widget {
        widget_at(studio, 1, label)
    }

    /// All the widgets that are inside `widget`, at any depth.
    fn within(widget: &gtk::Widget, found: &mut Vec<gtk::Widget>) {
        let mut next = widget.first_child();
        while let Some(child) = next {
            found.push(child.clone());
            within(&child, found);
            next = child.next_sibling();
        }
    }

    /// Presses the button in `root` that says the given text.
    /// The button is found by the text that is written on it, or by the text that the button gives about itself when it is asked.
    fn press(root: &impl IsA<gtk::Widget>, says: &str) {
        let mut all = Vec::new();
        within(root.upcast_ref(), &mut all);
        let button = all
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Button>().ok())
            .find(|button| {
                button.label().as_deref() == Some(says)
                    || button.tooltip_text().as_deref() == Some(says)
            })
            .unwrap_or_else(|| panic!("no button says {says}"));
        button.emit_clicked();
    }

    /// The drawing of the first curve of the form that is shown, with the things that listen to the mouse and to the keys on this drawing.
    struct OnCurve {
        shown: Rc<CurveShown>,
        drag: gtk::GestureDrag,
        /// The first listens to the main button of the mouse, and the second listens to the other button.
        clicks: [gtk::GestureClick; 2],
        keys: gtk::EventControllerKey,
    }

    impl OnCurve {
        fn of(studio: &Studio) -> Self {
            let shown = studio.curves.borrow()[0].clone();
            let listening = shown.area.observe_controllers();
            let all: Vec<glib::Object> = (0..listening.n_items())
                .filter_map(|at| listening.item(at))
                .collect();
            let of = |kind: &dyn Fn(&glib::Object) -> bool| -> Vec<glib::Object> {
                all.iter().filter(|one| kind(one)).cloned().collect()
            };
            let drag = of(&|one| one.is::<gtk::GestureDrag>()).remove(0);
            let clicks = of(&|one| one.is::<gtk::GestureClick>());
            let keys = of(&|one| one.is::<gtk::EventControllerKey>()).remove(0);
            // The drawing does not always give these in the order in which they were added, so each is found by its button.
            let click = |button: u32| {
                let clicks = clicks.iter().cloned();
                let mut clicks = clicks.filter_map(|one| one.downcast::<gtk::GestureClick>().ok());
                let found = clicks.find(|one| one.button() == button);
                found.unwrap_or_else(|| panic!("nothing listens to button {button}"))
            };
            OnCurve {
                shown,
                drag: drag.downcast().unwrap(),
                clicks: [click(gdk::BUTTON_PRIMARY), click(gdk::BUTTON_SECONDARY)],
                keys: keys.downcast().unwrap(),
            }
        }

        /// The place on the drawing of a point with that input and that output.
        fn place(&self, studio: &Studio, point: (f32, f32)) -> (f64, f64) {
            let (_, frame) = studio.curve_now(&self.shown).unwrap();
            let area = &self.shown.area;
            // The place where the window is shown can stop asking for new pictures, for example after some minutes with nothing to show.
            // The window then lays out nothing, and the drawing has no size.
            // In this case the test gives the drawing a size.
            if area.width() == 0 || area.height() == 0 {
                let _ = area.measure(gtk::Orientation::Horizontal, -1);
                area.allocate(320, 170, -1, None);
            }
            assert!(area.width() > 100 && area.height() > 100);
            frame.place(point, f64::from(area.width()), f64::from(area.height()))
        }

        /// Drags from one point to another point, in the same way as the mouse does.
        fn drag(&self, studio: &Studio, from: (f32, f32), to: (f32, f32)) {
            let (from, to) = (self.place(studio, from), self.place(studio, to));
            // The mouse does not press exactly on the middle of the point, and the point keeps this distance from the mouse.
            let (from, to) = ((from.0 + 4.0, from.1 - 3.0), (to.0 + 4.0, to.1 - 3.0));
            self.drag
                .emit_by_name::<()>("drag-begin", &[&from.0, &from.1]);
            // The mouse comes to the place in two moves.
            for part in [0.5, 1.0] {
                let by = ((to.0 - from.0) * part, (to.1 - from.1) * part);
                self.drag.emit_by_name::<()>("drag-update", &[&by.0, &by.1]);
            }
            let by = (to.0 - from.0, to.1 - from.1);
            self.drag.emit_by_name::<()>("drag-end", &[&by.0, &by.1]);
        }

        /// Presses a button of the mouse at a point, the given number of times.
        fn press(&self, studio: &Studio, button: usize, times: i32, at: (f32, f32)) {
            let at = self.place(studio, at);
            self.clicks[button].emit_by_name::<()>("pressed", &[&times, &at.0, &at.1]);
        }

        /// Presses a key, and returns whether the drawing did something with the key.
        fn key(&self, key: gdk::Key) -> bool {
            use glib::translate::IntoGlib;
            let none = gdk::ModifierType::empty();
            self.keys
                .emit_by_name::<bool>("key-pressed", &[&key.into_glib(), &0u32, &none])
        }
    }

    /// Gives the given name to the item of the form that is shown, in the same way as when a user types the name and presses Enter.
    fn name(studio: &Studio, name: &str) {
        let field = changer(studio, "name").downcast::<gtk::Entry>().unwrap();
        field.set_text(name);
        field.emit_by_name::<()>("activate", &[]);
    }

    /// Tests the window itself, with a bank open in it, used in the same way as a user uses it by hand.
    /// The test changes a value in a form, saves the description, and undoes the change.
    /// The test needs a display to show a window, and a machine that runs tests may not have a display.
    /// See the README for a display that is not a real screen.
    #[test]
    #[ignore = "needs a display"]
    fn what_is_changed_in_a_form_is_changed_in_the_description_and_saved_when_asked() {
        let folder =
            std::env::temp_dir().join(format!("arioso-studio-{}-window", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let tone = encode_wav(&Clip {
            samples: (0..8000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect(),
            sample_rate: 8000,
            channels: 1,
        });
        std::fs::write(folder.join("tone.wav"), tone).unwrap();
        let path = folder.join("bank.ron");
        std::fs::write(&path, BANK).unwrap();

        let options = Options {
            description: Some(path.clone()),
            silent: true,
            edit: Some(Item::Event("near".to_owned())),
            pause: vec!["room".to_owned()],
            mute: vec!["world".to_owned()],
            solo: vec!["room".to_owned(), "master".to_owned()],
            ..Options::default()
        };
        let app = gtk::Application::builder()
            .application_id("org.arioso_audio.Studio.Test")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        let done = Rc::new(Cell::new(false));
        app.connect_activate({
            let done = done.clone();
            move |app| {
                let studio = Studio::new(app, &options);
                studio.start(&options);
                // The window is there before the sounds of the bank are read, and what the options ask for comes after.
                assert!(studio.window.is_visible());
                assert!(studio.reading.borrow().is_some());
                assert!(studio.session.borrow().model().is_none());
                assert!(studio.editing.borrow().is_none());
                while studio.reading.borrow().is_some() {
                    std::thread::sleep(Duration::from_millis(1));
                    studio.tick();
                }
                assert!(studio.editing.borrow().is_some());
                let step = Cell::new(0);
                // The time when the last step ended.
                let stepped = Cell::new(Instant::now());
                let (path, done, app) = (path.clone(), done.clone(), app.clone());
                // The text of the first description at the time when the test left it.
                let text_of_the_first = RefCell::new(String::new());
                // The place of the source at the time when the source was told to stay.
                let stayed = Cell::new(Place::MIDDLE);
                // A game for the studio to watch.
                // The game is an engine that nobody hears, and that is played a little at a time.
                // The test also keeps the address where the game serves what it says of itself.
                let game: Rc<RefCell<Option<AudioEngine>>> = Rc::default();
                let served_at = RefCell::new(String::new());
                glib::timeout_add_local(Duration::from_millis(20), {
                    let (game, done) = (game.clone(), done.clone());
                    move || {
                        if let Some(game) = game.borrow().as_ref() {
                            game.render(&mut [0.0; 2 * 960]);
                        }
                        if done.get() {
                            glib::ControlFlow::Break
                        } else {
                            glib::ControlFlow::Continue
                        }
                    }
                });
                // The test does one step, then waits so that there is time to do what the step asked for.
                glib::timeout_add_local(Duration::from_millis(400), move || {
                    let text = || studio.session.borrow().text().unwrap().to_owned();
                    let on_disk = || std::fs::read_to_string(&path).unwrap();
                    let text_of_the_first = &text_of_the_first;
                    // The things that the form that is shown asks for, line by line.
                    let labels = || -> Vec<String> {
                        let editing = studio.editing.borrow();
                        let (_, form) = editing.as_ref().expect("a form is shown");
                        form.entries
                            .iter()
                            .map(|entry| entry.label.clone())
                            .collect()
                    };
                    // A step can take a long time, because a sound is made ready the first time that it is played.
                    // Such a step still gets its full time before the next step.
                    if stepped.get().elapsed() < Duration::from_millis(300) {
                        return glib::ControlFlow::Continue;
                    }
                    step.set(step.get() + 1);
                    match step.get() {
                        1 => {
                            // The studio is dark, unless something else was asked.
                            // The studio is styled by a sheet that can be read, in dark and in light.
                            let settings = gtk::Settings::default().unwrap();
                            assert!(settings.is_gtk_application_prefer_dark_theme());
                            for light in [false, true] {
                                let wrong = Rc::new(Cell::new(0));
                                let sheet = gtk::CssProvider::new();
                                sheet.connect_parsing_error({
                                    let wrong = wrong.clone();
                                    move |_, _, error| {
                                        eprintln!("the sheet does not read: {error}");
                                        wrong.set(wrong.get() + 1);
                                    }
                                });
                                sheet.load_from_string(&style(light));
                                assert_eq!(wrong.get(), 0);
                            }
                            // The control beside a sound plays the sound as it is, and the studio shows that the sound is playing.
                            assert_eq!(studio.rows.borrow().sounds[0].label(), "");
                            press(
                                &studio.sounds,
                                "Play tone alone: one time, without a place and without an event",
                            );
                            studio.tick();
                            assert_eq!(studio.rows.borrow().sounds[0].label(), "playing");
                            assert_eq!(studio.rows.borrow().events[0].label(), "");
                            press(
                                &studio.sounds,
                                "Play tone alone: one time, without a place and without an event",
                            );
                            studio.tick();
                            assert_eq!(studio.rows.borrow().sounds[0].label(), "playing 2 times");
                            press(&studio.sounds, "Stop the sound tone");
                            // The studio lists what there is to check in the bank: nothing plays into the room.
                            // The pencil of the line opens the room.
                            let to_check = || -> Vec<String> {
                                let shown = studio.problems_shown.borrow();
                                shown.iter().map(|problem| problem.says.clone()).collect()
                            };
                            assert_eq!(to_check(), ["Nothing plays into the bus room."]);
                            assert!(studio.problems_button.is_visible());
                            assert_eq!(studio.problems_count.label(), "1");
                            press(&studio.problems, "Open: Nothing plays into the bus room.");
                            assert_eq!(studio.inspector_title.label(), "Bus room");
                            studio.inspect(Some(Item::Event("near".to_owned())));
                            // The room waits from the start, because the command line asked for this.
                            // The room is then told to continue.
                            {
                                let rows = studio.rows.borrow();
                                let on: Vec<bool> =
                                    rows.buses.iter().map(|bus| bus.pause.is_active()).collect();
                                assert_eq!(on, [false, false, true]);
                                assert_eq!(rows.buses[2].peak.label(), "paused");
                            }
                            assert_eq!(studio.session.borrow().is_bus_paused(2), Some(true));
                            press(&studio.buses, "Make room wait");
                            assert_eq!(studio.session.borrow().is_bus_paused(2), Some(false));
                            // In the same way, the world is muted from the start, and the room is heard alone.
                            // The master cannot be heard alone, and the studio said so.
                            {
                                let rows = studio.rows.borrow();
                                let muted: Vec<bool> =
                                    rows.buses.iter().map(|bus| bus.mute.is_active()).collect();
                                assert_eq!(muted, [false, true, false]);
                                assert!(rows.buses[0].solo.is_none());
                                assert!(!rows.buses[1].solo.as_ref().unwrap().is_active());
                                assert!(rows.buses[2].solo.as_ref().unwrap().is_active());
                            }
                            assert_eq!(
                                studio.problem_text.label(),
                                "The master cannot be heard alone."
                            );
                            studio.problem.set_reveal_child(false);
                            assert_eq!(studio.session.borrow().is_bus_muted(1), Some(true));
                            assert_eq!(studio.session.borrow().is_bus_solo(2), Some(true));
                            assert_eq!(studio.session.borrow().is_bus_solo(0), Some(false));
                            press(&studio.buses, "Mute world");
                            press(&studio.buses, "Hear only room");
                            assert_eq!(studio.session.borrow().is_bus_muted(1), Some(false));
                            assert_eq!(studio.session.borrow().is_bus_solo(2), Some(false));
                            // The master is told to wait: the studio says so, and says that the buses under the master wait with it.
                            press(&studio.buses, "Make master wait");
                            studio.tick();
                            {
                                let rows = studio.rows.borrow();
                                let said: Vec<_> =
                                    rows.buses.iter().map(|bus| bus.peak.label()).collect();
                                assert_eq!(said, ["paused", "waits", "waits"]);
                                assert!(rows.buses[0].pause.is_active());
                                assert!(!rows.buses[1].pause.is_active());
                                assert!(
                                    rows.buses
                                        .iter()
                                        .all(|bus| bus.name.has_css_class("dim-label"))
                                );
                            }
                            // The master continues, and the world is told to wait: only the world waits.
                            press(&studio.buses, "Make master wait");
                            press(&studio.buses, "Make world wait");
                            studio.tick();
                            {
                                let rows = studio.rows.borrow();
                                assert_eq!(rows.buses[1].peak.label(), "paused");
                                assert!(rows.buses[1].name.has_css_class("dim-label"));
                                for other in [0, 2] {
                                    let said = rows.buses[other].peak.label();
                                    assert!(said != "paused" && said != "waits", "{said}");
                                    assert!(!rows.buses[other].name.has_css_class("dim-label"));
                                    assert!(!rows.buses[other].pause.is_active());
                                }
                            }
                            assert_eq!(studio.session.borrow().is_bus_paused(1), Some(true));
                            // The description is open, with the form that was asked for, and there is nothing to save or to undo.
                            assert_eq!(studio.inspector_title.label(), "Event near");
                            assert!(studio.inspector.is_visible());
                            assert_eq!(studio.title.label(), "bank.ron");
                            assert!(!studio.save.is_enabled() && !studio.undo.is_enabled());
                            // The event is played many times at once, so the sound goes over the full scale at the master.
                            // The studio hears this, and adds it to what there is to check.
                            // (The world waits at this moment of the test, so it continues for the time of this check.)
                            studio.session.borrow_mut().set_bus_paused(1, false);
                            for _ in 0..6 {
                                studio.session.borrow().play(0);
                            }
                            for _ in 0..3 {
                                studio.session.borrow_mut().advance(0.25);
                            }
                            studio.tick();
                            assert_eq!(studio.problems_count.label(), "2");
                            assert!(to_check()[1].contains("over the full scale"));
                            studio.session.borrow().stop_all();
                            studio.session.borrow_mut().set_bus_paused(1, true);
                            // The list opens and closes.
                            studio.problems_button.popup();
                            studio.problems_button.popdown();
                            let gain = changer(&studio, "gain");
                            let gain = gain.downcast::<gtk::SpinButton>().unwrap();
                            assert_eq!(gain.value(), 1.0);
                            gain.set_value(0.5);
                            // The change is not made yet.
                            // The change is made a short time later.
                            assert_eq!(text(), BANK);
                        }
                        2 => {
                            // The description is changed in the studio, and not in the file.
                            // The studio shows that the description is changed, and there is something to save or to undo.
                            assert!(text().contains("\n            gain: 0.5,\n"), "{}", text());
                            assert!(text().contains("// The one that is changed."));
                            assert_eq!(studio.rows.borrow().sounds[0].label(), "");
                            assert_eq!(on_disk(), BANK);
                            assert_eq!(studio.title.label(), "\u{2022} bank.ron");
                            assert!(studio.save.is_enabled() && studio.undo.is_enabled());
                            assert!(!studio.redo.is_enabled());
                            // The studio loaded the bank again for this change, and the world still waits.
                            studio.tick();
                            {
                                let rows = studio.rows.borrow();
                                assert!(rows.buses[1].pause.is_active());
                                assert!(!rows.buses[0].pause.is_active());
                                assert_eq!(rows.buses[1].peak.label(), "paused");
                            }
                            // The world continues.
                            press(&studio.buses, "Make world wait");
                            studio.tick();
                            assert_eq!(studio.session.borrow().is_bus_paused(1), Some(false));
                            assert_ne!(studio.rows.borrow().buses[1].peak.label(), "paused");
                            assert!(
                                !studio.rows.borrow().buses[1]
                                    .name
                                    .has_css_class("dim-label")
                            );
                            // The room is muted, and the world is heard alone.
                            // The studio says that the room is muted, and the names of the buses whose sounds are not heard are faint.
                            press(&studio.buses, "Mute room");
                            press(&studio.buses, "Hear only world");
                            studio.tick();
                            {
                                let rows = studio.rows.borrow();
                                assert_eq!(rows.buses[2].peak.label(), "muted");
                                assert_ne!(rows.buses[1].peak.label(), "muted");
                                let faint: Vec<bool> = rows
                                    .buses
                                    .iter()
                                    .map(|bus| bus.name.has_css_class("dim-label"))
                                    .collect();
                                assert_eq!(faint, [true, false, true]);
                            }
                            assert_eq!(studio.session.borrow().is_bus_muted(2), Some(true));
                            assert_eq!(studio.session.borrow().is_bus_solo(1), Some(true));
                            // The form is as it was left, and is still the form of the event.
                            let gain = changer(&studio, "gain");
                            assert_eq!(gain.downcast::<gtk::SpinButton>().unwrap().value(), 0.5);
                            // The event has no size of its own.
                            // So the event is as large as the distance up to which it is at its loudest.
                            let large = changer(&studio, "size of the source");
                            assert_eq!(large.downcast::<gtk::SpinButton>().unwrap().value(), 2.0);
                            // A part is removed.
                            // The entries of this part go with it.
                            assert_eq!(
                                studio.editing.borrow().as_ref().unwrap().1.entries.len(),
                                21
                            );
                            let distance = changer(&studio, "own attenuation by distance");
                            distance
                                .downcast::<gtk::Switch>()
                                .unwrap()
                                .set_active(false);
                        }
                        3 => {
                            assert!(!text().contains("attenuation"), "{}", text());
                            // The studio loaded the bank again for this change: the room is still muted, and the world is still heard alone.
                            studio.tick();
                            {
                                let rows = studio.rows.borrow();
                                assert!(rows.buses[2].mute.is_active());
                                assert!(!rows.buses[1].mute.is_active());
                                assert!(rows.buses[1].solo.as_ref().unwrap().is_active());
                                assert!(!rows.buses[2].solo.as_ref().unwrap().is_active());
                                assert_eq!(rows.buses[2].peak.label(), "muted");
                            }
                            // No bus is heard alone now, and the room is still muted: only the name of the room is faint.
                            press(&studio.buses, "Hear only world");
                            studio.tick();
                            {
                                let rows = studio.rows.borrow();
                                let faint: Vec<bool> = rows
                                    .buses
                                    .iter()
                                    .map(|bus| bus.name.has_css_class("dim-label"))
                                    .collect();
                                assert_eq!(faint, [false, false, true]);
                            }
                            // Then every bus is heard again.
                            press(&studio.buses, "Mute room");
                            studio.tick();
                            {
                                let rows = studio.rows.borrow();
                                assert_ne!(rows.buses[2].peak.label(), "muted");
                                assert!(
                                    rows.buses
                                        .iter()
                                        .all(|bus| !bus.name.has_css_class("dim-label"))
                                );
                            }
                            assert_eq!(studio.session.borrow().is_bus_muted(2), Some(false));
                            assert_eq!(studio.session.borrow().is_bus_solo(1), Some(false));
                            assert_eq!(
                                studio.editing.borrow().as_ref().unwrap().1.entries.len(),
                                16
                            );
                            let distance = changer(&studio, "own attenuation by distance");
                            assert!(!distance.downcast::<gtk::Switch>().unwrap().is_active());
                            // The test changes one choice, and one limit.
                            let into = changer(&studio, "plays into");
                            into.downcast::<gtk::DropDown>().unwrap().set_selected(2);
                            let most = changer(&studio, "maximum at the same time");
                            let limited = most.first_child().unwrap();
                            limited
                                .downcast::<gtk::CheckButton>()
                                .unwrap()
                                .set_active(true);
                        }
                        4 => {
                            assert!(text().contains("bus: \"room\""), "{}", text());
                            assert!(text().contains("limit: 8"), "{}", text());
                            // The description is saved.
                            // The change is in the file, and the studio shows that the description is saved.
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "save",
                                None,
                            );
                            assert_eq!(on_disk(), text());
                            assert_eq!(studio.title.label(), "bank.ron");
                            assert!(!studio.save.is_enabled() && studio.undo.is_enabled());
                        }
                        5 => {
                            // The test undoes two times: first the limit, then the bus.
                            // The form shows that these changes are undone.
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "undo",
                                None,
                            );
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "undo",
                                None,
                            );
                            assert!(!text().contains("limit") && text().contains("bus: \"world\""));
                            assert_eq!(studio.title.label(), "\u{2022} bank.ron");
                            assert!(studio.redo.is_enabled());
                            let into = changer(&studio, "plays into");
                            assert_eq!(into.downcast::<gtk::DropDown>().unwrap().selected(), 1);
                            // A value that is not possible is asked for.
                            // The studio says so, and the form goes back to the value that is in the description.
                            studio.ask(line(&studio, "plays into"), |entry| {
                                Some(Edit::Set(entry.way.clone(), "\"moon\"".to_owned()))
                            });
                        }
                        6 => {
                            assert!(studio.problem.reveals_child());
                            assert!(studio.problem_text.label().contains("moon"));
                            assert!(text().contains("bus: \"world\""));
                            // The form of another item, and then no form.
                            studio.inspect(Some(Item::Bus("room".to_owned())));
                            assert_eq!(studio.inspector_title.label(), "Bus room");
                            studio.inspect(None);
                            assert!(!studio.inspector.is_visible());
                            // The file is written by another program while the description is changed in the studio.
                            // The studio touches neither the file nor the changes, and the studio says what happened.
                            std::fs::write(&path, BANK.replace("2.0", "3.0")).unwrap();
                            studio.look_again();
                            assert!(
                                studio
                                    .problem_text
                                    .label()
                                    .contains("Another program changed")
                            );
                            assert!(text().contains("bus: \"world\"") && !text().contains("3.0"));
                            // After the studio reads the file again, the description is what is in the file.
                            // Other threads read the sounds first, so the description that is open stays for that time, and the studio says what it is doing.
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "reload",
                                None,
                            );
                            assert!(studio.reading.borrow().is_some());
                            assert!(text().contains("bus: \"world\"") && !text().contains("3.0"));
                            let mut said = Vec::new();
                            while studio.reading.borrow().is_some() {
                                std::thread::sleep(Duration::from_millis(2));
                                studio.tick();
                                if studio.reading.borrow().is_some() {
                                    said.push(studio.problem_text.label().to_string());
                                }
                            }
                            assert!(
                                said.iter()
                                    .all(|said| said == "Reading the sounds of bank.ron: 0 of 1."),
                                "{said:?}"
                            );
                            assert_eq!(text(), BANK.replace("2.0", "3.0"));
                            assert_eq!(studio.title.label(), "bank.ron");
                            assert!(!studio.problem.reveals_child());

                            // One more bus, added with the button at the head of the buses.
                            // The bus is there, and its form is open.
                            press(&studio.window, "Add a bus");
                            assert!(text().contains(", Bus(name: \"bus\")],"), "{}", text());
                            assert_eq!(studio.inspector_title.label(), "Bus bus");
                            assert!(studio.inspector.is_visible());
                            assert_eq!(studio.rows.borrow().buses.len(), 4);
                            assert_eq!(studio.title.label(), "\u{2022} bank.ron");
                            // The bus gets another name.
                            // The change is made a short time later.
                            name(&studio, " hall ");
                            assert_eq!(studio.inspector_title.label(), "Bus bus");
                        }
                        7 => {
                            assert!(text().contains(", Bus(name: \"hall\")],"), "{}", text());
                            assert_eq!(studio.inspector_title.label(), "Bus hall");
                            let field = changer(&studio, "name");
                            assert_eq!(field.downcast::<gtk::Entry>().unwrap().text(), "hall");
                            // An effect is added to the bus, chosen among the effects that exist.
                            // The form is then the form of the effect.
                            let effects = widget_at(&studio, 0, "Add an effect");
                            assert!(effects.is::<gtk::MenuButton>());
                            press(&effects, "a reverb");
                        }
                        8 => {
                            assert_eq!(studio.inspector_title.label(), "Reverb of hall");
                            assert!(
                                text().contains("Bus(name: \"hall\", effects: [Reverb(decay: "),
                                "{}",
                                text()
                            );
                            assert_eq!(studio.rows.borrow().buses[3].effects.len(), 1);
                            // The event plays into the bus, and is also sent to the bus.
                            studio.inspect(Some(Item::Event("near".to_owned())));
                            let into = changer(&studio, "plays into");
                            into.downcast::<gtk::DropDown>().unwrap().set_selected(3);
                        }
                        9 => {
                            assert!(text().contains("bus: \"hall\","), "{}", text());
                            // The studio does not give a name that is already taken, and the studio says why.
                            studio.inspect(Some(Item::Bus("hall".to_owned())));
                            name(&studio, "world");
                        }
                        10 => {
                            assert_eq!(
                                studio.problem_text.label(),
                                "There is already a bus named world."
                            );
                            assert!(studio.problem.reveals_child());
                            assert!(studio.problem_bar.has_css_class("problem"));
                            assert_eq!(studio.inspector_title.label(), "Bus hall");
                            assert!(text().contains("Bus(name: \"hall\""));
                            // The bus is removed, together with its effect.
                            // The event plays again into the bus that it played into before.
                            press(&studio.inspector_form, "Remove this bus");
                        }
                        11 => {
                            assert!(!text().contains("hall"), "{}", text());
                            assert!(!text().contains("bus: "), "{}", text());
                            assert!(!studio.inspector.is_visible());
                            assert_eq!(studio.rows.borrow().buses.len(), 3);
                            // The studio says what was removed together with the bus, and does not show this as a problem.
                            assert!(studio.problem.reveals_child());
                            assert_eq!(
                                studio.problem_text.label(),
                                "The buses and the events that played into this bus now play into \
                                 master. \
                                 Undo (Ctrl+Z) brings everything back."
                            );
                            assert!(studio.problem_bar.has_css_class("note"));
                            assert!(!studio.problem_bar.has_css_class("problem"));
                            // And the undo works: it brings back all of it in one step.
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "undo",
                                None,
                            );
                            assert!(text().contains("bus: \"hall\","), "{}", text());
                            assert!(text().contains("Bus(name: \"hall\", effects: [Reverb("));
                            assert!(!studio.problem.reveals_child());

                            // A sound is added from its file.
                            // The sound is there, with its form open.
                            // And the event plays this sound.
                            let folder = path.parent().unwrap();
                            std::fs::create_dir_all(folder.join("more")).unwrap();
                            std::fs::copy(folder.join("tone.wav"), folder.join("more/extra.wav"))
                                .unwrap();
                            studio.add_sounds(&[folder.join("more/extra.wav")]);
                            assert!(
                                text().contains(
                                    ", Sound(name: \"extra\", file: \"more/extra.wav\")],"
                                ),
                                "{}",
                                text()
                            );
                            assert_eq!(studio.inspector_title.label(), "Sound extra");
                            // The form shows the shape of the sound, and what there is to know about the sound.
                            // The studio first says that it is reading the sound, and it never waits for it.
                            assert_eq!(studio.shapes.borrow().len(), 1);
                            let shown = studio.shapes.borrow()[0].clone();
                            assert_eq!(shown.sound, 1);
                            assert!(widget_at(&studio, 0, "shape of extra").is::<gtk::Box>());
                            // (The form of the event has already read this sound, for its strength.)
                            studio.session.borrow_mut().forget_shapes();
                            studio.show_shapes();
                            assert!(shown.facts.label().starts_with("The studio is reading"));
                            let read = studio.session.borrow_mut().shape_when_read(1);
                            assert!(read.unwrap().is_ok());
                            studio.tick();
                            assert_eq!(
                                shown.facts.label(),
                                "WAV, 1.00 s, 1 channel, 8000 Hz, 16.0 kB\nloudest level -6.0 dB"
                            );
                            assert!(matches!(*shown.shaped.borrow(), Some(Shaped::Ready(_))));
                            // While the sound plays as it is, the drawing knows about where the sound is.
                            assert!(shown.at.borrow().is_empty());
                            press(
                                &studio.sounds,
                                "Play extra alone: one time, without a place and without an event",
                            );
                            studio.tick();
                            studio.tick();
                            assert!(shown.at.borrow()[0] < 0.5);
                            press(&studio.sounds, "Stop the sound extra");
                            studio.tick();
                            studio.tick();
                            assert!(shown.at.borrow().is_empty());
                            // The sound takes another file, and the description names this file from its own folder.
                            let file = labels()
                                .iter()
                                .position(|label| label == "file: more/extra.wav");
                            let file = file.expect("the form says the file of the sound");
                            assert!(
                                widget_at(&studio, 2, "file: more/extra.wav").is::<gtk::Button>()
                            );
                            studio.set_sound_file(file, &folder.join("tone.wav"));
                            assert!(
                                text().contains(", Sound(name: \"extra\", file: \"tone.wav\")],"),
                                "{}",
                                text()
                            );
                            assert!(labels().contains(&"file: tone.wav".to_owned()));
                            // A file that is not a sound is refused: the studio says so, and the sound keeps its file.
                            studio.set_sound_file(file, &path);
                            assert!(studio.problem_bar.has_css_class("problem"));
                            assert!(text().contains("file: \"tone.wav\")],"), "{}", text());
                            studio.problem.set_reveal_child(false);
                            studio.set_sound_file(file, &folder.join("more/extra.wav"));
                            assert!(text().contains("file: \"more/extra.wav\")],"), "{}", text());
                            studio.inspect(Some(Item::Event("near".to_owned())));
                            assert!(studio.shapes.borrow().is_empty());
                            press(&widget_at(&studio, 0, "Add a sound"), "extra");
                        }
                        12 => {
                            assert!(
                                text().contains("sounds: [\"tone\", \"extra\"],"),
                                "{}",
                                text()
                            );
                            assert_eq!(studio.inspector_title.label(), "Event near");
                            // And the event no longer plays the sound that it played before.
                            let gone = widget_at(&studio, 2, "plays tone");
                            gone.downcast::<gtk::Button>().unwrap().emit_clicked();
                        }
                        13 => {
                            assert!(text().contains("sounds: [\"extra\"],"), "{}", text());

                            // When the event loops, the form asks which part of its sound repeats, and shows this part on the sound.
                            let before = text();
                            let switch = |label: &str| {
                                changer(&studio, label).downcast::<gtk::Switch>().unwrap()
                            };
                            let field = |label: &str| {
                                changer(&studio, label).downcast::<gtk::SpinButton>().unwrap()
                            };
                            let tick = || {
                                studio.make_changes();
                                studio.show_shapes();
                            };
                            switch("looping").set_active(true);
                            tick();
                            let shown = studio.shapes.borrow()[0].clone();
                            assert_eq!((studio.shapes.borrow().len(), shown.sound), (1, 1));
                            assert_eq!(studio.repeated_part(&shown), Some((0.0, 1.0)));
                            assert_eq!(shown.facts.label(), "extra: 1.00 s long, 1.00 s repeats");
                            // The drawing was just made, and it gets its width when the window is laid out.
                            shown.area.allocate(200, 72, -1, None);
                            let drag = |shown: &ShapeShown, from: f64, to: f64| {
                                studio.shape_pressed(shown, from * 200.0);
                                studio.shape_dragged(shown, to * 200.0);
                                shown.dragged.set(None);
                            };
                            drag(&shown, 0.01, 0.26);
                            assert_eq!(field("repeats from (s)").value(), 0.25);
                            // The end of the sound itself is not dragged, and a press far from the lines moves nothing.
                            drag(&shown, 1.0, 0.5);
                            drag(&shown, 0.6, 0.7);
                            // A little of the sound is always left to repeat.
                            drag(&shown, 0.25, 1.0);
                            assert!((field("repeats from (s)").value() - 0.999).abs() < 1e-5);
                            drag(&shown, 0.999, 0.25);
                            tick();
                            assert!(text().contains("loop_start: 0.25,"), "{}", text());
                            assert!(!text().contains("loop_end"), "{}", text());

                            switch("goes back before the end").set_active(true);
                            tick();
                            assert!(text().contains("loop_end: 1.25"), "{}", text());
                            let shown = studio.shapes.borrow()[0].clone();
                            shown.area.allocate(200, 72, -1, None);
                            // The part stops with the sound, and its last line is dragged from there.
                            assert_eq!(studio.repeated_part(&shown), Some((0.25, 1.0)));
                            drag(&shown, 1.0, 0.75);
                            tick();
                            assert!(text().contains("loop_end: 0.75"), "{}", text());
                            assert_eq!(shown.facts.label(), "extra: 1.00 s long, 0.50 s repeats");
                            // While the event plays, a press away from the two lines moves what plays, and changes nothing in the description.
                            let line = studio.event_of(&shown).unwrap();
                            let said = text();
                            studio.shape_pressed(&shown, 100.0);
                            assert!(shown.at.borrow().is_empty());
                            studio.session.borrow().play(line);
                            studio.session.borrow_mut().advance(0.05);
                            studio.show_shapes();
                            assert!((shown.at.borrow()[0] - 0.05).abs() < 0.01);
                            studio.shape_pressed(&shown, 100.0);
                            studio.shape_dragged(&shown, 120.0);
                            // The engine goes on from the new place at the third buffer, after a short fade.
                            for _ in 0..3 {
                                studio.session.borrow_mut().advance(0.05);
                            }
                            studio.show_shapes();
                            let at = shown.at.borrow()[0];
                            assert!((0.54..0.56).contains(&at), "{at}");
                            // A press on one of the two lines does not move what plays.
                            studio.shape_pressed(&shown, 50.0);
                            shown.dragged.set(None);
                            studio.session.borrow_mut().advance(0.05);
                            studio.show_shapes();
                            let at = shown.at.borrow()[0];
                            assert!((0.59..0.61).contains(&at), "{at}");
                            studio.make_changes();
                            assert_eq!(text(), said);
                            studio.session.borrow().stop_all();
                            studio.session.borrow_mut().advance(0.1);
                            studio.show_shapes();
                            assert!(shown.at.borrow().is_empty());
                            // The first line does not pass the last one, by the mouse or in its field.
                            drag(&shown, 0.25, 0.9);
                            assert!((field("repeats from (s)").value() - 0.749).abs() < 1e-5);
                            field("repeats from (s)").set_value(5.0);
                            assert!((field("repeats from (s)").value() - 0.749).abs() < 1e-5);
                            // A part that starts after the end of the sound is said.
                            field("goes back at (s)").set_value(9.0);
                            tick();
                            field("repeats from (s)").set_value(5.0);
                            tick();
                            assert!(text().contains("loop_start: 5"), "{}", text());
                            assert_eq!(studio.repeated_part(&shown), None);
                            assert!(shown.facts.label().ends_with("so the whole sound repeats"));
                            // Everything is undone.
                            for _ in 0..12 {
                                if text() != before {
                                    let undo = gio::prelude::ActionGroupExt::activate_action;
                                    undo(&studio.window, "undo", None);
                                }
                            }
                            assert_eq!(text(), before);
                            // One more parameter, which drives something.
                            // The parameter drives it by a curve that changes nothing yet.
                            press(&studio.window, "Add a parameter");
                            assert_eq!(studio.inspector_title.label(), "Parameter parameter");
                            // The bank now has one event, one parameter and two sounds.
                            // The user finds lines by what they say: the name of the event finds the event and the sound that it plays.
                            let seen = |holder: &gtk::Box| -> Vec<bool> {
                                let (_, rows) = list_in(holder).expect("a list is shown");
                                rows.iter().map(|row| row.is_visible()).collect()
                            };
                            let all = |holder: &gtk::Box| seen(holder).iter().all(|seen| *seen);
                            assert!(all(&studio.events) && all(&studio.sounds));
                            assert_eq!(seen(&studio.sounds).len(), 2);
                            studio.find.set_text("NEAR");
                            assert_eq!(seen(&studio.events), [true]);
                            assert_eq!(seen(&studio.parameters), [false]);
                            assert_eq!(seen(&studio.sounds), [false, true]);
                            // A list with no line to show says so, and the other lists do not.
                            let none: Vec<bool> = studio
                                .nothing_found
                                .iter()
                                .map(|line| line.is_visible() && line.parent().is_some())
                                .collect();
                            assert_eq!(none, [false, true, false]);
                            // The frame of a list with no line to show is not shown either.
                            let framed =
                                |holder: &gtk::Box| list_in(holder).unwrap().0.is_visible();
                            assert!(framed(&studio.events) && framed(&studio.sounds));
                            assert!(!framed(&studio.parameters));
                            assert_eq!(
                                studio.nothing_found[1].label(),
                                "No parameter is found with these words."
                            );
                            // The lists are built again after a change, and they still show what the user looks for.
                            studio.show();
                            assert_eq!(seen(&studio.sounds), [false, true]);
                            // Words that nothing says hide every line.
                            studio.find.set_text("near no-such-word");
                            assert_eq!(seen(&studio.events), [false]);
                            assert_eq!(seen(&studio.sounds), [false, false]);
                            // Only what plays: the first sound is played as it is, and it is the only line of the events and of the sounds.
                            studio.find.set_text("");
                            studio.find_playing.set_active(true);
                            assert_eq!(seen(&studio.events), [false]);
                            assert_eq!(seen(&studio.sounds), [false, false]);
                            assert_eq!(seen(&studio.parameters), [true]);
                            assert_eq!(
                                studio.nothing_found[2].label(),
                                "No sound plays at this moment."
                            );
                            assert!(studio.nothing_found[2].is_visible());
                            studio.session.borrow_mut().hear(0);
                            studio.session.borrow_mut().advance(0.1);
                            studio.tick();
                            assert_eq!(seen(&studio.sounds), [true, false]);
                            studio.session.borrow().stop_all();
                            studio.session.borrow_mut().advance(0.1);
                            studio.tick();
                            assert_eq!(seen(&studio.sounds), [false, false]);
                            // Everything is shown again.
                            studio.find_playing.set_active(false);
                            assert!(all(&studio.events) && all(&studio.sounds));
                            assert!(studio.nothing_found.iter().all(|line| !line.is_visible()));
                            // The field empties itself when the search is over, and the key of the window goes to the field.
                            studio.find.set_text("near");
                            studio.find.emit_by_name::<()>("stop-search", &[]);
                            assert_eq!(studio.find.text(), "");
                            assert!(studio.window.lookup_action("find").is_some());
                            let app = studio.window.application().unwrap();
                            assert_eq!(app.accels_for_action("win.find"), ["<Control>f"]);
                            // The new parameter controls nothing yet, and the studio says so.
                            let nothing = "The parameter parameter controls nothing.";
                            let shown = studio.problems_shown.borrow().clone();
                            assert!(shown.iter().any(|problem| problem.says == nothing));
                            press(
                                &widget_at(&studio, 0, "Add something to control"),
                                "the gain of world",
                            );
                        }
                        14 => {
                            assert!(
                                text().contains(
                                    "bindings: [Binding(parameter: \"parameter\", \
                                     target: BusGain(\"world\"), curve: [(0.0, 1.0), (1.0, 1.0)])]"
                                ),
                                "{}",
                                text()
                            );
                            let point = changer(&studio, "point 2: input");
                            assert_eq!(point.downcast::<gtk::SpinButton>().unwrap().value(), 1.0);
                            // The parameter now controls something, but its curve changes nothing yet, and the studio says this in place of what it said before.
                            let flat = "The parameter parameter does not change the gain of world: \
                                        its curve gives the same value everywhere.";
                            let to_check = || -> Vec<String> {
                                let shown = studio.problems_shown.borrow();
                                shown.iter().map(|problem| problem.says.clone()).collect()
                            };
                            assert!(
                                to_check().iter().any(|says| says == flat),
                                "{:?}",
                                to_check()
                            );
                            assert!(
                                !to_check()
                                    .iter()
                                    .any(|says| says.contains("controls nothing"))
                            );

                            // The curve is also a drawing, and the form has only this one.
                            let drawn = widget_at(&studio, 0, "curve of the gain of world");
                            assert!(drawn.is::<gtk::DrawingArea>());
                            assert_eq!(studio.curves.borrow().len(), 1);
                            let on = OnCurve::of(&studio);
                            let field = |label: &str| {
                                let field = changer(&studio, label);
                                field.downcast::<gtk::SpinButton>().unwrap().value()
                            };
                            let near = |is: f64, wanted: f64| (is - wanted).abs() < 1e-6;
                            // The second point is dragged down and to the left.
                            // The two numbers of the point follow, and they are round numbers.
                            on.drag(&studio, (1.0, 1.0), (0.5, 0.25));
                            assert_eq!(on.shown.chosen.get(), Some(1));
                            assert!(on.shown.dragged.get().is_none());
                            assert!(near(field("point 2: input"), 0.5));
                            assert!(near(field("point 2: output"), 0.25));
                            assert!(near(field("point 1: input"), 0.0));
                            // The change is not made yet, and the drawing already shows it.
                            assert!(text().contains("curve: [(0.0, 1.0), (1.0, 1.0)]"));
                            let (points, _) = studio.curve_now(&on.shown).unwrap();
                            assert_eq!(points, [(0.0, 1.0), (0.5, 0.25)]);
                            studio.make_changes();
                            assert!(
                                text().contains("curve: [(0.0, 1.0), (0.5, 0.25)]"),
                                "{}",
                                text()
                            );
                            // The curve has a shape now, so the studio no longer says that it changes nothing.
                            assert!(
                                !to_check().iter().any(|says| says == flat),
                                "{:?}",
                                to_check()
                            );
                            // The form is the same form, with the same drawing.
                            assert!(Rc::ptr_eq(&on.shown, &studio.curves.borrow()[0]));
                            // A press where there is no point chooses no point, and a drag from there moves nothing.
                            on.drag(&studio, (0.8, 0.9), (0.2, 0.1));
                            assert_eq!(on.shown.chosen.get(), None);
                            assert_eq!(studio.curve_now(&on.shown).unwrap().0, points);
                            // A point cannot be dragged out of the drawing.
                            on.drag(&studio, (0.5, 0.25), (0.5, -40.0));
                            assert!(near(field("point 2: output"), 0.0));
                            on.drag(&studio, (0.5, 0.0), (0.5, 0.25));

                            // The keys: the page keys choose a point, the arrows move it by the step of its fields.
                            assert!(on.key(gdk::Key::Right));
                            assert!(near(field("point 2: input"), 0.51));
                            assert!(on.key(gdk::Key::Left));
                            assert!(on.key(gdk::Key::Up));
                            assert!(near(field("point 2: output"), 0.26));
                            assert!(on.key(gdk::Key::Down));
                            assert!(near(field("point 2: input"), 0.5));
                            assert!(near(field("point 2: output"), 0.25));
                            assert!(on.key(gdk::Key::Page_Up));
                            assert_eq!(on.shown.chosen.get(), Some(0));
                            assert!(on.key(gdk::Key::Page_Up));
                            assert_eq!(on.shown.chosen.get(), Some(0));
                            assert!(on.key(gdk::Key::Page_Down));
                            assert!(on.key(gdk::Key::Page_Down));
                            assert_eq!(on.shown.chosen.get(), Some(1));
                            // Another key is left to the window.
                            assert!(!on.key(gdk::Key::a));
                            // With no point chosen, the first arrow chooses the first point and moves nothing.
                            on.shown.chosen.set(None);
                            assert!(on.key(gdk::Key::Right));
                            assert_eq!(on.shown.chosen.get(), Some(0));
                            assert!(near(field("point 1: input"), 0.0));

                            // The drawing shows a little more than the range that the parameter moves over, and this range now ends at 0.5.
                            // So a drag takes the point a little further than 0.5, and not as far as 1.
                            on.drag(&studio, (0.5, 0.25), (1.0, 1.0));
                            assert!(near(field("point 2: input"), 0.55));
                            assert!(near(field("point 2: output"), 1.0));
                            // The point goes back to where it was through its fields, and the curve changes nothing again.
                            let input = changer(&studio, "point 2: input");
                            input.downcast::<gtk::SpinButton>().unwrap().set_value(1.0);
                            assert_eq!(
                                studio.curve_now(&on.shown).unwrap().0,
                                [(0.0, 1.0), (1.0, 1.0)]
                            );
                            studio.make_changes();
                            assert!(text().contains("curve: [(0.0, 1.0), (1.0, 1.0)]"));
                            // The drawing marks the value that the parameter has now, and follows this value.
                            assert_eq!(studio.parameter_now(), Some(0.0));
                            studio.session.borrow_mut().set_parameter(0, 0.5);
                            studio.tick();
                            assert_eq!(studio.curve_marked.get(), Some(0.5));
                            press(&studio.inspector_form, "Add a point");
                        }
                        15 => {
                            assert!(
                                text().contains("curve: [(0.0, 1.0), (1.0, 1.0), (2.0, 1.0)])]"),
                                "{}",
                                text()
                            );
                            // A point is removed, with the other button of the mouse on the drawing of the curve.
                            // Then a point is added, with two presses at a place of the drawing where there is no point.
                            // And one more event is added.
                            let on = OnCurve::of(&studio);
                            on.press(&studio, 1, 1, (1.0, 1.0));
                            on.press(&studio, 0, 2, (1.0, 0.5));
                            // One press adds nothing, and two presses on a point add nothing.
                            on.press(&studio, 0, 1, (0.5, 0.5));
                            on.press(&studio, 0, 2, (2.0, 1.0));
                            // The other button removes nothing where there is no point.
                            on.press(&studio, 1, 1, (1.5, 0.25));
                        }
                        16 => {
                            assert!(
                                text().contains("curve: [(0.0, 1.0), (2.0, 1.0), (1.0, 0.5)])]"),
                                "{}",
                                text()
                            );
                            // The new point is the third point of the form, and Delete removes the point that is chosen.
                            let third = changer(&studio, "point 3: output");
                            assert_eq!(third.downcast::<gtk::SpinButton>().unwrap().value(), 0.5);
                            let on = OnCurve::of(&studio);
                            on.drag(&studio, (1.0, 0.5), (1.0, 0.5));
                            assert_eq!(on.shown.chosen.get(), Some(2));
                            assert!(on.key(gdk::Key::Delete));
                        }
                        // (The removal is made a moment later, as every removal is.)
                        17 => {
                            assert!(
                                text().contains("curve: [(0.0, 1.0), (2.0, 1.0)])]"),
                                "{}",
                                text()
                            );
                            press(&studio.window, "Add an event");
                            assert_eq!(studio.inspector_title.label(), "Event event");
                            assert!(text().contains("Event(name: \"event\", sounds: []),\n"));
                            assert_eq!(studio.rows.borrow().events.len(), 2);
                            // All of this is the description of a bank, and it is saved as it is.
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "save",
                                None,
                            );
                            assert_eq!(on_disk(), text());
                            assert!(on_disk().contains("// The one that is changed."));
                            *text_of_the_first.borrow_mut() = text();
                            // The bank is made as one file, for a game to load.
                            // The studio says where the bank is and what it holds.
                            for action in &studio.make_bank {
                                assert!(action.is_enabled());
                            }
                            let made = path.with_file_name("made.bank");
                            assert!(studio.make_bank_in(&made));
                            let read = |file: &Path| {
                                arioso::Bank::from_bytes(&std::fs::read(file).unwrap()).unwrap()
                            };
                            assert_eq!(&read(&made), studio.session.borrow().bank().unwrap());
                            let said = studio.problem_text.label();
                            assert!(said.starts_with("The bank is in made.bank: "), "{said}");
                            assert!(
                                said.ends_with(
                                    "2 sounds, 3 buses, 2 events, 1 parameter, 1 curve."
                                ),
                                "{said}"
                            );
                            assert!(studio.problem_bar.has_css_class("note"));
                            // The next time, the bank is made in the same file, and the studio does not ask where.
                            std::fs::remove_file(&made).unwrap();
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "make-bank",
                                None,
                            );
                            assert!(made.is_file());
                            // The other action always asks where: it writes nothing before the user answers.
                            std::fs::remove_file(&made).unwrap();
                            let windows = gtk::Window::list_toplevels().len();
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "make-bank-as",
                                None,
                            );
                            assert!(!made.exists());
                            let asking: Vec<gtk::Window> = gtk::Window::list_toplevels()
                                .into_iter()
                                .filter_map(|one| one.downcast::<gtk::Window>().ok())
                                .filter(|one| *one != studio.window)
                                .collect();
                            assert_eq!(gtk::Window::list_toplevels().len(), windows + 1);
                            // The user closes the question, and nothing is written.
                            for window in asking {
                                window.close();
                            }
                            assert!(!made.exists());
                            // A change that is not saved is in the bank, and the studio says so.
                            let renamed = structure::renamed(
                                studio.session.borrow().bank().unwrap(),
                                &Item::Event("event".to_owned()),
                                "other",
                            );
                            studio.make(&renamed.unwrap().unwrap());
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "make-bank",
                                None,
                            );
                            assert!(read(&made).events.iter().any(|event| event.name == "other"));
                            let said = studio.problem_text.label();
                            assert!(said.ends_with("that are not saved yet."), "{said}");
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "undo",
                                None,
                            );
                            assert!(!studio.session.borrow().is_modified());
                            // A file that cannot be written is said.
                            assert!(!studio.make_bank_in(&path));
                            assert!(studio.problem_bar.has_css_class("problem"));
                            assert_eq!(on_disk(), text());
                            studio.problem.set_reveal_child(false);
                            // The description is saved under another name in the same folder, and the studio goes on with that file.
                            assert!(studio.save_as.is_enabled());
                            let app = studio.window.application().unwrap();
                            assert_eq!(app.accels_for_action("win.save-as"), ["<Shift><Control>s"]);
                            let copy = path.with_file_name("copy.ron");
                            assert!(studio.save_as_in(&copy));
                            assert_eq!(studio.title.label(), "copy.ron");
                            assert_eq!(std::fs::read_to_string(&copy).unwrap(), text());
                            assert_eq!(
                                studio.problem_text.label(),
                                "The description is now in copy.ron."
                            );
                            // In another folder, the description names the files of its sounds from there, and the lists say so.
                            let folder = path.parent().unwrap();
                            std::fs::create_dir_all(folder.join("sub")).unwrap();
                            assert!(studio.save_as_in(&folder.join("sub/far.ron")));
                            assert_eq!(studio.title.label(), "far.ron");
                            assert!(text().contains("file: \"../tone.wav\""), "{}", text());
                            assert!(text().contains("file: \"../more/extra.wav\""));
                            assert!(studio.problem_text.label().contains("in another folder"));
                            assert!(!studio.undo.is_enabled() && !studio.save.is_enabled());
                            // A place where nothing can be written is said, and the studio stays with its file.
                            assert!(!studio.save_as_in(&folder.join("no such folder/x.ron")));
                            assert!(studio.problem_bar.has_css_class("problem"));
                            assert_eq!(studio.title.label(), "far.ron");
                            // Back under its first name, the description says what it said.
                            assert!(studio.save_as_in(&path));
                            assert_eq!(studio.title.label(), "bank.ron");
                            assert_eq!(text(), *text_of_the_first.borrow());
                            assert_eq!(on_disk(), text());
                            studio.problem.set_reveal_child(false);
                            // A new bank that is created beside this bank takes its place.
                            // The new bank has nothing in it, and nothing of the other bank is left to change.
                            let app = studio.window.application().unwrap();
                            assert_eq!(app.accels_for_action("win.new"), ["<Control>n"]);
                            assert!(studio.window.lookup_action("new").is_some());
                            let new = path.with_file_name("new.ron");
                            assert!(studio.create(&new, false));
                            assert_eq!(std::fs::read_to_string(&new).unwrap(), structure::NEW);
                            assert_eq!(studio.title.label(), "new.ron");
                            assert!(studio.editing.borrow().is_none());
                            assert!(!studio.inspector.is_visible());
                            assert!(!studio.problem.reveals_child());
                        }
                        18 => {
                            let new = path.with_file_name("new.ron");
                            assert_eq!(studio.rows.borrow().events.len(), 0);
                            assert_eq!(studio.rows.borrow().buses.len(), 1);
                            assert!(!studio.save.is_enabled() && !studio.undo.is_enabled());
                            // A bank with nothing in it has nothing to check, and the list is not shown.
                            assert!(studio.problems_shown.borrow().is_empty());
                            assert!(!studio.problems_button.is_visible());
                            // The studio does not create the bank again over its own file, because nobody asked for it.
                            assert!(!studio.create(&new, false));
                            assert!(studio.problem.reveals_child());
                            assert!(
                                studio
                                    .problem_text
                                    .label()
                                    .ends_with("this file already exists"),
                                "{}",
                                studio.problem_text.label()
                            );
                            // What is added to the new bank is added on its own line, and is saved in the file where the bank was created.
                            press(&studio.window, "Add a bus");
                            assert_eq!(studio.inspector_title.label(), "Bus bus");
                            assert!(!studio.problem.reveals_child());
                            assert_eq!(studio.title.label(), "\u{2022} new.ron");
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "save",
                                None,
                            );
                            assert_eq!(
                                std::fs::read_to_string(&new).unwrap(),
                                structure::NEW.replace(
                                    "    buses: [\n",
                                    "    buses: [\n        Bus(name: \"bus\"),\n"
                                )
                            );
                            assert_eq!(on_disk(), text_of_the_first.borrow().as_str());
                            // Two effects for the bus.
                            // The form that is open is the form of the second effect.
                            press(&widget_at(&studio, 0, "Add an effect"), "a reverb");
                        }
                        19 => {
                            assert_eq!(studio.inspector_title.label(), "Reverb of bus");
                            // An effect that is alone stays where it is.
                            assert!(labels().iter().all(|label| !label.starts_with("Move ")));
                            studio.inspect(Some(Item::Bus("bus".to_owned())));
                            press(&widget_at(&studio, 0, "Add an effect"), "a limiter");
                        }
                        20 => {
                            assert_eq!(studio.inspector_title.label(), "Limiter of bus");
                            assert!(text().contains("effects: [Reverb("), "{}", text());
                            let labels = labels();
                            assert!(labels.contains(&"effect 2 of 2".to_owned()), "{labels:?}");
                            assert!(
                                !labels.contains(&"Move this effect down".to_owned()),
                                "{labels:?}"
                            );
                            // The effect is put before the other effect.
                            // The change is made a short time later.
                            press(&studio.inspector_form, "Move this effect up");
                        }
                        21 => {
                            assert!(text().contains("effects: [Limiter("), "{}", text());
                            assert!(text().contains("), Reverb("), "{}", text());
                            // The form is still the form of this effect, at the place where the effect is now.
                            assert_eq!(studio.inspector_title.label(), "Limiter of bus");
                            let labels = labels();
                            assert!(labels.contains(&"effect 1 of 2".to_owned()), "{labels:?}");
                            assert!(
                                labels.contains(&"Move this effect down".to_owned()),
                                "{labels:?}"
                            );
                            assert!(
                                !labels.contains(&"Move this effect up".to_owned()),
                                "{labels:?}"
                            );
                            assert_eq!(studio.rows.borrow().buses[1].effects.len(), 2);
                            // The change is undone, and then made again.
                            let act = |name: &str| {
                                gio::prelude::ActionGroupExt::activate_action(
                                    &studio.window,
                                    name,
                                    None,
                                );
                            };
                            act("undo");
                            assert!(text().contains("effects: [Reverb("), "{}", text());
                            assert_eq!(studio.inspector_title.label(), "Reverb of bus");
                            act("redo");
                            assert!(text().contains("effects: [Limiter("), "{}", text());
                            // A parameter that drives the bus, with two points.
                            press(&studio.window, "Add a parameter");
                            press(
                                &widget_at(&studio, 0, "Add something to control"),
                                "the gain of bus",
                            );
                        }
                        22 => {
                            assert!(
                                text().contains("curve: [(0.0, 1.0), (1.0, 1.0)]"),
                                "{}",
                                text()
                            );
                            // When the points are in order, there is nothing to put in order.
                            // When the first point is put after the second point, there is something to put in order.
                            assert!(!labels().contains(&"Put the points in order".to_owned()));
                            let point = changer(&studio, "point 1: input");
                            point.downcast::<gtk::SpinButton>().unwrap().set_value(5.0);
                        }
                        23 => {
                            assert!(
                                text().contains("curve: [(5.0, 1.0), (1.0, 1.0)]"),
                                "{}",
                                text()
                            );
                            press(&studio.inspector_form, "Put the points in order");
                        }
                        24 => {
                            assert!(
                                text().contains("curve: [(1.0, 1.0), (5.0, 1.0)]"),
                                "{}",
                                text()
                            );
                            assert!(!labels().contains(&"Put the points in order".to_owned()));
                            for (label, at) in [("point 1: input", 1.0), ("point 2: input", 5.0)] {
                                let point = changer(&studio, label);
                                assert_eq!(
                                    point.downcast::<gtk::SpinButton>().unwrap().value(),
                                    at
                                );
                            }
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "save",
                                None,
                            );
                            let new = path.with_file_name("new.ron");
                            assert_eq!(std::fs::read_to_string(&new).unwrap(), text());
                            // The source is put ahead of the listener, and is told to pass by.
                            // The source then moves across, from one edge of the plan to the other edge.
                            studio.put_source(Place::new(0.0, 60.0));
                            assert_eq!(
                                studio.place_text.label(),
                                "at a distance of 60.0, directly in front"
                            );
                            assert_eq!(studio.shift_text.label(), "");
                            assert_eq!(studio.speed.value(), 30.0);
                            studio.passes.set_active(true);
                            assert_eq!(studio.session.borrow().passing(), Some(30.0));
                            let space = studio.space();
                            let (reach, pass) = (space.shown, space.pass());
                            let (from, to) = pass.expect("a way to pass on");
                            assert_eq!(reach, 100.0);
                            assert!((from.right + 80.0).abs() < 1e-3 && from.ahead == 60.0);
                            assert!((to.right - 80.0).abs() < 1e-3 && to.ahead == 60.0);
                            studio.passes.set_active(false);
                            // The plan is shown from nearer with its button, with the wheel of the mouse and with a key.
                            assert!(studio.nearer.is_sensitive() && !studio.wider.is_sensitive());
                            studio.nearer.emit_clicked();
                            assert_eq!(studio.space().shown, 50.0);
                            let controller = |of: glib::Type| -> glib::Object {
                                let all = studio.plan.observe_controllers();
                                let found = (0..all.n_items())
                                    .filter_map(|at| all.item(at))
                                    .find(|one| one.type_() == of);
                                found.expect("the plan has this controller")
                            };
                            let wheel = controller(gtk::EventControllerScroll::static_type());
                            assert!(wheel.emit_by_name::<bool>("scroll", &[&0f64, &-1f64]));
                            assert_eq!(studio.space().shown, 20.0);
                            let keys = controller(gtk::EventControllerKey::static_type());
                            let press = |key: gdk::Key| {
                                use glib::translate::IntoGlib;
                                let none = gdk::ModifierType::empty();
                                keys.emit_by_name::<bool>(
                                    "key-pressed",
                                    &[&key.into_glib(), &0u32, &none],
                                )
                            };
                            assert!(press(gdk::Key::plus));
                            assert_eq!(studio.space().shown, 10.0);
                            // The source stays where it is, further than what the plan shows.
                            assert_eq!(studio.session.borrow().place(), Place::new(0.0, 60.0));
                            assert_eq!(studio.space().source(), Place::new(0.0, 60.0));
                            assert!(studio.wider.is_sensitive());
                            // At the nearest that the plan can be shown from, the button says that there is no nearer.
                            studio.session.borrow_mut().set_shown(Some(0.01));
                            studio.show_source();
                            assert!(!studio.nearer.is_sensitive());
                            studio.session.borrow_mut().set_shown(Some(10.0));
                            studio.show_source();
                            assert!(studio.nearer.is_sensitive());
                            // A step of the arrow keys is a part of what the plan shows.
                            assert!(press(gdk::Key::Down));
                            assert_eq!(studio.session.borrow().place(), Place::new(0.0, 59.5));
                            // The plan is shown in full again.
                            assert!(press(gdk::Key::minus));
                            assert!(wheel.emit_by_name::<bool>("scroll", &[&0f64, &1f64]));
                            assert_eq!(studio.space().shown, 50.0);
                            studio.wider.emit_clicked();
                            assert_eq!(studio.space().shown, 100.0);
                            assert!(!studio.wider.is_sensitive());
                            studio.put_source(Place::new(0.0, 60.0));

                            // The listener is moved with Shift and the arrow keys, and the source stays where it is.
                            let press_with = |key: gdk::Key, held: gdk::ModifierType| {
                                use glib::translate::IntoGlib;
                                keys.emit_by_name::<bool>(
                                    "key-pressed",
                                    &[&key.into_glib(), &0u32, &held],
                                )
                            };
                            let (shift, ctrl) = (
                                gdk::ModifierType::SHIFT_MASK,
                                gdk::ModifierType::CONTROL_MASK,
                            );
                            assert!(press_with(gdk::Key::Right, shift));
                            assert!(press_with(gdk::Key::Down, shift));
                            let space = studio.space();
                            assert_eq!(space.listener, Place::new(5.0, -5.0));
                            assert_eq!(space.source(), Place::new(0.0, 60.0));
                            assert_eq!(studio.session.borrow().listener(), Place::new(5.0, -5.0));
                            // The place of the source is written as the listener sees it.
                            assert_eq!(
                                studio.place_text.label(),
                                "at a distance of 65.2, 4\u{b0} to the left"
                            );
                            // The listener is turned with Ctrl and the Left and Right keys, and with the field.
                            assert!(press_with(gdk::Key::Right, ctrl));
                            assert_eq!(studio.session.borrow().facing(), 15.0);
                            assert_eq!(studio.facing.value(), 15.0);
                            assert_eq!(studio.space().facing, 15.0);
                            assert!(press_with(gdk::Key::Left, ctrl));
                            assert!(press_with(gdk::Key::Left, ctrl));
                            assert_eq!(studio.facing.value(), -15.0);
                            assert!(!press_with(gdk::Key::Up, ctrl));
                            studio.facing.set_value(90.0);
                            assert_eq!(studio.session.borrow().facing(), 90.0);
                            assert_eq!(
                                studio.place_text.label(),
                                "at a distance of 65.2, 94\u{b0} to the left"
                            );
                            // The field keeps -180, which is the same direction as 180.
                            studio.facing.set_value(-180.0);
                            assert_eq!(studio.session.borrow().facing(), 180.0);
                            assert_eq!(studio.facing.value(), -180.0);

                            // With the mouse: a press on the listener takes the listener, and a press at any other place takes the source.
                            let plan = studio.plan_drawn();
                            assert!(plan.radius > 50.0, "the plan has a size: {plan:?}");
                            let button = |button: u32| -> gtk::GestureDrag {
                                let all = studio.plan.observe_controllers();
                                let found = (0..all.n_items())
                                    .filter_map(|at| {
                                        all.item(at)?.downcast::<gtk::GestureDrag>().ok()
                                    })
                                    .find(|drag| drag.button() == button);
                                found.expect("the plan has this gesture")
                            };
                            let (x, y) = plan.point(Place::new(5.0, -5.0));
                            button(gdk::BUTTON_PRIMARY)
                                .emit_by_name::<()>("drag-begin", &[&(x + 3.0), &y]);
                            assert_eq!(studio.held.get(), Held::Listener);
                            let (x, y) = plan.point(Place::new(20.0, -20.0));
                            studio.drag_plan(x, y);
                            let listener = studio.space().listener;
                            assert!(
                                (listener.right - 20.0).abs() < 0.01
                                    && (listener.ahead + 20.0).abs() < 0.01,
                                "{listener:?}"
                            );
                            assert_eq!(studio.space().source(), Place::new(0.0, 60.0));
                            let (x, y) = plan.point(Place::new(-40.0, 10.0));
                            button(gdk::BUTTON_PRIMARY).emit_by_name::<()>("drag-begin", &[&x, &y]);
                            assert_eq!(studio.held.get(), Held::Source);
                            let source = studio.space().source();
                            assert!(
                                (source.right + 40.0).abs() < 0.01
                                    && (source.ahead - 10.0).abs() < 0.01,
                                "{source:?}"
                            );
                            assert_eq!(studio.space().listener, listener);
                            // A press on the source takes the source, also when the listener is under it.
                            studio.put_source(listener);
                            let (x, y) = plan.point(listener);
                            button(gdk::BUTTON_PRIMARY).emit_by_name::<()>("drag-begin", &[&x, &y]);
                            assert_eq!(studio.held.get(), Held::Source);
                            studio.put_source(Place::new(0.0, 60.0));
                            // With the right button, the listener turns toward the pointer: here, toward the right of the plan.
                            let (x, y) = plan.point(listener);
                            button(gdk::BUTTON_SECONDARY)
                                .emit_by_name::<()>("drag-begin", &[&(x + 30.0), &y]);
                            assert_eq!(studio.session.borrow().facing(), 90.0);
                            assert_eq!(studio.facing.value(), 90.0);
                            studio.face_point(x, y - 30.0);
                            assert_eq!(studio.session.borrow().facing(), 0.0);
                            studio.face_point(x, y);
                            assert_eq!(studio.session.borrow().facing(), 0.0);

                            // Home puts the source at the place of the listener, and Shift with Home puts the listener back as it was at the start.
                            assert!(press_with(gdk::Key::Home, gdk::ModifierType::empty()));
                            assert_eq!(studio.space().source(), listener);
                            assert_eq!(studio.place_text.label(), "at the place of the listener");
                            studio.facing.set_value(40.0);
                            assert!(press_with(gdk::Key::Home, shift));
                            let space = studio.space();
                            assert_eq!((space.listener, space.facing), (Place::MIDDLE, 0.0));
                            assert_eq!(studio.facing.value(), 0.0);
                            assert_eq!(studio.space().source(), listener);

                            // A second source is added with its button: it is at the place of the listener, and it is the chosen source.
                            studio.put_source(Place::new(0.0, 60.0));
                            assert!(!studio.remove_source.is_sensitive());
                            assert!(studio.add_source.is_sensitive());
                            studio.add_source.emit_clicked();
                            let space = studio.space();
                            assert_eq!((space.sources.len(), space.chosen), (2, 1));
                            assert_eq!(space.source(), Place::MIDDLE);
                            assert!(studio.remove_source.is_sensitive());
                            assert_eq!(
                                studio.place_text.label(),
                                "source 2: at the place of the listener"
                            );
                            // The controls under the plan say how the chosen source moves, and what is between it and the listener.
                            studio.put_source(Place::new(-30.0, 0.0));
                            assert_eq!(studio.space().sources[0].0, Place::new(0.0, 60.0));
                            studio.occlusion.set_value(0.5);
                            studio.obstruction.set_value(0.25);
                            studio.speed.set_value(45.0);
                            studio.passes.set_active(true);
                            assert_eq!(studio.session.borrow().passing(), Some(45.0));
                            // The key of its number chooses the first source, and the controls then say what the first source has.
                            assert!(press(gdk::Key::_1));
                            assert_eq!(studio.space().chosen, 0);
                            assert!(!studio.passes.is_active());
                            assert_eq!(
                                (studio.occlusion.value(), studio.obstruction.value()),
                                (0.0, 0.0)
                            );
                            assert_eq!(
                                studio.place_text.label(),
                                "source 1: at a distance of 60.0, directly in front"
                            );
                            // The second source still has what was said for it.
                            {
                                let mut session = studio.session.borrow_mut();
                                assert_eq!(session.passing(), None);
                                session.choose(1);
                                assert_eq!(session.passing(), Some(45.0));
                                assert_eq!(
                                    (session.occlusion(), session.obstruction()),
                                    (0.5, 0.25)
                                );
                                session.choose(0);
                            }
                            // The speed that is written for a source that stays is the speed that it will have when it moves.
                            studio.speed.set_value(20.0);
                            assert_eq!(studio.session.borrow().passing(), None);
                            // The number of a source that is not there chooses nothing.
                            assert!(!press(gdk::Key::_3));
                            assert!(!press(gdk::Key::_0));
                            // A press on the second source chooses it, and the controls say what it has.
                            let (x, y) = plan.point(Place::new(-30.0, 0.0));
                            button(gdk::BUTTON_PRIMARY)
                                .emit_by_name::<()>("drag-begin", &[&(x + 2.0), &y]);
                            assert_eq!(studio.space().chosen, 1);
                            assert_eq!(studio.held.get(), Held::Source);
                            assert!(studio.passes.is_active());
                            assert_eq!(studio.speed.value(), 45.0);
                            assert_eq!(
                                (studio.occlusion.value(), studio.obstruction.value()),
                                (0.5, 0.25)
                            );
                            assert_eq!(studio.session.borrow().passing(), Some(45.0));
                            // A press at a place where nothing is moves the chosen source, and the other source stays.
                            let (x, y) = plan.point(Place::new(-50.0, -50.0));
                            button(gdk::BUTTON_PRIMARY).emit_by_name::<()>("drag-begin", &[&x, &y]);
                            let space = studio.space();
                            assert_eq!(space.chosen, 1);
                            assert!((space.source().right + 50.0).abs() < 0.01, "{space:?}");
                            assert_eq!(space.sources[0].0, Place::new(0.0, 60.0));

                            // The chosen source is removed with its button, and the controls say what the first source has.
                            studio.remove_source.emit_clicked();
                            let space = studio.space();
                            assert_eq!((space.sources.len(), space.chosen), (1, 0));
                            assert!(!studio.remove_source.is_sensitive());
                            assert!(!studio.passes.is_active());
                            assert_eq!(studio.occlusion.value(), 0.0);
                            assert_eq!(
                                studio.place_text.label(),
                                "at a distance of 60.0, directly in front"
                            );
                            // The speed is the speed that the test of the next step waits for.
                            studio.speed.set_value(30.0);

                            studio.put_source(Place::new(0.0, 60.0));
                            studio.passes.set_active(true);
                        }
                        25 => {
                            // The source has moved to the right.
                            // The studio shows the source at the place where it is, and as it is heard.
                            let place = studio.session.borrow().place();
                            assert!(place.right > 3.0 && place.right < 30.0, "{place:?}");
                            assert_eq!(place.ahead, 60.0);
                            assert_eq!(studio.space().source(), place);
                            let said = studio.place_text.label();
                            assert!(said.ends_with("to the right"), "{said}");
                            let shift = studio.shift_text.label();
                            assert!(shift.ends_with(" semitones lower"), "{shift}");
                            // With a lower speed of sound, the source is heard still lower.
                            let semitones = |said: &str| -> f32 {
                                said.split(' ').next().unwrap().parse().unwrap()
                            };
                            assert_eq!(studio.sound_speed.value(), 343.0);
                            studio.sound_speed.set_value(100.0);
                            assert_eq!(studio.session.borrow().speed_of_sound(), 100.0);
                            let slower = studio.shift_text.label();
                            assert!(slower.ends_with(" semitones lower"), "{slower}");
                            assert!(
                                semitones(&slower) > 2.0 * semitones(&shift),
                                "{slower} {shift}"
                            );
                            studio.sound_speed.set_value(343.0);
                            assert_eq!(studio.shift_text.label(), shift);
                            // The source goes faster.
                            // Then the source is told to stay, and it stays at the place that it has reached, heard as it is.
                            studio.speed.set_value(60.0);
                            assert_eq!(studio.session.borrow().passing(), Some(60.0));
                            studio.passes.set_active(false);
                            assert_eq!(studio.session.borrow().passing(), None);
                            assert_eq!(studio.shift_text.label(), "");
                            assert_eq!(studio.space().pass(), None);
                            stayed.set(studio.session.borrow().place());
                            // (The speed is kept for the next time.)
                            studio.speed.set_value(45.0);
                            assert_eq!(studio.session.borrow().passing(), None);
                        }
                        26 => {
                            let place = studio.session.borrow().place();
                            assert_eq!(place, stayed.get());
                            assert!(place.right > 3.0, "{place:?}");

                            // A game is started, and the studio watches it.
                            // The studio shows the game in place of the bank.
                            // The bank is still open behind the game.
                            let engine = AudioEngine::offline(48_000);
                            let world = engine.create_bus(BusId::MASTER).unwrap();
                            engine.name_bus(world, "world").unwrap();
                            let depth = engine.create_parameter(0.25);
                            engine.name_parameter(depth, "depth").unwrap();
                            let tone = Clip {
                                samples: (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect(),
                                sample_rate: 48_000,
                                channels: 1,
                            };
                            engine.play_looping(Arc::new(tone), VoicePosition::Fixed, 1.0);
                            let address = engine.serve_profile("127.0.0.1:0").unwrap().to_string();
                            *game.borrow_mut() = Some(engine);
                            assert!(!studio.unwatch.is_enabled());
                            studio.look_into("nowhere");
                            assert_eq!(
                                studio.problem_text.label(),
                                "nowhere is not the address of a game: give a machine and a port, \
                                 for example 127.0.0.1:7979"
                            );
                            assert!(studio.watch.borrow().is_none());
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("bank"));
                            // The test asks for the game in the same way as the key does.
                            // The studio asks where the game is, and the key that ends the line makes the studio look there.
                            let asked = studio.watch_asked.popover().expect("what asks where");
                            assert!(!asked.is_visible());
                            assert_eq!(studio.watch_at.text(), "127.0.0.1:7979");
                            gio::prelude::ActionGroupExt::activate_action(
                                &studio.window,
                                "watch",
                                None,
                            );
                            assert!(asked.is_visible());
                            studio.watch_at.set_text(&format!(" {address} "));
                            studio.watch_at.emit_activate();
                            assert!(!asked.is_visible());
                            assert!(!studio.problem.reveals_child());
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("game"));
                            assert_eq!(studio.title.label(), "A game");
                            assert_eq!(studio.subtitle.label(), address);
                            assert_eq!(studio.watch_at.text(), address);
                            assert!(studio.unwatch.is_enabled());
                            assert!(!studio.undo.is_enabled() && !studio.reload.is_enabled());
                            *served_at.borrow_mut() = address;
                        }
                        27 => {}
                        28 => {
                            let address = served_at.borrow().clone();
                            assert_eq!(
                                studio.game_state.label(),
                                format!("Watching the game at {address}")
                            );
                            {
                                let rows = studio.game_rows.borrow();
                                let shown = rows.shown.as_ref().expect("a game is shown");
                                let names: Vec<&str> =
                                    shown.buses.iter().map(|bus| bus.name.as_str()).collect();
                                assert_eq!(names, ["master", "world"]);
                                assert_eq!(rows.buses.len(), 2);
                                assert_eq!(rows.buses[0].voices.label(), "1");
                                assert_eq!(rows.buses[0].gain.label(), "1.00");
                                assert_eq!(rows.buses[1].voices.label(), "0");
                                // A tone at half of full scale is six decibels under full scale.
                                assert_eq!(rows.buses[0].peak.label(), "-6.0 dB");
                                assert!(rows.buses[0].meters.borrow()[0].shown() > -7.0);
                                assert!(rows.events.is_empty());
                                assert_eq!(rows.parameters.len(), 1);
                                assert_eq!(rows.parameters[0].label(), "0.250");
                                // A game that only says what it does is only watched.
                                // Nothing in the studio changes this game.
                                assert!(!rows.tuned);
                                assert!(rows.buses.iter().all(|bus| bus.gain_set.is_none()));
                                assert!(rows.buses.iter().all(|bus| bus.pause.is_none()));
                                assert!(rows.parameters_set.is_empty());
                            }
                            assert_eq!(studio.game_totals[1].label(), "1, 1 heard, 0 streamed");
                            assert_eq!(
                                studio.game_totals[3].label(),
                                "48000 Hz, buffers of 960 frames"
                            );
                            assert_eq!(
                                studio.state.label(),
                                "the game \u{b7} 1 voice, 1 heard \u{b7} 48000 Hz"
                            );
                            assert!(
                                studio
                                    .game_loads
                                    .borrow()
                                    .as_ref()
                                    .is_some_and(|loads| !loads.is_empty())
                            );
                            // The game now accepts tuning, at the same address as before, and has one more effect.
                            // The studio finds the game again after a short time.
                            let game = game.borrow();
                            let engine = game.as_ref().unwrap();
                            let world = engine.find_bus("world").unwrap();
                            engine.add_effect(world, Delay::default()).unwrap();
                            engine.serve_tuning(address.as_str()).unwrap();
                        }
                        29..=32 => {}
                        33 => {
                            let address = served_at.borrow().clone();
                            assert_eq!(
                                studio.game_state.label(),
                                format!(
                                    "Watching the game at {address}. \
                                     This game can be changed from here."
                                )
                            );
                            let rows = studio.game_rows.borrow();
                            assert!(rows.tuned);
                            // The widgets that showed values are now controls that change values.
                            // These values are the gain of each bus, whether an effect is on, and the value of a parameter.
                            let gains: Vec<f64> = rows
                                .buses
                                .iter()
                                .map(|bus| bus.gain_set.as_ref().expect("a gain to set").value())
                                .collect();
                            assert_eq!(gains, [1.0, 1.0]);
                            assert_eq!(rows.buses[1].effects_on.len(), 1);
                            assert!(rows.buses[1].effects_on[0].is_active());
                            // And the values that each effect is set to.
                            // Here the effect is a delay, with the settings that a new delay has.
                            let set: Vec<f64> = rows.buses[1].effects_set[0]
                                .iter()
                                .map(|setting| (setting.value() * 1000.0).round() / 1000.0)
                                .collect();
                            assert_eq!(set, [0.25, 0.4, 1.0, 0.5]);
                            assert!(rows.buses[0].effects_set.is_empty());
                            let time = rows.buses[1].effects_set[0][0].clone();
                            assert_eq!(time.range(), (0.0, 2.0));
                            assert!(rows.parameters.is_empty());
                            assert_eq!(rows.parameters_set.len(), 1);
                            assert_eq!(rows.parameters_set[0].value(), 0.25);
                            let (world, delay, depth) = (
                                rows.buses[1].gain_set.clone().unwrap(),
                                rows.buses[1].effects_on[0].clone(),
                                rows.parameters_set[0].clone(),
                            );
                            let pause = rows.buses[1].pause.clone().expect("a pause button");
                            drop(rows);
                            // When the values are changed in the studio, they are changed in the game.
                            world.set_value(0.5);
                            delay.set_active(false);
                            depth.set_value(0.75);
                            time.set_value(0.125);
                            assert!(!pause.is_active() && pause.has_css_class("dim-label"));
                            pause.emit_clicked();
                        }
                        34 => {
                            let game = game.borrow();
                            let engine = game.as_ref().unwrap();
                            let profile = engine.profile();
                            assert_eq!(profile.buses[0].gain, 1.0);
                            assert_eq!(profile.buses[1].gain, 0.5);
                            assert!(!profile.buses[1].effects[0].enabled);
                            assert!(profile.buses[1].paused && !profile.buses[0].paused);
                            let depth = engine.find_parameter("depth").unwrap();
                            assert_eq!(engine.parameter(depth), Some(0.75));
                            {
                                let rows = studio.game_rows.borrow();
                                assert_eq!(rows.buses[1].gain_set.as_ref().unwrap().value(), 0.5);
                                assert_eq!(rows.buses[1].effects[0].label(), "off");
                                // The bus that waits says so in the place of its level, and the master still plays.
                                assert_eq!(rows.buses[1].peak.label(), "paused");
                                assert!(rows.buses[1].name.has_css_class("dim-label"));
                                assert_eq!(rows.buses[0].peak.label(), "-6.0 dB");
                                assert!(!rows.buses[0].name.has_css_class("dim-label"));
                            }
                            // And what the game changes by itself is shown in the control that can change it.
                            engine.set_bus_gain(BusId::MASTER, 0.25);
                            engine.set_parameter(depth, 2.0);
                            // The game now makes the master wait, and lets the other bus continue.
                            engine.set_bus_paused(BusId::MASTER, true);
                            engine.set_bus_paused(engine.find_bus("world").unwrap(), false);
                        }
                        35 => {}
                        36 => {
                            {
                                let rows = studio.game_rows.borrow();
                                assert_eq!(rows.buses[0].gain_set.as_ref().unwrap().value(), 0.25);
                                assert_eq!(rows.buses[1].gain_set.as_ref().unwrap().value(), 0.5);
                                assert_eq!(rows.parameters_set[0].value(), 2.0);
                                assert!(!rows.buses[1].effects_on[0].is_active());
                                let waiting: Vec<(bool, String)> = rows
                                    .buses
                                    .iter()
                                    .map(|bus| {
                                        let pause = bus.pause.as_ref().unwrap();
                                        (pause.is_active(), bus.peak.label().to_string())
                                    })
                                    .collect();
                                assert_eq!(
                                    waiting,
                                    [(true, "paused".to_owned()), (false, "waits".to_owned())]
                                );
                                // The delay is set as it was asked.
                                // The game says so, and the control that sets the delay shows it.
                                let shown = rows.shown.as_ref().unwrap();
                                assert_eq!(
                                    shown.buses[1].effects[0].settings[0],
                                    (arioso::Setting::DelayTime, 0.125)
                                );
                                assert_eq!(rows.buses[1].effects_set[0][0].value(), 0.125);
                            }
                            // The values are shown, and not sent back to the game.
                            // The game still has the values that the game itself set.
                            let game = game.borrow();
                            let engine = game.as_ref().unwrap();
                            assert_eq!(engine.profile().buses[0].gain, 0.25);
                            assert!(engine.is_bus_paused(BusId::MASTER));
                            engine.set_bus_paused(BusId::MASTER, false);

                            // What was tuned in the game is kept in the description.
                            // A description that names the bus of the game is put behind the game, and the game stays shown.
                            // (In the window, the user opens the description first, and then watches the game.)
                            let before = studio.session.borrow().path().map(Path::to_owned).unwrap();
                            let tuned = before.with_file_name("tuned.ron");
                            std::fs::write(
                                &tuned,
                                "Bank(\n    buses: [Bus(name: \"world\", effects: [Delay(time: 0.25)])],\n)",
                            )
                            .unwrap();
                            studio.session.borrow_mut().open(&tuned).unwrap();
                            studio.show();
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("game"));
                            studio.tick();
                            // The studio lists what the game has at another value: the gain of the bus, and the time of its delay.
                            let listed = || -> Vec<String> {
                                match &*studio.differs.borrow() {
                                    Differs::Found(found, name) => {
                                        assert_eq!(name, "tuned.ron");
                                        found.iter().map(Difference::said).collect()
                                    }
                                    other => panic!("{other:?}"),
                                }
                            };
                            assert_eq!(
                                listed(),
                                [
                                    "gain of world: 0.5 in the game, 1 in the description",
                                    "time (s) of the delay of world (effect 1): 0.125 in the game, 0.25 in the description",
                                ]
                            );
                            // The bus is muted from the studio: the game gives it no gain, and the studio still shows and compares the gain that it has when it is heard.
                            let (mute, solo) = {
                                let rows = studio.game_rows.borrow();
                                assert!(rows.buses[0].solo.is_none());
                                (rows.buses[1].mute.clone().unwrap(), rows.buses[1].solo.clone().unwrap())
                            };
                            let gain = || engine.profile().buses[1].gain;
                            let until = |what: &dyn Fn() -> bool| {
                                let start = Instant::now();
                                while !what() {
                                    assert!(start.elapsed() < Duration::from_secs(5));
                                    std::thread::sleep(Duration::from_millis(5));
                                    studio.tick();
                                }
                            };
                            let peak = || studio.game_rows.borrow().buses[1].peak.label();
                            let heard = listed();
                            mute.emit_clicked();
                            until(&|| {
                                assert_eq!(listed(), heard);
                                gain() == 0.0 && peak() == "muted"
                            });
                            {
                                let rows = studio.game_rows.borrow();
                                assert_eq!(rows.buses[1].gain_set.as_ref().unwrap().value(), 0.5);
                                assert!(rows.buses[1].name.has_css_class("dim-label"));
                                assert!(!rows.buses[0].name.has_css_class("dim-label"));
                            }
                            assert!(mute.is_active() && !solo.is_active());
                            mute.emit_clicked();
                            until(&|| gain() == 0.5 && peak() != "muted");
                            assert_eq!(listed(), heard);
                            // The only bus of the game is heard alone, so nothing is silent.
                            solo.emit_clicked();
                            studio.tick();
                            assert_eq!(gain(), 0.5);
                            solo.emit_clicked();
                            // Each line has a button that keeps its value, and one more button keeps all of them.
                            let buttons = || -> Vec<gtk::Button> {
                                let mut found = Vec::new();
                                let mut line = studio.game_differs.first_child();
                                while let Some(one) = line {
                                    let mut inside = one.first_child();
                                    while let Some(part) = inside {
                                        found.extend(part.clone().downcast::<gtk::Button>().ok());
                                        inside = part.next_sibling();
                                    }
                                    found.extend(one.clone().downcast::<gtk::Button>().ok());
                                    line = one.next_sibling();
                                }
                                found
                            };
                            let labels = |buttons: &[gtk::Button]| -> Vec<String> {
                                let labels = buttons.iter().map(|one| one.label().unwrap_or_default());
                                labels.map(|label| label.to_string()).collect()
                            };
                            assert_eq!(labels(&buttons()), ["Keep", "Keep", "Keep all"]);
                            // The buttons stay the same buttons while the list says the same things, so that a button does not go away under the pointer.
                            let first = buttons()[0].clone();
                            studio.tick();
                            assert_eq!(buttons()[0], first);
                            let text = || studio.session.borrow().text().unwrap().to_owned();
                            // The time of the delay is kept: it is written in the description, which is then changed and not saved.
                            buttons()[1].emit_clicked();
                            assert!(text().contains("Delay(time: 0.125)"), "{}", text());
                            assert!(!text().contains("gain"), "{}", text());
                            assert!(studio.session.borrow().is_modified());
                            assert_eq!(
                                studio.problem_text.label(),
                                "The value of the game is written in tuned.ron. \
                                 Save the description to keep this in its file (Ctrl+S). \
                                 To undo this, stop watching the game first."
                            );
                            assert_eq!(listed(), ["gain of world: 0.5 in the game, 1 in the description"]);
                            assert_eq!(labels(&buttons()), ["Keep"]);
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("game"));
                            // A bank that is behind a game can be saved, and a change to it is not undone from here.
                            assert!(studio.save.is_enabled() && !studio.undo.is_enabled());
                            // This is a change like any other change: when it is undone, the game differs in two things again.
                            assert!(studio.session.borrow_mut().undo().unwrap());
                            studio.show();
                            assert!(text().contains("Delay(time: 0.25)"), "{}", text());
                            studio.tick();
                            assert_eq!(listed().len(), 2);
                            // All the values are kept with one button, and then nothing differs.
                            buttons()[2].emit_clicked();
                            assert!(text().contains("Delay(time: 0.125)"), "{}", text());
                            assert!(text().contains("gain: 0.5"), "{}", text());
                            assert_eq!(
                                studio.problem_text.label(),
                                "2 values of the game are written in tuned.ron. \
                                 Save the description to keep this in its file (Ctrl+S). \
                                 To undo this, stop watching the game first."
                            );
                            assert!(listed().is_empty());
                            assert!(buttons().is_empty());
                            // The two values are one change: one step back takes both of them away.
                            assert!(studio.session.borrow_mut().undo().unwrap());
                            assert!(!text().contains("gain"), "{}", text());
                            assert!(text().contains("Delay(time: 0.25)"), "{}", text());
                            // The description that was open before is behind the game again, and the list follows it.
                            studio.session.borrow_mut().open(&before).unwrap();
                            studio.show();
                            studio.tick();
                            assert!(matches!(&*studio.differs.borrow(), Differs::Found(_, name) if name != "tuned.ron"));
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("game"));

                            // What the game said is kept, and the test looks back at it.
                            // The studio shows the game as it first was, before any of these changes, and with no controls to change it.
                            let span = studio.game_history_shown.borrow().span();
                            let (first, last) = span.expect("something is kept");
                            assert!(last - first > 2.0, "{first} to {last}");
                            let summary = studio.game_summary.label();
                            assert!(summary.starts_with("during "), "{summary}");
                            assert!(summary.ends_with("1 voice"), "{summary}");
                            assert!(studio.keep.is_enabled() && !studio.game_now.is_visible());
                            studio.look_back(Some(first));
                            {
                                let rows = studio.game_rows.borrow();
                                assert!(!rows.tuned);
                                assert!(rows.buses[1].gain_set.is_none());
                                assert_eq!(rows.buses[0].gain.label(), "1.00");
                                assert_eq!(rows.buses[1].gain.label(), "1.00");
                                assert_eq!(rows.parameters[0].label(), "0.250");
                                assert!(rows.buses[1].effects.is_empty());
                            }
                            let said = studio.game_state.label();
                            assert!(
                                said.contains(", as it was ") && said.ends_with(" ago"),
                                "{said}"
                            );
                            assert!(studio.game_now.is_visible());
                            assert_eq!(studio.game_history_shown.borrow().moment, Some(first));
                            studio.tick();
                            let bar = studio.state.label();
                            assert!(
                                bar.starts_with("the game at an earlier moment \u{b7} 1 voice"),
                                "{bar}"
                            );
                            // And then the game as it is now again.
                            studio.game_now.emit_clicked();
                            assert!(studio.game_rows.borrow().tuned);
                            assert!(!studio.game_now.is_visible());
                            assert_eq!(studio.game_history_shown.borrow().moment, None);
                            assert_eq!(studio.game_moment.get(), None);
                            // The game stops saying what it does.
                            // The studio looks for the game again, and no longer shows anything of the game.
                            engine.stop_serving_profile();
                        }
                        37 => {
                            let said = studio.game_state.label();
                            assert!(said.starts_with("No game answers at "), "{said}");
                            assert!(studio.game_rows.borrow().buses.is_empty());
                            // With no game to compare with the description, the list of what differs is empty.
                            assert_eq!(*studio.differs.borrow(), Differs::NoGame);
                            assert!(studio.game_differs.first_child().is_none());
                            assert_eq!(studio.game_totals[1].label(), "");
                            assert_eq!(studio.state.label(), "no game");
                            assert!(
                                studio
                                    .game_loads
                                    .borrow()
                                    .as_ref()
                                    .is_some_and(|loads| loads.is_empty())
                            );
                            // What the game said before it went away is still there to look back at.
                            let span = studio.game_history_shown.borrow().span();
                            let (first, last) = span.expect("something is kept");
                            studio.look_back(Some(last));
                            assert_eq!(studio.game_rows.borrow().buses.len(), 2);
                            let said = studio.game_state.label();
                            assert!(said.ends_with("before its last message"), "{said}");
                            studio.look_back(None);
                            assert!(studio.game_rows.borrow().buses.is_empty());
                            // And it is still there to keep in a file, with a name that says what the file is.
                            // The studio opens this file in the same way as it watches a game.
                            assert!(studio.keep_in(&path.with_file_name("kept")));
                            let kept = path.with_file_name("kept.profiles");
                            assert!(kept.is_file());
                            let told = studio.problem_text.label();
                            assert!(told.starts_with("The history of the game, "), "{told}");
                            assert!(told.ends_with(" is saved in kept.profiles."), "{told}");
                            assert!(studio.open(&kept));
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("game"));
                            assert_eq!(studio.title.label(), "kept.profiles");
                            assert_eq!(studio.subtitle.label(), "history of a game");
                            let said = studio.game_state.label();
                            assert!(said.starts_with("History of a game, "), "{said}");
                            assert!(
                                said.ends_with("from the file kept.profiles: 0 s before its end"),
                                "{said}"
                            );
                            // The state text is still the same after some time, as it is for a past moment of a game that runs.
                            studio.tick();
                            assert_eq!(studio.game_state.label(), said);
                            {
                                // The studio shows the game as it last was, unless another moment was chosen.
                                // The game has the gains that it was given, and there are no controls to change them.
                                let rows = studio.game_rows.borrow();
                                assert!(!rows.tuned);
                                assert_eq!(rows.buses[0].gain.label(), "0.25");
                                assert_eq!(rows.buses[1].gain.label(), "0.50");
                            }
                            assert_eq!(
                                studio.game_history_shown.borrow().span(),
                                Some((first, last))
                            );
                            studio.look_back(Some(first));
                            assert_eq!(studio.game_rows.borrow().buses[1].gain.label(), "1.00");
                            // When a file is not such a file, the studio says so, and what is shown stays.
                            std::fs::write(path.with_file_name("not.profiles"), "Bank()").unwrap();
                            assert!(!studio.open(&path.with_file_name("not.profiles")));
                            let wrong = studio.problem_text.label();
                            assert!(
                                wrong.starts_with("not.profiles: this is not a history of a game"),
                                "{wrong}"
                            );
                            assert_eq!(studio.title.label(), "kept.profiles");
                            // When the studio stops watching the game, the bank is back as it was, with the actions that can be done on it.
                            studio.look_away();
                            assert!(studio.watch.borrow().is_none());
                            assert!(studio.game_loads.borrow().is_none());
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("bank"));
                            assert!(studio.title.label().ends_with(&studio.file_name()));
                            assert!(!studio.unwatch.is_enabled());
                            assert!(studio.reload.is_enabled());
                            // And a description that is opened takes the place of a game that the studio watches.
                            let address = served_at.borrow().clone();
                            studio.look_into(&address);
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("game"));
                            let open = studio.session.borrow().path().unwrap().to_owned();
                            assert!(studio.open(&open));
                            assert!(studio.watch.borrow().is_none());
                            // A description that is asked for later is opened when its sounds are read, and the one that is open stays until then.
                            let first = path.clone();
                            studio.open_later(&first);
                            assert!(studio.reading.borrow().is_some());
                            assert!(studio.title.label().ends_with(&studio.file_name()));
                            assert_ne!(studio.session.borrow().path(), Some(first.as_path()));
                            while studio.reading.borrow().is_some() {
                                std::thread::sleep(Duration::from_millis(2));
                                studio.tick();
                            }
                            assert_eq!(studio.session.borrow().path(), Some(first.as_path()));
                            assert_eq!(studio.title.label(), "bank.ron");
                            assert!(!studio.problem.reveals_child());
                            // A file that is not a description has no sound to read, so the studio says at once what is wrong.
                            let wrong = path.with_file_name("wrong.ron");
                            std::fs::write(&wrong, "Bank(").unwrap();
                            studio.open_later(&wrong);
                            assert!(studio.reading.borrow().is_none());
                            assert!(studio.problem.reveals_child());
                            assert!(studio.problem_bar.has_css_class("problem"));
                            assert!(studio.problem_text.label().starts_with("wrong.ron: "));
                            assert_eq!(studio.title.label(), "bank.ron");
                            studio.problem.set_reveal_child(false);
                            assert!(studio.open(&open));
                            assert_eq!(studio.stack.visible_child_name().as_deref(), Some("bank"));
                            assert!(studio.title.label().ends_with(&studio.file_name()));
                        }
                        38 => {
                            // The form of an event with many sounds keeps them under one line, until the user opens this line.
                            let many = path.with_file_name("many.ron");
                            let sounds: Vec<String> = (0..9)
                                .map(|i| match i {
                                    3 => "Sound(name: \"s3\", file: \"weak.wav\")".to_owned(),
                                    _ => format!("Sound(name: \"s{i}\", file: \"tone.wav\")"),
                                })
                                .collect();
                            let names: Vec<String> = (0..9).map(|i| format!("\"s{i}\"")).collect();
                            let written = format!(
                                "Bank(sounds: [{}], events: [Event(name: \"e\", sounds: [{}])])",
                                sounds.join(", "),
                                names.join(", ")
                            );
                            std::fs::write(&many, written).unwrap();
                            // One of the sounds is ten times weaker than the others.
                            let tone = std::fs::read(path.with_file_name("tone.wav")).unwrap();
                            let mut weak = arioso::parse_wav(&tone).unwrap();
                            weak.samples.iter_mut().for_each(|sample| *sample *= 0.1);
                            let weak = arioso::encode_wav(&weak);
                            std::fs::write(path.with_file_name("weak.wav"), weak).unwrap();
                            assert!(studio.open(&many));
                            let event = Item::Event("e".to_owned());
                            studio.inspect(Some(event.clone()));
                            let shown = |label: &str| {
                                let all = (0..3).map(|column| widget_at(&studio, column, label));
                                all.map(|widget| widget.is_visible()).collect::<Vec<_>>()
                            };
                            let head = |label: &str| {
                                let head = widget_at(&studio, 0, label);
                                head.downcast::<gtk::ToggleButton>().unwrap()
                            };
                            assert_eq!(shown("plays s8"), [false; 3]);
                            assert!(widget_at(&studio, 0, "gain").is_visible());
                            head("9 sounds").set_active(true);
                            assert_eq!(shown("plays s0"), [true; 3]);
                            assert_eq!(shown("plays s8"), [true; 3]);
                            // The strength of each sound is shown when it is read, and the weak sound stands apart.
                            let strength = |sound: usize| studio.strengths.borrow()[sound].label.clone();
                            let apart = || studio.strengths_apart.borrow().as_ref().unwrap().label();
                            for _ in 0..2000 {
                                studio.show_strengths();
                                if !apart().is_empty() {
                                    break;
                                }
                                std::thread::sleep(Duration::from_millis(1));
                            }
                            assert_eq!(apart(), "1 stands apart");
                            assert!(strength(3).label().starts_with("\u{25bc} -"));
                            assert!(!strength(3).has_css_class("dim-label"));
                            let tip = strength(3).tooltip_text().unwrap();
                            assert!(tip.starts_with("20.0 dB weaker than"), "{tip}");
                            assert!(strength(0).label().starts_with('-'));
                            assert!(strength(0).has_css_class("dim-label"));
                            // Only the weak sound has the button that brings it to the level of the others, and this button writes its gain.
                            let level = |sound: usize| {
                                studio.strengths.borrow()[sound].level.is_visible()
                            };
                            assert_eq!((level(3), level(0)), (true, false));
                            let gains = || {
                                let session = studio.session.borrow();
                                let sounds = &session.bank().unwrap().sounds;
                                (sounds[3].gain, sounds[0].gain)
                            };
                            studio.level(0);
                            assert_eq!(gains(), (1.0, 1.0));
                            let press = studio.strengths.borrow()[3].level.clone();
                            press.emit_clicked();
                            // The button does its work when the window has nothing else to do.
                            for _ in 0..1000 {
                                if gains() != (1.0, 1.0) {
                                    break;
                                }
                                glib::MainContext::default().iteration(false);
                            }
                            let (weak, other) = gains();
                            assert!((weak - 10.0).abs() < 0.02 && other == 1.0, "{weak}");
                            assert_eq!(apart(), "");
                            assert_eq!(strength(3).label(), strength(0).label());
                            assert!(!level(3));
                            // The form of the sound says both levels.
                            studio.inspect(Some(Item::Sound("s3".to_owned())));
                            studio.show_shapes();
                            let facts = studio.shapes.borrow()[0].facts.label();
                            assert!(
                                facts.ends_with("loudest level -26.0 dB, -6.0 dB with the gain"),
                                "{facts}"
                            );
                            // One step back is enough to undo it.
                            assert!(studio.session.borrow_mut().undo().unwrap());
                            studio.changed(false);
                            assert_eq!(gains(), (1.0, 1.0));
                            studio.inspect(Some(event.clone()));
                            head("9 sounds").set_active(true);
                            // The button of a sound plays this sound.
                            let hear = widget_at(&studio, 0, "plays s8").last_child().unwrap();
                            hear.downcast::<gtk::Button>().unwrap().emit_clicked();
                            studio.session.borrow_mut().advance(0.05);
                            let playing = studio.session.borrow().levels().sounds;
                            assert_eq!(playing, [0, 0, 0, 0, 0, 0, 0, 0, 1]);
                            studio.session.borrow().stop_all();
                            // The list stays open when a sound is removed from it, and it is closed in the form of another thing.
                            let gone = studio.editing.borrow().as_ref().unwrap().1.entries
                                [line(&studio, "plays s0")]
                            .gone
                            .clone()
                            .unwrap();
                            // The user stays at the place of the sound that was removed.
                            assert!(widget_at(&studio, 2, "plays s4").grab_focus());
                            assert_eq!(studio.focused_in_form(), Some((2, 6)));
                            for edit in &gone.edits {
                                studio.session.borrow_mut().edit(edit).unwrap();
                            }
                            studio.changed(true);
                            assert!(head("8 sounds").is_active());
                            assert_eq!(studio.focused_in_form(), Some((2, 6)));
                            assert!(widget_at(&studio, 2, "plays s5").is_focus());
                            assert_eq!(shown("plays s8"), [true; 3]);
                            head("8 sounds").set_active(false);
                            assert_eq!(shown("plays s8"), [false; 3]);
                            studio.inspect(None);
                            // Sound files are dropped onto the window of the first bank.
                            assert!(studio.open(&path));
                            // With a second source on the plan, the bank of this step has events to play from it.
                            studio.add_source.emit_clicked();
                            assert_eq!(studio.space().sources.len(), 2);
                            // The button of an event says the source that the event is played from, and each press goes to the next source.
                            studio.session.borrow_mut().set_source_of(0, Some(0));
                            studio.show_places(&studio.session.borrow());
                            let (_, place, number) = studio.places.borrow()[0].clone();
                            let from = || studio.session.borrow().source_of(0).unwrap();
                            assert!(place.is_active() && number.is_visible());
                            assert_eq!(number.label(), "1");
                            place.emit_clicked();
                            assert_eq!(from(), Some(1));
                            assert!(place.is_active() && number.is_visible());
                            assert_eq!(number.label(), "2");
                            place.emit_clicked();
                            assert_eq!(from(), None);
                            assert!(!place.is_active() && !number.is_visible());
                            assert!(place.has_css_class("dim-label"));
                            place.emit_clicked();
                            assert_eq!(from(), Some(0));
                            assert!(place.is_active() && !place.has_css_class("dim-label"));
                            place.emit_clicked();
                            assert_eq!(from(), Some(1));
                            // The chosen source is removed: its event is played from the first source, and the button says so with no number.
                            studio.remove_source.emit_clicked();
                            assert_eq!(studio.space().sources.len(), 1);
                            assert_eq!(from(), Some(0));
                            assert!(place.is_active() && !number.is_visible());
                            let folder = path.parent().unwrap();
                            std::fs::create_dir_all(folder.join("drop")).unwrap();
                            for name in ["hit_1.wav", "hit_2.wav", "alone.wav"] {
                                std::fs::copy(
                                    folder.join("tone.wav"),
                                    folder.join("drop").join(name),
                                )
                                .unwrap();
                            }
                            std::fs::write(folder.join("drop/notes.txt"), "not a sound").unwrap();
                            let dropped = |names: &[&str]| -> Vec<PathBuf> {
                                names
                                    .iter()
                                    .map(|name| folder.join("drop").join(name))
                                    .collect()
                            };
                            // Files that are not sounds are left out, and the studio says so.
                            studio.dropped(&dropped(&["notes.txt"]), &Onto::Bank);
                            assert_eq!(
                                studio.problem_text.label(),
                                "None of these files is a sound file (.wav or .ogg)."
                            );
                            // Anywhere on the window: the file becomes a sound, and the other file is left out.
                            studio.dropped(&dropped(&["alone.wav", "notes.txt"]), &Onto::Bank);
                            assert!(
                                text().contains("Sound(name: \"alone\", file: \"drop/alone.wav\")")
                            );
                            assert_eq!(
                                studio.problem_text.label(),
                                "1 file was left out, because it is not a sound file."
                            );
                            // Each place of the window that takes files takes them as files that are dropped there do.
                            let place = |widget: &gtk::Widget| -> gtk::DropTarget {
                                let all = widget.observe_controllers();
                                let found = (0..all.n_items())
                                    .filter_map(|at| {
                                        all.item(at)?.downcast::<gtk::DropTarget>().ok()
                                    })
                                    .next();
                                found.expect("this place takes the files that are dropped onto it")
                            };
                            let drop = |onto: &gtk::DropTarget, names: &[&str]| {
                                let files: Vec<gio::File> =
                                    dropped(names).iter().map(gio::File::for_path).collect();
                                // (The signal carries the list of the files inside a value.)
                                let list = gdk::FileList::from_array(&files).to_value();
                                let list = glib::value::BoxedValue(list);
                                assert!(onto.emit_by_name::<bool>("drop", &[&list, &0f64, &0f64]));
                            };
                            let (_, rows) = list_in(&studio.events).expect("the events are listed");
                            let near = studio
                                .session
                                .borrow()
                                .model()
                                .unwrap()
                                .events
                                .iter()
                                .position(|event| event.name == "near")
                                .unwrap();
                            // Onto the list of the events, and then onto the event near: this is done a moment later.
                            drop(
                                &place(studio.events.upcast_ref()),
                                &["hit_1.wav", "hit_2.wav"],
                            );
                            drop(&place(rows[near].upcast_ref()), &["hit_1.wav"]);
                            assert!(place(studio.window.upcast_ref()).is::<gtk::DropTarget>());
                            assert!(!text().contains("hit_1"));

                            // The studio records what it plays: the button is on, and it shows the length of what is recorded.
                            assert!(!studio.recorded.is_visible());
                            studio.record.set_active(true);
                            assert_eq!(studio.session.borrow().recorded(), Some(0.0));
                            assert!(studio.recorded.is_visible());
                            assert_eq!(studio.recorded.label(), "0:00");
                            assert!(studio.record.has_css_class("destructive-action"));
                            // The event is played from a source that is at the place of the listener, so that it is heard.
                            studio.passes.set_active(false);
                            studio.put_source(studio.space().listener);
                            studio.session.borrow_mut().set_source_of(near, Some(0));
                            assert!(studio.session.borrow().play_named("near"));
                        }
                        39 => {
                            // Time passed, and the event was recorded.
                            let recorded = studio.session.borrow().recorded();
                            assert!(recorded.is_some_and(|seconds| seconds > 0.02), "{recorded:?}");
                            // The action stops the recording, as the button does: what was recorded waits for a file, and the studio asks for this file.
                            let windows = gtk::Window::list_toplevels().len();
                            gio::prelude::ActionGroupExt::activate_action(&studio.window, "record", None);
                            assert!(!studio.record.is_active());
                            assert!(!studio.recorded.is_visible());
                            assert!(!studio.record.has_css_class("destructive-action"));
                            assert_eq!(studio.session.borrow().recorded(), None);
                            assert!(studio.take.borrow().is_some());
                            assert_eq!(gtk::Window::list_toplevels().len(), windows + 1);
                            // It is written to the file that is chosen, which gets the ending of a WAV file when it has none.
                            let folder = path.parent().unwrap();
                            assert!(studio.write_take_in(&folder.join("take")));
                            let written = std::fs::read(folder.join("take.wav")).unwrap();
                            let clip = arioso::parse_wav(&written).unwrap();
                            assert_eq!(clip.channels, 2);
                            let loudest = clip.samples.iter().fold(0f32, |most, one| most.max(one.abs()));
                            assert!(loudest > 0.01, "{loudest}");
                            let said = studio.problem_text.label();
                            assert!(said.starts_with("take.wav holds what was recorded: 0."), "{said}");
                            assert!(said.ends_with(" seconds."), "{said}");
                            // There is nothing more to write after that.
                            assert!(studio.take.borrow().is_none());
                            assert!(!studio.write_take_in(&folder.join("take.wav")));
                            // A file that cannot be written is said.
                            studio.record.set_active(true);
                            assert!(studio.end_recording());
                            assert!(!studio.end_recording());
                            assert!(!studio.write_take_in(&folder.join("no/such/take.wav")));
                            let said = studio.problem_text.label();
                            assert!(said.starts_with("Cannot write take.wav: "), "{said}");
                            // A recording that is as long as it can be stops by itself, and the studio says so.
                            studio.record.set_active(true);
                            studio.session.borrow_mut().record_no_longer_than(0);
                            studio.tick();
                            assert!(!studio.record.is_active());
                            assert_eq!(studio.session.borrow().recorded(), None);
                            assert!(studio.take.take().is_some());
                            assert_eq!(
                                studio.problem_text.label(),
                                "The recording stopped by itself: it is 10 minutes long, and this is the longest."
                            );
                            // The action starts a recording too.
                            gio::prelude::ActionGroupExt::activate_action(&studio.window, "record", None);
                            assert!(studio.record.is_active());
                            assert!(studio.session.borrow().recorded().is_some());
                            assert!(studio.end_recording());
                            studio.take.replace(None);
                            // The questions about where to write are closed, and nothing is said, because nothing waits to be written.
                            studio.tell("nothing");
                            for one in gtk::Window::list_toplevels() {
                                let asking = one.downcast::<gtk::Window>().ok();
                                if let Some(asking) = asking.filter(|one| *one != studio.window) {
                                    asking.close();
                                }
                            }
                            // The two files are sounds, one new event plays both of them, and the event near plays the first of them too, with no other sound made for it.
                            assert!(
                                text().contains("Sound(name: \"hit_1\", file: \"drop/hit_1.wav\")")
                            );
                            assert!(
                                text().contains(
                                    "Event(name: \"hit\", sounds: [\"hit_1\", \"hit_2\"])"
                                ),
                                "{}",
                                text()
                            );
                            assert_eq!(text().matches("file: \"drop/hit_1.wav\"").count(), 1);
                            let session = studio.session.borrow();
                            let bank = session.bank().unwrap();
                            let near = bank
                                .events
                                .iter()
                                .find(|event| event.name == "near")
                                .unwrap();
                            assert_eq!(near.sounds.last().map(String::as_str), Some("hit_1"));
                            drop(session);
                            // The form shows the event that the files were last dropped onto.
                            assert_eq!(studio.inspector_title.label(), "Event near");
                            // One description that is dropped is opened, after the studio asks about what is not saved.
                            assert!(studio.session.borrow().is_modified());
                            studio.session.borrow_mut().save().unwrap();
                            let other = path.with_file_name("new.ron");
                            studio.dropped(std::slice::from_ref(&other), &Onto::Events);
                            while studio.reading.borrow().is_some() {
                                std::thread::sleep(Duration::from_millis(2));
                                studio.tick();
                            }
                            assert_eq!(studio.session.borrow().path(), Some(other.as_path()));
                            // The bar at the bottom shows the engine of the studio again.
                            let state = studio.state.label();
                            assert!(state.starts_with("no output device"), "{state}");
                            done.set(true);
                            studio.window.close();
                            app.quit();
                            return glib::ControlFlow::Break;
                        }
                        _ => unreachable!(),
                    }
                    stepped.set(Instant::now());
                    glib::ControlFlow::Continue
                });
            }
        });
        app.run_with_args::<&str>(&[]);
        assert!(done.get(), "the window was not worked to the end");
    }
}
