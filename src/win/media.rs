use std::sync::{Arc, Mutex, PoisonError};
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

/// Pauses and resumes whatever is playing (Spotify, a browser, ...) through the Windows media controls.
#[derive(Clone, Default)]
pub struct Media {
    /// When this app paused the playback. Locked for a whole pause or resume, so a resume waits for the pause
    /// before it to finish.
    paused_at: Arc<Mutex<Option<Instant>>>,
}

impl Media {
    /// Returns at once. The work happens on another thread.
    pub fn pause_if_playing(&self) {
        self.run("pause", |paused_at| {
            let session = current_session()?;
            if session.GetPlaybackInfo()?.PlaybackStatus()? == PlaybackStatus::Playing
                && session.TryPauseAsync()?.join()?
            {
                *paused_at = Some(Instant::now());
                log("Pods removed: paused playback");
            }
            Ok(())
        });
    }

    /// Resumes only what this app paused, and only within 5 minutes. Returns at once.
    pub fn resume_if_paused_by_us(&self) {
        self.run("resume", |paused_at| {
            if paused_at.take().is_some_and(|at| at.elapsed() <= RESUME_WITHIN)
                && current_session()?.TryPlayAsync()?.join()?
            {
                log("Pods back in: resumed playback");
            }
            Ok(())
        });
    }

    fn run(&self, action: &'static str, work: impl FnOnce(&mut Option<Instant>) -> Result<()> + Send + 'static) {
        let paused_at = self.paused_at.clone();
        let thread = std::thread::Builder::new().name("media".into()).spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let mut paused_at = paused_at.lock().unwrap_or_else(PoisonError::into_inner);
            match work(&mut paused_at) {
                // "No session" arrives as an error with a success code.
                Err(error) if error.code().is_err() => log(format!("Could not {action} media: {error}")),
                _ => {}
            }
        });
        if let Err(error) = thread {
            log(format!("Could not {action} media: {error}"));
        }
    }
}

fn current_session() -> Result<Session> {
    SessionManager::RequestAsync()?.join()?.GetCurrentSession()
}
