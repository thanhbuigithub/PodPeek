//! The app's end of the pipe.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::pipe::{self, Pipe};
use super::{setup, Mode, Order, Report};

/// The service starts with Windows, and can still be on its way when the app starts at sign-in.
const PATIENCE: Duration = Duration::from_secs(30);

/// Keeps the listening modes available for as long as it exists.
pub struct Client {
    pipe: Arc<Mutex<Slot>>,
}

enum Slot {
    Connecting,
    Open(Arc<Pipe>),
    Closed,
}

impl Client {
    /// `tell` gets the service's reports on another thread. `Report::Failed` is the last one. After the client is
    /// dropped there are no more.
    pub fn new(address: u64, tell: impl Fn(Report) + Send + 'static) -> Client {
        let slot = Arc::new(Mutex::new(Slot::Connecting));
        let client = Client { pipe: slot.clone() };
        thread::spawn(move || {
            tell(Report::Starting);
            let reason = follow(address, &slot, &tell).err().unwrap_or_else(|| "the service stopped".into());
            if !matches!(*lock(&slot), Slot::Closed) {
                tell(Report::Failed(reason));
            }
        });
        client
    }

    pub fn switch(&self, mode: Mode) {
        if let Slot::Open(pipe) = &*lock(&self.pipe) {
            let _ = pipe.write_line(&Order::Switch(mode).to_line());
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Slot::Open(pipe) = std::mem::replace(&mut *lock(&self.pipe), Slot::Closed) {
            pipe.close();
        }
    }
}

/// Returns `Ok` when the service closed the pipe or the client was dropped.
fn follow(address: u64, slot: &Mutex<Slot>, tell: &impl Fn(Report)) -> Result<(), String> {
    if !setup::is_installed() {
        return Err("the service is not installed".into());
    }
    let pipe = Arc::new(Pipe::connect(pipe::NAME, PATIENCE).map_err(|e| format!("no connection to the service: {e}"))?);
    {
        let mut slot = lock(slot);
        if matches!(*slot, Slot::Closed) {
            return Ok(());
        }
        *slot = Slot::Open(pipe.clone());
    }
    pipe.write_line(&Order::Follow(address).to_line()).map_err(|e| e.to_string())?;

    let mut failure = None;
    pipe.read_lines(|line| match Report::parse(line) {
        Some(Report::Failed(reason)) => failure = Some(reason),
        Some(report) => tell(report),
        None => {}
    });
    failure.map_or(Ok(()), Err)
}

fn lock(slot: &Mutex<Slot>) -> std::sync::MutexGuard<'_, Slot> {
    slot.lock().unwrap_or_else(|e| e.into_inner())
}
