use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lewton::inside_ogg::OggStreamReader;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::clip::{AudioClipError, sample_to_float};

const STREAM_BUFFER_SECONDS: usize = 2;

type StreamDecoder = OggStreamReader<Cursor<Arc<[u8]>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamState {
    Active,
    Finished,
}

pub struct StreamFeeder {
    ogg_bytes: Arc<[u8]>,
    decoder: StreamDecoder,
    producer: Producer<f32>,
    pending: Vec<f32>,
    pending_offset: usize,
    looping: bool,
    decoded_since_rewind: bool,
    finished: Arc<AtomicBool>,
}

pub struct StreamReader {
    consumer: Consumer<f32>,
    finished: Arc<AtomicBool>,
    channels: usize,
    sample_rate: u32,
}

impl StreamFeeder {
    pub fn needs_samples(&self) -> bool {
        self.producer.slots() * 2 > self.producer.buffer().capacity()
    }

    pub fn is_abandoned(&self) -> bool {
        self.producer.is_abandoned()
    }

    pub fn feed(&mut self) -> StreamState {
        loop {
            if self.producer.is_abandoned() {
                return StreamState::Finished;
            }
            let (_, remaining) = self
                .producer
                .push_partial_slice(&self.pending[self.pending_offset..]);
            self.pending_offset = self.pending.len() - remaining.len();
            if self.pending_offset < self.pending.len() {
                return StreamState::Active;
            }
            if !self.decode_next() {
                self.finished.store(true, Ordering::Release);
                return StreamState::Finished;
            }
        }
    }

    fn decode_next(&mut self) -> bool {
        loop {
            match self.decoder.read_dec_packet_itl() {
                Ok(Some(packet)) => {
                    if packet.is_empty() {
                        continue;
                    }
                    self.pending.clear();
                    self.pending.extend(packet.into_iter().map(sample_to_float));
                    self.pending_offset = 0;
                    self.decoded_since_rewind = true;
                    return true;
                }
                Ok(None) if self.looping && self.decoded_since_rewind => {
                    let Ok(decoder) = StreamDecoder::new(Cursor::new(Arc::clone(&self.ogg_bytes)))
                    else {
                        return false;
                    };
                    self.decoder = decoder;
                    self.decoded_since_rewind = false;
                }
                _ => return false,
            }
        }
    }
}

impl StreamReader {
    pub(crate) fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub(crate) fn next_frame(&mut self) -> Option<[f32; 2]> {
        if self.consumer.slots() < self.channels {
            return None;
        }
        let left = self.consumer.pop().ok()?;
        let right = if self.channels == 2 {
            self.consumer.pop().ok()?
        } else {
            left
        };
        Some([left, right])
    }

    pub(crate) fn is_drained(&self) -> bool {
        self.finished.load(Ordering::Acquire) && self.consumer.slots() < self.channels
    }
}

pub fn open_stream(
    ogg_bytes: Arc<[u8]>,
    looping: bool,
) -> Result<(StreamFeeder, StreamReader), AudioClipError> {
    let decoder = StreamDecoder::new(Cursor::new(Arc::clone(&ogg_bytes)))?;
    let channels = decoder.ident_hdr.audio_channels as usize;
    let sample_rate = decoder.ident_hdr.audio_sample_rate;
    if !(1..=2).contains(&channels) {
        return Err(AudioClipError::UnsupportedChannels { channels });
    }
    let (producer, consumer) =
        RingBuffer::new(sample_rate as usize * channels * STREAM_BUFFER_SECONDS);
    let finished = Arc::new(AtomicBool::new(false));
    Ok((
        StreamFeeder {
            ogg_bytes,
            decoder,
            producer,
            pending: Vec::new(),
            pending_offset: 0,
            looping,
            decoded_since_rewind: false,
            finished: Arc::clone(&finished),
        },
        StreamReader {
            consumer,
            finished,
            channels,
            sample_rate,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONE: &[u8] = include_bytes!("../fixtures/tone.ogg");

    #[test]
    fn stream_without_loop_ends_after_the_last_sample() {
        let (mut feeder, mut reader) = open_stream(Arc::from(TONE), false).expect("stream");
        assert!(feeder.needs_samples());
        assert_eq!(feeder.feed(), StreamState::Finished);
        let mut frames = 0;
        while reader.next_frame().is_some() {
            frames += 1;
        }
        assert!((frames as f32 / 22_050.0 - 0.5).abs() < 0.05);
        assert!(reader.is_drained());
    }

    #[test]
    fn looping_stream_keeps_the_buffer_full_and_stops_when_abandoned() {
        let (mut feeder, mut reader) = open_stream(Arc::from(TONE), true).expect("stream");
        assert_eq!(feeder.feed(), StreamState::Active);
        assert!(!feeder.needs_samples());
        for _ in 0..30_000 {
            assert!(reader.next_frame().is_some());
        }
        assert!(feeder.needs_samples());
        assert_eq!(feeder.feed(), StreamState::Active);
        drop(reader);
        assert!(feeder.is_abandoned());
        assert_eq!(feeder.feed(), StreamState::Finished);
    }
}
