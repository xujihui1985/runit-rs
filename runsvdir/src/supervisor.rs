use crate::Result;
use crate::cli::Options;
use crate::logger::Logger;
use crate::signals::{ExitState, current_exit_state};
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{self, Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const MAX_SERVICES: usize = 1000;

pub struct Supervisor {
    config: Options,
    services: Vec<Service>,
    check_flag: bool,
    last_poll: Instant,
    dir_state: Option<DirState>,
    logger: Logger,
}

impl Supervisor {
    pub fn new(config: Options) -> Result<Self> {
        if !config.services_dir.exists() {
            return Err(format!(
                "services directory {} does not exist",
                config.services_dir.display()
            )
            .into());
        }
        let logger = Logger::new(config.log_path.clone())?;
        Ok(Self {
            config,
            services: Vec::new(),
            check_flag: true,
            last_poll: Instant::now() - Duration::from_secs(2),
            dir_state: None,
            logger,
        })
    }

    pub fn run(&mut self) -> Result<()> {
        loop {
            self.collect_children();
            self.cleanup_retired();
            self.maybe_scan_dir()?;

            match current_exit_state() {
                ExitState::Running => {}
                ExitState::Terminate => {
                    self.logger.info("termination requested");
                    return Ok(());
                }
                ExitState::Restart => {
                    self.logger
                        .info("hangup requested, stopping monitored services");
                    self.stop_all();
                    process::exit(111);
                }
            }

            let sleep_for = if self.check_flag {
                Duration::from_secs(1)
            } else {
                Duration::from_secs(5)
            };
            thread::sleep(sleep_for);
        }
    }

    fn maybe_scan_dir(&mut self) -> Result<()> {
        if !self.check_flag && self.last_poll.elapsed() < Duration::from_secs(1) {
            return Ok(());
        }
        self.last_poll = Instant::now();

        let metadata = match fs::metadata(&self.config.services_dir) {
            Ok(meta) => meta,
            Err(err) => {
                self.logger.warn(format!(
                    "unable to stat {}: {err}",
                    self.config.services_dir.display()
                ));
                self.check_flag = true;
                return Ok(());
            }
        };
        let current_state = DirState::from_metadata(&metadata);
        let changed = self.check_flag
            || self
                .dir_state
                .map(|state| state != current_state)
                .unwrap_or(true);
        if changed {
            self.dir_state = Some(current_state);
            match self.scan_services() {
                Ok(()) => self.check_flag = false,
                Err(err) => {
                    self.logger.warn(format!(
                        "unable to scan {}: {err}",
                        self.config.services_dir.display()
                    ));
                    self.check_flag = true;
                }
            }
        }
        Ok(())
    }

    fn scan_services(&mut self) -> Result<()> {
        for service in &mut self.services {
            if service.is_active() {
                service.present = false;
            }
        }

        let entries = fs::read_dir(&self.config.services_dir).map_err(|err| {
            format!(
                "unable to read {}: {err}",
                self.config.services_dir.display()
            )
        })?;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            if starts_with_dot(&name) {
                continue;
            }
            let metadata = match entry.metadata() {
                Ok(md) => md,
                Err(err) => {
                    self.logger
                        .warn(format!("unable to stat {}: {err}", entry.path().display()));
                    continue;
                }
            };
            if !metadata.is_dir() {
                continue;
            }
            let dev = metadata.dev();
            let ino = metadata.ino();
            if let Some(index) = self
                .services
                .iter()
                .position(|svc| svc.dev == dev && svc.ino == ino && svc.is_active())
            {
                let needs_restart = {
                    let service = &mut self.services[index];
                    service.present = true;
                    service.child.is_none()
                };
                if needs_restart {
                    self.start_runsv_at(index)?;
                }
                continue;
            }
            if self.active_service_count() >= MAX_SERVICES {
                self.logger.warn(format!(
                    "unable to start runsv for {}: too many services",
                    entry.path().display()
                ));
                continue;
            }
            self.services
                .push(Service::new(name, entry.path(), dev, ino));
            let index = self.services.len() - 1;
            self.start_runsv_at(index)?;
        }

        let mut retirements = Vec::new();
        for service in &mut self.services {
            if service.is_active() && !service.present {
                let pid = service.child.as_ref().map(|child| child.id());
                let name = service.display_name();
                service.state = ServiceState::Retiring;
                retirements.push((name, pid));
            }
        }
        for (name, pid) in retirements {
            self.logger
                .info(format!("service {name} removed; stopping runsv"));
            if let Some(pid) = pid {
                send_term(pid, &mut self.logger);
            }
        }

        Ok(())
    }

    fn start_runsv_at(&mut self, index: usize) -> Result<()> {
        let service_name = self.services[index].display_name();
        let service_path = self.services[index].path.clone();
        let child = spawn_runsv(&service_path, self.config.use_new_session, &mut self.logger)
            .map_err(|err| format!("unable to start runsv for {service_name}: {err}"))?;
        self.logger
            .info(format!("started runsv for {service_name}"));
        self.services[index].child = Some(child);
        self.check_flag = true;
        Ok(())
    }

    fn collect_children(&mut self) {
        for service in &mut self.services {
            if let Some(child) = service.child.as_mut() {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        self.logger.info(format!(
                            "runsv for {} exited with status {status}",
                            service.display_name()
                        ));
                        service.child = None;
                        self.check_flag = true;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        self.logger.warn(format!(
                            "unable to poll child {}: {err}",
                            service.display_name()
                        ));
                        service.child = None;
                        self.check_flag = true;
                    }
                }
            }
        }
    }

    fn cleanup_retired(&mut self) {
        let mut removed = Vec::new();
        self.services.retain(|service| {
            let keep = !matches!(service.state, ServiceState::Retiring) || service.child.is_some();
            if !keep {
                removed.push(service.display_name());
            }
            keep
        });
        for name in removed {
            self.logger
                .info(format!("removed retired service entry {}", name));
        }
    }

    fn stop_all(&mut self) {
        for service in &mut self.services {
            if let Some(child) = service.child.as_ref() {
                send_term(child.id(), &mut self.logger);
            }
        }
    }

    fn active_service_count(&self) -> usize {
        self.services.iter().filter(|svc| svc.is_active()).count()
    }
}

