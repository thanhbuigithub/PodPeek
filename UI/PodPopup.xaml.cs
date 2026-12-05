using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;
using PodPeek.Core;

namespace PodPeek.UI;

/// <summary>Cửa sổ trong suốt chứa thẻ, trượt lên từ đáy màn hình như trên iPhone.</summary>
public partial class PodPopup : Window
{
    readonly PodViewModel _vm;
    readonly DispatcherTimer _autoHide = new();
    PopupPlacement _placement = PopupPlacement.BottomCenter;
    bool _hiding;
    bool _hideOnDeactivate;

    public PodPopup(PodViewModel vm)
    {
        InitializeComponent();
        _vm = vm;
        DataContext = vm;

        _autoHide.Tick += (_, _) =>
        {
            _autoHide.Stop();
            if (IsMouseOver || _vm.ShowSettings || _vm.IsBusy) _autoHide.Start();
            else HideAnimated();
        };
        MouseEnter += (_, _) => _autoHide.Stop();
        MouseLeave += (_, _) => { if (_autoHide.Interval > TimeSpan.Zero && !_hideOnDeactivate) _autoHide.Start(); };
        PreviewMouseDown += (_, _) => _hideOnDeactivate = true; // người dùng đã bấm vào: ẩn khi click ra ngoài
        Deactivated += (_, _) =>
        {
            if (!_hideOnDeactivate || !IsVisible) return;
            LastDeactivateHide = DateTime.Now;
            HideAnimated();
        };
        SizeChanged += (_, _) => Reposition();
        KeyDown += (_, e) => { if (e.Key == Key.Escape) HideAnimated(); };
    }

    /// <summary>Lần cuối bảng tự ẩn vì mất focus (để bấm icon khay khi bảng đang mở thì đóng, không mở lại).</summary>
    public DateTime LastDeactivateHide { get; private set; }

    public bool IsShown => IsVisible && !_hiding;

    /// <param name="activate">true khi mở từ icon khay (lấy focus, click ra ngoài thì ẩn); false khi tự hiện lúc mở nắp.</param>
    /// <param name="autoHideSeconds">0 = không tự ẩn.</param>
    public void ShowAt(PopupPlacement placement, bool activate, int autoHideSeconds)
    {
        _placement = placement;
        _hiding = false;
        _hideOnDeactivate = activate;

        bool wasVisible = IsVisible;
        if (!wasVisible)
        {
            Card.Opacity = 0;
            Show();
        }
        Reposition();
        if (activate) Activate();

        if (!wasVisible || Card.Opacity < 1)
        {
            var spring = new BackEase { EasingMode = EasingMode.EaseOut, Amplitude = 0.3 };
            var smooth = new CubicEase { EasingMode = EasingMode.EaseOut };
            PopShift.BeginAnimation(TranslateTransform.YProperty, Anim(60, 0, 520, spring));
            PopScale.BeginAnimation(ScaleTransform.ScaleXProperty, Anim(0.94, 1, 520, spring));
            PopScale.BeginAnimation(ScaleTransform.ScaleYProperty, Anim(0.94, 1, 520, spring));
            Card.BeginAnimation(OpacityProperty, Anim(0, 1, 220, smooth));
            Card.PlayIntro();
        }

        _autoHide.Stop();
        _autoHide.Interval = TimeSpan.FromSeconds(Math.Max(0, autoHideSeconds));
        if (autoHideSeconds > 0 && !activate) _autoHide.Start();
    }

    public void HideAnimated()
    {
        if (!IsVisible || _hiding) return;
        _hiding = true;
        _autoHide.Stop();

        var ease = new CubicEase { EasingMode = EasingMode.EaseIn };
        var fade = Anim(Card.Opacity, 0, 200, ease);
        fade.Completed += (_, _) =>
        {
            if (!_hiding) return; // đã được mở lại trong lúc đang ẩn
            Hide();
            _hiding = false;
            _vm.ShowSettings = false;
        };
        PopShift.BeginAnimation(TranslateTransform.YProperty, Anim(0, 30, 200, ease));
        Card.BeginAnimation(OpacityProperty, fade);
    }

    static DoubleAnimation Anim(double from, double to, int ms, IEasingFunction ease) =>
        new(from, to, new Duration(TimeSpan.FromMilliseconds(ms))) { EasingFunction = ease };

    void Reposition()
    {
        var area = SystemParameters.WorkArea;
        double w = ActualWidth, h = ActualHeight;
        if (w <= 0 || h <= 0) return;

        // Thẻ có lề trong suốt 28px để chừa chỗ cho bóng; +8 để thẻ cách taskbar ~20px.
        Left = _placement == PopupPlacement.BottomRight ? area.Right - w + 8 : area.Left + (area.Width - w) / 2;
        Top = area.Bottom - h + 8;
    }

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        // Không hiện trong Alt+Tab.
        var hwnd = new WindowInteropHelper(this).Handle;
        SetWindowLong(hwnd, GwlExStyle, GetWindowLong(hwnd, GwlExStyle) | WsExToolWindow);
    }

    const int GwlExStyle = -20;
    const int WsExToolWindow = 0x80;

    [DllImport("user32.dll")]
    static extern int GetWindowLong(IntPtr hWnd, int index);

    [DllImport("user32.dll")]
    static extern int SetWindowLong(IntPtr hWnd, int index, int newLong);
}
