<p align="center"><img src="Assets/PodPeek.png" width="96" alt="PodPeek icon"></p>

<h1 align="center">PodPeek</h1>

<p align="center">AirPods trên Windows, gọn như trên iPhone.</p>

<p align="center"><img src="docs/overview.png" alt="PodPeek screenshots" width="820"></p>

> **English:** PodPeek is a small tray app for Windows 10/11 that shows an iPhone-style card for your AirPods:
> battery for each bud and the case, one-click connect / disconnect, a popup when you open the case near the PC,
> automatic switch of audio output, and a global hotkey. It reads Apple's BLE advertisements and talks to the
> Windows Bluetooth audio driver; no extra drivers needed. The UI is in Vietnamese for now.
> Download the installer from [Releases](../../releases/latest).

## Tính năng

- **Mở nắp hộp gần máy** → bảng trượt lên từ đáy màn hình, có hình AirPods, pin tai trái / tai phải / hộp và nút **Kết nối**.
- **Icon ở khay hệ thống**: bấm để mở bảng; có chấm xanh khi đang kết nối. Rê chuột vào icon để xem pin.
- **Phím tắt `Ctrl+Alt+A`**: kết nối / ngắt kết nối, không cần mở bảng.
- Kết nối xong **tự chuyển âm thanh** sang AirPods.
- Tháo tai ra thì **dừng nhạc**, đeo lại thì phát tiếp (thử nghiệm, mặc định tắt).
- Giao diện sáng / tối tự theo Windows, màu lấy theo bảng màu của iOS.
- Khởi động cùng Windows (bật / tắt trong bảng → `•••`).

| Tối | Sáng | Tuỳ chọn |
|---|---|---|
| <img src="docs/dark.png" width="260"> | <img src="docs/light.png" width="260"> | <img src="docs/settings.png" width="260"> |

## Cài đặt

1. Tải `PodPeek-Setup-x.y.z.exe` ở trang [Releases](../../releases/latest) rồi chạy.
   Bản cài đã chứa sẵn .NET, không cần cài thêm gì, không cần quyền quản trị.
2. Ghép AirPods với Windows một lần (Settings → Bluetooth & devices → Add device; giữ nút sau hộp tới khi đèn nháy trắng).
3. Từ đó về sau chỉ cần mở nắp hộp hoặc bấm icon PodPeek ở khay hệ thống.

Không muốn cài: tải bản `portable.zip`, giải nén, chạy `PodPeek.exe`.

Windows SmartScreen có thể cảnh báo vì file chưa được ký số: bấm **More info → Run anyway**.

Yêu cầu: Windows 10 (bản 2004 trở lên) hoặc Windows 11, x64, có Bluetooth 4.0+.

## Build từ mã nguồn

