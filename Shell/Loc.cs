using System.Globalization;
using System.Windows;
using PodPeek.Core;

namespace PodPeek.Shell;

/// <summary>
/// UI text. Strings live in Lang/en.xaml and Lang/vi.xaml: XAML reads them with {DynamicResource S.*},
/// code with <see cref="T"/>. Switching language swaps one merged dictionary, so open windows update at once.
/// </summary>
public static class Loc
{
    /// <summary>Index in Application.Resources.MergedDictionaries reserved for the language (0 is the theme).</summary>
    const int Slot = 1;

    /// <summary>The language currently shown (never System).</summary>
    public static AppLanguage Current { get; private set; } = AppLanguage.English;

    /// <summary>Raised after the language dictionary is swapped.</summary>
    public static event Action? Changed;

    public static AppLanguage Resolve(AppLanguage choice) =>
        choice != AppLanguage.System ? choice
        : CultureInfo.CurrentUICulture.TwoLetterISOLanguageName == "vi" ? AppLanguage.Vietnamese
        : AppLanguage.English;

    public static void Apply(AppLanguage choice)
    {
        var lang = Resolve(choice);
        string file = lang == AppLanguage.Vietnamese ? "vi" : "en";
        var dict = new ResourceDictionary { Source = new Uri($"pack://application:,,,/Lang/{file}.xaml", UriKind.Absolute) };
        Application.Current.Resources.MergedDictionaries[Slot] = dict;
        Current = lang;
        Changed?.Invoke();
    }

    public static string T(string key) => Application.Current?.TryFindResource(key) as string ?? key;
}
