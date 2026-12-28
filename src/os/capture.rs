//! Windows Graphics Capture (WGC) client-area frame capture, downscaling, and cursor ring overlay.

use std::io::Cursor;
use std::sync::{Arc, Mutex};

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use thiserror::Error;

use crate::config::ImageFormatChoice;
use crate::os::focus::{ClientRect, CursorState, TargetWindowSnapshot};

/// Raw unpadded RGBA8 image frame captured from the target window client area.
#[derive(Debug, Clone)]
pub struct RawRgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Output encoded image returned by `observe`.
#[derive(Debug, Clone)]
pub struct EncodedFrame {
    pub bytes: Vec<u8>,
    pub mime_type: &'static str,
    pub image_width: u32,
    pub image_height: u32,
    pub cursor_pos_image: Option<(i32, i32)>,
}

/// Capture errors returned by [`FrameCapture`] or [`process_frame`].
#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("no target window available to capture")]
    WindowNotFound,
    #[error("capture session closed before delivering a frame")]
    SessionClosed,
    #[error("capture failed: {0}")]
    Backend(String),
    #[error("image encoding failed: {0}")]
    Encode(String),
}

/// Trait seam for capturing raw client-area frames from a target window.
pub trait FrameCapture: Send + Sync {
    /// Captures a single client-area RGBA8 frame for `snapshot`.
    ///
    /// # Errors
    /// Returns [`CaptureError`] if the capture fails or produces no frame.
    fn capture_client(&self, snapshot: &TargetWindowSnapshot)
    -> Result<RawRgbaFrame, CaptureError>;
}

/// Deterministic in-memory [`FrameCapture`] returning a fixed synthetic frame.
#[derive(Debug, Clone)]
pub struct FakeFrameCapture {
    frame: Arc<Mutex<RawRgbaFrame>>,
}

impl FakeFrameCapture {
    /// Creates a fake frame capture returning a solid-color RGBA frame.
    #[must_use]
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut buf = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..(width * height) {
            buf.extend_from_slice(&rgba);
        }
        Self {
            frame: Arc::new(Mutex::new(RawRgbaFrame {
                width,
                height,
                rgba: buf,
            })),
        }
    }
}

impl FrameCapture for FakeFrameCapture {
    fn capture_client(
        &self,
        _snapshot: &TargetWindowSnapshot,
    ) -> Result<RawRgbaFrame, CaptureError> {
        Ok(self
            .frame
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone())
    }
}

/// Downscales `raw` preserving aspect ratio to fit within `(max_width, max_height)`,
/// optionally draws a crisp 2-px high-contrast cursor ring in `Visible2D` mode, and
/// encodes to JPEG or PNG.
///
/// # Errors
/// Returns [`CaptureError`] if pixel dimensions mismatch or encoding fails.
pub fn process_frame(
    raw: &RawRgbaFrame,
    max_width: u32,
    max_height: u32,
    cursor: CursorState,
    draw_cursor_hint: bool,
    format: ImageFormatChoice,
    jpeg_quality: u8,
) -> Result<EncodedFrame, CaptureError> {
    let img_buf = RgbaImage::from_raw(raw.width, raw.height, raw.rgba.clone())
        .ok_or_else(|| CaptureError::Encode("invalid RGBA buffer length".to_string()))?;

    let (target_w, target_h) = fit_dimensions(raw.width, raw.height, max_width, max_height);
    let mut resized = if target_w == raw.width && target_h == raw.height {
        img_buf
    } else {
        image::imageops::resize(&img_buf, target_w, target_h, FilterType::Triangle)
    };

    let cursor_pos_image = match cursor {
        CursorState::Visible2D { x, y } if raw.width > 0 && raw.height > 0 => {
            let sx = ((f64::from(x) * f64::from(target_w)) / f64::from(raw.width)).round() as i32;
            let sy = ((f64::from(y) * f64::from(target_h)) / f64::from(raw.height)).round() as i32;
            let cx = sx.clamp(0, target_w.saturating_sub(1) as i32);
            let cy = sy.clamp(0, target_h.saturating_sub(1) as i32);
            if draw_cursor_hint {
                draw_cursor_ring(&mut resized, cx, cy);
            }
            Some((cx, cy))
        }
        CursorState::Visible2D { .. } | CursorState::Locked3D => None,
    };

    let dyn_img = DynamicImage::ImageRgba8(resized);
    let mut out = Vec::new();
    let mime_type = match format {
        ImageFormatChoice::Jpeg => {
            let rgb = dyn_img.to_rgb8();
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, jpeg_quality);
            encoder
                .encode_image(&rgb)
                .map_err(|e| CaptureError::Encode(e.to_string()))?;
            "image/jpeg"
        }
        ImageFormatChoice::Png => {
            dyn_img
                .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
                .map_err(|e| CaptureError::Encode(e.to_string()))?;
            "image/png"
        }
    };

    Ok(EncodedFrame {
        bytes: out,
        mime_type,
        image_width: target_w,
        image_height: target_h,
        cursor_pos_image,
    })
}

