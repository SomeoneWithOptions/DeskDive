//! Same-executable PipeWire capture helper dispatch, before CLI initialization.
//! Each record has the supervisor's u32be length prefix. Requests are consecutive
//! u64be counters. Zero binds the helper PID, one probes geometry, and each
//! subsequent request asks for exactly one fresh frame.
mod gst;

use super::{DesktopError, FRAME_LIMIT, FRAME_WAIT, Frame, failed};
use crate::subprocess::{Helper, HelperConfig, HelperError, HelperKind, OsSupervisor};
use tokio_util::sync::CancellationToken;

use std::{
    io::{self, Read, Write},
    os::fd::OwnedFd,
    path::PathBuf,
    process::ExitCode,
    sync::OnceLock,
    time::{Duration, Instant},
};

const ARG: &str = "--deskdive-pipewire-capture";
pub(super) static HELPER_EXE: OnceLock<PathBuf> = OnceLock::new();

pub fn try_run_helper() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(ARG.as_ref()) {
        // As for OCR/UIA, only re-execute a host with early dispatch.
        let _ = HELPER_EXE.set(std::env::current_exe().ok()?);
        return None;
    }
    // GStreamer loads plugins from user-writable directories.
    if crate::privilege::discard().is_err() {
        return Some(ExitCode::FAILURE);
    }
    let target = args.next();
    let target = target.as_ref().and_then(|arg| arg.to_str());
    // Never interpolate arbitrary CLI strings into a GStreamer pipeline.
    let Some(target) = target.filter(|s| valid_target(s)) else {
        return Some(ExitCode::FAILURE);
    };
    // SAFETY: fd 3 was installed by the supervisor. Don't pass it to the
    // GStreamer plugin scanner or any other executable.
    if args.next().is_some() || unsafe { libc::fcntl(3, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
        return Some(ExitCode::FAILURE);
    }
    // Best effort. A wider pipe reduces wakeups for multi-megabyte replies.
    // SAFETY: this only adjusts the child stdout pipe's capacity.
    unsafe { libc::fcntl(1, libc::F_SETPIPE_SZ, 1 << 20) };
    let source = format!("pipewiresrc fd=3 {target} keepalive-time=250");
    Some(
        match serve(io::stdin().lock(), io::stdout().lock(), &source) {
            Ok(()) => ExitCode::SUCCESS,
            Err(_) => ExitCode::FAILURE,
        },
    )
}

fn valid_target(value: &str) -> bool {
    let Some((key, id)) = value.split_once('=') else {
        return false;
    };
    id.bytes().all(|b| b.is_ascii_digit())
        && match key {
            "path" => id.parse::<u32>().is_ok(),
            "target-object" => id.parse::<u64>().is_ok(),
            _ => false,
        }
}

fn serve(mut input: impl Read, mut output: impl Write, source: &str) -> io::Result<()> {
    let mut pipeline = None;
    for serial in 0u64.. {
        let mut request = [0u8; 12];
        if input.read(&mut request[..1])? == 0 {
            return Ok(());
        }
        input.read_exact(&mut request[1..4])?;
        if request[..4] != 8u32.to_be_bytes() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        input.read_exact(&mut request[4..])?;
        if request[4..] != serial.to_be_bytes() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if serial == 0 {
            output.write_all(&4u32.to_be_bytes())?;
            output.write_all(&std::process::id().to_be_bytes())?;
        } else {
            let stream = pipeline.get_or_insert_with(|| gst::Pipeline::new(source));
            match stream
                .as_mut()
                .map_err(|e| *e)
                .and_then(|p| p.reply(serial, &mut output))
            {
                Ok(sent) => sent?,
                Err(reason) => {
                    output.write_all(&9u32.to_be_bytes())?;
                    output.write_all(&serial.to_be_bytes())?;
                    output.write_all(&[reason as u8])?;
                    output.flush()?;
                    // Keep the framed transport alive until the supervisor
                    // consumes the terminal reply and cancels the helper.
                    return if input.read(&mut [0])? == 0 {
                        Ok(())
                    } else {
                        Err(io::ErrorKind::InvalidData.into())
                    };
                }
            }
        }
        output.flush()?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Failure {
    Runtime = 1,
    Caps = 2,
    Capture = 3,
}

fn size(width: u32, height: u32) -> Result<usize, Failure> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .filter(|n| (1..=super::FRAME_LIMIT).contains(n))
        .ok_or(Failure::Capture)
}

// Keep the header in a separate record: the supervisor's payload Vec can
// become the RgbaImage allocation, including at the exact 128 MiB limit.
fn write_header(output: &mut impl Write, serial: u64, width: u32, height: u32) -> io::Result<()> {
    output.write_all(&16u32.to_be_bytes())?;
    output.write_all(&serial.to_be_bytes())?;
    output.write_all(&width.to_be_bytes())?;
    output.write_all(&height.to_be_bytes())
}

fn header(serial: u64, bytes: &[u8]) -> Result<Option<(u32, u32)>, Failure> {
    if !bytes.starts_with(&serial.to_be_bytes()) {
        return Err(Failure::Capture);
    }
    // Terminal statuses have a distinct record size. Invalid dimensions
    // (including 0x1 and 0x2) cannot signal a downgrade.
    if let [status] = bytes[8..] {
        return match status {
            s if s == Failure::Runtime as u8 || s == Failure::Caps as u8 => Ok(None),
            _ => Err(Failure::Capture),
        };
    }
    if bytes.len() != 16 {
        return Err(Failure::Capture);
    }
    let width = u32::from_be_bytes(bytes[8..12].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[12..].try_into().unwrap());
    size(width, height)?;
    Ok(Some((width, height)))
}

struct Plane<'a> {
    data: &'a [u8],
    width: u32,
    height: u32,
    offset: usize,
    stride: isize,
}

