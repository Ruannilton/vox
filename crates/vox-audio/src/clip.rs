use std::io::Cursor;

use lewton::VorbisError;
use lewton::inside_ogg::OggStreamReader;
use thiserror::Error;

const OGG_MAGIC: &[u8] = b"OggS";
const OGG_GRANULE_OFFSET: usize = 6;
const VORBIS_IDENTIFICATION: &[u8] = b"\x01vorbis";
const VORBIS_RATE_OFFSET: usize = 12;
const SAMPLE_SCALE: f32 = 1.0 / 32768.0;

#[derive(Debug, Error)]
pub enum AudioClipError {
    #[error("Ogg Vorbis invalido: {0}")]
    Decode(#[from] VorbisError),
    #[error("amostra sem audio")]
    Empty,
    #[error("amostra com {channels} canais (maximo 2)")]
    UnsupportedChannels { channels: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    samples: Box<[f32]>,
    channels: usize,
    sample_rate: u32,
}

impl AudioClip {
    pub fn decode(ogg_bytes: &[u8]) -> Result<Self, AudioClipError> {
        let mut reader = OggStreamReader::new(Cursor::new(ogg_bytes))?;
        let channels = reader.ident_hdr.audio_channels as usize;
        let sample_rate = reader.ident_hdr.audio_sample_rate;
        let mut samples = Vec::new();
        while let Some(packet) = reader.read_dec_packet_itl()? {
            samples.extend(packet.into_iter().map(sample_to_float));
        }
        Self::from_samples(samples, channels, sample_rate)
    }

    pub fn from_samples(
        samples: Vec<f32>,
        channels: usize,
        sample_rate: u32,
    ) -> Result<Self, AudioClipError> {
        if !(1..=2).contains(&channels) {
            return Err(AudioClipError::UnsupportedChannels { channels });
        }
        if samples.len() < channels || sample_rate == 0 {
            return Err(AudioClipError::Empty);
        }
        Ok(Self {
            samples: samples.into_boxed_slice(),
            channels,
            sample_rate,
        })
    }

    pub fn frame_count(&self) -> usize {
        self.samples.len() / self.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn duration_seconds(&self) -> f32 {
        self.frame_count() as f32 / self.sample_rate as f32
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub(crate) fn frame(&self, index: usize) -> [f32; 2] {
        let start = index * self.channels;
        let left = self.samples[start];
        [left, self.samples[start + self.channels - 1]]
    }
}

pub fn ogg_duration_seconds(ogg_bytes: &[u8]) -> Option<f32> {
    let identification = ogg_bytes
        .windows(VORBIS_IDENTIFICATION.len())
        .take(256)
        .position(|window| window == VORBIS_IDENTIFICATION)?;
    let rate_start = identification + VORBIS_RATE_OFFSET;
    let sample_rate =
        u32::from_le_bytes(ogg_bytes.get(rate_start..rate_start + 4)?.try_into().ok()?);
    let last_page = ogg_bytes
        .windows(OGG_MAGIC.len())
        .rposition(|window| window == OGG_MAGIC)?;
    let granule_start = last_page + OGG_GRANULE_OFFSET;
    let granule = u64::from_le_bytes(
        ogg_bytes
            .get(granule_start..granule_start + 8)?
            .try_into()
            .ok()?,
    );
    (sample_rate > 0 && granule != u64::MAX).then(|| granule as f32 / sample_rate as f32)
}

pub(crate) fn sample_to_float(sample: i16) -> f32 {
    f32::from(sample) * SAMPLE_SCALE
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: &[u8] = include_bytes!("../fixtures/tone.ogg");

    #[test]
    fn decodes_ogg_with_the_declared_duration() {
        let clip = AudioClip::decode(TONE).expect("tom valido");
        assert_eq!(clip.sample_rate(), 22_050);
        assert_eq!(clip.channels(), 1);
        assert!((clip.duration_seconds() - 0.5).abs() < 0.05);
        let declared = ogg_duration_seconds(TONE).expect("duracao");
        assert!((declared - clip.duration_seconds()).abs() < 0.05);
        assert!(clip.samples().iter().any(|sample| sample.abs() > 0.05));
    }

    #[test]
    fn rejects_invalid_samples() {
        assert!(AudioClip::decode(b"nao e ogg").is_err());
        assert!(AudioClip::from_samples(Vec::new(), 1, 48_000).is_err());
        assert!(AudioClip::from_samples(vec![0.0; 6], 6, 48_000).is_err());
        assert!(ogg_duration_seconds(b"nada").is_none());
    }
}
