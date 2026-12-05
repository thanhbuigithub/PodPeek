using System.Runtime.InteropServices;
using System.Windows.Input;
using System.Windows.Interop;
using PodPeek.Core;

namespace PodPeek.Shell;

/// <summary>System-wide hotkey, e.g. "Ctrl+Alt+A".</summary>
public sealed class GlobalHotKey : IDisposable
{
    const int WmHotkey = 0x0312;
    const int HotkeyId = 0x0B0D;
    const uint ModAlt = 0x1, ModControl = 0x2, ModShift = 0x4, ModWin = 0x8, ModNoRepeat = 0x4000;

    readonly HwndSource _source;
    readonly bool _registered;

    public event Action? Pressed;

    public GlobalHotKey(string spec)
    {
        // Window only used to receive messages (HWND_MESSAGE); never shown.
        _source = new HwndSource(new HwndSourceParameters("PodPeekHotkey") { ParentWindow = new IntPtr(-3) });
        _source.AddHook(WndProc);

        if (string.IsNullOrWhiteSpace(spec)) return;
        if (!TryParse(spec, out uint modifiers, out uint vk))
        {
            Log.Write($"Invalid hotkey: {spec}");
            return;
        }
        _registered = RegisterHotKey(_source.Handle, HotkeyId, modifiers | ModNoRepeat, vk);
        Log.Write(_registered ? $"Hotkey: {spec}" : $"Hotkey {spec} is already used by another app");
    }

    static bool TryParse(string spec, out uint modifiers, out uint vk)
    {
        modifiers = 0;
        vk = 0;
        foreach (var part in spec.Split('+', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries))
        {
            switch (part.ToLowerInvariant())
            {
                case "ctrl" or "control": modifiers |= ModControl; break;
                case "alt": modifiers |= ModAlt; break;
                case "shift": modifiers |= ModShift; break;
                case "win" or "windows": modifiers |= ModWin; break;
                default:
                    if (!Enum.TryParse<Key>(part, ignoreCase: true, out var key)) return false;
                    vk = (uint)KeyInterop.VirtualKeyFromKey(key);
                    break;
            }
        }
        return vk != 0;
    }

    IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == WmHotkey && wParam.ToInt32() == HotkeyId)
        {
            Pressed?.Invoke();
            handled = true;
        }
        return IntPtr.Zero;
    }

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool RegisterHotKey(IntPtr hWnd, int id, uint fsModifiers, uint vk);

    [DllImport("user32.dll", SetLastError = true)]
    static extern bool UnregisterHotKey(IntPtr hWnd, int id);

    public void Dispose()
    {
        if (_registered) UnregisterHotKey(_source.Handle, HotkeyId);
        _source.RemoveHook(WndProc);
        _source.Dispose();
    }
}
