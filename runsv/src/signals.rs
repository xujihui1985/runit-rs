use crate::Result;
use std::os::raw::c_int;
use std::sync::atomic::{AtomicBool, Ordering};

const SIGTERM: c_int = 15;
const SIGINT: c_int = 2;

static TERM_REQUESTED: AtomicBool = AtomicBool::new(false);

type SigHandler = unsafe extern "C" fn(c_int);

unsafe extern "C" {
    fn signal(sig: c_int, handler: SigHandler) -> SigHandler;
}

pub fn install_signal_handlers() -> Result<()> {
    unsafe {
        install_handler(SIGTERM, handle_term)?;
        install_handler(SIGINT, handle_term)?;
    }
    Ok(())
}

pub fn term_requested() -> bool {
    TERM_REQUESTED.load(Ordering::SeqCst)
}

unsafe fn install_handler(sig_no: c_int, handler: SigHandler) -> Result<()> {
    if (unsafe { signal(sig_no, handler) } as isize) == -1 {
        return Err(format!("failed to install handler for signal {sig_no}").into());
    }
    Ok(())
}

unsafe extern "C" fn handle_term(_: c_int) {
    TERM_REQUESTED.store(true, Ordering::SeqCst);
}
