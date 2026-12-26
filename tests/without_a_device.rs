// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! Tests a session of the studio on a machine with no output device.
//! The session continues in the same way, nobody hears it, and nobody tells it that time passes.
//!
//! The test runs in a process of its own.
//! The sound system of that process is told that it has nothing, with an ALSA configuration that has nothing in it.
//! So the test does not even look at a device of the machine that the tests run on, whatever that machine has.
//! This is the only way to run the test, and this is why the test runs only where the sound system is ALSA.

#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use arioso::{Clip, encode_wav};
use arioso_studio::session::Session;

/// The name that tells the process with no device that it is that process.
const NO_DEVICE: &str = "ARIOSO_STUDIO_TEST_WITHOUT_A_DEVICE";

/// What the process says when it has gone through all of the test.
const DONE: &str = "went on unheard, to the end";

/// Makes a folder for this test only.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("arioso-studio-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn a_session_with_no_device_goes_on_unheard() {
    let folder = folder("no-device");
    let nothing = folder.join("alsa.conf");
    std::fs::write(&nothing, "").unwrap();
    let this = std::env::current_exe().unwrap();
    let said = Command::new(this)
        .args(["--ignored", "--exact", "in_a_process_with_no_device"])
        .arg("--nocapture")
        .env("ALSA_CONFIG_PATH", &nothing)
        .env(NO_DEVICE, "1")
        .output()
        .unwrap();
    let (out, err) = (
        String::from_utf8_lossy(&said.stdout),
        String::from_utf8_lossy(&said.stderr),
    );
    assert!(said.status.success(), "{out}\n{err}");
    assert!(out.contains(DONE) || err.contains(DONE), "{out}\n{err}");
}

/// This is what the test above runs in a process of its own.
/// When this test is asked for directly, it does nothing.
/// This happens, for example, when someone runs every test that is left out unless it is asked for.
/// The reason is that the machine may have a device, and this test has no right to play a sound on that device.
#[test]
#[ignore = "run by the test above, in a process that has no device"]
fn in_a_process_with_no_device() {
    if std::env::var_os(NO_DEVICE).is_none() {
        return;
    }
    let folder = folder("no-device-bank");
    let tone = encode_wav(&Clip {
        samples: (0..12_000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect(),
        sample_rate: 48_000,
        channels: 1,
    });
    std::fs::write(folder.join("tone.wav"), tone).unwrap();
    let path = folder.join("bank.ron");
    let bank = r#"Bank(
    sounds: [Sound(name: "tone", file: "tone.wav")],
    events: [Event(name: "beep", sounds: ["tone"])],
)"#;
    std::fs::write(&path, bank).unwrap();

    let started = Instant::now();
    let mut session = Session::with_device();
    // There is nothing to wait for when there is no device.
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(!session.is_heard());
    session.open(&path).unwrap();
    assert!(!session.levels().heard_at_all);

    // A sound that is played plays, and it ends when it ends, after a quarter of a second.
    // Nobody says that time passes.
    // The engine takes care of this by itself, as it does with a device.
    session.set_placed(0, false);
    session.play(0);
    session.hear(0);
    let until = |what: &str, done: &dyn Fn(&Session) -> bool| {
        let waited = Instant::now();
        while !done(&session) {
            assert!(waited.elapsed() < Duration::from_secs(10), "never: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    until("both playing", &|session| {
        let levels = session.levels();
        levels.events == [1] && levels.sounds == [1] && levels.voices == 2
    });
    assert_eq!(session.levels().sample_rate, Some(48_000));
    until("both over", &|session| {
        let levels = session.levels();
        levels.events == [0] && levels.sounds == [0] && levels.voices == 0
    });
    assert!(!session.is_heard());
    println!("{DONE}");
}
