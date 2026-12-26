// This file is part of Arioso Studio, which is free software under the GNU General Public License, version 3.
// It comes with no warranty.
// If you did not get a copy of the licence with this file, see https://www.gnu.org/licenses/.

//! This module says what there is to know about a sound of a bank: how long it is, how it is recorded, and what its shape is.
//! The shape is what a drawing of the sound shows: how far the sound goes up and down, from its start to its end.
//! To know these things, the module decodes the whole sound, and this takes time for a long sound.
//! So the window asks for a shape away from its own thread (see [`crate::session::Session::shape`]).
//! This module holds numbers only.
//! The window does the drawing.

use std::collections::VecDeque;

use crate::language::tr;
use crate::levels;
use crate::session::size_said;
use crate::{say, say_n};

/// The most parts that a shape is cut into.
/// A drawing is not as wide as this number of pixels, so no drawing needs more parts.
pub const PARTS: usize = 1024;

/// The number of frames that the module looks at together when it reads a sound.
/// The module keeps the lowest value and the highest value of each of these groups, and not the frames themselves.
/// So the shape of a long sound needs little memory while it is made.
const GROUP: usize = 256;

/// The strength of a sound is measured over this many steps, and each step lasts a hundredth of a second.
/// So it is measured over a tenth of a second, which is about the time that an ear needs to hear how loud a short sound is.
const STEPS: usize = 10;

/// The format of the file of a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Wav,
    OggVorbis,
}

impl Format {
    /// Returns the format of a file, from the first bytes of the file.
    /// Returns nothing for a file that is in neither of the two formats that the engine reads.
    pub fn of(data: &[u8]) -> Option<Format> {
        match data.get(..4) {
            Some(b"RIFF") => Some(Format::Wav),
            Some(b"OggS") => Some(Format::OggVorbis),
            _ => None,
        }
    }

    /// Returns the name of the format.
    pub fn said(self) -> &'static str {
        match self {
            Format::Wav => "WAV",
            Format::OggVorbis => "Ogg Vorbis",
        }
    }
}

/// What there is to know about a sound, and the shape of the sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub format: Format,
    /// The size of the file of the sound, in bytes.
    pub bytes: usize,
    pub channels: u16,
    pub sample_rate: u32,
    /// The length of the sound, in frames: one frame holds one value for each channel.
    pub frames: usize,
    /// The sound cut into parts of the same length, from its start to its end.
    /// Each part holds the lowest value and the highest value that the sound has in it, on any channel.
    /// There are no more than [`PARTS`] parts, and fewer for a very short sound.
    pub parts: Vec<(f32, f32)>,
    /// The furthest that the sound goes from zero, up or down.
    /// A value of 1 is the full scale.
    pub loudest: f32,
    /// How strong the sound is where it is the strongest: the root of its mean power over a tenth of a second.
    /// Two sounds are compared better by this than by `loudest`, because one single high value is not heard as a loud sound.
    /// A shorter sound is measured as if silence came after it.
    pub strength: f32,
}

/// The values that the module keeps while it reads a sound.
struct Read {
    channels: usize,
    /// The lowest value and the highest value of each group of frames that is complete.
    groups: Vec<(f32, f32)>,
    /// The same for the group that is not complete yet, and the number of frames that it has.
    now: (f32, f32),
    in_group: usize,
    /// A frame can be cut between two runs of samples, so this counts the samples of the frame that is not complete yet.
    in_frame: usize,
    frames: usize,
    /// The number of samples in one step of the measure of the strength.
    step: usize,
    /// The sum of the squares of the samples of the step that is not complete yet, and the number of these samples.
    power: (f64, usize),
    /// The sums of the last steps that are complete, and the largest sum of [`STEPS`] steps in a row up to now.
    powers: VecDeque<f64>,
    strongest: f64,
}

impl Read {
    fn new(channels: u16, sample_rate: u32) -> Self {
        Read {
            channels: usize::from(channels).max(1),
            groups: Vec::new(),
            now: (0.0, 0.0),
            in_group: 0,
            in_frame: 0,
            frames: 0,
            step: (sample_rate as usize / 100).max(1) * usize::from(channels).max(1),
            power: (0.0, 0),
            powers: VecDeque::with_capacity(STEPS),
            strongest: 0.0,
        }
    }

