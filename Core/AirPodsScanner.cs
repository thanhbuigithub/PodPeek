using Windows.Devices.Bluetooth.Advertisement;
using Windows.Storage.Streams;

namespace PodPeek.Core;

/// <summary>
/// Nghe các gói Bluetooth LE mà AirPods phát ra (không cần ghép đôi) để biết pin, nắp hộp, tai nào đang đeo.
/// </summary>
public sealed class AirPodsScanner : IDisposable
{
    readonly BluetoothLEAdvertisementWatcher _watcher;
    readonly Func<int> _rssiThreshold;
    readonly object _gate = new();

    PodStatus? _last;
    DateTimeOffset _lastSeen = DateTimeOffset.MinValue;
    DateTimeOffset _lastLidEvent = DateTimeOffset.MinValue;
    bool _disposed;

    /// <summary>Có gói mới từ AirPods đủ gần (đã lọc theo ngưỡng sóng).</summary>
    public event Action<PodStatus>? StatusUpdated;

    /// <summary>Vừa mở nắp hộp gần máy.</summary>
    public event Action<PodStatus>? LidOpened;

    /// <summary>Mọi gói tai nghe Apple, kể cả ở xa. Dùng cho chế độ --scan.</summary>
    public event Action<PodStatus>? RawSeen;

    /// <summary>Mọi gói Bluetooth LE nhận được (chỉ khi tạo với appleOnly = false). Dùng để kiểm tra Bluetooth có hoạt động.</summary>
    public event Action<BluetoothLEAdvertisementReceivedEventArgs>? AnySeen;

    public AirPodsScanner(Func<int> rssiThreshold, bool appleOnly = true)
    {
        _rssiThreshold = rssiThreshold;
        _watcher = new BluetoothLEAdvertisementWatcher { ScanningMode = BluetoothLEScanningMode.Active };
        if (appleOnly)
        {
            _watcher.AdvertisementFilter.Advertisement.ManufacturerData.Add(
                new BluetoothLEManufacturerData { CompanyId = ProximityMessage.AppleCompanyId });
        }
        _watcher.Received += OnReceived;
        _watcher.Stopped += (_, e) =>
        {
            if (!_disposed) Log.Write($"Quét BLE dừng ({e.Error}). Sẽ thử bật lại.");
        };
    }

    public BluetoothLEAdvertisementWatcherStatus Status => _watcher.Status;

    /// <summary>Bật quét nếu đang tắt (gọi định kỳ để tự hồi phục khi Bluetooth bị tắt rồi bật lại).</summary>
    public void EnsureRunning()
    {
        if (_disposed) return;
        var s = _watcher.Status;
        if (s is BluetoothLEAdvertisementWatcherStatus.Started or BluetoothLEAdvertisementWatcherStatus.Stopping) return;
        try
        {
            _watcher.Start();
            Log.Write("Đã bật quét Bluetooth LE");
        }
        catch (Exception ex)
        {
            Log.Write($"Không bật được quét Bluetooth LE: {ex.Message}");
        }
    }

    public void Stop()
    {
        try { _watcher.Stop(); } catch { }
    }

    void OnReceived(BluetoothLEAdvertisementWatcher sender, BluetoothLEAdvertisementReceivedEventArgs args)
    {
        AnySeen?.Invoke(args);

        foreach (var md in args.Advertisement.ManufacturerData)
        {
            if (md.CompanyId != ProximityMessage.AppleCompanyId) continue;

            var bytes = new byte[md.Data.Length];
            using (var reader = DataReader.FromBuffer(md.Data)) reader.ReadBytes(bytes);

            var status = ProximityMessage.TryParse(bytes, args.RawSignalStrengthInDBm, args.Timestamp);
            if (status is null) continue;

            RawSeen?.Invoke(status);
            if (status.Rssi >= _rssiThreshold()) Accept(status);
        }
    }

    void Accept(PodStatus s)
    {
        bool lidJustOpened;
        lock (_gate)
        {
            var now = s.Time;
            bool wasSilent = now - _lastSeen > TimeSpan.FromSeconds(15);

            // Có nhiều bộ AirPods ở gần: trong vài giây, giữ bộ có sóng mạnh hơn rõ rệt.
            if (_last != null && !wasSilent && now - _lastSeen < TimeSpan.FromSeconds(3)
                && s.Model.Id != _last.Model.Id && s.Rssi < _last.Rssi - 6)
                return;

            // "Vừa mở nắp": tai đang nằm trong hộp và nắp chuyển sang mở (hoặc hộp vừa lên tiếng
            // sau một lúc im lặng với nắp mở: hộp đóng thì AirPods không phát gì).
            // Đang đeo tai thì không bao giờ tính, vì bit nắp lúc đó không đúng.
            bool wasLidOpen = !wasSilent && (_last?.CaseLidOpen ?? false);
            lidJustOpened = s.CaseLidOpen && !wasLidOpen;
            if (lidJustOpened && now - _lastLidEvent < TimeSpan.FromSeconds(20)) lidJustOpened = false;
            if (lidJustOpened) _lastLidEvent = now;

            _last = s;
            _lastSeen = now;
        }

        StatusUpdated?.Invoke(s);
        if (lidJustOpened) LidOpened?.Invoke(s);
    }

    public void Dispose()
    {
        _disposed = true;
        _watcher.Received -= OnReceived;
        Stop();
    }
}
