//! Thin audio wrapper over `game_kit_host::audio::AudioMixer` for streaming OGG Vorbis BGM and
//! cached WAV/OGG SFX playback directly from [`Vfs`], acting as a graceful no-op when disabled or
//! headless.

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek};
use std::path::PathBuf;
use std::sync::Arc;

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

/// Incremental packet-by-packet Ogg Vorbis BGM source (avoids decoding multi-minute tracks into
/// 100+ MiB PCM buffers on low-RAM handhelds).
struct OggStreamSource {
    backing: OggBacking,
    reader: OggReader,
    sample_rate: u32,
    channels: usize,
    pending: Vec<i16>,
    pending_pos: usize,
    looping: bool,
    finished: bool,
    label: String,
}

impl OggStreamSource {
    fn open(backing: OggBacking, looping: bool, label: String) -> Option<Self> {
        let (reader, sample_rate, channels) = OggReader::open(&backing)?;
        Some(Self {
            backing,
            reader,
            sample_rate,
            channels,
            pending: Vec::new(),
            pending_pos: 0,
            looping,
            finished: false,
            label,
        })
    }

    fn refill(&mut self) -> bool {
        let pck = match self.reader.read_packet() {
            Some(p) => p,
            None => {
                if !self.looping {
                    self.finished = true;
                    return false;
                }
                let Some((reader, sr, ch)) = OggReader::open(&self.backing) else {
                    self.finished = true;
                    return false;
                };
                self.reader = reader;
                self.sample_rate = sr;
                self.channels = ch;
                match self.reader.read_packet() {
                    Some(p) => p,
                    None => {
                        self.finished = true;
                        return false;
                    }
                }
            }
        };

        let stereo = if self.channels == 2 {
            pck
        } else if self.channels == 1 {
            let mut st = Vec::with_capacity(pck.len() * 2);
            for s in pck {
                st.push(s);
                st.push(s);
            }
            st
        } else {
            let frames = pck.len() / self.channels;
            let mut st = Vec::with_capacity(frames * 2);
            for f in 0..frames {
                let o = f * self.channels;
                st.push(pck[o]);
                st.push(pck[o + 1]);
            }
            st
        };

        self.pending = if self.sample_rate == OUTPUT_SAMPLE_RATE {
            stereo
        } else {
            resample_stereo(&stereo, self.sample_rate, OUTPUT_SAMPLE_RATE)
        };
        self.pending_pos = 0;
        !self.pending.is_empty()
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
            if self.pending_pos >= self.pending.len() && !self.refill() {
                break;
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
        self.looping = looping;
    }
}

pub struct AudioEngine {
    mixer: AudioMixer,
}

impl AudioEngine {
    pub fn disabled() -> Self {
        Self {
            mixer: AudioMixer::disabled(),
        }
    }

    pub fn try_open(window: &SdlWindow) -> Self {
        Self {
            mixer: AudioMixer::try_open(window),
        }
    }

    pub fn is_active(&self) -> bool {
        self.mixer.is_active()
    }

    pub fn set_master_volume(&mut self, vol: f32) {
        self.mixer.set_master_volume(vol);
    }

    pub fn set_music_volume(&mut self, vol: f32) {
        self.mixer.set_music_volume(vol);
    }

    pub fn play_sfx_vfs(&mut self, vfs: &Vfs, path: &str, gain: f32) {
        if !self.mixer.is_active() {
            return;
        }
        self.mixer
            .play_cached_with(path, gain, || decode_vfs_clip(vfs, path));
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
