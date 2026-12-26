// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module holds a take: what the studio played while it recorded.
//! A take keeps its sound in memory, and writes it as a WAV file when it is asked to.
//! The file is in 16-bit PCM with two channels, which every program that plays sound can read.
//! This module holds numbers only.
//! The session makes the sound (see [`crate::session::Session::start_recording`]).

use std::io::{self, Write};
use std::path::Path;

use crate::say;

/// The number of channels of a take: left and right.
pub const CHANNELS: u16 = 2;

/// The longest take, in seconds.
/// A take is kept in memory, and ten minutes of it take about 115 megabytes at 48 000 frames per second.
pub const LONGEST: u32 = 600;

/// What the studio played while it recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Take {
    /// The sound, left and right in turn, as a 16-bit file holds it.
    samples: Vec<i16>,
    /// The number of frames in each second.
    rate: u32,
    /// The longest that the take can be, in seconds.
    longest: u32,
}

impl Take {
    /// Starts a take with no sound in it, at `rate` frames per second.
    /// The take can be as long as [`LONGEST`].
    pub fn new(rate: u32) -> Self {
        Self::lasting(rate, LONGEST)
    }

    /// Starts a take that can be `longest` seconds long, and no longer.
    pub fn lasting(rate: u32, longest: u32) -> Self {
        Self {
            samples: Vec::new(),
            rate: rate.max(1),
            longest,
        }
    }

    /// Returns the largest number of samples that a take holds.
    fn most(&self) -> usize {
        self.rate as usize * self.longest as usize * usize::from(CHANNELS)
    }

    /// Adds `sound` at the end of the take: left and right in turn, where 1 is full scale.
    /// A sample beyond full scale is brought back to full scale, and a sample that is not a number becomes silence, as in a file that `arioso` writes.
    /// What does not fit in the longest take is left out (see [`Take::is_full`]).
    pub fn add(&mut self, sound: &[f32]) {
        let room = self.most().saturating_sub(self.samples.len());
        let sound = &sound[..sound.len().min(room)];
        // `as` converts a number to the nearest number that an `i16` can hold, and a NaN to 0.
        let levels = sound.iter().map(|sample| (sample * 32768.0).round() as i16);
        self.samples.extend(levels);
    }

    /// Tells whether the take is as long as a take can be, so that nothing more is added to it.
    pub fn is_full(&self) -> bool {
        self.samples.len() >= self.most()
    }

    /// Returns the number of frames in each second of the take.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Returns the number of frames of the take: one frame is one sample for the left and one sample for the right.
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(CHANNELS)
    }

    /// Returns the length of the take in seconds.
    pub fn seconds(&self) -> f32 {
        (self.frames() as f64 / f64::from(self.rate)) as f32
    }

    /// Returns the loudest level of the take, where 1 is full scale.
    pub fn loudest(&self) -> f32 {
        let loudest = self.samples.iter().map(|level| level.unsigned_abs()).max();
        f32::from(loudest.unwrap_or(0)) / 32768.0
    }

    /// Writes the take as a WAV file into `file`.
    pub fn write_to(&self, mut file: impl Write) -> io::Result<()> {
        let data = (self.samples.len() * 2) as u32;
        let block = CHANNELS * 2;
        file.write_all(b"RIFF")?;
        file.write_all(&(36 + data).to_le_bytes())?;
        file.write_all(b"WAVE")?;
        file.write_all(b"fmt ")?;
        file.write_all(&16u32.to_le_bytes())?;
        // PCM.
        file.write_all(&1u16.to_le_bytes())?;
        file.write_all(&CHANNELS.to_le_bytes())?;
        file.write_all(&self.rate.to_le_bytes())?;
        file.write_all(&(self.rate * u32::from(block)).to_le_bytes())?;
        file.write_all(&block.to_le_bytes())?;
        file.write_all(&16u16.to_le_bytes())?;
        file.write_all(b"data")?;
        file.write_all(&data.to_le_bytes())?;
        for level in &self.samples {
            file.write_all(&level.to_le_bytes())?;
        }
        file.flush()
    }

    /// Writes the take as a WAV file at `path`, in place of a file that is there.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        self.write_to(io::BufWriter::new(std::fs::File::create(path)?))
    }

    /// Returns the length of the take in words.
    pub fn said(&self) -> String {
        let seconds = self.seconds();
        if seconds < 60.0 {
            return say!("{seconds:.1} seconds", seconds);
        }
        let whole = seconds.round() as u32;
        say!(
            "{minutes} minutes and {seconds} seconds",
            minutes = whole / 60,
            seconds = whole % 60
        )
    }
}

