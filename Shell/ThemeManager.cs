using System.Windows;
using Microsoft.Win32;
using PodPeek.Core;

namespace PodPeek.Shell;

/// <summary>Chooses the light / dark palette from Windows or from the configuration.</summary>
public static class ThemeManager
{
    const string PersonalizeKey = @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

    public static bool IsDark { get; private set; }

    /// <summary>Is Windows app mode set to dark?</summary>
    public static bool AppsUseDark => ReadDword("AppsUseLightTheme") == 0;

    /// <summary>Is the taskbar dark? (decides the tray icon color)</summary>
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
        // The first element in App.xaml is always the color palette.
        Application.Current.Resources.MergedDictionaries[0] = dict;
    }

    static int ReadDword(string name)
    {
        using var key = Registry.CurrentUser.OpenSubKey(PersonalizeKey);
        return key?.GetValue(name) is int value ? value : 1;
    }
}
