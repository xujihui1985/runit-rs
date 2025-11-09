use crate::Result;
use crate::taia::Taia;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ServiceKind {
    Main,
    Log,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WantState {
    Up,
    Down,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Down = 0,
    Run = 1,
    Finish = 2,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct CtrlFlags {
    pub paused: bool,
    pub term: bool,
}

pub struct Service {
    _kind: ServiceKind,
    root: PathBuf,
    supervise: PathBuf,
    pub want: WantState,
    pub state: ServiceState,
    pub ctrl: CtrlFlags,
    pub child: Option<Child>,
    pub wstat: Option<ExitStatus>,
    pub start_stamp: Taia,
    pub last_spawn: Instant,
    _control_writer: File,
    _lock_file: File,
    _ok_read: File,
    pub pid_changed: bool,
}

impl Service {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kind: ServiceKind,
        root: PathBuf,
        supervise: PathBuf,
        want: WantState,
        lock_file: File,
        control_writer: File,
        ok_read: File,
    ) -> Self {
        Self {
            _kind: kind,
            root,
            supervise,
            want,
            state: ServiceState::Down,
            ctrl: CtrlFlags::default(),
            child: None,
            wstat: None,
            start_stamp: Taia::now(),
            last_spawn: Instant::now(),
            _control_writer: control_writer,
            _lock_file: lock_file,
            _ok_read: ok_read,
            pid_changed: true,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn set_state(&mut self, state: ServiceState) {
        self.state = state;
    }

    pub fn mark_started(&mut self, next_state: ServiceState) {
        self.start_stamp = Taia::now();
        self.last_spawn = Instant::now();
        self.state = next_state;
        self.ctrl.term = false;
        self.pid_changed = true;
    }

    pub fn mark_child_gone(&mut self, status: ExitStatus) {
        self.child = None;
        self.wstat = Some(status);
        self.pid_changed = true;
    }

    pub fn set_child(&mut self, child: Child) {
        self.child = Some(child);
        self.pid_changed = true;
    }

    pub fn update_status_files(&mut self) -> Result<()> {
        write_pid_file(self.supervise.join("pid"), self.child.as_ref())?;
        write_stat_file(
            self.supervise.join("stat"),
            self.state,
            self.ctrl,
            self.want,
        )?;
        write_status_binary(
            self.supervise.join("status"),
            self.start_stamp,
            self.child.as_ref().map(|c| c.id()),
            self.ctrl,
            self.want,
            self.state,
        )?;
        Ok(())
    }
}

fn write_pid_file(path: PathBuf, child: Option<&Child>) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)?;
    if let Some(child) = child {
        use std::io::Write;
        writeln!(file, "{}", child.id())?;
    }
    Ok(())
}

fn write_stat_file(
    path: PathBuf,
    state: ServiceState,
    ctrl: CtrlFlags,
    want: WantState,
) -> Result<()> {
    let mut line = match state {
        ServiceState::Down => String::from("down"),
        ServiceState::Run => String::from("run"),
        ServiceState::Finish => String::from("finish"),
    };
    if ctrl.paused {
        line.push_str(", paused");
    }
    if ctrl.term {
        line.push_str(", got TERM");
    }
    if state != ServiceState::Down {
        match want {
            WantState::Down => line.push_str(", want down"),
            WantState::Exit => line.push_str(", want exit"),
            WantState::Up => {}
        }
    }
    line.push('\n');
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    file.write_all(line.as_bytes())?;
    Ok(())
}

fn write_status_binary(
    path: PathBuf,
    start: Taia,
    pid: Option<u32>,
    ctrl: CtrlFlags,
    want: WantState,
    state: ServiceState,
) -> Result<()> {
    let mut status = start.pack();
    let mut pid_value = pid.unwrap_or(0) as u32;
    for idx in 12..16 {
        status[idx] = (pid_value & 0xff) as u8;
        pid_value >>= 8;
    }
    status[16] = if ctrl.paused { 1 } else { 0 };
    status[17] = if matches!(want, WantState::Up) {
        b'u'
    } else {
        b'd'
    };
    status[18] = if ctrl.term { 1 } else { 0 };
    status[19] = state as u8;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(path)?;
    file.write_all(&status)?;
    Ok(())
}
