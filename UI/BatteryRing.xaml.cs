using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shapes;

namespace PodPeek.UI;

public partial class BatteryRing : UserControl
{
    /// <summary>Turns off the ring animation (used when exporting preview images).</summary>
    public static bool AnimationsEnabled { get; set; } = true;

    const double RingSize = 66, Thickness = 5;

    public static readonly DependencyProperty ValueProperty = DependencyProperty.Register(
        nameof(Value), typeof(int?), typeof(BatteryRing), new PropertyMetadata(null, (d, _) => ((BatteryRing)d).OnValueChanged()));

    public static readonly DependencyProperty IsChargingProperty = DependencyProperty.Register(
        nameof(IsCharging), typeof(bool), typeof(BatteryRing), new PropertyMetadata(false, (d, _) => ((BatteryRing)d).UpdateLook()));

    public static readonly DependencyProperty IconProperty = DependencyProperty.Register(
        nameof(Icon), typeof(ImageSource), typeof(BatteryRing), new PropertyMetadata(null, (d, e) => ((BatteryRing)d).IconImage.Source = (ImageSource?)e.NewValue));

    public static readonly DependencyProperty MirrorIconProperty = DependencyProperty.Register(
        nameof(MirrorIcon), typeof(bool), typeof(BatteryRing), new PropertyMetadata(false, (d, e) =>
            ((BatteryRing)d).IconImage.RenderTransform = (bool)e.NewValue ? new ScaleTransform(-1, 1) : Transform.Identity));

    public static readonly DependencyProperty LabelProperty = DependencyProperty.Register(
        nameof(Label), typeof(string), typeof(BatteryRing), new PropertyMetadata("", (d, e) => ((BatteryRing)d).LabelText.Text = (string)e.NewValue));

    static readonly DependencyProperty ProgressProperty = DependencyProperty.Register(
        "Progress", typeof(double), typeof(BatteryRing), new PropertyMetadata(0.0, (d, _) => ((BatteryRing)d).UpdateArc()));

    public BatteryRing()
    {
        InitializeComponent();
    }

    public int? Value { get => (int?)GetValue(ValueProperty); set => SetValue(ValueProperty, value); }
    public bool IsCharging { get => (bool)GetValue(IsChargingProperty); set => SetValue(IsChargingProperty, value); }
    public ImageSource? Icon { get => (ImageSource?)GetValue(IconProperty); set => SetValue(IconProperty, value); }
    public bool MirrorIcon { get => (bool)GetValue(MirrorIconProperty); set => SetValue(MirrorIconProperty, value); }
    public string Label { get => (string)GetValue(LabelProperty); set => SetValue(LabelProperty, value); }

    double Progress => (double)GetValue(ProgressProperty);

    /// <summary>Replays the ring animation from 0 (call when the popup has just appeared).</summary>
    public void Replay()
    {
        if (Value is null || !AnimationsEnabled) return;
        BeginAnimation(ProgressProperty, null);
        SetValue(ProgressProperty, 0.0);
        AnimateTo(Value.Value / 100.0, delayMs: 120);
    }

    void OnValueChanged()
    {
        UpdateLook();
        double target = (Value ?? 0) / 100.0;
        if (AnimationsEnabled && IsLoaded) AnimateTo(target, 0);
        else
        {
            BeginAnimation(ProgressProperty, null);
            SetValue(ProgressProperty, target);
        }
    }

    void AnimateTo(double target, int delayMs)
    {
        var animation = new DoubleAnimation(target, new Duration(TimeSpan.FromMilliseconds(700)))
        {
            BeginTime = TimeSpan.FromMilliseconds(delayMs),
            EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut },
        };
        BeginAnimation(ProgressProperty, animation);
    }

    void UpdateLook()
    {
        PercentText.Text = Value is int v ? $"{v}%" : "—";
        Bolt.Visibility = IsCharging && Value is not null ? Visibility.Visible : Visibility.Collapsed;

        // Charging: green. Low battery (<= 20%): red. Otherwise: green.
        string brushKey = !IsCharging && Value is <= 20 ? "RedBrush" : "GreenBrush";
        ArcPath.SetResourceReference(Shape.StrokeProperty, brushKey);
        IconImage.Opacity = Value is null ? 0.45 : 1;
    }

    void UpdateArc()
    {
        double p = Math.Clamp(Progress, 0, 1);
        double r = (RingSize - Thickness) / 2, c = RingSize / 2;

        if (p <= 0.002)
        {
            ArcPath.Data = null;
            return;
        }
        if (p >= 0.999)
        {
            ArcPath.Data = new EllipseGeometry(new Point(c, c), r, r);
            return;
        }

        double angle = p * 2 * Math.PI;
        var figure = new PathFigure { StartPoint = new Point(c, c - r), IsClosed = false, IsFilled = false };
        figure.Segments.Add(new ArcSegment(
            new Point(c + r * Math.Sin(angle), c - r * Math.Cos(angle)),
            new Size(r, r), 0, isLargeArc: p > 0.5, SweepDirection.Clockwise, isStroked: true));
        ArcPath.Data = new PathGeometry(new[] { figure });
    }
}
