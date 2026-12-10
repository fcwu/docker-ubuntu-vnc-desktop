//! Screen frames from labwc through wlr-screencopy into shared memory.
//!
//! [`Capture`] keeps its own Wayland connection, opened while a WebRTC
//! peer is connected. `grab` with damage waits until the screen changes,
//! so an idle desktop costs nothing.

use std::fs::File;
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::{
    wl_buffer::WlBuffer, wl_output::WlOutput, wl_registry, wl_shm_pool::WlShmPool,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

use super::encoder;

/// One screen picture, rows without padding.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pix_fmt: &'static str,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Layout {
    format: Format,
    width: u32,
    height: u32,
    stride: u32,
}

#[derive(Default)]
struct State {
    layout: Option<Layout>,
    buffer_done: bool,
    y_invert: bool,
    ready: bool,
    failed: bool,
}

struct Shm {
    layout: Layout,
    file: File,
    pool: WlShmPool,
    buffer: WlBuffer,
}

impl Drop for Shm {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

pub struct Capture {
    conn: Connection,
    queue: EventQueue<State>,
    qh: QueueHandle<State>,
    manager: ZwlrScreencopyManagerV1,
    output: WlOutput,
    shm: WlShm,
    pool: Option<Shm>,
}

impl Capture {
    pub fn connect(socket: &Path) -> Result<Self> {
        let conn = Connection::from_socket(UnixStream::connect(socket)?)?;
        let (globals, queue) = registry_queue_init::<State>(&conn)?;
        let qh = queue.handle();
        let manager: ZwlrScreencopyManagerV1 = globals
            .bind(&qh, 1..=3, ())
            .context("labwc offers no zwlr_screencopy_manager_v1")?;
        let output: WlOutput = globals.bind(&qh, 1..=1, ()).context("no wl_output")?;
        let shm: WlShm = globals.bind(&qh, 1..=1, ()).context("no wl_shm")?;
        Ok(Self {
            conn,
            queue,
            qh,
            manager,
            output,
            shm,
            pool: None,
        })
    }

    /// The next frame. With `damage`, wait until the screen changes, at
    /// most until `deadline`; `None` means nothing changed by then.
    pub fn grab(&mut self, damage: bool, deadline: Instant) -> Result<Option<Frame>> {
        let mut st = State::default();
        let frame = self.manager.capture_output(1, &self.output, &self.qh, ());
        let v3 = self.manager.version() >= 3;
        let described = |s: &State| s.failed || (s.layout.is_some() && (!v3 || s.buffer_done));
        self.wait(&mut st, Instant::now() + Duration::from_secs(2), described)?;
        let layout = match st.layout {
            Some(l) if !st.failed => l,
            _ => {
                frame.destroy();
                bail!("screencopy offered no shared-memory buffer");
            }
        };
        let Some(pix_fmt) = encoder::pix_fmt(layout.format) else {
            frame.destroy();
            bail!("screencopy format {:?} is not supported", layout.format);
        };
        let buffer = self.buffer(layout)?;
        if damage {
            frame.copy_with_damage(&buffer);
        } else {
            frame.copy(&buffer);
        }
        self.wait(&mut st, deadline, |s| s.ready || s.failed)?;
        frame.destroy();
        let _ = self.conn.flush();
        if st.failed {
            bail!("screencopy failed");
        }
        if !st.ready {
            return Ok(None);
        }
        let data = self.read(layout, st.y_invert)?;
        Ok(Some(Frame {
            width: layout.width,
            height: layout.height,
            pix_fmt,
            data,
        }))
    }

    fn buffer(&mut self, layout: Layout) -> Result<WlBuffer> {
        if let Some(p) = &self.pool
            && p.layout == layout
        {
            return Ok(p.buffer.clone());
        }
        self.pool = None;
        let size = layout.stride as usize * layout.height as usize;
        let fd =
            nix::sys::memfd::memfd_create(c"vncd-capture", nix::sys::memfd::MFdFlags::MFD_CLOEXEC)?;
        let file = File::from(fd);
        file.set_len(size as u64)?;
        let pool = self
            .shm
            .create_pool(file.as_fd(), i32::try_from(size)?, &self.qh, ());
        let buffer = pool.create_buffer(
            0,
            layout.width as i32,
            layout.height as i32,
            layout.stride as i32,
            layout.format,
            &self.qh,
            (),
        );
        self.pool = Some(Shm {
            layout,
            file,
            pool,
            buffer: buffer.clone(),
        });
        Ok(buffer)
    }

    fn read(&self, layout: Layout, y_invert: bool) -> Result<Vec<u8>> {
        let file = &self.pool.as_ref().expect("buffer exists").file;
        let row = layout.width as usize * 4;
        let stride = layout.stride as usize;
        let h = layout.height as usize;
        let mut raw = vec![0u8; stride * h];
        file.read_exact_at(&mut raw, 0)?;
        let mut out = Vec::with_capacity(row * h);
        for y in 0..h {
            let src = if y_invert { h - 1 - y } else { y };
            out.extend_from_slice(&raw[src * stride..src * stride + row]);
        }
        Ok(out)
    }

    fn wait(
        &mut self,
        st: &mut State,
        deadline: Instant,
        done: impl Fn(&State) -> bool,
    ) -> Result<()> {
        loop {
            self.queue.dispatch_pending(st)?;
            if done(st) {
                return Ok(());
            }
            self.conn.flush()?;
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            let Some(guard) = self.queue.prepare_read() else {
                continue;
            };
            let ms = u16::try_from(left.as_millis().min(100)).unwrap_or(100);
            let mut fds = [PollFd::new(guard.connection_fd(), PollFlags::POLLIN)];
            match poll(&mut fds, PollTimeout::from(ms)) {
                Ok(n) if n > 0 => {
                    guard.read()?;
                }
                Ok(_) | Err(nix::errno::Errno::EINTR) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for State {
    fn event(
        st: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        ev: zwlr_screencopy_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_screencopy_frame_v1::Event;
        match ev {
            Event::Buffer {
                format: WEnum::Value(format),
                width,
                height,
                stride,
            } => {
                st.layout = Some(Layout {
                    format,
                    width,
                    height,
                    stride,
                });
            }
            Event::Flags { flags } => {
                st.y_invert = matches!(flags, WEnum::Value(f) if f.contains(zwlr_screencopy_frame_v1::Flags::YInvert));
            }
            Event::BufferDone => st.buffer_done = true,
            Event::Ready { .. } => st.ready = true,
            Event::Failed => st.failed = true,
            _ => {}
        }
    }
}

macro_rules! ignore_events {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore_events!(
    ZwlrScreencopyManagerV1,
    WlOutput,
    WlShm,
    WlShmPool,
    WlBuffer
);

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