fn spawn_runsv(path: &Path, use_new_session: bool, logger: &mut Logger) -> io::Result<Child> {
    if use_new_session {
        match Command::new("setsid")
            .arg("runsv")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
        {
            Ok(child) => return Ok(child),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                logger.warn("setsid command not found, continuing without -P semantics");
            }
            Err(err) => return Err(err),
        }
    }
    Command::new("runsv")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
}

fn send_term(pid: u32, logger: &mut Logger) {
    let pid_str = pid.to_string();
    match Command::new("kill").arg("-TERM").arg(&pid_str).status() {
        Ok(status) if status.success() => {}
        Ok(status) => {
            logger.warn(format!(
                "kill -TERM {} exited with status {status}",
                pid_str
            ));
        }
        Err(err) => {
            logger.warn(format!("unable to signal {pid_str}: {err}"));
        }
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
struct DirState {
    dev: u64,
    ino: u64,
    mtime: i64,
}

impl DirState {
    fn from_metadata(meta: &Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            mtime: meta.mtime(),
        }
    }
}

struct Service {
    name: OsString,
    path: PathBuf,
    dev: u64,
    ino: u64,
    child: Option<Child>,
    state: ServiceState,
    present: bool,
}

impl Service {
    fn new(name: OsString, path: PathBuf, dev: u64, ino: u64) -> Self {
        Self {
            name,
            path,
            dev,
            ino,
            child: None,
            state: ServiceState::Active,
            present: true,
        }
    }

    fn display_name(&self) -> String {
        self.name.to_string_lossy().into_owned()
    }

    fn is_active(&self) -> bool {
        matches!(self.state, ServiceState::Active)
    }
}

#[derive(Copy, Clone, Eq, PartialEq)]
enum ServiceState {
    Active,
    Retiring,
}

fn starts_with_dot(name: &OsString) -> bool {
    match name.to_str() {
        Some(s) => s.starts_with('.'),
        None => false,
    }
}