impl<'a> Plane<'a> {
    fn new(
        data: &'a [u8],
        width: u32,
        height: u32,
        offset: usize,
        stride: i32,
    ) -> Result<Self, Failure> {
        size(width, height)?;
        let row = width as usize * 4;
        let stride = stride as isize;
        let last = stride
            .checked_mul((height - 1) as isize)
            .and_then(|delta| offset.checked_add_signed(delta))
            .ok_or(Failure::Capture)?;
        if data.len() > super::FRAME_LIMIT
            || stride.unsigned_abs() < row
            || offset
                .max(last)
                .checked_add(row)
                .is_none_or(|end| end > data.len())
        {
            return Err(Failure::Capture);
        }
        Ok(Self {
            data,
            width,
            height,
            offset,
            stride,
        })
    }

    fn reply(&self, serial: u64, output: &mut impl Write) -> io::Result<()> {
        write_header(output, serial, self.width, self.height)?;
        if serial == 1 {
            return Ok(());
        }
        let row = self.width as usize * 4;
        let len = row * self.height as usize;
        output.write_all(&(len as u32).to_be_bytes())?;
        if self.stride == row as isize {
            return output.write_all(&self.data[self.offset..self.offset + len]);
        }
        for y in 0..self.height {
            let start = self
                .offset
                .checked_add_signed(y as isize * self.stride)
                .unwrap();
            output.write_all(&self.data[start..start + row])?;
        }
        Ok(())
    }
}

pub(super) struct Client {
    helper: Box<dyn Helper>,
    pid: u32,
    serial: u64,
}

fn transport(error: HelperError) -> DesktopError {
    failed(format!("PipeWire capture helper: {error:?}"))
}

impl Client {
    pub(super) async fn start(target: &str, remote: OwnedFd) -> Result<Self, DesktopError> {
        let mut config = HelperConfig::new(
            HelperKind::PipeWireCapture,
            HELPER_EXE
                .get()
                .cloned()
                .ok_or_else(|| failed("capture helper not registered"))?,
            8,
            FRAME_LIMIT,
        );
        config.timeout = FRAME_WAIT;
        config.args = vec![ARG.into(), target.into()];
        // Finish the bounded PID exchange before the first cancellable pull.
        // No GStreamer code runs before this acknowledgement.
        let helper = OsSupervisor
            .spawn_with_fd3(config, remote, CancellationToken::new())
            .await
            .map_err(transport)?;
        helper
            .send(0u64.to_be_bytes().to_vec())
            .await
            .map_err(transport)?;
        let pid = u32::from_be_bytes(
            helper
                .receive()
                .await
                .map_err(transport)?
                .try_into()
                .map_err(|_| failed("invalid helper acknowledgement"))?,
        );
        if pid == 0 || pid > i32::MAX as u32 {
            return Err(failed("invalid helper PID"));
        }
        Ok(Self {
            helper,
            pid,
            serial: 0,
        })
    }

    // None is reserved for explicit missing runtime/unsupported format
    // replies. Malformed, incomplete and late replies always fail closed.
    pub(super) async fn request(&mut self) -> Result<Option<Frame>, DesktopError> {
        let started_at = Instant::now();
        self.serial += 1;
        self.helper
            .send(self.serial.to_be_bytes().to_vec())
            .await
            .map_err(transport)?;
        let reply = self.helper.receive().await.map_err(transport)?;
        let Some((width, height)) =
            header(self.serial, &reply).map_err(|_| failed("invalid PipeWire capture"))?
        else {
            return Ok(None);
        };
        let bytes = if self.serial == 1 {
            Vec::new()
        } else {
            let pixels = self.helper.receive().await.map_err(transport)?;
            if size(width, height) != Ok(pixels.len()) {
                return Err(failed("wrong PipeWire frame length"));
            }
            pixels
        };
        Ok(Some(Frame {
            raw: true,
            bytes,
            width,
            height,
            started_at,
        }))
    }

    fn running(&self) -> bool {
        // The supervisor alone reaps the leader. WNOWAIT observes it until
        // the final wait(), including while the process group is being killed.
        // SAFETY: waitid writes one siginfo_t and never consumes the status.
        unsafe {
            let mut info = std::mem::zeroed();
            libc::waitid(
                libc::P_PID,
                self.pid,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            ) == 0
                || io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
        }
    }

