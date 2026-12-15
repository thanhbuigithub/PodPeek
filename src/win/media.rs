use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use windows::core::Result;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

use crate::home::log;

const RESUME_WITHIN: Duration = Duration::from_secs(5 * 60);

enum Command {
    Pause,
    Resume,
}

/// Pauses and resumes whatever is playing (Spotify, a browser, ...) through the Windows media controls.
/// One thread handles the commands in order, so a resume always sees the pause before it.
pub struct Media {
    commands: Sender<Command>,
}

impl Default for Media {
    fn default() -> Self {
        let (commands, inbox) = channel();
        let thread = std::thread::Builder::new().name("media".into()).spawn(move || run(inbox));
        if let Err(error) = thread {
            log(format!("Could not start the media thread: {error}"));
        }
        Media { commands }
    }
}

impl Media {
    pub fn pause_if_playing(&self) {
        let _ = self.commands.send(Command::Pause);
    }

    /// Resumes only what this app paused, and only within 5 minutes.
    pub fn resume_if_paused_by_us(&self) {
        let _ = self.commands.send(Command::Resume);
    }
}

fn run(commands: Receiver<Command>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut paused_at = None;
    for command in commands {
        let result = match command {
            Command::Pause => pause(&mut paused_at),
            Command::Resume => resume(&mut paused_at),
        };
        match result {
            // "No session" arrives as an error with a success code.
            Err(error) if error.code().is_err() => log(format!("Could not control media: {error}")),
            _ => {}
        }
    }
}

fn pause(paused_at: &mut Option<Instant>) -> Result<()> {
    let session = current_session()?;
    if session.GetPlaybackInfo()?.PlaybackStatus()? == PlaybackStatus::Playing && session.TryPauseAsync()?.join()? {
        *paused_at = Some(Instant::now());
        log("Pods removed: paused playback");
    }
    Ok(())
}

fn resume(paused_at: &mut Option<Instant>) -> Result<()> {
    if paused_at.take().is_some_and(|at| at.elapsed() <= RESUME_WITHIN) && current_session()?.TryPlayAsync()?.join()? {
        log("Pods back in: resumed playback");
    }
    Ok(())
}

fn current_session() -> Result<Session> {
    SessionManager::RequestAsync()?.join()?.GetCurrentSession()
}
