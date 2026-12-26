// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! A graphical tool for [`arioso`].
//! With this tool, the user can open the description of a sound bank or start a new description, play its events, move its parameters, watch what the engine does with it, and change it.
//!
//! What the tool has open is a [`session::Session`].
//! [`levels`] holds how levels are shown.
//! [`plan`] holds where the source of the sounds is put.
//! [`curve`] holds how the curve of a parameter is drawn.
//! [`shape`] holds what there is to know about a sound, and the shape of the sound.
//! [`checks`] holds the things of a bank that are probably not wanted.
//! [`search`] holds which lines of the lists the user is looking for.
//! [`built`] holds how a bank is put into the engine so that its sounds are decoded one time only.
//! [`forms`] holds what can be changed in each thing.
//! [`structure`] holds what happens to the description when a thing is added, removed or renamed, and what a new description says.
//! [`language`] holds the language of all the texts that the studio shows.
//! None of these modules knows about a window, and all of them are tested without a window.
//! The window is in [`ui`].

pub mod built;
pub mod checks;
pub mod curve;
pub mod forms;
pub mod language;
pub mod levels;
pub mod options;
pub mod plan;
pub mod search;
pub mod session;
pub mod shape;
pub mod structure;
pub mod take;
pub mod tuned;
pub mod ui;
pub mod watch;
