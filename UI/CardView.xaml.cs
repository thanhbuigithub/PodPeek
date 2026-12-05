using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;

namespace PodPeek.UI;

/// <summary>iPhone-style card: AirPods illustration, battery rings, connect button and the options page.</summary>
public partial class CardView : UserControl
{
    PodViewModel? _vm;

    public CardView()
    {
        InitializeComponent();
        DataContextChanged += (_, _) => AttachViewModel();
    }

    static bool Animate => BatteryRing.AnimationsEnabled;

    void AttachViewModel()
    {
        if (_vm != null) _vm.PropertyChanged -= OnViewModelChanged;
        _vm = DataContext as PodViewModel;
        if (_vm == null) return;
        _vm.PropertyChanged += OnViewModelChanged;
        SyncPages(animate: false);
        SyncSpinner();
    }

    void OnViewModelChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName == nameof(PodViewModel.ShowSettings)) SyncPages(animate: true);
        else if (e.PropertyName == nameof(PodViewModel.IsBusy)) SyncSpinner();
    }

    /// <summary>Intro animation when the card appears: buds slide out of the case, battery rings fill from 0.</summary>
    public void PlayIntro()
    {
        if (!Animate) return;

        var spring = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.35 };
        var smooth = new CubicEase { EasingMode = EasingMode.EaseOut };

        LeftBudShift.BeginAnimation(TranslateTransform.XProperty, Anim(-36, -104, 620, 60, spring));
        RightBudShift.BeginAnimation(TranslateTransform.XProperty, Anim(36, 104, 620, 60, spring));
        LeftBud.BeginAnimation(OpacityProperty, Anim(0, 1, 280, 60, smooth));
        RightBud.BeginAnimation(OpacityProperty, Anim(0, 1, 280, 60, smooth));
        CaseScale.BeginAnimation(ScaleTransform.ScaleXProperty, Anim(0.9, 1, 480, 0, spring));
        CaseScale.BeginAnimation(ScaleTransform.ScaleYProperty, Anim(0.9, 1, 480, 0, spring));

        LeftRing.Replay();
        RightRing.Replay();
        CaseRing.Replay();
        SingleRing.Replay();
    }

    static DoubleAnimation Anim(double from, double to, int ms, int delayMs, IEasingFunction ease) =>
        new(from, to, new Duration(TimeSpan.FromMilliseconds(ms)))
        {
            BeginTime = TimeSpan.FromMilliseconds(delayMs),
            EasingFunction = ease,
        };

    void SyncPages(bool animate)
    {
        bool settings = _vm?.ShowSettings == true;
        FrameworkElement show = settings ? SettingsPage : MainPage;
        FrameworkElement hide = settings ? MainPage : SettingsPage;
        hide.Visibility = Visibility.Collapsed;
        show.Visibility = Visibility.Visible;

        if (!animate || !Animate) return;
        var shift = new TranslateTransform(settings ? 28 : -28, 0);
        show.RenderTransform = shift;
        var ease = new CubicEase { EasingMode = EasingMode.EaseOut };
        shift.BeginAnimation(TranslateTransform.XProperty, Anim(settings ? 28 : -28, 0, 280, 0, ease));
        show.BeginAnimation(OpacityProperty, Anim(0, 1, 220, 0, ease));
    }

    void SyncSpinner()
    {
        if (_vm?.IsBusy == true && Animate)
        {
            SpinnerRotate.BeginAnimation(RotateTransform.AngleProperty,
                new DoubleAnimation(0, 360, new Duration(TimeSpan.FromSeconds(0.9))) { RepeatBehavior = RepeatBehavior.Forever });
        }
        else
        {
            SpinnerRotate.BeginAnimation(RotateTransform.AngleProperty, null);
        }
    }
}
