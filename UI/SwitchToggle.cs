using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace PodPeek.UI;

/// <summary>iOS-style toggle switch. The visuals live in the "SwitchRow" style in Themes/Controls.xaml.</summary>
public sealed class SwitchToggle : CheckBox
{
    /// <summary>Turns off animation (used when exporting preview images).</summary>
    public static bool AnimationsEnabled { get; set; } = true;

    const double Travel = 18;
    readonly TranslateTransform _shift = new();
    UIElement? _trackOn;

    public override void OnApplyTemplate()
    {
        base.OnApplyTemplate();
        if (GetTemplateChild("Thumb") is UIElement thumb) thumb.RenderTransform = _shift;
        _trackOn = GetTemplateChild("TrackOn") as UIElement;
        Sync(animate: false);
    }

    protected override void OnChecked(RoutedEventArgs e)
    {
        base.OnChecked(e);
        Sync(animate: true);
    }

    protected override void OnUnchecked(RoutedEventArgs e)
    {
        base.OnUnchecked(e);
        Sync(animate: true);
    }

    void Sync(bool animate)
    {
        bool on = IsChecked == true;
        double x = on ? Travel : 0, opacity = on ? 1 : 0;

        if (animate && AnimationsEnabled && IsLoaded)
        {
            var duration = new Duration(TimeSpan.FromMilliseconds(200));
            var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
            _shift.BeginAnimation(TranslateTransform.XProperty, new DoubleAnimation(x, duration) { EasingFunction = ease });
            _trackOn?.BeginAnimation(OpacityProperty, new DoubleAnimation(opacity, duration));
        }
        else
        {
            _shift.BeginAnimation(TranslateTransform.XProperty, null);
            _shift.X = x;
            if (_trackOn != null)
            {
                _trackOn.BeginAnimation(OpacityProperty, null);
                _trackOn.Opacity = opacity;
            }
        }
    }
}
