//! Local audio playback: a cached file through rodio + symphonia (mp3,
//! aac/m4a, vorbis, flac, wav), with pause, seek, volume and a sample-counted
//! play position for the player bar.

use anyhow::Result;
use rodio::Source;
use soundmini_platform::os_error::english;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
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
    S: Source,
{
    type Item = rodio::Sample;
    fn next(&mut self) -> Option<rodio::Sample> {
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
    S: Source,
{
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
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

/// The part of a file from `start` to its end.
struct Tail {
    file: File,
    start: u64,
}

impl Read for Tail {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for Tail {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => SeekFrom::Start(at.saturating_add(self.start)),
            other => other,
        };
        let at = self.file.seek(to)?;
        at.checked_sub(self.start)
            .ok_or_else(|| io::ErrorKind::InvalidInput.into())
    }
}

/// Start of the sound in an MP3 that is packed into a WAV container, after an
/// optional ID3v2 tag. The decoder takes such a file for a WAV and knows no MP3
/// codec there. None for all other files.
fn mp3_in_wav(file: &mut (impl Read + Seek)) -> io::Result<Option<u64>> {
    const WAVE_FORMAT_MPEGLAYER3: [u8; 2] = [0x55, 0];
    let mut tag = [0; 10];
    file.read_exact(&mut tag)?;
    let mut at = 0;
    if tag.starts_with(b"ID3") {
        let size = tag[6..].iter().fold(0, |n, b| n << 7 | u64::from(b & 0x7f));
        let footer = if tag[5] & 0x10 != 0 { 10 } else { 0 };
        at = 10 + size + footer;
    }
    file.seek(SeekFrom::Start(at))?;
    let mut riff = [0; 12];
    file.read_exact(&mut riff)?;
    if !riff.starts_with(b"RIFF") || !riff.ends_with(b"WAVE") {
        return Ok(None);
    }
    at += 12;
    let mut is_mp3 = false;
    loop {
        let mut chunk = [0; 8];
        file.read_exact(&mut chunk)?;
        at += 8;
        let [a, b, c, d, size @ ..] = chunk;
        match &[a, b, c, d] {
            b"fmt " => {
                let mut format = [0; 2];
                file.read_exact(&mut format)?;
                is_mp3 = format == WAVE_FORMAT_MPEGLAYER3;
            }
            b"data" => return Ok(is_mp3.then_some(at)),
            _ => {}
        }
        // Chunks start at even offsets.
        let size = u64::from(u32::from_le_bytes(size));
        at += size + size % 2;
        file.seek(SeekFrom::Start(at))?;
    }
}

type FileDecoder = rodio::Decoder<BufReader<Tail>>;

fn open(path: &Path) -> Result<FileDecoder> {
    let mut file = File::open(path)?;
    // An error here is a short or damaged file: the decoder reports it.
    let start = mp3_in_wav(&mut file).ok().flatten().unwrap_or(0);
    file.seek(SeekFrom::Start(start))?;
    let len = file.metadata()?.len().saturating_sub(start);
    let decoder = rodio::Decoder::builder()
        .with_data(BufReader::new(Tail { file, start }))
        // m4a needs the length.
        .with_byte_len(len)
        .with_seekable(true)
        .build()?;
    Ok(decoder)
}
fn worker(rx: mpsc::Receiver<Command>, shared: Arc<Shared>) {
    use rodio::{OutputStream, OutputStreamBuilder, Sink};
    let mut output: Option<OutputStream> = None;
    let mut sink: Option<Sink> = None;
    let mut current: Option<PathBuf> = None;
    let mut want_playing = false;

    let start = |output: &mut Option<OutputStream>,
                 shared: &Arc<Shared>,
                 path: &PathBuf,
                 at_s: f64,
                 want_playing: bool|
     -> Option<Sink> {
        if output.is_none() {
            *output = OutputStreamBuilder::open_default_stream().ok();
        }
        let Some(output) = output.as_ref() else {
            crate::log::write("playback failed: no audio output device");
            return None;
        };
        let mixer = output.mixer();
        let mut decoder = match open(path) {
            Ok(decoder) => decoder,
            Err(err) => {
                crate::log::write(&format!(
                    "playback failed: cannot decode {}: {}",
                    path.display(),
                    english(err.as_ref())
                ));
                return None;
            }
        };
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
        let new_sink = Sink::connect_new(mixer);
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
    fn m4a_plays_and_seeks() {
        // Its index is at the end of the file, as in most m4a files.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone.m4a");
        let mut decoder = open(path.as_ref()).expect("decoder");
        assert!(decoder.total_duration().unwrap() >= Duration::from_secs(1));
        decoder.try_seek(Duration::from_millis(500)).unwrap();
        let left = decoder.count();
        assert!((10_000..30_000).contains(&left), "{left}");
    }

    #[test]
    fn wav_and_ogg_decode() {
        // Their codecs are separate features of the decoder library.
        for name in ["tone.wav", "tone.ogg"] {
            let path = format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"));
            let samples = open(path.as_ref()).map(Iterator::count).ok();
            assert!(samples > Some(1000), "{name}: {samples:?}");
        }
    }

    // Catches: an MP3 in a WAV container, which other players play, but the
    // decoder library rejects.
    #[test]
    fn an_mp3_in_a_wav_container_plays_and_seeks() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/tone-mp3.wav");
        let wav = std::fs::read(path).unwrap();
        // The size of the tag is 200: seven bits in each byte.
        let mut tagged = b"ID3\x04\0\0\0\0\x01\x48".to_vec();
        tagged.resize(210, 0);
        tagged.extend(&wav);
        let name = format!("smp-mp3-in-wav-{}.audio", std::process::id());
        let copy = std::env::temp_dir().join(name);
        std::fs::write(&copy, tagged).unwrap();
        for path in [path.as_ref(), copy.as_path()] {
            let samples = open(path).expect("decoder").count();
            assert!((40_000..50_000).contains(&samples), "{samples}");
            let mut decoder = open(path).expect("decoder");
            decoder.try_seek(Duration::from_millis(500)).unwrap();
            let left = decoder.count();
            assert!((10_000..30_000).contains(&left), "{left}");
        }
        let _ = std::fs::remove_file(&copy);
    }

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
