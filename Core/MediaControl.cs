using Windows.Media.Control;

namespace PodPeek.Core;

/// <summary>Pauses / resumes the playing music or video (Spotify, YouTube in a browser, ...) through Windows media controls.</summary>
public sealed class MediaControl
{
    GlobalSystemMediaTransportControlsSessionManager? _manager;
    bool _pausedByUs;
    DateTimeOffset _pausedAt;

    async Task<GlobalSystemMediaTransportControlsSession?> CurrentAsync()
    {
        _manager ??= await GlobalSystemMediaTransportControlsSessionManager.RequestAsync();
        return _manager.GetCurrentSession();
    }

    public async Task PauseIfPlayingAsync()
    {
        try
        {
            var session = await CurrentAsync();
            if (session?.GetPlaybackInfo()?.PlaybackStatus != GlobalSystemMediaTransportControlsSessionPlaybackStatus.Playing) return;
            if (await session.TryPauseAsync())
            {
                _pausedByUs = true;
                _pausedAt = DateTimeOffset.Now;
                Log.Write("Pods removed: paused playback");
            }
        }
        catch (Exception ex)
        {
            Log.Write($"Could not pause media: {ex.Message}");
        }
    }

    /// <summary>Resumes only if this app paused it, and no more than 5 minutes ago.</summary>
    public async Task ResumeIfPausedByUsAsync()
    {
        if (!_pausedByUs) return;
        _pausedByUs = false;
        if (DateTimeOffset.Now - _pausedAt > TimeSpan.FromMinutes(5)) return;

        try
        {
            var session = await CurrentAsync();
            if (session != null && await session.TryPlayAsync()) Log.Write("Pods back in: resumed playback");
        }
        catch (Exception ex)
        {
            Log.Write($"Could not resume media: {ex.Message}");
        }
    }
}
