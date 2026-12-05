using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Runtime.CompilerServices;
using System.Windows.Input;
using PodPeek.Core;
using PodPeek.Shell;

namespace PodPeek.UI;

public enum LinkState { NotPaired, Disconnected, Connecting, Connected, Disconnecting }

public sealed record DeviceChoice(string Name, bool IsSelected);

/// <summary>Everything the popup card shows. UI text itself lives in Lang/en.xaml and Lang/vi.xaml.</summary>
public sealed class PodViewModel : INotifyPropertyChanged
{
    readonly AppSettings _settings;
    readonly bool _persist;

    string? _deviceName;
    LinkState _link = LinkState.NotPaired;
    PodStatus? _pods;
    bool _showSettings;
    string _notice = "";

    public PodViewModel(AppSettings settings, bool persist = true)
    {
        _settings = settings;
        _persist = persist;
        PrimaryCommand = new RelayCommand(_ => PrimaryRequested?.Invoke());
        CloseCommand = new RelayCommand(_ => CloseRequested?.Invoke());
        ShowSettingsCommand = new RelayCommand(_ => ShowSettings = true);
        BackCommand = new RelayCommand(_ => ShowSettings = false);
        SelectDeviceCommand = new RelayCommand(p => { if (p is string name) DeviceSelected?.Invoke(name); });
        OpenBluetoothSettingsCommand = new RelayCommand(_ => OpenBluetoothSettingsRequested?.Invoke());
        OpenConfigCommand = new RelayCommand(_ => OpenConfigRequested?.Invoke());
        QuitCommand = new RelayCommand(_ => QuitRequested?.Invoke());
        Loc.Changed += () => RaiseMany(nameof(Subtitle), nameof(PrimaryText), nameof(HintText),
                                       nameof(IsEnglish), nameof(IsVietnamese));
    }

    // ── Events handled by App ──
    public event Action? PrimaryRequested;
    public event Action? CloseRequested;
    public event Action<string>? DeviceSelected;
    public event Action? OpenBluetoothSettingsRequested;
    public event Action? OpenConfigRequested;
    public event Action? QuitRequested;
    public event PropertyChangedEventHandler? PropertyChanged;

    public ICommand PrimaryCommand { get; }
    public ICommand CloseCommand { get; }
    public ICommand ShowSettingsCommand { get; }
    public ICommand BackCommand { get; }
    public ICommand SelectDeviceCommand { get; }
    public ICommand OpenBluetoothSettingsCommand { get; }
    public ICommand OpenConfigCommand { get; }
    public ICommand QuitCommand { get; }

    // ── State ──
    public string? DeviceName
    {
        get => _deviceName;
        set { if (Set(ref _deviceName, value)) Raise(nameof(Title)); }
    }

    public LinkState Link
    {
        get => _link;
        set
        {
            if (!Set(ref _link, value)) return;
            RaiseMany(nameof(Subtitle), nameof(PrimaryText), nameof(PrimaryIsAccent), nameof(IsBusy),
                  nameof(IsConnected), nameof(HintText));
        }
    }

    public PodStatus? Pods
    {
        get => _pods;
        set
        {
            if (!Set(ref _pods, value)) return;
            RaiseMany(nameof(Title), nameof(HasBattery), nameof(IsHeadphones), nameof(IsEarbuds), nameof(HintText),
                  nameof(LeftBattery), nameof(RightBattery), nameof(CaseBattery), nameof(SingleBattery),
                  nameof(LeftCharging), nameof(RightCharging), nameof(CaseCharging), nameof(SingleCharging));
        }
    }

    public bool ShowSettings { get => _showSettings; set => Set(ref _showSettings, value); }

    /// <summary>Short message under the button (error, tip). Empty = hidden.</summary>
    public string Notice { get => _notice; set => Set(ref _notice, value); }

    public ObservableCollection<DeviceChoice> PairedDevices { get; } = new();

    public void SetPairedDevices(IEnumerable<string> names, string? selected)
    {
        PairedDevices.Clear();
        foreach (var name in names)
            PairedDevices.Add(new DeviceChoice(name, string.Equals(name, selected, StringComparison.OrdinalIgnoreCase)));
        Raise(nameof(HasPairedDevices));
    }

    public bool HasPairedDevices => PairedDevices.Count > 0;

