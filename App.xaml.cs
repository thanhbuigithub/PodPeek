using System.Diagnostics;
using System.Windows;
using System.Windows.Threading;
using Microsoft.Win32;
using PodPeek.Core;
using PodPeek.Shell;
using PodPeek.UI;

namespace PodPeek;

/// <summary>Wires everything together: BLE scanner → popup card, tray icon and hotkey → connect.</summary>
public partial class App : Application
{
    Mutex? _singleInstance;
    AppSettings _settings = new();
    PodViewModel? _vm;
    PodPopup? _popup;
    TrayIcon? _tray;
    AirPodsScanner? _scanner;
    PairedDeviceMonitor? _paired;
    GlobalHotKey? _hotkey;
    DispatcherTimer? _housekeeping;
    readonly MediaControl _media = new();

    DateTime _busyUntil;
    bool? _wasConnected;
    int _lastInEar = -1;
    bool _taskbarDark;
    string _trayKey = "";

    protected override async void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        DispatcherUnhandledException += (_, a) =>
        {
            Log.Write($"Unhandled exception: {a.Exception}");
            a.Handled = true;
        };

        // Developer tools: --render, --scan, --audio (see README).
        if (e.Args.Length > 0 && e.Args[0].StartsWith("--", StringComparison.Ordinal))
        {
            await DevTools.RunAsync(e.Args);
            Shutdown();
            return;
        }

        _singleInstance = new Mutex(true, @"Local\PodPeek.SingleInstance", out bool isFirst);
        if (!isFirst)
        {
            Shutdown();
            return;
        }

        _settings = AppSettings.Load();
        ThemeManager.Apply(_settings.Theme);
        Loc.Apply(_settings.Language);
        _taskbarDark = ThemeManager.TaskbarIsDark;
        SystemEvents.UserPreferenceChanged += OnUserPreferenceChanged;

        _vm = new PodViewModel(_settings);
        _vm.PrimaryRequested += () => _ = OnPrimaryAsync();
        _vm.CloseRequested += () => _popup?.HideAnimated();
        _vm.DeviceSelected += name =>
        {
            _settings.DeviceName = name;
            _settings.Save();
            _ = _paired?.RefreshAsync();
        };
        _vm.OpenBluetoothSettingsRequested += OpenBluetoothSettings;
        _vm.OpenConfigRequested += () => Process.Start(new ProcessStartInfo(Log.Folder) { UseShellExecute = true });
        _vm.QuitRequested += () => Shutdown();
        Loc.Changed += UpdateTray;

        _popup = new PodPopup(_vm);
        _tray = new TrayIcon();
        _tray.Clicked += OnTrayClicked;

        _paired = new PairedDeviceMonitor(() => _settings.DeviceName);
        _paired.Changed += () => Dispatcher.InvokeAsync(SyncPairedDevice);
        _paired.Start();

        _scanner = new AirPodsScanner(() => _settings.RssiThreshold);
        _scanner.StatusUpdated += s => Dispatcher.InvokeAsync(() => OnPodStatus(s));
        _scanner.LidOpened += s => Dispatcher.InvokeAsync(() => OnLidOpened(s));
        _scanner.EnsureRunning();

        _hotkey = new GlobalHotKey(_settings.Hotkey);
        _hotkey.Pressed += () => _ = OnPrimaryAsync(fromHotkey: true);

        _housekeeping = new DispatcherTimer { Interval = TimeSpan.FromSeconds(15) };
        _housekeeping.Tick += (_, _) => Housekeeping();
        _housekeeping.Start();

