mod cli;
mod logger;
mod signals;
mod supervisor;

use crate::cli::Options;
use crate::signals::install_signal_handlers;
use crate::supervisor::Supervisor;
use std::error::Error;

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    install_signal_handlers()?;
    let options = Options::parse()?;
    let mut supervisor = Supervisor::new(options)?;
    supervisor.run()
}