use crate::document::Activity;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::path::Path;

const LIMIT: u64 = 24 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Format { Mp3, Wav, Mp4, Wmv }

impl Format {
    fn extension(self) -> &'static str {
        match self { Self::Mp3 => "mp3", Self::Wav => "wav", Self::Mp4 => "mp4", Self::Wmv => "wmv" }
    }
    pub fn video(self) -> bool { matches!(self, Self::Mp4 | Self::Wmv) }
}

pub fn read(path: &Path) -> Result<Activity, String> {
    let ext = match path.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
        "mp3" => Format::Mp3,
        "wav" => Format::Wav,
        "mp4" => Format::Mp4,
        "wmv" => Format::Wmv,
        _ => return Err("Choisir un fichier MP3, WAV, MP4 ou WMV.".into()),
    };
    let bytes = crate::files::read_limit(path, LIMIT)?;
    let valid = match ext {
        Format::Mp3 => bytes.starts_with(b"ID3") || matches!(bytes.as_slice(), [255, b, ..] if b & 0xe0 == 0xe0),
        Format::Wav => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE"),
        Format::Mp4 => bytes.get(4..8) == Some(b"ftyp"),
        Format::Wmv => bytes.starts_with(&[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11]),
    };
    if !valid { return Err("Le contenu du fichier ne correspond pas à son format.".into()); }
    let name = path.file_stem().and_then(|name| name.to_str()).unwrap_or("Média").chars().take(90).collect();
    Ok(Activity::Media { ext, name, data: STANDARD.encode(bytes).into() })
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{ffi::c_void, os::windows::ffi::OsStrExt, ptr::{NonNull, null_mut}};
    type Handle = *mut c_void;
    type Method = unsafe extern "system" fn(*mut NativePlayer) -> i32;

    #[repr(C)]
    struct NativePlayer {
        table: *const PlayerMethods,
    }

    // IMFPMediaPlayer's fixed COM layout from the Windows SDK mfplay.h.
    #[repr(C)]
    struct PlayerMethods {
        unknown_prefix: [usize; 2],
        release: unsafe extern "system" fn(*mut NativePlayer) -> u32,
        play: Method,
        pause: Method,
        stop: Method,
        playback_and_rate: [usize; 7],
        state: unsafe extern "system" fn(*mut NativePlayer, *mut i32) -> i32,
        source_and_video_methods: [usize; 18],
        update_video: Method,
        border_and_effects: [usize; 5],
        shutdown: Method,
    }

    type CreatePlayer = unsafe extern "system" fn(*const u16, i32, u32, Handle, Handle, *mut *mut NativePlayer) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
        fn GetProcAddress(module: Handle, name: *const u8) -> Option<unsafe extern "system" fn()>;
        fn FreeLibrary(module: Handle) -> i32;
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: Handle, mode: u32) -> i32;
        fn CoUninitialize();
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowExW(extra: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32,
            width: i32, height: i32, parent: Handle, menu: Handle, instance: Handle, parameter: Handle) -> Handle;
        fn DestroyWindow(window: Handle) -> i32;
        fn ShowWindow(window: Handle, command: i32) -> i32;
        fn SetWindowPos(window: Handle, after: Handle, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    }

    pub struct Player {
        player: Option<NonNull<NativePlayer>>,
        module: Handle,
        video: Handle,
        com: bool,
        _directory: tempfile::TempDir,
        geometry: std::cell::Cell<Option<[i32; 4]>>,
    }

    fn result(code: i32) -> Result<(), String> {
        if code >= 0 { Ok(()) } else { Err(format!("Lecture indisponible sur ce système ou pour ce fichier ({code:#010x}).")) }
    }

    impl Player {
        pub fn open(window: &slint::Window, format: Format, encoded: &str) -> Result<Self, String> {
            let parent = if format.video() {
                crate::files::native_window(window).ok_or("Fenêtre de lecture indisponible.")?
            } else {
                null_mut()
            };
            Self::open_inside(parent, format, encoded)
        }

        fn open_inside(parent: Handle, format: Format, encoded: &str) -> Result<Self, String> {
            if encoded.len() > LIMIT.div_ceil(3) as usize * 4 {
                return Err("Le média dépasse 24 Mio.".into());
            }
            let bytes = STANDARD.decode(encoded).map_err(|error| error.to_string())?;
            if bytes.len() as u64 > LIMIT { return Err("Le média dépasse 24 Mio.".into()); }
            let directory = tempfile::Builder::new().prefix("tbiwan-media-").tempdir()
                .map_err(|error| error.to_string())?;
            let path = directory.path().join(format!("lecture.{}", format.extension()));
            // The Windows source resolver needs to reopen the file without a writer handle.
            std::fs::write(&path, &bytes).map_err(|error| error.to_string())?;

            // Loading from System32 keeps the whiteboard usable if Windows Media Features are absent.
            let name = "mfplay.dll".encode_utf16().chain([0]).collect::<Vec<_>>();
            let module = unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), 0x0000_0800) };
            if module.is_null() { return Err("Les fonctionnalités multimédias de Windows sont indisponibles.".into()); }
            let mut loaded = Self { player: None, module, video: null_mut(), com: false, _directory: directory, geometry: std::cell::Cell::new(None) };
            let export = unsafe { GetProcAddress(module, c"MFPCreateMediaPlayer".as_ptr().cast()) }
                .ok_or("Lecteur multimédia Windows indisponible.")?;
            let create: CreatePlayer = unsafe { std::mem::transmute(export) };
            let com = unsafe { CoInitializeEx(null_mut(), 2) };
            if com != 0x80010106u32 as i32 { result(com)?; }
            loaded.com = com >= 0;
            if format.video() {
                let class = "STATIC".encode_utf16().chain([0]).collect::<Vec<_>>();
                loaded.video = unsafe { CreateWindowExW(0, class.as_ptr(), std::ptr::null(),
                    0x4000_0000 | 0x0400_0000 | 4, 0, 0, 1, 1, parent,
                    null_mut(), null_mut(), null_mut()) };
                if loaded.video.is_null() { return Err("Impossible d’afficher la vidéo dans le tableau.".into()); }
            }
            let path = path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
            let mut player = null_mut();
            let status = unsafe { create(path.as_ptr(), 0, 0, null_mut(), loaded.video, &mut player) };
            loaded.player = NonNull::new(player);
            result(status)?;
            if loaded.player.is_none() { return Err("Le lecteur Windows n’a pas été initialisé.".into()); }
            Ok(loaded)
        }

        fn interface(&self) -> Option<(*mut NativePlayer, &PlayerMethods)> {
            let actor = self.player?.as_ptr();
            // The owned COM reference, module and window outlive this borrow.
            Some((actor, unsafe { &*(*actor).table }))
        }

        pub fn action(&self, action: i32) -> Result<(), String> {
            let (actor, methods) = self.interface().ok_or("Lecture indisponible.")?;
            let operation = match action {
                0 => methods.play,
                1 => methods.pause,
                _ => methods.stop,
            };
            result(unsafe { operation(actor) })
        }

        fn state(&self) -> Option<i32> {
            let (actor, methods) = self.interface()?;
            let mut state = 0;
            ((unsafe { (methods.state)(actor, &mut state) }) >= 0).then_some(state)
        }

        pub fn ready(&self) -> bool { matches!(self.state(), Some(1..=3)) }
        pub fn playing(&self) -> bool { self.state() == Some(2) }

        pub fn bounds(&self, x: i32, y: i32, width: i32, height: i32) {
            if self.video.is_null() { return; }
            if width <= 0 || height <= 0 {
                if self.geometry.take().is_some() { unsafe { ShowWindow(self.video, 0); } }
                return;
            }
            let geometry = [x, y, width, height];
            if self.geometry.get() != Some(geometry)
                && unsafe { SetWindowPos(self.video, null_mut(), x, y, width, height, 0x0040 | 0x0010) } != 0 {
                self.geometry.set(Some(geometry));
                self.redraw();
            }
        }

        pub fn redraw(&self) {
            if !self.video.is_null() && let Some((actor, methods)) = self.interface() {
                unsafe { (methods.update_video)(actor); }
            }
        }
    }

    #[test]
    #[ignore = "utilise le lecteur Media Foundation installé sous Windows"]
    fn mfplay_loads_wav() {
        let sample_count = 8000u32;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + sample_count).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes()); // PCM
        wav.extend(1u16.to_le_bytes()); // Mono
        wav.extend(8000u32.to_le_bytes());
        wav.extend(8000u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(8u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(sample_count.to_le_bytes());
        wav.resize(44 + sample_count as usize, 128);
        let player = Player::open_inside(null_mut(), Format::Wav, &STANDARD.encode(wav)).unwrap();
        wait_for_media(&player);
        player.action(0).unwrap();
    }

    #[cfg(test)]
    fn wait_for_media(player: &Player) {
        #[repr(C)]
        struct Message { window: Handle, id: u32, wparam: usize, lparam: isize, time: u32, point: [i32; 2] }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn PeekMessageW(message: *mut Message, handle: Handle, first: u32, last: u32, flags: u32) -> i32;
            fn DispatchMessageW(message: *const Message) -> isize;
        }
        let start = std::time::Instant::now();
        while !player.ready() && start.elapsed() < std::time::Duration::from_secs(5) {
            let mut message = std::mem::MaybeUninit::<Message>::uninit();
            unsafe {
                while PeekMessageW(message.as_mut_ptr(), null_mut(), 0, 0, 1) != 0 {
                    DispatchMessageW(message.as_ptr());
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(player.ready(), "le lecteur natif a chargé le média");
    }

    #[test]
    #[ignore = "utilise le lecteur Media Foundation installé sous Windows et un MP4 de test"]
    fn mfplay_loads_mp4_inside_a_window() {
        let path = std::env::var_os("TBIWAN_CHECK_VIDEO").expect("MP4 de test");
        let bytes = std::fs::read(path).unwrap();
        let class = "STATIC".encode_utf16().chain([0]).collect::<Vec<_>>();
        let window = unsafe { CreateWindowExW(0, class.as_ptr(), std::ptr::null(),
            0x8000_0000, 0, 0, 350, 240, null_mut(), null_mut(), null_mut(), null_mut()) };
        assert!(!window.is_null());
        let player = Player::open_inside(window, Format::Mp4, &STANDARD.encode(bytes)).unwrap();
        player.bounds(0, 0, 320, 180);
        wait_for_media(&player);
        player.action(0).unwrap();
        drop(player);
        unsafe { DestroyWindow(window); }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            if let Some((actor, methods)) = self.interface() {
                unsafe {
                    (methods.shutdown)(actor);
                    (methods.release)(actor);
                }
            }
            unsafe {
                if !self.video.is_null() { DestroyWindow(self.video); }
                if self.com { CoUninitialize(); }
                FreeLibrary(self.module);
            }
        }
    }
}

#[cfg(windows)]
pub use windows::Player;

#[cfg(not(windows))]
pub struct Player;

#[cfg(not(windows))]
impl Player {
    pub fn open(_: &slint::Window, _: Format, _: &str) -> Result<Self, String> {
        Err("La lecture intégrée de médias est disponible sous Windows.".into())
    }
    pub fn action(&self, _: i32) -> Result<(), String> { Ok(()) }
    pub fn ready(&self) -> bool { false }
    pub fn playing(&self) -> bool { false }
    pub fn bounds(&self, _: i32, _: i32, _: i32, _: i32) {}
    pub fn redraw(&self) {}
}