/// Returns a time in seconds as a clock shows it: minutes, then seconds in two digits.
pub fn clock(seconds: f32) -> String {
    let whole = if seconds.is_finite() {
        seconds.max(0.0) as u32
    } else {
        0
    };
    format!("{}:{:02}", whole / 60, whole % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use arioso::{Clip, encode_wav};

    #[test]
    fn a_take_is_written_as_the_library_writes_a_sound() {
        let sound = vec![
            0.0,
            0.5,
            -0.25,
            1.0,
            -1.0,
            3.0,
            -7.0,
            f32::NAN,
            1.0 / 32768.0,
            -1.0 / 32768.0,
            0.123_456,
            f32::INFINITY,
        ];
        let mut take = Take::new(48_000);
        // The sound comes in several parts, as a session gives it.
        take.add(&sound[..4]);
        take.add(&[]);
        take.add(&sound[4..]);
        assert_eq!(take.frames(), 6);
        assert_eq!(take.rate(), 48_000);
        let mut written = Vec::new();
        take.write_to(&mut written).unwrap();
        // The file is the file that `arioso` writes for the same sound, byte for byte.
        let clip = Clip {
            samples: sound,
            sample_rate: 48_000,
            channels: 2,
        };
        assert_eq!(written, encode_wav(&clip));
        // So `arioso` reads back what was recorded, to the nearest level of a 16-bit file.
        let read = arioso::parse_wav(&written).unwrap();
        assert_eq!((read.sample_rate, read.channels), (48_000, 2));
        assert_eq!(
            read.samples[..5],
            [0.0, 0.5, -0.25, 32767.0 / 32768.0, -1.0]
        );
        // The loudest level is full scale here.
        assert_eq!(take.loudest(), 1.0);
        assert_eq!(Take::new(8000).loudest(), 0.0);

        // On disk too.
        let folder =
            std::env::temp_dir().join(format!("arioso-studio-{}-take", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("take.wav");
        take.write(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), written);
        // A file that is there is replaced.
        Take::new(48_000).write(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap().len(), 44);
        assert!(take.write(&folder.join("no/such/folder.wav")).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_take_has_a_length_and_a_longest_length() {
        let mut take = Take::new(1000);
        assert_eq!((take.frames(), take.seconds()), (0, 0.0));
        assert_eq!(take.said(), "0.0 seconds");
        take.add(&vec![0.25; 2 * 1500]);
        assert_eq!((take.frames(), take.seconds()), (1500, 1.5));
        assert_eq!(take.said(), "1.5 seconds");
        assert!(!take.is_full());
        take.add(&vec![0.25; 2 * 1000 * 90]);
        assert_eq!(take.said(), "1 minutes and 32 seconds");
        // A take stops at its longest length: what does not fit is left out.
        take.add(&vec![0.5; 2 * 1000 * 600]);
        assert!(take.is_full());
        assert_eq!(take.frames(), 1000 * LONGEST as usize);
        assert_eq!(take.seconds(), 600.0);
        assert_eq!(take.said(), "10 minutes and 0 seconds");
        take.add(&[0.5, 0.5]);
        assert_eq!(take.frames(), 600_000);
        // A take can be given a shorter longest length.
        let mut short = Take::lasting(1000, 2);
        short.add(&vec![0.5; 2 * 1000 * 3]);
        assert!(short.is_full());
        assert_eq!(short.seconds(), 2.0);
        // A rate of zero is not a rate.
        assert_eq!(Take::new(0).rate(), 1);

        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(7.9), "0:07");
        assert_eq!(clock(75.2), "1:15");
        assert_eq!(clock(600.0), "10:00");
        assert_eq!(clock(-3.0), "0:00");
        assert_eq!(clock(f32::NAN), "0:00");
    }
}
