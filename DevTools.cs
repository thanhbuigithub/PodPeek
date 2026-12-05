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
/// Developer tools (the app exits when done):
///   PodPeek.exe --render [folder]          export PNG screenshots of the card, in English (en\) and Vietnamese (vi\)
///   PodPeek.exe --scan [seconds] [file]    log every BLE advertisement from Apple headsets nearby
///   PodPeek.exe --audio [file]             list Bluetooth audio endpoints and whether they can be controlled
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
            }
        }
        catch (Exception ex)
        {
            Log.Write($"DevTools {args[0]} failed: {ex}");
            Directory.CreateDirectory(Log.Folder);
            File.WriteAllText(System.IO.Path.Combine(Log.Folder, "devtools-error.txt"), ex.ToString());
        }
    }

    // ───────────── --render ─────────────

    static async Task RenderAsync(string folder)
    {
        BatteryRing.AnimationsEnabled = false;
        SwitchToggle.AnimationsEnabled = false;

        var now = DateTimeOffset.Now;
        var pro2 = PodModel.FromId(0x2014);
        var max = PodModel.FromId(0x200A);

        var scenes = new (string File, bool Dark, string? Name, LinkState Link, PodStatus? Pods, bool Settings)[]
        {
            ("1-dark-connected", true, "AirPods Pro", LinkState.Connected,
                new PodStatus { Model = pro2, Left = 80, Right = 70, Case = 50, Time = now }, false),
            ("2-dark-case-open", true, "AirPods Pro", LinkState.Disconnected,
                new PodStatus { Model = pro2, Left = 100, Right = 90, Case = 40, LeftCharging = true, RightCharging = true, CaseCharging = true, Time = now }, false),
            ("3-dark-not-paired", true, null, LinkState.NotPaired,
                new PodStatus { Model = pro2, Left = 90, Right = 90, Case = 60, Time = now }, false),
            ("4-light-low-battery", false, "AirPods Pro", LinkState.Connected,
                new PodStatus { Model = pro2, Left = 20, Right = 10, Case = 70, Time = now }, false),
            ("5-dark-options", true, "AirPods Pro", LinkState.Connected, null, true),
            ("6-dark-headphones", true, "AirPods Max", LinkState.Connecting,
                new PodStatus { Model = max, Single = 60, Time = now }, false),
        };

        foreach (var (language, sub, speaker) in new[]
                 {
                     (AppLanguage.English, "en", "Living Room Speaker"),
                     (AppLanguage.Vietnamese, "vi", "Loa phòng khách"),
                 })
        {
            Loc.Apply(language);
            string dir = System.IO.Path.Combine(folder, sub);
            Directory.CreateDirectory(dir);

            var images = new List<BitmapSource>();
            foreach (var scene in scenes)
            {
                ThemeManager.Apply(scene.Dark);
                var vm = new PodViewModel(new AppSettings { AutoSwitchOutput = true, PopupOnLidOpen = true, Language = language },
                                          persist: false)
                {
                    DeviceName = scene.Name,
                    Link = scene.Link,
                    Pods = scene.Pods,
                };
                vm.SetPairedDevices(new[] { "AirPods Pro", speaker }, "AirPods Pro");
                vm.ShowSettings = scene.Settings;

                var image = await RenderCardAsync(vm, scene.Dark);
                SavePng(image, System.IO.Path.Combine(dir, scene.File + ".png"));
                images.Add(image);
            }

            SavePng(ContactSheet(images, columns: 3), System.IO.Path.Combine(dir, "overview.png"));
        }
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

        // Fake desktop wallpaper behind the card so the shadow is visible.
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
            string line = $"{s.Time:HH:mm:ss.fff}  {s.Rssi,4} dBm  {s.Model.Name,-24} 0x{s.Model.Id:X4}  L={Pct(s.Left),-4} R={Pct(s.Right),-4} case={Pct(s.Case),-4}"
                        + $"  charging={Flags(s.LeftCharging, s.RightCharging, s.CaseCharging),-3}  in-ear={Flags(s.LeftInEar, s.RightInEar, false),-2}"
                        + $"  in-case={(s.AnyInCase ? "yes" : "no ")}  lid-bit={(s.LidOpen ? "open  " : "closed")}"
                        + $"  => case-open={(s.CaseLidOpen ? "YES" : "no ")}  raw={s.RawHex}";
            lock (lines) lines.Add(line);
        };

        scanner.EnsureRunning();
        await Task.Delay(TimeSpan.FromSeconds(seconds));
        var status = scanner.Status;
        scanner.Stop();

        var output = new List<string>
        {
            $"Scanned {seconds} s · watcher: {status} · {total} BLE packets · {apple} from Apple · {lines.Count} from headsets",
            "",
        };
        lock (lines) output.AddRange(lines);
        File.WriteAllLines(file, output);
    }

    static string Pct(int? v) => v is int x ? $"{x}%" : "—";

    static string Flags(bool l, bool r, bool c) => (l ? "L" : "") + (r ? "R" : "") + (c ? "C" : "");

    // ───────────── --audio ─────────────

    /// <summary>Read-only: lists endpoints and tries to get control of them. Never sends connect / disconnect.</summary>
    static async Task ListAudioAsync(string file)
    {
        var output = new List<string>();

        // Call from two threads, like the real app does (UI thread, and Task.Run when Connect is clicked).
        var uiTrace = new List<string>();
        var fromUi = BluetoothAudio.ListBluetoothEndpoints(uiTrace);
        output.Add("== Called from the UI thread ==");
        output.AddRange(Describe(fromUi));
        output.AddRange(uiTrace);

        var bgTrace = new List<string>();
        var fromBackground = await Task.Run(() => BluetoothAudio.ListBluetoothEndpoints(bgTrace));
        output.Add("");
        output.Add("== Called from a background thread (like clicking Connect) ==");
        output.AddRange(Describe(fromBackground));
        output.AddRange(bgTrace);

        File.WriteAllLines(file, output);
    }

    static IEnumerable<string> Describe(List<AudioEndpointInfo> endpoints) =>
        endpoints.Count == 0
            ? new[] { "No Bluetooth audio endpoints found." }
            : endpoints.Select(e =>
                $"{(e.IsOutput ? "Output" : "Input ")}  {(e.IsActive ? "active  " : "inactive")}  {(e.IsStereo ? "A2DP" : "HFP ")}"
                + $"  {(e.CanConnect ? "controllable" : "NOT controllable")}  {e.Name}");
}
