using System.IO;
using System.Windows;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using PodPeek.Core;
using PodPeek.Shell;
using PodPeek.UI;

namespace PodPeek;

/// <summary>
/// Công cụ cho lập trình viên (chạy xong tự thoát):
///   PodPeek.exe --render [thư mục]          xuất ảnh PNG các trạng thái của bảng
///   PodPeek.exe --scan [giây] [file.txt]    ghi lại mọi gói BLE của tai nghe Apple quanh máy
///   PodPeek.exe --audio [file.txt]          liệt kê thiết bị âm thanh Bluetooth và xem có kết nối được không
///   PodPeek.exe --icon [file.ico]           vẽ icon của app (dùng chung hình tai nghe trong Art/PodArt.xaml)
/// </summary>
public static class DevTools
{
    public static async Task RunAsync(string[] args)
    {
        try
        {
            switch (args[0])
            {
                case "--render":
                    await RenderAsync(args.Length > 1 ? args[1] : "preview");
                    break;
                case "--scan":
                    await ScanAsync(args.Length > 1 ? int.Parse(args[1]) : 20, args.Length > 2 ? args[2] : "scan.txt");
                    break;
                case "--audio":
                    await ListAudioAsync(args.Length > 1 ? args[1] : "audio.txt");
                    break;
                case "--icon":
                    WriteAppIcon(args.Length > 1 ? args[1] : "PodPeek.ico");
                    break;
            }
        }
        catch (Exception ex)
        {
            Log.Write($"DevTools {args[0]} lỗi: {ex}");
            Directory.CreateDirectory(Log.Folder);
            File.WriteAllText(System.IO.Path.Combine(Log.Folder, "devtools-error.txt"), ex.ToString());
        }
    }

    // ───────────── --icon ─────────────

    /// <summary>Icon kiểu app iOS: nền bo góc xanh dương → chàm, hai tai AirPods trắng. Ghi file .ico nhiều cỡ (PNG bên trong).</summary>
    static void WriteAppIcon(string path)
    {
        var earbud = (ImageSource)Application.Current.FindResource("Art.Earbud");
        int[] sizes = { 16, 20, 24, 32, 40, 48, 64, 128, 256 };
        var frames = new List<(int Size, byte[] Png)>();

        foreach (int s in sizes)
        {
            var visual = new DrawingVisual();
            using (var dc = visual.RenderOpen())
            {
                double radius = s * 0.225;
                var background = new LinearGradientBrush(Color.FromRgb(0x0A, 0x84, 0xFF), Color.FromRgb(0x5E, 0x5C, 0xE6),
                    new Point(0, 0), new Point(1, 1));
                dc.DrawRoundedRectangle(background, null, new Rect(0, 0, s, s), radius, radius);

                double budH = s * 0.64, budW = budH * 0.5; // hình tai nghe có tỉ lệ 60 x 120
                DrawBud(dc, earbud, s * 0.30, s * 0.52, budW, budH, mirror: true, angle: 10);
                DrawBud(dc, earbud, s * 0.70, s * 0.52, budW, budH, mirror: false, angle: -10);
            }

            var bitmap = new RenderTargetBitmap(s, s, 96, 96, PixelFormats.Pbgra32);
            bitmap.Render(visual);
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(bitmap));
            using var ms = new MemoryStream();
            encoder.Save(ms);
            frames.Add((s, ms.ToArray()));
            if (s == 256) File.WriteAllBytes(System.IO.Path.ChangeExtension(path, ".png"), ms.ToArray());
        }

