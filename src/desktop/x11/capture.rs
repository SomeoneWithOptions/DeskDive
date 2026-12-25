mod composite;
mod scale;

use std::{
    borrow::Cow,
    fs::File,
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr::NonNull,
    sync::atomic::{AtomicBool, Ordering},
};

use x11rb::{
    image::{Image, PixelLayout},
    protocol::{
        render::{self, ConnectionExt as _},
        shm::{self, ConnectionExt as _},
        xproto::{Drawable, ImageFormat, ImageOrder, Visualtype},
    },
};

use super::*;

fn memfd(bytes: u32) -> io::Result<File> {
    // SAFETY: the name is NUL-terminated and a successful call returns a new fd.
    let fd = unsafe {
        libc::memfd_create(
            c"deskdive-x11".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: this File takes sole ownership of the descriptor returned above.
    let file = unsafe { File::from_raw_fd(fd) };
    file.set_len(bytes.into())?;
    // The X server needs a writable shared mapping. Only freeze the extent.
    // SAFETY: fd is live and F_ADD_SEALS takes an integer mask.
    if unsafe {
        libc::fcntl(
            fd,
            libc::F_ADD_SEALS,
            libc::F_SEAL_SHRINK | libc::F_SEAL_GROW,
        )
    } < 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

struct Segment {
    attachment: shm::SegWrapper<Arc<RustConnection>>,
    address: NonNull<u8>,
    bytes: usize,
}

// SAFETY: the mapping is owned by the segment, movable across threads, and
// exclusively borrowed from the capture mutex until conversion has finished.
unsafe impl Send for Segment {}

impl Drop for Segment {
    fn drop(&mut self) {
        // SAFETY: exactly the mapping created below, with no outstanding borrows.
        unsafe { libc::munmap(self.address.as_ptr().cast(), self.bytes) };
    }
}

impl Segment {
    fn create(conn: &Arc<RustConnection>, bytes: u32) -> XResult<Self> {
        let file = memfd(bytes)?;
        let id = conn.generate_id()?;
        conn.shm_attach_fd(id, OwnedFd::from(file.try_clone()?), false)?
            .check()?;
        let attachment = shm::SegWrapper::for_seg(conn.clone(), id);
        let bytes = usize::try_from(isize::try_from(bytes)?)?;
        // SAFETY: the sealed file covers the entire requested length. MAP_SHARED
        // makes server writes visible without giving this client write access.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                bytes,
                libc::PROT_READ,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error().into());
        }
        let Some(address) = NonNull::new(ptr.cast()) else {
            // SAFETY: a successful mapping at zero cannot back a Rust slice.
            unsafe { libc::munmap(ptr, bytes) };
            return Err("null SHM mapping".into());
        };
        Ok(Self {
            attachment,
            address,
            bytes,
        })
    }

    fn read(
        &mut self,
        conn: &RustConnection,
        drawable: Drawable,
        b: Rect,
        format: xproto::Format,
    ) -> XResult<&[u8]> {
        let reply = conn
            .shm_get_image(
                drawable,
                b.x.try_into()?,
                b.y.try_into()?,
                b.width.try_into()?,
                b.height.try_into()?,
                !0,
                ImageFormat::Z_PIXMAP.into(),
                self.attachment.seg(),
                0,
            )?
            .reply()?;
        let pad = u64::from(format.scanline_pad);
        let stride =
            (u64::from(b.width) * u64::from(format.bits_per_pixel)).div_ceil(pad) * (pad / 8);
        if reply.depth != format.depth
            || reply.size as usize > self.bytes
            || u64::from(reply.size) != stride * u64::from(b.height)
        {
            return Err("ShmGetImage geometry".into());
        }
        // SAFETY: the reply completes the only outstanding write to this
        // size-sealed mapping. The borrow ends before the next request.
        Ok(unsafe { std::slice::from_raw_parts(self.address.as_ptr(), reply.size as usize) })
    }
}

impl X11Desktop {
    pub fn blank_capture_diagnostic(
        frame: &RgbaImage,
        gnome_wayland: bool,
    ) -> Option<&'static str> {
        (gnome_wayland && crate::frame::is_blank(frame)).then_some(
            "GNOME XWayland returned a blank desktop. For capture only, use a Wayland-enabled build with --session wayland and approve monitor sharing in the GNOME portal (xdg-desktop-portal-gnome, gst-launch-1.0 and the PipeWire plugin). Stock GNOME lacks zwlr_layer_shell_v1 for a visible HUD. Follow guidance in the terminal or sign in to GNOME on Xorg with --session x11 for desktop control."
        )
    }
}

