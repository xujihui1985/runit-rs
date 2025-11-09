use crate::Result;
use crate::cli::Options;
use crate::control::{self, ControlEvent};
use crate::os;
use crate::service::{Service, ServiceKind, ServiceState, WantState};
use crate::signals;
use crate::taia::Taia;
use std::fs::{self, OpenOptions};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;
const SIGSTOP: i32 = 19;
const SIGCONT: i32 = 18;
const SIGALRM: i32 = 14;
const SIGHUP: i32 = 1;
const SIGINT: i32 = 2;
const SIGQUIT: i32 = 3;
const SIGUSR1: i32 = 10;
const SIGUSR2: i32 = 12;

pub struct Supervisor {
    main: Service,
    control_rx: Receiver<ControlEvent>,
    _control_threads: Vec<thread::JoinHandle<()>>,
    exit_requested: bool,
}

impl Supervisor {
    pub fn new(options: Options) -> Result<Self> {
        std::env::set_current_dir(&options.service_dir)?;
        let (tx, rx) = mpsc::channel();
        let mut threads = Vec::new();
        let main = init_service(ServiceKind::Main, Path::new("."), &tx, &mut threads)?;
        drop(tx);
        let exit_requested = matches!(main.want, WantState::Exit);
        Ok(Self {
            main,
            control_rx: rx,
            _control_threads: threads,
            exit_requested,
        })
    }

    pub fn run(&mut self) -> Result<()> {
        loop {
            self.maybe_handle_signal()?;
            self.ensure_service_state()?;
            self.check_child_exit()?;
            if self.exit_requested
                && self.main.child.is_none()
                && self.main.state == ServiceState::Down
            {
                break;
            }
            match self.control_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(event) => self.handle_event(event)?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        Ok(())
    }

    fn maybe_handle_signal(&mut self) -> Result<()> {
        if signals::term_requested() && !self.exit_requested {
            self.exit_requested = true;
            self.main.want = WantState::Exit;
            self.main.update_status_files()?;
            if self.main.child.is_some() {
                self.stop_service()?;
            }
        }
        Ok(())
    }

    fn ensure_service_state(&mut self) -> Result<()> {
        if self.main.child.is_some() {
            return Ok(());
        }
        if self.main.state == ServiceState::Finish {
            if self.main.wstat.is_some() {
                self.spawn_service(true)?;
            } else {
                self.main.set_state(ServiceState::Down);
                self.main.update_status_files()?;
            }
        } else if self.main.want == WantState::Up {
            self.spawn_service(false)?;
        }
        Ok(())
    }

    fn check_child_exit(&mut self) -> Result<()> {
        if let Some(child) = self.main.child.as_mut() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    self.main.mark_child_gone(status);
                    self.main.ctrl.term = false;
                    self.main.update_status_files()?;
                    if self.main.state != ServiceState::Finish && self.finish_exists() {
                        self.main.set_state(ServiceState::Finish);
                        self.main.update_status_files()?;
                    } else {
                        self.main.set_state(ServiceState::Down);
                        self.main.start_stamp = Taia::now();
                        self.main.update_status_files()?;
                        if self.main.last_spawn.elapsed() < Duration::from_secs(1) {
                            thread::sleep(Duration::from_secs(1));
                        }
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    return Err(format!("unable to poll child status: {err}").into());
                }
            }
        }
        Ok(())
    }

    fn handle_event(&mut self, event: ControlEvent) -> Result<()> {
        if event.target != ServiceKind::Main {
            return Ok(());
        }
        match event.command {
            b'd' => {
                self.main.want = WantState::Down;
                self.main.update_status_files()?;
                if matches!(self.main.state, ServiceState::Run) {
                    self.stop_service()?;
                }
            }
            b'u' => {
                self.main.want = WantState::Up;
                self.main.update_status_files()?;
                if matches!(self.main.state, ServiceState::Down) {
                    self.spawn_service(false)?;
                }
            }
            b'x' => {
                self.exit_requested = true;
                self.main.want = WantState::Exit;
                self.main.update_status_files()?;
                self.stop_service()?;
            }
            b't' => {
                self.stop_service()?;
            }
            b'k' => {
                if self.main.child.is_some() {
                    if !self.run_custom(b'k')? {
                        self.signal_child(SIGKILL)?;
                    }
                    self.main.set_state(ServiceState::Down);
                    self.main.update_status_files()?;
                }
            }
            b'p' => {
                if self.main.child.is_some() {
                    if !self.run_custom(b'p')? {
                        self.signal_child(SIGSTOP)?;
                    }
                    self.main.ctrl.paused = true;
                    self.main.update_status_files()?;
                }
            }
            b'c' => {
                if self.main.child.is_some() {
                    if !self.run_custom(b'c')? {
                        self.signal_child(SIGCONT)?;
                    }
                    self.main.ctrl.paused = false;
                    self.main.update_status_files()?;
                }
            }
            b'o' => {
                self.main.want = WantState::Down;
                self.main.update_status_files()?;
                if self.main.state == ServiceState::Down {
                    self.spawn_service(false)?;
                }
            }
            b'a' => self.signal_with_custom(b'a', SIGALRM)?,
            b'h' => self.signal_with_custom(b'h', SIGHUP)?,
            b'i' => self.signal_with_custom(b'i', SIGINT)?,
            b'q' => self.signal_with_custom(b'q', SIGQUIT)?,
            b'1' => self.signal_with_custom(b'1', SIGUSR1)?,
            b'2' => self.signal_with_custom(b'2', SIGUSR2)?,
            _ => {}
        }
        Ok(())
    }

    fn signal_with_custom(&mut self, action: u8, sig: i32) -> Result<()> {
        if self.main.child.is_none() {
            return Ok(());
        }
        if !self.run_custom(action)? {
            self.signal_child(sig)?;
        }
        Ok(())
    }

    fn stop_service(&mut self) -> Result<()> {
        if self.main.child.is_none() {
            return Ok(());
        }
        if !self.run_custom(b't')? {
            self.signal_child(SIGTERM)?;
        }
        self.main.ctrl.term = true;
        self.main.update_status_files()?;
        match self.main.want {
            WantState::Down => {
                self.signal_child(SIGCONT)?;
                let _ = self.run_custom(b'd')?;
            }
            WantState::Exit => {
                self.signal_child(SIGCONT)?;
                let _ = self.run_custom(b'x')?;
            }
            WantState::Up => {}
        }
        Ok(())
    }

    fn signal_child(&mut self, sig: i32) -> Result<()> {
        if let Some(child) = &self.main.child {
            os::send_signal(child.id(), sig)?;
        }
        Ok(())
    }

    fn spawn_service(&mut self, finishing: bool) -> Result<()> {
        let mut command;
        if finishing {
            let (arg0, arg1) = finish_args(self.main.wstat.as_ref());
            command = Command::new("./finish");
            command.arg(arg0).arg(arg1);
        } else {
            command = Command::new("./run");
            let _ = self.run_custom(b'u')?;
        }
        command.current_dir(self.main.root());
        command.stdin(Stdio::inherit());
        command.stdout(Stdio::inherit());
        command.stderr(Stdio::inherit());
        let child = command.spawn().map_err(|err| {
            format!(
                "failed to start {}: {err}",
                if finishing { "./finish" } else { "./run" }
            )
        })?;
        self.main.set_child(child);
        let state = if finishing {
            ServiceState::Finish
        } else {
            ServiceState::Run
        };
        self.main.mark_started(state);
        self.main.update_status_files()?;
        Ok(())
    }

    fn finish_exists(&self) -> bool {
        self.main.root().join("finish").exists()
    }

    fn run_custom(&self, action: u8) -> Result<bool> {
        let mut control_path = self.main.root().to_path_buf();
        control_path.push("control");
        control_path.push(String::from_utf8_lossy(&[action]).to_string());
        if !control_path.exists() {
            return Ok(false);
        }
        let metadata = control_path.metadata()?;
        let mode = metadata.permissions().mode();
        if mode & 0o111 == 0 {
            return Ok(false);
        }
        let status = Command::new(&control_path)
            .current_dir(self.main.root())
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()?;
        Ok(status.success())
    }
}

