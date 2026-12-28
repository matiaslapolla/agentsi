//! The one wait of the trigger thread: a wake from the core, a time of the wall clock, or a new
//! time zone. The timer counts wall time, so it fires when a computer that slept past it wakes,
//! and when someone sets the clock. With no timer and no schedule, only the core wakes it.

use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;

pub(super) struct Wait {
    wake: UnixStream,
    timer: OwnedFd,
    /// Watches the folder of `/etc/localtime`, only while a schedule is on.
    zone: Option<OwnedFd>,
}

fn owned(fd: libc::c_int) -> std::io::Result<OwnedFd> {
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the call gave a new descriptor that nothing else holds.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn drain(fd: libc::c_int) {
    let mut buffer = [0u8; 4096];
    // SAFETY: the descriptor does not block, and the buffer is as long as it says.
    while unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) } > 0 {}
}

impl Wait {
    /// Gives the wait and the end that wakes it.
    pub(super) fn new() -> std::io::Result<(Wait, UnixStream)> {
        let (wake, waker) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        waker.set_nonblocking(true)?;
        // SAFETY: no pointer goes in.
        let timer = owned(unsafe {
            libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_NONBLOCK | libc::TFD_CLOEXEC)
        })?;
        let zone = None;
        Ok((Wait { wake, timer, zone }, waker))
    }

    pub(super) fn watch_zone(&mut self, on: bool) {
        if !on {
            self.zone = None;
        } else if self.zone.is_none() {
            // SAFETY: the path is a C string, and the descriptor is the one just made.
            self.zone = owned(unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) })
                .ok()
                .filter(|fd| unsafe {
                    libc::inotify_add_watch(
                        fd.as_raw_fd(),
                        c"/etc".as_ptr(),
                        libc::IN_CREATE | libc::IN_MOVED_TO,
                    ) >= 0
                });
        }
    }

    /// Waits until a wake, the wall time `at_ms` or a change of the clock or the zone.
    pub(super) fn until(&mut self, at_ms: Option<i64>) {
        let ms = at_ms.map_or(0, |ms| ms.max(1));
        let spec = libc::itimerspec {
            it_interval: libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            },
            // Zero stops the timer.
            it_value: libc::timespec {
                tv_sec: (ms / 1000) as libc::time_t,
                tv_nsec: (ms % 1000 * 1_000_000) as _,
            },
        };
        // SAFETY: `spec` lives through the call, and no old value is asked for.
        unsafe {
            libc::timerfd_settime(
                self.timer.as_raw_fd(),
                libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET,
                &spec,
                std::ptr::null_mut(),
            );
        }
        let poll_in = |fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut fds = [
            poll_in(self.wake.as_raw_fd()),
            poll_in(self.timer.as_raw_fd()),
            // A negative descriptor is left out.
            poll_in(self.zone.as_ref().map_or(-1, AsRawFd::as_raw_fd)),
        ];
        // SAFETY: the array lives through the call. A signal ends it early, which is a wake.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) };
        let mut buffer = [0u8; 64];
        while (&self.wake).read(&mut buffer).is_ok_and(|n| n > 0) {}
        drain(self.timer.as_raw_fd());
        if let Some(zone) = &self.zone {
            drain(zone.as_raw_fd());
        }
    }
}
