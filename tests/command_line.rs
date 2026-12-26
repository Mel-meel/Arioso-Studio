// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! Tests of `arioso-studio` as it is started.
//! The tests check what `arioso-studio` says about how to use it, and they open no window.
//! This is all that the tests can ask of `arioso-studio` on a machine that may have no screen.
//! One more test opens the window, and it runs only when it is asked for, on a machine that has a display.

use std::process::{Command, Output};

use arioso_studio::options::usage;

/// Runs the studio in English, whatever the language of this machine is.
fn run(arguments: &[&str]) -> Output {
    run_with(arguments, &[("LC_ALL", "C.UTF-8")])
}

/// Runs the studio with these variables, and without the other variables that choose a language.
fn run_with(arguments: &[&str], variables: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_arioso-studio"))
        .args(arguments)
        .env_remove("LANGUAGE")
        .env_remove("LC_ALL")
        .env_remove("LC_MESSAGES")
        .env_remove("LANG")
        .envs(variables.iter().copied())
        .output()
        .expect("the studio runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("text")
}

#[test]
fn asked_how_it_is_used_it_says_so_and_opens_nothing() {
    for asked in [&["--help"][..], &["-h"], &["demo.ron", "--help"]] {
        let said = run(asked);
        assert!(said.status.success(), "{asked:?}");
        assert_eq!(text(&said.stdout), usage());
        assert_eq!(text(&said.stderr), "");
    }
    // Every option that the program accepts is an option that the program tells about.
    for option in [
        "--new",
        "--volume",
        "--silent",
        "--light",
        "--language",
        "--play",
        "--hear",
        "--pause",
        "--mute",
        "--solo",
        "--find",
        "--at",
        "--passing",
        "--edit",
        "--watch",
        "--screenshot",
        "--after",
        "--help",
    ] {
        assert!(usage().contains(option), "{option}");
    }
}

#[test]
fn started_wrong_it_says_what_is_wrong_and_how_it_is_used() {
    let all = [
        (&["--what"][..], "--what is not a known option"),
        (&["a.ron", "b.ron"], "give only one description file"),
        (
            &["--volume", "11"],
            "11 is not a valid volume: give a number from 0 to 1",
        ),
        (&["--play"], "--play needs a value after it"),
        (
            &["--watch", "there"],
            "there is not the address of a game: give a machine and a port, for example \
             127.0.0.1:7979",
        ),
        (&["--new"], "--new needs the name of the file to create"),
        (&["--play", "music"], "--play needs a description file"),
        (
            &["--language", "xx"],
            "xx is not a language that the studio speaks: give en, fr",
        ),
    ];
    for (line, wrong) in all {
        let said = run(line);
        assert_eq!(said.status.code(), Some(2), "{line:?}");
        assert_eq!(text(&said.stdout), "");
        assert_eq!(
            text(&said.stderr),
            format!("arioso-studio: {wrong}\n\n{}", usage())
        );
    }
}

#[test]
fn it_speaks_the_language_of_the_system_or_the_language_that_is_asked_for() {
    let (english, french) = ("usage: arioso-studio", "utilisation\u{a0}: arioso-studio");
    let french_system = [("LANG", "fr_FR.UTF-8")];
    let all = [
        (&["--help"][..], &french_system[..], french),
        (&["--help"], &[("LANG", "de_DE.UTF-8")], english),
        (&["--help"], &[], english),
        (&["--help", "--language", "en"], &french_system, english),
        (&["--language", "fr", "--help"], &[], french),
    ];
    for (line, variables, start) in all {
        let said = run_with(line, variables);
        assert!(said.status.success(), "{line:?}");
        assert!(
            text(&said.stdout).starts_with(start),
            "{line:?} {variables:?}"
        );
    }
    // What is wrong is said in this language too.
    let said = run_with(&["--volume", "11"], &french_system);
    let said = text(&said.stderr);
    assert!(
        said.starts_with("arioso-studio: 11 n’est pas un volume valable"),
        "{said}"
    );
}

/// A bank with a sound is read by other threads, and what the options ask for comes after that.
#[test]
#[ignore = "needs a display"]
fn started_with_a_bank_it_plays_and_records_when_the_sounds_are_read() {
    let folder = std::env::temp_dir().join(format!("arioso-studio-{}-read", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = |name: &str| folder.join(name).to_string_lossy().into_owned();
    let tone = arioso::encode_wav(&arioso::Clip {
        samples: (0..8000).map(|i| (i as f32 * 0.3).sin() * 0.5).collect(),
        sample_rate: 8000,
        channels: 1,
    });
    std::fs::write(path("tone.wav"), tone).unwrap();
    let written = r#"Bank(
        sounds: [Sound(name: "tone", file: "tone.wav")],
        events: [Event(name: "hum", sounds: ["tone"], looping: true)],
    )"#;
    let (bank, take) = (path("bank.ron"), path("take.wav"));
    std::fs::write(&bank, written).unwrap();
    let line = [
        "--silent", "--play", "hum", "--record", &take, "--after", "0.4", &bank,
    ];
    let out = run(&line);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let recorded = arioso::parse_wav(&std::fs::read(&take).unwrap()).unwrap();
    let loudest = recorded
        .samples
        .iter()
        .fold(0.0_f32, |most, s| most.max(s.abs()));
    assert!(loudest > 0.2, "{loudest}");
    // A bank that cannot be opened is said, and the program still leaves when it was asked to.
    std::fs::write(path("tone.wav"), "not a sound").unwrap();
    let window = path("window.png");
    let out = run(&["--silent", "--screenshot", &window, "--after", "0.2", &bank]);
    assert!(text(&out.stderr).contains("bank.ron: "));
    assert!(std::fs::read(&window).unwrap().starts_with(b"\x89PNG"));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The whole program is started, as a user starts it, and it does what its options say.
/// No other test goes through the code that starts the application.
#[test]
#[ignore = "needs a display"]
fn started_with_a_new_bank_it_shows_its_window_writes_what_was_asked_and_leaves() {
    let folder = std::env::temp_dir().join(format!("arioso-studio-{}-started", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = |name: &str| folder.join(name).to_string_lossy().into_owned();
    let (bank, window, take) = (path("bank.ron"), path("window.png"), path("take.wav"));
    let out = run(&[
        "--silent",
        "--new",
        &bank,
        "--record",
        &take,
        "--screenshot",
        &window,
        "--after",
        "0.4",
    ]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    // The new bank is written, the window is drawn, and what the studio played is recorded: silence, because nothing plays.
    assert!(std::fs::read_to_string(&bank).unwrap().contains("Bank("));
    let drawn = std::fs::read(&window).unwrap();
    assert!(drawn.starts_with(b"\x89PNG"), "{} bytes", drawn.len());
    let recorded = std::fs::read(&take).unwrap();
    assert!(
        recorded.starts_with(b"RIFF") && recorded.len() > 44,
        "{} bytes",
        recorded.len()
    );
    assert!(recorded[44..].iter().all(|byte| *byte == 0));
    std::fs::remove_dir_all(&folder).unwrap();
}