        UpdateTray();
        Log.Write($"PodPeek started ({Loc.Current})");
    }

    // ───────────── Connect / disconnect ─────────────

    async Task OnPrimaryAsync(bool fromHotkey = false)
    {
        if (_vm is null) return;
        switch (_vm.Link)
        {
            case LinkState.NotPaired:
                if (!fromHotkey) OpenBluetoothSettings();
                break;
            case LinkState.Disconnected:
                if (fromHotkey) _popup?.ShowAt(_settings.Placement, activate: false, autoHideSeconds: 4);
                await ConnectAsync();
                break;
            case LinkState.Connected:
                if (fromHotkey) _popup?.ShowAt(_settings.Placement, activate: false, autoHideSeconds: 3);
                await DisconnectAsync();
                break;
        }
    }

    async Task ConnectAsync()
    {
        var name = _paired?.DeviceName;
        if (_vm is null || name is null) return;

        _vm.Notice = "";
        _vm.Link = LinkState.Connecting;
        _busyUntil = DateTime.Now.AddSeconds(15);

        int sent = await Task.Run(() => BluetoothAudio.Connect(name));
        if (sent == 0)
        {
            _busyUntil = DateTime.MinValue;
            SyncPairedDevice();
            ShowNotice("S.Notice.NoEndpoint");
            return;
        }

        await Task.Delay(TimeSpan.FromSeconds(15));
        if (_vm.Link == LinkState.Connecting)
        {
            SyncPairedDevice();
            if (_vm.Link != LinkState.Connected) ShowNotice("S.Notice.NoResponse");
        }
    }

    async Task DisconnectAsync()
    {
        var name = _paired?.DeviceName;
        if (_vm is null || name is null) return;

        _vm.Notice = "";
        _vm.Link = LinkState.Disconnecting;
        _busyUntil = DateTime.Now.AddSeconds(8);

        int sent = await Task.Run(() => BluetoothAudio.Disconnect(name));
        if (sent == 0) _busyUntil = DateTime.MinValue;

        await Task.Delay(TimeSpan.FromSeconds(8));
        if (_vm.Link == LinkState.Disconnecting) SyncPairedDevice();
    }

    void SyncPairedDevice()
    {
        if (_vm is null || _paired is null) return;

        var name = _paired.DeviceName;
        bool connected = _paired.IsConnected;
        _vm.SetPairedDevices(_paired.PairedNames, name);
        _vm.DeviceName = name;

        var actual = name is null ? LinkState.NotPaired : connected ? LinkState.Connected : LinkState.Disconnected;
        bool busy = DateTime.Now < _busyUntil;
        bool waiting = busy && ((_vm.Link == LinkState.Connecting && actual != LinkState.Connected)
                             || (_vm.Link == LinkState.Disconnecting && actual == LinkState.Connected));
        if (!waiting)
        {
            _vm.Link = actual;
            _busyUntil = DateTime.MinValue;
        }

        if (_wasConnected == false && connected && name is not null) OnConnected(name);
        if (!connected) _lastInEar = -1;
        _wasConnected = connected;
        UpdateTray();
    }

    void OnConnected(string name)
    {
        if (_vm != null) _vm.Notice = "";
        if (!_settings.AutoSwitchOutput) return;

        // The audio endpoint shows up a few seconds after the Bluetooth link.
        _ = Task.Run(async () =>
        {
            for (int i = 0; i < 12; i++)
            {
                if (BluetoothAudio.SetDefaultOutput(name)) return;
                await Task.Delay(1000);
            }
            Log.Write("Could not switch audio output to the headset");
        });
    }

    // ───────────── AirPods advertisements ─────────────

    void OnPodStatus(PodStatus s)
    {
        if (_vm is null) return;
        _vm.Pods = s;

        if (_settings.PauseOnEarRemoval && _vm.Link == LinkState.Connected && s.Model.Kind == PodKind.Earbuds)
        {
            int inEar = s.InEarCount;
            if (_lastInEar >= 0 && inEar < _lastInEar) _ = _media.PauseIfPlayingAsync();
            else if (_lastInEar >= 0 && inEar > _lastInEar) _ = _media.ResumeIfPausedByUsAsync();
            _lastInEar = inEar;
        }
        UpdateTray();
    }

    void OnLidOpened(PodStatus s)
    {
        Log.Write($"Case opened: {s.Model.Name}, {s.Rssi} dBm");
        if (_settings.PopupOnLidOpen) _popup?.ShowAt(_settings.Placement, activate: false, _settings.AutoHideSeconds);
        if (_settings.AutoConnectOnLidOpen && _vm?.Link == LinkState.Disconnected) _ = ConnectAsync();
    }

    // ───────────── Tray icon, appearance ─────────────

    void OnTrayClicked()
    {
        if (_popup is null) return;
        if (_popup.IsShown)
        {
            _popup.HideAnimated();
            return;
        }
        // Clicking the icon while the card is open hides the card (it loses focus) - don't reopen it.
        if ((DateTime.Now - _popup.LastDeactivateHide).TotalMilliseconds < 400) return;
        _popup.ShowAt(PopupPlacement.BottomRight, activate: true, autoHideSeconds: 0);
    }

    void UpdateTray()
    {
        if (_tray is null || _vm is null) return;

        bool connected = _vm.Link == LinkState.Connected;
        string tip = $"{_vm.Title} · {_vm.Subtitle}";
        if (_vm.Pods is { } p)
        {
            tip += p.Model.Kind == PodKind.Headphones
                ? $"\n{Loc.T("S.Battery.Single")} {Pct(p.Single)}"
                : $"\n{Loc.T("S.Battery.Left")} {Pct(p.Left)} · {Loc.T("S.Battery.Right")} {Pct(p.Right)} · {Loc.T("S.Battery.Case")} {Pct(p.Case)}";
        }

        string key = $"{connected}|{_taskbarDark}|{tip}";
        if (key == _trayKey) return;
        _trayKey = key;
        _tray.Update(connected, _taskbarDark, tip);
    }

    static string Pct(int? value) => value is int v ? $"{v}%" : "—";

    /// <summary>Shows a localized message under the button for 8 seconds.</summary>
    void ShowNotice(string key)
    {
        if (_vm is null) return;
        string text = Loc.T(key);
        _vm.Notice = text;
        var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(8) };
        timer.Tick += (_, _) =>
        {
            timer.Stop();
            if (_vm.Notice == text) _vm.Notice = "";
        };
        timer.Start();
    }

    void Housekeeping()
    {
        _scanner?.EnsureRunning();
        if (_vm?.Pods is { } p && DateTimeOffset.Now - p.Time > TimeSpan.FromMinutes(5))
        {
            _vm.Pods = null;
            UpdateTray();
        }
    }

    void OnUserPreferenceChanged(object sender, UserPreferenceChangedEventArgs e)
    {
        if (e.Category != UserPreferenceCategory.General) return;
        Dispatcher.InvokeAsync(() =>
        {
            ThemeManager.Apply(_settings.Theme);
            _taskbarDark = ThemeManager.TaskbarIsDark;
            UpdateTray();
        });
    }

    static void OpenBluetoothSettings() =>
        Process.Start(new ProcessStartInfo("ms-settings:bluetooth") { UseShellExecute = true });

    protected override void OnExit(ExitEventArgs e)
    {
        SystemEvents.UserPreferenceChanged -= OnUserPreferenceChanged;
        _housekeeping?.Stop();
        _hotkey?.Dispose();
        _scanner?.Dispose();
        _paired?.Dispose();
        _tray?.Dispose();
        _singleInstance?.Dispose();
        base.OnExit(e);
    }
}
