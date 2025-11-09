use crate::Result;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Logger {
    target: LogTarget,
}

impl Logger {
    pub fn new(path: Option<PathBuf>) -> Result<Self> {
        let target = match path {
            Some(p) => {
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&p)
                    .map_err(|err| format!("unable to open log file {}: {err}", p.display()))?;
                LogTarget::File(file)
            }
            None => LogTarget::Stderr,
        };
        Ok(Self { target })
    }

    pub fn info(&mut self, msg: impl AsRef<str>) {
        self.write("info", msg.as_ref());
    }

    pub fn warn(&mut self, msg: impl AsRef<str>) {
        self.write("warning", msg.as_ref());
    }

    fn write(&mut self, level: &str, message: &str) {
        let line = format!("[{}] runsvdir: {}: {}\n", timestamp(), level, message);
        match &mut self.target {
            LogTarget::Stderr => {
                let _ = io::stderr().lock().write_all(line.as_bytes());
            }
            LogTarget::File(file) => {
                if let Err(err) = file.write_all(line.as_bytes()) {
                    let msg = format!("unable to write log entry: {err}");
                    let _ = io::stderr().lock().write_all(msg.as_bytes());
                }
            }
        }
    }
}

enum LogTarget {
    Stderr,
    File(File),
}

fn timestamp() -> String {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => format!("{:>10}.{:03}", duration.as_secs(), duration.subsec_millis()),
        Err(_) => "0".into(),
    }
}