Cần [.NET 8 SDK](https://dotnet.microsoft.com/download/dotnet/8.0).

```powershell
dotnet run -c Release
```

Tạo bộ cài (cần thêm [Inno Setup 6](https://jrsoftware.org/isinfo.php)):

```powershell
.\build-installer.ps1 -Version 0.1.0
```

Kết quả nằm ở `dist\`: `PodPeek-Setup-0.1.0.exe` và `PodPeek-0.1.0-win-x64-portable.zip`.

## Muốn sửa gì thì mở file nào

| Muốn đổi | File |
|---|---|
| Màu sắc (nền thẻ, chữ, xanh, đỏ...) | `Themes/Dark.xaml`, `Themes/Light.xaml` |
| Hình AirPods, hộp sạc, tai chụp | `Art/PodArt.xaml` (vẽ bằng vector) |
| Bố cục bảng, cỡ chữ, khoảng cách | `UI/CardView.xaml` |
| Nút bấm, công tắc gạt kiểu iOS | `Themes/Controls.xaml` |
| Chữ hiển thị ("Đã kết nối", "Ghép đôi"...) | `UI/PodViewModel.cs` |
| Hiệu ứng trượt lên / ẩn đi | `UI/PodPopup.xaml.cs` (`ShowAt`, `HideAnimated`) |
| Hiệu ứng hai tai bung ra, vòng pin chạy | `UI/CardView.xaml.cs` (`PlayIntro`), `UI/BatteryRing.xaml.cs` |
| Khi nào bảng tự hiện, xử lý nút bấm | `App.xaml.cs` |
| Đọc tín hiệu Bluetooth của AirPods | `Core/ProximityMessage.cs`, `Core/AirPodsScanner.cs` |
| Kết nối / ngắt / đổi loa mặc định | `Core/BluetoothAudio.cs` |
| Tên các mẫu AirPods / Beats | `Core/PodModels.cs` |

## Cấu hình: `%APPDATA%\PodPeek\settings.json`

Mở nhanh: bảng → `•••` → **Mở thư mục cấu hình**. Sửa xong thì thoát app và mở lại.

| Mục | Ý nghĩa |
|---|---|
| `DeviceName` | Tên tai nghe trong Windows. `null` = tự tìm thiết bị có tên chứa "AirPods"/"Beats". Chọn được trong `•••` → Tai nghe đã ghép. |
| `RssiThreshold` | Ngưỡng sóng (dBm), mặc định `-60`. AirPods của người ngồi cạnh làm bảng bật lên → tăng lên `-50`. Bảng không chịu hiện → giảm xuống `-70`. |
| `PopupOnLidOpen` | Mở nắp hộp thì hiện bảng. |
| `AutoConnectOnLidOpen` | Mở nắp hộp là tự kết nối luôn. |
| `AutoSwitchOutput` | Kết nối xong thì đặt AirPods làm loa mặc định. |
| `PauseOnEarRemoval` | Tháo tai thì dừng nhạc (thử nghiệm). |
| `Placement` | `BottomCenter` (giữa đáy màn hình, như iPhone) hoặc `BottomRight`. |
| `Theme` | `System`, `Light` hoặc `Dark`. |
| `AutoHideSeconds` | Bảng tự hiện lúc mở nắp sẽ ẩn sau bao nhiêu giây (rê chuột vào thì không ẩn). |
| `Hotkey` | Phím tắt, ví dụ `Ctrl+Alt+A`, `Win+Shift+P`. Để `""` để tắt. |

Log ở `%APPDATA%\PodPeek\log.txt`.

## Công cụ kiểm tra (chạy xong tự thoát)

```powershell
PodPeek.exe --render preview     # xuất ảnh PNG các trạng thái của bảng
PodPeek.exe --scan 20 scan.txt   # ghi lại tín hiệu AirPods quanh máy trong 20 giây
PodPeek.exe --audio audio.txt    # liệt kê thiết bị âm thanh Bluetooth (chỉ đọc)
```

Sửa giao diện xong, chạy `--render` để xem ảnh thay vì phải mở hộp AirPods mỗi lần.

Đổi icon: chuẩn bị một ảnh PNG nền trong suốt, rồi chạy (cần Python và Pillow):

```powershell
python tools\make_icon.py preview anh-moi.png xem-thu.png        # so sánh hai kiểu ở các cỡ 16 → 256 px
python tools\make_icon.py build anh-moi.png freeform Assets       # ghi Assets\PodPeek.ico và PodPeek.png
```

Kiểu `freeform` chỉ có hình, nền trong suốt; kiểu `plate` đặt hình trên nền xanh bo góc kiểu iOS.
Ảnh gốc của icon hiện tại nằm ở `Assets/icon-source.png`.

## Tình trạng

Đã chạy thật với một bộ AirPods: đọc đúng pin hai tai, trạng thái đang đeo, nhận ra tai nghe đang kết nối,
lấy được quyền điều khiển thiết bị âm thanh Bluetooth.

Còn cần thêm người thử:

- **Bảng tự hiện khi mở nắp hộp**: cách nhận biết "tai trong hộp, nắp mở" lấy từ tài liệu cộng đồng, chưa đối chiếu với nhiều mẫu hộp.
  Nếu bảng không hiện, cất AirPods vào hộp, đóng nắp, chạy `--scan 20 scan.txt` rồi mở nắp,
  và gửi vài dòng `raw=...` trong file vào [Issues](../../issues).
- Mã mẫu của các đời AirPods mới (ví dụ `0x2036`) chưa có tên riêng; app hiện là "AirPods".
  Biết mã nào thuộc mẫu nào thì gửi PR sửa `Core/PodModels.cs`.

## Giới hạn của Windows

- Không đổi được chế độ chống ồn / xuyên âm: cần kênh Bluetooth riêng của Apple mà Windows không mở cho app thường.
- Không tự chuyển qua lại giữa iPhone và máy tính (cần iCloud).
- Pin chỉ chính xác tới 10% (AirPods chỉ phát như vậy).
- Tiếng rè khi dùng micro của AirPods trong cuộc gọi là giới hạn Bluetooth trên Windows. Muốn tiếng hay thì chọn micro của laptop trong app họp.

## Gỡ cài đặt

Settings → Apps → Installed apps → PodPeek → Uninstall. Cấu hình và log ở `%APPDATA%\PodPeek` được giữ lại; xoá tay nếu muốn.

## Giấy phép

[MIT](LICENSE).

PodPeek không liên quan tới Apple Inc. AirPods và Beats là thương hiệu của Apple Inc.
