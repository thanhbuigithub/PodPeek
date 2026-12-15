/// Pauses and resumes whatever is playing (Spotify, a browser, ...) through the Windows media controls.
#[derive(Clone, Default)]
pub struct Media {}

impl Media {
    /// Returns at once. The work happens on another thread.
    pub fn pause_if_playing(&self) {
        todo!()
    }

    /// Resumes only what this app paused, and only within 5 minutes. Returns at once.
    pub fn resume_if_paused_by_us(&self) {
        todo!()
    }
}