fn gnome_wayland() -> bool {
    let env = |key| std::env::var(key).unwrap_or_default().to_ascii_lowercase();
    let session = env("XDG_SESSION_TYPE");
    (session == "wayland" || (session.is_empty() && !env("WAYLAND_DISPLAY").is_empty()))
        && [
            "XDG_CURRENT_DESKTOP",
            "XDG_SESSION_DESKTOP",
            "DESKTOP_SESSION",
        ]
        .into_iter()
        .any(|key| {
            let name = env(key);
            name.contains("gnome") || name == "ubuntu"
        })
}

/// Only a capture owns the mapping and composition scratch. A handoff can
/// request their disposal even while the server is processing GetImage.
pub(super) struct Captures {
    current: Mutex<Option<Capture>>,
    retiring: AtomicBool,
}

impl Captures {
    pub(super) fn new(conn: &Arc<RustConnection>, screen: usize) -> XResult<Self> {
        Ok(Self {
            current: Mutex::new(Some(Capture::new(conn, screen)?)),
            retiring: AtomicBool::new(false),
        })
    }

    pub(super) fn uses_shm(&self) -> bool {
        self.current
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|c| c.readback.segment.is_some())
    }

    pub(super) fn grab(
        &self,
        conn: &Arc<RustConnection>,
        screen: usize,
        b: Rect,
        output: (u32, u32),
    ) -> XResult<RgbaImage> {
        if output.0 == 0 || output.1 == 0 || output.0 > b.width || output.1 > b.height {
            return Err("capture geometry".into());
        }
        let mut current = self.current.lock().unwrap();
        if current.is_none() {
            *current = Some(Capture::new(conn, screen)?);
        }
        let frame = current.as_mut().unwrap().grab(conn, b, output);
        drop(current);
        self.finish_retirement(conn);
        frame
    }

    pub(super) fn retire(&self, conn: &RustConnection) {
        self.retiring.store(true, Ordering::Release);
        self.finish_retirement(conn);
    }

    fn finish_retirement(&self, conn: &RustConnection) {
        if self.retiring.load(Ordering::Acquire)
            && let Ok(mut current) = self.current.try_lock()
        {
            *current = None;
            let _ = conn.flush();
            self.retiring.store(false, Ordering::Release);
        }
    }

    pub(super) fn idle(&self, conn: &RustConnection) -> bool {
        self.finish_retirement(conn);
        !self.retiring.load(Ordering::Acquire) && self.current.try_lock().is_ok()
    }
}

struct Capture {
    gnome_wayland: bool,
    key: ScreenKey,
    composite: Option<composite::CompositeCapture>,
    readback: Readback,
}

struct Readback {
    segment: Option<Segment>,
    render_format: Option<render::Pictformat>,
    visual: Visualtype,
    format: xproto::Format,
}