    /// Ends one step of the measure of the strength.
    fn end_step(&mut self) {
        if self.powers.len() == STEPS {
            self.powers.pop_front();
        }
        self.powers.push_back(self.power.0);
        self.power = (0.0, 0);
        self.strongest = self.strongest.max(self.powers.iter().sum());
    }

    /// Returns the strength of what was read (see [`Shape::strength`]).
    fn strength(&mut self) -> f32 {
        if self.power.1 > 0 {
            self.end_step();
        }
        (self.strongest / (self.step * STEPS) as f64).sqrt() as f32
    }

    /// Takes the next samples of the sound.
    /// A sample that is not a number counts as silence.
    fn take(&mut self, samples: &[f32]) {
        for &sample in samples {
            let sample = if sample.is_finite() { sample } else { 0.0 };
            if self.in_group == 0 && self.in_frame == 0 {
                self.now = (sample, sample);
            } else {
                self.now = (self.now.0.min(sample), self.now.1.max(sample));
            }
            self.power.0 += f64::from(sample) * f64::from(sample);
            self.power.1 += 1;
            if self.power.1 == self.step {
                self.end_step();
            }
            self.in_frame += 1;
            if self.in_frame < self.channels {
                continue;
            }
            self.in_frame = 0;
            self.frames += 1;
            self.in_group += 1;
            if self.in_group == GROUP {
                self.groups.push(self.now);
                self.in_group = 0;
            }
        }
    }

    /// Returns the parts of the shape, and the furthest that the sound goes from zero.
    fn parts(mut self) -> (Vec<(f32, f32)>, f32) {
        if self.in_group > 0 {
            self.groups.push(self.now);
        }
        let groups = self.groups;
        let loudest = groups
            .iter()
            .fold(0.0_f32, |most, &(low, high)| most.max(-low).max(high));
        if groups.len() <= PARTS {
            return (groups, loudest);
        }
        // Each part takes the groups that are in its share of the sound.
        let parts = (0..PARTS)
            .map(|part| {
                let from = part * groups.len() / PARTS;
                let to = ((part + 1) * groups.len() / PARTS).max(from + 1);
                groups[from..to]
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |all, &(low, high)| {
                        (all.0.min(low), all.1.max(high))
                    })
            })
            .collect();
        (parts, loudest)
    }
}

impl Shape {
    /// Reads the file of a sound, and returns what there is to know about the sound.
    /// `data` holds the bytes of the file.
    /// The function decodes the whole sound, so it takes time for a long sound.
    /// The error says what is wrong with the file, in words.
    pub fn of(data: &[u8]) -> Result<Shape, String> {
        let format = Format::of(data)
            .ok_or_else(|| tr("this is not a WAV file or an Ogg Vorbis file").to_owned())?;
        let (channels, sample_rate, mut read) = match format {
            Format::Wav => {
                let clip = arioso::parse_wav(data).map_err(|error| error.to_string())?;
                let mut read = Read::new(clip.channels, clip.sample_rate);
                read.take(&clip.samples);
                (clip.channels, clip.sample_rate, read)
            }
            // An Ogg Vorbis file is decoded one small part at a time, so a long piece of music is never in memory as a whole.
            Format::OggVorbis => {
                let mut decoder =
                    arioso::open_ogg_vorbis(data).map_err(|error| error.to_string())?;
                let mut read = Read::new(decoder.channels(), decoder.sample_rate());
                while let Some(samples) =
                    decoder.next_frames().map_err(|error| error.to_string())?
                {
                    read.take(&samples);
                }
                (decoder.channels(), decoder.sample_rate(), read)
            }
        };
        let frames = read.frames;
        let strength = read.strength();
        let (parts, loudest) = read.parts();
        Ok(Shape {
            format,
            bytes: data.len(),
            channels,
            sample_rate,
            frames,
            parts,
            loudest,
            strength,
        })
    }