    pub(super) async fn retire(&self) {
        self.helper.cancel();
        while self.running() {
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_runtime_or_caps_can_request_png() {
        for (status, fallback) in [
            (1, true),
            (2, true),
            (3, false),
            (0, false),
            (u8::MAX, false),
        ] {
            let mut status_record = 5u64.to_be_bytes().to_vec();
            status_record.push(status);
            assert_eq!(
                header(5, &status_record).is_ok_and(|h| h.is_none()),
                fallback
            );
            assert!(header(6, &status_record).is_err());
            let mut malformed = vec![];
            write_header(&mut malformed, 5, 0, u32::from(status)).unwrap();
            assert!(header(5, &malformed[4..]).is_err());
        }
        for target in [
            "path=",
            "path=-1",
            "path=1 ! fakesink",
            "target-object=1 fd=0",
            "fd=3",
        ] {
            assert!(!valid_target(target));
        }
    }

    #[test]
    fn live_appsink_delivers_rgba_only_on_request() {
        use std::os::unix::net::UnixStream;
        let (mut client, server) = UnixStream::pair().unwrap();
        let task = std::thread::spawn(move || {
            serve(
                server.try_clone().unwrap(),
                server,
                "videotestsrc is-live=true pattern=red ! video/x-raw,width=7,height=3,framerate=30/1",
            )
        });
        client.set_read_timeout(Some(FRAME_WAIT * 2)).unwrap();
        for serial in 0u64..=3 {
            client.write_all(&8u32.to_be_bytes()).unwrap();
            client.write_all(&serial.to_be_bytes()).unwrap();
            let mut length = [0; 4];
            client.read_exact(&mut length).unwrap();
            let length = u32::from_be_bytes(length) as usize;
            assert!(length <= 16);
            let mut reply = vec![0; length];
            client.read_exact(&mut reply).unwrap();
            if serial == 0 {
                assert_eq!(reply, std::process::id().to_be_bytes());
                continue;
            }
            if serial == 1 && reply.len() == 9 && reply[8] == Failure::Runtime as u8 {
                // The test plugin and runtime are optional on build hosts.
                break;
            }
            assert_eq!(header(serial, &reply).unwrap(), Some((7, 3)));
            if serial > 1 {
                let mut pixels = [0; 4 + 7 * 3 * 4];
                client.read_exact(&mut pixels).unwrap();
                assert_eq!(pixels[..4], 84u32.to_be_bytes());
                assert!(
                    pixels[4..]
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| *p == [255, 0, 0, 255])
                );
            }
            // Leave the live source producing several new buffers.
            client
                .set_read_timeout(Some(Duration::from_millis(100)))
                .unwrap();
            assert!(matches!(
                client.read(&mut [0]).unwrap_err().kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ));
            client.set_read_timeout(Some(FRAME_WAIT * 2)).unwrap();
        }
        drop(client);
        task.join().unwrap().unwrap();
    }

    #[test]
    fn a_pipeline_content_error_is_terminal() {
        let mut pipeline =
            match gst::Pipeline::new("videotestsrc is-live=true ! identity error-after=1") {
                Ok(pipeline) => pipeline,
                Err(Failure::Runtime) => return,
                Err(e) => panic!("{e:?}"),
            };
        let mut wire = vec![];
        assert!(matches!(
            pipeline.reply(1, &mut wire),
            Err(Failure::Capture)
        ));
        assert!(wire.is_empty());
    }

    #[test]
    fn binary_reply_drops_row_padding_and_rechecks_each_layout() {
        let mut wire = Vec::new();
        let bytes = [77, 0, 10, 255, 255, 99, 98, 97, 96, 9, 8, 7, 255];
        let frame = Plane::new(&bytes, 1, 2, 1, 8).unwrap();
        frame.reply(2, &mut wire).unwrap();
        assert_eq!(&wire[..4], &16u32.to_be_bytes());
        assert_eq!(header(2, &wire[4..20]).unwrap(), Some((1, 2)));
        assert_eq!(&wire[20..], &[0, 0, 0, 8, 0, 10, 255, 255, 9, 8, 7, 255]);
        assert!(header(3, &wire[4..20]).is_err());
        assert!(header(2, &wire[4..19]).is_err());
        wire.clear();
        Plane::new(&bytes, 2, 1, 0, 8)
            .unwrap()
            .reply(3, &mut wire)
            .unwrap();
        assert_eq!(header(3, &wire[4..20]).unwrap(), Some((2, 1)));
        assert_eq!(&wire[24..], &bytes[..8]);
        wire.clear();
        Plane::new(&bytes, 1, 2, 9, -8)
            .unwrap()
            .reply(4, &mut wire)
            .unwrap();
        assert_eq!(&wire[24..], &[9, 8, 7, 255, 0, 10, 255, 255]);
        for (offset, stride) in [(1, 3), (0, -8), (2, 8), (usize::MAX, 8), (0, i32::MIN)] {
            assert!(Plane::new(&bytes, 1, 2, offset, stride).is_err());
        }
        assert_eq!(size(8192, 4096), Ok(128 * 1024 * 1024));
        for (w, h) in [(8192, 4097), (u32::MAX, u32::MAX), (0, 1), (1, 0)] {
            assert!(size(w, h).is_err());
        }
    }
}