impl Capture {
    fn new(conn: &Arc<RustConnection>, screen: usize) -> XResult<Self> {
        let s = &conn.setup().roots[screen];
        let visual = *s
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == s.root_visual)
            .ok_or("root_visual")?;
        PixelLayout::from_visual_type(visual)?;
        let format = *conn
            .setup()
            .pixmap_formats
            .iter()
            .find(|f| f.depth == s.root_depth)
            .ok_or("root_depth")?;
        let segment = (|| -> XResult<_> {
            let version = conn.shm_query_version()?.reply()?;
            if (version.major_version, version.minor_version) < (1, 2) {
                return Err("MIT-SHM 1.2".into());
            }
            Segment::create(
                conn,
                u32::from(s.width_in_pixels)
                    .checked_mul(u32::from(s.height_in_pixels) * 4)
                    .ok_or("SHM size")?,
            )
        })()
        .ok();
        let gnome_wayland = gnome_wayland();
        if gnome_wayland {
            tracing::warn!(
                "GNOME may mask XWayland screenshots. Use --session wayland with the ScreenCast portal for capture only and follow guidance in the terminal. Stock GNOME lacks zwlr_layer_shell_v1 for a visible HUD. Sign in on Xorg for desktop control."
            );
        }
        let formats = (|| -> XResult<_> {
            conn.render_query_version(0, 11)?.reply()?;
            Ok(conn.render_query_pict_formats()?.reply()?)
        })()
        .ok();
        let render_format = formats.as_ref().and_then(|formats| {
            let visual = formats
                .screens
                .get(screen)?
                .depths
                .iter()
                .flat_map(|d| &d.visuals)
                .find(|v| v.visual == s.root_visual)?;
            formats
                .formats
                .iter()
                .find(|f| {
                    f.id == visual.format
                        && f.depth == s.root_depth
                        && f.type_ == render::PictType::DIRECT
                        && f.direct.alpha_mask == 0
                })
                .map(|f| f.id)
        });
        Ok(Self {
            gnome_wayland,
            key: ScreenKey::new(screen, s.root),
            composite: formats
                .as_ref()
                .zip(render_format)
                .and_then(|(formats, root_format)| {
                    composite::CompositeCapture::new(conn, screen, formats, root_format).ok()
                }),
            readback: Readback {
                segment,
                render_format,
                visual,
                format,
            },
        })
    }

    fn grab(
        &mut self,
        conn: &Arc<RustConnection>,
        b: Rect,
        output: (u32, u32),
    ) -> XResult<RgbaImage> {
        let frame = self.grab_frame(conn, b, output)?;
        if let Some(hint) = X11Desktop::blank_capture_diagnostic(&frame, self.gnome_wayland) {
            return Err(hint.into());
        }
        Ok(frame)
    }

    fn check_foreign_huds(&self, conn: &RustConnection, huds: &HudSnapshot) -> XResult<()> {
        // Pipeline property requests. Only tagged windows need a map-state
        // round trip, and a window destroyed since QueryTree can be ignored.
        let children = conn.query_tree(self.key.root)?.reply()?.children;
        // Headless readers must not create HUD atoms. Another process can
        // introduce them at any time after this connection was opened.
        let pill = conn.intern_atom(true, PILL_ATOM)?;
        let canvas = conn.intern_atom(true, CANVAS_ATOM)?;
        let panel = conn.intern_atom(true, PANEL_ATOM)?;
        let mut properties = Vec::new();
        for window in children {
            if !huds
                .windows
                .iter()
                .any(|h| h.surfaces().any(|id| id == window))
            {
                properties.push((window, conn.list_properties(window)?));
            }
        }
        let atoms = [
            pill.reply()?.atom,
            canvas.reply()?.atom,
            panel.reply()?.atom,
        ];
        for (window, cookie) in properties {
            if let Some(props) = skip_missing_window(cookie.reply())?
                && props.atoms.iter().any(|atom| atoms.contains(atom))
                && let Some(attrs) =
                    skip_missing_window(conn.get_window_attributes(window)?.reply())?
                && attrs.map_state == xproto::MapState::VIEWABLE
            {
                return Err(DesktopError::Unavailable(
                    "Another DeskDive HUD is visible on X11".into(),
                )
                .into());
            }
        }
        Ok(())
    }

    fn grab_frame(
        &mut self,
        conn: &Arc<RustConnection>,
        b: Rect,
        output: (u32, u32),
    ) -> XResult<RgbaImage> {
        // A worker can start, map or close during a readback. Retry with the
        // new set of surfaces, never publish a frame spanning the handover.
        for _ in 0..3 {
            let huds = self.key.huds();
            self.check_foreign_huds(conn, &huds)?;
            // During handover one owner's hide cannot cover the other
            // owner's windows, even on a display without a compositor.
            let guarded = huds.windows.iter().any(|h| {
                h.visible
                    && (h.composited || huds.windows.len() > 1 || output != (b.width, b.height))
            });
            let image = if guarded {
                match &mut self.composite {
                    Some(c) => c.capture(conn, &mut self.readback, &huds.windows, b, output),
                    None => Err("XComposite unavailable".into()),
                }
            } else {
                // Plain X11 Work pairs its own hide. Standalone observations
                // on uncomposited displays retain the raw screenshot contract.
                self.readback.read_drawable(conn, self.key.root, b, output)
            };
            if !huds.matches(&self.key.huds()) {
                continue;
            }
            if !guarded || image.is_ok() {
                return image;
            }
            tracing::debug!("X11 capture requires physical hide");
            if let Some(image) = self.grab_hidden(conn, b, output, &huds)? {
                return Ok(image);
            }
        }
        Err("HUD kept changing during capture".into())
    }

    fn grab_hidden(
        &mut self,
        conn: &RustConnection,
        b: Rect,
        output: (u32, u32),
        huds: &HudSnapshot,
    ) -> XResult<Option<RgbaImage>> {
        // Each hook waits for unmap, sync and compositor settling. Restore
        // every worker even when a later hook or the root readback fails.
        // The outermost physical hide owns stacking, including any HUD that
        // was already hidden by Work before this readback began.
        let mut restore = Vec::new();
        let mut result = (|| -> XResult<_> {
            for hud in huds.windows.iter().filter(|h| h.visible) {
                restore.push(&hud.hook);
                (hud.hook)(true)?;
            }
            let hidden = self.key.huds();
            if hidden.windows.iter().any(|h| h.visible) {
                return Ok(None);
            }
            self.check_foreign_huds(conn, &hidden)?;
            let image = self
                .readback
                .read_drawable(conn, self.key.root, b, output)?;
            Ok(hidden.matches(&self.key.huds()).then_some(image))
        })();
        // A later worker may have failed before joining the unmap stack.
        // Remap it first so the outer owner restores server order last.
        for hook in restore.into_iter().rev() {
            if let Err(error) = hook(false) {
                result = Err(error.into());
            }
        }
        // A retired worker's weak hook can fail before it acknowledges hide.
        // Our own hide/restore changes epochs, but never membership.
        if !huds.same_registrations(&self.key.huds()) {
            return Ok(None);
        }
        result
    }
}

