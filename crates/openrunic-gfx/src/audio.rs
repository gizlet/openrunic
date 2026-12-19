//! Thin audio wrapper over `game_kit_host::audio::AudioMixer` for streaming OGG Vorbis BGM and
//! cached WAV/OGG SFX playback directly from [`Vfs`], acting as a graceful no-op when disabled or
//! headless.

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;

use game_kit_host::audio::{
    decode_ogg_vorbis, decode_wav_pcm, resample_stereo, AudioClip, AudioMixer, PcmSource,
    OUTPUT_SAMPLE_RATE,
};
use game_kit_host::sdl::SdlWindow;
use lewton::inside_ogg::OggStreamReader;
use openrunic_formats::vfs::Vfs;

struct LoopingClipSource {
    samples: Vec<i16>,
    cursor: usize,
    looping: bool,
    label: String,
}

impl PcmSource for LoopingClipSource {
    fn read_stereo_i16(&mut self, out: &mut [i16]) -> usize {
        if self.samples.is_empty() || out.is_empty() {
            return 0;
        }
        let mut written = 0usize;
        while written < out.len() {
            let avail = self.samples.len().saturating_sub(self.cursor);
            if avail == 0 {
                if self.looping {
                    self.cursor = 0;
                    continue;
                } else {
                    break;
                }
            }
            let take = avail.min(out.len() - written);
            out[written..written + take]
                .copy_from_slice(&self.samples[self.cursor..self.cursor + take]);
            self.cursor += take;
            written += take;
        }
        written & !1
    }

    fn is_finished(&self) -> bool {
        !self.looping && self.cursor >= self.samples.len()
    }

    fn current_label(&self) -> Option<String> {
        Some(self.label.clone())
    }

    fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }
}

enum OggBacking {
    File(PathBuf),
    Bytes(Arc<[u8]>),
}

enum OggReader {
    File(OggStreamReader<BufReader<File>>),
    Bytes(OggStreamReader<Cursor<Arc<[u8]>>>),
}

impl OggReader {
    fn open(backing: &OggBacking) -> Option<(Self, u32, usize)> {
        match backing {
            OggBacking::File(path) => {
                let file = File::open(path).ok()?;
                let r = OggStreamReader::new(BufReader::with_capacity(16 * 1024, file)).ok()?;
                let sr = r.ident_hdr.audio_sample_rate.max(8000);
                let ch = (r.ident_hdr.audio_channels as usize).max(1);
                Some((Self::File(r), sr, ch))
            }
            OggBacking::Bytes(bytes) => {
                if bytes.len() < 4 || &bytes[0..4] != b"OggS" {
                    return None;
                }
                let r = OggStreamReader::new(Cursor::new(Arc::clone(bytes))).ok()?;
                let sr = r.ident_hdr.audio_sample_rate.max(8000);
                let ch = (r.ident_hdr.audio_channels as usize).max(1);
                Some((Self::Bytes(r), sr, ch))
            }
        }
    }

    fn read_packet(&mut self) -> Option<Vec<i16>> {
        fn read_next<T: Read + Seek>(r: &mut OggStreamReader<T>) -> Option<Vec<i16>> {
            loop {
                match r.read_dec_packet_itl() {
                    Ok(Some(pck)) if pck.is_empty() => continue,
                    Ok(Some(pck)) => return Some(pck),
                    Ok(None) | Err(_) => return None,
                }
            }
        }
        match self {
            Self::File(r) => read_next(r),
            Self::Bytes(r) => read_next(r),
        }
    }
}

/// Background-threaded packet-by-packet Ogg Vorbis BGM source so pure-Rust `lewton` decoding
/// runs off the main render thread (prevents frame stalls and ALSA underruns on Cortex-A35) while
/// keeping memory bounded to ~64 KiB of queued PCM.
struct OggStreamSource {
    rx: Receiver<Vec<i16>>,
    looping: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    pending: Vec<i16>,
    pending_pos: usize,
    finished: bool,
    label: String,
}