fn finish_args(status: Option<&ExitStatus>) -> (String, String) {
    let code = status
        .and_then(|s| s.code())
        .map(|c| c.to_string())
        .unwrap_or_else(|| "-1".to_string());
    let raw = status
        .map(|s| s.signal().unwrap_or(0))
        .unwrap_or(0)
        .to_string();
    (code, raw)
}

fn init_service(
    kind: ServiceKind,
    root: &Path,
    tx: &Sender<ControlEvent>,
    threads: &mut Vec<thread::JoinHandle<()>>,
) -> Result<Service> {
    let supervise_dir = match kind {
        ServiceKind::Main => PathBuf::from("supervise"),
        ServiceKind::Log => PathBuf::from("log/supervise"),
    };
    fs::create_dir_all(&supervise_dir)?;
    let lock_path = supervise_dir.join("lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lock_path)?;
    os::lock_exclusive(&lock_file, matches!(kind, ServiceKind::Main))?;
    let control_path = supervise_dir.join("control");
    control::ensure_fifo(&control_path)?;
    let handle = control::spawn_control_reader(control_path.clone(), kind, tx.clone())?;
    threads.push(handle);
    let control_writer = control::open_control_writer(&control_path)?;
    let ok_path = supervise_dir.join("ok");
    control::ensure_fifo(&ok_path)?;
    let ok_read = OpenOptions::new().read(true).write(true).open(&ok_path)?;
    let want = if root.join("down").exists() {
        WantState::Down
    } else {
        WantState::Up
    };
    let mut service = Service::new(
        kind,
        root.to_path_buf(),
        supervise_dir,
        want,
        lock_file,
        control_writer,
        ok_read,
    );
    service.update_status_files()?;
    Ok(service)
}