        // Định dạng ICO: header 6 byte, mỗi ảnh một mục 16 byte, rồi tới dữ liệu PNG.
        using var file = File.Create(path);
        using var w = new BinaryWriter(file);
        w.Write((ushort)0);
        w.Write((ushort)1);
        w.Write((ushort)frames.Count);
        int offset = 6 + 16 * frames.Count;
        foreach (var (size, png) in frames)
        {
            w.Write((byte)(size >= 256 ? 0 : size));
            w.Write((byte)(size >= 256 ? 0 : size));
            w.Write((byte)0);
            w.Write((byte)0);
            w.Write((ushort)1);
            w.Write((ushort)32);
            w.Write(png.Length);
            w.Write(offset);
            offset += png.Length;
        }
        foreach (var (_, png) in frames) w.Write(png);
    }

    static void DrawBud(DrawingContext dc, ImageSource art, double cx, double cy, double w, double h, bool mirror, double angle)
    {
        dc.PushTransform(new TranslateTransform(cx, cy));
        dc.PushTransform(new RotateTransform(angle));
        dc.PushTransform(new ScaleTransform(mirror ? -1 : 1, 1));
        dc.DrawImage(art, new Rect(-w / 2, -h / 2, w, h));
        dc.Pop();
        dc.Pop();
        dc.Pop();
    }

    // ───────────── --render ─────────────

    static async Task RenderAsync(string folder)
    {
        Directory.CreateDirectory(folder);
        BatteryRing.AnimationsEnabled = false;
        SwitchToggle.AnimationsEnabled = false;

        var now = DateTimeOffset.Now;
        var pro2 = PodModel.FromId(0x2014);
        var max = PodModel.FromId(0x200A);

        var scenes = new (string File, bool Dark, string? Name, LinkState Link, PodStatus? Pods, bool Settings)[]
        {
            ("1-toi-da-ket-noi", true, "AirPods Pro", LinkState.Connected,
                new PodStatus { Model = pro2, Left = 80, Right = 70, Case = 50, Time = now }, false),
            ("2-toi-mo-nap", true, "AirPods Pro", LinkState.Disconnected,
                new PodStatus { Model = pro2, Left = 100, Right = 90, Case = 40, LeftCharging = true, RightCharging = true, CaseCharging = true, Time = now }, false),
            ("3-toi-chua-ghep", true, null, LinkState.NotPaired,
                new PodStatus { Model = pro2, Left = 90, Right = 90, Case = 60, Time = now }, false),
            ("4-sang-pin-yeu", false, "AirPods Pro", LinkState.Connected,
                new PodStatus { Model = pro2, Left = 20, Right = 10, Case = 70, Time = now }, false),
            ("5-toi-tuy-chon", true, "AirPods Pro", LinkState.Connected, null, true),
            ("6-toi-tai-chup", true, "AirPods Max", LinkState.Connecting,
                new PodStatus { Model = max, Single = 60, Time = now }, false),
        };

        var images = new List<BitmapSource>();
        foreach (var scene in scenes)
        {
            ThemeManager.Apply(scene.Dark);
            var vm = new PodViewModel(new AppSettings { AutoSwitchOutput = true, PopupOnLidOpen = true }, persist: false)
            {
                DeviceName = scene.Name,
                Link = scene.Link,
                Pods = scene.Pods,
            };
            vm.SetPairedDevices(new[] { "AirPods Pro", "Loa phòng khách" }, "AirPods Pro");
            vm.ShowSettings = scene.Settings;

            var image = await RenderCardAsync(vm, scene.Dark);
            SavePng(image, System.IO.Path.Combine(folder, scene.File + ".png"));
            images.Add(image);
        }

        SavePng(ContactSheet(images, columns: 3), System.IO.Path.Combine(folder, "tong-hop.png"));
    }

    static async Task<BitmapSource> RenderCardAsync(PodViewModel vm, bool dark)
    {
        var card = new CardView { DataContext = vm };
        card.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        card.Arrange(new Rect(card.DesiredSize));
        await Dispatcher.Yield(DispatcherPriority.ApplicationIdle);
        card.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        card.Arrange(new Rect(card.DesiredSize));
        card.UpdateLayout();

        int w = (int)Math.Ceiling(card.ActualWidth), h = (int)Math.Ceiling(card.ActualHeight);
        const double scale = 2;
        var bitmap = new RenderTargetBitmap((int)(w * scale), (int)(h * scale), 96 * scale, 96 * scale, PixelFormats.Pbgra32);

        // Nền giả làm hình nền desktop để thấy rõ bóng đổ.
        var backdrop = new DrawingVisual();
        using (var dc = backdrop.RenderOpen())
        {
            var brush = dark
                ? new LinearGradientBrush(Color.FromRgb(0x30, 0x36, 0x55), Color.FromRgb(0x10, 0x12, 0x1C), 60)
                : new LinearGradientBrush(Color.FromRgb(0xC8, 0xD8, 0xF0), Color.FromRgb(0xF2, 0xE4, 0xEE), 60);
            dc.DrawRectangle(brush, null, new Rect(0, 0, w, h));
        }
        bitmap.Render(backdrop);
        bitmap.Render(card);
        bitmap.Freeze();
        return bitmap;
    }

    static BitmapSource ContactSheet(IReadOnlyList<BitmapSource> images, int columns)
    {
        double cellW = images.Max(i => i.Width), cellH = images.Max(i => i.Height);
        int rows = (images.Count + columns - 1) / columns;
        var visual = new DrawingVisual();
        using (var dc = visual.RenderOpen())
        {
            dc.DrawRectangle(new SolidColorBrush(Color.FromRgb(0x0B, 0x0B, 0x10)), null, new Rect(0, 0, cellW * columns, cellH * rows));
            for (int i = 0; i < images.Count; i++)
            {
                var img = images[i];
                double x = (i % columns) * cellW, y = (i / columns) * cellH + (cellH - img.Height);
                dc.DrawImage(img, new Rect(x, y, img.Width, img.Height));
            }
        }
        var sheet = new RenderTargetBitmap((int)(cellW * columns), (int)(cellH * rows), 96, 96, PixelFormats.Pbgra32);
        sheet.Render(visual);
        return sheet;
    }

    static void SavePng(BitmapSource image, string path)
    {
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(image));
        using var file = File.Create(path);
        encoder.Save(file);
    }

    // ───────────── --scan ─────────────

    static async Task ScanAsync(int seconds, string file)
    {
        var lines = new List<string>();
        int total = 0, apple = 0;

        using var scanner = new AirPodsScanner(() => -127, appleOnly: false);
        scanner.AnySeen += a =>
        {
            Interlocked.Increment(ref total);
            if (a.Advertisement.ManufacturerData.Any(m => m.CompanyId == ProximityMessage.AppleCompanyId))
                Interlocked.Increment(ref apple);
        };
        scanner.RawSeen += s =>
        {
            string line = $"{s.Time:HH:mm:ss.fff}  {s.Rssi,4} dBm  {s.Model.Name,-22} 0x{s.Model.Id:X4}  T={Pct(s.Left),-4} P={Pct(s.Right),-4} Hộp={Pct(s.Case),-4}"
                        + $"  sạc={Flags(s.LeftCharging, s.RightCharging, s.CaseCharging),-3}  đeo={Flags(s.LeftInEar, s.RightInEar, false),-2}"
                        + $"  trong-hộp={(s.AnyInCase ? "có  " : "không")}  bit-nắp={(s.LidOpen ? "mở " : "đóng")}"
                        + $"  => mở-nắp={(s.CaseLidOpen ? "CÓ" : "không")}  raw={s.RawHex}";
            lock (lines) lines.Add(line);
        };

        scanner.EnsureRunning();
        await Task.Delay(TimeSpan.FromSeconds(seconds));
        var status = scanner.Status;
        scanner.Stop();

        var output = new List<string>
        {
            $"Quét {seconds} giây · trạng thái: {status} · {total} gói BLE · {apple} gói Apple · {lines.Count} gói tai nghe",
            "",
        };
        lock (lines) output.AddRange(lines);
        File.WriteAllLines(file, output);
    }

    static string Pct(int? v) => v is int x ? $"{x}%" : "—";

    static string Flags(bool l, bool r, bool c) => (l ? "T" : "") + (r ? "P" : "") + (c ? "H" : "");

    // ───────────── --audio ─────────────

    /// <summary>Chỉ đọc: liệt kê và thử lấy quyền điều khiển, KHÔNG gửi lệnh kết nối / ngắt.</summary>
    static async Task ListAudioAsync(string file)
    {
        var output = new List<string>();

        // Gọi từ hai luồng khác nhau, giống app thật (giao diện và Task.Run lúc bấm Kết nối).
        var uiTrace = new List<string>();
        var fromUi = BluetoothAudio.ListBluetoothEndpoints(uiTrace);
        output.Add("== Gọi từ luồng giao diện ==");
        output.AddRange(Describe(fromUi));
        output.AddRange(uiTrace);

        var bgTrace = new List<string>();
        var fromBackground = await Task.Run(() => BluetoothAudio.ListBluetoothEndpoints(bgTrace));
        output.Add("");
        output.Add("== Gọi từ luồng nền (giống lúc bấm Kết nối) ==");
        output.AddRange(Describe(fromBackground));
        output.AddRange(bgTrace);

        File.WriteAllLines(file, output);
    }

    static IEnumerable<string> Describe(List<AudioEndpointInfo> endpoints) =>
        endpoints.Count == 0
            ? new[] { "Không thấy thiết bị âm thanh Bluetooth nào." }
            : endpoints.Select(e =>
                $"{(e.IsOutput ? "Phát" : "Thu ")}  {(e.IsActive ? "đang bật" : "đang ngắt")}  {(e.IsStereo ? "A2DP" : "HFP ")}"
                + $"  {(e.CanConnect ? "điều khiển được" : "KHÔNG điều khiển được")}  {e.Name}");
}
