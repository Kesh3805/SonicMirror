//! The system's default audio output, through cpal (WASAPI on Windows).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

use crate::actor::Output;
use crate::feeder::{Feeder, deck};
use crate::mixer::Mixer;
use crate::ring::{BLOCK_FRAMES, Shared};
use crate::state::PlaybackError;

/// Plays through whatever output is the default when it is opened.
#[derive(Default)]
pub struct DeviceOutput {
    stream: Option<Stream>,
}

impl std::fmt::Debug for DeviceOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceOutput")
            .field("open", &self.stream.is_some())
            .finish()
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut mixer: Mixer,
    lost: Arc<AtomicBool>,
) -> Result<Stream, cpal::Error> {
    let channels = usize::from(config.channels).max(1);
    let mut frames = [[0.0f32; 2]; BLOCK_FRAMES];
    device.build_output_stream(
        config,
        // The audio callback: no allocation, locks or I/O in here.
        move |data: &mut [T], _| {
            for part in data.chunks_mut(channels * BLOCK_FRAMES) {
                let rendered = &mut frames[..part.len() / channels];
                mixer.render(rendered);
                for (slots, [l, r]) in part.chunks_exact_mut(channels).zip(rendered) {
                    if let [mono] = slots {
                        *mono = T::from_sample(f32::midpoint(*l, *r));
                        continue;
                    }
                    slots.fill(T::from_sample(0.0));
                    slots[0] = T::from_sample(*l);
                    slots[1] = T::from_sample(*r);
                }
            }
        },
        move |e| {
            if !matches!(
                e.kind(),
                ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged
            ) {
                lost.store(true, Ordering::Release);
            }
        },
        None,
    )
}

impl Output for DeviceOutput {
    fn open(
        &mut self,
        shared: &Arc<Shared>,
        lost: &Arc<AtomicBool>,
    ) -> Result<Feeder, PlaybackError> {
        self.close();
        let device = cpal::default_host()
            .default_output_device()
            .ok_or(PlaybackError::NoDevice)?;
        let supported = device
            .default_output_config()
            .map_err(|_| PlaybackError::Device)?;
        let config: StreamConfig = supported.into();
        let (feeder, mixer) = deck(config.sample_rate, shared);
        let lost = Arc::clone(lost);
        let stream = match supported.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, config, mixer, lost),
            SampleFormat::F64 => build::<f64>(&device, config, mixer, lost),
            SampleFormat::I16 => build::<i16>(&device, config, mixer, lost),
            SampleFormat::I24 => build::<cpal::I24>(&device, config, mixer, lost),
            SampleFormat::I32 => build::<i32>(&device, config, mixer, lost),
            SampleFormat::U16 => build::<u16>(&device, config, mixer, lost),
            SampleFormat::U8 => build::<u8>(&device, config, mixer, lost),
            _ => return Err(PlaybackError::Device),
        }
        .map_err(|_| PlaybackError::Device)?;
        self.stream = Some(stream);
        Ok(feeder)
    }

    fn set_running(&mut self, running: bool) -> Result<(), PlaybackError> {
        let Some(stream) = &self.stream else {
            return Err(PlaybackError::Device);
        };
        if running {
            stream.play()
        } else {
            stream.pause()
        }
        .map_err(|_| PlaybackError::DeviceLost)
    }

    fn close(&mut self) {
        self.stream = None;
    }
}
