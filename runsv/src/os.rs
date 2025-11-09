use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::raw::{c_char, c_int, c_uint};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;

const LOCK_EX: c_int = 2;
const LOCK_NB: c_int = 4;

unsafe extern "C" {
    fn mkfifo(path: *const c_char, mode: c_uint) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
    fn flock(fd: c_int, operation: c_int) -> c_int;
}

pub fn make_fifo(path: &Path, mode: u32) -> io::Result<()> {
    let c_path = CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "path contains interior null byte",
        )
    })?;
    let res = unsafe { mkfifo(c_path.as_ptr(), mode as c_uint) };
    if res == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn send_signal(pid: u32, sig: c_int) -> io::Result<()> {
    let res = unsafe { kill(pid as c_int, sig) };
    if res == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn lock_exclusive(file: &File, nonblocking: bool) -> io::Result<()> {
    let mut op = LOCK_EX;
    if nonblocking {
        op |= LOCK_NB;
    }
    let res = unsafe { flock(file.as_raw_fd(), op) };
    if res == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