/// Computes aspect-preserving target dimensions fitting inside `(max_w, max_h)`.
#[must_use]
pub fn fit_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (src_w.max(1), src_h.max(1));
    }
    if src_w <= max_w && src_h <= max_h {
        return (src_w, src_h);
    }
    let scale = (f64::from(max_w) / f64::from(src_w)).min(f64::from(max_h) / f64::from(src_h));
    let w = (f64::from(src_w) * scale).round().max(1.0) as u32;
    let h = (f64::from(src_h) * scale).round().max(1.0) as u32;
    (w.min(max_w), h.min(max_h))
}

/// Draws a high-contrast 2-pixel magenta outer ring + cyan inner ring + crosshair ticks.
fn draw_cursor_ring(img: &mut RgbaImage, cx: i32, cy: i32) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let magenta = Rgba([255, 0, 220, 255]);
    let cyan = Rgba([0, 255, 255, 255]);

    for dy in -12..=12_i32 {
        for dx in -12..=12_i32 {
            let px = cx + dx;
            let py = cy + dy;
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            let r2 = dx * dx + dy * dy;
            if (64..=100).contains(&r2) {
                img.put_pixel(px as u32, py as u32, magenta);
            } else if (36..=63).contains(&r2) {
                img.put_pixel(px as u32, py as u32, cyan);
            } else if ((dx.abs() <= 1 && (4..=12).contains(&dy.abs()))
                || (dy.abs() <= 1 && (4..=12).contains(&dx.abs())))
                && r2 <= 144
            {
                img.put_pixel(px as u32, py as u32, magenta);
            }
        }
    }
}

/// Computes crop bounds `(start_x, start_y, end_x, end_y)` of `client` inside the WGC window frame.
#[must_use]
pub fn compute_client_crop(
    window_left: i32,
    window_top: i32,
    client: ClientRect,
    frame_w: u32,
    frame_h: u32,
) -> (u32, u32, u32, u32) {
    let sx = (client.left - window_left).max(0) as u32;
    let sy = (client.top - window_top).max(0) as u32;
    let ex = sx.saturating_add(client.width).min(frame_w);
    let ey = sy.saturating_add(client.height).min(frame_h);
    if sx < ex && sy < ey {
        (sx, sy, ex, ey)
    } else {
        (0, 0, frame_w, frame_h)
    }
}

/// Production Windows Graphics Capture single-frame client capture.
#[cfg(windows)]
#[derive(Debug, Default, Clone, Copy)]
pub struct WgcFrameCapture;

#[cfg(windows)]
impl FrameCapture for WgcFrameCapture {
    fn capture_client(
        &self,
        snapshot: &TargetWindowSnapshot,
    ) -> Result<RawRgbaFrame, CaptureError> {
        use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
        use windows_capture::frame::Frame;
        use windows_capture::graphics_capture_api::InternalCaptureControl;
        use windows_capture::monitor::Monitor;
        use windows_capture::settings::{
            ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
            MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
        };
        use windows_capture::window::Window;

        struct Flags {
            window_left: i32,
            window_top: i32,
            client: ClientRect,
            fullscreen: bool,
            out: Arc<Mutex<Option<RawRgbaFrame>>>,
        }

        struct SingleFrameHandler {
            flags: Flags,
        }

        impl GraphicsCaptureApiHandler for SingleFrameHandler {
            type Flags = Flags;
            type Error = Box<dyn std::error::Error + Send + Sync>;

            fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
                Ok(Self { flags: ctx.flags })
            }

            fn on_frame_arrived(
                &mut self,
                frame: &mut Frame,
                capture_control: InternalCaptureControl,
            ) -> Result<(), Self::Error> {
                let (width, height, data) = if self.flags.fullscreen {
                    let w = frame.width();
                    let h = frame.height();
                    let full = frame.buffer()?;
                    let mut scratch = Vec::new();
                    let bytes = full.as_nopadding_buffer(&mut scratch).to_vec();
                    (w, h, bytes)
                } else {
                    let (sx, sy, ex, ey) = compute_client_crop(
                        self.flags.window_left,
                        self.flags.window_top,
                        self.flags.client,
                        frame.width(),
                        frame.height(),
                    );
                    let crop_w = ex - sx;
                    let crop_h = ey - sy;
                    let cropped = frame.buffer_crop(sx, sy, ex, ey)?;
                    let mut scratch = Vec::new();
                    let bytes = cropped.as_nopadding_buffer(&mut scratch).to_vec();
                    (crop_w, crop_h, bytes)
                };
                if let Ok(mut slot) = self.flags.out.lock() {
                    *slot = Some(RawRgbaFrame {
                        width,
                        height,
                        rgba: data,
                    });
                }
                capture_control.stop();
                Ok(())
            }

            fn on_closed(&mut self) -> Result<(), Self::Error> {
                Ok(())
            }
        }

