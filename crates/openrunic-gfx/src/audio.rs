//! Thin audio wrapper over `game_kit_host::audio::AudioMixer` for OGG/WAV BGM and SFX playback
//! directly from [`Vfs`], acting as a graceful no-op when disabled or headless.

use std::path::PathBuf;

use game_kit_host::audio::{decode_ogg_vorbis, decode_wav_pcm, AudioClip, AudioMixer, PcmSource};
use game_kit_host::sdl::SdlWindow;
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

    pub fn play_bgm_vfs(&mut self, vfs: &Vfs, path: &str, gain: f32, looping: bool) {
        if !self.mixer.is_active() {
            return;
        }
        let Some(clip) = decode_vfs_clip(vfs, path) else {
            return;
        };
        let src = LoopingClipSource {
            samples: clip.samples,
            cursor: 0,
            looping,
            label: path.to_string(),
        };
        self.mixer
            .play_music_source(Box::new(src), gain, 1.0, Some(PathBuf::from(path)));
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