impl OggStreamSource {
    fn open(backing: OggBacking, looping: bool, label: String) -> Option<Self> {
        let (mut reader, mut sample_rate, mut channels) = OggReader::open(&backing)?;
        let (tx, rx) = mpsc::sync_channel::<Vec<i16>>(10);
        let loop_flag = Arc::new(AtomicBool::new(looping));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let loop_bg = Arc::clone(&loop_flag);
        let stop_bg = Arc::clone(&stop_flag);
        let _ = thread::Builder::new()
            .name("openrunic-ogg".into())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    let pck = match reader.read_packet() {
                        Some(p) => p,
                        None => {
                            if !loop_bg.load(Ordering::Relaxed) {
                                break;
                            }
                            let Some((nr, nsr, nch)) = OggReader::open(&backing) else {
                                break;
                            };
                            reader = nr;
                            sample_rate = nsr;
                            channels = nch;
                            match reader.read_packet() {
                                Some(p) => p,
                                None => break,
                            }
                        }
                    };
                    let stereo = if channels == 2 {
                        pck
                    } else if channels == 1 {
                        let mut st = Vec::with_capacity(pck.len() * 2);
                        for s in pck {
                            st.push(s);
                            st.push(s);
                        }
                        st
                    } else {
                        let frames = pck.len() / channels;
                        let mut st = Vec::with_capacity(frames * 2);
                        for f in 0..frames {
                            let o = f * channels;
                            st.push(pck[o]);
                            st.push(pck[o + 1]);
                        }
                        st
                    };
                    let out = if sample_rate == OUTPUT_SAMPLE_RATE {
                        stereo
                    } else {
                        resample_stereo(&stereo, sample_rate, OUTPUT_SAMPLE_RATE)
                    };
                    if out.is_empty() {
                        continue;
                    }
                    if tx.send(out).is_err() {
                        break;
                    }
                }
            });
        Some(Self {
            rx,
            looping: loop_flag,
            stop: stop_flag,
            pending: Vec::new(),
            pending_pos: 0,
            finished: false,
            label,
        })
    }
}

impl Drop for OggStreamSource {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl PcmSource for OggStreamSource {
    fn read_stereo_i16(&mut self, out: &mut [i16]) -> usize {
        if self.finished || out.is_empty() {
            return 0;
        }
        let target = out.len() & !1;
        let mut written = 0usize;
        while written < target {
            if self.pending_pos >= self.pending.len() {
                match self.rx.try_recv() {
                    Ok(chunk) => {
                        self.pending = chunk;
                        self.pending_pos = 0;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.finished = true;
                        break;
                    }
                }
            }
            let avail = (self.pending.len() - self.pending_pos).min(target - written);
            out[written..written + avail]
                .copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + avail]);
            self.pending_pos += avail;
            written += avail;
        }
        written & !1
    }

    fn is_finished(&self) -> bool {
        self.finished
    }

    fn current_label(&self) -> Option<String> {
        Some(self.label.clone())
    }

    fn set_looping(&mut self, looping: bool) {
        self.looping.store(looping, Ordering::Relaxed);
    }
}

enum BgmFade {
    None,
    FadeOut {
        pending_path: String,
        looping: bool,
        elapsed: f32,
        duration: f32,
    },
    FadeIn {
        elapsed: f32,
        duration: f32,
    },
}

pub struct AudioEngine {
    mixer: AudioMixer,
    target_music_volume: f32,
    fade: BgmFade,
}

impl AudioEngine {
    pub fn disabled() -> Self {
        Self {
            mixer: AudioMixer::disabled(),
            target_music_volume: 0.35,
            fade: BgmFade::None,
        }
    }

