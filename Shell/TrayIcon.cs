using System.Runtime.InteropServices;
using Drawing = System.Drawing;
using Drawing2D = System.Drawing.Drawing2D;
using Forms = System.Windows.Forms;

namespace PodPeek.Shell;

/// <summary>System tray icon (right end of the taskbar). Left or right click opens the card.</summary>
public sealed class TrayIcon : IDisposable
{
    readonly Forms.NotifyIcon _icon = new();
    IntPtr _hIcon;

    public event Action? Clicked;

    public TrayIcon()
    {
        _icon.MouseUp += (_, e) =>
        {
            if (e.Button is Forms.MouseButtons.Left or Forms.MouseButtons.Right) Clicked?.Invoke();
        };
        Update(connected: false, ThemeManager.TaskbarIsDark, "PodPeek");
        _icon.Visible = true;
    }

    public void Update(bool connected, bool darkTaskbar, string tooltip)
    {
        int size = Math.Max(16, Forms.SystemInformation.SmallIconSize.Width);
        using var bitmap = Draw(connected, darkTaskbar, size);
        var old = _hIcon;
        _hIcon = bitmap.GetHicon();
        _icon.Icon = Drawing.Icon.FromHandle(_hIcon);
        if (old != IntPtr.Zero) DestroyIcon(old);
        _icon.Text = tooltip.Length > 63 ? tooltip[..63] : tooltip;
    }

    /// <summary>Draws a small earbud. Connected: solid with a green dot. Disconnected: dimmed.</summary>
    static Drawing.Bitmap Draw(bool connected, bool darkTaskbar, int size)
    {
        var bitmap = new Drawing.Bitmap(size, size, Drawing.Imaging.PixelFormat.Format32bppArgb);
        using var g = Drawing.Graphics.FromImage(bitmap);
        g.SmoothingMode = Drawing2D.SmoothingMode.AntiAlias;

        var baseColor = darkTaskbar ? Drawing.Color.White : Drawing.Color.FromArgb(28, 28, 30);
        var color = connected ? baseColor : Drawing.Color.FromArgb(150, baseColor);
        using var brush = new Drawing.SolidBrush(color);

        float s = size;
        g.FillEllipse(brush, s * 0.16f, s * 0.04f, s * 0.58f, s * 0.52f);           // head
        using (var stem = RoundedRect(s * 0.50f, s * 0.32f, s * 0.22f, s * 0.64f, s * 0.11f))
            g.FillPath(brush, stem);                                                // stem

        if (connected)
        {
            using var green = new Drawing.SolidBrush(Drawing.Color.FromArgb(48, 209, 88));
            g.FillEllipse(green, s * 0.02f, s * 0.62f, s * 0.34f, s * 0.34f);
        }
        return bitmap;
    }

    static Drawing2D.GraphicsPath RoundedRect(float x, float y, float w, float h, float r)
    {
        var path = new Drawing2D.GraphicsPath();
        float d = r * 2;
        path.AddArc(x, y, d, d, 180, 90);
        path.AddArc(x + w - d, y, d, d, 270, 90);
        path.AddArc(x + w - d, y + h - d, d, d, 0, 90);
        path.AddArc(x, y + h - d, d, d, 90, 90);
        path.CloseFigure();
        return path;
    }

    [DllImport("user32.dll")]
    static extern bool DestroyIcon(IntPtr handle);

    public void Dispose()
    {
        _icon.Visible = false;
        _icon.Dispose();
        if (_hIcon != IntPtr.Zero) DestroyIcon(_hIcon);
    }
}
