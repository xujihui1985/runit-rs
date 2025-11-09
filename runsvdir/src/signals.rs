use crate::Result;
use std::os::raw::c_int;
use std::sync::atomic::{AtomicUsize, Ordering};

const SIGTERM: c_int = 15;
const SIGINT: c_int = 2;
const SIGHUP: c_int = 1;
const EXIT_RUNNING: usize = 0;
const EXIT_TERM: usize = 1;
const EXIT_HUP: usize = 2;

type SigHandler = unsafe extern "C" fn(c_int);

static EXIT_STATE: AtomicUsize = AtomicUsize::new(EXIT_RUNNING);

unsafe extern "C" {
    fn signal(sig: c_int, handler: SigHandler) -> SigHandler;
}

pub fn install_signal_handlers() -> Result<()> {
    unsafe {
        install_handler(SIGTERM, handle_term)?;
        install_handler(SIGINT, handle_term)?;
        install_handler(SIGHUP, handle_hup)?;
    }
    Ok(())
}

pub fn current_exit_state() -> ExitState {
    match EXIT_STATE.load(Ordering::SeqCst) {
        EXIT_TERM => ExitState::Terminate,
        EXIT_HUP => ExitState::Restart,
        _ => ExitState::Running,
    }
}

pub enum ExitState {
    Running,
    Terminate,
    Restart,
}

unsafe fn install_handler(signal_no: c_int, handler: SigHandler) -> Result<()> {
    let previous = unsafe { signal(signal_no, handler) };
    if (previous as isize) == -1 {
        return Err(format!("failed to install handler for signal {signal_no}").into());
    }
    Ok(())
}

unsafe extern "C" fn handle_term(_sig: c_int) {
    EXIT_STATE.store(EXIT_TERM, Ordering::SeqCst);
}

unsafe extern "C" fn handle_hup(_sig: c_int) {
    EXIT_STATE.store(EXIT_HUP, Ordering::SeqCst);
}
