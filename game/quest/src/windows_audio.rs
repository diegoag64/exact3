//! Windows default output. The shared controller owns focus, retry and teardown.
use crate::{AudioPull, MobileAudioController, Refusal};
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    FromSample, SizedSample,
};
use exact_game_host::MobileAudioStream;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub fn audio(pull: Arc<dyn AudioPull>) -> MobileAudioController {
    MobileAudioController::new(pull, |pull| {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| Refusal("No Windows output device".into()))?;
        let format = device.default_output_config().map_err(refused)?;
        let lost = Arc::new(AtomicBool::new(false));
        let stream = match format.sample_format() {
            cpal::SampleFormat::F32 => build::<f32>(&device, &format, pull, lost.clone()),
            cpal::SampleFormat::I16 => build::<i16>(&device, &format, pull, lost.clone()),
            other => {
                return Err(Refusal(format!(
                    "Unsupported Windows output format {other}"
                )))
            }
        }?;
        Ok(Some(Box::new(Output {
            stream,
            rate: format.sample_rate(),
            lost,
        })))
    })
}
struct Output {
    stream: cpal::Stream,
    rate: u32,
    lost: Arc<AtomicBool>,
}
fn refused(e: cpal::Error) -> Refusal {
    Refusal(e.to_string())
}
impl MobileAudioStream for Output {
    fn sample_rate_hz(&self) -> u32 {
        self.rate
    }
    fn request_start(&mut self) -> Result<(), Refusal> {
        self.stream.play().map_err(refused)
    }
    fn request_pause(&mut self) -> Result<(), Refusal> {
        self.stream.pause().map_err(refused)
    }
    fn request_stop(&mut self) -> Result<(), Refusal> {
        self.request_pause()
    }
    fn is_disconnected(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    format: &cpal::SupportedStreamConfig,
    pull: Arc<dyn AudioPull>,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, Refusal> {
    let rate = format.sample_rate();
    let channels = usize::from(format.channels());
    if channels == 0 {
        return Err(Refusal("No output channels".into()));
    }
    let mut scratch = [0.; 2048];
    let data = move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
        for chunk in out.chunks_mut(channels * 1024) {
            let block = &mut scratch[..chunk.len() / channels * 2];
            pull.render_interleaved_realtime(block, rate);
            route(block, chunk, channels);
        }
    };
    device
        .build_output_stream(
            format.config(),
            data,
            move |e| {
                if !matches!(
                    e.kind(),
                    cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied
                ) {
                    lost.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .map_err(refused)
}
fn route<T: SizedSample + FromSample<f32>>(stereo: &[f32], out: &mut [T], channels: usize) {
    for (frame, pair) in out
        .chunks_exact_mut(channels)
        .zip(stereo.as_chunks::<2>().0.iter())
    {
        if channels == 1 {
            frame[0] = T::from_sample((pair[0] + pair[1]) * 0.5);
        } else {
            frame[0] = T::from_sample(pair[0]);
            frame[1] = T::from_sample(pair[1]);
            frame[2..].fill(T::EQUILIBRIUM);
        }
    }
}
#[test]
fn preserve_left_and_right_and_silence_extra_channels() {
    let mut out = [1.; 8];
    route(&[0.5, -0.25, -0.5, 0.25], &mut out, 4);
    assert_eq!(out, [0.5, -0.25, 0., 0., -0.5, 0.25, 0., 0.]);
    let mut mono = [0i16; 2];
    route(&[0.5, -0.5, 0.5, 0.], &mut mono, 1);
    assert_eq!(mono, [0, 8192]);
}

#[test]
#[ignore = "requires a default Windows audio endpoint"]
fn default_device_pulls_silent_stereo() {
    use std::{
        sync::atomic::AtomicU32,
        thread,
        time::{Duration, Instant},
    };
    struct Silence {
        rate: AtomicU32,
        seen: AtomicBool,
        test_thread: thread::Thread,
    }
    impl AudioPull for Silence {
        fn configure(&self, rate: u32) -> Result<(), Refusal> {
            self.rate.store(rate, Ordering::Release);
            Ok(())
        }
        fn active_sample_rate(&self) -> u32 {
            self.rate.load(Ordering::Acquire)
        }
        fn set_pause_bit(&self, _: u32, _: bool) {}
        fn pause_bits(&self) -> u32 {
            0
        }
        fn render_interleaved_realtime(&self, out: &mut [f32], rate: u32) -> u32 {
            out.fill(0.);
            if !out.is_empty()
                && rate == self.active_sample_rate()
                && !self.seen.swap(true, Ordering::Release)
            {
                self.test_thread.unpark();
            }
            0
        }
        fn render_planar_realtime(&self, left: &mut [f32], right: &mut [f32], _: u32) -> u32 {
            left.fill(0.);
            right.fill(0.);
            0
        }
    }
    let pull = Arc::new(Silence {
        rate: 0.into(),
        seen: false.into(),
        test_thread: thread::current(),
    });
    let mut output = audio(pull.clone());
    output.set_foreground(true);
    output.poll();
    assert!(output.is_started(), "Windows output failed to start");
    let deadline = Instant::now() + Duration::from_secs(4);
    while !pull.seen.load(Ordering::Acquire) {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "no audio callbacks");
        thread::park_timeout(left);
    }
    output.set_foreground(false);
    assert!(!output.is_started());
    output.stop();
}
