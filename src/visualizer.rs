use image::RgbImage;

mod paper;
mod perspective;

fn luma(px: &[u8]) -> u8 {
    ((54 * u32::from(px[0]) + 183 * u32::from(px[1]) + 19 * u32::from(px[2]) + 128) >> 8) as u8
}

pub type Region = [f32; 4];

pub fn region(x: f32, y: f32, x2: f32, y2: f32) -> Region {
    [x.min(x2), y.min(y2), x.max(x2), y.max(y2)].map(|v| v.clamp(0.0, 1.0))
}

pub fn capture(source: &RgbImage, area: Region) -> Result<Vec<u8>, String> {
    let (w,h) = source.dimensions();
    let [l,t,r,b] = area;
    let (l,t,r,b) = ((l*w as f32).floor() as u32, (t*h as f32).floor() as u32,
        ((r*w as f32).ceil() as u32).min(w), ((b*h as f32).ceil() as u32).min(h));
    if r <= l || b <= t { return Err("La zone de capture est vide.".into()); }
    let cut = image::imageops::crop_imm(source, l, t, r-l, b-t).to_image();
    let mut buffer = std::io::Cursor::new(Vec::new());
    cut.write_to(&mut buffer, image::ImageFormat::Png).map_err(|error| error.to_string())?;
    Ok(buffer.into_inner())
}

fn cahier(source: RgbImage, detector: &mut perspective::Detector, strength: u8) -> RgbImage {
    let (w,h) = source.dimensions();
    let mut image = image::RgbaImage::from_fn(w,h, |x,y| {
        let p = source[(x,y)];
        image::Rgba([p[0],p[1],p[2],255])
    });
    if let Some(corners) = detector.update(&image, std::time::Instant::now())
        && let Some(page) = perspective::rectify(&image, corners) { image = page; }
    let original = (strength < 100).then(|| image.clone());
    paper::classic(&mut image);
    paper::grid(&mut image, 20);
    RgbImage::from_fn(image.width(), image.height(), |x,y| {
        let px = image[(x,y)];
        let blend = |channel: usize| {
            let Some(original) = &original else { return px[channel] };
            let gain = u16::from(strength);
            ((u16::from(px[channel]) * gain + u16::from(original[(x,y)][channel]) * (100 - gain) + 50) / 100) as u8
        };
        image::Rgb([blend(0), blend(1), blend(2)])
    })
}

