use crate::Result;
use std::env;
use std::path::PathBuf;

#[derive(Debug)]
pub struct Options {
    pub service_dir: PathBuf,
}

impl Options {
    pub fn parse() -> Result<Self> {
        let mut args = env::args_os().skip(1);
        let dir = match args.next() {
            Some(path) => PathBuf::from(path),
            None => return Err("usage: runsv dir".into()),
        };
        if args.next().is_some() {
            return Err("usage: runsv dir".into());
        }
        Ok(Self { service_dir: dir })
    }
}
