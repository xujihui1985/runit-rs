use crate::Result;
use std::env;
use std::path::PathBuf;

#[derive(Debug)]
pub struct Options {
    pub services_dir: PathBuf,
    pub log_path: Option<PathBuf>,
    pub use_new_session: bool,
}

impl Options {
    pub fn parse() -> Result<Self> {
        let mut args = env::args_os().skip(1);
        let mut use_new_session = false;
        let mut dir = None;
        let mut log_path = None;

        while let Some(arg) = args.next() {
            if arg == "-P" {
                use_new_session = true;
                continue;
            }
            dir = Some(PathBuf::from(&arg));
            log_path = args.next().map(PathBuf::from);
            if args.next().is_some() {
                return Err("usage: runsvdir [-P] dir [log]".into());
            }
            break;
        }

        let services_dir = match dir {
            Some(value) => value,
            None => return Err("usage: runsvdir [-P] dir [log]".into()),
        };
        Ok(Self {
            services_dir,
            log_path,
            use_new_session,
        })
    }
}
