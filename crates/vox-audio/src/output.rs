use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    Device, Error, ErrorKind, FromSample, I24, OutputCallbackInfo, SampleFormat, SizedSample,
    Stream, StreamConfig,
};
use thiserror::Error as ThisError;

use crate::mixer::{Mixer, MixerHandle, mixer_channel};

#[derive(Debug, ThisError)]
pub enum AudioOutputError {
    #[error("nenhum dispositivo de saida de audio")]
    NoDevice,
    #[error("formato de amostra {0} nao suportado")]
    UnsupportedFormat(SampleFormat),
    #[error("dispositivo de audio: {0}")]
    Device(#[from] Error),
}

pub struct OutputDevice {
    _stream: Stream,
    lost: Arc<AtomicBool>,
    name: String,
    channels: usize,
}

impl OutputDevice {
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn channels(&self) -> usize {
        self.channels
    }
}

pub fn open_output() -> Result<(OutputDevice, MixerHandle), AudioOutputError> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(AudioOutputError::NoDevice)?;
    let supported = device.default_output_config()?;
    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let channels = config.channels as usize;
    let (handle, mixer) = mixer_channel(config.sample_rate);
    let lost = Arc::new(AtomicBool::new(false));
    let stream = match sample_format {
        SampleFormat::F32 => build_stream::<f32>(&device, config, mixer, &lost),
        SampleFormat::F64 => build_stream::<f64>(&device, config, mixer, &lost),
        SampleFormat::I16 => build_stream::<i16>(&device, config, mixer, &lost),
        SampleFormat::U16 => build_stream::<u16>(&device, config, mixer, &lost),
        SampleFormat::I24 => build_stream::<I24>(&device, config, mixer, &lost),
        SampleFormat::I32 => build_stream::<i32>(&device, config, mixer, &lost),
        SampleFormat::U8 => build_stream::<u8>(&device, config, mixer, &lost),
        other => return Err(AudioOutputError::UnsupportedFormat(other)),
    }?;
    stream.play()?;
    let name = device
        .description()
        .map(|description| description.name().to_owned())
        .unwrap_or_default();
    Ok((
        OutputDevice {
            _stream: stream,
            lost,
            name,
            channels,
        },
        handle,
    ))
}

fn build_stream<OutputSample>(
    device: &Device,
    config: StreamConfig,
    mut mixer: Mixer,
    lost: &Arc<AtomicBool>,
) -> Result<Stream, Error>
where
    OutputSample: SizedSample + FromSample<f32> + Send + 'static,
{
    let channels = config.channels as usize;
    let lost = Arc::clone(lost);
    device.build_output_stream(
        config,
        move |data: &mut [OutputSample], _: &OutputCallbackInfo| {
            mixer.render_with(data, channels, |sample| {
                <OutputSample as FromSample<f32>>::from_sample_(sample)
            });
        },
        move |error: Error| {
            if !is_recoverable(error.kind()) {
                lost.store(true, Ordering::Release);
            }
        },
        None,
    )
}

fn is_recoverable(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied
    )
}
