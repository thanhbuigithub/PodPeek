<p align="center"><img src="Assets/PodPeek.png" width="112" alt="PodPeek icon"></p>

<h1 align="center">PodPeek</h1>

<p align="center">
  The iPhone AirPods experience, on Windows.<br>
  <a href="../../releases/latest"><b>Download for Windows</b></a> ·
  Windows 10 / 11 · x64 · English &amp; Tiếng Việt
</p>

<p align="center"><img src="docs/overview.png" alt="PodPeek screenshots" width="840"></p>

PodPeek is a small tray app that gives your AirPods the polished card you know from iPhone:
battery for each earbud and the case, one-click connect, a popup when you open the case near your PC,
and automatic audio switching. It reads the Bluetooth LE advertisements AirPods already broadcast and talks
to the standard Windows Bluetooth audio driver, so no extra drivers or Apple software are needed.

## Features

- **Pops up when you open the case** near your PC, with the card sliding up from the bottom of the screen.
- **Battery** for the left bud, right bud and case, with live charging indicators.
- **One-click connect / disconnect**, or press **`Ctrl+Alt+A`** from anywhere.
- **Switches Windows audio** to your AirPods as soon as they connect.
- **Pauses media** when you take an earbud out and resumes when you put it back (beta, off by default).
- **Tray icon** with a green dot when connected; hover it to see battery levels.
- **Light and dark mode** that follow Windows, using the iOS color palette.
- **English and Vietnamese**, switchable in Options. The first run follows your Windows language.
- Starts with Windows (optional).

| Dark | Light | Options |
|---|---|---|
| <img src="docs/dark.png" width="260"> | <img src="docs/light.png" width="260"> | <img src="docs/settings.png" width="260"> |

## Install

1. Download `PodPeek-Setup-x.y.z.exe` from [Releases](../../releases/latest) and run it.
   The installer bundles .NET, installs for the current user only and needs no admin rights.
2. Pair your AirPods with Windows once: **Settings → Bluetooth & devices → Add device**, then hold the button
   on the back of the case until the light flashes white.
3. From then on, just open the case near your PC or click the PodPeek icon in the tray.

Prefer not to install? Download the `portable.zip`, extract it and run `PodPeek.exe`.

The binaries are not code-signed yet, so Windows SmartScreen may warn you: click **More info → Run anyway**.

**Requirements:** Windows 10 version 2004 or later, or Windows 11; x64; Bluetooth 4.0 or newer.

<details>
<summary>Vietnamese UI</summary>
<br>

| Card | Options |
|---|---|
| <img src="docs/dark-vi.png" width="260"> | <img src="docs/settings-vi.png" width="260"> |

</details>

## Devices

PodPeek should work with any headset that shows the battery popup on an iPhone: AirPods (all generations),
AirPods Pro, AirPods Max and most Beats models (Powerbeats Pro, Beats Fit Pro, Studio Buds, Solo3, Studio3
and others). Models it doesn't recognize yet still work and are shown as "AirPods".

## Settings

Most options are in the card: click **`•••`**. Advanced options live in `%APPDATA%\PodPeek\settings.json`
(**`•••` → Open settings folder**). Quit and reopen PodPeek after editing the file.

| Key | Meaning |
|---|---|
| `DeviceName` | Name of the headset in Windows. `null` picks the first paired device named "AirPods" or "Beats". Also selectable under **`•••` → Paired headsets**. |
| `RssiThreshold` | Signal strength in dBm, default `-60`. If someone else's AirPods trigger the popup, raise it to `-50`. If yours don't, lower it to `-70`. |
| `PopupOnLidOpen` | Show the card when the case opens. |
| `AutoConnectOnLidOpen` | Connect as soon as the case opens. |
| `AutoSwitchOutput` | Make the headset the default audio output once connected. |
| `PauseOnEarRemoval` | Pause media when an earbud is removed (beta). |
| `Placement` | `BottomCenter` (like iPhone) or `BottomRight`. |
| `Theme` | `System`, `Light` or `Dark`. |
| `Language` | `System`, `English` or `Vietnamese`. |
| `AutoHideSeconds` | How long a card that opened by itself stays up (hovering keeps it open). |
| `Hotkey` | Global shortcut, e.g. `Ctrl+Alt+A` or `Win+Shift+P`. Use `""` to disable. |

