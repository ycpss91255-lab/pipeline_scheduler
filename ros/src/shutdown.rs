//! Normal exit on SIGINT / SIGTERM: rclrs installs no signal handler, so
//! without this the default action kills the process before `spin` returns
//! and nothing after it (e.g. deleting the ready file) runs.
//!
//! [`halt_on_signals`] makes the first SIGINT or SIGTERM halt the executor's
//! spinning. Each handler resets itself (`SA_RESETHAND`): a second signal of
//! the same kind gets the default action, so a stuck node can still be
//! interrupted. A SIGTERM after a SIGINT (or the reverse) is still caught,
//! and does nothing more.

use std::io;
use std::os::fd::RawFd;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Arc;

use rclrs::ExecutorCommands;

/// Write end of the self-pipe; the handler only writes one byte to it.
static PIPE_WRITE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(_: libc::c_int) {
    let fd = PIPE_WRITE.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: write(2) and errno access are async-signal-safe; the
        // buffer is valid. errno is restored so the interrupted code does
        // not see write's. The write end is non-blocking: never stalls here.
        unsafe {
            let errno = *libc::__errno_location();
            libc::write(fd, [1u8].as_ptr().cast(), 1);
            *libc::__errno_location() = errno;
        }
    }
}

/// On the first SIGINT or SIGTERM, halt the executor commanded by
/// `commands` so its `spin` returns. Call once, before spinning.
pub fn halt_on_signals(commands: Arc<ExecutorCommands>) -> io::Result<()> {
    let mut fds: [RawFd; 2] = [-1; 2];
    // SAFETY: fds has room for the two descriptors pipe2(2) returns.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let [read_fd, write_fd] = fds;
    // SAFETY: write_fd was just created; F_SETFL with O_NONBLOCK is valid.
    if unsafe { libc::fcntl(write_fd, libc::F_SETFL, libc::O_NONBLOCK) } != 0 {
        let e = io::Error::last_os_error();
        // SAFETY: both descriptors were just created and are owned here.
        unsafe {
            libc::close(read_fd);
            libc::close(write_fd);
        }
        return Err(e);
    }
    if PIPE_WRITE
        .compare_exchange(-1, write_fd, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        // SAFETY: both descriptors were just created and are owned here.
        unsafe {
            libc::close(read_fd);
            libc::close(write_fd);
        }
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "signal handler already installed",
        ));
    }

    std::thread::Builder::new()
        .name("halt_on_signals".into())
        .spawn(move || {
            let mut byte = 0u8;
            loop {
                // SAFETY: reads one byte into a valid buffer.
                let n = unsafe { libc::read(read_fd, (&mut byte as *mut u8).cast(), 1) };
                if n == 1 {
                    commands.halt_spinning();
                    return;
                }
                if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
        })?;

    for sig in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: a zeroed sigaction plus handler, mask and flags is valid;
        // the handler only calls async-signal-safe functions.
        let rc = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as usize;
            action.sa_flags = libc::SA_RESETHAND | libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(sig, &action, std::ptr::null_mut())
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
