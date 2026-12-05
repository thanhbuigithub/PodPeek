using Windows.Devices.Bluetooth.Advertisement;
using Windows.Storage.Streams;

namespace PodPeek.Core;

/// <summary>
/// Listens for the Bluetooth LE packets AirPods broadcast (no pairing needed) to read battery, case lid and which pod is worn.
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

    /// <summary>A new packet arrived from AirPods that are close enough (filtered by signal threshold).</summary>
    public event Action<PodStatus>? StatusUpdated;

    /// <summary>The case lid was just opened near the PC.</summary>
    public event Action<PodStatus>? LidOpened;

    /// <summary>Every Apple headphone packet, including distant ones. Used by the --scan mode.</summary>
    public event Action<PodStatus>? RawSeen;

    /// <summary>Every Bluetooth LE packet received (only when created with appleOnly = false). Used to check that Bluetooth works.</summary>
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
            if (!_disposed) Log.Write($"BLE scan stopped ({e.Error}). Will try to restart it.");
        };
    }

    public BluetoothLEAdvertisementWatcherStatus Status => _watcher.Status;

    /// <summary>Starts scanning if it is stopped (call periodically to recover when Bluetooth is turned off and back on).</summary>
    public void EnsureRunning()
    {
        if (_disposed) return;
        var s = _watcher.Status;
        if (s is BluetoothLEAdvertisementWatcherStatus.Started or BluetoothLEAdvertisementWatcherStatus.Stopping) return;
        try
        {
            _watcher.Start();
            Log.Write("Bluetooth LE scan started");
        }
        catch (Exception ex)
        {
            Log.Write($"Could not start Bluetooth LE scan: {ex.Message}");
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

            // Several AirPods sets nearby: for a few seconds, keep the one with a clearly stronger signal.
            if (_last != null && !wasSilent && now - _lastSeen < TimeSpan.FromSeconds(3)
                && s.Model.Id != _last.Model.Id && s.Rssi < _last.Rssi - 6)
                return;

            // "Just opened": the pods are in the case and the lid changed to open (or the case spoke up
            // after a quiet period with the lid open: a closed case makes AirPods broadcast nothing).
            // Never counted while a pod is worn, because the lid bit is not valid then.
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
