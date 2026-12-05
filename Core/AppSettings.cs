using System.IO;
using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace PodPeek.Core;

public enum PopupPlacement { BottomCenter, BottomRight }

public enum AppTheme { System, Light, Dark }

/// <summary>
/// Cấu hình, lưu ở %APPDATA%\PodPeek\settings.json. Sửa file rồi khởi động lại app là có hiệu lực.
/// </summary>
public sealed class AppSettings
{
    /// <summary>Tên tai nghe đã ghép trong Windows. Để trống: tự tìm thiết bị có tên chứa "AirPods"/"Beats".</summary>
    public string? DeviceName { get; set; }

    /// <summary>Ngưỡng cường độ sóng (dBm) để coi là AirPods "của mình". Gần hơn = số lớn hơn (vd -50).</summary>
    public int RssiThreshold { get; set; } = -60;

    /// <summary>Hiện bảng kiểu iPhone khi mở nắp hộp gần máy.</summary>
    public bool PopupOnLidOpen { get; set; } = true;

    /// <summary>Mở nắp hộp là tự kết nối luôn.</summary>
    public bool AutoConnectOnLidOpen { get; set; }

    /// <summary>Kết nối xong thì chuyển âm thanh của Windows sang tai nghe.</summary>
    public bool AutoSwitchOutput { get; set; } = true;

    /// <summary>Tháo tai ra thì dừng nhạc, đeo lại thì phát tiếp (thử nghiệm).</summary>
    public bool PauseOnEarRemoval { get; set; }

    public PopupPlacement Placement { get; set; } = PopupPlacement.BottomCenter;

    public AppTheme Theme { get; set; } = AppTheme.System;

    /// <summary>Bảng tự bật khi mở nắp sẽ tự ẩn sau bao nhiêu giây (0 = không tự ẩn).</summary>
    public int AutoHideSeconds { get; set; } = 8;

    /// <summary>Phím tắt kết nối / ngắt. Ví dụ: "Ctrl+Alt+A", "Win+Shift+P". Để trống để tắt.</summary>
    public string Hotkey { get; set; } = "Ctrl+Alt+A";

    static readonly JsonSerializerOptions Json = new()
    {
        WriteIndented = true,
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping, // giữ nguyên dấu + và chữ tiếng Việt cho dễ sửa tay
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
            Log.Write($"Đọc settings.json lỗi, dùng mặc định: {ex.Message}");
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
            Log.Write($"Lưu settings.json lỗi: {ex.Message}");
        }
    }
}