impl Readback {
    /// SHM failure retries the very same drawable, including named and
    /// reconstructed pixmaps. Only the capture strategy may select the root.
    fn read_pixels(
        &mut self,
        conn: &RustConnection,
        drawable: Drawable,
        b: Rect,
    ) -> XResult<RgbaImage> {
        let width = b.width.try_into()?;
        let height = b.height.try_into()?;
        let data = if let Some(seg) = &mut self.segment
            && let Ok(data) = seg.read(conn, drawable, b, self.format)
        {
            Cow::Borrowed(data)
        } else {
            self.segment = None;
            Cow::Owned(
                conn.get_image(
                    ImageFormat::Z_PIXMAP,
                    drawable,
                    b.x.try_into()?,
                    b.y.try_into()?,
                    width,
                    height,
                    !0,
                )?
                .reply()?
                .data,
            )
        };
        let order = conn.setup().image_byte_order;
        if self.format.bits_per_pixel == 32
            && order == ImageOrder::LSB_FIRST
            && (
                self.visual.red_mask,
                self.visual.green_mask,
                self.visual.blue_mask,
            ) == (0xff0000, 0xff00, 0xff)
        {
            let data = match data {
                // Swizzle directly into the owned frame without copying
                // a second full BGRA buffer from the mapping.
                Cow::Borrowed(bytes) => bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&[b, g, r, _]| [r, g, b, 255])
                    .collect::<Vec<_>>()
                    .into_flattened(),
                Cow::Owned(mut bytes) => {
                    for pixel in bytes.as_chunks_mut::<4>().0 {
                        pixel.swap(0, 2);
                        pixel[3] = 255;
                    }
                    bytes
                }
            };
            return RgbaImage::from_raw(b.width, b.height, data)
                .ok_or_else(|| "GetImage.data".into());
        }

        // 16-bit roots, deep color and non-native byte order use the setup's
        // actual scanline padding and visual masks.
        let image = Image::new(
            width,
            height,
            self.format.scanline_pad.try_into()?,
            self.format.depth,
            self.format.bits_per_pixel.try_into()?,
            order.try_into()?,
            data,
        )?;
        let layout = PixelLayout::from_visual_type(self.visual)?;
        Ok(RgbaImage::from_fn(b.width, b.height, |x, y| {
            let (r, g, b) = layout.decode(image.get_pixel(x as u16, y as u16));
            image::Rgba([(r >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8, 255])
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shm_fd_is_cloexec_and_only_size_sealed() -> io::Result<()> {
        let file = memfd(4096)?;
        let fd = file.as_raw_fd();
        // SAFETY: both queries take a live descriptor and no third argument.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        let seals = unsafe { libc::fcntl(fd, libc::F_GET_SEALS) };
        assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);
        assert_eq!(seals, libc::F_SEAL_SHRINK | libc::F_SEAL_GROW);
        assert_eq!(seals & libc::F_SEAL_WRITE, 0);
        assert!(file.set_len(4095).is_err());
        assert!(file.set_len(4097).is_err());
        Ok(())
    }

    #[test]
    fn retirement_does_not_wait_for_a_borrowed_capture() -> XResult<()> {
        if session::x11_display().is_none() {
            return Ok(());
        }
        let desktop = X11Desktop::new()?;
        let borrowed = desktop.capture.current.lock().unwrap();
        desktop.retire_native_captures();
        assert!(!desktop.native_captures_idle());
        drop(borrowed);
        assert!(desktop.native_captures_idle());
        assert!(!desktop.uses_shm());
        Ok(())
    }
}