#[cfg(windows)]
pub mod camera {
    use super::*;
    use std::{sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU8, Ordering}, mpsc}, thread};
    use windows::Win32::{Media::MediaFoundation::*, System::Com::*};

    static DEVICE_SESSION: Mutex<()> = Mutex::new(());

    pub struct Feed {
        stop: Arc<AtomicBool>,
        pub cahier: Arc<AtomicBool>,
        pub paused: Arc<AtomicBool>,
        pub strength: Arc<AtomicU8>,
        pub frame: Arc<Mutex<Option<RgbImage>>>,
        pub status: mpsc::Receiver<Result<Vec<String>, String>>,
    }
    impl Drop for Feed { fn drop(&mut self) { self.stop.store(true, Ordering::Relaxed); } }

    impl Feed {
        pub fn start(index: usize, enhanced: bool) -> Result<Self, String> {
            let stop = Arc::new(AtomicBool::new(false));
            let cahier = Arc::new(AtomicBool::new(enhanced));
            let worker_mode = Arc::clone(&cahier);
            let paused = Arc::new(AtomicBool::new(false));
            let worker_paused = Arc::clone(&paused);
            let strength = Arc::new(AtomicU8::new(100));
            let worker_strength = Arc::clone(&strength);
            let frame = Arc::new(Mutex::new(None));
            let (send, status) = mpsc::channel();
            let (worker_stop, worker_frame) = (Arc::clone(&stop), Arc::clone(&frame));
            thread::Builder::new().name("tbiwan-camera".into()).spawn(move || {
                let Ok(_session) = DEVICE_SESSION.lock() else { return };
                if worker_stop.load(Ordering::Relaxed) { return; }
                if let Err(error) = unsafe { run(index, &worker_stop, &worker_mode, &worker_paused, &worker_strength, &worker_frame, &send) } {
                    let _ = send.send(Err(error.to_string()));
                }
            }).map_err(|error| error.to_string())?;
            Ok(Self { stop, cahier, paused, strength, frame, status })
        }

        pub fn set_paused(&self, paused: bool) {
            if let Ok(mut slot) = self.frame.lock() {
                self.paused.store(paused, Ordering::Relaxed);
                *slot = None;
            }
        }
    }

    struct Com;
    impl Drop for Com { fn drop(&mut self) { unsafe { CoUninitialize(); } } }
    struct Media;
    impl Drop for Media { fn drop(&mut self) { unsafe { let _ = MFShutdown(); } } }
    struct Source(IMFMediaSource);
    impl Drop for Source { fn drop(&mut self) { unsafe { let _ = self.0.Shutdown(); } } }

    unsafe fn run(index: usize, stop: &AtomicBool, enhanced: &AtomicBool, paused: &AtomicBool, strength: &AtomicU8, frame: &Mutex<Option<RgbImage>>, status: &mpsc::Sender<Result<Vec<String>, String>>) -> windows::core::Result<()> {
        // COM objects are created, read and released on the same worker thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let _com = Com;
            MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
            let _media = Media;
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)?;
            let attrs = attrs.unwrap();
            attrs.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
            let mut list = std::ptr::null_mut();
            let mut count = 0;
            MFEnumDeviceSources(&attrs, &mut list, &mut count)?;
            let mut cameras = Vec::new();
            if !list.is_null() {
                for i in 0..count as usize { if let Some(camera) = list.add(i).read() { cameras.push(camera); } }
                CoTaskMemFree(Some(list.cast()));
            }
            let names = cameras.iter().enumerate().map(|(i,camera)| {
                let mut name = windows::core::PWSTR::null();
                let mut size = 0;
                if camera.GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut name, &mut size).is_ok() && !name.is_null() {
                    let result = String::from_utf16_lossy(std::slice::from_raw_parts(name.0, size as usize));
                    CoTaskMemFree(Some(name.0.cast()));
                    result
                } else { format!("Caméra {}", i+1) }
            }).collect();
            let _ = status.send(Ok(names));
            let Some(camera) = cameras.get(index) else { return Ok(()) };
            if stop.load(Ordering::Relaxed) { return Ok(()); }
            let source = Source(camera.ActivateObject::<IMFMediaSource>()?);
            let mut options = None;
            MFCreateAttributes(&mut options, 1)?;
            let options = options.unwrap();
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromMediaSource(&source.0, &options)?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let native = (0..100).map_while(|i| reader.GetNativeMediaType(stream, i).ok())
                .filter_map(|ty| { let dim = ty.GetUINT64(&MF_MT_FRAME_SIZE).ok()?; let (w,h) = (dim >> 32, dim as u32);
                    (w <= 1920 && h <= 1080 && w > 0 && h > 0).then_some((w*u64::from(h),ty)) })
                .max_by_key(|(area,ty)| {
                    let rate = ty.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
                    let fps = ((rate >> 32) * 1000) / (rate as u32).max(1) as u64;
                    (fps.min(29900), *area, fps.min(60000))
                });
            if let Some((_, ty)) = native { let _ = reader.SetCurrentMediaType(stream, None, &ty); }
            let format = MFCreateMediaType()?;
            format.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            format.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(stream, None, &format)?;
            reader.SetStreamSelection(stream, true)?;
            let ty = reader.GetCurrentMediaType(stream)?;
            let size = ty.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w,h) = ((size >> 32) as u32, size as u32);
            if w == 0 || h == 0 || w > 4096 || h > 2160 { return Err(windows::core::Error::from_hresult(windows::core::HRESULT(0x80070057u32 as i32))); }
            let stride = ty.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|n| n as i32).unwrap_or_else(|_| MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.data1, w).unwrap_or(-(w as i32 * 4)));
            let pitch = stride.unsigned_abs() as usize;
            let mut detector = perspective::Detector::default();
            while !stop.load(Ordering::Relaxed) {
                let mut sample = None;
                let mut flags = 0;
                reader.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
                if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 | MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 { break; }
                let Some(sample) = sample else { continue };
                // Drain the capture stream while paused, or while the UI still has a frame to show.
                if paused.load(Ordering::Relaxed) || frame.lock().map_or(true, |slot| slot.is_some()) {
                    continue;
                }
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut data = std::ptr::null_mut();
                let mut length = 0;
                buffer.Lock(&mut data, None, Some(&mut length))?;
                let image = if !data.is_null() && pitch >= w as usize * 4 && pitch * h as usize <= length as usize {
                    let bytes = std::slice::from_raw_parts(data, length as usize);
                    let mut rgb = vec![0u8; (w*h*3) as usize];
                    for (row, dst) in rgb.chunks_exact_mut(w as usize * 3).enumerate() {
                        let row = if stride < 0 { h as usize-1-row } else { row };
                        for (out, px) in dst.chunks_exact_mut(3).zip(bytes[row*pitch..].chunks_exact(4)) {
                            out.copy_from_slice(&[px[2], px[1], px[0]]);
                        }
                    }
                    RgbImage::from_raw(w,h,rgb)
                } else { None };
                buffer.Unlock()?;
                if let Some(mut image) = image {
                    if enhanced.load(Ordering::Relaxed) { image = cahier(image, &mut detector, strength.load(Ordering::Relaxed)); }
                    if let Ok(mut slot) = frame.lock() && !paused.load(Ordering::Relaxed) {
                        *slot = Some(image);
                    }
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masked_capture_exports_only_the_selected_pixels() {
        let image = RgbImage::from_fn(80, 60, |x,y| image::Rgb([x as u8,y as u8,17]));
        let bytes = capture(&image, region(0.75,0.75,0.25,0.25)).unwrap();
        let cropped = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!(cropped.dimensions(), (40,30));
        assert_eq!(cropped[(0,0)].0, [20,15,17]);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "ouvre brièvement une caméra locale et ne conserve aucune trame"]
    fn camera_probe() {
        let feed = camera::Feed::start(0, false).unwrap();
        let names = feed.status.recv_timeout(std::time::Duration::from_secs(8)).unwrap().unwrap();
        if names.is_empty() { println!("Aucune caméra détectée."); return; }
        let next_frame = || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
            while std::time::Instant::now() < deadline {
                if let Some(frame) = feed.frame.lock().unwrap().take() { return frame; }
                if let Ok(Err(error)) = feed.status.try_recv() { panic!("{error}"); }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            panic!("Caméra détectée mais aucune trame reçue.");
        };
        let frame = next_frame();
        println!("Trame caméra : {} × {}", frame.width(), frame.height());
        feed.set_paused(true);
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(feed.frame.lock().unwrap().is_none());
        feed.set_paused(false);
        assert_eq!(next_frame().dimensions(), frame.dimensions());
        for enhanced in [false, true] {
            feed.cahier.store(enhanced, std::sync::atomic::Ordering::Relaxed);
            drop(next_frame());
            let start = std::time::Instant::now();
            for _ in 0..12 { drop(next_frame()); }
            println!("Cahier HD {enhanced} : {:.1} images/s", 12.0 / start.elapsed().as_secs_f32());
        }
    }
}
