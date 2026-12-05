using System.Windows;
using Microsoft.Win32;
using PodPeek.Core;

namespace PodPeek.Shell;

/// <summary>Chọn bộ màu sáng / tối theo Windows hoặc theo cấu hình.</summary>
public static class ThemeManager
{
    const string PersonalizeKey = @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

    public static bool IsDark { get; private set; }

    /// <summary>Ứng dụng của Windows đang dùng giao diện tối?</summary>
    public static bool AppsUseDark => ReadDword("AppsUseLightTheme") == 0;

    /// <summary>Thanh taskbar đang tối? (quyết định màu icon ở khay)</summary>
    public static bool TaskbarIsDark => ReadDword("SystemUsesLightTheme") == 0;

    public static void Apply(AppTheme theme) =>
        Apply(theme == AppTheme.Dark || (theme == AppTheme.System && AppsUseDark));

    public static void Apply(bool dark)
    {
        IsDark = dark;
        var dict = new ResourceDictionary
        {
            Source = new Uri($"pack://application:,,,/Themes/{(dark ? "Dark" : "Light")}.xaml", UriKind.Absolute),
        };
        // Phần tử đầu tiên trong App.xaml luôn là bộ màu.
        Application.Current.Resources.MergedDictionaries[0] = dict;
    }

    static int ReadDword(string name)
    {
        using var key = Registry.CurrentUser.OpenSubKey(PersonalizeKey);
        return key?.GetValue(name) is int value ? value : 1;
    }
}
