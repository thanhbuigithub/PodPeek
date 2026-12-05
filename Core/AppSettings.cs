using System.IO;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace PodPeek.Core;

public enum PopupPlacement { BottomCenter, BottomRight }

public enum AppTheme { System, Light, Dark }

/// <summary>UI language. System picks Vietnamese when Windows is in Vietnamese, English otherwise.</summary>
public enum AppLanguage { System, English, Vietnamese }

/// <summary>
/// User settings, stored in %APPDATA%\PodPeek\settings.json. Edit the file and restart the app to apply.
/// </summary>
public sealed class AppSettings
{
    /// <summary>Name of the paired headset in Windows. Empty: pick the first device whose name contains "AirPods"/"Beats".</summary>
    public string? DeviceName { get; set; }

    /// <summary>Signal strength (dBm) above which nearby AirPods count as "mine". Closer = higher number (e.g. -50).</summary>
    public int RssiThreshold { get; set; } = -60;

    /// <summary>Show the iPhone-style card when the case is opened near the PC.</summary>
    public bool PopupOnLidOpen { get; set; } = true;

    /// <summary>Connect as soon as the case is opened.</summary>
    public bool AutoConnectOnLidOpen { get; set; }

    /// <summary>Make the headset the default Windows output once it connects.</summary>
    public bool AutoSwitchOutput { get; set; } = true;

    /// <summary>Pause media when an earbud is taken out, resume when it goes back in (experimental).</summary>
    public bool PauseOnEarRemoval { get; set; }

    public PopupPlacement Placement { get; set; } = PopupPlacement.BottomCenter;

    public AppTheme Theme { get; set; } = AppTheme.System;

    public AppLanguage Language { get; set; } = AppLanguage.System;

    /// <summary>Seconds before a card that opened by itself (case opened) hides again. 0 = never.</summary>
    public int AutoHideSeconds { get; set; } = 8;

    /// <summary>Global connect / disconnect hotkey, e.g. "Ctrl+Alt+A" or "Win+Shift+P". Empty to disable.</summary>
    public string Hotkey { get; set; } = "Ctrl+Alt+A";

    static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = true,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping, // keep "+" and non-ASCII readable for hand editing
        ReadCommentHandling = JsonCommentHandling.Skip,
        AllowTrailingCommas = true,
        Converters = { new JsonStringEnumConverter() },
    };

    public static string FilePath => System.IO.Path.Combine(Log.Folder, "settings.json");

    public static AppSettings Load()
    {
        try
        {
            if (File.Exists(FilePath))
                return JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(FilePath), Json) ?? new AppSettings();
        }
        catch (Exception ex)
        {
            Log.Write($"Could not read settings.json, using defaults: {ex.Message}");
            return new AppSettings();
        }

        var fresh = new AppSettings();
        fresh.Save();
        return fresh;
    }

    public void Save()
    {
        try
        {
            Directory.CreateDirectory(Log.Folder);
            File.WriteAllText(FilePath, JsonSerializer.Serialize(this, Json));
        }
        catch (Exception ex)
        {
            Log.Write($"Could not save settings.json: {ex.Message}");
        }
    }
}