The log is at `%APPDATA%\PodPeek\log.txt`.

## Limitations

These come from Windows, not PodPeek:

- Noise control (ANC / Transparency) can't be changed: it needs Apple's private Bluetooth channel, which
  Windows doesn't expose to regular apps.
- No automatic switching between your iPhone and PC (that requires iCloud).
- Battery is reported in 10% steps; that's all AirPods broadcast.
- Call audio sounds poor when the AirPods microphone is in use. That's the Bluetooth hands-free profile on
  Windows; pick your laptop's microphone in your meeting app for better sound.

## Help wanted

PodPeek has been tested with one set of AirPods so far. Battery, in-ear detection and connection state are
confirmed. What still needs more devices:

- **Popup on case open.** The "earbuds in case, lid open" bits come from community research and haven't been
  checked against every case. If the card doesn't appear, put the AirPods in the case, close the lid, run
  `PodPeek.exe --scan 20 scan.txt`, open the lid, and attach a few `raw=...` lines to an [issue](../../issues).
- **Model names.** Newer models (e.g. code `0x2036`) show up as plain "AirPods". If you know which code belongs
  to which model, a pull request to `Core/PodModels.cs` is welcome.

## Building from source

Requires the [.NET 8 SDK](https://dotnet.microsoft.com/download/dotnet/8.0).

```powershell
dotnet run -c Release
```

To build the installer and the portable zip you also need [Inno Setup 6](https://jrsoftware.org/isinfo.php):

```powershell
.\build-installer.ps1 -Version 0.2.0
```

Output goes to `dist\`.

### Developer tools

The app doubles as a small toolbox (each command exits when done):

```powershell
PodPeek.exe --render preview     # PNG screenshots of every card state, in English and Vietnamese
PodPeek.exe --scan 20 scan.txt   # log AirPods advertisements nearby for 20 seconds
PodPeek.exe --audio audio.txt    # list Bluetooth audio endpoints (read-only)
```

Use `--render` while working on the UI instead of opening your AirPods case every time.

To change the app icon, prepare a PNG with a transparent background and run (needs Python with Pillow):

```powershell
python tools\make_icon.py preview new-icon.png preview.png       # compare both styles at 16 to 256 px
python tools\make_icon.py build new-icon.png freeform Assets     # write Assets\PodPeek.ico and PodPeek.png
```

### Project layout

| To change | Look in |
|---|---|
| Colors | `Themes/Dark.xaml`, `Themes/Light.xaml` |
| UI text (English / Vietnamese) | `Lang/en.xaml`, `Lang/vi.xaml` |
| AirPods, case and headphone artwork (vector) | `Art/PodArt.xaml` |
| Card layout, font sizes, spacing | `UI/CardView.xaml` |
| Buttons, iOS-style switches and segmented control | `Themes/Controls.xaml` |
| Slide-in / hide animation | `UI/PodPopup.xaml.cs` (`ShowAt`, `HideAnimated`) |
| Earbud and battery ring animations | `UI/CardView.xaml.cs` (`PlayIntro`), `UI/BatteryRing.xaml.cs` |
| When the card appears, button handling | `App.xaml.cs` |
| Decoding AirPods Bluetooth advertisements | `Core/ProximityMessage.cs`, `Core/AirPodsScanner.cs` |
| Connect / disconnect / default output | `Core/BluetoothAudio.cs` |
| Known AirPods / Beats models | `Core/PodModels.cs` |

### Adding a language

Copy `Lang/en.xaml` to a new file, translate the values (keep the keys), then add the language to
`AppLanguage` in `Core/AppSettings.cs`, to `Loc.Apply` in `Shell/Loc.cs` and to the segmented control in
`UI/CardView.xaml`.

## Uninstall

**Settings → Apps → Installed apps → PodPeek → Uninstall.** Your settings and log in `%APPDATA%\PodPeek`
are kept; delete that folder if you want them gone.

## License

[MIT](LICENSE).

PodPeek is an independent project and is not affiliated with, endorsed by or sponsored by Apple Inc.
AirPods and Beats are trademarks of Apple Inc.