    // ── Text ──
    public string Title => !string.IsNullOrWhiteSpace(DeviceName) ? DeviceName! : Pods?.Model.Name ?? "AirPods";

    public string Subtitle => Loc.T(Link switch
    {
        LinkState.NotPaired => "S.Status.NotPaired",
        LinkState.Disconnected => "S.Status.Disconnected",
        LinkState.Connecting => "S.Status.Connecting",
        LinkState.Connected => "S.Status.Connected",
        _ => "S.Status.Disconnecting",
    });

    public string PrimaryText => Loc.T(Link switch
    {
        LinkState.NotPaired => "S.Button.Pair",
        LinkState.Disconnected => "S.Button.Connect",
        LinkState.Connecting => "S.Button.Connecting",
        LinkState.Connected => "S.Button.Disconnect",
        _ => "S.Button.Disconnecting",
    });

    public string HintText => Link == LinkState.NotPaired ? Loc.T("S.Hint.Pair")
        : Pods is null ? Loc.T("S.Hint.OpenCase") : "";

    public bool PrimaryIsAccent => Link is LinkState.NotPaired or LinkState.Disconnected or LinkState.Connecting;
    public bool IsBusy => Link is LinkState.Connecting or LinkState.Disconnecting;
    public bool IsConnected => Link == LinkState.Connected;

    // ── Battery ──
    public bool HasBattery => Pods is not null;
    public bool IsHeadphones => Pods?.Model.Kind == PodKind.Headphones;
    public bool IsEarbuds => !IsHeadphones;
    public int? LeftBattery => Pods?.Left;
    public int? RightBattery => Pods?.Right;
    public int? CaseBattery => Pods?.Case;
    public int? SingleBattery => Pods?.Single;
    public bool LeftCharging => Pods?.LeftCharging ?? false;
    public bool RightCharging => Pods?.RightCharging ?? false;
    public bool CaseCharging => Pods?.CaseCharging ?? false;
    public bool SingleCharging => Pods?.LeftCharging ?? false;

    // ── Options (written straight to settings.json) ──
    public bool PopupOnLidOpen
    {
        get => _settings.PopupOnLidOpen;
        set { _settings.PopupOnLidOpen = value; SaveSettings(); }
    }

    public bool AutoConnectOnLidOpen
    {
        get => _settings.AutoConnectOnLidOpen;
        set { _settings.AutoConnectOnLidOpen = value; SaveSettings(); }
    }

    public bool AutoSwitchOutput
    {
        get => _settings.AutoSwitchOutput;
        set { _settings.AutoSwitchOutput = value; SaveSettings(); }
    }

    public bool PauseOnEarRemoval
    {
        get => _settings.PauseOnEarRemoval;
        set { _settings.PauseOnEarRemoval = value; SaveSettings(); }
    }

    public bool StartWithWindows
    {
        get => _persist && StartupRegistration.IsEnabled;
        set { if (_persist) StartupRegistration.Set(value); Raise(); }
    }

    // Two radio buttons bind to these; the one being unchecked sends false, which is ignored.
    public bool IsEnglish
    {
        get => Loc.Current == AppLanguage.English;
        set { if (value) SetLanguage(AppLanguage.English); }
    }

    public bool IsVietnamese
    {
        get => Loc.Current == AppLanguage.Vietnamese;
        set { if (value) SetLanguage(AppLanguage.Vietnamese); }
    }

    void SetLanguage(AppLanguage language)
    {
        if (Loc.Current == language && _settings.Language == language) return;
        _settings.Language = language;
        if (_persist) _settings.Save();
        Loc.Apply(language);
    }

    void SaveSettings([CallerMemberName] string? name = null)
    {
        if (_persist) _settings.Save();
        Raise(name);
    }

    // ── INotifyPropertyChanged ──
    bool Set<T>(ref T field, T value, [CallerMemberName] string? name = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value)) return false;
        field = value;
        Raise(name);
        return true;
    }

    void Raise([CallerMemberName] string? name = null) =>
        PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(name));

    void RaiseMany(params string[] names)
    {
        foreach (var n in names) Raise(n);
    }
}

public sealed class RelayCommand : ICommand
{
    readonly Action<object?> _run;
    public RelayCommand(Action<object?> run) => _run = run;
    public event EventHandler? CanExecuteChanged { add { } remove { } }
    public bool CanExecute(object? parameter) => true;
    public void Execute(object? parameter) => _run(parameter);
}
