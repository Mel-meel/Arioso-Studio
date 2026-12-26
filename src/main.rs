// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! `arioso-studio`: see the documentation of the crate, or use `--help`.

use arioso_studio::language;
use arioso_studio::options::{Asked, Options, language_asked, usage};
use gtk::glib::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let asked = language_asked(&arguments);
    if let Some(code) = asked {
        // GTK has texts of its own, for example in the window that chooses a file, and it takes their language from this variable.
        // SAFETY: the program has only this thread here, so nothing else reads the environment at the same time.
        unsafe { std::env::set_var("LANGUAGE", code) };
    }
    language::start(
        asked.unwrap_or_else(|| language::of_the_system(|name| std::env::var(name).ok())),
    );
    match Options::parse(arguments) {
        Ok(Asked::Run(options)) => arioso_studio::ui::run(options),
        Ok(Asked::Help) => {
            print!("{}", usage());
            ExitCode::SUCCESS
        }
        Err(wrong) => {
            eprint!("arioso-studio: {wrong}\n\n{}", usage());
            ExitCode::from(2)
        }
    }
}