        let out = Arc::new(Mutex::new(None));
        if snapshot.is_fullscreen() {
            let monitor = Monitor::primary().map_err(|_| CaptureError::WindowNotFound)?;
            let settings = Settings::new(
                monitor,
                CursorCaptureSettings::WithCursor,
                DrawBorderSettings::WithoutBorder,
                SecondaryWindowSettings::Default,
                MinimumUpdateIntervalSettings::Default,
                DirtyRegionSettings::Default,
                ColorFormat::Rgba8,
                Flags {
                    window_left: 0,
                    window_top: 0,
                    client: snapshot.client_rect,
                    fullscreen: true,
                    out: out.clone(),
                },
            );
            SingleFrameHandler::start(settings)
                .map_err(|e| CaptureError::Backend(e.to_string()))?;
        } else {
            let hwnd_ptr = snapshot.hwnd as *mut std::ffi::c_void;
            let window = Window::from_raw_hwnd(hwnd_ptr);
            if !window.is_valid() {
                return Err(CaptureError::WindowNotFound);
            }

            let (win_left, win_top) = window_frame_origin(snapshot.hwnd, snapshot.client_rect);
            let settings = Settings::new(
                window,
                CursorCaptureSettings::WithCursor,
                DrawBorderSettings::WithoutBorder,
                SecondaryWindowSettings::Default,
                MinimumUpdateIntervalSettings::Default,
                DirtyRegionSettings::Default,
                ColorFormat::Rgba8,
                Flags {
                    window_left: win_left,
                    window_top: win_top,
                    client: snapshot.client_rect,
                    fullscreen: false,
                    out: out.clone(),
                },
            );

            SingleFrameHandler::start(settings)
                .map_err(|e| CaptureError::Backend(e.to_string()))?;
        }

        let frame = out
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .ok_or(CaptureError::SessionClosed)?;
        Ok(frame)
    }
}

#[cfg(windows)]
fn window_frame_origin(hwnd: isize, fallback: ClientRect) -> (i32, i32) {
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let h = hwnd as HWND;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: Querying DWM extended frame bounds for a valid HWND into a stack `RECT`.
    let hr = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut rect).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if hr == 0 {
        return (rect.left, rect.top);
    }
    // SAFETY: Fallback window rect query into a stack `RECT`.
    if unsafe { GetWindowRect(h, &raw mut rect) } != 0 {
        return (rect.left, rect.top);
    }
    (fallback.left, fallback.top)
}

#[cfg(test)]
mod tests {
    use super::{compute_client_crop, fit_dimensions};
    use crate::os::focus::ClientRect;

    #[test]
    fn fits_dimensions_preserving_aspect_ratio() {
        assert_eq!(fit_dimensions(1920, 1080, 1280, 720), (1280, 720));
        assert_eq!(fit_dimensions(2560, 1080, 1280, 720), (1280, 540));
        assert_eq!(fit_dimensions(800, 600, 1280, 720), (800, 600));
    }

    #[test]
    fn computes_clamped_client_crop_inside_window_bounds() {
        let client = ClientRect {
            left: 108,
            top: 131,
            width: 1280,
            height: 720,
        };
        assert_eq!(
            compute_client_crop(100, 100, client, 1296, 759),
            (8, 31, 1288, 751)
        );
    }
}