    /// Returns the length of the sound, in seconds.
    pub fn seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames as f64 / f64::from(self.sample_rate)
        }
    }

    /// Returns the facts about the sound in one line: its format, its length, its channels, its rate, and the size of its file.
    pub fn said(&self) -> String {
        let channels = say_n!("{n} channel", "{n} channels", n = self.channels);
        [
            self.format.said().to_owned(),
            lasted(self.seconds()),
            channels,
            say!("{rate} Hz", rate = self.sample_rate),
            size_said(self.bytes),
        ]
        .join(", ")
    }

    /// Returns the loudest level of the sound as it is written, for example `-6.0 dB`.
    /// A sound that reaches the full scale is at 0 dB.
    pub fn loudest_said(&self) -> String {
        levels::written(levels::decibels(self.loudest))
    }

    /// Returns the shape for a drawing that is `width` pixels wide: the lowest value and the highest value of the sound for each pixel, from left to right.
    /// Returns nothing for a drawing with no width, and for a sound with no frames.
    pub fn columns(&self, width: usize) -> Vec<(f32, f32)> {
        let parts = self.parts.len();
        if parts == 0 {
            return Vec::new();
        }
        (0..width)
            .map(|column| {
                // A column of a narrow drawing covers several parts, and a column of a wide drawing shows a part that its neighbours show too.
                let from = column * parts / width;
                let to = ((column + 1) * parts / width).clamp(from + 1, parts);
                self.parts[from..to]
                    .iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |all, &(low, high)| {
                        (all.0.min(low), all.1.max(high))
                    })
            })
            .collect()
    }
}

