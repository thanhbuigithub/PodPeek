using Windows.Media.Control;

namespace PodPeek.Core;

/// <summary>Dừng / phát tiếp nhạc, video đang chạy (Spotify, YouTube trên trình duyệt, ...) qua điều khiển media của Windows.</summary>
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
                Log.Write("Tháo tai: đã dừng phát");
            }
        }
        catch (Exception ex)
        {
            Log.Write($"Không dừng được media: {ex.Message}");
        }
    }

    /// <summary>Chỉ phát tiếp nếu chính app đã dừng nó, và chưa quá 5 phút.</summary>
    public async Task ResumeIfPausedByUsAsync()
    {
        if (!_pausedByUs) return;
        _pausedByUs = false;
        if (DateTimeOffset.Now - _pausedAt > TimeSpan.FromMinutes(5)) return;

        try
        {
            var session = await CurrentAsync();
            if (session != null && await session.TryPlayAsync()) Log.Write("Đeo lại: đã phát tiếp");
        }
        catch (Exception ex)
        {
            Log.Write($"Không phát tiếp được media: {ex.Message}");
        }
    }
}
