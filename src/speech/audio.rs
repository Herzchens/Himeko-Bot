//! From the MP3 of a provider to samples at the wanted speed.

use std::io::Cursor;
use std::num::{NonZeroU16, NonZeroU32};

use himeko_core::settings::Speed;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as Symphonia;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// One channel of sound.
#[derive(Debug, Clone, PartialEq)]
pub struct Pcm {
    pub rate: u32,
    pub samples: Vec<f32>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the audio cannot be decoded: {0}")]
    Decode(#[from] Symphonia),
    #[error("there is no sound in the audio")]
    Silent,
    #[error("the audio is too long")]
    TooLong,
    #[error("the speed cannot be changed: {0}")]
    Stretch(String),
}

/// Ten minutes at 48 kHz. No single request comes near it.
const LONGEST: usize = 600 * 48_000;

pub fn decode(mp3: Vec<u8>) -> Result<Pcm, Error> {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(mp3)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let mut format = symphonia::default::get_probe().probe(
        &hint,
        stream,
        FormatOptions::default(),
        MetadataOptions::default(),
    )?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(Error::Silent)?;
    let id = track.id;
    let parameters = track
        .codec_params
        .as_ref()
        .and_then(|parameters| parameters.audio())
        .ok_or(Error::Silent)?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(parameters, &AudioDecoderOptions::default())?;

    let mut pcm = Pcm {
        rate: 0,
        samples: Vec::new(),
    };
    let mut part = Vec::<f32>::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // Providers cut the last frame short now and then.
            Err(Symphonia::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(error) => return Err(error.into()),
        };
        if packet.track_id != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Symphonia::DecodeError(_)) => continue,
            Err(error) => return Err(error.into()),
        };
        let channels = decoded.spec().channels().count().max(1);
        let rate = decoded.spec().rate();
        if pcm.rate == 0 {
            pcm.rate = rate;
        } else if pcm.rate != rate {
            return Err(Symphonia::Unsupported("the sample rate changes").into());
        }
        decoded.copy_to_vec_interleaved(&mut part);
        #[expect(clippy::cast_precision_loss, reason = "there are one or two channels")]
        pcm.samples.extend(
            part.chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
        if pcm.samples.len() > LONGEST {
            return Err(Error::TooLong);
        }
    }
    if pcm.samples.is_empty() || pcm.rate == 0 {
        return Err(Error::Silent);
    }
    Ok(pcm)
}

impl Pcm {
    /// Faster or slower at the same pitch.
    pub fn at(self, speed: Speed) -> Result<Self, Error> {
        if speed == Speed::default() {
            return Ok(self);
        }
        let rate = NonZeroU32::new(self.rate).ok_or(Error::Silent)?;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the speed has two decimals"
        )]
        let samples = wsola::stretch(&self.samples, rate, NonZeroU16::MIN, speed.factor() as f32)
            .map_err(|error| Error::Stretch(error.to_string()))?;
        Ok(Self {
            rate: self.rate,
            samples,
        })
    }

    pub fn seconds(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "bounded by LONGEST")]
        let samples = self.samples.len() as f64;
        samples / f64::from(self.rate.max(1))
    }

    /// Little-endian floats, as Songbird reads them.
    pub fn bytes(&self) -> Vec<u8> {
        self.samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect()
    }
}

/// A 16-bit WAV file. Parts at another rate than the first are refused.
pub fn wav(parts: &[Pcm]) -> Result<Vec<u8>, Error> {
    let rate = parts.first().ok_or(Error::Silent)?.rate;
    if parts.iter().any(|part| part.rate != rate) {
        return Err(Symphonia::Unsupported("the sample rate changes").into());
    }
    let length = parts
        .iter()
        .map(|part| part.samples.len() * 2)
        .sum::<usize>();
    let length = u32::try_from(length).map_err(|_| Error::TooLong)?;
    let mut file = Vec::with_capacity(length as usize + 44);
    file.extend(b"RIFF");
    file.extend((36 + length).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(1_u16.to_le_bytes());
    file.extend(rate.to_le_bytes());
    file.extend((rate * 2).to_le_bytes());
    file.extend(2_u16.to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(length.to_le_bytes());
    for sample in parts.iter().flat_map(|part| &part.samples) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "clamped to the range of i16"
        )]
        let sample = (sample.clamp(-1.0, 1.0) * 32_767.0) as i16;
        file.extend(sample.to_le_bytes());
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second of a clear tone.
    fn tone(frequency: f32) -> Pcm {
        #[expect(clippy::cast_precision_loss, reason = "small numbers")]
        let samples = (0..24_000)
            .map(|i| (i as f32 / 24_000.0 * frequency * std::f32::consts::TAU).sin() * 0.5)
            .collect();
        Pcm {
            rate: 24_000,
            samples,
        }
    }

    fn crossings(pcm: &Pcm) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "small numbers")]
        let crossings = pcm
            .samples
            .windows(2)
            .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
            .count() as f64;
        crossings / pcm.seconds()
    }

    #[test]
    fn speed_changes_the_length_but_not_the_pitch() {
        for percent in [25, 50, 80, 125, 200] {
            let speed = Speed::from_percent(percent).unwrap();
            let changed = tone(220.0).at(speed).unwrap();
            let expected = 1.0 / speed.factor();
            assert!(
                (changed.seconds() - expected).abs() / expected < 0.08,
                "{percent}: {}",
                changed.seconds()
            );
            assert!(
                (crossings(&changed) - 220.0).abs() < 12.0,
                "{percent}: {}",
                crossings(&changed)
            );
        }
    }

    #[test]
    fn normal_speed_does_not_touch_the_sound() {
        assert_eq!(tone(220.0).at(Speed::default()).unwrap(), tone(220.0));
    }

    #[test]
    fn a_wav_file_has_the_right_size() {
        let file = wav(&[tone(200.0), tone(300.0)]).unwrap();
        assert_eq!(file.len(), 44 + 2 * 2 * 24_000);
        assert_eq!(&file[40..44], &(96_000_u32).to_le_bytes());
        assert!(
            wav(&[
                tone(200.0),
                Pcm {
                    rate: 48_000,
                    samples: vec![0.0]
                }
            ])
            .is_err()
                && wav(&[]).is_err()
        );
    }

    #[test]
    fn what_is_not_audio_is_refused() {
        assert!(decode(b"<html>Too many requests</html>".to_vec()).is_err());
        assert!(decode(Vec::new()).is_err());
    }
}