/// Returns the length of a sound as it is written: `0.25 s`, `12.3 s`, `2 min 05 s`, `1 h 02 min`.
/// A short sound is written with more digits, because a few hundredths of a second count for it.
pub fn lasted(seconds: f64) -> String {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    if seconds < 9.995 {
        return say!("{seconds:.2} s", seconds);
    }
    if seconds < 59.95 {
        return say!("{seconds:.1} s", seconds);
    }
    let whole = seconds.round() as u64;
    match (whole / 3600, whole / 60 % 60, whole % 60) {
        (0, minutes, seconds) => say!("{minutes} min {seconds:02} s", minutes, seconds),
        (hours, minutes, _) => say!("{hours} h {minutes:02} min", hours, minutes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arioso::{Clip, encode_wav};

    /// A WAV file with these samples, for this number of channels, at 8000 frames per second.
    fn wav(samples: Vec<f32>, channels: u16) -> Vec<u8> {
        encode_wav(&Clip {
            samples,
            sample_rate: 8000,
            channels,
        })
    }

    #[test]
    fn the_facts_of_a_sound_are_read_from_its_file() {
        // One second, with one channel: a tone at half of the full scale.
        let tone: Vec<f32> = (0..8000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let file = wav(tone, 1);
        let shape = Shape::of(&file).unwrap();
        assert_eq!(shape.format, Format::Wav);
        assert_eq!(shape.bytes, file.len());
        assert_eq!(
            (shape.channels, shape.sample_rate, shape.frames),
            (1, 8000, 8000)
        );
        assert_eq!(shape.seconds(), 1.0);
        assert!((shape.loudest - 0.5).abs() < 0.001, "{}", shape.loudest);
        assert_eq!(shape.said(), "WAV, 1.00 s, 1 channel, 8000 Hz, 16.0 kB");
        assert_eq!(shape.loudest_said(), "-6.0 dB");
        // 8000 frames make 32 groups of 256 frames, with 64 frames in the last group.
        assert_eq!(shape.parts.len(), 32);
        // (The last group is too short to hold a whole wave of the tone.)
        for &(low, high) in &shape.parts[..31] {
            assert!((-0.5001..-0.45).contains(&low), "{low}");
            assert!(high > 0.45 && high <= 0.5001, "{high}");
        }

        // Two channels: the frames are counted, and not the samples.
        let both: Vec<f32> = (0..2000)
            .flat_map(|i| [(i as f32 * 0.05).sin() * 0.25, 0.0])
            .collect();
        let shape = Shape::of(&wav(both, 2)).unwrap();
        assert_eq!((shape.channels, shape.frames), (2, 2000));
        assert_eq!(shape.seconds(), 0.25);
        assert!(shape.said().contains("0.25 s, 2 channels, 8000 Hz"));
        // A sound with nothing in it has no shape, and it is not an error.
        let empty = Shape::of(&wav(Vec::new(), 1)).unwrap();
        assert_eq!(
            (empty.frames, empty.parts.len(), empty.loudest),
            (0, 0, 0.0)
        );
        assert_eq!(empty.loudest_said(), "\u{2013}");
        assert!(empty.columns(10).is_empty());
    }

    #[test]
    fn the_strength_is_the_power_of_the_strongest_tenth_of_a_second() {
        let strength =
            |samples: Vec<f32>, channels| Shape::of(&wav(samples, channels)).unwrap().strength;
        let near = |is: f32, wanted: f32| (is - wanted).abs() < 0.002;
        // A value that stays at a half has this strength, wherever it is in the sound and however long it lasts.
        let mut late = vec![0.0; 5000];
        late.extend(vec![0.5; 800]);
        late.extend(vec![0.1; 3000]);
        // (This part starts in the middle of a step, so a little of its power is left out: never more than a quarter of a decibel.)
        let late = strength(late, 1);
        assert!((0.486..0.5).contains(&late), "{late}");
        assert!(near(strength(vec![0.5; 8000], 1), 0.5));
        // The same sound on two channels is as strong, and on one of the two it has half of the power.
        assert!(near(strength(vec![0.5; 16_000], 2), 0.5));
        let one_side: Vec<f32> = (0..8000).flat_map(|_| [0.5, 0.0]).collect();
        assert!(near(strength(one_side, 2), 0.5 * 0.5_f32.sqrt()));
        // One single high value is not a strong sound, and a sound of a quarter of the time has a quarter of the power.
        let mut click = vec![0.0; 4000];
        click[2000] = 1.0;
        assert!(strength(click, 1) < 0.04);
        assert!(near(strength(vec![0.5; 200], 1), 0.25));
        assert_eq!(strength(Vec::new(), 1), 0.0);
        // The power is not the furthest value: a tone is weaker than its highest point.
        let tone: Vec<f32> = (0..8000).map(|i| (i as f32 * 0.5).sin() * 0.5).collect();
        assert!(near(strength(tone, 1), 0.5 * 0.5_f32.sqrt()));
    }

    #[test]
    fn the_shape_shows_where_the_sound_is_loud_and_where_it_is_not() {
        // Half a second of silence, a short burst that goes down only, and half a second of a quiet tone.
        let mut samples = vec![0.0; 4000];
        samples.extend(vec![-0.9; 600]);
        samples.extend((0..4000).map(|i| (i as f32 * 0.3).sin() * 0.1));
        let shape = Shape::of(&wav(samples, 1)).unwrap();
        assert!((shape.loudest - 0.9).abs() < 0.001, "{}", shape.loudest);
        let quiet = |part: &(f32, f32)| part.0.abs() < 0.001 && part.1.abs() < 0.001;
        // The first 15 groups are silence, and the group that starts at frame 4096 holds nothing but the burst.
        assert!(shape.parts[..15].iter().all(quiet));
        assert!(shape.parts[16].0 < -0.89 && shape.parts[16].1 > -0.91);
        assert!(shape.parts[16].1 < 0.0, "the burst never goes up");
        // The end is the quiet tone, up and down.
        let last = shape.parts[shape.parts.len() - 2];
        assert!(last.0 < -0.09 && last.0 > -0.11 && last.1 > 0.09 && last.1 < 0.11);

        // For a narrow drawing, each column holds the lowest and the highest of all that it covers.
        let narrow = shape.columns(4);
        assert_eq!(narrow.len(), 4);
        assert!(quiet(&narrow[0]));
        assert!(narrow[1].0 < -0.89 && narrow[1].1 >= 0.0);
        assert!(narrow[3].0 > -0.11 && narrow[3].1 < 0.11);
        // For a drawing that is wider than the shape has parts, each part is shown on several columns.
        let wide = shape.columns(shape.parts.len() * 3);
        assert_eq!(wide.len(), shape.parts.len() * 3);
        assert_eq!(wide[48], shape.parts[16]);
        assert_eq!(wide[50], shape.parts[16]);
        assert!(shape.columns(0).is_empty());
    }

    #[test]
    fn a_long_sound_has_no_more_parts_than_a_drawing_needs() {
        // 40 seconds: a level that goes up in steps of one second.
        let samples: Vec<f32> = (0..320_000)
            .map(|i| {
                let level = (i / 8000 + 1) as f32 / 40.0;
                if i % 2 == 0 { level } else { -level }
            })
            .collect();
        let shape = Shape::of(&wav(samples, 1)).unwrap();
        assert_eq!(shape.frames, 320_000);
        assert_eq!(shape.parts.len(), PARTS);
        assert_eq!(shape.said(), "WAV, 40.0 s, 1 channel, 8000 Hz, 640.0 kB");
        // The shape goes up from the start to the end, and its end is the full scale.
        let highs: Vec<f32> = shape.parts.iter().map(|part| part.1).collect();
        assert!(highs.windows(2).all(|pair| pair[1] >= pair[0]));
        assert!((highs[0] - 0.025).abs() < 0.001 && (highs[PARTS - 1] - 1.0).abs() < 0.001);
        assert!((shape.parts[PARTS / 2].0 + 0.5).abs() < 0.03);
        assert!((shape.loudest - 1.0).abs() < 0.001);

        // A part of a long sound holds several groups of frames, and it shows the highest value of all of them.
        // Here the only sound is one frame, in the second group of the fifth part.
        let mut samples = vec![0.0; 320_000];
        samples[5 * GROUP + 10] = 0.5;
        let shape = Shape::of(&wav(samples, 1)).unwrap();
        let heard: Vec<usize> = (0..PARTS)
            .filter(|&part| shape.parts[part].1 > 0.4)
            .collect();
        assert_eq!(heard, [4]);
    }

    #[test]
    fn samples_are_read_in_runs_of_any_length() {
        // The same sound, given all at once and given in runs that cut the frames and the groups.
        let samples: Vec<f32> = (0..3000).map(|i| (i as f32 * 0.37).sin()).collect();
        let mut whole = Read::new(2, 8000);
        whole.take(&samples);
        let mut cut = Read::new(2, 8000);
        for run in samples.chunks(7) {
            cut.take(run);
        }
        assert_eq!((whole.frames, cut.frames), (1500, 1500));
        assert_eq!(whole.parts(), cut.parts());
        // A sample that is not a number is silence.
        let mut odd = Read::new(1, 8000);
        odd.take(&[0.5, f32::NAN, f32::INFINITY, -0.25]);
        assert_eq!(odd.parts(), (vec![(-0.25, 0.5)], 0.5));
    }

    #[test]
    fn an_ogg_vorbis_file_is_read_one_part_at_a_time_with_the_same_result() {
        for (file, channels, rate) in [
            (
                &include_bytes!("../tests/fixtures/mono_8k_libvorbis_q2.ogg")[..],
                1,
                8000,
            ),
            (
                &include_bytes!("../tests/fixtures/stereo_22k_libvorbis_q4.ogg")[..],
                2,
                22_050,
            ),
        ] {
            let shape = Shape::of(file).unwrap();
            assert_eq!(shape.format, Format::OggVorbis);
            assert_eq!((shape.channels, shape.sample_rate), (channels, rate));
            assert_eq!(shape.bytes, file.len());
            // The shape is the shape of the sound that the engine decodes all at once.
            let whole = arioso::parse_ogg_vorbis(file).unwrap();
            assert!(whole.frame_count() > 1000);
            assert_eq!(shape.frames, whole.frame_count());
            let mut read = Read::new(whole.channels, whole.sample_rate);
            read.take(&whole.samples);
            let (parts, loudest) = read.parts();
            assert_eq!((&shape.parts, shape.loudest), (&parts, loudest));
            assert!(loudest > 0.05 && loudest <= 1.5, "{loudest}");
            assert!(shape.said().starts_with("Ogg Vorbis, "), "{}", shape.said());
        }
    }

    #[test]
    fn a_file_that_is_not_a_sound_is_said_in_words() {
        assert_eq!(Format::of(b"RIFF...."), Some(Format::Wav));
        assert_eq!(Format::of(b"OggS...."), Some(Format::OggVorbis));
        assert_eq!(Format::of(b"ID3"), None);
        assert_eq!(
            (Format::Wav.said(), Format::OggVorbis.said()),
            ("WAV", "Ogg Vorbis")
        );
        let error = Shape::of(b"this is a text").unwrap_err();
        assert!(error.contains("not a WAV file"), "{error}");
        // A file that starts as a sound and is not one gives the reason that the engine gives.
        assert!(!Shape::of(b"RIFF and then nothing").unwrap_err().is_empty());
        assert!(!Shape::of(b"OggS and then nothing").unwrap_err().is_empty());
    }

    #[test]
    fn a_length_is_written_with_the_digits_that_count() {
        for (seconds, text) in [
            (0.0, "0.00 s"),
            (0.254, "0.25 s"),
            (9.994, "9.99 s"),
            (9.996, "10.0 s"),
            (12.34, "12.3 s"),
            (59.94, "59.9 s"),
            (59.96, "1 min 00 s"),
            (125.4, "2 min 05 s"),
            (3725.0, "1 h 02 min"),
            (-3.0, "0.00 s"),
            (f64::NAN, "0.00 s"),
        ] {
            assert_eq!(lasted(seconds), text, "{seconds}");
        }
    }
}