    pub fn try_open(window: &SdlWindow) -> Self {
        Self {
            mixer: AudioMixer::try_open(window),
            target_music_volume: 0.35,
            fade: BgmFade::None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.mixer.is_active()
    }

    pub fn set_master_volume(&mut self, vol: f32) {
        self.mixer.set_master_volume(vol);
    }

    pub fn set_music_volume(&mut self, vol: f32) {
        self.target_music_volume = vol.clamp(0.0, 1.0);
        if matches!(self.fade, BgmFade::None) {
            self.mixer.set_music_volume(self.target_music_volume);
        }
    }

    pub fn play_sfx_vfs(&mut self, vfs: &Vfs, path: &str, gain: f32) {
        if !self.mixer.is_active() || gain <= 0.005 {
            return;
        }
        self.mixer
            .play_cached_with(path, gain.clamp(0.0, 1.5), || decode_vfs_clip(vfs, path));
    }

    /// Play a sound effect attenuated quadratically by 3D world distance from the listener.
    pub fn play_sfx_3d(&mut self, vfs: &Vfs, path: &str, base_gain: f32, dist: f32, max_dist: f32) {
        let md = max_dist.max(1.0);
        if dist >= md {
            return;
        }
        let att = (1.0 - dist / md).clamp(0.0, 1.0);
        self.play_sfx_vfs(vfs, path, base_gain * att * att);
    }

    /// Smoothly fade out the current BGM, swap to `path`, and fade back in over `duration` seconds.
    pub fn crossfade_bgm_vfs(
        &mut self,
        vfs: &Vfs,
        path: &str,
        looping: bool,
        duration: f32,
    ) -> bool {
        if !self.mixer.is_active() {
            return false;
        }
        if duration <= 0.05 || !vfs.exists(path) {
            return self.play_bgm_vfs(vfs, path, 1.0, looping);
        }
        let half = (duration * 0.5).max(0.08);
        self.fade = BgmFade::FadeOut {
            pending_path: path.to_string(),
            looping,
            elapsed: 0.0,
            duration: half,
        };
        true
    }

    /// Advance active BGM crossfade envelope (call once per frame before `pump`).
    pub fn update(&mut self, dt: f32, vfs: Option<&Vfs>) {
        if !self.mixer.is_active() {
            return;
        }
        let dt = dt.clamp(0.0, 0.1);
        let mut next: Option<BgmFade> = None;
        let mut start_track: Option<(String, bool, f32)> = None;
        match &mut self.fade {
            BgmFade::None => return,
            BgmFade::FadeOut {
                pending_path,
                looping,
                elapsed,
                duration,
            } => {
                *elapsed += dt;
                let t = (*elapsed / *duration).clamp(0.0, 1.0);
                self.mixer
                    .set_music_volume(self.target_music_volume * (1.0 - t));
                if t >= 1.0 {
                    start_track = Some((pending_path.clone(), *looping, *duration));
                }
            }
            BgmFade::FadeIn { elapsed, duration } => {
                *elapsed += dt;
                let t = (*elapsed / *duration).clamp(0.0, 1.0);
                self.mixer.set_music_volume(self.target_music_volume * t);
                if t >= 1.0 {
                    next = Some(BgmFade::None);
                }
            }
        }
        if let Some((path, looping, dur)) = start_track {
            let started = vfs.is_some_and(|v| self.play_bgm_vfs(v, &path, 1.0, looping));
            if started {
                self.mixer.set_music_volume(0.0);
                self.fade = BgmFade::FadeIn {
                    elapsed: 0.0,
                    duration: dur,
                };
            } else {
                self.mixer.set_music_volume(self.target_music_volume);
                self.fade = BgmFade::None;
            }
        } else if let Some(n) = next {
            self.fade = n;
        }
    }

    pub fn play_bgm_vfs(&mut self, vfs: &Vfs, path: &str, gain: f32, looping: bool) -> bool {
        if !self.mixer.is_active() {
            return false;
        }
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".ogg") {
            let backing = if let Some(fs_path) = vfs.loose_path(path) {
                OggBacking::File(fs_path.to_path_buf())
            } else {
                let Ok(bytes) = vfs.read(path) else {
                    return false;
                };
                OggBacking::Bytes(Arc::from(bytes))
            };
            if let Some(src) = OggStreamSource::open(backing, looping, path.to_string()) {
                self.mixer
                    .play_music_source(Box::new(src), gain, 1.0, Some(PathBuf::from(path)));
                return true;
            }
            return false;
        }
        let Some(clip) = decode_vfs_clip(vfs, path) else {
            return false;
        };
        let src = LoopingClipSource {
            samples: clip.samples,
            cursor: 0,
            looping,
            label: path.to_string(),
        };
        self.mixer
            .play_music_source(Box::new(src), gain, 1.0, Some(PathBuf::from(path)));
        true
    }

    pub fn stop_bgm(&mut self) {
        self.mixer.stop_music();
    }

    pub fn pump(&mut self, window: &SdlWindow) {
        self.mixer.pump(window);
    }
}

fn decode_vfs_clip(vfs: &Vfs, path: &str) -> Option<AudioClip> {
    let bytes = vfs.read(path).ok()?;
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".ogg") || bytes.starts_with(b"OggS") {
        decode_ogg_vorbis(&bytes).ok()
    } else if lower.ends_with(".wav") || bytes.starts_with(b"RIFF") {
        decode_wav_pcm(&bytes).ok()
    } else {
        None
    }
}
