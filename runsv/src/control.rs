use crate::Result;
use crate::os;
use crate::service::ServiceKind;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

pub struct ControlEvent {
    pub target: ServiceKind,
    pub command: u8,
}

pub fn ensure_fifo(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if metadata.file_type().is_fifo() {
                Ok(())
            } else {
                Err(format!("{} exists but is not a fifo", path.display()).into())
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            os::make_fifo(path, 0o600).or_else(|e| {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    Ok(())
                } else {
                    Err(e)
                }
            })?;
            Ok(())
        }
        Err(err) => Err(err.into()),
    }
}

pub fn spawn_control_reader(
    fifo_path: PathBuf,
    target: ServiceKind,
    sender: Sender<ControlEvent>,
) -> io::Result<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name(format!("runsv-ctrl-{:?}", target))
        .spawn(move || {
            loop {
                match OpenOptions::new().read(true).write(true).open(&fifo_path) {
                    Ok(mut file) => {
                        let mut buf = [0u8; 1];
                        loop {
                            match file.read(&mut buf) {
                                Ok(1) => {
                                    let _ = sender.send(ControlEvent {
                                        target,
                                        command: buf[0],
                                    });
                                }
                                Ok(0) => break,
                                Ok(_) => {}
                                Err(err) => {
                                    eprintln!(
                                        "runsv: warning: unable to read {}: {err}",
                                        fifo_path.display()
                                    );
                                    break;
                                }
                            }
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "runsv: warning: unable to open {}: {err}",
                            fifo_path.display()
                        );
                        thread::sleep(Duration::from_secs(1));
                    }
                }
            }
        })
}

pub fn open_control_writer(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).open(path)
}
