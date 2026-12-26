//! Local audio playback: a cached file through rodio + symphonia (mp3,
//! aac/m4a, vorbis, flac, wav), with pause, seek, volume and a sample-counted
//! play position for the player bar.

use rodio::Source;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// State the UI reads each frame; written by the audio worker.
#[derive(Default)]
pub struct Shared {
    pub paused: AtomicBool,
    pub volume_bits: AtomicU32,
    pub position_ms: AtomicU64,
    pub duration_ms: AtomicU64,
    pub finished: AtomicBool,
    pub started: AtomicBool,
}

impl Shared {
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }
    pub fn set_volume(&self, v: f32) {
        self.volume_bits
            .store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    pub fn position_s(&self) -> f64 {
        self.position_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }
    pub fn duration_s(&self) -> f64 {
        self.duration_ms.load(Ordering::Relaxed) as f64 / 1000.0
    }
}

enum Command {
    Play {
        path: PathBuf,
        start_s: f64,
    },
    Pause,
    Resume,
    Seek {
        path: PathBuf,
        at_s: f64,
        resume: bool,
    },
    Stop,
    Volume(f32),
}

pub struct AudioEngine {
    tx: mpsc::Sender<Command>,
    pub shared: Arc<Shared>,
}

impl Clone for AudioEngine {
    fn clone(&self) -> Self {
        AudioEngine {
            tx: self.tx.clone(),
            shared: self.shared.clone(),
        }
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    pub fn new() -> AudioEngine {
        let shared = Arc::new(Shared::default());
        shared.set_volume(1.0);
        let (tx, rx) = mpsc::channel::<Command>();
        let state = shared.clone();
        std::thread::spawn(move || worker(rx, state));
        AudioEngine { tx, shared }
    }

    fn send(&self, command: Command) {
        let _ = self.tx.send(command);
    }

    pub fn play(&self, path: PathBuf, start_s: f64) {
        self.shared.finished.store(false, Ordering::Relaxed);
        self.shared.paused.store(false, Ordering::Relaxed);
        self.shared.started.store(true, Ordering::Relaxed);
        self.send(Command::Play { path, start_s });
    }

    pub fn pause(&self) {
        self.shared.paused.store(true, Ordering::Relaxed);
        self.send(Command::Pause);
    }

    pub fn resume(&self) {
        self.shared.paused.store(false, Ordering::Relaxed);
        self.send(Command::Resume);
    }

    pub fn stop(&self) {
        self.shared.started.store(false, Ordering::Relaxed);
        self.shared.finished.store(false, Ordering::Relaxed);
        self.shared.position_ms.store(0, Ordering::Relaxed);
        self.send(Command::Stop);
    }

    pub fn seek(&self, path: PathBuf, at_s: f64) {
        let resume = !self.shared.paused.load(Ordering::Relaxed);
        self.send(Command::Seek { path, at_s, resume });
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared.set_volume(volume);
        self.send(Command::Volume(volume));
    }
}

/// Decoder wrapper that counts produced samples, so the position is exact
/// (and survives pause and seek) without depending on wall-clock time.
struct Positioned<S> {
    inner: S,
    shared: Arc<Shared>,
    start_s: f64,
    samples: u64,
}

impl<S> Iterator for Positioned<S>
where
    S: Source<Item = i16>,
{
    type Item = i16;
    fn next(&mut self) -> Option<i16> {
        let sample = self.inner.next()?;
        self.samples += 1;
        let channels = self.inner.channels().max(1) as u64;
        let rate = self.inner.sample_rate().max(1) as u64;
        let frames = self.samples / channels;
        let ms = ((self.start_s * 1000.0) as u64) + frames * 1000 / rate;
        self.shared.position_ms.store(ms, Ordering::Relaxed);
        Some(sample)
    }
}

impl<S> Source for Positioned<S>
where
    S: Source<Item = i16>,
{
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }
    fn channels(&self) -> u16 {
        self.inner.channels()
    }
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

fn worker(rx: mpsc::Receiver<Command>, shared: Arc<Shared>) {
    use rodio::{OutputStream, OutputStreamHandle, Sink};
    let mut output: Option<(OutputStream, OutputStreamHandle)> = None;
    let mut sink: Option<Sink> = None;
    let mut current: Option<PathBuf> = None;
    let mut want_playing = false;

    let start = |output: &mut Option<(OutputStream, OutputStreamHandle)>,
                 shared: &Arc<Shared>,
                 path: &PathBuf,
                 at_s: f64,
                 want_playing: bool|
     -> Option<Sink> {
        if output.is_none() {
            *output = OutputStream::try_default().ok();
        }
        let (_, handle) = output.as_ref()?;
        let file = std::fs::File::open(path).ok()?;
        let mut decoder = rodio::Decoder::new(std::io::BufReader::new(file)).ok()?;
        let duration = decoder
            .total_duration()
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        shared
            .duration_ms
            .store((duration * 1000.0) as u64, Ordering::Relaxed);
        // A format that cannot seek plays from the start, and says so.
        let at_s = if at_s > 0.0 && decoder.try_seek(Duration::from_secs_f64(at_s)).is_err() {
            0.0
        } else {
            at_s
        };
        let source = Positioned {
            inner: decoder,
            shared: shared.clone(),
            start_s: at_s,
            samples: 0,
        };
        let new_sink = Sink::try_new(handle).ok()?;
        new_sink.set_volume(shared.volume());
        new_sink.append(source);
        if !want_playing {
            new_sink.pause();
        }
        shared
            .position_ms
            .store((at_s * 1000.0) as u64, Ordering::Relaxed);
        Some(new_sink)
    };

    loop {
        match rx.recv_timeout(Duration::from_millis(150)) {
            Ok(Command::Play { path, start_s }) => {
                want_playing = true;
                if let Some(old) = sink.take() {
                    old.stop();
                }
                current = Some(path.clone());
                sink = start(&mut output, &shared, &path, start_s, true);
            }
            Ok(Command::Pause) => {
                want_playing = false;
                if let Some(s) = &sink {
                    s.pause();
                }
            }
            Ok(Command::Resume) => {
                want_playing = true;
                if let Some(s) = &sink {
                    s.play();
                }
            }
            Ok(Command::Seek { path, at_s, resume }) => {
                want_playing = resume;
                if let Some(old) = sink.take() {
                    old.stop();
                }
                current = Some(path.clone());
                sink = start(&mut output, &shared, &path, at_s, resume);
            }
            Ok(Command::Stop) => {
                want_playing = false;
                current = None;
                if let Some(old) = sink.take() {
                    old.stop();
                }
                shared.position_ms.store(0, Ordering::Relaxed);
            }
            Ok(Command::Volume(v)) => {
                if let Some(s) = &sink {
                    s.set_volume(v);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if want_playing {
            if let Some(s) = &sink {
                if s.empty() && !shared.paused.load(Ordering::Relaxed) {
                    shared.finished.store(true, Ordering::Relaxed);
                    want_playing = false;
                    let _ = &current;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_volume_and_position_round_trip() {
        let shared = Shared::default();
        shared.set_volume(0.5);
        assert!((shared.volume() - 0.5).abs() < 1e-6);
        shared.position_ms.store(1500, Ordering::Relaxed);
        assert!((shared.position_s() - 1.5).abs() < 1e-6);
        shared.set_volume(2.0);
        assert!((shared.volume() - 1.0).abs() < 1e-6);
    }
}
