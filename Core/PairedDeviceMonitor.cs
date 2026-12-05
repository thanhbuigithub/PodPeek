using Windows.Devices.Bluetooth;
using Windows.Devices.Enumeration;

namespace PodPeek.Core;

/// <summary>
/// Tracks the headsets paired with Windows and the connection state of the selected one.
/// </summary>
public sealed class PairedDeviceMonitor : IDisposable
{
    readonly Func<string?> _preferredName;
    readonly Dictionary<string, string> _paired = new(); // id -> name
    readonly SemaphoreSlim _selectLock = new(1, 1);
    DeviceWatcher? _watcher;
    BluetoothDevice? _device;

    /// <summary>Something changed (device list, selected device, or connection state). Raised from a background thread.</summary>
    public event Action? Changed;

    public PairedDeviceMonitor(Func<string?> preferredName) => _preferredName = preferredName;

    public string? DeviceName => _device?.Name;

    public bool IsConnected => _device?.ConnectionStatus == BluetoothConnectionStatus.Connected;

    public IReadOnlyList<string> PairedNames
    {
        get
        {
            lock (_paired)
                return _paired.Values.Distinct(StringComparer.OrdinalIgnoreCase)
                    .OrderBy(n => n, StringComparer.CurrentCultureIgnoreCase).ToList();
        }
    }

    public void Start()
    {
        _watcher = DeviceInformation.CreateWatcher(BluetoothDevice.GetDeviceSelectorFromPairingState(true));
        _watcher.Added += (watcher, info) =>
        {
            lock (_paired) _paired[info.Id] = info.Name;
            _ = RefreshAsync();
        };
        _watcher.Removed += (watcher, update) =>
        {
            lock (_paired) _paired.Remove(update.Id);
            _ = RefreshAsync();
        };
        _watcher.EnumerationCompleted += (_, _) => _ = RefreshAsync();
        _watcher.Start();
    }

    /// <summary>Re-selects the device from the configuration (call after the user changes headset).</summary>
    public async Task RefreshAsync()
    {
        await _selectLock.WaitAsync();
        try
        {
            string? id;
            lock (_paired) id = PickDeviceId();

            if (id != _device?.DeviceId)
            {
                if (_device != null)
                {
                    _device.ConnectionStatusChanged -= OnConnectionChanged;
                    _device.Dispose();
                    _device = null;
                }

                if (id != null)
                {
                    try
                    {
                        _device = await BluetoothDevice.FromIdAsync(id);
                        if (_device != null)
                        {
                            _device.ConnectionStatusChanged += OnConnectionChanged;
                            Log.Write($"Monitoring headset: {_device.Name} ({_device.ConnectionStatus})");
                        }
                    }
                    catch (Exception ex)
                    {
                        Log.Write($"Could not open Bluetooth device: {ex.Message}");
                    }
                }
            }
        }
        finally
        {
            _selectLock.Release();
        }

        Changed?.Invoke();
    }

    string? PickDeviceId()
    {
        var preferred = _preferredName();
        if (!string.IsNullOrWhiteSpace(preferred))
        {
            foreach (var (id, name) in _paired)
                if (string.Equals(name, preferred, StringComparison.OrdinalIgnoreCase)) return id;
            return null;
        }

        foreach (var (id, name) in _paired)
            if (LooksLikeApplePods(name)) return id;
        return null;
    }

    static bool LooksLikeApplePods(string name) =>
        name.Contains("AirPods", StringComparison.OrdinalIgnoreCase)
        || name.Contains("Beats", StringComparison.OrdinalIgnoreCase)
        || name.Contains("Powerbeats", StringComparison.OrdinalIgnoreCase);

    void OnConnectionChanged(BluetoothDevice sender, object args)
    {
        Log.Write($"{sender.Name}: {sender.ConnectionStatus}");
        Changed?.Invoke();
    }

    public void Dispose()
    {
        try { _watcher?.Stop(); } catch { }
        if (_device != null)
        {
            _device.ConnectionStatusChanged -= OnConnectionChanged;
            _device.Dispose();
        }
    }
}
