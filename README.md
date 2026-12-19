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
It is written in Rust: one exe of about 1 MB, with nothing else to install.

## Features

- **Pops up when you open the case** near your PC, with the card sliding up from the bottom of the screen.
  Only for the AirPods paired with this PC: other people's AirPods are ignored.
- **Battery** for the left bud, right bud and case, with live charging indicators. AirPods stop reporting the
  case while you wear them, so the card keeps the last known value and shows it dimmed.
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
   It installs for the current user only and needs no admin rights. Updating from an older version keeps your
   settings.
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
| `DeviceName` | Name of the headset in Windows. `null` picks the first paired Apple or Beats headset. Also selectable under **`•••` → Paired headsets**. |
| `RssiThreshold` | Signal strength in dBm, default `-60`. How close the case has to be to open the card. If yours doesn't trigger it, lower it to `-70`. |
| `PopupOnLidOpen` | Show the card when the case opens. |
| `AutoConnectOnLidOpen` | Connect as soon as the case opens. |
| `AutoSwitchOutput` | Make the headset the default audio output once connected. |
| `PauseOnEarRemoval` | Pause media when an earbud is removed (beta). |
| `Placement` | `BottomCenter` (like iPhone) or `BottomRight`. |
| `Theme` | `System`, `Light` or `Dark`. |
| `Language` | `System`, `English` or `Vietnamese`. |
| `AutoHideSeconds` | How long a card that opened by itself stays up (hovering keeps it open). `0` keeps it until you close it. |
| `Hotkey` | Global shortcut, e.g. `Ctrl+Alt+A` or `Win+Shift+P`. Use `""` to disable. |

The same folder has the log (`log.txt`) and the last known battery values (`battery.json`). When the case of a
headset that isn't yours is opened nearby, the log says why no card came up.

## Limitations

These come from Windows and Bluetooth:

- Noise control (ANC / Transparency) can't be shown or changed. AirPods only talk about it over Apple's private
  protocol on a Bluetooth L2CAP channel, and Windows lets only kernel drivers open one.
- AirPods don't say whose they are, only which model. While yours aren't connected, someone opening a case of *the
  same model* right next to your PC can still bring up the card, and the battery shown can be theirs until yours
  are heard. Other models are always ignored.
- No automatic switching between your iPhone and PC (that requires iCloud).
- Battery is reported in 10% steps; that's all AirPods broadcast.
- Call audio sounds poor when the AirPods microphone is in use. That's the Bluetooth hands-free profile on
  Windows; pick your laptop's microphone in your meeting app for better sound.

And one from PodPeek: the card draws itself, so screen readers can't read it and the Tab key doesn't move through it.

## Help wanted

PodPeek has been tested with one set of AirPods so far. Battery, in-ear detection and connection state are
confirmed. What still needs more devices:

- **Popup on case open.** The "earbuds in case, lid open" bits come from community research and haven't been
  checked against every case. If the card doesn't appear, put the AirPods in the case, close the lid, run
  `PodPeek.exe --scan 20 scan.txt`, open the lid, and attach a few `raw=...` lines to an [issue](../../issues).
- **Model names.** Newer models (e.g. code `0x2036`) show up as plain "AirPods". If you know which code belongs
  to which model, a pull request to `src/pods/model.rs` is welcome.

## Building from source

Requires [Rust](https://rustup.rs) 1.85 or newer with the MSVC toolchain (Visual Studio Build Tools with the
Windows SDK).

```powershell
cargo run --release
cargo test
```

To build the installer and the portable zip you also need [Inno Setup 6](https://jrsoftware.org/isinfo.php).
The version comes from `Cargo.toml`:

```powershell
.\build-installer.ps1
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

To try a build next to an installed PodPeek, give it its own folder for settings and log. It also needs another
`Hotkey` in that folder's `settings.json`:

```powershell
$env:PODPEEK_HOME = "$PWD\preview\home"; cargo run --release
```

To change the app icon, prepare a PNG with a transparent background and run (needs Python with Pillow):

```powershell
python tools\make_icon.py preview new-icon.png preview.png       # compare both styles at 16 to 256 px
python tools\make_icon.py build new-icon.png freeform Assets     # write Assets\PodPeek.ico and PodPeek.png
```

### Project layout

| To change | Look in |
|---|---|
| Colors | `src/ui/theme.rs` |
| UI text (English / Vietnamese) | `src/strings.rs` |
| AirPods, case and headphone artwork (vector) | `src/ui/art.rs` |
| Card layout, font sizes, buttons, switches | `src/ui/card.rs` |
| Window, animations, shadow, auto-hide | `src/ui/popup.rs` |
| Tray icon | `src/ui/tray.rs` |
| When the card appears, button handling | `src/app.rs` |
| Decoding AirPods Bluetooth advertisements | `src/pods/advert.rs` |
| Which broadcasts are yours, which battery values are kept | `src/pods/tracker.rs` |
| Known AirPods / Beats models | `src/pods/model.rs` |
| Connect / disconnect / default output | `src/win/audio.rs` |
| Paired devices, Bluetooth scan, media control, hotkey | `src/win/` |

### Adding a language

Add a `Strings` value to `src/strings.rs` (the compiler tells you when a text is missing) and the language to
`Language` in `src/settings.rs`. The compiler then points to `strings` in `src/app.rs`. Last, add the language to
`language_row` in `src/ui/card.rs`.

## Uninstall

**Settings → Apps → Installed apps → PodPeek → Uninstall.** Your settings and log in `%APPDATA%\PodPeek`
are kept; delete that folder if you want them gone.

## License

[MIT](LICENSE).

PodPeek is an independent project and is not affiliated with, endorsed by or sponsored by Apple Inc.
AirPods and Beats are trademarks of Apple Inc.
